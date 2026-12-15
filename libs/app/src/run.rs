//! [`run`]: the complete event loop of a `yarixos_ui` app in one window.

use alloc::vec::Vec;

use yarixos_proto::{Event as PEvent, Request as PReq, WindowStates};
use yarixos_rt::abi::{WaitItem, signals};
use yarixos_rt::handle::{wait_item, wait_many};
use yarixos_rt::sysinfo::Timer;
use yarixos_rt::time::Instant;
use yarixos_rt::{Error, Result, println};
use yarixos_ui::{App, Event as UEvent, Request as UReq, Ui};

use crate::conn::{Connection, Window, WindowOptions};
use crate::context::Context;
use crate::convert::{proto_cursor, to_ui_events};

/// Exit code of [`run`] when a desktop connection was refused or lost.
pub const EXIT_DISCONNECTED: i32 = 3;

/// The program name (`argv[0]`), prefix of the loop's log lines.
fn prog_name() -> &'static str {
    yarixos_rt::process::args()
        .next()
        .filter(|a| !a.is_empty())
        .unwrap_or("app")
}

fn now_ms() -> u64 {
    Instant::now().as_nanos() / 1_000_000
}

/// Runs a `yarixos_ui` app in one window until it closes; returns the process exit code
/// (`0` closed normally or [`Context::quit`]'s code, `1` setup failed, [`EXIT_DISCONNECTED`]
/// if the compositor went away). Use it as the body of `main`:
///
/// ```ignore
/// fn main() -> i32 {
///     yarixos_app::run(WindowOptions::new("Hello", 360, 200).app("hello", Icon::Star), Hello::new)
/// }
/// ```
///
/// `build(ui, cx)` creates the app: build its widgets with `ui.build(..)`, keep `cx` (a
/// [`Context`]) if the app needs extra event sources. The loop then: feeds compositor events
/// to the toolkit, runs `update` for every message, applies resizes (reallocating the
/// buffer), paints only what changed and commits it once per displayed frame, performs the
/// toolkit's requests (title, cursor, clipboard, close), follows the desktop theme, and
/// sleeps in one `wait_many` until the next event, toolkit deadline, periodic timer or
/// watched handle. Nothing is painted while the window is minimized.
pub fn run<A, F>(opts: WindowOptions, build: F) -> i32
where
    A: App,
    F: FnOnce(&mut Ui<A::Msg>, &Context<A::Msg>) -> A,
{
    let opening = WindowSession::open(&opts, build);
    if matches!(opening, Err(Error::PEER_CLOSED)) {
        println!("{}: desktop connection closed during startup. Check memory and window limits.", prog_name());
        return EXIT_DISCONNECTED;
    }
    match opening.and_then(|mut session| session.pump(None, |_| false).map(|code| code.unwrap_or(1)))
    {
        Ok(code) => code,
        Err(Error::PEER_CLOSED) => {
            println!("{}: the compositor went away", prog_name());
            EXIT_DISCONNECTED
        }
        Err(e) => {
            println!("{}: {:?}", prog_name(), e);
            1
        }
    }
}

/// `o` with its logical sizes converted to pixels at scale `k`.
fn physical(o: &WindowOptions, k: yarixos_ui::Scale) -> WindowOptions {
    let px = |v: u32| k.px(v.min(i32::MAX as u32 / 4) as i32).max(0) as u32;
    WindowOptions {
        width: px(o.width),
        height: px(o.height),
        min_width: px(o.min_width),
        min_height: px(o.min_height),
        max_width: px(o.max_width),
        max_height: px(o.max_height),
        ..o.clone()
    }
}

/// State of the loop besides the app.
struct Looper<M> {
    app_icon: Option<yarixos_ui::Icon>,
    conn: Connection,
    win: Window,
    cx: Context<M>,
    automation: Option<crate::automation::Server>,
    timer: Timer,
    items: Vec<WaitItem>,
    msgs: Vec<M>,
    shown: bool,
    start_ms: u64,
    perf: PaintPerf,
    /// When the oldest input not yet on screen arrived (`appperf` latency).
    input_at: Option<Instant>,
}

/// Paint-time statistics, logged every 2 s while frames are painted when the kernel
/// command line holds `appperf` (measurements: scrolling, animations).
#[derive(Default)]
struct PaintPerf {
    on: bool,
    frames: u32,
    total_ns: u64,
    max_ns: u64,
    pixels: u64,
    since_ms: u64,
    /// Input-to-commit latencies of the frames that showed input (µs).
    lat_n: u32,
    lat_total: u64,
    lat_max: u64,
}

impl PaintPerf {
    fn new() -> PaintPerf {
        let on =
            yarixos_rt::sysinfo::cmdline().is_ok_and(|c| c.split_whitespace().any(|a| a == "appperf"));
        PaintPerf {
            on,
            ..PaintPerf::default()
        }
    }

    /// A frame that showed input which arrived `us` ago.
    fn latency(&mut self, us: u64) {
        self.lat_n += 1;
        self.lat_total += us;
        self.lat_max = self.lat_max.max(us);
    }

    fn record(&mut self, ns: u64, pixels: u64, now: u64) {
        if self.frames == 0 {
            self.since_ms = now;
        }
        self.frames += 1;
        self.total_ns += ns;
        self.max_ns = self.max_ns.max(ns);
        self.pixels += pixels;
        if now >= self.since_ms + 2000 {
            println!(
                "{}: perf {} frames, paint+commit avg {} us max {} us, {} KPix/frame, input->commit {} x avg {} us max {} us",
                prog_name(),
                self.frames,
                self.total_ns / self.frames as u64 / 1000,
                self.max_ns / 1000,
                self.pixels / self.frames as u64 / 1000,
                self.lat_n,
                self.lat_total.checked_div(self.lat_n as u64).unwrap_or(0),
                self.lat_max
            );
            *self = PaintPerf {
                on: true,
                ..PaintPerf::default()
            };
        }
    }
}

/// A toolkit window that can yield control to an outer event loop without
/// releasing the compositor connection, widget state or backing buffers.
pub struct WindowSession<A: App> {
    ui: Ui<A::Msg>,
    app: A,
    looper: Looper<A::Msg>,
}
impl<A: App> WindowSession<A> {
    pub fn open<F>(opts: &WindowOptions, build: F) -> Result<Self>
    where
        A: App,
        F: FnOnce(&mut Ui<A::Msg>, &Context<A::Msg>) -> A,
    {
        let start_ms = now_ms();
        let fonts = crate::fonts()?;
        let mut conn = Connection::connect(&opts.app_name, opts.icon)?;
        // The UI scale must be known before the window is created (its size is logical).
        let _ = conn.fetch_settings()?;
        let k = conn.scale;
        let win = conn.create_window(&physical(opts, k))?;
        let automation = crate::automation::Server::open(opts);
        let reserved = if automation.is_some() {
            1 + crate::automation::MAX_CLIENTS
        } else {
            0
        };
        let cx = Context::new(
            conn.dark,
            conn.screen,
            start_ms,
            crate::MAX_WATCHES - reserved,
        );
        {
            let mut i = cx.inner.borrow_mut();
            i.settings = conn.settings.clone();
            i.scale = k;
            i.window = win.id();
        }
        let mut ui = Ui::new(
            (if conn.settings.as_ref().is_some_and(|s| s.classic) {
                if conn.dark { yarixos_ui::Theme::soviet(fonts) } else { yarixos_ui::Theme::classic(fonts) }
            } else {
                crate::theme(fonts, conn.dark)
            })
            .for_app(opts.icon)
            .scaled(k),
            win.configured_size(),
        );
        ui.set_smooth_scroll(!conn.settings.as_ref().is_some_and(|s| s.reduce_motion));
        let mut app = build(&mut ui, &cx);
        let l = Looper {
            app_icon: opts.icon,
            conn,
            win,
            cx,
            automation,
            timer: Timer::create()?,
            items: Vec::with_capacity(8),
            msgs: Vec::new(),
            shown: false,
            start_ms,
            perf: PaintPerf::new(),
            input_at: None,
        };
        ui.dispatch(&mut app, UEvent::Tick, start_ms);
        Ok(Self { ui, app, looper: l })
    }
    /// Set a 32x32 application icon from premultiplied ARGB pixels.
    pub fn set_icon(&mut self, argb: &[u32; 1024]) -> Result<()> {
        let pixels = argb.iter().map(|&v| {
            if v >> 24 < 128 { 0 } else {
                (0x8000 | ((v >> 9) & 0x7c00) | ((v >> 6) & 0x3e0) | ((v >> 3) & 31)) as u16
            }
        }).collect();
        self.looper.conn.send(&yarixos_proto::Request::SetIcon {
            window: self.looper.win.id(), pixels,
        })
    }
    pub fn parts(&mut self) -> (&mut Ui<A::Msg>, &mut A) {
        (&mut self.ui, &mut self.app)
    }
    /// Process input until the predicate is true or an absolute monotonic
    /// millisecond deadline expires. Some(code) means the window closed.
    pub fn pump(
        &mut self,
        deadline: Option<u64>,
        ready: impl Fn(&A) -> bool,
    ) -> Result<Option<i32>> {
        let Self { ui, app, looper: l } = self;
        loop {
            let now = now_ms();
            l.cx.inner.borrow_mut().now = now;
            l.events(ui, app, now)?;
            if let Some(size) = l.win.apply_configure(&mut l.conn)? {
                ui.dispatch(app, UEvent::Resize(size), now);
            }
            // Timers: the toolkit's (animations, caret, `ui.after`) and the app's periodic ones.
            if ui.next_deadline().is_some_and(|d| d <= now) {
                ui.dispatch(app, UEvent::Tick, now);
            }
            l.cx.due(now, &mut l.msgs);
            l.deliver(ui, app);
            // The app's per-frame drawing, only when a frame can actually be shown.
            if l.win.visible()
                && l.win.can_draw()
                && let Some(m) = l.cx.take_frame()
            {
                l.msgs.push(m);
                l.deliver(ui, app);
            }
            if let Some(code) = l.requests(ui, app, now)? {
                return Ok(Some(code));
            }
            if l.win.visible()
                && ui.needs_paint()
                && l.win.can_draw()
                && let Some(mut c) = l.win.canvas()
            {
                let t0 = if l.perf.on {
                    Instant::now().as_nanos()
                } else {
                    0
                };
                let damage = ui.paint(&mut c);
                l.win.commit(&mut l.conn, &damage)?;
                if l.perf.on {
                    if let Some(t) = l.input_at.take() {
                        l.perf.latency(t.elapsed().as_micros() as u64);
                    }
                    let px = damage.iter().map(|r| (r.w * r.h) as u64).sum();
                    l.perf.record(Instant::now().as_nanos() - t0, px, now);
                }
            }
            if !ui.needs_paint() {
                // That input changed nothing on screen: it has no latency to measure.
                l.input_at = None;
            }
            if l.automation
                .as_mut()
                .is_some_and(|s| s.service(ui, app, now, l.cx.focused()))
            {
                continue; // Apply dispatched actions (including title and close) before waiting.
            }
            if ready(app) || deadline.is_some_and(|d| now_ms() >= d) {
                return Ok(None);
            }
            l.wait(ui, now, deadline)?;
            // Watched handles.
            if l.items.len() > 2 {
                l.cx.fired(&l.items[2..], &mut l.msgs);
                l.deliver(ui, app);
            }
        }
    }
}

impl<M: Clone + 'static> Looper<M> {
    /// Drains the compositor channel into the toolkit.
    fn events<A: App<Msg = M>>(&mut self, ui: &mut Ui<M>, app: &mut A, now: u64) -> Result<()> {
        while let Some(ev) = self.conn.poll()? {
            if ev.window().is_some_and(|w| w != self.win.id()) {
                continue;
            }
            if self.win.handle(&ev) {
                if let PEvent::Configure { states, .. } = ev {
                    let visible = !states.has(WindowStates::MINIMIZED);
                    let was = self.cx.inner.borrow().visible;
                    self.cx.set_visible(visible, now);
                    let mut i = self.cx.inner.borrow_mut();
                    i.focused = states.has(WindowStates::FOCUSED);
                    if was != visible
                        && let Some(f) = i.on_visibility.as_mut()
                    {
                        self.msgs.push(f(visible));
                    }
                }
                if matches!(ev, PEvent::FrameDone { .. }) && !self.shown {
                    self.shown = true;
                    println!(
                        "{}: window shown at {} ms ({} ms after start)",
                        prog_name(),
                        now,
                        now.saturating_sub(self.start_ms)
                    );
                }
                continue;
            }
            match ev {
                PEvent::FileClipboard { paths, cut } => {
                    if let Some(f) = self.cx.inner.borrow().file_clip_cb { self.msgs.push(f(paths, cut)); }
                }
                PEvent::FileDropped { path, .. } => app.file_dropped(ui, path),
                PEvent::FocusIn { .. } | PEvent::FocusOut { .. } => {
                    self.cx.inner.borrow_mut().focused = matches!(ev, PEvent::FocusIn { .. });
                    to_ui_events(&ev, |e| ui.dispatch(app, e, now));
                }
                PEvent::ThemeChanged { dark } => {
                    self.cx.inner.borrow_mut().dark = dark;
                    if !ui.theme().classic_3x && let Ok(f) = crate::fonts() {
                        ui.set_theme(crate::theme(f, dark).for_app(self.app_icon).scaled(ui.scale()));
                    }
                    if let Some(m) = self.cx.theme_changed(dark) {
                        self.msgs.push(m);
                    }
                }
                PEvent::Settings { settings } | PEvent::FullSettings { settings } => {
                    ui.set_smooth_scroll(!settings.reduce_motion);
                    // A new scale: re-theme now; the compositor's Configure with the window's
                    // new pixel size follows and resizes the buffer.
                    if !ui.theme().classic_3x && (settings.classic != ui.theme().classic || settings.dark != ui.theme().dark) && let Ok(f) = crate::fonts() {
                        let t = if settings.classic && settings.dark { yarixos_ui::Theme::soviet(f) } else if settings.classic { yarixos_ui::Theme::classic(f) } else { crate::theme(f, settings.dark) };
                        ui.set_theme(t.for_app(self.app_icon).scaled(ui.scale()));
                    }
                    let k = self.conn.scale;
                    if k != ui.scale() {
                        ui.set_scale(k);
                        self.cx.inner.borrow_mut().scale = k;
                    }
                    self.cx.inner.borrow_mut().screen = self.conn.screen;
                    let mut i = self.cx.inner.borrow_mut();
                    if let Some(f) = i.on_settings.as_mut() {
                        self.msgs.push(f(&settings));
                    }
                    i.settings = Some(settings);
                }
                PEvent::Error { code, window } => println!(
                    "{}: compositor error {:?} (window {})",
                    prog_name(),
                    code,
                    window
                ),
                ref other => {
                    if matches!(
                        other,
                        PEvent::Key { .. }
                            | PEvent::PointerButton { .. }
                            | PEvent::PointerMotion { .. }
                            | PEvent::Scroll { .. }
                    ) && self.perf.on
                        && self.input_at.is_none()
                    {
                        self.input_at = Some(Instant::now());
                    }
                    to_ui_events(other, |e| ui.dispatch(app, e, now))
                }
            }
        }
        Ok(())
    }

    /// Runs `update` for queued source messages, then for whatever they produced.
    fn deliver<A: App<Msg = M>>(&mut self, ui: &mut Ui<M>, app: &mut A) {
        for m in self.msgs.drain(..) {
            app.update(ui, m);
            while let Some(m) = ui.next_message() {
                app.update(ui, m);
            }
        }
    }

    /// Performs the toolkit's requests; `Some(code)` when the app is done.
    fn requests<A: App<Msg = M>>(
        &mut self,
        ui: &mut Ui<M>,
        app: &mut A,
        now: u64,
    ) -> Result<Option<i32>> {
        let id = self.win.id();
        let out = core::mem::take(&mut self.cx.inner.borrow_mut().outbox);
        for r in &out {
            self.conn.send(r)?;
        }
        for r in ui.take_requests() {
            match r {
                UReq::SetTitle(t) => {
                    self.win.set_title(&mut self.conn, &t)?;
                    if let Some(s) = &mut self.automation {
                        s.title = t;
                    }
                }
                UReq::SetCursor(s) => self.conn.send(&PReq::SetCursor {
                    window: id,
                    shape: proto_cursor(s),
                })?,
                UReq::SetClipboard(mut text) => {
                    if text.len() > yarixos_proto::MAX_CLIPBOARD {
                        let cut = (0..=yarixos_proto::MAX_CLIPBOARD)
                            .rev()
                            .find(|&k| text.is_char_boundary(k))
                            .unwrap_or(0);
                        text.truncate(cut);
                    }
                    self.conn.send(&PReq::SetClipboard { text })?
                }
                UReq::GetClipboard => self.conn.send(&PReq::GetClipboard)?,
                UReq::Close => {
                    self.conn.send(&PReq::DestroyWindow { window: id })?;
                    return Ok(Some(0));
                }
            }
        }
        if let Some(code) = self.cx.inner.borrow().quit {
            self.conn.send(&PReq::DestroyWindow { window: id })?;
            return Ok(Some(code));
        }
        let _ = (app, now);
        Ok(None)
    }

    /// Sleeps until the next compositor event, deadline or watched handle.
    fn wait(&mut self, ui: &Ui<M>, now: u64, outer: Option<u64>) -> Result<()> {
        let mut deadline = ui.next_deadline().into_iter().chain(outer).min();
        if let Some(t) = self.cx.next_deadline() {
            deadline = Some(deadline.map_or(t, |d| d.min(t)));
        }
        // A deadline that is already due but could not be served (waiting for a frame)
        // must not spin: retry a few ms later (or when the frame arrives).
        let deadline = deadline.map(|d| d.max(now + 1));
        let _ = self
            .timer
            .set(deadline.map(|d| Instant::from_nanos(d * 1_000_000)));
        self.items.clear();
        self.items.push(wait_item(
            self.conn.channel(),
            signals::READABLE | signals::PEER_CLOSED,
        ));
        self.items.push(wait_item(&self.timer, signals::SIGNALED));
        self.cx.wait_items(&mut self.items);
        if let Some(s) = &self.automation {
            s.watch(&mut self.items);
        }
        match wait_many(&mut self.items, None) {
            Ok(_) => Ok(()),
            Err(Error::BAD_HANDLE) | Err(Error::WRONG_TYPE) | Err(Error::ACCESS) => {
                // A watched handle was closed under us: drop it and carry on.
                self.cx.prune();
                for it in &mut self.items {
                    it.observed = 0;
                }
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}
