#![no_std]
#![no_main]

extern crate alloc;
use alloc::{format, string::String, vec, vec::Vec};

use yarix_sdk::{
    prelude::*,
    ui::{Column, ListItem, VecModel},
};
yarix_sdk::entry!(main);

type Rows = Vec<(String, String)>;

fn snapshot(file: bool, failures: bool) -> Rows {
    let result = if file {
        (move || {
            let f = vibe_rt::fs::File::open("/data/log/system.log")?;
            let len = f.metadata()?.size;
            let mut bytes = vec![0; len.min(65536) as usize];
            let start = len - bytes.len() as u64;
            let mut n = 0;
            while n < bytes.len() {
                let got = f.read_at(&mut bytes[n..], start + n as u64)?;
                if got == 0 {
                    break;
                }
                n += got;
            }
            bytes.truncate(n);
            Ok((len, bytes))
        })()
    } else {
        vibe_rt::sysinfo::event_log()
    };
    match result {
        Ok((_, bytes)) => String::from_utf8_lossy(&bytes)
            .lines()
            .rev()
            .map(|s| {
                let text = s.to_ascii_lowercase();
                let level = if text.starts_with("[info]") {
                    "Info"
                } else if ["error", "fail", "panic", "fault", "cannot"]
                    .iter()
                    .any(|v| text.contains(v))
                {
                    "Error"
                } else if text.contains("warn") || text.contains("no media") {
                    "Warning"
                } else {
                    "Info"
                };
                (String::from(level), String::from(s))
            })
            .filter(|(level, _)| !failures || level == "Error" || level == "Warning")
            .collect(),
        Err(e) => vec![("Error".into(), format!("Cannot read event log: {e:?}"))],
    }
}

#[derive(Clone)]
enum Msg {
    Changed,
    Live,
    File,
    Filter,
    Refresh,
    Loaded(vibe_rt::Result<Rows>),
}
struct LogViewer {
    cx: Context<Msg>,
    table: WidgetId,
    refresh: WidgetId,
    status: WidgetId,
    loading: bool,
    file: bool,
    failures: bool,
    pending: bool,
    watch: Option<vibe_rt::sysinfo::LogWatch>,
}
impl LogViewer {
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut app = Self {
            cx: cx.clone(),
            table: WidgetId::NONE,
            refresh: WidgetId::NONE,
            status: WidgetId::NONE,
            loading: false,
            file: false,
            failures: false,
            pending: false,
            watch: None,
        };
        ui.build(|b| {
            b.column().fill().padding(14).spacing(8).children(|b| {
                b.row().spacing(10).children(|b| {
                    b.button("Live").on_click(Msg::Live);
                    b.button("Log file").on_click(Msg::File);
                    b.button("Toggle warnings/errors").on_click(Msg::Filter);
                    b.button("Refresh")
                        .script_id("refresh")
                        .on_click(Msg::Refresh)
                        .bind(&mut app.refresh);
                    b.caption("").bind(&mut app.status);
                });
                b.list(VecModel::new())
                    .columns(vec![
                        Column::fixed("Level", 80),
                        Column::flex("Event · newest first", 1),
                    ])
                    .header(true)
                    .fill()
                    .script_id("events")
                    .bind(&mut app.table);
            });
        });
        if let Ok(w) = vibe_rt::sysinfo::LogWatch::new()
            && cx
                .watch(&w, vibe_rt::abi::signals::SIGNALED, |_| Msg::Changed)
                .is_ok()
        {
            app.watch = Some(w);
        }
        app.update(ui, Msg::Refresh);
        app
    }
}
impl App for LogViewer {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        let file = self.file;
        let failures = self.failures;
        match msg {
            Msg::Live | Msg::File | Msg::Filter => {
                match msg {
                    Msg::Live => self.file = false,
                    Msg::File => self.file = true,
                    _ => self.failures = !self.failures,
                }
                if self.loading {
                    self.pending = true
                } else {
                    self.update(ui, Msg::Refresh)
                }
            }
            Msg::Changed => {
                if let Some(w) = &self.watch {
                    let _ = w.acknowledge();
                }
                if self.loading {
                    self.pending = true;
                } else {
                    self.update(ui, Msg::Refresh);
                }
            }
            Msg::Refresh if !self.loading => match self
                .cx
                .background(move || snapshot(file, failures), Msg::Loaded)
            {
                Ok(_) => {
                    self.loading = true;
                    ui.set_enabled(self.refresh, false);
                    ui.set_text(self.status, "Reading events…");
                }
                Err(e) => ui.set_text(self.status, &format!("Cannot start refresh ({e:?})")),
            },
            Msg::Loaded(result) => {
                self.loading = false;
                if core::mem::take(&mut self.pending) {
                    self.update(ui, Msg::Refresh);
                    return;
                }
                ui.set_enabled(self.refresh, true);
                match result {
                    Ok(rows) => {
                        let items = rows
                            .into_iter()
                            .map(|(k, v)| ListItem::new(&k).cell(&v))
                            .collect();
                        ui.set_list_model(self.table, VecModel { items });
                        ui.set_text(
                            self.status,
                            &format!(
                                "{} · {}",
                                if file { "File (latest 64 KiB)" } else { "Live" },
                                if failures {
                                    "Warnings and errors"
                                } else {
                                    "All events"
                                }
                            ),
                        );
                    }
                    Err(e) => ui.set_text(self.status, &format!("Cannot refresh events ({e:?})")),
                }
            }
            _ => (),
        }
    }
}
fn main() -> i32 {
    run(
        WindowOptions::new("System Log", 640, 450)
            .min_size(420, 280)
            .app("System Log", Icon::Cpu)
            .open_functions(),
        LogViewer::build,
    )
}
