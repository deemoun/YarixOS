//! Optional smoke test using locally staged Word 6 media.
use yarixos_w16::{Draw, Error, Frame, Host, Image, Input};

#[derive(Default)]
struct Word {
    registration: Option<Vec<u8>>,
    seconds: std::cell::Cell<u16>,
    step: usize,
    drive: Option<Vec<u8>>,
    round_trip: bool,
    group: u16,
    command: u16,
    dialog: &'static str,
}
fn assert_document(frame: &Frame<'_>) {
    let mut cells = [None; 2];
    let mut lines = [false; 3];
    for draw in frame.drawing {
        let (x, y, text) = match draw {
            Draw::StyledText(x, y, s, _, _, _, effects) => {
                if s.trim() == "hello" {
                    assert!(effects.bold && effects.italic, "{effects:?}");
                    // Word draws its own underline below the glyphs.
                    assert!(
                        effects.underline
                            || frame.drawing.iter().any(|d| matches!(d,
                        Draw::Rect(l,t,r,b,0,0) if l==x && *t==*y+12 && *b==*t+1 && *r>=*l+30))
                    );
                    lines[0] = true;
                }
                (x, y, s)
            }
            Draw::FixedText(x, y, s, ..) | Draw::Text(x, y, s, ..) => (x, y, s),
            _ => continue,
        };
        match text.trim() {
            "y" => lines[1] = true,
            "z" => lines[2] = true,
            "a" => cells[0] = Some((*x, *y)),
            "b" => cells[1] = Some((*x, *y)),
            _ => {}
        }
    }
    assert_eq!(lines, [true; 3]);
    let [Some((left, y)), Some((right, row))] = cells else {
        panic!("missing table cells {cells:?}")
    };
    assert_eq!(y, row);
    assert!(right > left + 100);
}
impl Host for Word {
    fn key_state(&mut self, key: u16) -> u16 {
        if key == 17 && self.round_trip && self.command == 82 && matches!(self.step, 33 | 35 | 37) {
            0x8000
        } else {
            0
        }
    }

    fn registration(&mut self) -> Option<Vec<u8>> {
        self.registration.take()
    }
    fn load_drive(&mut self) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.drive.take())
    }
    fn save_drive(&mut self, data: Vec<u8>) -> Result<(), Error> {
        self.drive = Some(data);
        Ok(())
    }
    fn clock(&self) -> [u16; 5] {
        let t = self.seconds.get();
        self.seconds.set(t.wrapping_add(1));
        [2026, 0x101, 4, 0x1010, ((t / 8) % 60) << 8]
    }
    fn message(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        panic!("{title} {text}")
    }
    fn input(&mut self, frame: Frame<'_>, _: Option<u64>) -> Result<Input, Error> {
        if self.step == 0 {
            assert_eq!(frame.title, "Microsoft Word - Document1");
        }
        let has = |label: &str| {
            frame
                .drawing
                .iter()
                .any(|op| matches!(op,Draw::Text(_,_,s,..)|Draw::FixedText(_,_,s,..)|Draw::StyledText(_,_,s,..) if s==label))
        };
        let event = match self.step {
            0 => {
                assert!(has("Show Tips at Startup") && has("Tip of the Day"));
                assert!(frame.drawing.iter().any(|op|matches!(op,Draw::Bitmap(_,_,w,p) if *w>500 && p.contains(&0xffff00) && p.contains(&0x808000))),"color toolbar strip missing");
                if !self.round_trip || self.command != 79 {
                    assert!(frame.drawing.iter().any(|op|matches!(op,Draw::Text(_,_,s,..)|Draw::StyledText(_,_,s,..) if s.starts_with("You can use") && s.len()<100)),"tip was not wrapped");
                }
                Some([0x100, 13, 1, 0])
            }
            1 => Some([0x101, 13, 1, 0xc000]),
            9 if self.round_trip && self.command == 82 => Some([0x201, 1, 120, 92]),
            10 if self.round_trip && self.command == 82 => Some([0x202, 0, 120, 92]),
            11..=15 if self.round_trip && self.command == 82 => {
                Some([0x102, b"hello"[self.step - 11] as u16, 1, 0])
            }
            2..=17 => None,
            18 => {
                assert!(!has("Show Tips at Startup"));
                assert!(has("Page") && has("Ln"));
                Some([0x117, self.group, 0, 0])
            }
            19.. if self.round_trip && self.command == 82 => {
                let command = |id| Some([0x111, id, 0, 0]);
                let down = |key| Some([0x100, key, 1, 0]);
                let up = |key| Some([0x101, key, 1, 0xc000]);
                let type_char = |ch: u8| Some([0x102, ch as u16, 1, 0]);
                match self.step {
                    19 | 31 => command(233), // Select All
                    20 => command(107),      // Copy
                    21 | 38 => down(35),
                    22 | 39 => up(35),  // End
                    23 => command(108), // Paste
                    27 => {
                        assert!(has("hello hello "));
                        command(105)
                    } // Undo
                    30 => {
                        assert!(has("hello ") && !has("hello hello "));
                        None
                    }
                    32 => down(66),
                    33 => up(66),
                    34 => down(73),
                    35 => up(73),
                    36 => down(85),
                    37 => up(85),
                    40 | 46 | 51 | 58 | 62 => down(13),
                    41 | 47 | 52 | 59 | 63 => up(13),
                    42 => type_char(b'y'),
                    43 => Some([0x117, 0, 0, 0]),
                    44 | 54 | 72 => command(82),
                    45 => {
                        assert!(has("Save As"));
                        type_char(b'y')
                    }
                    53 => type_char(b'z'),
                    60 => Some([0x117, 6, 0, 0]),
                    61 => command(309), // Insert Table
                    66 => type_char(b'a'),
                    67 => down(9),
                    68 => up(9),
                    69 => type_char(b'b'),
                    76 => {
                        assert_eq!(frame.title, "Microsoft Word - Y.DOC");
                        assert_document(&frame);
                        Some([16, 0, 0, 0])
                    }
                    77 if has("Word does not have enough memory for the large Clipboard.") => {
                        down(13)
                    }
                    78 => up(13),
                    80.. => panic!("Word did not close after save"),
                    _ => None,
                }
            }
            19 => {
                if self.group == 0 {
                    assert!(
                        frame
                            .commands
                            .iter()
                            .any(|(id, name)| *id == 82 && name.starts_with("Save\t"))
                    );
                    assert!(
                        frame
                            .commands
                            .iter()
                            .any(|(id, name)| *id == 473 && name == "Close")
                    );
                }
                let (_, start, end) = &frame.groups[self.group as usize];
                assert!(
                    frame.commands[*start..*end]
                        .iter()
                        .any(|(id, _)| *id == self.command)
                );
                Some([0x111, self.command, 0, 0])
            }
            20 => {
                assert!(has(self.dialog), "missing {}", self.dialog);
                if self.round_trip {
                    Some([0x102, b'y' as u16, 1, 0])
                } else {
                    Some([0x100, 27, 1, 0])
                }
            }
            21 if self.round_trip => Some([0x100, 13, 1, 0]),
            22 if self.round_trip => Some([0x101, 13, 1, 0xc000]),
            21 => Some([0x101, 27, 1, 0xc000]),
            22..=28 => None,
            29 => {
                if self.round_trip {
                    assert_eq!(frame.title, "Microsoft Word - Y.DOC");
                }
                if self.round_trip && self.command == 79 {
                    assert_document(&frame);
                }
                assert!(!has(self.dialog), "{} remained open", self.dialog);
                if self.command == 200 {
                    assert!(!has("Normal View Options"));
                }
                Some([16, 0, 0, 0])
            }
            30..=32 => None,
            _ => panic!("Word did not close"),
        };
        self.step += 1;
        Ok(Input { edit: None, event })
    }
}

#[test]
#[ignore = "stage local English media with xtask/tests/w16_word.py --output Shared/WORD6"]
fn word_menus_dialogs_and_document_round_trip() {
    let dir = std::env::var_os("W16_WORD_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Shared/WORD6")
        });
    let bytes = std::fs::read(dir.join("WINWORD.EXE")).unwrap();
    let mut drive = None;
    for (group, command, dialog, round_trip) in [
        (0, 78, "New"),
        (0, 79, "Open"),
        (0, 82, "Save As"),
        (0, 83, "Save As"),
        (0, 176, "Page Setup"),
        (1, 110, "Find"),
        (1, 115, "Replace"),
        (2, 517, "Zoom"),
        (2, 308, "Toolbars"),
        (3, 163, "Date and Time"),
        (4, 172, "Font"),
        (4, 173, "Paragraph"),
        (5, 200, "Options"),
        (5, 224, "Word Count"),
    ]
    .map(|(g, c, d)| (g, c, d, false))
    .into_iter()
    .chain([(0, 82, "Save As", true), (0, 79, "Open", true)])
    {
        let image = Image::probe_with(&bytes, |name| {
            std::fs::read(dir.join(format!("{name}.DLL"))).ok()
        })
        .unwrap();
        let mut host = Word {
            drive: drive.take(),
            round_trip,
            group,
            command,
            dialog,
            registration: Some(std::fs::read(dir.join("W16RUN.REG")).unwrap()),
            ..Default::default()
        };
        assert_eq!(image.run_diagnostic(&mut host), Ok(0), "{dialog}");
        assert!(host.step >= 30);
        if round_trip {
            drive = Some(host.drive.unwrap());
        }
    }
}
