//! Configuration: boot options (forwarded by init from the kernel command line) and the
//! launcher's app list (`/etc/apps.conf`).

use alloc::vec::Vec;

use yarixos_rt::println;
use yarixos_wm::AppEntry;

/// Where the launcher's app list lives in the system image.
pub const APPS_CONF: &str = "/etc/apps.conf";

/// Desktop options. Unknown tokens are ignored (init forwards the whole kernel command line).
/// The desktop *settings* tokens (`kbd=`, `theme=`, `tz=`, `hosttz=`, `reducemotion`,
/// `clock=`, `scale=`, `res=`) are read by [`yarixos_wm::prefs::Overrides`]: they override the preferences file
/// for this boot (see `prefs.rs`).
///
/// | token | effect |
/// |---|---|
/// | `swcursor` | draw the pointer into the framebuffer (screenshots show it) |
/// | `perf` | log frame / latency statistics every few seconds |
/// | `fps` | show the most recent completed FPS and p95 render time, also enable `perf` |
/// | `perfpanel` | (measurement) offset every other CPU sample so each status period repaints the panel's gauges: with `perf`, one panel-tick frame per 2 s window |
/// | `wmlog` | log the window list (geometry, state) whenever it changes (tests) |
/// | `debugkeys` | Ctrl+Alt+Shift+F12 crashes the compositor on purpose (restart tests) |
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub sw_cursor: bool,
    pub perf: bool,
    pub fps: bool,
    pub perf_panel: bool,
    pub wmlog: bool,
    pub debug_keys: bool,
}

impl Options {
    pub fn parse<'a>(args: impl Iterator<Item = &'a str>) -> Options {
        let mut o = Options::default();
        for a in args {
            match a.split_once('=') {
                Some(("cursor", "sw")) => o.sw_cursor = true,
                _ => match a {
                    "swcursor" => o.sw_cursor = true,
                    "fps" => {
                        o.perf = true;
                        o.fps = true;
                    }
                    "perf" => o.perf = true,
                    "perfpanel" => o.perf_panel = true,
                    "wmlog" => o.wmlog = true,
                    "debugkeys" => o.debug_keys = true,
                    _ => {}
                },
            }
        }
        o
    }
}

pub use yarixos_wm::apps::{Grant, caps};

/// Reads the launcher's app list (empty, with a log line, if the file is missing); problems
/// are logged one line each.
pub fn load_apps() -> (Vec<AppEntry>, Vec<Grant>) {
    match yarixos_rt::fs::map_static(APPS_CONF) {
        Ok(b) => {
            let a = yarixos_wm::apps::parse(core::str::from_utf8(b).unwrap_or(""));
            for p in &a.problems {
                println!("compositor: {}:{}", APPS_CONF, p);
            }
            let mut entries = a.entries;
            for dir in [yarixos_rt::bundle::SYSTEM, yarixos_rt::bundle::INSTALLED] {
                let Ok(items) = yarixos_rt::fs::read_dir(dir) else { continue };
                for item in items.flatten().filter(|item| item.is_dir() && item.name.ends_with(".app")) {
                    let path = yarixos_rt::fs::path::join(dir, &item.name);
                    if entries.iter().any(|e| e.command == path) { continue; }
                    if let Ok(bundle) = yarixos_rt::bundle::Bundle::load(&path) {
                        if entries.iter().any(|e| e.command.strip_prefix("app:") == Some(bundle.id.as_str())) { continue; }
                        if dir == yarixos_rt::bundle::SYSTEM && entries.iter().any(|e| e.name == bundle.name) { continue; }
                        let icon = yarixos_ui::Icon::from_name(&bundle.icon).unwrap_or(yarixos_ui::Icon::Grid);
                        entries.push(AppEntry::new(&bundle.name, icon, &path));
                    }
                }
            }
            (entries, a.grants)
        }
        Err(e) => {
            println!("compositor: no {}: {:?}", APPS_CONF, e);
            (Vec::new(), Vec::new())
        }
    }
}
