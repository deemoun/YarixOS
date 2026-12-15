//! Input routing: pointer hit testing, grabs (move, resize, client, shell), enter/leave,
//! cursor shapes, global shortcuts and keyboard delivery.

use yarixos_gfx::{Point, Rect};
use yarixos_proto::{Button, Edges, Event, Key, KeyState, Modifiers};

use crate::cursor::CursorKind;
use crate::engine::{Engine, Grab};
use crate::keymap::KeyEvent;
use crate::look::dist2;
use crate::shell::{LauncherEntry, LauncherHit, MenuAnchor, MenuItem, PanelHit};
use crate::window::{Ctl, Mode, Zone};
use crate::HostAction;

/// A pressed shell item (activated on release over the same item).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellTarget {
    Panel(PanelHit),
    Launcher(LauncherHit),
    Menu(usize),
    Switcher(usize),
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Switcher(Option<usize>),
    Menu(Option<usize>),
    Launcher(LauncherHit),
    Panel(PanelHit),
    Window(u32, Zone),
    Desktop,
}

/// Double-click on a title bar: two presses within this time and distance.
const DOUBLE_CLICK_MS: u64 = 400;
const DOUBLE_CLICK_DIST: i32 = 4;
/// Smallest content size an interactive resize can produce.
const MIN_CONTENT: (i32, i32) = (120, 48);
/// Characters accepted in the launcher search field.
const MAX_QUERY: usize = 48;

fn button_bit(b: Button) -> u8 {
    match b {
        Button::Left => 1,
        Button::Right => 2,
        Button::Middle => 4,
        Button::Back => 8,
        Button::Forward => 16,
    }
}

fn edge_cursor(e: u8) -> CursorKind {
    let (h, v) = (e & (Edges::LEFT | Edges::RIGHT), e & (Edges::TOP | Edges::BOTTOM));
    match (h, v) {
        (0, _) => CursorKind::ResizeNs,
        (_, 0) => CursorKind::ResizeEw,
        (Edges::LEFT, Edges::TOP) | (Edges::RIGHT, Edges::BOTTOM) => CursorKind::ResizeNwse,
        _ => CursorKind::ResizeNesw,
    }
}

fn is_modifier(k: Key) -> bool {
    matches!(k, Key::Shift | Key::Ctrl | Key::Alt | Key::AltGr | Key::Logo | Key::CapsLock)
}

impl Engine {
    pub(crate) fn hit(&self, p: Point) -> Hit {
        if self.switcher.open {
            return match self.switcher.hit(p) {
                Some(h) => Hit::Switcher(h),
                None => Hit::Switcher(None),
            };
        }
        if let Some(h) = self.menu.hit(p) {
            return Hit::Menu(h);
        }
        if self.launcher_active()
            && let Some(h) = self.launcher.hit(p) {
                return Hit::Launcher(h);
            }
        if !self.panel_hidden()
            && let Some(h) = self.panel.hit(p) {
                return Hit::Panel(h);
            }
        for w in self.wins.iter().rev() {
            if !w.interactive() {
                continue;
            }
            if let Some(z) = w.hit(p, &self.look) {
                return Hit::Window(w.id, z);
            }
        }
        Hit::Desktop
    }

    fn set_cursor(&mut self, k: Option<CursorKind>) {
        if self.cursor != k {
            if self.sw_cursor {
                self.damage.add(self.cursor_rect());
            }
            self.cursor = k;
            self.cursor_changed = true;
            if self.sw_cursor {
                self.damage.add(self.cursor_rect());
            }
        }
    }

    /// Screen rect of the software cursor.
    pub(crate) fn cursor_rect(&self) -> Rect {
        let Some(k) = self.cursor else { return Rect::EMPTY };
        let img = self.cursors.get(k);
        Rect::new(self.pointer.x - img.hotspot.x, self.pointer.y - img.hotspot.y, img.width, img.height)
    }

    pub(crate) fn pointer_leave(&mut self) {
        if let Some(id) = self.pointer_win.take()
            && let Some(i) = self.idx(id) {
                let (c, cid) = (self.wins[i].client, self.wins[i].cid);
                self.send(c, Event::PointerLeave { window: cid });
            }
    }

    /// Re-evaluates what is under the (unmoved) pointer after the scene changed.
    pub(crate) fn refresh_pointer(&mut self) {
        if self.grab == Grab::None {
            self.hover();
        }
    }

    /// Capture ends on focus loss or window teardown. Restore hover at the old position.
    pub(crate) fn set_capture(&mut self, owner: Option<u32>) {
        if self.capture == owner {
            return;
        }
        self.capture = owner;
        self.capture_absolute = None;
        self.grab = Grab::None;
        self.buttons = 0;
        self.hover();
    }
    /// Update hover highlights, enter/leave events and the cursor at the pointer position.
    fn hover(&mut self) {
        if self.capture.is_some() {
            self.set_cursor(None);
            return;
        }
        let p = self.pointer;
        let hit = self.hit(p);
        let held = match self.grab {
            Grab::Shell(t) => Some(t),
            _ => None,
        };
        // Shell highlights.
        let ph = match hit {
            Hit::Panel(PanelHit::Bar) => None,
            Hit::Panel(h) if held.is_none_or(|t| t == ShellTarget::Panel(h)) => Some(h),
            _ => None,
        };
        if self.panel.hover != ph {
            for h in [self.panel.hover, ph].into_iter().flatten() {
                self.dirty_panel_item(h);
            }
            self.panel.hover = ph;
        }
        let lh = match hit {
            Hit::Launcher(h @ (LauncherHit::App(_) | LauncherHit::Page(_) | LauncherHit::Power)) => Some(h),
            _ => None,
        };
        if self.launcher.hover != lh {
            self.launcher.hover = lh;
            if let Some(LauncherHit::App(k)) = lh {
                self.launcher.sel = k;
            }
            self.dirty_launcher();
        }
        let mh = match hit {
            Hit::Menu(h) => h,
            _ => None,
        };
        if self.menu.hover != mh {
            self.menu.hover = mh;
            if mh.is_some() {
                self.menu.sel = None;
            }
            self.menu.dirty = true;
            self.damage.add(self.menu.rect);
        }
        let sh = match hit {
            Hit::Switcher(h) => h,
            _ => None,
        };
        if self.switcher.open && self.switcher.hover != sh {
            for k in [self.switcher.hover, sh].into_iter().flatten() {
                self.dirty_switcher_tile(k);
            }
            self.switcher.hover = sh;
        }
        // Title-bar button highlights.
        let ctl_hover = match (hit, self.grab) {
            (Hit::Window(id, Zone::Button(c)), Grab::None) => Some((id, c)),
            (Hit::Window(id, Zone::Button(c)), Grab::Ctl { win, ctl }) if win == id && ctl == c => Some((id, c)),
            _ => None,
        };
        for i in 0..self.wins.len() {
            let want = ctl_hover.filter(|(id, _)| *id == self.wins[i].id).map(|(_, c)| c);
            if self.wins[i].hover != want {
                self.wins[i].hover = want;
                self.wins[i].title_dirty = true;
                let f = self.wins[i].frame;
                self.damage.add(Rect::new(f.x, f.y, f.w, self.look.title_h));
            }
        }
        // Client enter / leave / motion.
        match hit {
            Hit::Window(id, Zone::Content(pt)) => {
                let i = self.idx(id).unwrap_or(0);
                let (c, cid) = (self.wins[i].client, self.wins[i].cid);
                if self.pointer_win != Some(id) {
                    self.pointer_leave();
                    self.pointer_win = Some(id);
                    self.send(c, Event::PointerEnter { window: cid, x: pt.x, y: pt.y });
                } else {
                    self.send(c, Event::PointerMotion { window: cid, x: pt.x, y: pt.y });
                }
                let shape = self.wins[i].cursor;
                self.set_cursor(CursorKind::from_shape(shape));
            }
            Hit::Window(_, Zone::Edge(e)) => {
                self.pointer_leave();
                self.set_cursor(Some(edge_cursor(e)));
            }
            _ => {
                self.pointer_leave();
                self.set_cursor(Some(CursorKind::Arrow));
            }
        }
    }

    pub(crate) fn dirty_launcher(&mut self) {
        self.launcher.dirty = true;
        if self.launcher.open {
            self.damage.add(self.launcher.rect);
        }
    }

    // ---- pointer --------------------------------------------------------------------------

    /// Complete a tablet report. Devices may report only the axis that changed.
    pub fn pointer_axes(&mut self, now: u64, x: Option<i32>, y: Option<i32>) {
        let p = self.capture_absolute.unwrap_or(self.pointer);
        self.pointer_motion(now, x.unwrap_or(p.x), y.unwrap_or(p.y));
    }

    /// Absolute pointer motion to screen pixel `(x, y)` (clamped to the screen).
    pub fn pointer_motion(&mut self, now: u64, x: i32, y: i32) {
        self.now = self.now.max(now);
        if self.capture.is_some() {
            let p = Point::new(x, y);
            if let Some(old) = self.capture_absolute.replace(p) {
                self.pointer_motion_relative(now, x.saturating_sub(old.x), y.saturating_sub(old.y));
            }
            return;
        }
        let p = Point::new(x.clamp(0, self.screen.w - 1), y.clamp(0, self.screen.h - 1));
        if p == self.pointer {
            return;
        }
        if self.sw_cursor {
            self.damage.add(self.cursor_rect());
        }
        self.pointer = p;
        if self.sw_cursor {
            self.damage.add(self.cursor_rect());
        }
        match self.grab {
            Grab::Volume => self.drag_volume(),
            Grab::Move { .. } => self.drag_move(),
            Grab::Resize { .. } => self.drag_resize(),
            Grab::Client { win } => {
                if let Some(i) = self.idx(win) {
                    let o = self.content_origin(i);
                    let (c, cid) = (self.wins[i].client, self.wins[i].cid);
                    self.send(c, Event::PointerMotion { window: cid, x: p.x - o.x, y: p.y - o.y });
                }
            }
            _ => self.hover(),
        }
    }

    /// Relative pointer motion (mouse), in pixels.
    pub fn pointer_motion_relative(&mut self, now: u64, dx: i32, dy: i32) {
        if let Some(i) = self.capture.and_then(|id| self.idx(id)) {
            let w = &self.wins[i];
            self.send(w.client, Event::PointerDelta { window: w.cid, dx, dy });
            return;
        }
        let p = self.pointer;
        self.pointer_motion(now, p.x.saturating_add(dx), p.y.saturating_add(dy));
    }

    /// A button went down or up at the current pointer position.
    pub fn pointer_button(&mut self, now: u64, button: Button, pressed: bool) {
        self.now = self.now.max(now);
        let bit = button_bit(button);
        if let Some(i) = self.capture.and_then(|id| self.idx(id)) {
            let w = &self.wins[i];
            self.send(w.client, Event::PointerButton {
                window: w.cid, x: 0, y: 0, button, pressed, mods: self.kbd.mods(),
            });
            return;
        }
        if pressed {
            if self.buttons & bit != 0 {
                return;
            }
            self.file_drop = None;
            self.buttons |= bit;
            self.press(button);
        } else {
            if self.buttons & bit == 0 {
                return;
            }
            self.buttons &= !bit;
            self.release(button);
        }
    }

    /// Scrolling by `(dx, dy)` pixels (positive = towards the end of the content; a wheel
    /// notch is typically 48 px), delivered to the window under the pointer.
    pub fn pointer_scroll(&mut self, now: u64, dx: i32, dy: i32) {
        self.now = self.now.max(now);
        if self.launcher.open && self.launcher.classic && self.launcher.rect.contains(self.pointer) {
            if dy != 0 {
                self.launcher.hover = None;
                let steps = dy / 48;
                self.launcher.nav(0, if steps == 0 { dy.signum() } else { steps });
                self.dirty_launcher();
            }
            return;
        }
        let target = match self.grab {
            Grab::Client { win } => Some(win),
            Grab::None => match self.hit(self.pointer) {
                Hit::Window(id, Zone::Content(_)) => Some(id),
                _ => None,
            },
            _ => None,
        };
        if let Some(i) = target.and_then(|t| self.idx(t)) {
            let o = self.content_origin(i);
            let (c, cid, p) = (self.wins[i].client, self.wins[i].cid, self.pointer);
            self.send(c, Event::Scroll { window: cid, x: p.x - o.x, y: p.y - o.y, dx, dy });
        }
    }

    fn drag_volume(&mut self) {
        let track = self.panel.volume_track();
        let x = self.pointer.x - self.panel.rect.x - track.x;
        let value = (100 * x.clamp(0, track.w) / track.w) as u8;
        if self.panel.volume != Some(value) {
            self.panel.volume = Some(value);
            self.dirty_panel_item(PanelHit::Volume);
            self.actions.push_back(HostAction::SetVolume(value));
        }
    }

    fn press(&mut self, button: Button) {
        let p = self.pointer;
        let hit = self.hit(p);
        let left = button == Button::Left;
        let previous = self.last_desktop_click.take();
        if self.switcher.open {
            if let Hit::Switcher(Some(k)) = hit {
                self.switcher.sel = k;
                self.close_switcher(true);
            } else if !matches!(hit, Hit::Switcher(Some(_))) && !self.switcher.rect.contains(p) {
                self.close_switcher(false);
            }
            return;
        }
        if self.menu.open && matches!(self.menu.anchor, MenuAnchor::Calendar(_)) && left
            && matches!(hit, Hit::Menu(_) | Hit::Panel(PanelHit::Clock)) {
            let slop = i64::from(self.look.px(DOUBLE_CLICK_DIST));
            let double = self.calendar_click.is_some_and(|(t, q)| self.now.saturating_sub(t) <= DOUBLE_CLICK_MS && dist2(q, p) <= slop * slop);
            if double {
                self.close_menu();
                self.actions.push_back(HostAction::Launch { command: crate::apps::CALENDAR.into() });
            } else if matches!(hit, Hit::Panel(_)) {
                self.close_menu();
            } else {
                self.calendar_click = Some((self.now, p));
            }
            return;
        }
        self.calendar_click = None;
        if self.menu.open && !matches!(hit, Hit::Menu(_)) {
            self.close_menu();
            if !matches!(hit, Hit::Launcher(_)) {
                self.refresh_pointer();
                return;
            }
        }
        if self.launcher_active() && !matches!(hit, Hit::Launcher(_) | Hit::Menu(_)) {
            self.close_launcher();
            return;
        }
        let desktop_item = if hit == Hit::Desktop {
            (0..self.desktop_tiles.len()).find(|&i| crate::shell::desktop_rect(i, self.screen, &self.look).contains(p))
        } else { None };
        match hit {
            Hit::Desktop if left => {
                if let Some(i) = desktop_item {
                    if previous.is_some_and(|(old, t)| old == i && self.now.saturating_sub(t) <= DOUBLE_CLICK_MS) {
                        let link = (i != 0).then(|| self.desktop_items[i].command.clone());
                        self.actions.push_back(HostAction::OpenDesktop(link));
                    } else {
                        self.last_desktop_click = Some((i, self.now));
                    }
                }
            }
            Hit::Desktop if button == Button::Right => {
                let anchor = match desktop_item {
                    Some(i) if i > 0 && !self.desktop_items[i].command.starts_with("/media/") => MenuAnchor::DesktopItem(p, i, !self.file_clip.is_empty() && self.desktop_items[i].icon == yarixos_ui::Icon::Folder && !self.desktop_items[i].command.ends_with(".ylink")),
                    _ => MenuAnchor::Desktop(p, !self.file_clip.is_empty()),
                };
                self.open_menu(anchor);
            }
            Hit::Switcher(_) | Hit::Menu(None) | Hit::Launcher(LauncherHit::Inside) | Hit::Desktop => {}
            Hit::Menu(Some(i)) => {
                if left { self.grab = Grab::Shell(ShellTarget::Menu(i)); }
            }
            Hit::Launcher(LauncherHit::App(k)) if button == Button::Right => {
                if let Some(&LauncherEntry::App(app)) = self.launcher.matches.get(k) {
                    self.open_menu(MenuAnchor::Quick(p, app, self.pins.contains(&self.apps[app].command)));
                }
            }
            Hit::Panel(PanelHit::Quick(app)) if button == Button::Right => {
                self.open_menu(MenuAnchor::Quick(p, app, true));
            }
            Hit::Launcher(h) => {
                if left {
                    self.grab = Grab::Shell(ShellTarget::Launcher(h));
                }
            }
            Hit::Panel(PanelHit::Volume) if button == Button::Right => {
                let r = self.panel.volume_rect().translate(self.panel.rect.x, self.panel.rect.y);
                self.open_menu(MenuAnchor::Sound(r));
            }
            Hit::Panel(PanelHit::Volume) if left => {
                self.grab = Grab::Volume;
                self.drag_volume();
            }
            Hit::Panel(h) => {
                if left {
                    self.panel.pressed = Some(h);
                    self.dirty_panel_item(h);
                    self.grab = Grab::Shell(ShellTarget::Panel(h));
                }
            }
            Hit::Window(id, zone) => {
                self.activate(id);
                let Some(i) = self.idx(id) else { return };
                match zone {
                    Zone::Content(pt) => {
                        let (c, cid) = (self.wins[i].client, self.wins[i].cid);
                        if self.pointer_win != Some(id) {
                            self.pointer_leave();
                            self.pointer_win = Some(id);
                            self.send(c, Event::PointerEnter { window: cid, x: pt.x, y: pt.y });
                        }
                        let mods = self.kbd.mods();
                        self.send(c, Event::PointerButton { window: cid, x: pt.x, y: pt.y, button, pressed: true, mods });
                        self.grab = Grab::Client { win: id };
                    }
                    Zone::Title if left => {
                        let now = self.now;
                        let slop = self.look.px(DOUBLE_CLICK_DIST) as i64;
                        let double = self.last_title_click.is_some_and(|(t, q, w)| {
                            w == id && now.saturating_sub(t) <= DOUBLE_CLICK_MS && dist2(q, p) <= slop * slop
                        });
                        if double {
                            self.last_title_click = None;
                            if self.wins[i].resizable {
                                self.toggle_maximize(id);
                            }
                            return;
                        }
                        self.last_title_click = Some((now, p, id));
                        let f = self.wins[i].frame;
                        self.grab = Grab::Move { win: id, restore: f, off: Point::new(p.x - f.x, p.y - f.y), start: p, moved: false };
                    }
                    Zone::Button(ctl) if left => {
                        self.wins[i].pressed = Some(ctl);
                        self.wins[i].title_dirty = true;
                        let f = self.wins[i].frame;
                        self.damage.add(Rect::new(f.x, f.y, f.w, self.look.title_h));
                        self.grab = Grab::Ctl { win: id, ctl };
                    }
                    Zone::Edge(edges) if left => {
                        let frame = self.wins[i].frame;
                        self.wins[i].resizing = true;
                        self.grab = Grab::Resize { win: id, edges, start: p, frame };
                        self.configure(i, false);
                    }
                    _ => {}
                }
            }
        }
    }

    fn release(&mut self, button: Button) {
        let p = self.pointer;
        match self.grab {
            Grab::Client { win } => {
                if let Some(i) = self.idx(win) {
                    let o = self.content_origin(i);
                    let (c, cid) = (self.wins[i].client, self.wins[i].cid);
                    let mods = self.kbd.mods();
                    if button == Button::Left && let Hit::Window(target, Zone::Content(_)) = self.hit(p) && target != win {
                        self.file_drop = Some((c, target));
                    }
                    self.send(c, Event::PointerButton { window: cid, x: p.x - o.x, y: p.y - o.y, button, pressed: false, mods });
                }
                if self.buttons == 0 {
                    self.grab = Grab::None;
                    self.hover();
                }
            }
            Grab::Volume if button == Button::Left => { self.grab = Grab::None; self.hover(); }
            Grab::Move { win, restore, .. } if button == Button::Left => {
                self.grab = Grab::None;
                if let Some((mode, _)) = self.snap {
                    self.snap_preview(None);
                    self.set_mode(win, mode);
                    // Restore to the pre-drag frame, not the release point off the edge.
                    if let Some(i) = self.idx(win) {
                        self.wins[i].restore = restore;
                    }
                }
                self.hover();
            }
            Grab::Resize { win, .. } if button == Button::Left => {
                self.grab = Grab::None;
                if let Some(i) = self.idx(win) {
                    self.wins[i].resizing = false;
                    self.configure(i, true);
                }
                self.hover();
            }
            Grab::Ctl { win, ctl } if button == Button::Left => {
                self.grab = Grab::None;
                let still = self.hit(p) == Hit::Window(win, Zone::Button(ctl));
                if let Some(i) = self.idx(win) {
                    self.wins[i].pressed = None;
                    self.wins[i].title_dirty = true;
                    let f = self.wins[i].frame;
                    self.damage.add(Rect::new(f.x, f.y, f.w, self.look.title_h));
                }
                if still {
                    match ctl {
                        Ctl::Minimize => self.minimize(win),
                        Ctl::Maximize => self.toggle_maximize(win),
                        Ctl::Close => self.request_close(win),
                    }
                }
                self.hover();
            }
            Grab::Shell(t) => {
                self.grab = Grab::None;
                if let Some(h) = self.panel.pressed.take() {
                    self.dirty_panel_item(h);
                }
                let now_t = match self.hit(p) {
                    Hit::Panel(h) => Some(ShellTarget::Panel(h)),
                    Hit::Launcher(h) => Some(ShellTarget::Launcher(h)),
                    Hit::Menu(Some(i)) => Some(ShellTarget::Menu(i)),
                    Hit::Switcher(Some(k)) => Some(ShellTarget::Switcher(k)),
                    _ => None,
                };
                if now_t == Some(t) {
                    self.shell_activate(t);
                }
                self.hover();
            }
            _ => {}
        }
    }

    fn drag_move(&mut self) {
        let Grab::Move { win, off, start, moved, mut restore } = self.grab else { return };
        let p = self.pointer;
        let slop = self.look.px(4) as i64;
        if !moved && dist2(p, start) < slop * slop {
            return;
        }
        let Some(i) = self.idx(win) else {
            self.grab = Grab::None;
            return;
        };
        let mut off = off;
        let mode = self.wins[i].mode;
        if mode == Mode::Fullscreen {
            return;
        }
        if mode != Mode::Normal {
            // Dragging a maximized / tiled window restores it under the pointer.
            let old = self.wins[i].frame;
            let r = self.wins[i].restore;
            restore = r;
            let rel = (p.x - old.x) as f32 / old.w.max(1) as f32;
            let x = p.x - (rel * r.w as f32) as i32;
            let y = p.y - off.y.min(self.look.title_h / 2);
            self.damage_win(i);
            let w = &mut self.wins[i];
            w.mode = Mode::Normal;
            w.geo = None;
            w.frame = Rect::new(x, y, r.w, r.h);
            w.title_dirty = true;
            w.snap_dirty = true;
            off = Point::new(p.x - x, p.y - y);
            self.damage_win(i);
            self.configure(i, true);
        }
        self.grab = Grab::Move { win, off, start, moved: true, restore };
        let f = self.wins[i].frame;
        let nf = self.constrain(Rect::new(p.x - off.x, p.y - off.y, f.w, f.h));
        if nf != f {
            self.damage_win(i);
            self.wins[i].frame = nf;
            self.damage_win(i);
        }
        // Edge snapping preview.
        let work = self.work_area();
        let snap = if !self.wins[i].resizable {
            None
        } else if (p.x <= 1 || p.x >= self.screen.w - 2)
            && (p.y < work.y + self.look.px(40) || p.y >= work.y + work.h - self.look.px(40)) {
            Some(Mode::Corner(p.x > self.screen.w / 2, p.y >= work.y + work.h / 2))
        } else if p.y <= work.y + 1 {
            Some(Mode::Maximized)
        } else if p.x <= 1 {
            Some(Mode::TiledLeft)
        } else if p.x >= self.screen.w - 2 {
            Some(Mode::TiledRight)
        } else {
            None
        };
        let g = self.look.px(8);
        let s = snap.map(|m| (m, self.mode_frame(win, m).inset(g, g)));
        self.snap_preview(s);
    }

    fn drag_resize(&mut self) {
        let Grab::Resize { win, edges, start, frame: f0 } = self.grab else { return };
        let Some(i) = self.idx(win) else {
            self.grab = Grab::None;
            return;
        };
        let p = self.pointer;
        let (dx, dy) = (p.x - start.x, p.y - start.y);
        let (mut l, mut t, mut r, mut b) = (f0.x, f0.y, f0.right(), f0.bottom());
        if edges & Edges::LEFT != 0 {
            l += dx;
        }
        if edges & Edges::RIGHT != 0 {
            r += dx;
        }
        if edges & Edges::TOP != 0 {
            t = (t + dy).max(self.work_area().y);
        }
        if edges & Edges::BOTTOM != 0 {
            b += dy;
        }
        let d = self.wins[i].decor(&self.look);
        let want = yarixos_gfx::Size::new(r - l - 2 * d.border, b - t - d.title - d.border);
        let mut c = self.wins[i].clamp_content(want);
        c.w = c.w.clamp(self.look.px(MIN_CONTENT.0), crate::MAX_WINDOW_DIM);
        c.h = c.h.clamp(self.look.px(MIN_CONTENT.1), crate::MAX_WINDOW_DIM);
        let fs = crate::window::frame_for(c, d);
        if edges & Edges::LEFT != 0 {
            l = r - fs.w;
        } else {
            r = l + fs.w;
        }
        if edges & Edges::TOP != 0 {
            t = b - fs.h;
        } else {
            b = t + fs.h;
        }
        let nf = Rect::from_ltrb(l, t, r, b);
        if nf != self.wins[i].frame {
            self.damage_win(i);
            let w = &mut self.wins[i];
            if nf.w != w.frame.w {
                w.title_dirty = true;
            }
            w.frame = nf;
            self.damage_win(i);
            self.configure(i, false);
        }
    }

    fn shell_activate(&mut self, t: ShellTarget) {
        match t {
            ShellTarget::Panel(PanelHit::Launcher) => {
                if self.launcher_active() {
                    self.close_launcher();
                } else {
                    self.open_launcher();
                }
            }
            ShellTarget::Panel(PanelHit::Quick(app)) => {
                if let Some(id) = self.wins.iter().rev().find(|w| self.panel.grouped.contains(&(w.id, app))).map(|w| w.id) {
                    self.shell_activate(ShellTarget::Panel(PanelHit::Task(id)));
                } else if let Some(a) = self.apps.get(app) {
                    self.actions.push_back(HostAction::LaunchPinned(a.command.clone()));
                }
            }
            ShellTarget::Panel(PanelHit::Task(id)) => {
                let Some(i) = self.idx(id) else { return };
                let top = self.wins.iter().rev().find(|w| w.interactive()).map(|w| w.id);
                if self.focus == Some(id) && !self.wins[i].minimized && top == Some(id) {
                    self.minimize(id);
                } else {
                    self.activate(id);
                }
            }
            ShellTarget::Panel(PanelHit::Power) => {
                if self.menu.open {
                    self.close_menu();
                } else {
                    let r = self.panel.power_btn().translate(self.panel.rect.x, self.panel.rect.y);
                    self.open_menu(MenuAnchor::Power(r));
                }
            }
            ShellTarget::Panel(PanelHit::Layout) => {
                let l = self.kbd.next_enabled();
                self.change_setting(yarixos_proto::Setting::Layout(l.code().into()));
            }
            ShellTarget::Panel(PanelHit::Eject) => {
                self.actions.push_back(HostAction::Launch { command: "/bin/partitioner --eject".into() });
            }
            ShellTarget::Panel(PanelHit::Network) => {
                self.actions.push_back(HostAction::Launch { command: "/bin/monitor --network".into() });
            }
            ShellTarget::Panel(PanelHit::Clock) => {
                let r = self.panel.clock_rect().translate(self.panel.rect.x, self.panel.rect.y);
                self.open_menu(MenuAnchor::Calendar(r));
                self.calendar_click = Some((self.now, self.pointer));
            }
            ShellTarget::Panel(PanelHit::Status | PanelHit::Volume | PanelHit::Bar) => {}
            ShellTarget::Launcher(LauncherHit::App(k)) => self.launch(k),
            ShellTarget::Launcher(LauncherHit::Power) => {
                let l = self.launcher.rect;
                let px = |v: i32| self.look.px(v);
                let anchor = Rect::new(l.right() - px(60), l.bottom() - px(52), px(48), px(40));
                self.open_menu(MenuAnchor::Power(anchor));
            }
            ShellTarget::Launcher(LauncherHit::Page(next)) => {
                self.launcher.change_page(next);
                self.damage.add(self.launcher.rect);
            }
            ShellTarget::Launcher(LauncherHit::Inside) => {}
            ShellTarget::Menu(i) => self.menu_activate(i),
            ShellTarget::Switcher(k) => {
                self.switcher.sel = k;
                self.close_switcher(true);
            }
        }
    }

    fn launch(&mut self, k: usize) {
        match self.launcher.matches.get(k).copied() {
            Some(LauncherEntry::App(i)) => {
                self.actions.push_back(HostAction::Launch { command: self.apps[i].command.clone() });
                self.close_launcher();
            }
            Some(LauncherEntry::Folder(category)) => self.browse_category(Some(category)),
            Some(LauncherEntry::Back) => self.browse_category(None),
            None => {}
        }
    }

    fn browse_category(&mut self, category: Option<crate::shell::Category>) {
        let previous = self.launcher.category;
        self.launcher.category = category;
        self.launcher.query.clear();
        self.launcher.sel = 0;
        self.launcher.hover = None;
        self.launcher.filter(&self.apps);
        if category.is_none() && let Some(old) = previous {
            self.launcher.sel = self.launcher.matches.iter().position(|entry| *entry == LauncherEntry::Folder(old)).unwrap_or(0);
        }
        self.dirty_launcher();
    }

    fn menu_activate(&mut self, i: usize) {
        match self.menu.item(i) {
            Some(MenuItem::Pin | MenuItem::Unpin) => {
                if let MenuAnchor::Quick(_, index, pinned) = self.menu.anchor
                    && let Some(app) = self.apps.get(index) {
                    if pinned { self.pins.retain(|cmd| cmd != &app.command); }
                    else if !self.pins.contains(&app.command) { self.pins.push(app.command.clone()); }
                    self.relayout_panel();
                    self.actions.push_back(HostAction::SaveQuickLaunch(self.pins.clone()));
                }
                self.close_menu();
                self.close_launcher();
            }
            Some(action @ (MenuItem::DesktopCopy | MenuItem::DesktopDelete)) => {
                if let MenuAnchor::DesktopItem(_, i, _) = self.menu.anchor
                    && let Some(item) = self.desktop_items.get(i) {
                    let path = item.command.clone();
                    if action == MenuItem::DesktopCopy { self.set_file_clip(path, false); }
                    else { self.actions.push_back(HostAction::DeleteDesktop(path)); }
                }
                self.close_menu();
            }
            Some(MenuItem::DesktopPaste) => {
                let folder = match self.menu.anchor {
                    MenuAnchor::DesktopItem(_, i, true) => Some(self.desktop_items[i].command.clone()),
                    _ => None,
                };
                self.close_menu();
                if !self.file_clip.is_empty() { self.actions.push_back(HostAction::PasteDesktop(folder)); }
            }
            Some(MenuItem::RefreshDesktop) => { self.close_menu(); self.actions.push_back(HostAction::RefreshDesktop); }
            Some(MenuItem::TestSound) => { self.close_menu(); self.actions.push_back(HostAction::TestSound); }
            Some(MenuItem::Terminal) => {
                self.close_menu();
                if let Some(app) = self.apps.iter().find(|app| app.command == "/bin/terminal") {
                    self.actions.push_back(HostAction::Launch { command: app.command.clone() });
                }
            }
            Some(MenuItem::Dark) => {
                let d = !self.look.dark;
                self.change_setting(yarixos_proto::Setting::Dark(d));
            }
            Some(MenuItem::Layout) => {
                let l = self.kbd.next_enabled();
                self.change_setting(yarixos_proto::Setting::Layout(l.code().into()));
            }
            Some(MenuItem::Motion) => {
                let m = !self.reduce_motion;
                self.change_setting(yarixos_proto::Setting::ReduceMotion(m));
            }
            Some(MenuItem::DisplaySettings) => {
                self.close_menu();
                self.actions.push_back(HostAction::Launch { command: crate::apps::DISPLAY_SETTINGS.into() });
            }
            Some(MenuItem::Settings) => {
                self.close_menu();
                // The launcher's app with the settings icon (none: the item does nothing).
                if let Some(a) = self.apps.iter().find(|a| a.icon == yarixos_ui::Icon::Settings) {
                    self.actions.push_back(HostAction::Launch { command: a.command.clone() });
                }
            }
            Some(MenuItem::Restart) => {
                self.close_menu();
                self.actions.push_back(HostAction::Reboot);
            }
            Some(MenuItem::PowerOff) => {
                self.close_menu();
                self.actions.push_back(HostAction::PowerOff);
            }
            None => {}
        }
    }

    // ---- keyboard -------------------------------------------------------------------------

    /// An evdev key went down (`pressed`) or up. Auto-repeat is generated by the engine
    /// (host-side repeats of a held key are ignored).
    pub fn key(&mut self, now: u64, code: u16, pressed: bool) {
        self.now = self.now.max(now);
        if let Some(ev) = self.kbd.key(code, pressed, self.now) {
            self.key_event(ev);
            if core::mem::take(&mut self.kbd.switched) {
                let next = self.kbd.next_enabled();
                self.change_setting(yarixos_proto::Setting::Layout(next.code().into()));
            }
        }
    }

    pub(crate) fn clear_pinyin(&mut self) {
        if self.kbd.pinyin.active() {
            self.kbd.pinyin = Default::default();
            self.dirty_panel();
        }
    }

    fn consume(&mut self, code: u16) {
        if code < 256 {
            self.consumed[code as usize / 64] |= 1 << (code % 64);
        }
    }

    fn take_consumed(&mut self, code: u16) -> bool {
        if code >= 256 {
            return false;
        }
        let bit = 1u64 << (code % 64);
        let was = self.consumed[code as usize / 64] & bit != 0;
        self.consumed[code as usize / 64] &= !bit;
        was
    }

    pub(crate) fn key_event(&mut self, ev: KeyEvent) {
        let pressed = ev.state != KeyState::Released;
        let modifier = is_modifier(ev.key);
        // Logo tapped alone toggles the launcher.
        if ev.key == Key::Logo {
            if ev.state == KeyState::Pressed {
                self.logo_alone = true;
            } else if !pressed && self.logo_alone {
                self.logo_alone = false;
                if self.launcher_active() {
                    self.close_launcher();
                } else if !self.switcher.open {
                    self.open_launcher();
                }
            }
        } else if pressed && !modifier {
            self.logo_alone = false;
        }
        if !pressed && !modifier && self.take_consumed(ev.code) {
            return;
        }
        if self.switcher.open && !modifier {
            if pressed {
                let back = ev.mods.has(Modifiers::SHIFT);
                match ev.key {
                    Key::Tab => self.switcher_step(if back { -1 } else { 1 }),
                    Key::Right | Key::Down => self.switcher_step(1),
                    Key::Left | Key::Up => self.switcher_step(-1),
                    Key::Escape => self.close_switcher(false),
                    Key::Enter => self.close_switcher(true),
                    _ => {}
                }
                self.consume(ev.code);
            }
            return;
        }
        if self.switcher.open && ev.key == Key::Alt && !pressed {
            self.close_switcher(true);
        }
        if pressed && !modifier && self.shortcut(&ev) {
            if ev.state == KeyState::Pressed {
                self.consume(ev.code);
            }
            return;
        }
        if pressed && !modifier && self.launcher_active() && !self.menu.open {
            self.launcher_key(&ev);
            if ev.state == KeyState::Pressed {
                self.consume(ev.code);
            }
            return;
        }
        if pressed && !modifier && self.menu.open {
            match ev.key {
                Key::Up => self.menu.nav(-1),
                Key::Down | Key::Tab => self.menu.nav(1),
                Key::Enter => {
                    if let Some(i) = self.menu.sel {
                        self.menu_activate(i);
                    }
                }
                _ => self.close_menu(),
            }
            self.damage.add(self.menu.rect);
            if ev.state == KeyState::Pressed {
                self.consume(ev.code);
            }
            return;
        }
        let Some(i) = self.focus.and_then(|f| self.idx(f)) else { return };
        let (c, cid) = (self.wins[i].client, self.wins[i].cid);
        if self.kbd.layout() == crate::Layout::Zh && pressed && !modifier {
            match self.kbd.pinyin.input(&ev) {
                crate::pinyin::Input::Pass => {}
                result => {
                    self.consume(ev.code);
                    self.kbd.cancel_repeat();
                    self.dirty_panel();
                    if let crate::pinyin::Input::Commit(text) = result {
                        for ch in text.chars() {
                            for state in [KeyState::Pressed, KeyState::Released] {
                                self.send(c, Event::Key { window: cid, key: Key::Char(ch), mods: Modifiers::NONE,
                                    state, text: (state == KeyState::Pressed).then_some(ch) });
                            }
                        }
                    }
                    return;
                }
            }
        }
        self.send(c, Event::Key { window: cid, key: ev.key, mods: ev.mods, state: ev.state, text: ev.text });
    }

    /// Global shortcuts (the shell gets first refusal). Returns true if consumed.
    fn shortcut(&mut self, ev: &KeyEvent) -> bool {
        let m = ev.mods;
        let (alt, logo, ctrl) = (m.has(Modifiers::ALT), m.has(Modifiers::LOGO), m.has(Modifiers::CTRL));
        let focused = self.focus;
        match ev.key {
            Key::Escape if ctrl && m.has(Modifiers::SHIFT) && !alt && !logo => {
                if ev.state == KeyState::Pressed {
                    self.actions.push_back(HostAction::Launch { command: "/bin/monitor --processes".into() });
                }
                true
            }
            Key::Char('n' | 'N') if logo && !ctrl && !alt => {
                if ev.state == KeyState::Pressed {
                    self.actions.push_back(HostAction::Launch { command: "/bin/eventlog --notifications".into() });
                }
                true
            }
            Key::Tab if alt && !ctrl => {
                if ev.state == KeyState::Pressed {
                    self.open_switcher();
                }
                true
            }
            Key::F(4) if alt => {
                if let Some(f) = focused
                    && ev.state == KeyState::Pressed {
                        self.request_close(f);
                    }
                true
            }
            Key::F(1) if alt => {
                if self.launcher_active() {
                    self.close_launcher();
                } else {
                    self.open_launcher();
                }
                true
            }
            Key::F(10) if alt => {
                if let Some(f) = focused {
                    self.toggle_maximize(f);
                }
                true
            }
            Key::F(11) if alt => {
                if let Some(i) = focused.and_then(|f| self.idx(f)) {
                    let id = self.wins[i].id;
                    let m = if self.wins[i].mode == Mode::Fullscreen { Mode::Normal } else { Mode::Fullscreen };
                    self.set_mode(id, m);
                }
                true
            }
            Key::Left | Key::Right if logo && ctrl => {
                if ev.state == KeyState::Pressed && self.grab == Grab::None {
                    let next = (self.workspace + if ev.key == Key::Right { 1 } else { 3 }) % 4;
                    if m.has(Modifiers::SHIFT) && let Some(mut root) = focused {
                        while let Some(parent) = self.idx(root).and_then(|i| self.wins[i].parent) {
                            root = parent;
                        }
                        for i in 0..self.wins.len() {
                            let mut id = Some(self.wins[i].id);
                            while let Some(n) = id {
                                if n == root {
                                    self.wins[i].workspace = next;
                                    break;
                                }
                                id = self.idx(n).and_then(|k| self.wins[k].parent);
                            }
                        }
                    }
                    self.show_workspace(next);
                }
                true
            }
            Key::Up | Key::Down | Key::Left | Key::Right if logo => {
                let Some(i) = focused.and_then(|f| self.idx(f)) else { return true };
                let id = self.wins[i].id;
                let cur = self.wins[i].mode;
                match ev.key {
                    Key::Up | Key::Down if m.has(Modifiers::SHIFT) => {
                        let right = matches!(cur, Mode::TiledRight | Mode::Corner(true, _));
                        self.set_mode(id, Mode::Corner(right, ev.key == Key::Down));
                    }
                    Key::Up => self.set_mode(id, Mode::Maximized),
                    Key::Down if cur == Mode::Normal => self.minimize(id),
                    Key::Down => self.set_mode(id, Mode::Normal),
                    Key::Left => self.set_mode(id, if cur == Mode::TiledLeft { Mode::Normal } else { Mode::TiledLeft }),
                    _ => self.set_mode(id, if cur == Mode::TiledRight { Mode::Normal } else { Mode::TiledRight }),
                }
                true
            }
            Key::Escape if self.menu.open => {
                self.close_menu();
                true
            }
            _ => false,
        }
    }

    fn launcher_key(&mut self, ev: &KeyEvent) {
        if self.launcher.classic { self.launcher.hover = None; }
        match ev.key {
            Key::Escape if self.launcher.category.is_some() => self.browse_category(None),
            Key::Escape => self.close_launcher(),
            Key::Enter => {
                let k = self.launcher.sel;
                if k < self.launcher.matches.len() {
                    self.launch(k);
                }
            }
            Key::Left if self.launcher.classic && self.launcher.category.is_some() => self.browse_category(None),
            Key::Right if self.launcher.classic && matches!(self.launcher.matches.get(self.launcher.sel), Some(LauncherEntry::Folder(_))) => self.launch(self.launcher.sel),
            Key::Left => self.launcher.nav(-1, 0),
            Key::Right | Key::Tab => self.launcher.nav(1, 0),
            Key::Up => self.launcher.nav(0, -1),
            Key::Down => self.launcher.nav(0, 1),
            Key::Backspace => {
                if self.launcher.query.pop().is_some() {
                    self.launcher.sel = 0;
                    self.launcher.filter(&self.apps);
                } else if self.launcher.category.is_some() {
                    self.browse_category(None);
                }
            }
            _ => {
                if let Some(c) = ev.text.filter(|c| !c.is_control())
                    && self.launcher.query.chars().count() < MAX_QUERY {
                        self.launcher.query.push(c);
                        self.launcher.sel = 0;
                        self.launcher.filter(&self.apps);
                    }
            }
        }
        self.dirty_launcher();
    }
}
