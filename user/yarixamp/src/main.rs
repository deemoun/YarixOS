#![no_std]
#![no_main]
extern crate alloc;

mod skin;

use alloc::{format, string::String, vec::Vec};
use yarix_sdk::dialogs::{DialogMsg, Dialogs, FileDialog};
use yarix_sdk::media::{
    self, MP3_RATES as RATES, Playback, State,
    eq::{Mix, PRESETS, Preset},
};
use yarix_sdk::{
    prelude::*,
    ui::{CanvasEvent, Color, Key, MenuItem, MouseButton, Point},
};
yarix_sdk::entry!(main);

#[derive(Clone)]
enum Msg {
    Canvas(CanvasEvent),
    Dialog(DialogMsg),
    Add(Option<String>),
    Save(Option<String>),
    End(u64, media::Result),
    Converted(media::Result),
    Tick(u64),
    Shortcut(Key),
    Close,
    Preset(Preset),
}
impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Self {
        Self::Dialog(m)
    }
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

struct Amp {
    cx: Context<Msg>,
    dialogs: Dialogs<Msg>,
    canvas: WidgetId,
    tracks: Vec<String>,
    index: usize,
    first: usize,
    current: Option<Playback>,
    generation: u64,
    timer: Option<yarix_sdk::SourceId>,
    mix: Mix,
    repeat: bool,
    shuffle: bool,
    rate: usize,
    status: &'static str,
    converting: bool,
    pending: Option<(String, u32)>,
    drag: Option<usize>,
}
impl Amp {
    fn new(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut canvas = WidgetId::NONE;
        ui.build(|b| {
            b.canvas(Color::TRANSPARENT)
                .fill()
                .bind(&mut canvas)
                .on_event(Msg::Canvas);
        });
        ui.on_close_requested(Msg::Close);
        ui.on_key(|key, _, _| match key {
            Key::Char(' ') | Key::Left | Key::Right => Some(Msg::Shortcut(key)),
            _ => None,
        });
        let tracks = yarix_sdk::args().skip(1).map(String::from).collect();
        let mut app = Self {
            cx: cx.clone(),
            dialogs: Dialogs::new(),
            canvas,
            tracks,
            index: 0,
            first: 0,
            current: None,
            generation: 0,
            timer: None,
            mix: Mix {
                volume: 85,
                ..Mix::default()
            },
            repeat: false,
            shuffle: false,
            rate: 0,
            status: "Ready",
            converting: false,
            pending: None,
            drag: None,
        };
        if !app.tracks.is_empty() {
            app.play(ui, 0);
        }
        app
    }
    fn meter(&mut self, active: bool) {
        if let Some(id) = self.timer.take() {
            self.cx.cancel(id);
        }
        if active {
            self.timer = Some(self.cx.every_visible(100, Msg::Tick(self.generation)));
        }
    }
    fn stop(&mut self) {
        self.meter(false);
        self.current = None;
        self.generation += 1;
        self.status = "Stopped";
    }
    fn play(&mut self, ui: &mut Ui<Msg>, start: u64) {
        if self.tracks.is_empty() {
            self.add(ui);
            return;
        }
        self.stop();
        self.first = self.first.min(self.index).max(self.index.saturating_sub(4));
        let id = self.generation;
        let Ok(player) = Playback::start(
            &self.cx,
            &self.tracks[self.index],
            start,
            self.mix,
            move |r| Msg::End(id, r),
        ) else {
            self.status = "Cannot start playback";
            return;
        };
        self.current = Some(player);
        self.status = "Playing";
        self.meter(true);
    }
    fn toggle(&mut self, ui: &mut Ui<Msg>) {
        if let Some(c) = &self.current {
            let paused = !c.state().paused;
            c.set_paused(paused);
            self.status = if paused { "Paused" } else { "Playing" };
            self.meter(!paused);
        } else {
            self.play(ui, 0);
        }
    }
    fn step(&mut self, ui: &mut Ui<Msg>, back: bool, auto: bool) {
        let n = self.tracks.len();
        if n == 0 {
            return;
        }
        if back {
            self.index = (self.index + n - 1) % n;
        } else if self.shuffle && n > 1 {
            self.index = (self.index + 1 + self.cx.now_ms() as usize % (n - 1)) % n;
        } else if auto && self.index + 1 == n && !self.repeat {
            self.stop();
            self.status = "Finished";
            return;
        } else {
            self.index = (self.index + 1) % n;
        }
        self.play(ui, 0);
    }
    fn add(&mut self, ui: &mut Ui<Msg>) {
        self.dialogs
            .file(ui, media::Kind::Audio.picker().title("Add audio"), Msg::Add);
    }
    fn convert(&mut self, ui: &mut Ui<Msg>) {
        if self.converting {
            return;
        }
        if let Some(path) = self.tracks.get(self.index) {
            self.pending = Some((path.clone(), RATES[self.rate]));
            let file = name(path);
            let stem = file.rsplit_once('.').map_or(file, |p| p.0);
            self.dialogs.file(
                ui,
                FileDialog::save(&format!("{stem}-{}.mp3", RATES[self.rate]))
                    .title("Convert to MP3 • new file")
                    .filter("MP3", &["mp3"]),
                Msg::Save,
            );
        } else {
            self.status = "Add a track first";
        }
    }
    fn adjust(&mut self, x: i32, y: i32) {
        match self.drag {
            Some(10) => self.mix.volume = ((x - 252) * 100 / 204).clamp(0, 100),
            Some(i) => {
                self.mix.bypass = false;
                self.mix.bands[i] = ((254 - y) / 3).clamp(-12, 12);
            }
            None => return,
        }
        self.apply_mix();
    }
    fn apply_mix(&self) {
        if let Some(c) = &self.current {
            c.set_mix(self.mix);
        }
    }
    fn preset(&mut self, preset: Preset) {
        self.mix.bypass = false;
        self.mix.bands = preset.gains;
        self.apply_mix();
    }
    fn click(&mut self, ui: &mut Ui<Msg>, x: i32, y: i32) {
        self.drag = None;
        match (x, y) {
            (244..=466, 65..=89) => self.drag = Some(10),
            (14..=466, 95..=115) => {
                let secs = self.current.as_ref().map_or(0, |c| c.state().seconds);
                if secs > 0 {
                    self.play(ui, ((x - 14) as u64 * secs / 452).min(secs - 1));
                }
            }
            (14..=465, 124..=154) => match (x - 14) / 65 {
                0 => self.step(ui, true, false),
                1 => self.play(ui, 0),
                2 => self.toggle(ui),
                3 => self.stop(),
                4 => self.step(ui, false, false),
                5 => self.shuffle = !self.shuffle,
                _ => self.repeat = !self.repeat,
            },
            (128..=190, 172..=198) => {
                self.mix.bypass = !self.mix.bypass;
                self.apply_mix();
            }
            (200..=389, 172..=198) => {
                let items = PRESETS
                    .iter()
                    .map(|&p| MenuItem::new(p.name, Msg::Preset(p)))
                    .collect();
                ui.popup_menu(Point::new(ui.px(200), ui.px(200)), items, None);
            }
            (400..=465, 172..=198) => self.preset(PRESETS[0]),
            (16..=465, 208..=300) => self.drag = Some(((x - 16) / 45) as usize),
            (350..=406, 334..=358) => self.first = self.first.saturating_sub(5),
            (410..=466, 334..=358) => {
                self.first = (self.first + 5).min(self.tracks.len().saturating_sub(5))
            }
            (14..=466, 366..=475) => {
                let row = self.first + (y - 366) as usize / 22;
                if row < self.tracks.len() {
                    self.index = row;
                    self.play(ui, 0);
                }
            }
            (14..=84, 486..=516) => self.add(ui),
            (90..=172, 486..=516) if !self.tracks.is_empty() => {
                self.stop();
                self.tracks.remove(self.index);
                self.index = self.index.min(self.tracks.len().saturating_sub(1));
                self.first = self.first.min(self.index);
            }
            (179..=320, 486..=516) => self.rate = (self.rate + 1) % RATES.len(),
            (327..=466, 486..=516) => self.convert(ui),
            _ => {}
        }
        self.adjust(x, y);
    }
}
impl App for Amp {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        let scale = ui.scale();
        match msg {
            Msg::Preset(p) => self.preset(p),
            Msg::Close if self.converting => self.status = "Wait for conversion to finish",
            Msg::Close => {
                self.stop();
                ui.close();
                return;
            }
            Msg::Shortcut(_) if self.dialogs.is_open() => return,
            Msg::Shortcut(Key::Char(' ')) => self.toggle(ui),
            Msg::Shortcut(Key::Left) => self.step(ui, true, false),
            Msg::Shortcut(Key::Right) => self.step(ui, false, false),
            Msg::Dialog(m) => self.dialogs.update(ui, m),
            Msg::Canvas(e) => match e {
                CanvasEvent::PointerDown {
                    pos,
                    button: MouseButton::Left,
                    ..
                } => self.click(ui, scale.logical(pos.x), scale.logical(pos.y)),
                CanvasEvent::PointerMove {
                    pos,
                    dragging: true,
                } => self.adjust(scale.logical(pos.x), scale.logical(pos.y)),
                CanvasEvent::PointerUp { .. } => self.drag = None,
                CanvasEvent::Resized(_) => {}
                _ => return,
            },
            Msg::Add(Some(path)) => {
                self.tracks.push(path);
                if self.current.is_none() {
                    self.index = self.tracks.len() - 1;
                    self.play(ui, 0);
                }
            }
            Msg::Save(None) => self.pending = None,
            Msg::Save(Some(mut dest)) => {
                if !dest.to_ascii_lowercase().ends_with(".mp3") {
                    dest.push_str(".mp3");
                }
                let Some((path, rate)) = self.pending.take() else {
                    return;
                };
                self.converting =
                    media::convert_mp3(&self.cx, path, dest, rate, Msg::Converted).is_ok();
                if !self.converting {
                    self.status = "Cannot start conversion";
                }
            }
            Msg::Converted(r) => {
                self.converting = false;
                self.status = r.err().unwrap_or("MP3 saved");
            }
            Msg::End(id, r) if id == self.generation => {
                self.meter(false);
                self.current = None;
                if let Err(e) = r {
                    self.status = e;
                } else {
                    self.step(ui, false, true);
                }
            }
            Msg::Tick(id) if id == self.generation => {
                self.refresh_meter(ui);
                return;
            }
            _ => return,
        }
        self.draw(ui);
    }
}
fn main() -> i32 {
    run(
        WindowOptions::new("YarixAmp", 480, 552)
            .fixed()
            .app("YarixAmp", Icon::Play),
        Amp::new,
    )
}
