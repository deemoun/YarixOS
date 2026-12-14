//! Optional regression for a locally supplied, unmodified 3.11 editor.
use yarixos_w16::*;

#[derive(Default)]
struct Guest {
    cmd: u16,
    step: usize,
    dialog_result: u16,
    copied: String,
    paste: bool,
    find: bool,
    notice: String,
    initial_wrap: bool,
}
impl Host for Guest {
    fn message(&mut self, title: &str, _: &str) -> Result<u16, Error> {
        self.notice = title.into();
        Ok(1)
    }
    fn question(&mut self, _: &str, _: &str) -> Result<u16, Error> {
        Ok(7)
    }
    fn modal(&mut self, d: &mut Template) -> Result<u16, Error> {
        assert_eq!(d.title, "Page Setup");
        assert_eq!(d.size, (162, 95));
        self.notice = d.title.clone();
        Ok(self.dialog_result)
    }
    fn clipboard(&mut self, text: Option<&str>) {
        if let Some(s) = text {
            self.copied = s.into()
        } else {
            self.paste = true;
        }
    }
    fn find_text(&mut self) {
        self.find = true;
    }
    fn input(&mut self, frame: Frame<'_>, _: Option<u64>) -> Result<Input, Error> {
        let text = frame.text.unwrap();
        self.step += 1;
        if self.step == 1 {
            assert!(frame.commands.iter().any(|(id, _)| *id == self.cmd));
            self.initial_wrap = frame.wrap;
            return Ok(Input {
                edit: Some(("hello".into(), 0, 2)),
                event: Some([0x111, self.cmd, 0, 0]),
            });
        }
        match self.cmd {
            12 => assert!(text.contains("1/1/80"), "{text}"),
            27 => {
                assert_eq!(text, "hello");
                assert_eq!(frame.wrap, self.initial_wrap ^ (self.step % 2 == 0));
                if self.step == 2 {
                    return Ok(Input {
                        event: Some([0x111, 27, 0, 0]),
                        edit: None,
                    });
                }
            }
            768 | 771 => assert_eq!(text, "llo"),
            769 => assert_eq!(text, "hello"),
            7 => assert_eq!(frame.selection, (0, 5)),
            _ => {}
        }
        Ok(Input {
            edit: None,
            event: Some([16, 0, 0, 0]),
        })
    }
}
#[test]
#[ignore = "requires a local copy of 3.11 Notepad"]
fn menus() {
    let b = std::fs::read("../../Shared/NOTEPAD.EXE").unwrap();
    for (i, cmd) in [
        9, 10, 1, 2, 14, 32, 31, 28, 25, 768, 769, 770, 771, 7, 12, 27, 3, 8, 5, 41, 40, 11, 32,
    ]
    .into_iter()
    .enumerate()
    {
        let mut h = Guest {
            cmd,
            dialog_result: if i == 22 { 2 } else { 1 },
            ..Guest::default()
        };
        let r = Image::probe(&b).unwrap().run_diagnostic(&mut h);
        assert!(matches!(r, Ok(0)), "command {cmd}: {r:?}");
        if cmd != 28 {
            assert!(h.step >= 2);
        }
        match cmd {
            768 | 769 => assert_eq!(h.copied, "he"),
            770 => assert!(h.paste),
            3 | 8 => assert!(h.find),
            14 | 31 => assert!(!h.notice.is_empty()),
            32 => assert_eq!(h.notice, "Page Setup"),
            11 => assert!(h.notice.contains("Notepad")),
            _ => {}
        }
    }
}
