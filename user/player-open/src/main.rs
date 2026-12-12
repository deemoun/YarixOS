#![no_std]
#![no_main]
extern crate alloc;

use alloc::{format, string::String};
const SAMPLE: &str = "/examples/media/flower.mp4";
use yarix_sdk::dialogs::{DialogMsg, Dialogs};
use yarix_sdk::media::{self, Kind};
use yarix_sdk::prelude::*;

yarix_sdk::entry!(main);

#[derive(Clone)]
enum Msg {
    Open,
    Sample,
    Started(media::Result),
    Details(media::Result<media::Info>),
    Chosen(Option<String>),
    Dialog(DialogMsg),
}

impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Self {
        Self::Dialog(m)
    }
}

struct Player {
    cx: Context<Msg>,
    starting: bool,
    dialogs: Dialogs<Msg>,
    status: WidgetId,
}

impl Player {
    fn new(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut status = WidgetId::NONE;
        ui.build(|b| {
            b.column().fill().padding(16).spacing(10).children(|b| {
                b.button("Open video…").default_button().on_click(Msg::Open);
                b.button("Play sample").on_click(Msg::Sample);
                b.label("").bind(&mut status);
            });
        });
        let _ = media::probe(cx, SAMPLE, Msg::Details);
        Self {
            cx: cx.clone(),
            starting: false,
            dialogs: Dialogs::new(),
            status,
        }
    }

    fn play(&mut self, ui: &mut Ui<Msg>, path: &str) {
        if self.starting {
            return;
        }
        self.starting = Kind::Video.open(&self.cx, path, Msg::Started).is_ok();
        ui.set_text(
            self.status,
            if self.starting {
                "Opening…"
            } else {
                "Cannot start media worker"
            },
        );
    }
}

impl App for Player {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Details(Ok(info)) if !self.starting => {
                ui.set_text(
                    self.status,
                    &format!(
                        "Sample   {} × {}   •   {} + {}   •   {} s",
                        info.width,
                        info.height,
                        info.video_codec,
                        info.audio_codec,
                        info.duration_us / 1_000_000
                    ),
                );
            }
            Msg::Details(_) => {}
            Msg::Started(Ok(())) => ui.close(),
            Msg::Started(Err(e)) => {
                self.starting = false;
                ui.set_text(self.status, e);
            }
            Msg::Open => self.dialogs.file(ui, Kind::Video.picker(), Msg::Chosen),
            Msg::Sample => self.play(ui, SAMPLE),
            Msg::Chosen(Some(path)) => self.play(ui, &path),
            Msg::Chosen(None) => {}
            Msg::Dialog(m) => self.dialogs.update(ui, m),
        }
    }
}

fn main() -> i32 {
    if let Some(path) = yarix_sdk::args().nth(1) {
        return if Kind::Video.launch(path).is_ok() {
            0
        } else {
            1
        };
    }
    run(
        WindowOptions::new("Player", 640, 400)
            .min_size(440, 320)
            .app("Player", Icon::Play),
        Player::new,
    )
}
