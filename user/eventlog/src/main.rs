#![no_std]
#![no_main]

extern crate alloc;
use alloc::{format, string::String, vec, vec::Vec};

use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog, MessageBox};
use yarix_sdk::{
    prelude::*,
    ui::{Column, Key, ListItem, VecModel},
};
yarix_sdk::entry!(main);

type Rows = Vec<(String, String)>;

fn message(line: &str) -> &str {
    line.strip_prefix("[+").and_then(|s| s.split_once("ms] "))
        .filter(|(ms, _)| ms.parse::<u64>().is_ok()).map_or(line, |(_, text)| text)
}

// Older guests recorded the PID without an executable name.
fn linux_call(line: &str) -> Option<(u64, &str, bool)> {
    let (pid, rest) = message(line).strip_prefix("linuxrun pid=")?.split_once(' ')?;
    let (image, call) = rest
        .strip_prefix("image=")
        .and_then(|s| s.split_once('\t'))
        .unwrap_or(("", rest));
    let (_, args) = call.split_once(" arg0=")?;
    // Classify the result suffix, even when a filename contains "error" or "fail".
    let failed = args
        .rsplit_once(" error errno=")
        .is_some_and(|(_, suffix)| {
            suffix.split_once(' ').is_some_and(|(errno, reason)| {
                errno.parse::<u32>().is_ok() && reason.starts_with('(') && reason.ends_with(')')
            })
        });
    Some((pid.parse().ok()?, image, failed))
}

fn snapshot(file: bool) -> Rows {
    let result = if file {
        (move || {
            let f = yarixos_rt::fs::File::open("/data/log/system.log")?;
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
        yarixos_rt::sysinfo::event_log()
    };
    match result {
        Ok((_, bytes)) => String::from_utf8_lossy(&bytes)
            .lines()
            .rev()
            .map(|s| {
                let text = message(s).to_ascii_lowercase();
                let level = if let Some((_, _, failed)) = linux_call(s) {
                    if failed { "Error" } else { "Info" }
                } else if text.starts_with("[info]") {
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
            .collect(),
        Err(e) => vec![("Error".into(), format!("Cannot read event log: {e:?}"))],
    }
}

#[derive(Clone)]
enum Msg {
    SaveAs,
    SavePath(Option<String>),
    Saved(yarixos_rt::Result<()>),
    Dialog(DialogMsg),
    Dismiss,
    Changed,
    Live,
    File,
    Filter,
    Process(usize),
    Refresh,
    Loaded(yarixos_rt::Result<Rows>),
}
impl From<DialogMsg> for Msg {
    fn from(message: DialogMsg) -> Self { Self::Dialog(message) }
}
struct LogViewer {
    dialogs: Dialogs<Msg>,
    visible_rows: Vec<usize>,
    export: Option<String>,
    cx: Context<Msg>,
    table: WidgetId,
    picker: WidgetId,
    processes: Vec<(u64, String)>,
    selection: usize,
    rows: Rows,
    refresh: WidgetId,
    status: WidgetId,
    loading: bool,
    file: bool,
    failures: bool,
    pending: bool,
    watch: Option<yarixos_rt::sysinfo::LogWatch>,
}
impl LogViewer {
    fn render(&mut self, ui: &mut Ui<Msg>) {
        let selected = self
            .selection
            .checked_sub(2)
            .and_then(|i| self.processes.get(i))
            .cloned();
        let mut processes = alloc::collections::BTreeMap::new();
        let mut items = Vec::new();
        let mut current_boot = true;
        self.visible_rows.clear();
        for (index, (level, line)) in self.rows.iter().enumerate() {
            if message(line) == "--- YarixOS boot ---" {
                current_boot = false;
            }
            let call = linux_call(line);
            if let Some((pid, image, _)) = call.filter(|_| current_boot) {
                processes.entry(pid).or_insert_with(|| String::from(image));
            }
            if self.selection != 0 {
                let Some((pid, _, failed)) = call else {
                    continue;
                };
                if selected
                    .as_ref()
                    .is_some_and(|(id, _)| !current_boot || *id != pid)
                    || self.failures && !failed
                {
                    continue;
                }
            } else if self.failures && level != "Warning" && level != "Error" {
                continue;
            }
            let body = message(line);
            let time = line.strip_suffix(body).unwrap_or("").trim().trim_matches(['[', ']']);
            self.visible_rows.push(index);
            items.push(ListItem::new(time).cell(level).cell(body));
        }
        // Keep a selected PID stable when its last event scrolls out of the ring.
        if let Some((id, image)) = &selected {
            processes.entry(*id).or_insert_with(|| image.clone());
        }
        let processes: Vec<_> = processes.into_iter().collect();
        if processes != self.processes {
            self.processes = processes;
            let mut labels = vec![
                String::from("All events"),
                String::from("All linuxrun calls"),
            ];
            labels.extend(
                self.processes
                    .iter()
                    .map(|(pid, image)| format!("{image} (PID {pid})")),
            );
            ui.set_items(
                self.picker,
                &labels.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            if let Some((id, _)) = selected {
                self.selection = self
                    .processes
                    .iter()
                    .position(|(pid, _)| *pid == id)
                    .unwrap()
                    + 2;
            }
            ui.set_selected(self.picker, Some(self.selection));
        }
        ui.set_text(
            self.status,
            &format!(
                "{} · {} · {} {}",
                if self.file { "Log file" } else { "Live" },
                if self.failures {
                    "Failures only"
                } else {
                    "All results"
                },
                items.len(),
                if items.len() == 1 { "row" } else { "rows" }
            ),
        );
        ui.set_list_model(self.table, VecModel { items });
    }
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut app = Self {
            dialogs: Dialogs::new(),
            visible_rows: Vec::new(),
            export: None,
            cx: cx.clone(),
            table: WidgetId::NONE,
            picker: WidgetId::NONE,
            processes: Vec::new(),
            selection: 0,
            rows: Vec::new(),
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

                    b.button("Refresh")
                        .script_id("refresh")
                        .on_click(Msg::Refresh)
                        .bind(&mut app.refresh);
                    b.button("Save As…").script_id("save-as").on_click(Msg::SaveAs);
                    b.caption("").script_id("status").bind(&mut app.status);
                });
                b.row().spacing(8).children(|b| {
                    b.dropdown(&["All events", "All linuxrun calls"], 0)
                        .script_id("process")
                        .on_select(Msg::Process)
                        .bind(&mut app.picker);
                    b.button("Failures only")
                        .script_id("failures")
                        .on_click(Msg::Filter);
                });
                b.list(VecModel::new())
                    .columns(vec![
                        Column::fixed("Since boot", 112),
                        Column::fixed("Level", 80),
                        Column::flex("Event · newest first", 1),
                    ])
                    .header(true)
                    .fill()
                    .script_id("events")
                    .bind(&mut app.table);
            });
        });
        ui.on_key(|key, mods, _| (mods.ctrl && mods.shift && matches!(key, Key::Char('s' | 'S'))).then_some(Msg::SaveAs));
        if let Ok(w) = yarixos_rt::sysinfo::LogWatch::new()
            && cx
                .watch(&w, yarixos_rt::abi::signals::SIGNALED, |_| Msg::Changed)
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

        match msg {
            Msg::SaveAs => {
                use core::fmt::Write;
                let mut text = String::from("Since boot  Level  Event (newest first)\n");
                for &i in &self.visible_rows {
                    let (level, line) = &self.rows[i];
                    let body = message(line);
                    let _ = writeln!(text, "{}  {level}  {body}", line.strip_suffix(body).unwrap_or("").trim());
                }
                self.export = Some(text);
                self.dialogs.file(ui, FileDialog::save("system-log.txt").dir("/data/home").title("Save log view"), Msg::SavePath);
            }
            Msg::SavePath(path) => {
                if let (Some(path), Some(text)) = (path, self.export.take()) {
                    if let Err(e) = self.cx.background(move || yarixos_rt::fs::write_atomic(&path, text), |r| Msg::Saved(r.and_then(|v| v))) {
                        self.update(ui, Msg::Saved(Err(e)));
                    }
                }
            }
            Msg::Saved(Err(e)) => self.dialogs.message(ui, MessageBox::new("Save log view", &format!("Could not save the log ({e}).")).cancel("Close"), |_| Msg::Dismiss),
            Msg::Dialog(m) => self.dialogs.update(ui, m),
            Msg::Process(index) if index < self.processes.len() + 2 => {
                self.selection = index;
                self.render(ui);
            }
            Msg::Filter => {
                self.failures = !self.failures;
                self.render(ui);
            }
            Msg::Live | Msg::File => {
                match msg {
                    Msg::Live => self.file = false,
                    Msg::File => self.file = true,
                    _ => unreachable!(),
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
            Msg::Refresh if !self.loading => {
                match self.cx.background(move || snapshot(file), Msg::Loaded) {
                    Ok(_) => {
                        self.loading = true;
                        ui.set_enabled(self.refresh, false);
                        if self.rows.is_empty() {
                            ui.set_text(self.status, "Reading events…");
                        }
                    }
                    Err(e) => ui.set_text(self.status, &format!("Cannot start refresh ({e:?})")),
                }
            }
            Msg::Loaded(result) => {
                self.loading = false;

                ui.set_enabled(self.refresh, true);
                match result {
                    Ok(rows) => {
                        self.rows = rows;
                        self.render(ui);
                    }
                    Err(e) => ui.set_text(self.status, &format!("Cannot refresh events ({e:?})")),
                }
                if core::mem::take(&mut self.pending) {
                    self.update(ui, Msg::Refresh);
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
