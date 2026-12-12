#![no_std]
#![no_main]
extern crate alloc;

use alloc::{format, vec, vec::Vec};
use yarixos_rt::{
    Error, Handle,
    abi::{obj, signals},
    channel::Channel,
    process,
};
use yarix_sdk::{
    prelude::*,
    ui::{Column, ListItem, VecModel},
};
yarix_sdk::entry!(main);

#[derive(Clone)]
enum Msg {
    Toggle,
    Clear,
    Ready,
}

struct Monitor {
    cx: Context<Msg>,
    resource: Option<Handle>,
    stream: Option<(Channel, yarixos_app::SourceId)>,
    list: WidgetId,
    toggle: WidgetId,
    status: WidgetId,
    missed: u64,
}

impl Monitor {
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut app = Self {
            cx: cx.clone(),
            resource: process::take_startup_handle_of_type(obj::RESOURCE),
            stream: None,
            list: WidgetId::NONE,
            toggle: WidgetId::NONE,
            status: WidgetId::NONE,
            missed: 0,
        };
        ui.build(|b| {
            b.column().fill().padding(12).spacing(8).children(|b| {
                b.row().spacing(8).children(|b| {
                    b.label("").fill().bind(&mut app.status);
                    b.button("Start")
                        .on_click(Msg::Toggle)
                        .bind(&mut app.toggle);
                    b.button("Clear").on_click(Msg::Clear);
                });
                b.list(VecModel::new())
                    .header(true)
                    .fill()
                    .columns(vec![
                        Column::fixed("Uptime (ms)", 100),
                        Column::fixed("PID", 58),
                        Column::fixed("Process", 98),
                        Column::fixed("Operation", 102),
                        Column::fixed("Bytes", 70),
                        Column::flex("Path", 1),
                    ])
                    .bind(&mut app.list);
            });
        });
        app.update(ui, Msg::Toggle);
        app
    }

    fn stop(&mut self, ui: &mut Ui<Msg>, reason: &str) {
        if let Some((_, watch)) = self.stream.take() {
            self.cx.cancel(watch);
        }
        ui.set_text(self.status, reason);
        ui.set_text(self.toggle, "Start");
    }

    fn drain(&mut self, ui: &mut Ui<Msg>) {
        let Some((ch, _)) = &self.stream else { return };
        let (mut buf, mut handles) = (Vec::new(), Vec::new());
        let mut batch = Vec::new();
        for _ in 0..32 {
            match ch.read(&mut buf, &mut handles) {
                Ok(()) => {}
                Err(Error::SHOULD_WAIT) => break,
                Err(_) => {
                    self.stop(ui, "Stream closed");
                    break;
                }
            }
            let Ok(line) = core::str::from_utf8(&buf) else {
                continue;
            };
            let mut fields = line.splitn(7, '\t');
            let (Some(lost), Some(time), Some(pid), Some(op), Some(bytes), Some(name), Some(path)) = (
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
            ) else {
                continue;
            };
            self.missed = self.missed.saturating_add(lost.parse().unwrap_or(0));
            batch.push(
                ListItem::new(time)
                    .cell(pid)
                    .cell(name)
                    .cell(op)
                    .cell(bytes)
                    .cell(path),
            );
        }
        if batch.is_empty() {
            return;
        }
        let Some(model) = ui.list_model_mut::<VecModel>(self.list) else {
            return;
        };
        model.items.truncate(256 - batch.len());
        model.items.splice(0..0, batch.into_iter().rev());
        let count = model.items.len();
        if self.stream.is_some() {
            ui.set_text(
                self.status,
                &format!("Live · {} recent events · {} dropped", count, self.missed),
            );
        }
    }
}

impl App for Monitor {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Toggle if self.stream.is_some() => self.stop(ui, "Stopped"),
            Msg::Toggle => {
                let result = self
                    .resource
                    .as_ref()
                    .ok_or(Error::ACCESS)
                    .and_then(yarixos_rt::sys::file_activity)
                    .and_then(|ch| {
                        let id =
                            self.cx
                                .watch(&ch, signals::READABLE | signals::PEER_CLOSED, |_| {
                                    Msg::Ready
                                })?;
                        Ok((ch, id))
                    });
                match result {
                    Ok(stream) => {
                        self.stream = Some(stream);
                        ui.set_text(self.toggle, "Stop");
                        ui.set_text(self.status, "Live · waiting for activity");
                    }
                    Err(Error::ACCESS) => {
                        ui.set_text(self.status, "Open File Activity from the desktop launcher")
                    }
                    Err(Error::BUSY) => ui.set_text(
                        self.status,
                        "Another window is monitoring. Stop it and retry.",
                    ),
                    Err(e) => ui.set_text(self.status, &format!("Cannot start capture ({e:?})")),
                }
            }
            Msg::Ready => self.drain(ui),
            Msg::Clear => {
                self.missed = 0;
                ui.set_list_model(self.list, VecModel::new());
                ui.set_text(
                    self.status,
                    if self.stream.is_some() {
                        "Live · waiting for activity"
                    } else {
                        "Stopped"
                    },
                );
            }
        }
    }
}

fn main() -> i32 {
    run(
        WindowOptions::new("File Activity", 920, 450).app("File Activity", Icon::Eye),
        Monitor::build,
    )
}
