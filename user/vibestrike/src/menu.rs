//! Match setup and pause menu. Pointer and keyboard share the same row actions.
use super::{LEVELS, rect};
use alloc::sync::Arc;
use yarixos_gfx::{Canvas, Color, Font, GlyphCache, Point, TextStyle, draw_text};
use yarixos_rt::{
    fs,
    sync::{Condvar, Mutex},
    thread,
};

pub const MAPS: [&str; LEVELS.len()] = ["Red Gorge", "Block 17", "Freight Hall"];
pub const MODES: [&str; 3] = ["Elimination", "Deathmatch", "Free exploration"];
pub const SCALES: [u8; 3] = [100, 75, 50];
const FILE: &str = "/data/vibestrike.cfg";
#[derive(Clone, Copy, PartialEq)]
pub struct Options {
    pub mode: usize,
    pub map: usize,
    pub scale: usize,
    pub slow: bool,
    pub stats: bool,
    pub mute: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            mode: 1,
            map: 0,
            scale: 0,
            slow: false,
            stats: false,
            mute: false,
        }
    }
}
impl Options {
    pub fn load() -> Self {
        let mut data = [0; 7];
        if fs::File::open(FILE)
            .and_then(|f| f.read_exact(&mut data))
            .is_ok()
        {
            let [1, _, l, s, f, t, a] = data else {
                return Self::default();
            };
            if (l as usize) < MAPS.len() && (s as usize) < SCALES.len() {
                return Self {
                    mode: Self::default().mode,
                    map: l as usize,
                    scale: s as usize,
                    slow: f != 0,
                    stats: t != 0,
                    mute: a != 0,
                };
            }
        }
        Self::default()
    }
    fn save(self) {
        if let Err(e) = fs::write_atomic(
            FILE,
            [
                1,
                1, // Reserved former mode byte. Always launch into Deathmatch.
                self.map as u8,
                self.scale as u8,
                self.slow as u8,
                self.stats as u8,
                self.mute as u8,
            ],
        ) {
            yarixos_rt::println!("vibestrike: settings unavailable: {e}");
        }
    }
}
// Coalesce changes and flush the last pending write on exit.
#[derive(Default)]
struct Pending {
    next: Option<Options>,
    stop: bool,
}
pub struct Writer {
    state: Arc<(Mutex<Pending>, Condvar)>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Writer {
    pub fn new() -> yarixos_rt::Result<Self> {
        let state = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let s = state.clone();
        let worker = thread::spawn(move || {
            loop {
                let mut p = s.0.lock();
                while p.next.is_none() && !p.stop {
                    p = s.1.wait(p)
                }
                let Some(options) = p.next.take() else { break };
                drop(p);
                options.save()
            }
        })?;
        Ok(Self {
            state,
            worker: Some(worker),
        })
    }
    pub fn queue(&self, opt: Options) {
        self.state.0.lock().next = Some(opt);
        self.state.1.notify_one();
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.state.0.lock().stop = true;
        self.state.1.notify_one();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
pub struct Menu {
    pub row: usize,
    pub options: Options,
    pub size: (i32, i32),
}
pub const QUIT: usize = 8;
impl Menu {
    fn layout(&self) -> (i32, i32, i32) {
        let (w, h) = self.size;
        (
            (w - 860).max(32) / 2,
            (h - 490).max(8) / 2,
            ((h - 116) / 9).clamp(24, 40),
        )
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let (left, top, step) = self.layout();
        let dy = y - top - 89;
        (dy >= 0 && dy < 9 * step && (left..left + 360).contains(&x))
            .then_some((dy / step).max(0) as usize)
    }
    pub fn change(&mut self, dir: usize) {
        let o = &mut self.options;
        match self.row {
            1 => o.mode = (o.mode + dir) % MODES.len(),
            2 => o.map = (o.map + dir) % MAPS.len(),
            3 => o.scale = (o.scale + dir) % SCALES.len(),
            4 => o.slow ^= true,
            5 => o.stats ^= true,
            6 => o.mute ^= true,
            _ => {}
        }
    }
    pub fn draw(&mut self, c: &mut Canvas, font: &Font, glyphs: &mut GlyphCache, resume: bool) {
        let b = c.bounds();
        self.size = (b.w, b.h);
        let (x, y, step) = self.layout();
        let o = self.options;
        c.fill_rect_copy(b, Color(0xff19201e));
        let paper = 0xffe3e6d3;
        let amber = 0xffffc263;
        let muted = 0xffacb9a5;
        let mut label = |c: &mut Canvas, x, y, size, col, s: &str| {
            draw_text(
                c,
                glyphs,
                &TextStyle::new(font, size, Color(col)),
                Point::new(x, y),
                s,
            );
        };
        label(c, x, y + 36, 40., paper, "VIBE STRIKE");
        label(
            c,
            x,
            y + 65,
            15.,
            amber,
            if resume {
                "PAUSED    /    MATCH SETUP"
            } else {
                "LOCAL PLAY    /    MATCH SETUP"
            },
        );
        let rows = [
            (
                if resume { "Resume" } else { "Start match" },
                if resume { "Esc" } else { "Enter" },
            ),
            ("Mode", MODES[o.mode]),
            ("Map", MAPS[o.map]),
            ("Render scale", ["100%", "75%", "50%"][o.scale]),
            ("Frame limit", if o.slow { "30 FPS" } else { "60 FPS" }),
            (
                "Performance",
                if o.stats { "FPS + frame time" } else { "Off" },
            ),
            ("Music", if o.mute { "Off" } else { "On" }),
            (
                if resume {
                    "Start new match"
                } else {
                    "Toggle fullscreen"
                },
                "",
            ),
            ("Quit", if resume { "" } else { "Esc" }),
        ];
        for (i, (name, value)) in rows.iter().enumerate() {
            let top = y + 89 + i as i32 * step;
            let selected = i == self.row;
            rect(
                c,
                x,
                top,
                360,
                step - 2,
                if selected { 0x56624c } else { 0x2b342e },
            );
            if selected {
                rect(c, x, top, 4, step - 2, 0xffc263);
            }
            label(c, x + 15, top + step / 2 + 5, 17., paper, name);
            label(
                c,
                x + 161,
                top + step / 2 + 5,
                16.,
                if selected { amber } else { muted },
                value,
            );
        }
        if b.w < x + 815 {
            return;
        }
        let r = x + 402;
        label(c, r, y + 64, 24., paper, MAPS[o.map]);
        let level = &LEVELS[o.map];
        let tile =
            (420 / level.rows[0].len() as i32).min((step * 6 - 10) / level.rows.len() as i32);
        for (j, row) in level.rows.iter().enumerate() {
            for (i, &v) in row.iter().enumerate() {
                let a = r + i as i32 * tile;
                let b = y + 89 + j as i32 * tile;
                rect(
                    c,
                    a,
                    b,
                    tile - 1,
                    tile - 1,
                    match v {
                        b'.' => 0x73816b,
                        b'H' => 0xa98a57,
                        _ => 0x344039,
                    },
                );
                if (i, j) == (1, 3) {
                    rect(c, a + 2, b + 2, tile - 4, tile - 4, 0xffc263);
                }
            }
        }
        let base = y + 89 + step * 6;
        label(c, r, base + 7, 18., amber, MODES[o.mode]);
        label(
            c,
            r,
            base + 31,
            16.,
            paper,
            [
                "Clear all patrols in one life.",
                "You vs bots. First to 10 wins. Both sides respawn.",
                "Explore at your own pace. No enemies or timer limit.",
            ][o.mode],
        );
        label(
            c,
            r,
            base + 60,
            15.,
            muted,
            "WASD   Move     Ctrl / C   Crouch     RMB   Zoom",
        );
        label(
            c,
            r,
            base + 82,
            15.,
            muted,
            "LMB   Fire     R   Reload     Esc   Menu     F11   Fullscreen",
        );
        label(
            c,
            x,
            y + 89 + 9 * step + 21,
            15.,
            muted,
            "Arrows to select and change     /     Enter to confirm     /     Click a setting to cycle",
        );
    }
}
