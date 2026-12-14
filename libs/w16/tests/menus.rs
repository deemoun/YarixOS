//! Exercise the actual application procedures. Choosers and dialogs cancel,
//! no document or native directory is made available to the guest.
use std::fs;
use yarixos_w16::{Error, Frame, Host, Image, Input, Template};
#[derive(Default)]
struct Driver {
    command: Option<u16>,
    frames: usize,
    commands: Vec<u16>,
    warnings: Vec<String>,
}
impl Host for Driver {
    fn message(&mut self, _: &str, s: &str) -> Result<u16, Error> {
        self.warnings.push(s.into());
        Ok(1)
    }
    fn question(&mut self, _: &str, _: &str) -> Result<u16, Error> {
        Ok(7)
    }
    fn modal(&mut self, _: &mut Template) -> Result<u16, Error> {
        Ok(2)
    }
    fn input(&mut self, f: Frame<'_>, _: Option<u64>) -> Result<Input, Error> {
        self.frames += 1;
        assert!(self.frames <= 6, "repeated close for {}", f.title);
        if self.frames == 1 {
            self.commands = f
                .commands
                .iter()
                .map(|v| v.0)
                .filter(|&id| id != 0)
                .collect();
        }
        let event = self
            .command
            .take()
            .map_or([16, 0, 0, 0], |id| [0x111, id, 0, 0]);
        Ok(Input {
            event: Some(event),
            edit: None,
        })
    }
}
#[test]
#[ignore = "requires locally supplied English 3.11 accessories"]
fn accessory_menu_dispatch() {
    for app in [
        "WRITE", "PBRUSH", "NOTEPAD", "CARDFILE", "TERMINAL", "WINMINE", "PACKAGER", "RECORDER",
    ] {
        let bytes = fs::read(format!("../../Shared/{app}.EXE")).unwrap();
        let run = |command: Option<u16>| {
            let image = Image::probe_with(&bytes, |module| {
                fs::read(format!("../../Shared/{module}.DLL")).ok()
            })
            .unwrap();
            let mut host = Driver {
                command,
                ..Default::default()
            };
            let result = image.run_diagnostic(&mut host);
            assert!(
                result.is_ok(),
                "{app} {command:?}: {result:?} {:?}",
                host.warnings
            );
            assert!(host.frames > 0, "{app} startup: {:?}", host.warnings);
            host
        };
        let initial = run(None);
        assert!(!initial.commands.is_empty(), "{app}");
        if app == "WRITE" {
            assert!(initial.warnings.is_empty(), "{:?}", initial.warnings)
        }
        for command in initial.commands {
            // Unavailable serial and embedded-object actions are disabled by the desktop.
            if matches!(
                (app, command),
                ("TERMINAL", 1281 | 1282) | ("PACKAGER", 523 | 545)
            ) {
                continue;
            }
            run(Some(command));
        }
    }
}
