//! Opt-in, ordered sessions using the user's local English accessories.
//! Only call sites, event IDs and counts go in the diagnostic ring.
use std::{collections::VecDeque, fs};
use yarixos_w16::*;
#[derive(Default)]
struct Script {
    events: VecDeque<[u16; 4]>,
    history: VecDeque<String>,
    questions: usize,
    frames: Vec<Vec<Draw>>,
    closed: bool,
    paste: Option<String>,
    copied: String,
    shift: bool,
    choices: VecDeque<u16>,
    polls: u8,
    drop_seen: bool,
    about: bool,
}
impl Script {
    fn log(&mut self, msg: String) {
        if self.history.len() >= 32 {
            self.history.pop_front();
        }
        self.history.push_back(msg);
    }
    fn run(mut self, name: &str, events: Vec<[u16; 4]>) -> Self {
        self.events = events.into();
        let bytes = fs::read(format!("../../Shared/{name}.EXE")).unwrap();
        let img =
            Image::probe_with(&bytes, |m| fs::read(format!("../../Shared/{m}.DLL")).ok()).unwrap();
        let r = img.run_diagnostic(&mut self);
        assert!(
            r.is_ok() && self.closed && self.events.is_empty() && self.choices.is_empty(),
            "{name} {r:?} {:?}",
            self.history
        );
        self
    }
    fn row(&self, index: usize, text: &str) -> i16 {
        self.frames[index]
            .iter()
            .find_map(|o| match o {
                Draw::Text(_, y, s, ..) if s == text => Some(*y),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing text in frame {index} {:?}", self.history))
    }
}
impl Host for Script {
    fn take_drop(&mut self) -> Option<(String, Vec<u8>)> {
        Some(("example.txt".into(), b"phase seven".to_vec()))
    }
    fn clipboard(&mut self, s: Option<&str>) {
        if let Some(s) = s {
            self.copied = s.into()
        }
    }
    fn key_state(&mut self, k: u16) -> u16 {
        if self.shift && k == 16 { 0x8000 } else { 0 }
    }
    fn take_paste(&mut self, _command: u16) -> Option<String> {
        self.paste.take()
    }
    fn trace(&mut self, pc: (u16, u16), m: &[u8], _: &[u8], o: u16) {
        self.log(format!("{pc:x?} {} #{o}", String::from_utf8_lossy(m)))
    }
    fn message(&mut self, title: &str, body: &str) -> Result<u16, Error> {
        self.about |= title == "About Cardfile" && body.contains("Compatibility version 3.11");
        self.log("message".into());
        Ok(1)
    }
    fn question(&mut self, _: &str, _: &str) -> Result<u16, Error> {
        self.log("question".into());
        self.questions += 1;
        Ok(7)
    }
    fn modal(&mut self, _: &mut Template) -> Result<u16, Error> {
        let choice = self.choices.pop_front().unwrap_or(2);
        self.log(format!("modal {choice}"));
        Ok(choice)
    }
    fn input(&mut self, f: Frame<'_>, deadline: Option<u64>) -> Result<Input, Error> {
        if deadline == Some(0) && self.polls < 16 {
            self.polls += 1;
            return Ok(Input::default());
        }
        if self.closed {
            return Err(Error::UnsupportedWindow);
        }
        self.polls = 0;
        if f.text == Some("phase seven") {
            self.drop_seen = true
        }
        self.frames.push(f.drawing.to_vec());
        let e = self.events.pop_front().unwrap_or([16, 0, 0, 0]);
        self.closed = e[0] == 16;
        if e[1] == 16 && matches!(e[0], 256 | 257) {
            self.shift = e[0] == 256
        }
        self.log(format!("event {:x} {} ops", e[0], f.drawing.len()));
        Ok(Input {
            event: Some(e),
            edit: None,
        })
    }
}
fn cmd(id: u16) -> [u16; 4] {
    [273, id, 0, 0]
}
#[test]
#[ignore = "local 3.11 Write"]
fn write_text() {
    let h = Script::default().run(
        "WRITE",
        vec![
            [256, 65, 1, 0],
            [258, 97, 1, 0],
            [257, 65, 1, 0],
            [256, 13, 1, 0],
            [258, 98, 1, 0],
            [256, 8, 1, 0],
            [258, 99, 1, 0],
            [256, 37, 1, 0],
            [256, 39, 1, 0],
        ],
    );
    assert!(h.questions > 0);
    assert!(h.row(9, "a") < h.row(9, "c"));
}
#[test]
#[ignore = "local 3.11 Write"]
fn paste_write() {
    let h = Script {
        paste: Some("Yarix".into()),
        ..Default::default()
    }
    .run(
        "WRITE",
        vec![
            cmd(4115),
            [256, 13, 1, 0],
            [258, 98, 1, 0],
            [256, 16, 1, 0],
            [256, 36, 1, 0],
            [257, 16, 1, 0],
            cmd(4114),
        ],
    );
    assert!(h.questions > 0);
    h.row(1, "Yarix");
    assert!(h.copied == "b");
}
#[test]
#[ignore = "local Paintbrush"]
fn paint_tools() {
    let mut events = vec![
        cmd(300),
        cmd(300),
        [512, 0, 300, 230],
        [512, 0, 215, 480],
        [513, 1, 215, 480],
        [514, 0, 215, 480],
    ];
    for (x, y, a, b) in [
        (14, 330, 200, 150),
        (14, 155, 215, 160),
        (42, 155, 300, 200),
    ] {
        events.extend([
            [512, 0, x, y],
            [513, 1, x, y],
            [514, 0, x, y],
            [513, 1, a, b],
            [512, 1, a + 30, b + 20],
            [514, 0, a + 60, b + 40],
        ]);
    }
    events.extend([
        [512, 0, 42, 20],
        [513, 1, 42, 20],
        [514, 0, 42, 20],
        [513, 1, 185, 130],
        [512, 1, 255, 190],
        [514, 0, 255, 190],
        cmd(208),
        cmd(204),
    ]);
    let h = Script {
        choices: [2, 11].into(),
        ..Default::default()
    }
    .run("PBRUSH", events);
    assert!(h.questions > 0);
    // Match the whole pasted interior to the source rectangle, including
    // white background. Exclude the temporary selection border.
    let original = h.frames[24]
        .iter()
        .find_map(|op| match op {
            Draw::Bitmap(62, 2, 562, p) if p.len() > 100000 => Some(p),
            _ => None,
        })
        .unwrap();
    let pasted = h.frames[32]
        .iter()
        .find_map(|op| match op {
            Draw::Bitmap(62, 2, 71, p) if p.len() == 71 * 61 => Some(p),
            _ => None,
        })
        .unwrap();
    for row in 1..60 {
        let off = (128 + row) * 562 + 123;
        assert_eq!(
            &original[off + 1..off + 70],
            &pasted[71 * row + 1..71 * row + 70],
            "paste row {row}"
        )
    }
    let ink = |i: usize| {
        h.frames[i]
            .iter()
            .filter_map(|o| match o {
                Draw::Bitmap(_, _, _, p) if p.len() > 100000 => {
                    Some(p.iter().filter(|v| **v == 0xff0000).count())
                }
                _ => None,
            })
            .sum::<usize>()
    };
    assert!(
        ink(12) > 50 && ink(18) > ink(12) && ink(24) > ink(18),
        "{} {} {}",
        ink(12),
        ink(18),
        ink(24)
    );
}
#[test]
#[ignore = "local 3.11 accessories"]
fn repeated_menus() {
    for (name, ids) in [
        ("TERMINAL", [1025, 2066, 2066, 1025]),
        ("CARDFILE", [121, 142, 141, 121]),
        ("PACKAGER", [522, 262, 522, 643]),
    ] {
        Script::default().run(name, ids.map(cmd).to_vec());
    }
}

#[test]
#[ignore = "local 3.11 Notepad"]
fn notepad_drop() {
    let s = Script::default().run("NOTEPAD", vec![[0x233, 0, 0, 0]]);
    assert!(s.drop_seen, "{:?}", s.history);
}
#[test]
#[ignore = "local 3.11 File Manager"]
fn winfile_version() {
    let file = fs::read("../../Shared/WINFILE.EXE").unwrap();
    let block = version::resource(&file).unwrap();
    assert_eq!(version::file_version(&file).unwrap()[..2], [3, 11]);
    assert!(version::query(block, r"\StringFileInfo\040904E4\FileVersion").is_some());
    for i in 0..block.len() {
        assert!(version::query(&block[..i], r"\").is_none())
    }
}

#[test]
#[ignore = "local 3.11 Cardfile"]
fn cardfile_about() {
    assert!(Script::default().run("CARDFILE", vec![cmd(100)]).about);
}
