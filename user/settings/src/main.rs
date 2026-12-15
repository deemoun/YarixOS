//! settings: the vibeOS Settings app — appearance, display, network, keyboard, date & time,
//! storage, about.
//!
//! Every control talks to the compositor through `yarixos_app`'s settings API: a change is a
//! `SetSetting` request, applied to the whole desktop at once and saved by the compositor in
//! `/data/etc/desktop.conf`; the app's controls only ever show what the compositor reports
//! back (`watch_settings`), so they stay right when the shell's quick menu changes something.
//! There is no Apply button. The live clock ticks once a second, aligned to the second, and
//! only while the Date & time page is shown and the window is not minimized.
//!
//! The Network page (`network`) is the exception to "no Apply button": it talks to the kernel,
//! not the compositor, and a half-typed address must not be applied (see its module docs).
//! The Remote Login page (`remote`) manages the SSH server through init (see its module docs).

#![no_std]
#![no_main]

extern crate alloc;

mod clock;
mod network;
mod pages;
mod preview;
mod remote;

use alloc::format;
use alloc::string::String;

use yarixos_app::dialogs::{DialogMsg, Dialogs};
use yarixos_app::{Context, Resolution, Setting, Settings, WindowOptions};
use yarixos_rt::fs;
use yarixos_rt::process::Command;
use yarixos_ui::*;

use pages::Ids;

yarixos_rt::entry!(main);

/// Sidebar sections, in order.
struct Section {
    name: &'static str,
    icon: Icon,
    group: &'static str,
    keywords: &'static str,
}

const GROUPS: &[&str] = &["All settings", "Desktop", "System", "Applications"];
const SECTIONS: &[Section] = &[
    Section { name: "Appearance", icon: Icon::Sun, group: "Desktop", keywords: "theme dark light classic soviet motion" },
    Section { name: "Display", icon: Icon::Grid, group: "Desktop", keywords: "resolution scale monitor" },
    Section { name: "Network", icon: Icon::Network, group: "System", keywords: "ip dns gateway dhcp traffic" },
    Section { name: "Remote Login", icon: Icon::Terminal, group: "System", keywords: "ssh server keys" },
    Section { name: "Keyboard", icon: Icon::Edit, group: "Desktop", keywords: "layout typing" },
    Section { name: "Date & time", icon: Icon::Clock, group: "System", keywords: "clock timezone offset" },
    Section { name: "Storage", icon: Icon::Folder, group: "System", keywords: "disk space" },
    Section { name: "About", icon: Icon::Info, group: "System", keywords: "version system" },
    Section { name: "Files", icon: Icon::Folder, group: "Applications", keywords: "file manager folders dual pane" },
    Section { name: "Sound", icon: Icon::Volume, group: "System", keywords: "audio volume playback speaker mute" },
];
const NETWORK: usize = 2;
const REMOTE: usize = 3;
const DATE_TIME: usize = 5;
const SOUND: usize = 9;
const STORAGE: usize = 6;

#[derive(Clone)]
pub enum Msg {
    Section(usize),
    Search,
    Group(usize),
    Volume(f32),
    Settings(Settings),
    Visible(bool),
    Tick(u32),
    Tile(usize, CanvasEvent),
    Motion(bool),
    Layout(usize, bool),
    Shortcut(usize),
    Typed,
    Zone(usize),
    Offset(f32),
    Clock24(bool),
    Refresh,
    OpenAbout,
    FilesDual(bool),
    Resolution(usize),
    Scale(usize),
    Net(network::NetMsg),
    Remote(remote::RemoteMsg),
    Dialog(DialogMsg),
}

impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Msg {
        Msg::Dialog(m)
    }
}

struct SettingsApp {
    cx: Context<Msg>,
    ids: Ids,
    section: usize,
    results: alloc::vec::Vec<usize>,
    group: usize,
    settings: Settings,
    known: bool,
    light: Palette,
    dark: Palette,
    classic: Palette,
    soviet: Palette,
    hover: [bool; 4],
    focus: [bool; 4],
    tick_gen: u32,
    ticking: bool,
    /// The resolution choices shown in the dropdown.
    modes: alloc::vec::Vec<Resolution>,
    /// A resolution was asked for and the compositor has not answered yet.
    pending_res: Option<Resolution>,
    net: network::NetPage,
    remote: remote::RemotePage,
    dialogs: Dialogs<Msg>,
}

impl SettingsApp {
    fn new(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> SettingsApp {
        let fonts = yarixos_app::fonts().ok();
        let (light, dark) = match fonts {
            Some(f) => (Theme::light(f).colors, Theme::dark(f).colors),
            None => (ui.theme().colors, ui.theme().colors),
        };
        let settings = Settings {
            dark: cx.dark(),
            ..Settings::default()
        };
        let mut ids = pages::build(ui, &settings);
        let net = network::NetPage::new(core::mem::take(&mut ids.net), cx);
        let remote = remote::RemotePage::new(core::mem::take(&mut ids.remote), cx);
        cx.watch_settings(|s| Msg::Settings(s.clone()));
        cx.on_visibility(Msg::Visible);
        let mut a = SettingsApp {
            cx: cx.clone(),
            ids,
            section: 0,
            group: 0,
            results: (0..SECTIONS.len()).collect(),
            settings,
            known: false,
            light,
            dark,
            soviet: fonts.map_or(light, |f| Theme::soviet(f).colors),
            classic: fonts.map_or(light, |f| Theme::classic(f).colors),
            hover: [false; 4],
            focus: [false; 4],
            tick_gen: 0,
            ticking: false,
            modes: alloc::vec::Vec::new(),
            pending_res: None,
            net,
            remote,
            dialogs: Dialogs::new(),
        };
        a.net.init(ui);
        a.remote.init(ui);
        // Accept a stable section name for shortcuts and a numeric index for existing callers.
        let mut args = yarixos_rt::process::args().skip(1);
        while let Some(a0) = args.next() {
            if a0 == "--page"
                && let Some(page) = args.next()
                && let Some(n) = SECTIONS.iter().position(|s| s.name.eq_ignore_ascii_case(page))
                    .or_else(|| page.parse::<usize>().ok())
            {
                a.section = n.min(SECTIONS.len() - 1);
            }
        }
        ui.set_selected(a.ids.sidebar, Some(a.section));
        a.show_section(ui);
        a
    }

    fn filter_sections(&mut self, ui: &mut Ui<Msg>) {
        let query = ui.text(self.ids.search).trim().to_ascii_lowercase();
        self.results = SECTIONS.iter().enumerate().filter_map(|(i, section)| {
            let in_group = self.group == 0 || GROUPS.get(self.group) == Some(&section.group);
            let matches = section.name.to_ascii_lowercase().contains(&query) || section.keywords.contains(&query);
            (in_group && matches).then_some(i)
        }).collect();
        let items = self.results.iter().map(|&i| {
            let section = &SECTIONS[i];
            ListItem::new(section.name).icon(section.icon, Tone::Accent)
        }).collect();
        ui.set_list_model(self.ids.sidebar, VecModel { items });
        ui.set_selected(self.ids.sidebar, self.results.iter().position(|&i| i == self.section));
        ui.set_visible(self.ids.no_results, self.results.is_empty());
    }

    fn show_section(&mut self, ui: &mut Ui<Msg>) {
        for (i, p) in self.ids.pages.iter().enumerate() {
            ui.set_visible(*p, i == self.section);
        }
        if self.section == STORAGE {
            self.refresh_storage(ui);
        }
        if self.section == REMOTE {
            self.remote.refresh(ui);
        }
        self.update_ticking(ui);
    }

    /// The clock (and the network counters) tick only while they can be seen.
    fn update_ticking(&mut self, ui: &mut Ui<Msg>) {
        self.net
            .set_shown(ui, self.section == NETWORK && self.cx.visible());
        let want = matches!(self.section, DATE_TIME | SOUND) && self.cx.visible();
        if want && !self.ticking {
            self.ticking = true;
            self.tick_gen = self.tick_gen.wrapping_add(1);
            self.tick(ui);
        } else if !want && self.ticking {
            // A pending tick of the old generation is ignored when it fires.
            self.ticking = false;
            self.tick_gen = self.tick_gen.wrapping_add(1);
        }
    }

    /// Updates the clock texts and schedules the next tick just after the next second.
    fn tick(&mut self, ui: &mut Ui<Msg>) {
        if self.section == SOUND {
            let volume = yarixos_rt::sys::audio_volume().ok();
            ui.set_enabled(self.ids.volume, volume.is_some());
            if let Some(value) = volume {
                ui.set_value(self.ids.volume, f32::from(value));
                ui.set_text(self.ids.volume_note, &format!("{value}%"));
            } else {
                ui.set_text(self.ids.volume_note, "No playback device");
            }
            ui.after(1000, Msg::Tick(self.tick_gen));
            return;
        }
        let Ok(ns) = yarixos_rt::time::wall_clock_ns() else {
            ui.set_text(self.ids.time, "No clock");
            ui.set_text(self.ids.date, "This machine has no real-time clock");
            self.ticking = false;
            return;
        };
        let t = clock::local(ns, self.settings.tz_minutes);
        ui.set_text(
            self.ids.time,
            &clock::time_text(&t, self.settings.clock_24h),
        );
        ui.set_text(self.ids.date, &clock::date_text(&t));
        let into = ns / 1_000_000 % 1000;
        ui.after(1000 - into + 2, Msg::Tick(self.tick_gen));
    }

    fn redraw_tiles(&mut self, ui: &mut Ui<Msg>) {
        let host = ui.theme().colors;
        for (k, look) in [self.light, self.dark, self.classic, self.soviet].into_iter().enumerate() {
            let st = preview::TileState {
                selected: k == 2 * self.settings.classic as usize + self.settings.dark as usize,
                hover: self.hover[k],
                focused: self.focus[k],
            };
            ui.draw_canvas(self.ids.tiles[k], |d| {
                preview::draw(&mut d.canvas, k % 2 == 1, k >= 2, &look, &host, st, d.theme.scale)
            });
        }
    }

    /// Shows what the compositor reports (never sends anything).
    fn apply(&mut self, ui: &mut Ui<Msg>, s: Settings) {
        let first = !self.known;
        self.known = true;
        let old = core::mem::replace(&mut self.settings, s);
        let s = &self.settings;
        if first || old.dark != s.dark || old.classic != s.classic {
            ui.set_text(self.ids.theme_caption, theme_caption(s));
        }
        ui.set_checked(self.ids.motion, s.reduce_motion);
        for (i, id) in self.ids.layouts.iter().enumerate() {
            let bit = 1 << i;
            ui.set_checked(*id, s.layouts & bit != 0);
            ui.set_enabled(*id, s.layouts != bit);
        }
        ui.set_selected(self.ids.shortcut, Some(s.shortcut as usize));
        ui.set_text(self.ids.layout_hint, layout_hint(&s.layout));
        ui.set_selected(self.ids.zone, Some(clock::zone_index(s.tz_minutes)));
        ui.set_value(self.ids.offset, s.tz_minutes as f32);
        ui.set_text(self.ids.offset_value, &clock::offset_text(s.tz_minutes));
        ui.set_text(self.ids.zone_caption, &clock::zone_caption(s.tz_minutes));
        ui.set_checked(self.ids.clock24, s.clock_24h);
        self.apply_display(ui);
        let s = &self.settings;
        let (tz, h24) = (s.tz_minutes, s.clock_24h);
        self.dialogs.set_clock(tz, h24);
        self.redraw_tiles(ui);
        self.net.draw_glyph(ui);
        if self.ticking {
            // New zone or format: show it now, keep the tick schedule.
            if let Ok(ns) = yarixos_rt::time::wall_clock_ns() {
                let t = clock::local(ns, tz);
                ui.set_text(self.ids.time, &clock::time_text(&t, h24));
                ui.set_text(self.ids.date, &clock::date_text(&t));
            }
        }
    }

    fn set(&mut self, s: Setting) {
        self.cx.set_setting(s);
    }

    /// The Display page from the reported settings: resolution choices, the scales allowed
    /// on this screen, the logical size, and the outcome of a requested mode switch.
    fn apply_display(&mut self, ui: &mut Ui<Msg>) {
        let s = &self.settings;
        let res = s.resolution;
        let modes = s.resolution_choices();
        if modes != self.modes {
            let names: alloc::vec::Vec<String> =
                modes.iter().map(|m| pages::res_text(*m)).collect();
            let refs: alloc::vec::Vec<&str> = names.iter().map(String::as_str).collect();
            ui.set_items(self.ids.resolution, &refs);
            self.modes = modes;
        }
        if let Some(k) = self.modes.iter().position(|m| *m == res) {
            ui.set_selected(self.ids.resolution, Some(k));
        }
        // Scales that would leave less than the minimum logical screen are disabled.
        let allowed = pages::SCALES.map(|p| yarixos_proto::scale_allowed(res, p));
        ui.set_items_enabled(self.ids.scale, &allowed);
        if let Some(k) = pages::SCALES.iter().position(|&p| p == s.scale) {
            ui.set_selected(self.ids.scale, Some(k));
        }
        let (lw, lh) = (
            res.width as u32 * 100 / s.scale.max(1) as u32,
            res.height as u32 * 100 / s.scale.max(1) as u32,
        );
        ui.set_text(
            self.ids.looks_like,
            &format!("Looks like {} \u{d7} {}", lw, lh),
        );
        let blocked = pages::SCALES
            .iter()
            .zip(allowed)
            .filter(|(_, ok)| !ok)
            .map(|(p, _)| *p)
            .min();
        match blocked {
            Some(p) => {
                let need_w = yarixos_proto::MIN_LOGICAL_W * p as u32 / 100;
                let need_h = yarixos_proto::MIN_LOGICAL_H * p as u32 / 100;
                ui.set_text(
                    self.ids.scale_note,
                    &format!(
                        "{} % and above need a screen of at least {} \u{d7} {}, so that it stays at least {} \u{d7} {} at that size.",
                        p, need_w, need_h, yarixos_proto::MIN_LOGICAL_W, yarixos_proto::MIN_LOGICAL_H
                    ),
                );
                ui.set_visible(self.ids.scale_note, true);
            }
            None => ui.set_visible(self.ids.scale_note, false),
        }
        if let Some(want) = self.pending_res.take() {
            let failed = want != res;
            if failed {
                ui.set_text(
                    self.ids.display_error,
                    &format!(
                        "Could not switch to {}: the display stays at {}.",
                        pages::res_text(want),
                        pages::res_text(res)
                    ),
                );
                yarixos_rt::println!(
                    "settings: resolution {}x{} refused",
                    want.width,
                    want.height
                );
            }
            ui.set_visible(self.ids.display_error, failed);
        }
        if s.fixed_resolution {
            // The dropdown offers only the current mode: say why.
            ui.set_text(
                self.ids.display_error,
                "This display's resolution is set by the firmware and cannot be changed here.",
            );
            ui.set_visible(self.ids.display_error, true);
            static NOTED: core::sync::atomic::AtomicBool =
                core::sync::atomic::AtomicBool::new(false);
            if !NOTED.swap(true, core::sync::atomic::Ordering::Relaxed) {
                yarixos_rt::println!("settings: resolution fixed at {}x{}", res.width, res.height);
            }
        }
    }

    fn tile_event(&mut self, ui: &mut Ui<Msg>, k: usize, ev: CanvasEvent) {
        let select = |i| if i == 3 { Setting::Soviet } else if i == 2 { Setting::Classic } else { Setting::Dark(i == 1) };
        match ev {
            CanvasEvent::Resized(_) => self.redraw_tiles(ui),
            CanvasEvent::PointerMove { .. } if !self.hover[k] => {
                self.hover[k] = true;
                self.redraw_tiles(ui);
            }
            CanvasEvent::PointerLeave => {
                self.hover[k] = false;
                self.redraw_tiles(ui);
            }
            CanvasEvent::PointerUp { .. } => self.set(select(k)),
            CanvasEvent::Focus(on) => {
                self.focus[k] = on;
                self.redraw_tiles(ui);
            }
            CanvasEvent::KeyDown { key, .. } => match key {
                Key::Enter | Key::Char(' ') => self.set(select(k)),
                Key::Left | Key::Right => {
                    let next = (k + if key == Key::Left { 3 } else { 1 }) % 4;
                    ui.focus(self.ids.tiles[next]);
                    self.set(select(next));
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn refresh_storage(&mut self, ui: &mut Ui<Msg>) {
        let ids = &self.ids;
        // `/data` must be its own filesystem: the system image has no such directory, but
        // compare the ids anyway so a stray directory never reads as a disk.
        let root = fs::statfs("/").ok().map(|s| s.fs_id);
        let data = fs::statfs("/data").ok().filter(|s| Some(s.fs_id) != root);
        ui.set_visible(ids.disk_box, data.is_some());
        ui.set_visible(ids.nodisk_box, data.is_none());
        let Some(st) = data else { return };
        let (total, avail) = (st.total_bytes(), st.avail_bytes());
        let used = total.saturating_sub(st.free_bytes());
        let frac = if total == 0 {
            0.0
        } else {
            used as f32 / total as f32
        };
        ui.set_value(ids.usage, frac);
        ui.set_text(
            ids.usage_text,
            &format!("{} used of {}", size_text(used), size_text(total)),
        );
        ui.set_text(ids.free_text, &format!("{} available", size_text(avail)));
        let ro = st.read_only() || st.has_errors();
        ui.set_visible(ids.ro_box, ro);
        ui.set_text(
            ids.disk_state,
            if st.has_errors() {
                "Read-only after an error"
            } else if ro {
                "Read-only"
            } else {
                "Writable"
            },
        );
        let saved = fs::exists(PREFS);
        ui.set_text(
            ids.prefs_text,
            if saved && ro {
                "Desktop preferences were last saved in /data/etc/desktop.conf."
            } else if saved {
                "Desktop preferences are saved in /data/etc/desktop.conf."
            } else {
                "Desktop preferences will be saved in /data/etc/desktop.conf."
            },
        );
    }
}

const PREFS: &str = "/data/etc/desktop.conf";

fn theme_caption(s: &Settings) -> &'static str {
    if s.classic && s.dark {
        "Soviet · Blue twilight, ivory lettering and red accents."
    } else if s.classic {
        "Blue desktop, gray controls and navy title bars."
    } else if s.dark {
        "Graphite surfaces with cyan highlights."
    } else {
        "Pale steel surfaces with deep cyan highlights."
    }
}

fn layout_hint(layout: &str) -> &'static str {
    if layout == "zh" {
        "Type a pinyin syllable. Space or 1–9 selects a character from the panel. Use [ and ] for more, Esc to cancel."
    } else if layout == "uk" {
        "Active layout: Ukrainian"
    } else if layout == "be" {
        "Active layout: Belarusian"
    } else if layout == "ru" {
        "Active layout: Russian (ЙЦУКЕН)"
    } else if layout == "fr" {
        "AZERTY: the top row reads A Z E R T Y; AltGr types the third symbol of a key (\u{20ac}, @, #...)."
    } else {
        "QWERTY: the US layout. Right Alt behaves like Alt."
    }
}

/// "12.4 MiB", "980 KiB", "1.5 GiB".
fn size_text(bytes: u64) -> String {
    const K: u64 = 1024;
    if bytes >= K * K * K {
        format!(
            "{}.{} GiB",
            bytes / (K * K * K),
            bytes * 10 / (K * K * K) % 10
        )
    } else if bytes >= K * K {
        format!("{}.{} MiB", bytes / (K * K), bytes * 10 / (K * K) % 10)
    } else {
        format!("{} KiB", bytes.div_ceil(K))
    }
}

impl App for SettingsApp {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Search => {
                self.filter_sections(ui);
            }
            Msg::Group(i) => {
                self.group = i;
                self.filter_sections(ui);
                if !self.results.contains(&self.section) && let Some(&first) = self.results.first() {
                    self.section = first;
                    ui.set_selected(self.ids.sidebar, Some(0));
                    self.show_section(ui);
                }
            }
            Msg::Volume(v) => {
                let value = v as u8;
                self.set(Setting::Volume(value));
                ui.set_text(self.ids.volume_note, &format!("{value}%"));
            }
            Msg::Section(row) => {
                if let Some(&i) = self.results.get(row) && i != self.section {
                    self.section = i;
                    self.show_section(ui);
                }
            }
            Msg::Settings(s) => self.apply(ui, s),
            Msg::Visible(_) => self.update_ticking(ui),
            Msg::Tick(g) => {
                if g == self.tick_gen && self.ticking {
                    self.tick(ui);
                }
            }
            Msg::Tile(dark, ev) => self.tile_event(ui, dark, ev),
            Msg::Motion(on) => self.set(Setting::ReduceMotion(on)),
            Msg::Shortcut(i) => self.set(Setting::Shortcut(i as u8)),
            Msg::Layout(i, on) => {
                let bit = 1 << i;
                let mask = if on { self.settings.layouts | bit } else { self.settings.layouts & !bit };
                if mask != 0 { self.set(Setting::Layouts(mask)); }
            }
            // Logged so automated checks can see which layout produced the text.
            Msg::Typed => {
                yarixos_rt::println!("settings: test field {:?}", ui.text(self.ids.test_field))
            }
            Msg::Zone(i) => {
                if let Some((m, _)) = clock::ZONES.get(i) {
                    self.set(Setting::TzMinutes(*m));
                } else {
                    // "Custom offset": the slider below sets it.
                    ui.focus(self.ids.offset);
                }
            }
            Msg::Offset(v) => {
                let m = (v as i32).clamp(clock::MIN_OFFSET, clock::MAX_OFFSET);
                if m != self.settings.tz_minutes {
                    self.set(Setting::TzMinutes(m));
                }
            }
            Msg::Clock24(on) => self.set(Setting::Clock24h(on)),
            Msg::Refresh => self.refresh_storage(ui),
            Msg::Resolution(i) => {
                if let Some(&m) = self.modes.get(i)
                    && m != self.settings.resolution
                {
                    self.pending_res = Some(m);
                    yarixos_rt::println!("settings: resolution {}x{} requested", m.width, m.height);
                    self.set(Setting::Resolution {
                        w: m.width,
                        h: m.height,
                    });
                }
            }
            Msg::Scale(i) => {
                if let Some(&p) = pages::SCALES.get(i)
                    && p != self.settings.scale
                {
                    yarixos_rt::println!("settings: scale {} requested", p);
                    self.set(Setting::Scale(p));
                }
            }
            Msg::Net(m) => {
                let changed = matches!(m, network::NetMsg::Changed);
                self.net.update(ui, m);
                if changed {
                    self.remote.net_changed(ui);
                }
            }
            Msg::Remote(m) => self.remote.update(ui, &mut self.dialogs, m),
            Msg::Dialog(m) => self.dialogs.update(ui, m),
            Msg::FilesDual(on) => {
                let value = if on { "dual" } else { "single" };
                match fs::write_atomic(yarixos_app::FILES_LAYOUT_PATH, value) {
                    Ok(()) => ui.set_text(self.ids.files_note, "Applies to new Files windows."),
                    Err(e) => {
                        ui.set_checked(self.ids.files_dual, yarixos_app::files_dual_default());
                        ui.set_text(
                            self.ids.files_note,
                            &format!("Could not save layout: {e:?}"),
                        );
                    }
                }
            }
            Msg::OpenAbout => match Command::new("/bin/about").spawn() {
                Ok(_) => {}
                Err(e) => yarixos_rt::println!("settings: cannot start /bin/about: {:?}", e),
            },
        }
    }
}

fn main() -> i32 {
    yarixos_app::run(
        WindowOptions::new("Settings", 800, 560)
            .min_size(640, 440)
            .app("Settings", Icon::Settings),
        SettingsApp::new,
    )
}
