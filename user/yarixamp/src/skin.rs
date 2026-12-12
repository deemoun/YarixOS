use super::*;
use yarix_sdk::ui::{CanvasDraw, Point, Rect, TextRole};

const INK: u32 = 0x101322;
const LCD: u32 = 0x080f12;
const GREEN: u32 = 0x74f590;
const GOLD: u32 = 0xf3cc78;
const METAL: u32 = 0xc0cedc;
const PANEL: u32 = 0x30354b;

fn rect(d: &mut CanvasDraw, x: i32, y: i32, w: i32, h: i32, c: u32) {
    d.canvas
        .fill_rect(Rect::new(d.px(x), d.px(y), d.px(w), d.px(h)), Color::hex(c));
}
fn label(d: &mut CanvasDraw, x: i32, y: i32, text: &str, c: u32) {
    d.text(
        TextRole::Small,
        Point::new(d.px(x), d.px(y)),
        text,
        Color::hex(c),
    );
}
fn bevel(d: &mut CanvasDraw, x: i32, y: i32, w: i32, h: i32, c: u32) {
    rect(d, x, y, w, h, INK);
    rect(d, x + 1, y + 1, w - 2, h - 2, 0x606c85);
    rect(d, x + 1, y + 1, w - 4, h - 4, 0xe5edf5);
    rect(d, x + 3, y + 3, w - 6, h - 6, c);
}
fn button(d: &mut CanvasDraw, x: i32, y: i32, w: i32, h: i32, t: &str, on: bool) {
    bevel(d, x, y, w, h, if on { GREEN } else { METAL });
    label(d, x + (w - t.len() as i32 * 7) / 2, y + h / 2 + 4, t, INK);
}
fn clock(t: u64) -> String {
    format!("{:02}:{:02}", t / 60, t % 60)
}
fn shorten(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    } else {
        String::from(s)
    }
}
impl Amp {
    pub fn refresh_meter(&self, ui: &mut Ui<Msg>) {
        let Some(c) = &self.current else { return };
        let state = c.state();
        let scale = ui.scale();
        let area = Rect::new(scale.px(14), scale.px(14), scale.px(452), scale.px(101));
        ui.draw_canvas_in(self.canvas, area, |d| self.display(d, state));
    }
    fn display(&self, d: &mut CanvasDraw, state: State) {
        rect(d, 14, 14, 452, 77, LCD);
        d.text(
            TextRole::Title,
            Point::new(d.px(24), d.px(48)),
            &clock(state.frames / 48000),
            Color::hex(GREEN),
        );
        for ch in 0..2 {
            for i in 0..22 {
                let lit = !state.paused && i * 32768 < (state.peak[ch] * 22) as i32;
                let color = if !lit {
                    0x1c332f
                } else if i > 19 {
                    0xff735e
                } else if i > 15 {
                    GOLD
                } else {
                    GREEN
                };
                rect(d, 25 + i * 6, 62 + ch as i32 * 9, 4, 6, color);
            }
        }
        let title = self
            .tracks
            .get(self.index)
            .map_or("Add audio to begin", |s| name(s));
        label(d, 173, 35, &shorten(title, 34), GREEN);
        label(
            d,
            173,
            56,
            &format!("48 kHz    STEREO    /    {}", clock(state.seconds)),
            METAL,
        );
        label(d, 173, 80, &format!("VOL  {}", self.mix.volume), GOLD);
        rect(d, 252, 75, 204, 4, 0x405068);
        let v = self.mix.volume * 204 / 100;
        rect(d, 252, 75, v, 4, GREEN);
        bevel(d, 245 + v, 69, 14, 16, METAL);
        rect(d, 14, 100, 452, 10, LCD);
        let pos = (state.frames / 48 * 432 / (state.seconds.max(1) * 1000)).min(432) as i32;
        rect(d, 14, 102, pos, 6, 0x667989);
        bevel(d, 14 + pos, 97, 20, 16, GOLD);
    }
    pub fn draw(&self, ui: &mut Ui<Msg>) {
        let state = self.current.as_ref().map(|c| c.state()).unwrap_or_default();
        ui.draw_canvas(self.canvas, |d| {
            d.canvas.clear(Color::hex(INK));
            for (y, h) in [(4, 158), (166, 159), (329, 219)] {
                rect(d, 4, y, 472, h, 0x606885);
                rect(d, 6, y + 2, 468, h - 4, PANEL);
            }
            self.display(d, state);
            for (i, t) in [
                "Prev",
                "Play",
                if state.paused { "Resume" } else { "Pause" },
                "Stop",
                "Next",
                "Shuffle",
                "Repeat",
            ]
            .iter()
            .enumerate()
            {
                button(
                    d,
                    14 + 65 * i as i32,
                    124,
                    62,
                    30,
                    t,
                    match i {
                        1 => self.current.is_some() && !state.paused,
                        2 => state.paused,
                        5 => self.shuffle,
                        6 => self.repeat,
                        _ => false,
                    },
                );
            }
            label(d, 17, 190, "E Q U A L I Z E R", GOLD);
            button(
                d,
                128,
                172,
                62,
                26,
                if self.mix.bypass { "Off" } else { "On" },
                !self.mix.bypass,
            );
            let caption = match self.drag {
                Some(i) if i < 10 => format!(
                    "{} Hz   {:+} dB",
                    media::eq::FREQUENCIES[i],
                    self.mix.bands[i]
                ),
                _ => format!("Preset: {}  v", self.mix.preset_name()),
            };
            button(d, 200, 172, 190, 26, &caption, false);
            button(d, 400, 172, 66, 26, "Flat", false);
            rect(d, 14, 204, 452, 98, INK);
            for (i, hz) in [
                "31", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
            ]
            .iter()
            .enumerate()
            {
                let x = 38 + i as i32 * 45;
                let y = 254 - self.mix.bands[i] * 3;
                rect(d, x - 16, 254, 32, 1, 0x69738b);
                rect(d, x - 4, 216, 8, 76, LCD);
                rect(d, x - 2, 218, 4, 72, 0x49566b);
                rect(
                    d,
                    x - 2,
                    y.min(254),
                    4,
                    (254 - y).abs(),
                    if y < 254 { GOLD } else { GREEN },
                );
                bevel(d, x - 10, y - 6, 20, 13, METAL);
                rect(d, x - 5, y, 10, 1, INK);
                label(d, x - 8, 317, hz, METAL);
            }
            label(
                d,
                17,
                351,
                &format!(
                    "P L A Y L I S T     /     {} track{}",
                    self.tracks.len(),
                    if self.tracks.len() == 1 { "" } else { "s" }
                ),
                GOLD,
            );
            button(d, 350, 334, 56, 25, "Up", false);
            button(d, 410, 334, 56, 25, "Down", false);
            rect(d, 14, 366, 452, 110, LCD);
            if self.tracks.is_empty() {
                label(
                    d,
                    26,
                    393,
                    "MP3   FLAC   WAV   OGG   OPUS   AAC   M4A   AIFF",
                    METAL,
                );
            }
            for (i, path) in self.tracks.iter().enumerate().skip(self.first).take(5) {
                let y = 366 + 22 * (i - self.first) as i32;
                if i == self.index {
                    rect(d, 14, y, 452, 22, 0x284a69);
                }
                label(
                    d,
                    24,
                    y + 16,
                    &format!("{:02}    {}", i + 1, shorten(name(path), 46)),
                    if i == self.index { GREEN } else { METAL },
                );
            }
            button(d, 14, 486, 70, 30, "+ Add", false);
            button(d, 90, 486, 82, 30, "Remove", false);
            button(
                d,
                179,
                486,
                141,
                30,
                &format!("MP3  {} kbps", RATES[self.rate]),
                false,
            );
            button(
                d,
                327,
                486,
                139,
                30,
                if self.converting {
                    "Encoding..."
                } else {
                    "Convert"
                },
                true,
            );
            label(d, 17, 538, self.status, GREEN);
            label(d, 340, 538, "Y A R I X A M P", GOLD);
        });
    }
}
