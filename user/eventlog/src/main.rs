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

fn w16_event(line: &str) -> Option<(u64, &str, &'static str)> {
    let (pid, rest) = message(line).strip_prefix("w16run pid=")?.split_once(" image=")?;
    let (image, details) = rest.split_once('\t')?;
    let level = match details.split_once(' ')?.0 {
        "Info" => "Info",
        "Warning" => "Warning",
        "Error" => "Error",
        _ => return None,
    };
    Some((pid.parse().ok()?, image, level))
}

const TABS: [&str; 4] = ["All events", "LinuxRun", "W16Run", "Notifications"];

fn notifications() -> bool {
    yarixos_rt::process::args().nth(1) == Some("--notifications")
}

fn notice(line: &str) -> Option<(&'static str, &str)> {
    let body = message(line).strip_prefix("compositor: ")?;
    let level = if body.starts_with("crash ") || body.starts_with("cannot ")
        || body.starts_with("session save failed") {
        "Error"
    } else if ["stalled ", "restart paused", "memory pressure=1", "memory pressure=2",
        "critical memory", "launch queue full", "force close", "too many clients"]
        .iter().any(|p| body.starts_with(p)) {
        "Warning"
    } else if body.starts_with("restored ") || body.starts_with("memory pressure=0")
        || body.starts_with("launched ") {
        "Info"
    } else {
        return None;
    };
    Some((level, body))
}
const PICKERS: [&str; 4] = ["All processes", "All LinuxRun calls", "All W16Run events", "Desktop"];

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
                let level = if let Some((level, _)) = notice(s) { level } else if let Some((_, _, level)) = w16_event(s) { level } else if let Some((_, _, failed)) = linux_call(s) {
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
    ClearNotices,
    Changed,
    Live,
    File,
    Filter,
    Tab(usize),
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
    filter: WidgetId,
    clear: WidgetId,
    dismissed: Option<String>,
    processes: Vec<(u64, String)>,
    tab: usize,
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
            .checked_sub(1)
            .and_then(|i| self.processes.get(i))
            .cloned();
        let mut processes = alloc::collections::BTreeMap::new();
        let mut items = Vec::new();
        let mut current_boot = true;
        self.visible_rows.clear();
        ui.set_visible(self.clear, self.tab == 3 && !self.file);
        ui.set_visible(self.picker, self.tab != 3);
        for (index, (level, line)) in self.rows.iter().enumerate() {
            if message(line) == "--- YarixOS boot ---" {
                current_boot = false;
            }
            let call = match self.tab {
                1 => linux_call(line).map(|(pid,image,_)| (pid,image)),
                2 => w16_event(line).map(|(pid,image,_)| (pid,image)),
                _ => None,
            };
            if let Some((pid, image)) = call.filter(|_| current_boot) {
                processes.entry(pid).or_insert_with(|| String::from(image));
            }
            if self.tab == 3 && !self.file && self.dismissed.as_ref() == Some(line) {
                break;
            }
            if self.tab == 3 && notice(line).is_none()
                || matches!(self.tab, 1 | 2) && call.is_none()
                || selected.as_ref().is_some_and(|(id, _)| !current_boot || call.map(|v| v.0) != Some(*id))
                || self.failures && level != "Warning" && level != "Error"
            {
                continue;
            }
            let body = message(line);
            let time = line.strip_suffix(body).unwrap_or("").trim().trim_matches(['[', ']']);
            self.visible_rows.push(index);
            let mut row = ListItem::new(time).cell(level);
            if self.tab == 3 {
                row = row.cell(notice(line).unwrap().1);
            } else if let (2, Some((pid, image))) = (self.tab, call) {
                let detail = body.split_once('\t').and_then(|(_, s)| s.split_once(' '))
                    .map_or(body, |(_, detail)| detail);
                row = row.cell(&format!("{image} (PID {pid})  ·  {detail}"));
            } else {
                row = row.cell(body);
            }
            items.push(row);
        }
        // Keep a selected PID stable when its last event scrolls out of the ring.
        if let Some((id, image)) = &selected {
            processes.entry(*id).or_insert_with(|| image.clone());
        }
        let processes: Vec<_> = processes.into_iter().collect();
        if processes != self.processes {
            self.processes = processes;
            let mut labels = vec![String::from(PICKERS[self.tab])];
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
                    + 1;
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
            filter: WidgetId::NONE,
            processes: Vec::new(),
            tab: if notifications() { 3 } else { 0 },
            clear: WidgetId::NONE,
            dismissed: None,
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
                b.tabs(&TABS, app.tab).script_id("source").on_select(Msg::Tab);
                b.row().spacing(8).children(|b| {
                    b.dropdown(&[PICKERS[0]], 0)
                        .script_id("process")
                        .on_select(Msg::Process)
                        .bind(&mut app.picker);
                    b.button("Dismiss all").script_id("dismiss").on_click(Msg::ClearNotices).bind(&mut app.clear);
                    b.button("Failures only")
                        .script_id("failures")
                        .on_click(Msg::Filter)
                        .bind(&mut app.filter);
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
        ui.set_visible(app.clear, app.tab == 3);
        ui.set_visible(app.picker, app.tab != 3);
        ui.set_enabled(app.picker, false);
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
            Msg::ClearNotices if self.tab == 3 && !self.file => {
                self.dismissed = self.rows.iter().find(|(_, line)| notice(line).is_some()).map(|(_, line)| line.clone());
                self.render(ui);
            }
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
            Msg::Tab(tab) if tab < TABS.len() => {
                self.tab = tab;
                self.selection = 0;
                self.processes.clear();
                ui.set_items(self.picker, &[PICKERS[tab]]);
                ui.set_selected(self.picker, Some(0));
                ui.set_enabled(self.picker, tab != 0);
                self.render(ui);
            }
            Msg::Process(index) if index <= self.processes.len() => {
                self.selection = index;
                self.render(ui);
            }
            Msg::Filter => {
                self.failures = !self.failures;
                ui.set_text(self.filter, if self.failures { "Show all results" } else { "Failures only" });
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
        WindowOptions::new(if notifications() { "Notification Center" } else { "System Log" }, 850, 500)
            .min_size(420, 280)
            .app("System Log", Icon::Cpu)
            .open_functions(),
        LogViewer::build,
    )
}
