use yarixos_w16::{Error, Host, Image};
const PAD: &[u8] = include_bytes!("../../../assets/examples/w16/notepad.exe");
#[derive(Default)]
struct Test(usize);
impl Host for Test {
    fn message(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        panic!("{title}: {text}")
    }
    fn editor(
        &mut self,
        title: &str,
        text: &str,
        commands: &[(u16, String)],
        accels: &[u8],
    ) -> Result<(String, Option<u16>), Error> {
        assert_eq!(title, "(Untitled) - Notepad");
        assert_eq!(text, "");
        assert_eq!(commands.len(), 4);
        assert_eq!(accels.len(), 15);
        self.0 += 1;
        Ok((String::new(), None))
    }
}
#[test]
fn janus_start_and_close() {
    let mut host = Test::default();
    let image = Image::load(PAD).unwrap();
    assert_eq!(image.run_diagnostic(&mut host), Ok(0));
    assert_eq!(host.0, 1);
}

#[derive(Default)]
struct Files {
    step: usize,
    file: Vec<u8>,
    prompts: usize,
}
impl Host for Files {
    fn message(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        panic!("{title}: {text}")
    }
    fn question(&mut self, _: &str, _: &str) -> Result<u16, Error> {
        self.prompts += 1;
        Ok(if self.prompts == 1 { 2 } else { 7 })
    }
    fn choose(&mut self, _: bool) -> bool {
        true
    }
    fn open_document(&mut self, name: &str, _: bool) -> bool {
        name == "NOTE.TXT"
    }
    fn close_document(&mut self) -> bool {
        true
    }
    fn read_document(&mut self, out: &mut [u8]) -> Option<usize> {
        out[..self.file.len()].copy_from_slice(&self.file);
        Some(self.file.len())
    }
    fn write_document(&mut self, data: &[u8]) -> Option<usize> {
        self.file = data.to_vec();
        Some(data.len())
    }
    fn editor(
        &mut self,
        title: &str,
        text: &str,
        _: &[(u16, String)],
        _: &[u8],
    ) -> Result<(String, Option<u16>), Error> {
        let step = self.step;
        self.step += 1;
        let note = "First\r\nSecond";
        Ok(match step {
            0 => (note.into(), Some(258)),
            1 => {
                assert_eq!(title, "NOTE.TXT - Notepad");
                assert_eq!(self.file, note.as_bytes());
                (text.into(), Some(256))
            }
            2 => {
                assert_eq!(text, "");
                (text.into(), Some(257))
            }
            3 => {
                assert_eq!(text, note);
                ("changed".into(), None)
            }
            4 => {
                assert_eq!(text, "changed");
                (text.into(), None)
            }
            _ => panic!("unexpected editor invocation"),
        })
    }
}
#[test]
fn save_new_reopen_cancel_discard() {
    let mut host = Files::default();
    assert_eq!(Image::load(PAD).unwrap().run_diagnostic(&mut host), Ok(0));
    assert_eq!((host.step, host.prompts), (5, 2));
}
