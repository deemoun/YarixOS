//! Opt-in coverage using the owner's local English 3.11 programs.
use std::{collections::VecDeque, fs};
use yarixos_w16::{Draw, Error, Frame, Host, Image, Input, Template};
#[derive(Default)]
struct Driver {
    audio: bool,
    keys: VecDeque<u8>,
    closed: bool,
    grid: bool,
    title: String,
    display: String,
    messages: Vec<String>,
}
impl Host for Driver {
    fn audio_available(&self) -> bool {
        self.audio
    }
    fn card_library(&self) -> Option<Vec<u8>> {
        fs::read("../../Shared/CARDS.DLL").ok()
    }
    fn message(&mut self, _: &str, text: &str) -> Result<u16, Error> {
        self.messages.push(text.into());
        Ok(1)
    }
    fn question(&mut self, _: &str, _: &str) -> Result<u16, Error> {
        Ok(6)
    }
    fn modal(&mut self, d: &mut Template) -> Result<u16, Error> {
        if self.audio {
            self.title = d.title.clone();
            self.display = d
                .controls
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
                .join(" ");
            return Ok(2);
        }
        match d.title.as_str() {
            "Sound Recorder" => {
                self.title = d.title.clone();
                Ok(2)
            }
            "Default Serial Port" => Ok(2),
            "Character Map" => {
                self.grid = d.character_grid;
                Ok(2)
            }
            "The Microsoft Hearts Network" => {
                d.controls.iter_mut().find(|c| c.id == 201).unwrap().text = "Yarix".into();
                Ok(1)
            }
            _ => panic!("unexpected dialog {:?}", d.title),
        }
    }
    fn input(&mut self, f: Frame<'_>, deadline: Option<u64>) -> Result<Input, Error> {
        if self.closed && deadline.is_some() {
            return Ok(yarixos_w16::Input {
                edit: None,
                event: None,
            });
        }
        assert!(!self.closed, "repeated close {:?}", f.title);
        self.title = f.title.into();
        self.display = f
            .drawing
            .iter()
            .filter_map(|op| {
                if let Draw::Text(_, _, s, _, _) = op {
                    Some(s.trim())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let event = if let Some(key) = self.keys.pop_front() {
            [0x102, key as u16, 1, 0]
        } else {
            self.closed = true;
            [16, 0, 0, 0]
        };
        Ok(Input {
            event: Some(event),
            edit: None,
        })
    }
}
fn run(name: &str, keys: &str) -> Driver {
    let mut h = Driver {
        keys: keys.bytes().collect(),
        ..Default::default()
    };
    let bytes = fs::read(format!("../../Shared/{name}.EXE")).unwrap();
    let result = Image::probe(&bytes).unwrap().run_diagnostic(&mut h);
    assert!(result.is_ok(), "{name}: {result:?} {:?}", h.messages);
    assert!(h.keys.is_empty());
    h
}
#[test]
#[ignore = "requires local 3.11 CALC.EXE"]
fn arithmetic() {
    for (keys, result) in [
        ("2+3=", "5."),
        ("9-7=", "2."),
        ("12*4=", "48."),
        ("8/2=", "4."),
    ] {
        let h = run("CALC", keys);
        for label in ["2", "3", "+", "="] {
            assert!(
                h.display.split_whitespace().any(|s| s == label),
                "{keys} missing {label}"
            );
        }
        assert!(
            h.display.split_whitespace().any(|v| v == result),
            "{keys} {:?}",
            h.display
        );
    }
}
#[test]
#[ignore = "requires local 3.11 accessories and CARDS.DLL"]
fn accessory_frames() {
    for name in ["TERMINAL", "SOL", "MSHEARTS", "WINFILE", "WINHELP"] {
        let h = run(name, "");
        assert!(!h.title.is_empty(), "{name} {:?}", h.messages);
    }
    assert!(run("CHARMAP", "").grid);
}

#[test]
#[ignore = "requires local 3.11 WINMETER.EXE"]
fn missing_sharing_service() {
    let h = run("WINMETER", "");
    assert!(
        h.messages.iter().any(|s| s.contains("Sharing")),
        "{:?}",
        h.messages
    );
}

#[test]
#[ignore = "requires local English 3.11 applications"]
fn document_servers_and_media_startup() {
    for (name, title) in [
        ("CARDFILE", "Cardfile"),
        ("PACKAGER", "Object Packager"),
        ("SOUNDREC", "Sound Recorder"),
    ] {
        let h = run(name, "");
        assert!(h.title.starts_with(title), "{name} {:?}", h.title);
        if name == "SOUNDREC" {
            assert!(h.messages.iter().any(|s| s.contains("sound driver")));
        }
    }
    let player = run("MPLAYER", "");
    assert!(
        player
            .messages
            .iter()
            .any(|s| s.contains("MCI device drivers"))
    );
}

#[test]
#[ignore = "requires local English 3.11 RECORDER.EXE and RECORDER.DLL"]
fn recorder_uses_companion_library() {
    let mut h = Driver::default();
    let bytes = fs::read("../../Shared/RECORDER.EXE").unwrap();
    let image = Image::probe_with(&bytes, |name| {
        fs::read(format!("../../Shared/{name}.DLL")).ok()
    })
    .unwrap();
    image.run_diagnostic(&mut h).unwrap();
    assert!(h.title.starts_with("Recorder"));
    assert!(h.closed);
}

#[test]
#[ignore = "requires local Paintbrush with its DLL and Media Player"]
fn paint_and_audio_startup() {
    for name in ["PBRUSH", "MPLAYER"] {
        let mut h = Driver {
            audio: true,
            ..Default::default()
        };
        let bytes = fs::read(format!("../../Shared/{name}.EXE")).unwrap();
        let image = Image::probe_with(&bytes, |module| {
            fs::read(format!("../../Shared/{module}.DLL")).ok()
        })
        .unwrap();
        image.run_diagnostic(&mut h).unwrap();
        assert!(h.messages.is_empty(), "{name}: {:?}", h.messages);
        if name == "PBRUSH" {
            assert!(h.closed && h.title.starts_with("Paintbrush"))
        } else {
            assert!(h.display.contains("Play"), "{}", h.display)
        }
    }
}

#[test]
#[ignore = "local English 3.11 sample set"]
fn core_import_inventory() {
    for app in [
        "CALC",
        "CARDFILE",
        "CHARMAP",
        "CLIPBRD",
        "CLOCK",
        "MPLAYER",
        "MSHEARTS",
        "NOTEPAD",
        "PACKAGER",
        "PBRUSH",
        "PROGMAN",
        "RECORDER",
        "SOL",
        "SOUNDREC",
        "TERMINAL",
        "WINFILE",
        "WINHELP",
        "WINMETER",
        "WINMINE",
        "WRITE",
        "CARDS.DLL",
        "PBRUSH.DLL",
        "RECORDER.DLL",
    ] {
        let file = if app.ends_with(".DLL") {
            app.to_string()
        } else {
            format!("{app}.EXE")
        };
        let bytes = fs::read(format!("../../Shared/{file}")).unwrap();
        // Strict linking checks the companion exports that the single-file
        // inventory cannot resolve. Never fall back to deferred probes here.
        if file.ends_with(".EXE") {
            Image::load_with(&bytes, |module| match module {
                "PBRUSH" | "RECORDER" | "CARDS" => {
                    fs::read(format!("../../Shared/{module}.DLL")).ok()
                }
                _ => None,
            })
            .unwrap_or_else(|error| panic!("{file}: {error:?}"));
        }
        yarixos_w16::imports(&bytes, |module, ordinal, symbol, known| {
            if !(app == "PBRUSH" && module.eq_ignore_ascii_case(b"PBRUSH")
                || app == "RECORDER" && module.eq_ignore_ascii_case(b"RECORDER"))
            {
                assert!(
                    known,
                    "{file}: {} #{ordinal} {symbol:?}",
                    String::from_utf8_lossy(module)
                );
            }
        })
        .unwrap();
    }
}
