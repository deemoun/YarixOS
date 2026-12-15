//! The desktop shell built into the compositor: panel (launcher button, taskbar, status,
//! keyboard layout, clock, power), the app launcher, the quick-settings / power menu and the
//! Alt-Tab window switcher.
//!
//! Each element owns a small cached surface re-rendered only when its state changes; the
//! compositor blits it every frame it is damaged.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

use yarixos_gfx::{
    draw_text, draw_text_elided, measure, BlitMode, Canvas, Color, Filter, GlyphCache, Point, Rect, Size, Surface,
    TextStyle,
};
use yarixos_ui::{Icon, IconCache, Scale};

use crate::keymap::Layout;
use crate::look::{Look, PANEL_H, PANEL_MARGIN};
use crate::window::Window;
use crate::{AppEntry, Status};

// ---------------------------------------------------------------------------------------------
// Small drawing helpers

/// A fixed-capacity string for formatting without allocation.
pub(crate) struct Buf<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> Buf<N> {
    pub fn new() -> Self {
        Buf { b: [0; N], n: 0 }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

impl<const N: usize> Write for Buf<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let room = N - self.n;
        let take = if s.len() <= room {
            s.len()
        } else {
            // Cut on a char boundary.
            (0..=room).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0)
        };
        self.b[self.n..self.n + take].copy_from_slice(&s.as_bytes()[..take]);
        self.n += take;
        Ok(())
    }
}

/// A UI-font style; `size` is logical (scaled here).
fn style(look: &Look, size: f32, color: Color) -> TextStyle<'static> {
    TextStyle::new(look.ui.fonts.ui, look.pxf(size), color).with_fallback(look.ui.fonts.mono)
}

/// Baseline that vertically centres a line of `st` in a box of height `h` starting at `y`.
fn baseline(st: &TextStyle<'_>, y: i32, h: i32) -> i32 {
    let lm = st.line_metrics();
    y + ((h as f32 + lm.ascent - lm.descent) / 2.0) as i32
}

pub(crate) fn desktop_rect(i: usize, screen: Size, look: &Look) -> Rect {
    let px = |v| look.px(v);
    let rows = ((screen.h - px(96)) / px(80)).max(1) as usize;
    Rect::new(px(10) + (i / rows) as i32 * px(100), px(10) + (i % rows) as i32 * px(80), px(96), px(74))
}

pub(crate) fn desktop_tile(item: &AppEntry, look: &Look, g: &mut GlyphCache, icons: &mut IconCache) -> Surface<'static> {
    let px = |v| look.px(v);
    let mut tile = Surface::new(px(96), px(74));
    let mut c = tile.canvas();
    let palette = look.ui.colors;
    let badge = Rect::new(px(26),px(3),px(44),px(44));
    let accent = item.icon.app_accent(look.dark);
    app_badge(&mut c, look, badge, accent);
    icons.draw_centered(&mut c, item.icon, badge, px(29), accent);
    let label = Rect::new(0,px(49),px(96),px(21));
    text_centered(&mut c, g, &style(look, 13.0, if look.ui.classic { Color::WHITE } else { palette.text }), label, &item.name);
    tile
}

fn text_centered(c: &mut Canvas<'_>, g: &mut GlyphCache, st: &TextStyle<'_>, r: Rect, s: &str) {
    let e = yarixos_gfx::elide(st, s, r.w as f32);
    let x = r.x + ((r.w as f32 - e.width) / 2.0) as i32;
    draw_text_elided(c, g, st, Point::new(x, baseline(st, r.y, r.h)), s, r.w as f32);
}

/// A keyline and two contact pads echo the processor on the wallpaper.
fn app_badge(c: &mut Canvas<'_>, look: &Look, badge: Rect, accent: Color) {
    let colors = look.ui.colors;
    let radius = look.pxf(3.0);
    c.fill_rounded_rect(badge, radius, colors.surface.lerp(accent, 30));
    c.stroke_rounded_rect(badge, radius, look.line as f32, colors.surface.lerp(accent, 120));
    for offset in [6, 12] {
        c.fill_rect(Rect::new(badge.x + look.px(offset), badge.bottom() - look.line,
            look.px(3), look.line), accent);
    }
}

// ---------------------------------------------------------------------------------------------
// Clock

use yarixos_ui::calendar::{civil, Month};

/// What the clock shows for a given time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockFace {
    /// Wall time: minutes since the epoch (local).
    Wall(i64),
    /// The same on a 12-hour clock ("2:05 PM").
    Wall12(i64),
    /// No real-time clock: minutes of uptime.
    Uptime(i64),
}

impl ClockFace {
    pub fn lines(self) -> (Buf<16>, Buf<24>) {
        let (mut a, mut b) = (Buf::new(), Buf::new());
        match self {
            ClockFace::Wall(min) | ClockFace::Wall12(min) => {
                let days = min.div_euclid(1440);
                let m = min.rem_euclid(1440);
                if let ClockFace::Wall12(_) = self {
                    let h = (m / 60 + 11) % 12 + 1;
                    let _ = write!(a, "{}:{:02} {}", h, m % 60, if m < 720 { "AM" } else { "PM" });
                } else {
                    let _ = write!(a, "{:02}:{:02}", m / 60, m % 60);
                }
                const WD: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
                const MO: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                let (_, mo, d) = civil(days);
                let _ = write!(b, "{} {} {}", WD[days.rem_euclid(7) as usize], d, MO[(mo as usize - 1) % 12]);
            }
            ClockFace::Uptime(min) => {
                let _ = write!(a, "{}:{:02}", min / 60, min % 60);
                let _ = write!(b, "uptime");
            }
        }
        (a, b)
    }
}

// ---------------------------------------------------------------------------------------------
// Panel

/// Something on the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelHit {
    /// The bar itself (no item).
    Bar,
    Launcher,
    Task(u32),
    Quick(usize),
    Layout,
    Status,
    Network,
    Volume,
    Eject,
    Clock,
    Power,
}

pub(crate) struct Panel {
    pub classic: bool,
    pub volume: Option<u8>,
    pub eject: bool,
    pub battery: Option<(u8,bool)>,
    pub network: (bool, bool),
    pub rect: Rect,
    pub cache: Surface<'static>,
    /// The whole cache must be re-rendered.
    pub dirty: bool,
    /// Part of the cache (local) to re-render when not `dirty`: the bands of items whose
    /// look changed (a clock tick, a status gauge, a hover), so a tick repaints its item only.
    pub part: Rect,
    pub capturing: bool,
    pub grouped: Vec<(u32, usize)>,
    pub quick: Vec<(usize, Icon, Rect)>,
    pub tasks: Vec<(u32, Rect)>,
    pub hover: Option<PanelHit>,
    pub pressed: Option<PanelHit>,
    /// The UI scale its geometry is computed for.
    pub s: Scale,
}

const P_BTN: i32 = 38;

impl Panel {
    pub fn new(screen: Size, s: Scale, classic: bool) -> Panel {
        let mut p = Panel { classic, battery:None, capturing: false, network: (false, false), volume: None, eject:false, rect: Rect::EMPTY, cache: Surface::new(0, 0), dirty: true, part: Rect::EMPTY, grouped: Vec::new(), quick: Vec::new(), tasks: Vec::new(), hover: None, pressed: None, s };
        p.place(screen, s);
        p
    }

    pub fn place(&mut self, screen: Size, s: Scale) {
        self.s = s;
        let m = if self.classic { 0 } else { s.px(PANEL_MARGIN) };
        let h = s.px(PANEL_H);
        self.rect = Rect::new(m, screen.h - m - h, screen.w - 2 * m, h);
        self.dirty = true;
    }

    fn px(&self, v: i32) -> i32 {
        self.s.px(v)
    }

    fn y0(&self) -> i32 {
        (self.px(PANEL_H) - self.px(P_BTN)) / 2
    }

    pub fn launcher_btn(&self) -> Rect {
        Rect::new(self.px(6), self.y0(), self.px(if self.classic { 74 } else { P_BTN + 4 }), self.px(P_BTN))
    }
    pub fn power_btn(&self) -> Rect {
        let b = self.px(P_BTN);
        Rect::new(self.rect.w - self.px(6) - b, self.y0(), b, b)
    }
    pub fn clock_rect(&self) -> Rect {
        let p = self.power_btn();
        Rect::new(p.x - self.px(4 + 84), self.y0(), self.px(84), self.px(P_BTN))
    }
    pub fn layout_rect(&self) -> Rect {
        let c = self.clock_rect();
        Rect::new(c.x - self.px(4 + 40), self.y0(), self.px(40), self.px(P_BTN))
    }
    pub fn status_rect(&self) -> Rect {
        let l = self.layout_rect();
        Rect::new(l.x - self.px(4 + 100), self.y0(), self.px(100), self.px(P_BTN))
    }

    fn network_rect(&self) -> Rect {
        let s = self.status_rect();
        Rect::new(s.x + self.px(64), s.y, self.px(36), s.h)
    }

    fn eject_rect(&self)->Rect {
        let next=if self.volume.is_some(){self.volume_rect()}else{self.status_rect()};
        Rect::new(next.x-self.px(36),next.y,self.px(32),next.h)
    }
    pub fn volume_rect(&self) -> Rect {
        let status = self.status_rect();
        Rect::new(status.x - self.px(100), status.y, self.px(96), status.h)
    }

    pub fn volume_track(&self) -> Rect {
        let r = self.volume_rect();
        Rect::new(r.x + self.px(27), r.y + r.h / 2, self.px(61), self.px(3))
    }

    /// What an item draws into (panel-local): its rect, `None` for the bare bar.
    fn item_rect(&self, h: PanelHit) -> Option<Rect> {
        match h {
            PanelHit::Bar => None,
            PanelHit::Launcher => Some(self.launcher_btn()),
            PanelHit::Quick(app) => self.quick.iter().find(|q| q.0 == app).map(|q| q.2),
            PanelHit::Task(id) => self.tasks.iter().find(|(i, _)| *i == id).map(|(_, r)| *r),
            PanelHit::Layout => Some(self.layout_rect()),
            PanelHit::Eject => Some(self.eject_rect()),
            PanelHit::Volume => Some(self.volume_rect()),
            PanelHit::Network => Some(self.network_rect()),
            PanelHit::Status => { let mut r = self.status_rect(); r.w = self.px(64); Some(r) },
            PanelHit::Clock => Some(self.clock_rect()),
            PanelHit::Power => Some(self.power_btn()),
        }
    }

    /// The panel-local band repainted when only item `h` changes: the item's columns (plus
    /// a margin for text overhang) over the full panel height (task indicators sit below
    /// the button).
    pub fn band(&self, h: PanelHit) -> Option<Rect> {
        let r = self.item_rect(h)?;
        let m = self.px(4);
        Some(Rect::new(r.x - m, 0, r.w + 2 * m, self.rect.h).intersect(&Rect::new(0, 0, self.rect.w, self.rect.h)))
    }

    /// Lays out taskbar buttons: `items` are (window id, preferred width) in taskbar order.
    /// Buttons keep their preferred width when they fit, else share the room equally.
    pub fn layout_tasks(&mut self, items: &[(u32, i32)], pins: &[(usize, Icon)]) {
        self.tasks.clear();
        let mut x0 = self.launcher_btn().right() + self.px(10);
        let x1 = if self.eject { self.eject_rect() } else if self.volume.is_some() { self.volume_rect() } else { self.status_rect() }.x - self.px(12);
        self.quick.clear();
        for &(app, icon) in pins {
            let width = self.px(34);
            if x0 + width > x1 { break; }
            self.quick.push((app, icon, Rect::new(x0, self.y0(), width, self.px(P_BTN))));
            x0 += width + self.px(2);
        }
        let grouped = |id| self.grouped.iter().any(|&(win, app)| win == id && self.quick.iter().any(|q| q.0 == app));
        let items: Vec<_> = items.iter().copied().filter(|&(id, _)| !grouped(id)).collect();
        let n = items.len() as i32;
        if n == 0 {
            return;
        }
        let gap = self.px(4);
        let room = x1 - x0 - (n - 1) * gap;
        let total: i32 = items.iter().map(|(_, w)| *w).sum();
        let fair = (room / n).max(self.px(44));
        let mut x = x0;
        for (id, pref) in items {
            let w = if total <= room { pref } else { pref.min(fair) };
            if x + w > x1 {
                break; // no room: the switcher still lists every window
            }
            self.tasks.push((id, Rect::new(x, self.y0(), w, self.px(P_BTN))));
            x += w + gap;
        }
    }

    /// Preferred width of a taskbar button showing `title`.
    pub fn task_width(look: &Look, title: &str) -> i32 {
        let st = style(look, 13.5, look.ui.colors.text);
        (look.px(10 + 18 + 8) + measure(&st, title) as i32 + look.px(14)).clamp(look.px(44), look.px(220))
    }

    /// Screen rect of a task button.
    pub fn task_rect(&self, id: u32) -> Option<Rect> {
        self.tasks.iter().find(|(i, _)| *i == id).map(|(_, r)| *r)
            .or_else(|| self.grouped.iter().find(|g| g.0 == id)
                .and_then(|g| self.quick.iter().find(|q| q.0 == g.1)).map(|q| q.2))
            .map(|r| r.translate(self.rect.x, self.rect.y))
    }

    pub fn hit(&self, p: Point) -> Option<PanelHit> {
        if !self.rect.contains(p) {
            return None;
        }
        let l = Point::new(p.x - self.rect.x, p.y - self.rect.y);
        if self.launcher_btn().contains(l) {
            return Some(PanelHit::Launcher);
        }
        if self.eject && self.eject_rect().contains(l) { return Some(PanelHit::Eject); }
        if self.power_btn().contains(l) {
            return Some(PanelHit::Power);
        }
        if self.clock_rect().contains(l) {
            return Some(PanelHit::Clock);
        }
        if self.layout_rect().contains(l) {
            return Some(PanelHit::Layout);
        }
        if self.volume.is_some() && self.volume_rect().contains(l) { return Some(PanelHit::Volume); }
        if self.network_rect().contains(l) { return Some(PanelHit::Network); }
        if self.status_rect().contains(l) {
            return Some(PanelHit::Status);
        }
        if let Some(&(app, _, _)) = self.quick.iter().find(|q| q.2.contains(l)) {
            return Some(PanelHit::Quick(app));
        }
        Some(self.tasks.iter().find(|(_, r)| r.contains(l)).map_or(PanelHit::Bar, |(id, _)| PanelHit::Task(*id)))
    }
}

/// Everything the panel shows, gathered by the engine.
pub(crate) struct PanelState<'a> {
    pub workspace: u8,
    pub pinyin: &'a crate::pinyin::Pinyin,
    pub wins: &'a [Window],
    pub focus: Option<u32>,
    pub launcher_open: bool,
    pub menu_open: bool,
    pub status: Status,
    pub clock: ClockFace,
    pub layout: Layout,
}

/// Re-renders the panel cache: all of it when `p.dirty` (or resized), else only `p.part`
/// (everything is drawn clipped to it, so those pixels come out exactly as in a full render).
pub(crate) fn render_panel(p: &mut Panel, st: &PanelState<'_>, look: &Look, g: &mut GlyphCache, icons: &mut IconCache) {
    let size = p.rect.size();
    let mut area = if p.dirty { Rect::new(0, 0, size.w, size.h) } else { p.part };
    if p.cache.size() != size {
        p.cache = Surface::new(size.w, size.h);
        area = Rect::new(0, 0, size.w, size.h);
    }
    p.dirty = false;
    p.part = Rect::EMPTY;
    if area.is_empty() {
        return;
    }
    let (hover, pressed) = (p.hover, p.pressed);
    let lb = p.launcher_btn();
    let (pw, cr, lr, sr) = (p.power_btn(), p.clock_rect(), p.layout_rect(), p.status_rect());
    let (volume_rect, track, volume) = (p.volume_rect(), p.volume_track(), p.volume);
    let eject=p.eject.then(||p.eject_rect());
    let network_rect = p.network_rect();
    let tasks = p.tasks.clone();
    let colors = look.ui.colors;
    let mut c = p.cache.canvas();
    // Nothing below resets the clip: every operation stays inside `area`.
    c.set_clip(area);
    c.clear(Color::TRANSPARENT);
    let bg_for = |h: PanelHit, active: bool| -> Option<Color> {
        if pressed == Some(h) {
            Some(look.btn_press)
        } else if active {
            Some(colors.accent_soft)
        } else if hover == Some(h) {
            Some(look.btn_hover)
        } else {
            None
        }
    };
    let (px, pxf) = (|v: i32| look.px(v), |v: f32| look.pxf(v));
    let l = look.line;
    // Launcher button.
    if let Some(bg) = bg_for(PanelHit::Launcher, st.launcher_open) {
        c.fill_rounded_rect(lb, pxf(11.0), bg);
    }
    if look.ui.classic {
        c.fill_rect(lb, colors.control);
        look.ui.bevel(&mut c, lb, st.launcher_open || pressed == Some(PanelHit::Launcher));
        let (icon, ink) = if look.dark { (Icon::Star, Color::hex(0xff6145)) } else { (Icon::Yarix, colors.accent) };
        icons.draw_centered(&mut c, icon, Rect::new(lb.x+px(4), lb.y, px(25), lb.h), px(22), ink);
        let label = Rect::new(lb.x+px(28), lb.y, lb.w-px(32), lb.h);
        text_centered(&mut c, g, &style(look, 15., colors.text), label, if look.dark { "Пуск" } else { "Start" });
    } else {
        icons.draw_centered(&mut c, Icon::Yarix, lb, px(28), colors.accent);
    }
    // Four workspace marks stay inside the launcher damage band.
    for n in 0..4 {
        let left = lb.x + lb.w / 2 - px(11) + px(n * 6);
        let color = if n == i32::from(st.workspace) { colors.accent } else { colors.border_strong };
        c.fill_rect(Rect::new(left, lb.bottom() - px(4), px(4), px(2)), color);
    }
    // Separator between launcher and tasks.
    c.fill_rect(Rect::new(lb.right() + px(5), px(14), l, px(PANEL_H - 28)), look.border);
    for &(app, icon, rect) in &p.quick {
        let accent = icon.app_accent(look.dark);
        let active = st.focus.is_some_and(|id| p.grouped.contains(&(id, app)));
        if p.grouped.iter().any(|g| g.1 == app) {
            let width = px(if active { 16 } else { 6 });
            c.fill_rect(Rect::new(rect.x + (rect.w - width) / 2, rect.bottom() + l, width, px(3)),
                if active { accent } else { colors.border_strong });
        }
        let hit = PanelHit::Quick(app);
        let base = bg_for(hit, active).unwrap_or(colors.surface);
        c.fill_rounded_rect(rect.inset(px(1), px(2)), pxf(4.0),
            base.lerp(accent, if active { 56 } else { 25 }));
        icons.draw_centered(&mut c, icon, rect, px(22), accent);
    }
    // Taskbar.
    for (id, r) in &tasks {
        let Some(w) = st.wins.iter().find(|w| w.id == *id) else { continue };
        let active = st.focus == Some(*id) && !w.minimized;
        if let Some(bg) = bg_for(PanelHit::Task(*id), active) {
            c.fill_rounded_rect(*r, pxf(10.0), bg);
        }
        if look.ui.classic { look.ui.bevel(&mut c, *r, active); }
        let dim = w.minimized;
        let ic = w.icon.app_accent(look.dark);
        let tc = if dim { colors.text_dim } else { colors.text };
        let icon_r = Rect::new(r.x + px(10), r.y, px(18), r.h);
        if !crate::window::draw_bitmap_icon(&mut c, w.bitmap_icon.as_deref(), icon_r) {
            icons.draw_centered(&mut c, w.icon, icon_r, px(18), ic);
        }
        if r.w > px(64) {
            let s = style(look, 13.5, tc);
            let x = icon_r.right() + px(8);
            draw_text_elided(&mut c, g, &s, Point::new(x, baseline(&s, r.y, r.h)), &w.title, (r.right() - px(10) - x) as f32);
        }
        // Running indicator: a short bar, accent and wider when active.
        let (iw, col) = if active { (px(16), ic) } else { (px(6), colors.border_strong) };
        let ih = px(3);
        c.fill_rounded_rect(Rect::new(r.x + (r.w - iw) / 2, r.bottom() + l, iw, ih), ih as f32 * 0.5, col);
    }
    if let Some(rect)=eject {
        if let Some(bg)=bg_for(PanelHit::Eject,false){c.fill_rounded_rect(rect,pxf(8.0),bg);}
        icons.draw_centered(&mut c,Icon::Eject,rect,px(18),colors.text);
    }
    if let Some(value) = volume {
        if let Some(bg) = bg_for(PanelHit::Volume, false) {
            c.fill_rounded_rect(volume_rect, pxf(10.0), bg);
        }
        let icon = if value == 0 { Icon::VolumeMute } else { Icon::Volume };
        icons.draw_centered(&mut c, icon, Rect::new(volume_rect.x, volume_rect.y, px(24), volume_rect.h), px(17), colors.text);
        let fill = track.w * i32::from(value) / 100;
        c.fill_rect(track, colors.border_strong);
        c.fill_rect(Rect::new(track.x, track.y, fill, track.h), colors.accent);
        c.fill_circle((track.x + fill) as f32, track.y as f32, pxf(5.0), colors.accent);
    }
    // Status meters: CPU and memory as two slim vertical gauges.
    if let Some(bg) = bg_for(PanelHit::Status, false) {
        c.fill_rounded_rect(Rect::new(sr.x, sr.y, px(64), sr.h), pxf(10.0), bg);
    }
    let mem = (st.status.mem_used.min(st.status.mem_total).saturating_mul(100)).checked_div(st.status.mem_total).unwrap_or(0) as i32;
    for (k, (icon, v)) in [(Icon::Cpu, st.status.cpu.min(100) as i32), (Icon::Memory, mem)].iter().enumerate() {
        let x = sr.x + px(6) + k as i32 * px(30);
        icons.draw_centered(&mut c, *icon, Rect::new(x, sr.y, px(16), sr.h), px(16), colors.text_dim);
        let (tw, m) = (px(5), px(9));
        let track = Rect::new(x + px(19), sr.y + m, tw, sr.h - 2 * m);
        c.fill_rounded_rect(track, tw as f32 * 0.5, look.btn_press);
        let h = (track.h * v / 100).clamp(if *v > 0 { px(2) } else { 0 }, track.h);
        let col = if *v >= 90 { colors.danger } else if *v >= 70 { colors.warning } else { colors.accent };
        c.fill_rounded_rect(Rect::new(track.x, track.bottom() - h, track.w, h), tw as f32 * 0.5, col);
    }
    if let Some(bg) = bg_for(PanelHit::Network, false) {
        c.fill_rounded_rect(network_rect, pxf(10.0), bg);
    }
    for (offset, icon, active) in [(65, Icon::ArrowUp, p.network.0), (81, Icon::ArrowDown, p.network.1)] {
        let color = if active { colors.accent } else { colors.text_disabled };
        icons.draw_centered(&mut c, icon, Rect::new(sr.x + px(offset), sr.y, px(16), sr.h), px(16), color);
    }
    if p.capturing {
        c.fill_circle((network_rect.right() - px(4)) as f32, (network_rect.y + px(6)) as f32,
            pxf(2.5), colors.warning);
    }
    // Keyboard layout chip.
    if let Some(bg) = bg_for(PanelHit::Layout, false) {
        c.fill_rounded_rect(lr, pxf(10.0), bg);
    }
    let (cx5, cy9) = (px(5), px(9));
    let chip = Rect::new(lr.x + cx5, lr.y + cy9, lr.w - 2 * cx5, lr.h - 2 * cy9);
    c.stroke_rounded_rect(chip, pxf(5.0), l as f32, colors.border_strong);
    text_centered(&mut c, g, &style(look, 11.5, colors.text_dim), chip, st.layout.short_name());
    if st.pinyin.active() {
        let area = Rect::new(lb.right() + px(4), lr.y, lr.x - lb.right() - px(8), lr.h);
        c.fill_rect(area, colors.surface);
        text_centered(&mut c, g, &style(look, 15.0, colors.text), area, &st.pinyin.label());
    }
    // Clock.
    if let Some(bg) = bg_for(PanelHit::Clock, false) {
        c.fill_rounded_rect(cr, pxf(10.0), bg);
    }
    let (l1, mut l2) = st.clock.lines();
    if let Some((charge, charging)) = p.battery {
        l2 = Buf::new();
        let _ = write!(l2, "{}{}%", if charging { "AC + " } else { "BAT " }, charge);
    }
    let s1 = style(look, 14.5, colors.text);
    let s2 = style(look, 11.0, colors.text_dim);
    let top = Rect::new(cr.x, cr.y + px(2), cr.w, px(19));
    let bot = Rect::new(cr.x, cr.y + px(19), cr.w, px(16));
    text_centered(&mut c, g, &s1, top, l1.as_str());
    text_centered(&mut c, g, &s2, bot, l2.as_str());
    // Power / quick settings.
    if let Some(bg) = bg_for(PanelHit::Power, st.menu_open) {
        c.fill_rounded_rect(pw, pxf(11.0), bg);
    }
    icons.draw_centered(&mut c, Icon::Power, pw, px(18), colors.text_dim);
}

// ---------------------------------------------------------------------------------------------
// Launcher

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LauncherHit {
    Page(bool),
    App(usize),
    Power,
    Inside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Category { Accessories, Files, Internet, Media, Games, Development, System, Other }

impl Category {
    const ALL: [Self; 8] = [Self::Accessories, Self::Files, Self::Internet, Self::Media,
        Self::Games, Self::Development, Self::System, Self::Other];

    fn of(app: &AppEntry) -> Self {
        match app.name.as_str() {
            "Help" | "About YarixOS" | "System Log" | "Application Installer" => Self::System,
            "DOSBox Pure" | "Game 3D" | "Vibe Racer" | "Vibe Strike" | "Lights Out" => Self::Games,
            "Gemini Commander" => Self::Files,
            "FeatherPad" | "FocusWriter" | "osFree Notepad" => Self::Accessories,
            "Player" => Self::Media,
            "Widgets" | "APK Inspector" => Self::Development,
            _ => match app.icon {
                Icon::Folder | Icon::Navigator => Self::Files,
                Icon::Browser | Icon::Wifi | Icon::Network => Self::Internet,
                Icon::Play | Icon::Volume | Icon::Image => Self::Media,
                Icon::Terminal | Icon::Agent => Self::Development,
                Icon::Settings | Icon::Monitor | Icon::Drive | Icon::Cpu | Icon::Eye => Self::System,
                Icon::Edit | Icon::Calculator | Icon::Clock | Icon::Counter | Icon::Note => Self::Accessories,
                _ => Self::Other,
            }
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Accessories => "Accessories", Self::Files => "File managers",
            Self::Internet => "Internet", Self::Media => "Multimedia", Self::Games => "Games",
            Self::Development => "Developer tools", Self::System => "System", Self::Other => "Other apps",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LauncherEntry { App(usize), Folder(Category), Back }

impl LauncherEntry {
    fn presentation(self, apps: &[AppEntry]) -> (&str, Icon) {
        match self {
            Self::App(i) => (&apps[i].name, apps[i].icon),
            Self::Folder(category) => (category.name(), Icon::Folder),
            Self::Back => ("Back to categories", Icon::ArrowLeft),
        }
    }
}

pub(crate) struct Launcher {
    pub open: bool,
    /// Open/close fade: (start, opening).
    pub anim: Option<(u64, bool)>,
    pub rect: Rect,
    pub query: String,
    pub matches: Vec<LauncherEntry>,
    pub category: Option<Category>,
    pub sel: usize,
    pub hover: Option<LauncherHit>,
    pub cache: Surface<'static>,
    pub dirty: bool,
    /// The UI scale its geometry is computed for.
    pub s: Scale,
    pub classic: bool,
    first: usize,
}

const L_W: i32 = 572;
const L_COLS: i32 = 5;
const L_ROWS: i32 = 3;
const PAGE_SIZE: usize = (L_ROWS * L_COLS) as usize;
const L_TILE: Size = Size::new(104, 104);
const L_PAD: i32 = 26;
const L_GRID_Y: i32 = 112;
const L_FOOT: i32 = 60;
pub(crate) const L_ANIM_MS: u32 = 140;

impl Launcher {
    pub fn new() -> Launcher {
        Launcher {
            open: false,
            anim: None,
            rect: Rect::EMPTY,
            query: String::new(),
            matches: Vec::new(),
            category: None,
            sel: 0,
            hover: None,
            cache: Surface::new(0, 0),
            dirty: true,
            s: Scale::ONE,
            classic: false,
            first: 0,
        }
    }

    fn px(&self, v: i32) -> i32 {
        self.s.px(v)
    }

    pub fn size(&self) -> Size {
        let px = |v: i32| self.px(v);
        Size::new(px(L_W), px(L_GRID_Y) + L_ROWS * px(L_TILE.h) + px(12 + L_FOOT))
    }

    pub fn place(&mut self, panel: Rect, s: Scale, classic: bool) {
        if s != self.s {
            self.s = s;
            self.dirty = true;
        }
        self.classic = classic;
        let size = self.size();
        self.rect = if classic {
            let row = self.px(28);
            let h = self.px(72) + ((panel.y - self.px(72)) / row).clamp(1, 14) * row;
            Rect::new(panel.x, (panel.y - h).max(0), self.px(270).min(panel.w), h)
        } else {
            Rect::new(panel.x, panel.y - self.px(10) - size.h, size.w, size.h)
        };
        self.reveal_selection();
    }

    pub fn filter(&mut self, apps: &[AppEntry]) {
        self.matches.clear();
        let q = self.query.as_str();
        if !q.is_empty() {
            self.matches.extend(apps.iter().enumerate().filter(|(_, a)| contains_ci(&a.name, q))
                .map(|(i, _)| LauncherEntry::App(i)));
        } else if let Some(category) = self.category {
            self.matches.extend(apps.iter().enumerate().filter(|(_, a)| Category::of(a) == category)
                .map(|(i, _)| LauncherEntry::App(i)));
            self.matches.push(LauncherEntry::Back);
        } else {
            self.matches.extend(Category::ALL.into_iter().filter(|category| apps.iter().any(|a| Category::of(a) == *category))
                .map(LauncherEntry::Folder));
        }
        self.sel = self.sel.min(self.matches.len().saturating_sub(1));
        self.reveal_selection();
        self.dirty = true;
    }

    fn page_button(&self, next: bool) -> Rect {
        let power = self.power_btn();
        if self.classic {
            return Rect::new(self.px(if next { 78 } else { 10 }), power.y, power.w, power.h);
        }
        Rect::new(self.px(if next { 322 } else { 214 }), power.y, power.w, power.h)
    }

    fn can_page(&self, next: bool) -> bool {
        if self.classic {
            return if next { self.first + self.visible_rows() < self.matches.len() } else { self.first > 0 };
        }
        let page = self.sel / PAGE_SIZE;
        if next { (page + 1) * PAGE_SIZE < self.matches.len() } else { page > 0 }
    }

    pub fn change_page(&mut self, next: bool) {
        if self.can_page(next) {
            if self.classic {
                let rows = self.visible_rows() as i32;
                self.nav(0, if next { rows } else { -rows });
                self.hover = None;
                return;
            }
            let start = self.sel / PAGE_SIZE * PAGE_SIZE;
            self.sel = if next { start + PAGE_SIZE } else { start - PAGE_SIZE };
            self.hover = None;
            self.dirty = true;
        }
    }

    fn visible_rows(&self) -> usize {
        ((self.rect.h - self.px(72)) / self.px(28)).max(1) as usize
    }

    fn reveal_selection(&mut self) {
        let rows = self.visible_rows();
        self.first = self.first.min(self.sel).min(self.matches.len().saturating_sub(rows));
        self.first = self.first.max((self.sel + 1).saturating_sub(rows));
    }

    fn classic_row(&self, row: usize) -> Rect {
        Rect::new(self.px(5), self.px(36) + row as i32 * self.px(28),
                  self.rect.w - self.px(10), self.px(28))
    }

    fn tile(&self, k: usize) -> Rect {
        let col = k as i32 % L_COLS;
        let row = k as i32 / L_COLS;
        let (tw, th) = (self.px(L_TILE.w), self.px(L_TILE.h));
        let x0 = (self.px(L_W) - L_COLS * tw) / 2;
        Rect::new(x0 + col * tw, self.px(L_GRID_Y) + row * th, tw, th)
    }

    fn power_btn(&self) -> Rect {
        let h = self.rect.h;
        if self.classic {
            return Rect::new(self.rect.w - self.px(36), h - self.px(32), self.px(28), self.px(27));
        }
        let (b, foot) = (self.px(36), self.px(L_FOOT));
        Rect::new(self.px(L_W - L_PAD - 36 + 6), h - foot + (foot - b) / 2, b, b)
    }

    pub fn hit(&self, p: Point) -> Option<LauncherHit> {
        if !self.open || !self.rect.contains(p) {
            return None;
        }
        let l = Point::new(p.x - self.rect.x, p.y - self.rect.y);
        if self.power_btn().contains(l) {
            return Some(LauncherHit::Power);
        }
        let i = self.px(4);
        for next in [false, true] {
            if self.can_page(next) && self.page_button(next).contains(l) { return Some(LauncherHit::Page(next)); }
        }
        if self.classic {
            for k in self.first..self.matches.len().min(self.first + self.visible_rows()) {
                if self.classic_row(k - self.first).contains(l) {
                    return Some(LauncherHit::App(k));
                }
            }
            return Some(LauncherHit::Inside);
        }
        let start = self.sel / PAGE_SIZE * PAGE_SIZE;
        for k in start..self.matches.len().min(start + PAGE_SIZE) {
            if self.tile(k - start).inset(i, i).contains(l) {
                return Some(LauncherHit::App(k));
            }
        }
        Some(LauncherHit::Inside)
    }

    /// Moves the selection by `dx` columns / `dy` rows (clamped).
    pub fn nav(&mut self, dx: i32, dy: i32) {
        let n = self.matches.len() as i32;
        if n == 0 {
            return;
        }
        let s = (self.sel as i32 + dx + dy * if self.classic { 1 } else { L_COLS }).clamp(0, n - 1);
        if s as usize != self.sel {
            self.sel = s as usize;
            self.reveal_selection();
            self.dirty = true;
        }
    }
}

/// Case-insensitive (ASCII + Latin-1 lower-casing via `char::to_lowercase`) substring test,
/// without allocating.
fn contains_ci(hay: &str, needle: &str) -> bool {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let hs: Vec<char> = hay.chars().map(lower).collect();
    let ns: Vec<char> = needle.chars().map(lower).collect();
    if ns.is_empty() {
        return true;
    }
    hs.windows(ns.len()).any(|w| w == ns.as_slice())
}

pub(crate) fn render_launcher(l: &mut Launcher, apps: &[AppEntry], look: &Look, g: &mut GlyphCache, icons: &mut IconCache) {
    l.dirty = false;
    let size = l.rect.size();
    if l.cache.size() != size {
        l.cache = Surface::new(size.w, size.h);
    }
    if l.classic {
        render_classic_launcher(l, apps, look, g, icons);
        return;
    }
    let colors = look.ui.colors;
    let start = l.sel / PAGE_SIZE * PAGE_SIZE;
    let matches = &l.matches[start..l.matches.len().min(start + PAGE_SIZE)];
    let page_buttons = [false, true].map(|next| (next, l.page_button(next), l.can_page(next)));
    let tiles: Vec<Rect> = (0..matches.len()).map(|k| l.tile(k)).collect();
    let power = l.power_btn();
    let (hover, sel) = (l.hover, l.sel);
    let mut c = l.cache.canvas();
    c.clear(Color::TRANSPARENT);
    let (px, pxf) = (|v: i32| look.px(v), |v: f32| look.pxf(v));
    let lw = look.line;
    let full = Rect::new(0, 0, size.w, size.h);
    c.fill_rounded_rect(full, pxf(7.0), look.popup_bg);
    c.stroke_rounded_rect(full, pxf(7.0), lw as f32, look.popup_border);
    // Search field.
    let field = Rect::new(px(L_PAD), px(24), size.w - 2 * px(L_PAD), px(44));
    let field_bg = if look.dark { Color::hex(0x141A1B) } else { Color::hex(0xEEF2F2) };
    c.fill_rounded_rect(field, pxf(12.0), field_bg);
    c.stroke_rounded_rect(field, pxf(12.0), px(2) as f32, colors.accent);
    icons.draw_centered(&mut c, Icon::Search, Rect::new(field.x + px(12), field.y, px(20), field.h), px(18), colors.text_dim);
    let tx = field.x + px(44);
    let s = style(look, 15.0, colors.text);
    let by = baseline(&s, field.y, field.h);
    let w = if l.query.is_empty() {
        draw_text(&mut c, g, &style(look, 15.0, colors.text_dim), Point::new(tx + px(4), by), "Search apps");
        0.0
    } else {
        draw_text_elided(&mut c, g, &s, Point::new(tx, by), &l.query, (field.right() - px(20) - tx) as f32)
    };
    // Caret (static: no blinking, so an open launcher costs nothing while idle).
    let m12 = px(12);
    c.fill_rect(Rect::new(tx + w as i32 + lw, field.y + m12, px(2), field.h - 2 * m12), colors.accent);
    // Section caption.
    let cap = style(look, 12.0, colors.text_dim);
    let caption = if l.query.is_empty() { l.category.map_or("Categories", Category::name) } else { "Results" };
    draw_text(&mut c, g, &cap, Point::new(px(L_PAD + 2), px(98)), caption);
    // Grid.
    if matches.is_empty() {
        let r = Rect::new(0, px(L_GRID_Y), size.w, L_ROWS * px(L_TILE.h));
        let mut msg: Buf<96> = Buf::new();
        let _ = write!(msg, "No app matches \u{201C}{}\u{201D}", l.query);
        text_centered(&mut c, g, &style(look, 14.0, colors.text_dim), r, msg.as_str());
    }
    for (k, (&app, t)) in matches.iter().zip(&tiles).enumerate() {
        let (label, icon) = app.presentation(apps);
        let i4 = px(4);
        let cell = t.inset(i4, i4);
        let k = start + k;
        if k == sel {
            c.fill_rounded_rect(cell, pxf(5.0), colors.accent_soft.fade(if look.dark { 200 } else { 255 }));
            c.stroke_rounded_rect(cell, pxf(5.0), pxf(1.5), colors.accent.fade(150));
        } else if hover == Some(LauncherHit::App(k)) {
            c.fill_rounded_rect(cell, pxf(5.0), look.btn_hover);
        }
        let bs = px(52);
        let badge = Rect::new(cell.x + (cell.w - bs) / 2, cell.y + px(10), bs, bs);
        let accent = icon.app_accent(look.dark);
        app_badge(&mut c, look, badge, accent);
        icons.draw_centered(&mut c, icon, badge, px(32), accent);
        let name = Rect::new(cell.x + i4, badge.bottom() + px(6), cell.w - 2 * i4, px(20));
        text_centered(&mut c, g, &style(look, 13.0, colors.text), name, label);
    }
    // Footer.
    let foot = px(L_FOOT);
    let fy = size.h - foot;
    let foot_bg = if look.dark { Color::rgba(0, 0, 0, 40) } else { Color::rgba(20, 60, 60, 10) };
    c.set_clip(Rect::new(0, fy, size.w, foot));
    c.fill_rounded_rect(full, pxf(7.0), foot_bg);
    c.reset_clip();
    c.fill_rect(Rect::new(lw, fy, size.w - 2 * lw, lw), look.popup_border);
    let av = px(32);
    let avatar = Rect::new(px(L_PAD - 4), fy + (foot - av) / 2, av, av);
    icons.draw_centered(&mut c, Icon::Yarix, avatar, px(28), colors.accent);
    draw_text(&mut c, g, &style(look, 14.0, colors.text),
        Point::new(avatar.right() + px(10), fy + px(33)), "YarixOS");
    if l.matches.len() > PAGE_SIZE {
        let mut page = Buf::<24>::new();
        let _ = write!(page, "{} / {}", start / PAGE_SIZE + 1, l.matches.len().div_ceil(PAGE_SIZE));
        text_centered(&mut c, g, &cap, Rect::new(px(250), fy, px(72), foot), page.as_str());
        for (next, rect, enabled) in page_buttons {
            if enabled {
                if hover == Some(LauncherHit::Page(next)) { c.fill_rounded_rect(rect, pxf(6.0), look.btn_hover); }
                icons.draw_centered(&mut c, if next { Icon::ChevronRight } else { Icon::ChevronLeft }, rect, px(18), colors.text);
            }
        }
    }
    if hover == Some(LauncherHit::Power) {
        c.fill_rounded_rect(power, pxf(10.0), look.btn_hover);
    }
    icons.draw_centered(&mut c, Icon::Power, power, px(18), colors.text_dim);
}

fn render_classic_launcher(l: &mut Launcher, apps: &[AppEntry], look: &Look,
                           glyphs: &mut GlyphCache, icons: &mut IconCache) {
    let px = |v| look.px(v);
    let colors = look.ui.colors;
    let power = l.power_btn();
    let arrows = [false, true].map(|next| (next, l.page_button(next), l.can_page(next)));
    let rows = l.visible_rows();
    let rect = l.rect;
    let entries = (l.first..l.matches.len().min(l.first + rows))
        .map(|index| (index, l.classic_row(index - l.first)));
    // Each row and its hit target share the same geometry.
    let entries: Vec<_> = entries.collect();
    let mut c = l.cache.canvas();
    c.clear(colors.bg);
    look.ui.bevel(&mut c, Rect::new(0, 0, rect.w, rect.h), false);
    let search = Rect::new(px(5), px(5), rect.w - px(10), px(26));
    c.fill_rect(search, colors.input);
    look.ui.bevel(&mut c, search, true);
    let caption = if l.query.is_empty() { l.category.map_or("Search apps", Category::name) } else { &l.query };
    draw_text_elided(&mut c, glyphs, &style(look, 13.0, colors.text),
                     Point::new(px(12), px(23)), caption, (search.w - px(14)) as f32);
    for (index, row) in entries {
        let (label, icon) = l.matches[index].presentation(apps);
        let selected = match l.hover {
            Some(LauncherHit::App(hover)) => hover == index,
            _ => l.sel == index,
        };
        if selected { c.fill_rect(row, colors.accent); }
        let ink = if selected { colors.on_accent } else { colors.text };
        let badge = Rect::new(row.x + px(5), row.y, px(25), row.h);
        icons.draw_centered(&mut c, icon, badge, px(17), if selected { ink } else { icon.app_accent(false) });
        let text = style(look, 14.0, ink);
        draw_text_elided(&mut c, glyphs, &text, Point::new(badge.right() + px(6), baseline(&text, row.y, row.h)),
                         label, (row.w - px(42)) as f32);
    }
    for (next, button, enabled) in arrows {
        look.ui.bevel(&mut c, button, l.hover == Some(LauncherHit::Page(next)));
        let ink = if enabled { colors.text } else { colors.text_disabled };
        icons.draw_centered(&mut c, if next { Icon::ChevronDown } else { Icon::ChevronUp }, button, px(16), ink);
    }
    look.ui.bevel(&mut c, power, l.hover == Some(LauncherHit::Power));
    icons.draw_centered(&mut c, Icon::Power, power, px(16), colors.text);
}

// ---------------------------------------------------------------------------------------------
// Quick settings / power menu

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuItem {
    RefreshDesktop,
    Pin,
    Unpin,
    DesktopCopy,
    DesktopPaste,
    DesktopDelete,
    DisplaySettings,
    TestSound,
    Terminal,
    Dark,
    Layout,
    Motion,
    Restart,
    PowerOff,
    Settings,
}

const MENU: [Option<MenuItem>; 7] = [
    Some(MenuItem::Dark),
    Some(MenuItem::Layout),
    Some(MenuItem::Motion),
    Some(MenuItem::Settings),
    None,
    Some(MenuItem::Restart),
    Some(MenuItem::PowerOff),
];
const M_W: i32 = 248;
const M_ROW: i32 = 38;
const M_SEP: i32 = 11;
const M_PAD: i32 = 6;

#[derive(Clone, Copy)]
pub(crate) enum MenuAnchor {
    Calendar(Rect),
    Sound(Rect),
    Power(Rect),
    Desktop(Point, bool),
    DesktopItem(Point, usize, bool),
    Quick(Point, usize, bool),
}

impl MenuAnchor {
    fn items(self) -> &'static [Option<MenuItem>] {
        match self {
            Self::Quick(_, _, true) => &[Some(MenuItem::Unpin)],
            Self::Quick(_, _, false) => &[Some(MenuItem::Pin)],
            Self::Calendar(_) => &[],
            Self::Sound(_) => &[Some(MenuItem::TestSound)],
            Self::Power(_) => &MENU,
            Self::DesktopItem(_, _, true) => &[Some(MenuItem::DesktopCopy), Some(MenuItem::DesktopPaste), Some(MenuItem::DesktopDelete)],
            Self::DesktopItem(_, _, false) => &[Some(MenuItem::DesktopCopy), Some(MenuItem::DesktopDelete)],
            Self::Desktop(_, false) => &[Some(MenuItem::Terminal), Some(MenuItem::Settings), Some(MenuItem::DisplaySettings), Some(MenuItem::RefreshDesktop)],
            Self::Desktop(_, true) => &[Some(MenuItem::DesktopPaste), None, Some(MenuItem::Terminal), Some(MenuItem::Settings), Some(MenuItem::DisplaySettings), Some(MenuItem::RefreshDesktop)],
        }
    }
}

pub(crate) struct Menu {
    pub anchor: MenuAnchor,
    pub open: bool,
    pub rect: Rect,
    pub hover: Option<usize>,
    pub sel: Option<usize>,
    pub cache: Surface<'static>,
    pub dirty: bool,
    /// The UI scale its geometry is computed for.
    pub s: Scale,
}

/// Values shown in the menu.
pub(crate) struct MenuState {
    pub clock: ClockFace,
    pub dark: bool,
    pub layout: Layout,
    pub reduce_motion: bool,
}

impl Menu {
    pub fn new() -> Menu {
        Menu { anchor: MenuAnchor::Power(Rect::EMPTY), open: false, rect: Rect::EMPTY, hover: None, sel: None, cache: Surface::new(0, 0), dirty: true, s: Scale::ONE }
    }

    fn rows(s: Scale, items: &'static [Option<MenuItem>]) -> impl Iterator<Item = (usize, Option<MenuItem>, Rect)> {
        let pad = s.px(M_PAD);
        let mut y = pad;
        items.iter().enumerate().map(move |(i, m)| {
            let h = s.px(if m.is_some() { M_ROW } else { M_SEP });
            let r = Rect::new(pad, y, s.px(M_W) - 2 * pad, h);
            y += h;
            (i, *m, r)
        })
    }

    pub fn size(&self) -> Size {
        if matches!(self.anchor, MenuAnchor::Calendar(_)) { return Size::new(self.s.px(M_W), self.s.px(212)); }
        let h: i32 = Menu::rows(self.s, self.anchor.items()).map(|(_, _, r)| r.h).sum();
        Size::new(self.s.px(M_W), h + 2 * self.s.px(M_PAD))
    }

    /// Position the panel menu above its button or the desktop menu at the pointer.
    pub fn place(&mut self, anchor: MenuAnchor, screen: Size, scale: Scale) {
        self.anchor = anchor;
        self.s = scale;
        let s = self.size();
        let m = scale.px(4);
        let (x, y) = match anchor {
            MenuAnchor::Calendar(r) | MenuAnchor::Power(r) | MenuAnchor::Sound(r) => (r.right() - s.w, r.y - scale.px(10) - s.h),
            MenuAnchor::Quick(p, ..) | MenuAnchor::Desktop(p, _) | MenuAnchor::DesktopItem(p, ..) => (p.x, p.y),
        };
        self.rect = Rect::new(
            x.clamp(m, (screen.w - s.w - m).max(m)),
            y.clamp(m, (screen.h - s.h - m).max(m)),
            s.w, s.h,
        );
    }

    pub fn hit(&self, p: Point) -> Option<Option<usize>> {
        if !self.open || !self.rect.contains(p) {
            return None;
        }
        let l = Point::new(p.x - self.rect.x, p.y - self.rect.y);
        Some(Menu::rows(self.s, self.anchor.items()).find(|(_, m, r)| m.is_some() && r.contains(l)).map(|(i, _, _)| i))
    }

    pub fn item(&self, i: usize) -> Option<MenuItem> {
        self.anchor.items().get(i).copied().flatten()
    }

    /// Moves the keyboard selection to the next/previous item.
    pub fn nav(&mut self, d: i32) {
        let n = self.anchor.items().len() as i32;
        let mut i = self.sel.map_or(if d > 0 { -1 } else { n }, |s| s as i32);
        for _ in 0..n {
            i = (i + d).rem_euclid(n);
            if self.item(i as usize).is_some() {
                break;
            }
        }
        self.sel = Some(i as usize);
        self.dirty = true;
    }
}

pub(crate) fn render_menu(m: &mut Menu, st: &MenuState, look: &Look, g: &mut GlyphCache, icons: &mut IconCache) {
    m.dirty = false;
    let size = m.rect.size();
    if m.cache.size() != size {
        m.cache = Surface::new(size.w, size.h);
    }
    let colors = look.ui.colors;
    let (hover, sel) = (m.hover, m.sel);
    let scale = m.s;
    let mut c = m.cache.canvas();
    c.clear(Color::TRANSPARENT);
    let (px, pxf) = (|v: i32| look.px(v), |v: f32| look.pxf(v));
    let lw = look.line;
    let full = Rect::new(0, 0, size.w, size.h);
    if look.ui.classic {
        c.fill_rect(full, look.popup_bg);
        look.ui.bevel(&mut c, full, false);
    } else {
        c.fill_rounded_rect(full, pxf(5.0), look.popup_bg);
        c.stroke_rounded_rect(full, pxf(5.0), lw as f32, look.popup_border);
    }
    if matches!(m.anchor, MenuAnchor::Calendar(_)) {
        let title = style(look, 17.0, colors.text);
        let header = Rect::new(0, px(4), size.w, px(32));
        let days = match st.clock {
            ClockFace::Wall(min) | ClockFace::Wall12(min) => min.div_euclid(1440),
            ClockFace::Uptime(_) => {
                text_centered(&mut c, g, &title, header, "Date unavailable");
                return;
            }
        };
        let month = Month::containing(days);
        let mut label = Buf::<32>::new();
        let _ = write!(label, "{} {}", yarixos_ui::calendar::MONTHS[month.number as usize - 1], month.year);
        text_centered(&mut c, g, &title, header, label.as_str());
        let body = style(look, 13.0, colors.text);
        for i in 0..49 {
            let cell = Rect::new(px(12 + (i % 7) as i32 * 32), px(36 + (i / 7) as i32 * 24), px(32), px(24));
            if i < 7 {
                text_centered(&mut c, g, &body, cell, yarixos_ui::calendar::WEEK[i]);
            } else if let Some(day) = month.cell(i - 7) {
                if month.first + i64::from(day - 1) == days {
                    c.fill_rounded_rect(cell, pxf(6.0), look.btn_hover);
                }
                let mut number = Buf::<4>::new();
                let _ = write!(number, "{day}");
                text_centered(&mut c, g, &body, cell, number.as_str());
            }
        }
        return;
    }
    for (i, item, r) in Menu::rows(scale, m.anchor.items()) {
        let Some(item) = item else {
            c.fill_rect(Rect::new(r.x + px(8), r.y + (r.h - lw + 1) / 2, r.w - px(16), lw), look.border);
            continue;
        };
        let selected = hover == Some(i) || sel == Some(i);
        if selected {
            if look.ui.classic { c.fill_rect(r, colors.accent); }
            else { c.fill_rounded_rect(r, pxf(9.0), look.btn_hover); }
        }
        let danger = item == MenuItem::PowerOff;
        let (icon, label) = match item {
            MenuItem::Pin => (Icon::Star, "Pin to Quick Launch"),
            MenuItem::Unpin => (Icon::Close, "Unpin from Quick Launch"),
            MenuItem::DesktopCopy => (Icon::Copy, "Copy"),
            MenuItem::DesktopPaste => (Icon::Download, "Paste"),
            MenuItem::DesktopDelete => (Icon::Trash, "Delete…"),
            MenuItem::TestSound => (Icon::Volume, "Test Sound"),
            MenuItem::RefreshDesktop => (Icon::Refresh, "Refresh"),
            MenuItem::Terminal => (Icon::Terminal, "Terminal"),
            MenuItem::Dark => (if st.dark { Icon::Moon } else { Icon::Sun }, "Dark appearance"),
            MenuItem::Layout => (Icon::More, "Keyboard layout"),
            MenuItem::Motion => (Icon::Eye, "Reduce motion"),
            MenuItem::Settings => (Icon::Settings, if matches!(m.anchor, MenuAnchor::Desktop(..)) { "Settings" } else { "All settings\u{2026}" }),
            MenuItem::DisplaySettings => (Icon::Grid, "Display Settings"),
            MenuItem::Restart => (Icon::Refresh, "Restart"),
            MenuItem::PowerOff => (Icon::Power, "Shut down"),
        };
        let fg = if selected && look.ui.classic { colors.on_accent }
                 else if danger { colors.danger } else { colors.text };
        let ir = Rect::new(r.x + px(10), r.y, px(18), r.h);
        if item == MenuItem::Layout {
            // No keyboard icon in the set: a small keycap grid drawn in the icon style.
            let kh = px(13);
            let k = Rect::new(ir.x, ir.y + (ir.h - kh) / 2, px(18), kh);
            c.stroke_rounded_rect(k, pxf(2.5), pxf(1.5), colors.text_dim);
            for (dx, dy) in [(4, 3), (8, 3), (12, 3), (4, 6), (8, 6), (12, 6)] {
                c.fill_rect(Rect::new(k.x + px(dx), k.y + px(dy), px(2), px(2)), colors.text_dim);
            }
            c.fill_rect(Rect::new(k.x + px(5), k.y + px(9), px(8), lw), colors.text_dim);
        } else {
            let ink = match item {
                MenuItem::Terminal | MenuItem::Settings => icon.app_accent(look.dark),
                MenuItem::PowerOff => colors.danger,
                _ => colors.text_dim,
            };
            icons.draw_centered(&mut c, icon, ir, px(18), ink);
        }
        let s = style(look, 14.0, fg);
        draw_text(&mut c, g, &s, Point::new(r.x + px(40), baseline(&s, r.y, r.h)), label);
        let toggle = match item {
            MenuItem::Dark => Some(st.dark),
            MenuItem::Motion => Some(st.reduce_motion),
            _ => None,
        };
        if let Some(on) = toggle {
            // A miniature switch, matching yarixos-ui's.
            let (tw, th) = (px(32), px(18));
            let t = Rect::new(r.right() - px(10) - tw, r.y + (r.h - th) / 2, tw, th);
            let half = th / 2;
            c.fill_rounded_rect(t, th as f32 * 0.5, if on { colors.accent } else { colors.border_strong });
            let kx = if on { t.right() - half } else { t.x + half };
            c.fill_circle(kx as f32, t.y as f32 + th as f32 * 0.5, pxf(7.0), Color::WHITE);
        }
        if item == MenuItem::Layout {
            let s = style(look, 13.0, colors.accent);
            let txt = st.layout.short_name();
            let w = measure(&s, txt) as i32;
            draw_text(&mut c, g, &s, Point::new(r.right() - px(12) - w, baseline(&s, r.y, r.h)), txt);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Window switcher

pub(crate) struct Switcher {
    pub open: bool,
    pub order: Vec<u32>,
    pub sel: usize,
    pub rect: Rect,
    pub tiles: Vec<Rect>,
    pub cache: Surface<'static>,
    pub dirty: bool,
    /// Thumbnails must be (re)rendered from the windows' pixels.
    pub thumbs_dirty: bool,
    /// Tiles (local) to re-render when not `dirty`: selection / hover moves and live
    /// thumbnails repaint their own tiles only.
    pub part: Rect,
    pub hover: Option<usize>,
    /// The UI scale its geometry is computed for.
    pub s: Scale,
}

const S_TILE: Size = Size::new(208, 176);
const S_THUMB: Size = Size::new(184, 120);
const S_PAD: i32 = 18;

impl Switcher {
    pub fn new() -> Switcher {
        Switcher {
            open: false,
            order: Vec::new(),
            sel: 0,
            rect: Rect::EMPTY,
            tiles: Vec::new(),
            cache: Surface::new(0, 0),
            dirty: true,
            thumbs_dirty: true,
            part: Rect::EMPTY,
            hover: None,
            s: Scale::ONE,
        }
    }

    /// Tile `k` (local), if it shows a window.
    pub fn tile(&self, k: usize) -> Option<Rect> {
        if k < self.order.len() { self.tiles.get(k).copied() } else { None }
    }

    pub fn place(&mut self, screen: Size, s: Scale) {
        self.s = s;
        let n = self.order.len().max(1) as i32;
        let (tw, th, pad) = (s.px(S_TILE.w), s.px(S_TILE.h), s.px(S_PAD));
        let per_row = ((screen.w - 2 * pad - s.px(80)) / tw).clamp(1, 6);
        let cols = n.min(per_row);
        let rows = (n + per_row - 1) / per_row;
        let size = Size::new(cols * tw + 2 * pad, rows * th + 2 * pad);
        self.rect = crate::look::center_in(size, Rect::new(0, 0, screen.w, screen.h - s.px(crate::look::PANEL_RESERVE)));
        self.tiles = (0..n).map(|i| Rect::new(pad + (i % per_row) * tw, pad + (i / per_row) * th, tw, th)).collect();
        self.dirty = true;
        self.thumbs_dirty = true;
    }

    pub fn hit(&self, p: Point) -> Option<Option<usize>> {
        if !self.open || !self.rect.contains(p) {
            return None;
        }
        let l = Point::new(p.x - self.rect.x, p.y - self.rect.y);
        Some(self.tiles.iter().take(self.order.len()).position(|t| t.contains(l)))
    }
}

/// Re-renders the switcher cache: all of it when dirty (or resized), else only the tiles in
/// `s.part` (drawn clipped, so they come out exactly as in a full render).
pub(crate) fn render_switcher(s: &mut Switcher, wins: &[Window], look: &Look, g: &mut GlyphCache, icons: &mut IconCache) {
    let size = s.rect.size();
    let mut area = if s.dirty || s.thumbs_dirty { Rect::new(0, 0, size.w, size.h) } else { s.part };
    if s.cache.size() != size {
        s.cache = Surface::new(size.w, size.h);
        area = Rect::new(0, 0, size.w, size.h);
    }
    s.dirty = false;
    s.thumbs_dirty = false;
    s.part = Rect::EMPTY;
    if area.is_empty() {
        return;
    }
    let colors = look.ui.colors;
    let (sel, hover) = (s.sel, s.hover);
    let tiles = s.tiles.clone();
    let order = s.order.clone();
    let mut c = s.cache.canvas();
    // Nothing below resets the clip: every operation stays inside `area`.
    c.set_clip(area);
    c.clear(Color::TRANSPARENT);
    let (px, pxf) = (|v: i32| look.px(v), |v: f32| look.pxf(v));
    let lw = look.line;
    let full = Rect::new(0, 0, size.w, size.h);
    c.fill_rounded_rect(full, pxf(20.0), look.popup_bg);
    c.stroke_rounded_rect(full, pxf(20.0), lw as f32, look.popup_border);
    for (k, (id, t)) in order.iter().zip(&tiles).enumerate() {
        if !t.intersects(&area) {
            continue;
        }
        let Some(w) = wins.iter().find(|w| w.id == *id) else { continue };
        let i6 = px(6);
        let cell = t.inset(i6, i6);
        if k == sel {
            c.fill_rounded_rect(cell, pxf(5.0), colors.accent_soft);
            c.stroke_rounded_rect(cell, pxf(5.0), px(2) as f32, colors.accent);
        } else if hover == Some(k) {
            c.fill_rounded_rect(cell, pxf(5.0), look.btn_hover);
        }
        // Thumbnail: the window content scaled to fit, on a neutral card.
        let (thw, thh) = (px(S_THUMB.w), px(S_THUMB.h));
        let area = Rect::new(t.x + (t.w - thw) / 2, t.y + px(14), thw, thh);
        let src = w.pixels.size();
        if src.w > 0 && src.h > 0 {
            let k = (area.w as f32 / src.w as f32).min(area.h as f32 / src.h as f32).min(1.0);
            let (tw, th) = (((src.w as f32 * k) as i32).max(1), ((src.h as f32 * k) as i32).max(1));
            let dst = Rect::new(area.x + (area.w - tw) / 2, area.y + (area.h - th) / 2, tw, th);
            c.fill_rect(dst.outset(lw), look.border);
            c.blit_scaled(&w.pixels.view(), w.pixels.bounds(), dst, Filter::Bilinear);
            if w.minimized {
                c.fill_rect(dst, look.popup_bg.fade(110));
            }
        } else {
            c.fill_rounded_rect(area, pxf(8.0), look.content_bg);
        }
        let label = Rect::new(t.x + px(14), area.bottom() + px(8), t.w - px(28), px(22));
        if !crate::window::draw_bitmap_icon(&mut c, w.bitmap_icon.as_deref(), Rect::new(label.x, label.y, px(16), label.h)) {
            icons.draw_centered(&mut c, w.icon, Rect::new(label.x, label.y, px(16), label.h), px(16), w.icon.app_accent(look.dark));
        }
        let st = style(look, 13.0, colors.text);
        let tx = px(22);
        draw_text_elided(&mut c, g, &st, Point::new(label.x + tx, baseline(&st, label.y, label.h)), &w.title, (label.w - tx) as f32);
    }
}

/// Blits a cached overlay surface with an opacity and vertical offset.
pub(crate) fn blit_overlay(c: &mut Canvas<'_>, s: &Surface<'_>, at: Point, opacity: u8) {
    let mode = if opacity == 255 { BlitMode::Over } else { BlitMode::Opacity(opacity) };
    c.blit(&s.view(), s.bounds(), at, mode);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_faces() {
        // 2026-11-30 14:32 UTC: 20_787 days since the epoch.
        let min = 20_787 * 1440 + 14 * 60 + 32;
        let (a, b) = ClockFace::Wall(min).lines();
        assert_eq!(a.as_str(), "14:32");
        assert_eq!(b.as_str(), "Mon 30 Nov");
        let (a, _) = ClockFace::Wall12(min).lines();
        assert_eq!(a.as_str(), "2:32 PM");
        let midnight = 20_787 * 1440 + 5;
        assert_eq!(ClockFace::Wall12(midnight).lines().0.as_str(), "12:05 AM");
        assert_eq!(ClockFace::Wall12(midnight + 12 * 60).lines().0.as_str(), "12:05 PM");
        let (a, b) = ClockFace::Uptime(125).lines();
        assert_eq!((a.as_str(), b.as_str()), ("2:05", "uptime"));
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn buf_truncates_on_char_boundary() {
        let mut b: Buf<4> = Buf::new();
        let _ = write!(b, "aéé");
        assert_eq!(b.as_str(), "aé");
    }

    #[test]
    fn search_is_case_insensitive() {
        assert!(contains_ci("Terminal", "term"));
        assert!(contains_ci("Éditeur", "édit"));
        assert!(!contains_ci("Files", "x"));
    }
}
