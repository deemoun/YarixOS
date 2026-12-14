//! Exercise the original English 3.11 binary without distributing it.
use yarixos_w16::*;

#[derive(Default)]
struct Launcher {
    step: usize,
    launches: usize,
    exits: usize,
}

impl Host for Launcher {
    fn input(&mut self, frame: Frame<'_>, _: Option<u64>) -> Result<Input, Error> {
        assert!(frame.mdi);
        assert_eq!(frame.title, "Program Manager");
        let event = match self.step {
            0 => {
                let run = frame
                    .commands
                    .iter()
                    .find(|(_, label)| label == "Run...")
                    .unwrap();
                [0x111, run.0, 0, 0]
            }
            1 | 2 => [16, 0, 0, 0],
            _ => panic!("did not exit"),
        };
        self.step += 1;
        Ok(Input {
            event: Some(event),
            edit: None,
        })
    }
    fn modal(&mut self, dialog: &mut Template) -> Result<u16, Error> {
        match dialog.title.as_str() {
            "Run" => {
                dialog
                    .controls
                    .iter_mut()
                    .find(|c| c.kind == ControlKind::Edit)
                    .unwrap()
                    .text = "NOTEPAD.EXE".into();
                Ok(1)
            }
            "Exit Windows" => {
                self.exits += 1;
                Ok(if self.exits == 1 { 2 } else { 1 })
            }
            _ => panic!("unexpected dialog {}", dialog.title),
        }
    }
    fn launch(&mut self, file: &str, args: &str) -> u16 {
        assert_eq!((file, args), ("NOTEPAD.EXE", ""));
        self.launches += 1;
        33
    }
    fn message(&mut self, title: &str, body: &str) -> Result<u16, Error> {
        panic!("{title} {body}")
    }
}

#[test]
#[ignore = "requires local English 3.11 Shared/PROGMAN.EXE"]
fn run_cancel_exit_then_confirm() {
    let bytes = std::fs::read("../../Shared/PROGMAN.EXE").unwrap();
    let mut host = Launcher::default();
    assert_eq!(
        Image::probe(&bytes)
            .unwrap()
            .run_diagnostic(&mut host)
            .unwrap(),
        0
    );
    assert_eq!((host.launches, host.exits), (1, 2));
}

#[test]
#[ignore = "requires local English 3.11 Shared/NOTEPAD.EXE"]
fn shell_reads_icon_from_executable() {
    let bytes = std::fs::read("../../Shared/NOTEPAD.EXE").unwrap();
    let offset = icon::icon_offset(&bytes[..12288]).unwrap();
    let pixels = icon::decode_icon(&bytes[offset..]).unwrap();
    assert_eq!(pixels.len(), 1024);
    assert!(pixels.iter().any(|&p| p != 0 && p != 0xffffff));
    assert!(icon::icon_offset(&bytes[..64]).is_none());
}
