//! Inspect launch policies and installed packages without inspecting process secrets.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, string::String, vec::Vec};
use yarixos_app::{Context, WindowOptions};
use yarixos_rt::{env, fs, process};
use yarixos_ui::*;
use yarixos_w16::package::{ROOT, Settings, leaf};
yarixos_rt::entry!(main);

#[derive(Clone)]
enum Msg {
    Page(usize),
    Changed,
    Launch(String),
    Status(String),
}
struct Inspector {
    cx: Context<Msg>,
    pages: Vec<WidgetId>,
    query: WidgetId,
    answer: WidgetId,
    status: WidgetId,
    linux: bool,
    apps: Vec<String>,
}
fn translate(path: &str, linux: bool, apps: &[String]) -> String {
    let p = path.trim();
    if p.is_empty() {
        return "Enter a guest path or a YarixOS package path".into();
    }
    if linux {
        return match p {
            "$PATH" => "/linux/bin (default executable search)".into(),
            "$HOME" => "/data/home (default, sandbox may override)".into(),
            "$SHELL" => "/linux/bin/sh".into(),
            "$LD_LIBRARY_PATH" => "/linux/lib (default library search)".into(),
            "$LD_PRELOAD" => "/linux/lib/libyarix-desktop.so".into(),
            "$TERM" => "xterm-256color".into(),
            "/bin/sh" => "/linux/bin/sh when invoked through exec".into(),
            "/lib64/ld-linux-x86-64.so.2" if cfg!(target_arch = "x86_64") => {
                "/linux/lib/ld-linux-x86-64.so.2 (interpreter)".into()
            }
            "/lib/ld-linux-aarch64.so.1" if cfg!(target_arch = "aarch64") => {
                "/linux/lib/ld-linux-aarch64.so.1 (interpreter)".into()
            }
            _ if p.starts_with("/proc/") || p.starts_with("/dev/") || p.starts_with("/sys/") => {
                "Virtual or device path. Support depends on the syscall.".into()
            }
            _ if p.starts_with('/') => {
                format!("{p} in YarixOS VFS, subject to process permissions")
            }
            _ => format!(
                "Relative to the launched process. Inspector cwd is {}",
                env::current_dir()
            ),
        };
    }
    match p.to_ascii_uppercase().as_str() {
        "%TEMP%" | "%TMP%" => return r"C:\TEMP (private scratch directory)".into(),
        "%WINDIR%" => return "C:\\ (virtual root)".into(),
        "%PATH%" => return "C:\\SYSTEM in DOS, C:\\ in shell lookup".into(),
        _ => {}
    }
    let root = format!("{ROOT}/apps/");
    if let Some(rel) = p.strip_prefix(&root) {
        if !rel.split('/').all(leaf) {
            return "Internal metadata or invalid package path".into();
        }
        return format!("Package source for C:\\{}", rel.replace('/', "\\"));
    }
    let path = p.to_ascii_uppercase().replace('/', "\\");
    let Some(name) = path.strip_prefix("C:\\") else {
        return "Use an absolute C: path or /data/w16run/apps/...".into();
    };
    if name == "NOTE.TXT" {
        return "Explicit --document or --replace grant only".into();
    }
    if name.is_empty() {
        return "Session-private DOS root. File Manager browses the launch folder separately."
            .into();
    }
    if !name.split('\\').all(leaf) {
        return "No direct mapping for this name".into();
    }
    let folder = name.split('\\').next().unwrap_or("");
    if apps.iter().any(|s| s == folder) {
        if name.ends_with(".INI") {
            return format!("{root}{folder}/.settings after clean exit");
        }
        return format!(
            "Package source {root}{} (no direct DOS write access)",
            name.replace('\\', "/")
        );
    }
    "Private DOS memory, no direct native pathname".into()
}
impl App for Inspector {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Page(i) => {
                for (n, id) in self.pages.iter().enumerate() {
                    ui.set_visible(*id, n == i)
                }
                self.linux = i == 1;
            }
            Msg::Changed => {}
            Msg::Status(s) => ui.set_text(self.status, &s),
            Msg::Launch(path) => {
                let _ = self.cx.background(
                    move || {
                        process::Command::new("/bin/w16run")
                            .args(["--probe", "--from-group", &path])
                            .spawn()
                            .is_ok()
                    },
                    |r| {
                        Msg::Status(
                            if matches!(r, Ok(true)) {
                                "Started W16Run. Check System Log for runtime errors."
                            } else {
                                "Launch failed"
                            }
                            .into(),
                        )
                    },
                );
            }
        }
        let result = translate(ui.text(self.query), self.linux, &self.apps);
        ui.set_text(self.answer, &result);
    }
}
fn main() -> i32 {
    let root = format!("{ROOT}/apps");
    let mut installed = Vec::new();
    if let Ok(entries) = fs::read_dir(&root) {
        for e in entries
            .take(128)
            .flatten()
            .filter(|e| e.is_dir() && leaf(&e.name))
        {
            let dir = format!("{root}/{}", e.name);
            let read = |file: &str, max: u64| {
                let p = format!("{dir}/{file}");
                if fs::metadata(&p).ok()?.len() > max {
                    return None;
                }
                fs::read(&p).ok()
            };
            let Some(exe) = read(".launch", 64)
                .and_then(|b| String::from_utf8(b).ok())
                .filter(|s| leaf(s) && s.ends_with(".EXE"))
            else {
                continue;
            };
            let detail = read(".settings", 524288)
                .and_then(|v| Settings::decode(&v))
                .map_or_else(
                    || String::from("No saved session"),
                    |s| {
                        format!(
                            "{} INI files, {} registry values",
                            s.ini.len(),
                            s.registry.len()
                        )
                    },
                );
            installed.push((e.name, exe, detail))
        }
    }
    installed.sort();
    let search = env::var("LINUX_PATH").unwrap_or_else(|| "/linux/bin".into());
    yarixos_app::run(
        WindowOptions::new("Environment Debug", 760, 590)
            .app("Environment Debug", Icon::Terminal)
            .min_size(530, 420),
        |ui, cx| {
            let mut app = Inspector {
                cx: cx.clone(),
                pages: Vec::new(),
                query: WidgetId::default(),
                answer: WidgetId::default(),
                status: WidgetId::default(),
                linux: false,
                apps: installed.iter().map(|e| e.0.clone()).collect(),
            };
            ui.build(|b| {
                b.column().fill().padding(16).spacing(10).children(|b| {
                    b.title("Environment Debug");
                    b.tabs(&["W16Run", "LinuxRun"], 0).on_select(Msg::Page);
                    b.text_field("").placeholder("Try C:\\TOTALCMD\\TCMD16.EXE or %TEMP%, /bin/sh or $HOME").on_change(Msg::Changed).bind(&mut app.query);
                    b.label("Enter a path to inspect the selected runtime").wrap().bind(&mut app.answer);
                    b.stack().fill().children(|b| {
                        app.pages.push(b.scroll().fill().padding(8).spacing(10).children(|b| {
                            b.heading("Installed programs");
                            if installed.is_empty() {
                                b.label("Open INSTALL.EXE in W16Run File Manager to import a supported package.").wrap();
                            }
                            for (name, exe, detail) in &installed {
                                let path = format!("{root}/{name}/{exe}");
                                b.button(&format!("Run {exe}")).on_click(Msg::Launch(path.clone()));
                                b.label(&format!("C:\\{name}   →   {root}/{name}")).wrap();
                                b.caption(&format!("{detail}   ·   {root}/{name}/.settings"));
                            }
                            b.heading("Drive and environment");
                            for line in [
                                "DOS environment   PATH = C:\\SYSTEM",
                                "C:\\   →   private memory per application. TEMP and SYSTEM are virtual directories.",
                                "WINFILE browser root   →   folder containing WINFILE.EXE, usually /shared (read only).",
                                "Imports   →   built-in APIs, then sibling DLLs. Program Manager launches sibling EXEs.",
                                "NOTE.TXT   →   the selected document. Replacing a file requires --replace.",
                                "Installed apps save INI and registry data on clean exit. Other DOS writes are temporary.",
                                "Shell lookup   PATH and WINDIR = C:\\    TEMP and TMP = C:\\TEMP",
                            ] {
                                b.label(line).wrap();
                            }
                        }));
                        app.pages.push(b.scroll().fill().visible(false).padding(8).spacing(10).children(|b| {
                            b.heading("LinuxRun launch defaults");
                            for line in [
                                "Ordinary absolute paths   →   YarixOS VFS. Relative paths use the process working directory.",
                                "HOME   →   /data/home",
                                "SHELL   →   /linux/bin/sh",
                                "PATH   →   /linux/bin",
                                "LD_LIBRARY_PATH   →   /linux/lib",
                                "LD_PRELOAD   →   /linux/lib/libyarix-desktop.so",
                                "TERM   →   xterm-256color",
                                "Sandboxed launches can replace HOME with the app directory. Qt launches can add private libraries and plugins.",
                            ] {
                                b.label(line).wrap();
                            }
                            b.heading("Shell search");
                            b.label(&format!("Inspector working directory   {}",env::current_dir())).wrap();
                            b.label(&format!("Base search path   {search}")).wrap();
                            b.label("Installed bundles can append /data/Applications/*.app/commands.").wrap();
                        }));
                    });
                    b.caption("Launch policies at open time. Reopen to refresh.").bind(&mut app.status);
                });
            });
            app
        },
    )
}
