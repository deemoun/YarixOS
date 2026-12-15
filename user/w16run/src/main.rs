#![no_std]
#![no_main]
extern crate alloc;
use core::fmt::Write;
use yarixos_app::{Context, WindowOptions};
use yarixos_rt::{cli::Io, env, fs::File, process};
use yarixos_ui::*;
use yarixos_w16::{Error, Host, Image};

yarixos_rt::entry!(main);
fn style<M: Clone + 'static>(ui: &mut Ui<M>, classic: bool, paper: bool) {
    if !classic {
        return;
    }
    let mut t = Theme::classic(ui.theme().fonts);
    t.classic_3x = true;

    let c = &mut t.colors;
    c.control = yarixos_gfx::Color::hex(0xc0c0c0);
    c.bg = if paper { c.input } else { c.control };
    c.surface = c.bg;
    c.border = c.text;
    c.accent = yarixos_gfx::Color::hex(0x000080);
    ui.set_theme(t.scaled(ui.scale()));
}
struct Question(Context<u16>, Rc<RefCell<u16>>);
impl App for Question {
    type Msg = u16;
    fn update(&mut self, _: &mut Ui<u16>, msg: u16) {
        self.1.replace(msg);
        self.0.quit(0);
    }
}
struct Dialog(Context<()>);
impl App for Dialog {
    type Msg = ();
    fn update(&mut self, _: &mut Ui<()>, _: ()) {
        self.0.quit(0)
    }
}
use alloc::{rc::Rc, string::String};
use core::cell::RefCell;
mod audio;
mod browser;
mod group;
mod info;
mod install;
mod transport;
mod visual;
use alloc::{collections::VecDeque, vec::Vec};
use yarixos_app::WindowSession;
use yarixos_w16::{Draw, Frame, Input};
#[derive(Clone)]
enum Action {
    Dropped(Option<(String, Vec<u8>)>),
    Listed(u32, Option<Vec<yarixos_rt::fs::DirEntry>>),
    Opened(u32, bool),
    Properties(u32, String),
    Resize(yarixos_gfx::Size),
    Menu(usize),
    ShowMenu(usize),
    Mnemonic(char),
    MoveMenu(bool),
    Canvas(CanvasEvent),
    Close,
    Command(u16),
    Shortcut(u16, String),
    Find,
    Next,
    Hide,
}
struct Edit {
    cx: Context<Action>,
    accepts_drop: bool,
    reading_drop: bool,
    dropped: Option<(String, Vec<u8>)>,
    find: WidgetId,
    bar: WidgetId,
    next: usize,
    repeat: Option<u16>,
    last_command: Option<u16>,
    prefill: Option<String>,
    browser: Option<browser::Browser>,
    launcher: bool,
    group: Option<group::Group>,
    area: WidgetId,
    menu_index: usize,
    opening: Option<usize>,
    initialized_menu: bool,
    deferred_key: Option<char>,
    mnemonics: Vec<Option<char>>,
    menu_flags: Vec<(u16, u16)>,
    menus: Vec<(WidgetId, Vec<(u16, String)>)>,
    pending: VecDeque<[u16; 4]>,
    drawing: Vec<Draw>,
    viewport: visual::Viewport,
    blocked: &'static [u16],
    published_text: Option<String>,
    paste_wait: Option<u16>,
    local_bitmap: bool,
    paste_text: Option<(u16, String)>,
    modifiers: Modifiers,
    selection: (usize, usize),
    title: String,
    editor: bool,
}
impl App for Edit {
    type Msg = Action;
    fn file_dropped(&mut self, _: &mut Ui<Action>, path: String) {
        if !self.accepts_drop || self.reading_drop || self.dropped.is_some() {
            return;
        }
        self.reading_drop = self
            .cx
            .background(
                move || {
                    let file = File::open(&path).ok()?;
                    let meta = file.metadata().ok()?;
                    if !meta.is_file() || meta.len() > 65535 {
                        return None;
                    }
                    let mut bytes = alloc::vec![0;meta.len() as usize];
                    file.read_exact(&mut bytes).ok()?;
                    Some((path.rsplit('/').next()?.into(), bytes))
                },
                |r| Action::Dropped(r.ok().flatten()),
            )
            .is_ok();
    }
    fn update(&mut self, ui: &mut Ui<Action>, action: Action) {
        if let Some(b) = &mut self.browser
            && b.handle(ui, self.area, &action)
        {
            return;
        }
        if let Action::Canvas(CanvasEvent::KeyDown { mods, .. } | CanvasEvent::KeyUp { mods, .. }) =
            &action
        {
            if self.modifiers.shift != mods.shift && self.pending.len() < 256 {
                self.pending.push_back(if mods.shift {
                    [0x100, 16, 1, 0]
                } else {
                    [0x101, 16, 1, 0xc000]
                });
            }
            self.modifiers = *mods;
        }
        let logical = |v: i32| (v * 100 / i32::from(ui.scale().percent())) as u16;
        let mut event = match action {
            Action::Resize(_) if !self.editor => return,
            Action::Command(id) if self.blocked.contains(&id) => return,
            Action::Dropped(data) => {
                self.reading_drop = false;
                if self.accepts_drop && data.is_some() && self.pending.len() < 256 {
                    self.dropped = data;
                    self.pending.push_back([0x233, 0, 0, 0]);
                }
                return;
            }
            Action::Listed(..) | Action::Properties(..) | Action::Opened(..) => return,
            Action::Resize(size) => [5, 0, logical(size.w), logical(size.h)],
            Action::Close => [16, 0, 0, 0],
            Action::Shortcut(id, name) => {
                self.prefill = Some(name);
                self.update(ui, Action::Command(id));
                return;
            }
            Action::Command(id) => {
                if !self.editor {
                    ui.focus(self.area);
                }
                // A user-selected Paste grants plain text to a canvas guest.
                // The guest cannot initiate an asynchronous desktop read itself.
                if !self.editor
                    && !self.local_bitmap
                    && self.menus.iter().flat_map(|(_, m)| m).any(|(cmd, name)| {
                        *cmd == id && (name.split_whitespace().next() == Some("Paste")
                            || name.split_once('\t').is_some_and(|(_, key)| key.trim().eq_ignore_ascii_case("Ctrl+V")))
                    })
                {
                    if self.paste_wait.is_none() && self.paste_text.is_none() {
                        self.paste_wait = Some(id);
                        ui.focus(self.area);
                        ui.request(Request::GetClipboard);
                    }
                    return;
                }
                self.last_command = Some(id);
                [0x111, id, 0, 0]
            }
            Action::Mnemonic(key) => {
                if let Some(i) = self.mnemonics.iter().position(|&v| v == Some(key)) {
                    self.update(ui, Action::Menu(i));
                }
                return;
            }
            Action::MoveMenu(right) => {
                if ui.popup_open() && !self.mnemonics.is_empty() {
                    let n = self.mnemonics.len();
                    self.update(
                        ui,
                        Action::Menu((self.menu_index + if right { 1 } else { n - 1 }) % n),
                    );
                }
                return;
            }
            Action::Menu(i) if !self.editor && !self.launcher && self.browser.is_none() => {
                ui.focus(self.area);
                [0x117, i as u16, 0, 0]
            }
            Action::Menu(i) | Action::ShowMenu(i) => {
                if i >= self.mnemonics.len() {
                    return;
                }
                self.menu_index = i;
                let (button, items) = &self.menus[i];
                let r = ui.rect(*button);
                ui.popup_menu(
                    yarixos_gfx::Point::new(r.x, r.y + r.h),
                    items
                        .iter()
                        .map(|(id, name)| {
                            if *id == 0 {
                                return MenuItem::separator();
                            }
                            let (label, shortcut) = name.split_once('\t').unwrap_or((name, ""));
                            let shortcut = shortcut.trim();
                            let flags = self
                                .menu_flags
                                .iter()
                                .find(|e| e.0 == *id)
                                .map_or(0, |e| e.1);
                            // The host shortcut grid has no managed MDI group windows.
                            let supported = if label.starts_with("About ") || label == "About..." {
                                true
                            } else if self.browser.is_some() {
                                browser::supported(*id)
                            } else {
                                !self.launcher
                                    || matches!(
                                        label,
                                        "Run..." | "Exit Windows..." | "About Program Manager..."
                                    )
                            };
                            let label = if self.launcher && label == "Exit Windows..." {
                                "Exit Program Manager..."
                            } else {
                                label
                            };
                            let mut item = MenuItem::new(label, Action::Command(*id)).enabled(
                                !self.blocked.contains(id)
                                    && supported
                                    && (self.browser.is_some()
                                        || flags & 3 == 0
                                        || (!self.editor && label == "Paste")),
                            );
                            if flags & 8 != 0 {
                                item = item.icon(Icon::Check);
                            }
                            if shortcut.is_empty() {
                                item
                            } else {
                                item.shortcut(shortcut)
                            }
                        })
                        .collect(),
                    None,
                );
                return;
            }
            Action::Canvas(CanvasEvent::KeyDown {
                key: Key::Char(ch),
                mods,
            }) if mods.alt && !mods.ctrl => {
                self.update(ui, Action::Mnemonic(ch.to_ascii_lowercase()));
                return;
            }
            // Some guests add shortcut strings only on WM_INITMENU.
            Action::Canvas(CanvasEvent::KeyDown {
                key: Key::Char(ch),
                mods,
            }) if mods.ctrl
                && !mods.alt
                && !mods.shift
                && !self.initialized_menu
                && !self.editor
                && self.group.is_none()
                && self.browser.is_none()
                && self
                    .menus
                    .iter()
                    .flat_map(|(_, items)| items)
                    .any(|(id, name)| *id != 0 && name.trim().is_empty()) =>
            {
                self.initialized_menu = true;
                [0x116, ch as u16, 0, 0]
            }
            Action::Canvas(CanvasEvent::KeyDown {
                key: Key::Char(ch),
                mods,
            }) if mods.ctrl
                && !mods.alt
                && !mods.shift
                && !self.editor
                && self.group.is_none()
                && let Some((id, _)) =
                    self.menus.iter().flat_map(|(_, m)| m).find(|(_, name)| {
                        name.split_once('\t')
                            .and_then(|(_, key)| key.trim().strip_prefix("Ctrl+"))
                            .is_some_and(|key| {
                                key.len() == 1
                                    && key.as_bytes()[0] as char == ch.to_ascii_uppercase()
                            })
                    }) =>
            {
                self.update(ui, Action::Command(*id));
                return;
            }
            Action::Canvas(e) if self.group.is_some() => {
                if let Some(action) = self.group.as_mut().and_then(|g| g.event(ui, self.area, e)) {
                    self.update(ui, action);
                }
                return;
            }
            Action::Canvas(e) => match e {
                CanvasEvent::Paste(s) => {
                    let Some(id) = self.paste_wait.take() else {
                        return;
                    };
                    if s.is_empty() || s.len() > 32766 {
                        return;
                    }
                    if self.pending.len() >= 256 {
                        return;
                    }
                    // A desktop echo is only a preview. Leave the full guest
                    // clipboard and its private formatting handles intact.
                    if self.published_text.as_ref() != Some(&s) {
                        self.published_text = None;
                        self.paste_text = Some((id, s));
                    }
                    [0x111, id, 0, 0]
                }
                CanvasEvent::KeyDown { key, .. } | CanvasEvent::KeyUp { key, .. } => {
                    let vk = match key {
                        Key::Backspace => 8,
                        Key::Enter => 13,
                        Key::Char(c) => c.to_ascii_uppercase() as u16,
                        Key::Left => 37,
                        Key::Right => 39,
                        Key::Up => 38,
                        Key::Down => 40,
                        Key::End => 35,
                        Key::Home => 36,
                        Key::PageUp => 33,
                        Key::PageDown => 34,
                        Key::Insert => 45,
                        Key::Delete => 46,
                        Key::Escape => 27,
                        Key::Tab => 9,
                        Key::F(n @ 1..=12) => 0x6f + n as u16,
                        _ => return,
                    };
                    if matches!(e, CanvasEvent::KeyUp { .. }) {
                        [0x101, vk, 1, 0xc000]
                    } else {
                        [0x100, vk, 1, 0]
                    }
                }
                CanvasEvent::Resized(_) => {
                    self.viewport.draw(ui, self.area, &self.drawing);
                    return;
                }
                CanvasEvent::Text(c) if c as u32 <= 65535 => [0x102, c as u16, 1, 0],
                CanvasEvent::PointerDown {
                    pos,
                    button: MouseButton::Left,
                    ..
                } => [0x201, 1, pos.x as u16, pos.y as u16],
                CanvasEvent::PointerUp {
                    pos,
                    button: MouseButton::Left,
                    ..
                } => [0x202, 0, pos.x as u16, pos.y as u16],
                CanvasEvent::PointerDown {
                    pos,
                    button: MouseButton::Right,
                    ..
                } => [0x204, 2, pos.x as u16, pos.y as u16],
                CanvasEvent::PointerUp {
                    pos,
                    button: MouseButton::Right,
                    ..
                } => [0x205, 0, pos.x as u16, pos.y as u16],
                CanvasEvent::Scroll { dy, .. } if dy != 0 => [0x20a, u16::from(dy < 0), 0, 0],
                CanvasEvent::PointerMove { pos, dragging } => {
                    [0x200, dragging as u16, pos.x as u16, pos.y as u16]
                }
                _ => return,
            },
            Action::Find => {
                ui.set_visible(self.bar, true);
                ui.focus(self.find);
                self.next = 0;
                return;
            }
            Action::Hide => {
                ui.set_visible(self.bar, false);
                ui.focus(self.area);
                return;
            }
            Action::Next => {
                let needle = ui.text(self.find);
                if needle.is_empty() {
                    self.update(ui, Action::Find);
                    return;
                }
                let text = ui.text(self.area);
                if !needle.is_empty()
                    && let Some(at) = text
                        .get(self.next..)
                        .and_then(|s| s.find(needle))
                        .map(|i| i + self.next)
                        .or_else(|| text.find(needle))
                {
                    self.next = at + needle.len();
                    ui.select_text(self.area, at..self.next);
                    ui.focus(self.area);
                }
                return;
            }
        };
        if matches!(event[0], 0x200..=0x205) {
            let Some((x, y)) = self.viewport.pointer(
                ui.rect(self.area),
                event[2],
                event[3],
                matches!(event[0], 0x201 | 0x204),
            ) else {
                return;
            };
            event[2] = x;
            event[3] = y;
        }
        // A burst of hover reports must not queue a full redraw per pixel.
        // Keep drag samples and all transitions in their original order.
        if event[..2] == [0x200, 0]
            && let Some(last) = self.pending.back_mut()
            && last[..2] == [0x200, 0]
        {
            *last = event;
        } else if self.pending.len() < 256 {
            self.pending.push_back(event);
        }
    }
}
// Keep guest names on one line and omit document paths, arguments and memory.
fn label(value: &str) -> String {
    value
        .chars()
        .take(48)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn event(image: &str, level: &str, details: core::fmt::Arguments<'_>) {
    let line = alloc::format!("w16run image={}\t{level} {details}\n", label(image));
    let _ = yarixos_rt::sys::debug_write(line.as_bytes());
}

fn api_label(module: &[u8], name: &[u8], ordinal: u16) -> String {
    let module = label(&String::from_utf8_lossy(module));
    let name = label(&String::from_utf8_lossy(name));
    if name.is_empty() {
        alloc::format!("{module} #{ordinal}")
    } else if ordinal == 0 {
        alloc::format!("{module}!{name}")
    } else {
        alloc::format!("{module}!{name} #{ordinal}")
    }
}

struct Desktop<'a> {
    drive_path: String,
    bitmap_glyphs: core::cell::RefCell<yarixos_gfx::GlyphCache>,
    icon: Option<alloc::boxed::Box<[u32; 1024]>>,
    warnings_left: u8,
    transport: Option<WindowSession<transport::Transport>>,
    audio: Option<audio::Player>,
    dir: &'a str,
    executable: &'a str,
    siblings: Vec<String>,
    approved: Option<String>,
    classic: bool,
    clock_reads: core::cell::Cell<u16>,
    io: &'a mut Io,
    trace_left: usize,
    from_group: bool,

    replace: bool,
    window: Option<WindowSession<Edit>>,
    document: Option<String>,
    file: Option<File>,
    pending: Option<(String, yarixos_rt::fs::Metadata)>,
    failed: bool,
}
impl Drop for Desktop<'_> {
    fn drop(&mut self) {
        drop(self.file.take());
        if let Some((path, _)) = self.pending.take() {
            let _ = yarixos_rt::fs::remove_file(&path);
        }
    }
}
impl Host for Desktop<'_> {
    fn bitmap_text(
        &self,
        pixels: &mut [u32],
        stride: usize,
        [x, y]: [i32; 2],
        text: &str,
        height: u16,
        fixed: bool,
        effects: yarixos_w16::FontEffects,
        color: u32,
    ) -> bool {
        let Ok(fonts) = yarixos_app::fonts() else {
            return false;
        };
        let rows = pixels.len() / stride;
        let Some(mut surface) =
            yarixos_gfx::Surface::from_slice(pixels, stride as i32, rows as i32, stride)
        else {
            return false;
        };
        let style = visual::guest_style(fonts, height as f32, fixed, color);
        visual::paint_text(
            &mut surface.canvas(),
            &mut self.bitmap_glyphs.borrow_mut(),
            &style,
            yarixos_gfx::Point::new(x, y + height as i32 * 4 / 5),
            text,
            effects,
        );
        for v in pixels
            .iter_mut()
            .skip(y.max(0) as usize * stride)
            .take((height as usize + 4) * stride)
        {
            *v &= 0xffffff;
        }
        true
    }
    fn text_width(&self, text: &str, height: u16, fixed: bool) -> u16 {
        let Ok(fonts) = yarixos_app::fonts() else {
            return (text.len() as u16).saturating_mul(height / 2);
        };
        let style = visual::guest_style(fonts, height as f32, fixed, 0);
        (yarixos_gfx::measure(&style, text) + 0.5) as u16
    }
    fn registration(&mut self) -> Option<Vec<u8>> {
        install::read(&alloc::format!("{}/W16RUN.REG", self.dir), 65536)
    }
    fn package_files(&mut self) -> Vec<(String, Vec<u8>)> {
        install::snapshot(self.dir)
    }
    fn settings(&mut self) -> Option<(String, yarixos_w16::package::Settings)> {
        let folder = install::folder(self.dir)?;
        let path = alloc::format!("{}/.settings", self.dir);
        let state = if yarixos_rt::fs::exists(&path) {
            let Some(state) = install::read(&path, 524288)
                .and_then(|b| yarixos_w16::package::Settings::decode(&b))
            else {
                event(
                    self.executable,
                    "Warning",
                    format_args!("Unreadable settings. Persistence disabled for this launch."),
                );
                return None;
            };
            state
        } else {
            let mut state = yarixos_w16::package::Settings::default();
            for entry in yarixos_rt::fs::read_dir(self.dir).ok()?.take(256).flatten() {
                if entry.is_file()
                    && entry.name.ends_with(".INI")
                    && yarixos_w16::package::leaf(&entry.name)
                    && state.ini.len() < 16
                    && let Some(data) =
                        install::read(&alloc::format!("{}/{}", self.dir, entry.name), 16384)
                {
                    state
                        .ini
                        .insert(alloc::format!("{folder}\\{}", entry.name), data);
                }
            }
            state
        };
        Some((folder.into(), state))
    }
    fn load_drive(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let p = self.drive_path.as_str();
        if !yarixos_rt::fs::exists(&p) {
            return Ok(None);
        }
        install::read(&p, 9 * 1024 * 1024)
            .map(Some)
            .ok_or(Error::Format)
    }
    fn save_drive(&mut self, bytes: Vec<u8>) -> Result<(), Error> {
        let p = self.drive_path.as_str();
        if let Some((parent, _)) = p.rsplit_once('/') {
            yarixos_rt::fs::create_dir_all(parent).map_err(|_| Error::Limit)?;
        }
        yarixos_rt::fs::write_atomic(p, bytes).map_err(|_| {
            event(
                self.executable,
                "Warning",
                format_args!("Could not save private DOS drive"),
            );
            Error::Limit
        })
    }
    fn save_settings(&mut self, state: yarixos_w16::package::Settings) {
        let path = alloc::format!("{}/.settings", self.dir);
        if !state
            .encode()
            .is_some_and(|bytes| yarixos_rt::fs::write_atomic(&path, bytes).is_ok())
        {
            event(
                self.executable,
                "Warning",
                format_args!("Could not save W16Run settings"),
            );
        }
    }

    fn image_name(&self) -> &str {
        self.executable
    }
    fn take_drop(&mut self) -> Option<(String, Vec<u8>)> {
        self.window.as_mut()?.parts().1.dropped.take()
    }
    fn audio_available(&self) -> bool {
        yarixos_rt::sys::audio_volume().is_ok()
    }
    fn audio_submit(&mut self, samples: alloc::vec::Vec<i16>, asynchronous: bool) -> bool {
        if self.audio.is_none() {
            self.audio = audio::Player::open()
        }
        self.audio
            .as_ref()
            .is_some_and(|p| p.submit(samples, asynchronous))
    }
    fn audio_stop(&mut self) {
        if let Some(p) = &self.audio {
            p.stop()
        }
    }

    fn lookup_miss(
        &mut self,
        (cs, ip): (u16, u16),
        module: &[u8],
        handle: u16,
        symbol: Option<&[u8]>,
        ordinal: u16,
    ) {
        if self.warnings_left == 0 {
            return;
        }
        self.warnings_left -= 1;
        let pen = handle == 0
            && symbol.is_some_and(|s| {
                s.eq_ignore_ascii_case(b"RegisterPenApp")
                    || s.eq_ignore_ascii_case(b"ProcessWriting")
            });
        let target = if pen {
            String::from("PENWIN")
        } else if module.is_empty() {
            alloc::format!("handle 0x{handle:04x}")
        } else {
            label(&String::from_utf8_lossy(module))
        };
        let missing_module = handle == 0 && symbol.is_none() && ordinal == 0;
        let item = if missing_module {
            target
        } else {
            api_label(target.as_bytes(), symbol.unwrap_or_default(), ordinal)
        };
        let (level, reason) = if pen {
            ("Info", "optional pen input unavailable")
        } else if module.is_empty() || missing_module {
            ("Warning", "module not loaded")
        } else {
            ("Warning", "export not found")
        };
        event(
            self.executable,
            level,
            format_args!("{cs:04x}:{ip:04x} {item} ({reason})"),
        );
        if self.trace_left > 0 {
            self.trace_left -= 1;
            let _ = writeln!(self.io.err(), "{cs:04x}:{ip:04x} {item} ({reason})");
        }
    }
    fn trace(&mut self, (cs, ip): (u16, u16), module: &[u8], name: &[u8], ordinal: u16) {
        if self.warnings_left > 0
            && matches!(
                name,
                b"MISSING_PROC" | b"MISSING_EXPORT" | b"MISSING_MODULE" | b"UNAVAILABLE"
            )
        {
            self.warnings_left -= 1;
            event(
                self.executable,
                "Warning",
                format_args!("{cs:04x}:{ip:04x} {}", api_label(module, name, ordinal)),
            );
            if self.warnings_left == 0 {
                event(
                    self.executable,
                    "Info",
                    format_args!("Further lookup warnings suppressed"),
                );
            }
        }
        if self.trace_left == 0 {
            return;
        }
        self.trace_left -= 1;
        let _ = writeln!(
            self.io.err(),
            "{cs:04x}:{ip:04x} {:?}!{:?} #{ordinal}",
            String::from_utf8_lossy(module),
            String::from_utf8_lossy(name)
        );
        if self.trace_left == 0 {
            let _ = writeln!(self.io.err(), "Trace capped at 1024 calls");
        }
    }
    fn fault(
        &mut self,
        [ax, cx, dx, bx, sp, bp, si, di]: [u16; 8],
        [cs, ds, ss, es]: [u16; 4],
        flags: u16,
        bytes: &[u8],
    ) {
        if self.from_group {
            return;
        }
        let _ = writeln!(
            self.io.err(),
            "AX={ax:04x} BX={bx:04x} CX={cx:04x} DX={dx:04x} SP={sp:04x} BP={bp:04x} SI={si:04x} DI={di:04x}\nCS={cs:04x} DS={ds:04x} SS={ss:04x} ES={es:04x} FLAGS={flags:04x} bytes={bytes:02x?}"
        );
    }
    fn modal(&mut self, t: &mut yarixos_w16::Template) -> Result<u16, Error> {
        self.approved = None;
        if self.executable.eq_ignore_ascii_case("MPLAYER.EXE")
            && [23, 24, 25, 28]
                .iter()
                .all(|id| t.controls.iter().any(|c| c.id == *id))
        {
            let initial = self
                .document
                .as_ref()
                .filter(|s| s.to_ascii_lowercase().ends_with(".wav"))
                .cloned();
            return transport::present(&mut self.transport, t, self.classic, initial);
        }
        let launcher = self.window.as_mut().is_some_and(|w| w.parts().1.launcher);
        if launcher && t.title == "Exit Windows" {
            t.title = "Exit Program Manager".into();
            for c in &mut t.controls {
                if c.text == "This will end your Windows session." {
                    c.text = "Close Program Manager only?".into();
                }
            }
        }
        let run = launcher
            && t.title.eq_ignore_ascii_case("Run")
            && t.controls
                .iter()
                .any(|c| c.kind == yarixos_w16::ControlKind::Edit);
        if run {
            if let Some(name) = self
                .window
                .as_mut()
                .and_then(|w| w.parts().1.prefill.take())
                && let Some(field) = t
                    .controls
                    .iter_mut()
                    .find(|c| c.kind == yarixos_w16::ControlKind::Edit)
            {
                field.text = name;
            }
            for c in &mut t.controls {
                if matches!(
                    c.text.replace('&', "").trim_end_matches('.'),
                    "Run Minimized" | "Browse" | "Help"
                ) {
                    c.enabled = false;
                }
            }
        }
        let result = visual::modal(t, self.classic)?;
        if run && result == 1 {
            self.approved = t
                .controls
                .iter()
                .find(|c| c.kind == yarixos_w16::ControlKind::Edit)
                .map(|c| c.text.clone());
        }
        Ok(result)
    }
    fn card_library(&self) -> Option<Vec<u8>> {
        let f = File::open(&alloc::format!(
            "{}/CARDS.DLL",
            self.dir.trim_end_matches('/')
        ))
        .ok()?;
        let len = f.metadata().ok()?.len();
        if len > 512 * 1024 {
            return None;
        }
        let mut bytes = alloc::vec![0;len as usize];
        f.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }
    fn help(&mut self, file: &str) -> bool {
        if info::help(self.dir, file, self.executable) {
            return true;
        }
        let _ = notice(
            self.classic,
            "Help",
            "No readable Help file was found next to the application.",
        );
        false
    }
    fn launch(&mut self, file: &str, args: &str) -> u16 {
        if file.to_ascii_uppercase().ends_with(".HLP") {
            return if self.help(file) { 33 } else { 2 };
        }
        // Only a user-confirmed sibling executable may be opened. No native
        // command strings, inherited document grant or guest-supplied paths.
        let Some(approved) = self.approved.take() else {
            return 5;
        };
        let Some(name) = sibling(&self.siblings, approved.trim()) else {
            return 2;
        };
        if !args.trim().is_empty() || sibling(&self.siblings, file) != Some(name) {
            return 5;
        }
        let path = alloc::format!("{}/{}", self.dir.trim_end_matches('/'), name);
        let mode = if self.classic {
            "--classic"
        } else {
            "--native"
        };
        match process::Command::new("/bin/w16run")
            .args([mode, "--probe", "--from-group", &path])
            .spawn()
        {
            Ok(_) => {
                yarixos_rt::println!("w16run: starting {}", name);
                33
            }
            Err(_) => 2,
        }
    }
    fn open_document(&mut self, name: &str, create: bool) -> bool {
        if self.file.is_some()
            || !(name.eq_ignore_ascii_case("NOTE.TXT") || name.eq_ignore_ascii_case(r"C:\NOTE.TXT"))
        {
            return false;
        }
        let Some(path) = &self.document else {
            return false;
        };
        self.failed = false;
        if create {
            let existing = yarixos_rt::fs::metadata(path).ok();
            if existing.is_some() && !self.replace {
                return false;
            }
            if existing.is_some_and(|m| !m.is_file() || m.read_only()) {
                return false;
            }
            if let Some(meta) = existing {
                if !meta.access_bits().is_ok_and(|bits| bits & 2 != 0) {
                    return false;
                }
                // Use an exclusive sibling. Never truncate an unrelated temporary file.
                let temp = alloc::format!("{path}.w16-{}", process::pid());
                let Ok(file) = File::create_new(&temp) else {
                    return false;
                };
                if yarixos_rt::fs::chmod(&temp, meta.mode & 0o777).is_err() {
                    drop(file);
                    let _ = yarixos_rt::fs::remove_file(&temp);
                    return false;
                }
                self.file = Some(file);
                self.pending = Some((temp, meta));
            } else {
                self.file = File::create_new(path).ok();
            }
        } else {
            self.file = File::open(path).ok();
        }
        self.file.is_some()
    }
    fn seek_document(&mut self, delta: i32, origin: u16) -> Option<u32> {
        use yarixos_rt::fs::SeekFrom;
        let file = self.file.as_ref()?;
        let base = match origin {
            0 => 0,
            1 => file.seek(SeekFrom::Current(0)).ok()?,
            2 => file.metadata().ok()?.len(),
            _ => return None,
        };
        let pos = base.checked_add_signed(delta as i64)?;
        if pos > 65535 {
            return None;
        }
        file.seek(SeekFrom::Start(pos)).ok().map(|v| v as u32)
    }
    fn close_document(&mut self) -> bool {
        let Some(file) = self.file.take() else {
            return false;
        };
        let Some((temp, meta)) = self.pending.take() else {
            return !self.failed;
        };
        let ok = !self.failed && file.sync_all().is_ok();
        drop(file);
        if ok
            && self.document.as_ref().is_some_and(|path| {
                yarixos_rt::fs::metadata(path) == Ok(meta)
                    && yarixos_rt::fs::rename(&temp, path).is_ok()
            })
        {
            return true;
        }
        let _ = yarixos_rt::fs::remove_file(&temp);
        false
    }
    fn read_document(&mut self, out: &mut [u8]) -> Option<usize> {
        self.file.as_ref()?.read(out).ok()
    }
    fn write_document(&mut self, data: &[u8]) -> Option<usize> {
        use yarixos_rt::fs::SeekFrom;
        let file = self.file.as_ref()?;
        let written = (|| {
            let offset = file.seek(SeekFrom::Current(0)).ok()?;
            if offset + data.len() as u64 > 65535 {
                return None;
            }
            if data.is_empty() {
                file.set_len(offset).ok()?;
            } else {
                file.write_all(data).ok()?;
            }
            Some(data.len())
        })();
        self.failed |= written.is_none();
        written
    }

    fn clock(&self) -> [u16; 5] {
        // Some guests synchronize startup by repeatedly reading DOS time.
        // Yield between bursts instead of burning the instruction budget.
        let reads = self.clock_reads.get().wrapping_add(1);
        self.clock_reads.set(reads);
        if reads % 16 == 0 && reads <= 2048 {
            yarixos_rt::time::sleep(yarixos_rt::time::Duration::from_millis(10));
        }
        let d = yarixos_rt::time::DateTime::now_utc()
            .unwrap_or_else(|_| yarixos_rt::time::DateTime::from_unix_ns(0));
        [
            d.year as u16,
            (d.month * 256 + d.day) as u16,
            ((d.weekday + 1) % 7) as u16,
            (d.hour * 256 + d.minute) as u16,
            (d.second * 256 + d.nanosecond / 10_000_000) as u16,
        ]
    }
    fn key_state(&mut self, vk: u16) -> u16 {
        let Some(w) = self.window.as_mut() else {
            return 0;
        };
        let m = w.parts().1.modifiers;
        if match vk {
            16 => m.shift,
            17 => m.ctrl,
            18 => m.alt,
            _ => false,
        } {
            0x8000
        } else {
            0
        }
    }
    fn take_paste(&mut self, command: u16) -> Option<String> {
        let pending = &mut self.window.as_mut()?.parts().1.paste_text;
        if pending.as_ref()?.0 == command {
            pending.take().map(|v| v.1)
        } else {
            None
        }
    }
    fn clipboard(&mut self, text: Option<&str>) {
        if let Some(w) = self.window.as_mut() {
            let (ui, app) = w.parts();
            ui.focus(app.area);
            ui.request(match text {
                Some(s) => {
                    let mut preview = s.replace("\r\n", "\n");
                    preview.truncate(preview.floor_char_boundary(yarixos_proto::MAX_CLIPBOARD));
                    app.published_text = Some(preview.clone());
                    Request::SetClipboard(preview)
                }
                None => Request::GetClipboard,
            });
        }
    }
    fn find_text(&mut self) {
        if let Some(w) = self.window.as_mut() {
            let (ui, app) = w.parts();
            if app.editor {
                let repeat = app.repeat.is_some() && app.repeat == app.last_command;
                app.update(ui, if repeat { Action::Next } else { Action::Find });
            }
        }
    }
    fn millis(&self) -> u64 {
        yarixos_rt::time::Instant::now().as_nanos() / 1_000_000
    }
    fn wait_ms(&mut self, n: u64) -> Result<(), Error> {
        yarixos_rt::time::sleep(yarixos_rt::time::Duration::from_millis(n));
        Ok(())
    }
    fn choose(&mut self, save: bool) -> bool {
        if self.file.is_some() {
            return false;
        }
        if let Some(path) = visual::pick(save, self.classic) {
            // The native save dialog confirms replacement of existing files.
            self.replace = save && yarixos_rt::fs::metadata(&path).is_ok();
            self.document = Some(path);
            true
        } else {
            false
        }
    }
    fn input(&mut self, frame: Frame<'_>, deadline: Option<u64>) -> Result<Input, Error> {
        self.approved = None;
        self.clock_reads.set(0);
        let editor = frame.text.is_some();
        let classic = self.classic;
        let title = if classic {
            frame.title.into()
        } else {
            alloc::format!("W16Run — {}", frame.title)
        };
        if self.window.is_none() {
            let files = self.executable.eq_ignore_ascii_case("WINFILE.EXE");
            let run = frame
                .commands
                .iter()
                .find(|(_, n)| {
                    frame.mdi
                        && frame
                            .commands
                            .iter()
                            .any(|(_, s)| s == "About Program Manager...")
                        && n.trim_end_matches('.').eq_ignore_ascii_case("Run")
                })
                .map(|v| v.0);
            if run.is_some()
                && let Ok(entries) = yarixos_rt::fs::read_dir(self.dir)
            {
                self.siblings = entries
                    .take(1024)
                    .flatten()
                    .filter(|e| {
                        e.is_file()
                            && e.size <= 4 * 1024 * 1024
                            && e.name.len() > 4
                            && e.name.len() <= 64
                            && e.name.is_ascii()
                            && e.name[e.name.len() - 4..].eq_ignore_ascii_case(".exe")
                            && !e.name.eq_ignore_ascii_case(self.executable)
                            && !e.name.contains(['/', char::from(92), ':'])
                    })
                    .map(|e| e.name)
                    .take(128)
                    .collect();
                self.siblings
                    .sort_by_cached_key(|s| match s.to_ascii_uppercase().as_str() {
                        "NOTEPAD.EXE" => (0, s.clone()),
                        "CLOCK.EXE" => (1, s.clone()),
                        "WINMINE.EXE" => (2, s.clone()),
                        _ => (3, s.clone()),
                    });
            }
            let mut group = run.map(|id| group::Group::new(id, self.dir, &self.siblings));
            let (w, h) = if editor {
                (620, 410)
            } else if let Some((w, h)) = frame.size {
                (u32::from(w).clamp(160, 1000), u32::from(h).clamp(120, 700))
            } else {
                (640, 480)
            };
            // The guest size describes its client canvas. Reserve the menu
            // row separately to avoid resampling glyphs at fractional scale.
            let h = if !editor && classic && !frame.commands.is_empty()
                || self.executable.eq_ignore_ascii_case("CARDFILE.EXE")
            {
                h + 22
            } else {
                h
            };
            self.window = Some(
                WindowSession::open(&WindowOptions::new(&title, w, h), |ui, cx| {
                    style(ui, classic, run.is_none());
                    let mut menus = Vec::new();

                    let mut area = WidgetId::NONE;
                    let mut bar = WidgetId::NONE;
                    let mut find = WidgetId::NONE;
                    ui.build(|b| {
                        b.column().fill().children(|b| {
                            if !frame.commands.is_empty() {
                                b.row().spacing(if classic { 0 } else { 4 }).children(|b| {
                                    let mut add_menu = |name: &str, items: &[(u16, String)]| {
                                        let mut button = WidgetId::NONE;
                                        let b = b.button(name);
                                        (if classic { b.flat() } else { b })
                                            .on_click(Action::Menu(menus.len()))
                                            .bind(&mut button);
                                        let actions = items.to_vec();
                                        menus.push((button, actions));
                                    };
                                    if frame.groups.is_empty() {
                                        add_menu("File", frame.commands);
                                    } else {
                                        for (name, start, end) in frame.groups {
                                            add_menu(name, &frame.commands[*start..*end]);
                                        }
                                    }
                                });
                            }
                            if let Some(text) = frame.text {
                                b.row().spacing(6).bind(&mut bar).children(|b| {
                                    b.text_field("").fill().bind(&mut find);
                                    b.button("Find next").on_click(Action::Next);
                                    b.button("Close").on_click(Action::Hide);
                                });
                                b.text_area(&text.replace("\r\n", "\n"))
                                    .mono()
                                    .fill()
                                    .bind(&mut area);
                            } else {
                                let canvas = b
                                    .canvas(yarixos_gfx::Color::hex(0xffffff))
                                    .fill()
                                    .focusable();
                                let canvas = canvas.capture_tab();
                                canvas.on_event(Action::Canvas).bind(&mut area);
                            }
                        });
                    });
                    ui.focus(area);
                    if editor {
                        ui.set_visible(bar, false);
                    }
                    let keys = frame.accels.to_vec();
                    let repeat = keys
                        .as_chunks::<5>()
                        .0
                        .iter()
                        .find(|a| a[0] & 0x1d == 1 && a[1] == 0x72 && a[2] == 0)
                        .map(|a| u16::from_le_bytes([a[3], a[4]]));
                    ui.on_key(move |key, m, focus| {
                        if let Some(id) = run
                            && m.ctrl
                            && key == Key::Char('r')
                        {
                            return Some(Action::Command(id));
                        }
                        if !editor && !files && !m.alt && !m.ctrl && matches!(key, Key::Tab) {
                            return Some(Action::Canvas(CanvasEvent::KeyDown { key, mods: m }));
                        }
                        if files && m.alt && key == Key::Enter {
                            return Some(Action::Command(110));
                        }
                        if files && m.ctrl && key == Key::Char('n') {
                            return Some(Action::Command(1106));
                        }
                        if files
                            && !m.alt
                            && (browser::navigation(key)
                                || (m.ctrl && matches!(key, Key::F(4 | 6) | Key::Tab)))
                        {
                            return Some(Action::Canvas(CanvasEvent::KeyDown { key, mods: m }));
                        }
                        if classic && editor && matches!(key, Key::Left | Key::Right) {
                            return Some(Action::MoveMenu(key == Key::Right));
                        }
                        if editor && key == Key::Enter && focus == Some(find) {
                            return Some(Action::Next);
                        }
                        if editor && key == Key::Escape {
                            return Some(Action::Hide);
                        }
                        if let Key::F(n) = key {
                            if editor && n == 3 && !m.ctrl && !m.alt && !m.shift {
                                return Some(Action::Next);
                            }
                            let mods =
                                (m.shift as u8) * 4 + (m.ctrl as u8) * 8 + (m.alt as u8) * 16;
                            for item in keys.as_chunks::<5>().0 {
                                if item[0] & 0x1d == mods | 1
                                    && u16::from_le_bytes([item[1], item[2]]) == 0x6f + n as u16
                                {
                                    return Some(Action::Command(u16::from_le_bytes([
                                        item[3], item[4],
                                    ])));
                                }
                                if item[0] & 128 != 0 {
                                    break;
                                }
                            }
                        }
                        if let Key::Char(c) = key {
                            let mods =
                                (m.shift as u8) * 4 + (m.ctrl as u8) * 8 + (m.alt as u8) * 16;
                            for item in keys.as_chunks::<5>().0 {
                                if item[0] & 0x1c == mods
                                    && c.to_ascii_uppercase() as u32
                                        == u16::from_le_bytes([item[1], item[2]]) as u32
                                {
                                    return Some(Action::Command(u16::from_le_bytes([
                                        item[3], item[4],
                                    ])));
                                }
                                if item[0] & 128 != 0 {
                                    break;
                                }
                            }
                            if m.alt && !m.ctrl {
                                return Some(Action::Mnemonic(c.to_ascii_lowercase()));
                            }
                            if editor && m.ctrl && c == 'f' {
                                return Some(Action::Find);
                            }
                        }
                        None
                    });
                    ui.on_resize(Action::Resize);
                    ui.on_close_requested(Action::Close);
                    Edit {
                        cx: cx.clone(),
                        accepts_drop: false,
                        reading_drop: false,
                        dropped: None,
                        find,
                        bar,
                        next: 0,
                        repeat,
                        last_command: None,
                        prefill: None,
                        browser: files.then(|| browser::Browser::new(cx.clone(), self.dir.into())),
                        launcher: run.is_some(),
                        group: group.take(),
                        area,
                        menus,
                        mnemonics: Vec::new(),
                        menu_index: 0,
                        opening: None,
                        initialized_menu: false,
                        deferred_key: None,
                        menu_flags: Vec::new(),
                        pending: VecDeque::new(),
                        drawing: Vec::new(),
                        viewport: visual::Viewport::new(frame.size),
                        local_bitmap: false,
                        published_text: None,
                        paste_wait: None,
                        paste_text: None,
                        modifiers: Modifiers::default(),
                        blocked: yarixos_w16::presentation::unavailable_commands(self.executable),
                        selection: (0, 0),
                        title: title.clone(),
                        editor,
                    }
                })
                .map_err(|_| Error::UnsupportedWindow)?,
            );
            if let (Some(window), Some(icon)) = (self.window.as_mut(), self.icon.as_deref()) {
                let _ = window.set_icon(icon);
            }
        }
        let window = self.window.as_mut().ok_or(Error::UnsupportedWindow)?;
        let (ui, app) = window.parts();
        if let Some(g) = &mut app.group {
            g.paint(ui, app.area);
        }
        // Refresh popup contents after guest menu mutations. Reuse existing
        // header widgets so an edit control keeps its selection and focus.
        app.mnemonics.clear();
        for (i, (button, items)) in app.menus.iter_mut().enumerate() {
            let (name, commands) = if let Some((name, start, end)) = frame.groups.get(i) {
                (name.as_str(), &frame.commands[*start..*end])
            } else if i == 0 && frame.groups.is_empty() && !frame.commands.is_empty() {
                ("File", frame.commands)
            } else {
                ui.set_visible(*button, false);
                items.clear();
                continue;
            };
            ui.set_visible(*button, true);
            ui.set_text(*button, name);
            app.mnemonics
                .push(name.chars().next().map(|c| c.to_ascii_lowercase()));
            if items.as_slice() != commands {
                items.clear();
                items.extend_from_slice(commands);
            }
        }
        app.accepts_drop = frame.accepts_drop;
        app.local_bitmap = frame.local_bitmap;
        if app.menu_flags != frame.menu_flags {
            app.menu_flags = frame.menu_flags.to_vec();
        }
        if let Some(ch) = app.deferred_key.take() {
            app.update(
                ui,
                Action::Canvas(CanvasEvent::KeyDown {
                    key: Key::Char(ch),
                    mods: Modifiers::CTRL,
                }),
            );
        }
        if let Some(i) = app.opening.take() {
            app.update(ui, Action::ShowMenu(i));
        }
        if app.editor != editor {
            return Err(Error::UnsupportedWindow);
        }
        if app.title != title {
            ui.set_title(&title);
            app.title = title;
        }
        if let Some(text) = frame.text {
            let mut opts = ui.text_options(app.area);
            opts.wrap = frame.wrap;
            opts.plain = classic;
            ui.set_text_options(app.area, opts);
            let local = text.replace("\r\n", "\n");
            let changed = ui.text(app.area) != local;
            if changed {
                ui.set_text(app.area, &local);
            }
            if changed || frame.selection != app.selection {
                let index = |i| text.get(..i).map_or(0, |s| s.replace("\r\n", "\n").len());
                ui.select_text(app.area, index(frame.selection.0)..index(frame.selection.1));
            }
        } else if !app.launcher
            && app.browser.is_none()
            && (app.viewport.resize(frame.size) || app.drawing != frame.drawing)
        {
            app.drawing = frame.drawing.to_vec();
            app.viewport.draw(ui, app.area, &app.drawing);
        }
        if editor && deadline.is_none() {
            yarixos_rt::println!("w16run: awaiting input");
        }
        if window
            .pump(deadline, |app| !app.pending.is_empty())
            .map_err(|_| Error::UnsupportedWindow)?
            .is_some()
        {
            return Err(Error::UnsupportedWindow);
        }
        let (ui, app) = window.parts();
        let edit = if editor {
            let range = ui.text_selection(app.area);
            let text = ui.text(app.area);
            let index = |i| {
                text.get(..i)
                    .map_or(0, |s| i + s.bytes().filter(|&b| b == 10).count())
            };
            app.selection = (index(range.start), index(range.end));
            Some((text.replace("\n", "\r\n"), app.selection.0, app.selection.1))
        } else {
            None
        };
        let mut event = app.pending.pop_front();
        if let Some([0x117, i, _, _]) = event {
            app.initialized_menu = true;
            app.opening = Some(i as usize);
        } else if let Some([0x116, key, _, _]) = event {
            app.deferred_key = char::from_u32(key as u32);
        }
        if let Some([0x111, id, 0, 0]) = event
            && let Some((_, name)) = app
                .menus
                .iter()
                .flat_map(|(_, m)| m)
                .find(|(cmd, _)| *cmd == id)
        {
            let label = name.split('\t').next().unwrap_or("").trim_end_matches('.');
            if label == "About" || label.starts_with("About ") {
                let title = label.strip_prefix("About ").unwrap_or(self.executable);
                info::about(title, self.executable, self.icon.as_deref());
                // A completed shell dialog wakes GetMessage with WM_NULL.
                event = Some([0, 0, 0, 0]);
            }
        }
        Ok(Input { event, edit })
    }
    fn question(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        ask(self.classic, title, text)
    }
    fn message(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        if let Some(name) = title.strip_prefix("About ") {
            info::about(name, text, self.icon.as_deref());
            return Ok(1);
        }
        notice(self.classic, title, text)
    }
}
fn notice(classic: bool, title: &str, text: &str) -> Result<u16, Error> {
    let status = yarixos_app::run(WindowOptions::new("W16Run", 440, 240), |ui, cx| {
        style(ui, classic, false);
        ui.build(|b| {
            b.column().fill().padding(18).spacing(12).children(|b| {
                b.title(title);
                b.label(text).wrap();
                b.spacer();
                b.row().children(|b| {
                    b.spacer();
                    b.button("OK").primary().default_button().on_click(());
                });
            });
        });
        ui.on_key(|k, _, _| matches!(k, Key::Escape | Key::Enter).then_some(()));
        Dialog(cx.clone())
    });
    if status == 0 {
        Ok(1)
    } else {
        Err(Error::UnsupportedDialog)
    }
}
fn sibling<'a>(names: &'a [String], requested: &str) -> Option<&'a str> {
    let name = requested.trim().trim_matches('"');
    names.iter().map(String::as_str).find(|s| {
        s.eq_ignore_ascii_case(name)
            || s.get(..s.len().saturating_sub(4))
                .is_some_and(|stem| stem.eq_ignore_ascii_case(name))
    })
}
fn ask(classic: bool, title: &str, text: &str) -> Result<u16, Error> {
    let result = Rc::new(RefCell::new(2));
    let status = yarixos_app::run(WindowOptions::new("W16Run", 480, 200), |ui, cx| {
        style(ui, classic, false);
        ui.build(|b| {
            b.column().fill().padding(18).spacing(12).children(|b| {
                b.title(title);
                b.label(text).wrap();
                b.spacer();
                b.row().spacing(8).children(|b| {
                    b.spacer();
                    b.button("Cancel").on_click(2);
                    b.button("No").on_click(7);
                    b.button("Yes").primary().default_button().on_click(6);
                });
            });
        });
        ui.on_close_requested(2);
        ui.on_key(|k, _, _| match k {
            Key::Escape => Some(2),
            Key::Char('n') => Some(7),
            Key::Enter | Key::Char('y') => Some(6),
            _ => None,
        });
        Question(cx.clone(), result.clone())
    });
    if status == 0 {
        Ok(result.take())
    } else {
        Err(Error::UnsupportedDialog)
    }
}
fn main() -> i32 {
    let mut io = Io::take();
    let mut args = process::args().skip(1).peekable();
    let (mut trace, mut probe, mut inspect, mut imports, mut replace) =
        (false, false, false, false, false);
    let mut install_only = false;
    let mut child = false;
    let mut classic = true;
    let mut document = None;
    while let Some(&opt) = args.peek() {
        match opt {
            "--install" => install_only = true,
            "--from-group" => child = true,
            "--classic" => classic = true,
            "--native" => classic = false,
            "--trace" => trace = true,
            "--probe" => probe = true,
            "--inspect" => inspect = true,
            "--imports" => imports = true,
            "--document" | "--replace" if document.is_none() => {
                args.next();
                replace = opt == "--replace";
                document = args.next().map(|p| env::absolute(p).into_owned());
                continue;
            }
            _ => break,
        }
        args.next();
    }
    let Some(path) = args.next().filter(|_| args.next().is_none()) else {
        let _ = writeln!(
            io.err(),
            "usage: w16run [--install] [--classic|--native] [--inspect|--imports|--probe] [--trace] [--document PATH|--replace PATH] FILE"
        );
        return 2;
    };
    let absolute = env::absolute(path);
    let (dir, base) = absolute.rsplit_once('/').unwrap_or(("", path));
    if install_only
        && (imports
            || inspect
            || !base.eq_ignore_ascii_case("INSTALL.EXE")
                && !base.eq_ignore_ascii_case("INSTALL.INF")
            || !yarixos_rt::fs::exists(&absolute))
    {
        let _ = writeln!(
            io.err(),
            "Expected --install with an existing INSTALL.EXE or INSTALL.INF"
        );
        return 2;
    }
    let mut installed = None;
    if !imports
        && !inspect
        && yarixos_rt::fs::exists(&absolute)
        && (install_only || base.eq_ignore_ascii_case("INSTALL.EXE"))
    {
        let plan = install::read(&alloc::format!("{dir}/INSTALL.INF"), 65536)
            .and_then(|b| yarixos_w16::package::Plan::parse(&b));
        if let Some(plan) = plan {
            let dest = install::destination(&plan);
            let exists = yarixos_rt::fs::exists(&dest);
            if !install_only {
                let verb = if exists {
                    "Run existing installation"
                } else {
                    "Install and run"
                };
                if ask(
                    classic,
                    "W16Run Setup",
                    &alloc::format!(
                        "{verb} {}?\nC:\\{} maps to /data/w16run/apps/{}\nOnly continue if you trust this software.",
                        plan.program,
                        plan.folder,
                        plan.folder
                    ),
                ) != Ok(6)
                {
                    return 0;
                }
            }
            if !exists {
                match install::install(dir, &plan) {
                    Ok(n) => {
                        event(base, "Info", format_args!("installed {n} files at {dest}"));
                    }
                    Err(e) => {
                        event(base, "Error", format_args!("install failed: {e}"));
                        let _ = writeln!(io.err(), "W16Run: {e}");
                        if !install_only {
                            let _ = notice(classic, "Installation failed", e);
                        }
                        return 1;
                    }
                }
            }
            let _ = writeln!(io.out, "Installed at {dest}\nRun with w16run {dest}");
            if install_only {
                return 0;
            }
            installed = Some(dest);
        } else if install_only {
            let _ = writeln!(
                io.err(),
                "Expected an INSTALL.INF package with ZIP payloads"
            );
            return 1;
        }
    }
    let path = installed.as_deref().unwrap_or(path);
    let absolute = env::absolute(path);
    let dir = absolute.rsplit_once('/').map_or("", |v| v.0);
    let folder = install::folder(dir);
    if folder.is_some() && !inspect && !imports {
        probe = true;
    }
    let image = path.rsplit('/').next().unwrap_or(path);
    let mode = if imports {
        "imports"
    } else if inspect {
        "inspect"
    } else if probe {
        "probe"
    } else {
        "run"
    };
    event(image, "Info", format_args!("start {mode}"));
    let result = (|| {
        let file = File::open(&env::absolute(path)).map_err(|_| "cannot open file")?;
        let n = file.metadata().map_err(|_| "cannot stat file")?.len();
        if n > 4 * 1024 * 1024 {
            return Err("file exceeds 4 MiB");
        }
        let mut bytes = alloc::vec![0;n as usize];
        file.read_exact(&mut bytes)
            .map_err(|_| "cannot read file")?;
        Ok(bytes)
    })();
    let bytes = match result {
        Ok(b) => b,
        Err(e) => {
            event(image, "Error", format_args!("open: {e}"));
            let _ = writeln!(io.err(), "W16Run: {e}");
            return 1;
        }
    };
    if imports {
        let mut total = 0;
        let mut missing = 0;
        let report = yarixos_w16::imports(&bytes, |module, ordinal, symbol, known| {
            total += 1;
            missing += usize::from(!known);
            let state = if known { "mapped" } else { "missing" };
            let module = String::from_utf8_lossy(module);
            if let Some(s) = symbol {
                let _ = writeln!(
                    io.out,
                    "{state} {module:?} {:?}",
                    String::from_utf8_lossy(s)
                );
            } else {
                let _ = writeln!(io.out, "{state} {module:?} #{ordinal}");
            }
        });
        if let Err(e) = report {
            event(image, "Error", format_args!("imports: {e:?}"));
            let _ = writeln!(io.err(), "W16Run: {e:?}");
            return 1;
        }
        event(
            image,
            if missing > 0 { "Warning" } else { "Info" },
            format_args!("{missing} of {total} imports outside built-in table"),
        );
        let _ = writeln!(io.out, "{total} import records, {missing} missing");
        if total > 0 {
            let _ = writeln!(
                io.out,
                "Built-in import coverage {}% ({}/{} records). Runtime behavior untested.",
                (total - missing) * 100 / total,
                total - missing,
                total
            );
        }
        return 0;
    }
    let absolute = env::absolute(path);
    let dir = absolute.rsplit_once('/').map_or("", |v| v.0);
    let sibling_dll = |module: &str| {
        let f = File::open(&alloc::format!("{dir}/{module}.DLL")).ok()?;
        let len = f.metadata().ok()?.len();
        if len > 1024 * 1024 {
            return None;
        }
        let mut buf = alloc::vec![0;len as usize];
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    };
    let mut stopped = None;
    let result = if probe {
        Image::probe_with(&bytes, sibling_dll)
    } else {
        Image::load_with(&bytes, sibling_dll)
    }
    .and_then(|img| {
        let drive_path = if install::folder(dir).is_none()
            && yarixos_rt::fs::exists(&alloc::format!("{dir}/W16RUN.REG"))
        {
            use yarixos_crypto::hash::{Hash, Sha256};
            let mut hash = Sha256::new();
            hash.update(absolute.as_bytes());
            hash.update(&[0]);
            hash.update(&bytes);
            let id = u128::from_le_bytes(hash.finalize()[..16].try_into().unwrap());
            alloc::format!("{}/standalone/{id:032x}.drive", yarixos_w16::package::ROOT)
        } else {
            alloc::format!("{dir}/.drive")
        };
        let icon = yarixos_w16::icon::application_icon(&bytes);
        drop(bytes);
        if inspect {
            let (cs, ip) = img.entry();
            let _ = writeln!(
                io.out,
                "W16Run NE: {} segments, {} fixups, entry {cs:04x}:{ip:04x}",
                img.segment_count(),
                img.patches()
            );
            for m in img.modules() {
                let _ = writeln!(io.out, "  {:?}", core::str::from_utf8(m).unwrap_or("?"));
            }
            Ok(0)
        } else {
            let mut desktop = Desktop {
                drive_path,
                bitmap_glyphs: core::cell::RefCell::new(yarixos_gfx::GlyphCache::new(32768)),
                icon,
                transport: None,
                audio: None,
                from_group: child,

                classic,
                clock_reads: Default::default(),
                dir: if dir.is_empty() { "/" } else { dir },
                executable: absolute.rsplit('/').next().unwrap_or(""),
                siblings: Vec::new(),
                approved: None,
                io: &mut io,
                warnings_left: 32,
                trace_left: if trace { 1024 } else { 0 },
                replace,
                window: None,
                document,
                file: None,
                pending: None,
                failed: false,
            };
            let run = img.run_diagnostic(&mut desktop);
            drop(desktop);
            run.map_err(|(cs, ip, e)| {
                stopped = Some((cs, ip));
                let _ = writeln!(io.err(), "W16Run stopped at {cs:04x}:{ip:04x}");
                e
            })
        }
    });
    match &result {
        Ok(code) => event(
            image,
            if *code == 0 { "Info" } else { "Warning" },
            format_args!("{mode} finished, code {code}"),
        ),
        Err(e) => {
            let at = stopped.map_or_else(
                || String::from("load"),
                |(cs, ip)| alloc::format!("{cs:04x}:{ip:04x}"),
            );
            let cause = match e {
                Error::MissingCall {
                    module,
                    name,
                    ordinal,
                } => alloc::format!("missing {}", api_label(module, name, *ordinal)),
                _ => alloc::format!("{e:?}"),
            };
            event(image, "Error", format_args!("{at}: {cause}"));
        }
    }
    if child && let Err(e) = &result {
        let detail = match e {
            Error::MissingCall {
                module, ordinal, ..
            } => alloc::format!(
                "Unsupported call to {} #{}",
                String::from_utf8_lossy(module),
                ordinal
            ),
            Error::UnsupportedWindow => {
                "This application requires an unsupported window type.".into()
            }
            Error::UnsupportedDialog => "This dialog requires unsupported controls.".into(),

            _ => alloc::format!("W16Run stopped ({e:?})"),
        };
        let _ = notice(
            classic,
            &alloc::format!("Cannot run {}", path.rsplit('/').next().unwrap_or(path)),
            &detail,
        );
    }
    match result {
        Ok(code) => code as i32,
        Err(Error::MissingCall {
            module,
            name,
            ordinal,
        }) => {
            let _ = writeln!(
                io.err(),
                "W16Run: missing {:?}!{:?} #{ordinal}",
                String::from_utf8_lossy(&module),
                String::from_utf8_lossy(&name)
            );
            1
        }
        Err(e) => {
            let _ = writeln!(io.err(), "W16Run: {e:?}");
            1
        }
    }
}
