#![no_std]
#![no_main]
extern crate alloc;

use alloc::{format, string::String};
use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog};
use yarixos_rt::process::Command;
use yarix_sdk::prelude::*;

yarix_sdk::entry!(main);

#[derive(Clone)]
enum Msg {
    Open,
    Sample,
    Chosen(Option<String>),
    Dialog(DialogMsg),
}

impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Self {
        Self::Dialog(m)
    }
}

struct Player {
    dialogs: Dialogs<Msg>,
    status: WidgetId,
}

impl Player {
    fn new(ui: &mut Ui<Msg>, _: &Context<Msg>) -> Self {
        let mut status = WidgetId::NONE;
        ui.build(|b| {
            b.column().fill().padding(16).spacing(10).children(|b| {
                b.button("Open video…").default_button().on_click(Msg::Open);
                b.button("Play sample").on_click(Msg::Sample);
                b.label("").bind(&mut status);
            });
        });
        Self {
            dialogs: Dialogs::new(),
            status,
        }
    }

    fn play(&self, ui: &mut Ui<Msg>, path: &str) {
        match Command::new("/bin/player").arg(path).spawn() {
            Ok(_) => ui.close(),
            Err(e) => ui.set_text(self.status, &format!("Could not start playback ({e:?})")),
        }
    }
}

impl App for Player {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Open => self.dialogs.file(
                ui,
                FileDialog::open()
                    .title("Open video")
                    .filter("MP4 video", &["mp4"]),
                Msg::Chosen,
            ),
            Msg::Sample => self.play(ui, "/examples/media/flower.mp4"),
            Msg::Chosen(Some(path)) => self.play(ui, &path),
            Msg::Chosen(None) => {}
            Msg::Dialog(m) => self.dialogs.update(ui, m),
        }
    }
}

fn main() -> i32 {
    if let Some(path) = yarixos_rt::process::args().nth(1) {
        return if Command::new("/bin/player").arg(path).spawn().is_ok() {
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
