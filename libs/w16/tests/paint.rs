//! Optional integration check against local binaries, with no guest file writes.
use yarixos_w16::*;
#[derive(Default)]
struct Paint {
    step: usize,
    dirty: bool,
    rectangle: bool,
}
impl Host for Paint {
    fn message(&mut self, t: &str, s: &str) -> Result<u16, Error> {
        panic!("{t} {s}")
    }
    fn question(&mut self, _: &str, s: &str) -> Result<u16, Error> {
        self.dirty = s.contains("image has changed");
        Ok(7)
    }
    fn input(&mut self, f: Frame<'_>, _: Option<u64>) -> Result<Input, Error> {
        if self.step == 0 {
            assert!(f.drawing.iter().any(|op|matches!(op,Draw::Bitmap(x,_,_,pixels) if *x<62 && pixels.contains(&0) && pixels.contains(&0xffffff))))
        }
        let step = self.step as isize - if self.rectangle { 2 } else { 0 };
        if step == 3 {
            assert!(f.drawing.iter().any(|op| match op {
                Draw::Bitmap(x, y, w, data) if *x <= 210 && *y <= 160 =>
                    data.get((160 - *y) as usize * *w as usize + (210 - *x) as usize) == Some(&0),
                Draw::Line(x, y, _, _, 0) => (200..=220).contains(x) && (150..=170).contains(y),
                _ => false,
            }))
        }
        let event = Some(
            [
                [513, 1, 14, 244],
                [514, 0, 14, 244],
                [513, 1, 200, 150],
                [512, 1, 210, 160],
                [514, 0, 220, 170],
                [16, 0, 0, 0],
            ][(step + 2) as usize],
        );
        self.step += 1;
        Ok(Input { event, edit: None })
    }
}
#[test]
#[ignore = "requires local 3.11 Paintbrush and DLL"]
fn brush_and_rectangle_drag() {
    for rectangle in [false, true] {
        let image = Image::probe_with(&std::fs::read("../../Shared/PBRUSH.EXE").unwrap(), |m| {
            std::fs::read(format!("../../Shared/{m}.DLL")).ok()
        })
        .unwrap();

        let mut host = Paint {
            rectangle,
            ..Paint::default()
        };
        image.run_diagnostic(&mut host).unwrap();
        assert!(host.dirty);
    }
}
