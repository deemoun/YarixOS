//! Optional smoke test using locally staged Word 6 media.
use yarixos_w16::{Draw, Error, Frame, Host, Image, Input};

#[derive(Default)]
struct Word {
    registration: Option<Vec<u8>>,
    seconds: std::cell::Cell<u16>,
    step: usize,
}
impl Host for Word {
    fn registration(&mut self) -> Option<Vec<u8>> {
        self.registration.take()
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
        assert_eq!(frame.title, "Microsoft Word - Document1");
        let has = |label: &str| {
            frame
                .drawing
                .iter()
                .any(|op| matches!(op,Draw::Text(_,_,s,..)|Draw::FixedText(_,_,s,..) if s==label))
        };
        let event = match self.step {
            0 => {
                assert!(has("Show Tips at Startup") && has("Tip of the Day"));
                assert!(frame.drawing.iter().any(|op|matches!(op,Draw::Bitmap(_,_,w,p) if *w>500 && p.contains(&0xffff00) && p.contains(&0x808000))),"color toolbar strip missing");
                assert!(frame.drawing.iter().any(|op|matches!(op,Draw::Text(_,_,s,..) if s.starts_with("You can use") && s.len()<100)),"tip was not wrapped");
                Some([0x100, 13, 1, 0])
            }
            1 => Some([0x101, 13, 1, 0xc000]),
            2..=17 => None,
            18 => {
                assert!(!has("Show Tips at Startup"));
                assert!(has("Page") && has("Ln"));
                Some([16, 0, 0, 0])
            }
            19..=32 => None,
            _ => panic!("Word did not close"),
        };
        self.step += 1;
        Ok(Input { edit: None, event })
    }
}

#[test]
#[ignore = "stage local English media with xtask/tests/w16_word.py --output Shared/WORD6"]
fn word_starts_dismisses_tip_and_closes() {
    let dir = std::env::var_os("W16_WORD_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Shared/WORD6")
        });
    let bytes = std::fs::read(dir.join("WINWORD.EXE")).unwrap();
    let image = Image::probe_with(&bytes, |name| {
        std::fs::read(dir.join(format!("{name}.DLL"))).ok()
    })
    .unwrap();
    let mut host = Word {
        registration: Some(std::fs::read(dir.join("W16RUN.REG")).unwrap()),
        ..Default::default()
    };
    assert_eq!(image.run_diagnostic(&mut host), Ok(0));
    assert!(host.step >= 19);
}
