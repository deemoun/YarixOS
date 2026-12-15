//! compositor: the vibeOS desktop. A thin, single-threaded glue around [`yarixos_wm::Engine`]
//! (window management, decorations, shell, compositing — all pure library code): it owns the
//! display, the input queue and the client connections, and feeds the engine events and time.
//!
//! # Event loop
//! One `wait_many` over: the input queue, the `"compositor"` service listener, one timer,
//! `PRESENT_DONE` while a present is in flight, and every client channel (`READABLE` while
//! the client is under its budgets, `WRITABLE` while its outbox is non-empty, `PEER_CLOSED`).
//! Each iteration drains input, reads a bounded number of messages per client, accepts new
//! clients, advances the engine's timers, renders + presents a frame if one is due and none is
//! in flight, then flushes client events, host actions and cursor changes. Idle = blocked in
//! `wait_many` with the timer at the engine's next deadline (the clock's next minute) or, while
//! the panel is visible, the next status sample (every [`STATUS_PERIOD_MS`]).
//!
//! # Frames
//! Damage-only: the engine returns the region it composited; exactly those rectangles are
//! presented. A late present allows one frame of independent staging. Only after
//! PRESENT_DONE can the compositor copy its damaged rows to the framebuffer. Frames are paced by the engine (`frame_interval_ms`), and the timer is
//! armed early by the measured host timer lateness (macOS coalesces QEMU timers), so frames
//! land on the 60 Hz grid instead of drifting to ~40 fps.
//!
//! # Boot options and rights
//! See [`options::Options`]; init passes the kernel command line as arguments. Startup
//! handles (from init): the display, the input queue and — for power off / reboot from the
//! shell menu — a duplicate of the root resource.

#![no_std]
#![no_main]

extern crate alloc;

mod session;
mod audio;
mod desktop;
mod clients;
mod guard;
mod recovery;
mod input;
mod options;
mod prefs;

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use yarixos_rt::thread::JoinHandle;
use alloc::vec::Vec;

use yarixos_gfx::{Canvas, Font, Size};
use yarixos_proto::Request;
use yarixos_rt::abi::{WaitItem, limits, obj, signals};
use yarixos_rt::display::{self, Display, Framebuffer};
use yarixos_rt::handle::{AsHandle, wait_item, wait_many};
use yarixos_rt::input::{InputEvent, InputQueue};
use yarixos_rt::process::{self, Command};
use yarixos_rt::service::{self, Listener};
use yarixos_rt::sysinfo::{self, Timer};
use yarixos_rt::time::Instant;
use yarixos_rt::{Error, Handle, println};
use yarixos_wm::{Config, Engine, HostAction, Status};

use clients::{Buffer, Client, Memory};
use options::Options;

yarixos_rt::entry!(main);

/// Status (CPU, memory) sampling period while the panel is visible.
const STATUS_PERIOD_MS: u64 = 2000;
/// Fixed wait items before the client channels: input, listener, timer, display.
const FIXED_ITEMS: usize = 4;
/// Clients the glue serves: one wait slot each, within the kernel's `wait_many` limit.
const MAX_CLIENTS: usize = limits::WAIT_MANY_MAX - FIXED_ITEMS - 3; // launch, desktop scan and application dialog

fn ms(ns: u64) -> u64 {
    ns / 1_000_000
}

fn load_font(path: &str) -> Option<&'static Font<'static>> {
    let bytes = yarixos_rt::fs::map_static(path).ok()?;
    yarixos_ui::leak_font(bytes)
}

/// CPU load from the kernel's per-CPU idle counters.
#[derive(Default)]
struct Sampler {
    packets: Option<(u64, u64)>,
    idle_ns: u64,
    at_ns: u64,
    /// `perfpanel`: this sample is offset.
    flip: bool,
}

impl Sampler {
    fn sample(&mut self) -> Option<Status> {
        let s = sysinfo::system().ok()?;
        let n = (s.cpu_count as usize).clamp(1, s.idle_ns.len());
        let idle: u64 = s.idle_ns[..n].iter().sum();
        let (di, dt) = (
            idle.saturating_sub(self.idle_ns),
            s.uptime_ns.saturating_sub(self.at_ns),
        );
        self.idle_ns = idle;
        self.at_ns = s.uptime_ns;
        let total = dt.saturating_mul(n as u64).max(1);
        let cpu = 100u64.saturating_sub(di.min(total) * 100 / total) as u8;
        Some(Status {
            cpu,
            mem_used: s.total_ram.saturating_sub(s.free_ram) / 1024,
            mem_total: s.total_ram / 1024,
        })
    }
}

/// Frame-time and latency statistics (logged with the `perf` option).
#[derive(Default)]
struct Perf {
    frames: u32,
    render_ns: u64,
    render_max: u64,
    present_ns: u64,
    pixels: u64,
    window_start: u64,
    /// Kernel time of a key press whose effect has not been presented yet, and the engine's
    /// commit count then.
    key_pending: Option<(u64, u64)>,
    key_lat: Vec<u64>,
    render_us: Vec<u32>,
    over_budget: u32,
    staged: u32,
    completed: u32,
}

/// `perf`: a theme switch requested by a client, timed until every window has been
/// repainted by its client and that frame is on screen.
struct ThemeProbe {
    t0: u64,
    windows: usize,
    /// Clients with a window that have not committed since the switch.
    waiting: Vec<yarixos_wm::ClientId>,
    /// The frame showing the last repaint is being presented.
    presenting: bool,
}

struct FrameMeter {
    font: &'static Font<'static>,
    glyphs: yarixos_gfx::GlyphCache,
    label: String,
}

struct QueuedFrame {
    key_ns: Option<u64>,
}

struct DesktopScan {
    links: Vec<yarixos_wm::AppEntry>,
    apps: Option<Vec<yarixos_wm::AppEntry>>,
    mask: u32,
}

struct Compositor {
    session:session::Session,
    opts: Options,
    eng: Engine,
    store: prefs::Store,
    theme_probe: Option<ThemeProbe>,
    display: Display,
    input: InputQueue,
    fb: Framebuffer,
    listener: Listener,
    timer: Timer,
    root: Option<Handle>,
    /// init's service control, as a launcher holds it (handed on to `services` apps).
    services: Option<Handle>,
    launcher_was_open: bool,
    refresh_apps: bool,
    next_reader: usize,
    /// Capabilities `apps.conf` grants to launched commands.
    grants: Vec<options::Grant>,
    launch_queue: VecDeque<(Option<String>, Box<dyn FnOnce() -> yarixos_rt::Result<process::Process> + Send>)>,
    launch_worker: Option<(Option<String>, JoinHandle<yarixos_rt::Result<process::Process>>)>,
    recovery: recovery::Recovery,
    desktop_scan: Option<JoinHandle<DesktopScan>>,
    prompt: Option<guard::Prompt>,
    departed: Vec<(process::Process, Option<String>, u64)>,
    pending_apps: Vec<(process::Process, alloc::string::String)>,
    clients: Vec<Client>,
    decoder: input::Decoder,
    /// Submission time and the key timestamp belonging to this exact frame.
    in_flight: Option<(u64, Option<u64>)>,
    // Allocate only on display backpressure. rects belongs to the queued frame
    // until submission. Never build a backlog beyond this one frame.
    back: Vec<u32>,
    queued: Option<QueuedFrame>,
    meter: Option<FrameMeter>,
    staging_failed: bool,
    late_ema: u64,
    sampler: Sampler,
    next_status: u64,
    next_desktop_refresh: u64,
    next_clock_sync: u64,
    perf: Perf,
    // Reused buffers (no per-frame allocation).
    rects: Vec<display::Rect>,
    items: Vec<WaitItem>,
    evs: Box<[InputEvent; 256]>,
    msg: Vec<u8>,
    hs: Vec<Handle>,
    raw: Vec<u32>,
    enc: Vec<u8>,
    enc_h: Vec<u32>,
    cursor_hidden: bool,
    cursor: Box<[u32; 64 * 64]>,
    first_frame: bool,
    start_ns: u64,
    /// Last logged window list and launcher / switcher state (`wmlog`).
    wm_seen: (Vec<yarixos_wm::WindowInfo>, bool, bool),
}

fn publish_timezone(display: &Display, minutes: i32) {
    if let Err(e) = yarixos_rt::sys::clock_set_timezone(display.as_handle().raw(), minutes) {
        println!("compositor: could not publish timezone: {e:?}");
    }
}

fn main() -> i32 {
    let start_ns = Instant::now().as_nanos();
    let mut opts = Options::parse(process::args().skip(1));
    let (Some(display), Some(input)) = (Display::take_startup(), InputQueue::take_startup()) else {
        println!("compositor: needs the display and input handles");
        return 1;
    };
    let root = process::take_startup_handle_of_type(obj::RESOURCE);
    // init's service control (`yarixos_rt::initctl`), handed on to `services` apps only.
    let services = yarixos_rt::initctl::take_startup_for_launcher();
    let info = match display.info() {
        Ok(i) => i,
        Err(e) => {
            println!("compositor: display info: {:?}", e);
            return 1;
        }
    };
    // A plain framebuffer has no hardware cursor (draw it) and may have a fixed mode.
    opts.sw_cursor |= info.flags & yarixos_rt::abi::display::FLAG_NO_HW_CURSOR != 0;
    let fixed = info.flags & yarixos_rt::abi::display::FLAG_FIXED_MODE != 0;
    if let Ok(bytes) = yarixos_rt::fs::map_static("/keyboard/han16.bin") {
        yarixos_gfx::han::install(bytes);
    }
    let fonts = match (
        load_font("/fonts/Lato-Regular.ttf"),
        load_font("/fonts/Lato-Light.ttf"),
        load_font("/fonts/SourceCodePro-Regular.ttf"),
    ) {
        (Some(ui), Some(light), Some(mono)) => yarixos_ui::Fonts { ui, light, mono },
        _ => {
            println!("compositor: cannot load the fonts in /fonts");
            return 1;
        }
    };
    let t_setup = Instant::now().as_nanos();
    let (apps, grants) = options::load_apps();
    let (settings, mut store) = prefs::load(process::args().skip(1));
    // A persisted (or `res=`) mode other than the boot mode: switch before the first frame.
    let boot = yarixos_proto::Resolution::new(info.width as u16, info.height as u16);
    let mut screen = Size::new(info.width as i32, info.height as i32);
    let want = settings.resolution;
    if want.width > 0 && want != boot {
        if fixed {
            println!(
                "compositor: resolution {} not offered (fixed mode), keeping {}",
                want, boot
            );
        } else if yarixos_proto::resolution_allowed(want, boot, boot) {
            match display.set_mode(want.width as u32, want.height as u32) {
                Ok(()) => screen = Size::new(want.width as i32, want.height as i32),
                Err(e) => println!(
                    "compositor: cannot switch to {}: {:?}, keeping {}",
                    want, e, boot
                ),
            }
        } else {
            println!(
                "compositor: resolution {} not offered, keeping {}",
                want, boot
            );
        }
    }
    let fb = match display.map_framebuffer() {
        Ok(f) => f,
        Err(e) => {
            println!("compositor: cannot map the framebuffer: {:?}", e);
            return 1;
        }
    };
    if let Err(e) = yarixos_rt::audio::start_mixer(&display) {
        println!("compositor: audio mixer unavailable: {e:?}");
    }
    let listener = match service::register("compositor") {
        Ok(l) => l,
        Err(e) => {
            println!("compositor: cannot register the service: {:?}", e);
            return 1;
        }
    };
    let Ok(timer) = Timer::create() else {
        println!("compositor: no timer");
        return 1;
    };
    let cfg = Config {
        screen,
        scale: settings.scale,
        boot_screen: Some(Size::new(info.width as i32, info.height as i32)),
        fixed_resolution: fixed,
        dark: settings.dark,
        classic: settings.classic,
        layouts: settings.layouts, shortcut: settings.shortcut,
        layout: yarixos_wm::Layout::from_code(&settings.layout).unwrap_or_default(),
        reduce_motion: settings.reduce_motion,
        software_cursor: opts.sw_cursor,
        tz_minutes: settings.tz_minutes,
        clock_24h: settings.clock_24h,
        apps,
        ..Config::default()
    };
    publish_timezone(&display, settings.tz_minutes);
    let napps = cfg.apps.len();
    let session=session::Session::new(fonts.ui);
    let mut eng = Engine::new(cfg, fonts);
    eng.set_accelerator(yarixos_app::accelerator());
    eng.set_quick_launch(store.quick_launch());
    let _ = yarixos_rt::fs::create_dir_all(yarixos_rt::desktop::DIRECTORY);

    if let Some(volume) = store.volume() {
        let resource=root.as_ref().unwrap_or(display.as_handle());
        let _ = yarixos_rt::sys::audio_set_volume(resource.raw(), volume);
    }
    eng.set_audio_volume(yarixos_rt::sys::audio_volume().ok());
    let t_engine = Instant::now().as_nanos();
    println!(
        "compositor: {}x{}, {} apps, layout {}, {} theme, tz {:+} min, scale {} %{}{}{} (setup {} us, engine {} us)",
        screen.w,
        screen.h,
        napps,
        eng.layout().short_name(),
        if settings.classic && settings.dark { "soviet" } else if settings.classic { "classic" } else if settings.dark { "dark" } else { "light" },
        settings.tz_minutes,
        eng.scale().percent(),
        if opts.sw_cursor {
            ", software cursor"
        } else {
            ""
        },
        if fixed { ", fixed mode" } else { "" },
        if root.is_some() {
            ""
        } else {
            ", no power control"
        },
        (t_setup - start_ns) / 1000,
        (t_engine - t_setup) / 1000,
    );
    let mut c = Compositor {
        session,
        opts,
        eng,
        store,
        theme_probe: None,
        display,
        input,
        fb,
        listener,
        timer,
        root,
        services,
        launcher_was_open: false,
        refresh_apps: false,
        next_reader: 0,
        grants,
        launch_queue: VecDeque::new(),
        launch_worker: None,
        recovery: Default::default(),
        desktop_scan: None,
        prompt: None,
        departed: Vec::new(),
        pending_apps: Vec::new(),
        clients: Vec::new(),
        decoder: input::Decoder::default(),
        in_flight: None,
        back: Vec::new(),
        queued: None,
        meter: opts.fps.then(|| FrameMeter {
            font: fonts.mono,
            glyphs: yarixos_gfx::GlyphCache::new(16 * 1024),
            label: String::from("FPS --   p95 --"),
        }),
        staging_failed: false,
        late_ema: 0,
        sampler: Sampler::default(),
        next_status: 0,
        next_desktop_refresh: 0,
        next_clock_sync: 0,
        perf: Perf::default(),
        rects: Vec::with_capacity(32),
        items: Vec::with_capacity(limits::WAIT_MANY_MAX),
        evs: Box::new([InputEvent::default(); 256]),
        msg: Vec::with_capacity(512),
        hs: Vec::with_capacity(4),
        raw: Vec::with_capacity(4),
        enc: Vec::with_capacity(256),
        enc_h: Vec::new(),
        cursor_hidden: false,
        cursor: Box::new([0; 64 * 64]),
        first_frame: true,
        start_ns,
        wm_seen: (Vec::new(), false, false),
    };
    c.setup_cursor();
    c.run()
}

impl Compositor {
    fn setup_cursor(&mut self) {
        // Start where the pointer really is (after a restart it is not the screen centre).
        if let Ok(i) = self.display.info()
            && (0..i.width as i32).contains(&i.cursor_x)
            && (0..i.height as i32).contains(&i.cursor_y)
            && (i.cursor_x, i.cursor_y) != (0, 0)
        {
            self.eng.pointer_motion(0, i.cursor_x, i.cursor_y);
        }
        let p = self.eng.pointer();
        let _ = self.display.move_cursor(p.x, p.y);
        if self.opts.sw_cursor {
            let _ = self.display.hide_cursor();
            let _ = self.display.track_cursor(false);
            let _ = self.eng.take_cursor();
        } else {
            let _ = self.display.track_cursor(true);
        }
    }

    fn run(&mut self) -> i32 {
        loop {
            let (now_ns, now) = self.now();
            self.periodic(now);
            self.eng.tick(now);
            self.frame(now);
            self.flush_outputs(now);
            let requested = self.arm_timer(now_ns);
            if let Err(e) = self.wait() {
                println!("compositor: wait failed: {:?}", e);
                return 1;
            }
            if self.items[2].observed & signals::SIGNALED != 0
                && let Some(req) = requested
            {
                let late = Instant::now().as_nanos().saturating_sub(req);
                self.late_ema = ((self.late_ema * 7 + late.min(8_000_000)) / 8).min(8_000_000);
            }
            self.dispatch();
            if self.session.logout{
                for (p,_) in &self.pending_apps{let _=p.kill();}
                if let Some(root)=&self.root{
                    for client in &self.clients{
                        if let Ok(p)=process::Process::open(root,client.pid,yarixos_rt::abi::rights::SAME){let _=p.kill();}
                    }
                }
                return 42
            }
        }
    }

    /// The time in ns, and the engine's time in ms. The latter runs ahead by the measured
    /// host timer lateness: the timer is armed that much early, and a wake-up that early must
    /// count as on time (or the loop would spin until the deadline really passes).
    fn now(&self) -> (u64, u64) {
        let ns = Instant::now().as_nanos();
        (ns, ms(ns + self.late_ema) + 1)
    }

    /// Wall clock re-sync (minute granularity) and status samples.
    fn periodic(&mut self, now: u64) {
        if now >= self.next_desktop_refresh {
            self.recovery.check();
            self.check_clients(now);
            if self.desktop_scan.is_none() {
                let apps = self.eng.apps().to_vec();
                let snapshot = self.snapshot();
                let refresh = self.refresh_apps;
                match yarixos_rt::thread::spawn(move || {
                    let updated = refresh.then(|| options::load_apps().0)
                        .filter(|list| !list.is_empty() && list != &apps);
                    DesktopScan {
                        links: desktop::links(updated.as_ref().unwrap_or(&apps)),
                        apps: updated,
                        mask: snapshot.sync(),
                    }
                }) {
                    Ok(worker) => {
                        self.desktop_scan = Some(worker);
                        self.refresh_apps = false;
                    }
                    Err(e) => println!("compositor: desktop scan: {e:?}"),
                }
            }
            self.next_desktop_refresh = now + 2000;
        }
        if now >= self.next_clock_sync {
            let local = yarixos_rt::time::wall_clock_ns()
                .ok()
                .map(|ns| (ns / 1_000_000) as i64 + self.eng.timezone() as i64 * 60_000);
            self.eng.set_wall_clock(now, local);
            self.next_clock_sync = now + 60_000;
        }
        if now >= self.next_status && self.eng.panel_visible() {
            #[cfg(target_arch="x86_64")]
            {
                let mut bytes=[0u8;2];
                let status=yarixos_rt::sys::sys_info(yarixos_rt::abi::info::PANEL_BATTERY,bytes.as_mut_ptr(),2);
                self.eng.set_battery((status==Ok(2) && bytes[0]<=100).then_some((bytes[0],bytes[1]!=0)));
            }
            let packets = yarixos_rt::net::interface().ok().filter(|i| i.present)
                .map(|i| (i.raw.tx_packets, i.raw.rx_packets));
            let activity = self.sampler.packets.zip(packets)
                .map_or((false, false), |(old, new)| (new.0 > old.0, new.1 > old.1));
            let capturing = self.root.as_ref().is_some_and(|h| yarixos_rt::sys::http_capture_active(h.raw()).unwrap_or(false));
            self.eng.set_capture_active(capturing);
            self.sampler.packets = packets;
            self.eng.set_network_activity(activity.0, activity.1);
            if let Some(mut s) = self.sampler.sample() {
                if self.opts.perf_panel {
                    self.sampler.flip = !self.sampler.flip;
                    if self.sampler.flip {
                        s.cpu = (s.cpu + 37) % 100;
                    }
                }
                self.eng.set_status(s);
            }
            self.next_status = now + STATUS_PERIOD_MS;
        }
        self.store.tick(now);
    }

    fn target_available(&self) -> bool {
        self.queued.is_none() && (self.in_flight.is_none() || !self.staging_failed)
    }

    fn frame(&mut self, now: u64) {
        if !self.target_available() || !self.eng.frame_due(now) {
            return;
        }
        let t0 = Instant::now().as_nanos();
        let (w, h, stride) = (
            self.fb.width() as i32,
            self.fb.height() as i32,
            self.fb.stride(),
        );
        let staged = self.in_flight.is_some();
        let pixels = if staged {
            let len = stride.saturating_mul(h as usize);
            if len > self.back.len() {
                if self.back.try_reserve_exact(len - self.back.len()).is_err() {
                    self.staging_failed = true;
                    return;
                }
                self.back.resize(len, 0);
            }
            self.back.as_mut_slice()
        } else {
            self.fb.pixels()
        };
        let Some(mut canvas) = Canvas::new(pixels, w, h, stride) else {
            return;
        };
        let damage = self.eng.render(now, &mut canvas);
        self.session.paint(&mut canvas,w,h);
        // An opaque overlay is safe on a fresh staging buffer. It is
        // updated only on real damage so an idle desktop stays asleep.
        self.rects.clear();
        if let Some(meter) = &mut self.meter && !damage.is_empty() && !self.session.active() {
            use yarixos_gfx::{Color, Point, Rect, TextStyle, draw_text};
            let area = Rect::new(0, 0, w.min(232), h.min(24));
            canvas.set_clip(area);
            canvas.fill_rect_copy(area, Color::hex(0x101820));
            let style = TextStyle::new(meter.font, 14.0, Color::hex(0x73e9c6));
            draw_text(&mut canvas, &mut meter.glyphs, &style, Point::new(6, 17), &meter.label);
            self.rects.push(display::Rect::new(0, 0, area.w as u32, area.h as u32));
        }
        let t1 = Instant::now().as_nanos();
        for c in &mut self.clients {
            c.commits = 0;
        }
        for r in damage.iter() {
            let r = r.intersect(&yarixos_gfx::Rect::new(0, 0, w, h));
            if !r.is_empty() {
                self.rects.push(display::Rect::new(
                    r.x as u32, r.y as u32, r.w as u32, r.h as u32,
                ));
            }
        }
        if self.rects.is_empty() {
            return;
        }
        let commits = self.eng.stats().commits;
        let key = self.perf.key_pending.take_if(|(_, c)| commits > *c).map(|(k, _)| k);
        if staged {
            self.queued = Some(QueuedFrame { key_ns: key });
        } else {
            self.submit(key);
        }
        // Only settled states (no animation in progress).
        if self.opts.wmlog && !self.eng.wants_frame() {
            self.log_windows();
        }
        if self.opts.perf {
            let p = &mut self.perf;
            p.frames += 1;
            p.staged += u32::from(staged);
            p.over_budget += u32::from(t1 - t0 > 16_666_667);
            p.render_us.push(((t1 - t0) / 1000) as u32);
            p.render_ns += t1 - t0;
            p.render_max = p.render_max.max(t1 - t0);
            p.pixels += damage.area();
        }
    }

    fn submit(&mut self, key: Option<u64>) {
        let start = Instant::now().as_nanos();
        match self.display.present(&self.rects) {
            Ok(_) => {
                self.in_flight = Some((start, key));
                if let Some(p) = &mut self.theme_probe && p.waiting.is_empty() {
                    p.presenting = true;
                }
            }
            Err(e) => {
                println!("compositor: present failed: {:?}", e);
                self.eng.damage_all();
            }
        }
    }

    fn submit_queued(&mut self) {
        let Some(QueuedFrame { key_ns: key }) = self.queued.take() else { return };
        let stride = self.fb.stride();
        let front = self.fb.pixels();
        for r in &self.rects {
            for y in r.y..r.y + r.h {
                let left = y as usize * stride + r.x as usize;
                let range = left..left + r.w as usize;
                front[range.clone()].copy_from_slice(&self.back[range]);
            }
        }
        self.submit(key);
    }

    /// Arms the timer for the earliest deadline; returns it (ns) if any.
    fn arm_timer(&mut self, now_ns: u64) -> Option<u64> {
        let mut deadline = self
            .eng
            .next_deadline_with_frame(self.target_available())
            .map(|t| t.saturating_mul(1_000_000));
        let refresh = self.next_desktop_refresh * 1_000_000;
        deadline = Some(deadline.map_or(refresh, |d| d.min(refresh)));
        if self.eng.panel_visible() {
            let s = self.next_status * 1_000_000;
            deadline = Some(deadline.map_or(s, |d| d.min(s)));
        }
        if let Some(t) = self.store.deadline() {
            let s = t.saturating_mul(1_000_000);
            deadline = Some(deadline.map_or(s, |d| d.min(s)));
        }
        if self.opts.perf && (self.perf.frames > 0 || self.perf.completed > 0) {
            let s = self.perf.window_start + 2_000_000_000;
            deadline = Some(deadline.map_or(s, |d| d.min(s)));
        }
        let d = deadline.map(|d| d.saturating_sub(self.late_ema).max(now_ns));
        let _ = self.timer.set(d.map(Instant::from_nanos));
        d
    }

    fn wait(&mut self) -> Result<usize, Error> {
        self.items.clear();
        self.items.push(wait_item(&self.input, signals::READABLE));
        self.items
            .push(wait_item(&self.listener, signals::READABLE));
        self.items.push(wait_item(&self.timer, signals::SIGNALED));
        // PRESENT_DONE is level-triggered (asserted while idle): wait for it only in flight.
        let ds = if self.in_flight.is_some() {
            signals::PRESENT_DONE
        } else {
            0
        };
        self.items.push(wait_item(&self.display, ds));
        for c in &self.clients {
            let mut s = signals::PEER_CLOSED;
            if c.readable() {
                s |= signals::READABLE;
            }
            if !c.outbox.is_empty() {
                s |= signals::WRITABLE;
            }
            self.items.push(wait_item(&c.ch, s));
        }
        if let Some((_, worker)) = &self.launch_worker {
            self.items.push(wait_item(worker, signals::TERMINATED));
        }
        if let Some(scan) = &self.desktop_scan {
            self.items.push(wait_item(scan, signals::TERMINATED));
        }
        if let Some(prompt) = &self.prompt {
            self.items.push(wait_item(&prompt.worker, signals::TERMINATED));
        }
        wait_many(&mut self.items, None)
    }

    /// Handles everything the wait reported.
    fn dispatch(&mut self) {
        let (_, now) = self.now();
        if self.items[3].observed & signals::PRESENT_DONE != 0
            && let Some((t, key)) = self.in_flight.take()
        {
            let done = Instant::now().as_nanos();
            if self.opts.perf {
                self.perf.completed += 1;
                self.perf.present_ns += done - t;
                if let Some(k) = key {
                    self.perf.key_lat.push(done.saturating_sub(k));
                }
            }
            if let Some(p) = self.theme_probe.take_if(|p| p.presenting) {
                println!(
                    "compositor: perf theme switch: {} clients repainted, on screen in {} us",
                    p.windows,
                    (done - p.t0) / 1000
                );
            }
            if self.first_frame {
                self.first_frame = false;
                println!(
                    "compositor: ready, first frame on screen at {} ms uptime ({} ms after start)",
                    done / 1_000_000,
                    (done - self.start_ns) / 1_000_000
                );
            }
            self.submit_queued();
        }
        if self.items[0].observed & signals::READABLE != 0 {
            // Bounded: at most 4 batches per iteration, the rest waits for the next one.
            for _ in 0..4 {
                match self.input.read(&mut self.evs[..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut start=0;
                        for i in 0..n {
                            let was_active=self.session.active();
                            if self.session.consume(&self.evs[i]){
                                if let Some((path,policy)) = self.session.isolated.take() {
                                    self.queue_launch(None,move || Command::new(path).sandbox(policy).spawn());
                                }
                                if start<i{self.decoder.feed(&mut self.eng,now,&self.evs[start..i]);}
                                if !was_active{
                                    for code in [29,97,56,100]{self.eng.key(now,code,false);}
                                }
                                // Never submit a pre-lock desktop after switching sessions.
                                self.queued = None;
                                start=i+1;self.eng.damage_all();
                            }
                        }
                        if start<n{self.decoder.feed(&mut self.eng,now,&self.evs[start..n]);}
                    }
                }
            }
            #[cfg(target_arch="x86_64")]
            if self.decoder.brightness_steps!=0 {
                let delta=core::mem::take(&mut self.decoder.brightness_steps) as i64;
                let _=yarixos_rt::sys::syscall(yarixos_rt::abi::sys::DISPLAY_BRIGHTNESS,
                    [self.display.as_handle().raw() as u64,delta as u64,0,0,0,0]);
            }
            if self.decoder.debug_chord && self.opts.debug_keys {
                println!("compositor: debug chord, crashing on purpose");
                panic!("debug chord");
            }
            self.decoder.debug_chord = false;
            if self.decoder.last_key_ns != 0 {
                if self.opts.perf {
                    self.perf.key_pending = Some((self.decoder.last_key_ns, self.eng.stats().commits));
                }
                self.decoder.last_key_ns = 0;
            }
        }
        // Limit aggregate reads even with many busy peers. Service writable and
        // closed channels every pass. Unread channels keep the wait set ready.
        let count = self.clients.len();
        let first = self.next_reader % count.max(1);
        let mut remaining = 2 * clients::READ_BUDGET;
        for offset in 0..count {
            let k = (first + offset) % count;
            let obs = self.items.get(FIXED_ITEMS + k).map_or(0, |i| i.observed);
            if obs & signals::WRITABLE != 0 {
                self.clients[k].flush();
            }
            if obs & signals::READABLE != 0 {
                if remaining > 0 {
                    self.read_client(k, now, &mut remaining);
                    self.next_reader = k + 1;
                }
            } else if obs & signals::PEER_CLOSED != 0 {
                self.clients[k].dead = true;
            }
        }
        let workers = FIXED_ITEMS + self.clients.len();
        let scan_index = workers + usize::from(self.launch_worker.is_some());
        let prompt_index = scan_index + usize::from(self.desktop_scan.is_some());
        let answered = self.prompt.is_some() && self.items[prompt_index].observed & signals::TERMINATED != 0;
        if self.desktop_scan.is_some() && self.items[scan_index].observed & signals::TERMINATED != 0 {
            if let Ok(scan) = self.desktop_scan.take().unwrap().join() {
                if let Some(apps) = scan.apps { self.eng.set_apps(apps); }
                self.restored(scan.mask);
                self.eng.set_desktop_links(scan.links);
            }
            if self.refresh_apps { self.next_desktop_refresh = 0; }
        }
        if self.launch_worker.is_some() && self.items[workers].observed & signals::TERMINATED != 0 {
            let (command, worker) = self.launch_worker.take().unwrap();
            let result = worker.join().and_then(|r| r);
            if let Err(e) = &result {
                println!("compositor: cannot launch {}: {e:?}", command.as_deref().unwrap_or("desktop item"));
            }
            if let (Some(command), Ok(process)) = (command, result) {
                if let Some(client) = self.clients.iter_mut().find(|c| c.pid == process.pid()) {
                    client.watch.command = Some(command.clone());
                    client.watch.process = Some(process);
                    let id = client.id;
                    self.restore_placement(id, &command);
                    self.eng.set_launch_command(id, command);
                } else {
                    self.pending_apps.push((process, command));
                }
            }
        }
        if answered {
            self.finish_prompt();
        }
        if self.items[1].observed & signals::READABLE != 0 {
            self.accept();
        }
        self.reap(now);
    }

    fn read_client(&mut self, k: usize, now: u64, remaining: &mut u32) {
        for _ in 0..clients::READ_BUDGET.min(*remaining) {
            if !self.clients[k].readable() {
                return;
            }
            match self.clients[k].ch.read(&mut self.msg, &mut self.hs) {
                Ok(()) => {}
                Err(Error::SHOULD_WAIT) => return,
                Err(_) => {
                    // PEER_CLOSED (and drained) or a broken channel.
                    self.clients[k].dead = true;
                    return;
                }
            }
            *remaining -= 1;
            let id = self.clients[k].id;
            self.raw.clear();
            self.raw.extend(self.hs.iter().map(|h| h.raw()));
            match Request::decode(&self.msg, &self.raw) {
                Ok(Request::AttachBuffer {
                    window,
                    buffer,
                    width,
                    height,
                    stride,
                }) => {
                    let (b, ok) = Buffer::attach(self.hs.remove(0), width, height, stride);
                    self.clients[k].buffers.push(b);
                    // An unusable buffer (not a VMO, smaller than declared) is made invalid so
                    // the engine rejects it (BadValue, then ReleaseBuffer closes our handle).
                    let (width, height, stride) = if ok {
                        (width, height, stride)
                    } else {
                        (0, 0, 0)
                    };
                    let req = Request::AttachBuffer {
                        window,
                        buffer,
                        width,
                        height,
                        stride,
                    };
                    let mem = Memory(&self.clients);
                    self.eng.client_request(now, id, req, &mem);
                }
                Ok(req) => {
                    if matches!(req, Request::Commit { .. }) {
                        self.clients[k].commits += 1;
                        if let Some(p) = &mut self.theme_probe {
                            p.waiting.retain(|c| *c != id);
                        }
                    }
                    if self.opts.perf
                        && let Request::SetSetting {
                            setting: yarixos_proto::Setting::Dark(_),
                        } = req
                    {
                        let mut waiting = Vec::new();
                        for w in self.eng.windows() {
                            if !waiting.contains(&w.client) {
                                waiting.push(w.client);
                            }
                        }
                        self.theme_probe = Some(ThemeProbe {
                            t0: Instant::now().as_nanos(),
                            windows: waiting.len(),
                            waiting,
                            presenting: false,
                        });
                    }
                    let mem = Memory(&self.clients);
                    self.eng.client_request(now, id, req, &mem);
                }
                Err(_) => {
                    // Malformed: our handles close here; the engine reports and counts it.
                    self.hs.clear();
                    self.eng
                        .client_message(now, id, &[], &[], &yarixos_wm::NoMemory);
                }
            }
            self.hs.clear();
        }
    }

    fn accept(&mut self) {
        for _ in 0..8 {
            let (ch, pid) = match self.listener.try_accept() {
                Ok(x) => x,
                Err(_) => return,
            };
            if !self.recovery.admit(pid, self.root.as_ref()) {
                println!("compositor: critical memory pressure, refusing new client pid={pid}");
                continue;
            }
            if self.clients.len() >= MAX_CLIENTS {
                println!("compositor: too many clients, refusing pid {}", pid);
                continue;
            }
            let command = self.pending_apps.iter().position(|(p, _)| p.pid() == pid)
                .map(|i| self.pending_apps.swap_remove(i).1);
            match self.eng.client_connected_for(command.clone()) {
                Some(id) => {
                    let mut c = Client::new(id, ch, pid);
                    c.watch.process = self.root.as_ref().and_then(|root|
                        process::Process::open(root, pid, yarixos_rt::abi::rights::SAME).ok());
                    if let Some(cmd) = &command { self.restore_placement(id, cmd); }
                    c.watch.command = command;
                    self.clients.push(c);
                }
                None => println!("compositor: engine refused pid {}", pid),
            }
        }
    }

    /// Drops dead clients (their windows close with the engine's animation).
    fn reap(&mut self, now: u64) {
        let mut k = 0;
        while k < self.clients.len() {
            if self.clients[k].dead {
                let c = self.clients.remove(k);
                self.eng.client_disconnected(now, c.id);
                if let Some(p) = c.watch.process {
                    if self.departed.len() == MAX_CLIENTS {
                        let (old, cmd, _) = self.departed.remove(0);
                        self.report(old, cmd, now);
                    }
                    self.departed.push((p, c.watch.command, now + 5000));
                }
            } else {
                k += 1;
            }
        }
    }

    /// Client events, host actions, cursor.
    fn flush_outputs(&mut self, now: u64) {
        let open = self.eng.launcher_open();
        if open && !self.launcher_was_open {
            // Show cached entries immediately. Coalesce repeated opens during a scan.
            self.refresh_apps = true;
            self.next_desktop_refresh = 0;
        }
        self.launcher_was_open = open;
        while let Some((id, ev)) = self.eng.next_event() {
            if ev.encode(&mut self.enc, &mut self.enc_h).is_err() {
                continue;
            }
            if let Some(c) = self.clients.iter_mut().find(|c| c.id == id) {
                c.send(&self.enc);
                use yarixos_proto::Event;
                if matches!(ev, Event::Key { .. } | Event::PointerButton { pressed: true, .. }
                    | Event::CloseRequested { .. }) {
                    c.watch.arm(&c.ch, now);
                }
            }
        }
        let mut reload_desktop = false;
        while let Some(a) = self.eng.next_action() {
            match a {
                HostAction::ReleaseBuffer { client, buffer } => {
                    if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                        c.release(buffer);
                    }
                }
                HostAction::Disconnect { client } => {
                    if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                        println!(
                            "compositor: disconnecting misbehaving client {} (pid {})",
                            client.0, c.pid
                        );
                        c.dead = true;
                    }
                }
                HostAction::RefreshDesktop => reload_desktop = true,
                HostAction::SaveQuickLaunch(commands) => {
                    self.store.set_quick_launch(&commands, now);
                }
                HostAction::DeleteDesktop(path) => self.queue_launch(None, move || {
                    Command::new("/bin/files").args(["--desktop-delete", &path]).spawn()
                }),
                HostAction::PasteDesktop(folder) => self.queue_launch(None, move || {
                    Command::new("/bin/files").args(["--desktop-paste", folder.as_deref().unwrap_or(yarixos_rt::desktop::DIRECTORY)]).spawn()
                }),
                HostAction::OpenDesktop(link) => self.queue_launch(None, move || match link {
                    Some(path) => desktop::open(&path),
                    None => Command::new("/bin/files").spawn(),
                }),
                HostAction::TestSound => audio::preview(),
                HostAction::SetVolume(value) => {
                    {
                        let root=self.root.as_ref().unwrap_or(self.display.as_handle());
                        if let Err(e) = yarixos_rt::sys::audio_set_volume(root.raw(), value) {
                            println!("compositor: volume: {:?}", e);
                            self.eng.set_audio_volume(yarixos_rt::sys::audio_volume().ok());
                        } else {
                            self.store.changed(&yarixos_proto::Setting::Volume(value), now);
                        }
                    }
                }
                HostAction::LaunchPinned(ref command) | HostAction::Launch { ref command } => {
                    let grant = if command == yarixos_wm::apps::DISPLAY_SETTINGS { "/bin/settings" } else if matches!(command.as_str(), "/bin/monitor --network" | "/bin/monitor --processes") { "/bin/monitor" } else { command.as_str() };

                    if matches!(a, HostAction::LaunchPinned(_)) && (
                        self.pending_apps.iter().any(|(_, cmd)| cmd == grant)
                        || self.launch_queue.iter().any(|(key, _)| key.as_deref() == Some(grant))
                        || self.launch_worker.as_ref().is_some_and(|(key, _)| key.as_deref() == Some(grant))
                    ) {
                        continue;
                    }
                    let caps = self.grant(grant);
                    let key = Some(String::from(grant));
                    let command = command.clone();
                    self.queue_launch(key, move || launch(&command, caps));
                }
                HostAction::SettingChanged { setting } => {
                    if let yarixos_proto::Setting::TzMinutes(minutes) = &setting {
                        publish_timezone(&self.display, *minutes);
                    }
                    if matches!(setting, yarixos_proto::Setting::Scale(_)) {
                        self.log_display();
                    }
                    self.store.changed(&setting, now)
                }
                HostAction::SetResolution { width, height } => {
                    self.switch_mode(width, height, now);
                }
                HostAction::PowerOff | HostAction::Reboot => {
                    let reboot = matches!(a, HostAction::Reboot);
                    self.store.flush_now();
                    println!(
                        "compositor: {}",
                        if reboot { "reboot" } else { "power off" }
                    );
                    if let Some(authority) = &self.root
                        && let Err(error) = sysinfo::poweroff(authority, reboot) {
                        println!("compositor: power request failed: {:?}", error);
                    }
                }
            }
        }
        // Clients that died while being written to.
        if self.clients.iter().any(|c| c.dead) {
            self.reap(now);
        }
        if reload_desktop { self.next_desktop_refresh = 0; }
        while self.launch_worker.is_none() && self.recovery.pressure != 2 {
            let Some((key, job)) = self.launch_queue.pop_front() else { break };
            match yarixos_rt::thread::spawn(job) {
                Ok(worker) => self.launch_worker = Some((key, worker)),
                Err(e) => println!("compositor: cannot start launch worker: {e:?}"),
            }
        }
        if let Some(c) = self.eng.take_cursor() {
            self.upload_cursor(c);
        }
        if self.opts.perf {
            self.perf_log();
        }
    }

    /// Logs the display mode and UI scale (startup line style; tests read it).
    fn log_display(&self) {
        let s = self.eng.screen_size();
        println!(
            "compositor: display {}x{} scale {} %",
            s.w,
            s.h,
            self.eng.scale().percent()
        );
    }

    /// Switches the display to `w × h` (asked for by the user through the settings): waits
    /// for an in-flight present, sets the mode, maps the new framebuffer (dropping the old
    /// mapping) and re-lays out the desktop; the pointer keeps its relative position. If the
    /// switch fails the desktop stays in its mode and clients are told so.
    fn switch_mode(&mut self, w: u32, h: u32, now: u64) {
        let old = self.eng.screen_size();
        if self.queued.take().is_some() {
            self.eng.damage_all();
        }
        self.back = Vec::new();
        self.staging_failed = false;
        if self.in_flight.take().is_some() {
            // The host may still be reading the old framebuffer.
            let _ = self.display.wait_present_done(Some(Instant::after(
                yarixos_rt::time::Duration::from_millis(500),
            )));
        }
        let t0 = Instant::now().as_nanos();
        let r = self
            .display
            .set_mode(w, h)
            .and_then(|_| self.display.map_framebuffer());
        match r {
            Ok(fb) => {
                // The old mapping is unmapped here.
                self.fb = fb;
                let size = Size::new(self.fb.width() as i32, self.fb.height() as i32);
                let p = self.eng.pointer();
                self.eng.resolution_changed(size);
                let (x, y) = (
                    (p.x as i64 * size.w as i64 / old.w.max(1) as i64) as i32,
                    (p.y as i64 * size.h as i64 / old.h.max(1) as i64) as i32,
                );
                self.eng.pointer_motion(now, x, y);
                let p = self.eng.pointer();
                let _ = self.display.move_cursor(p.x, p.y);
                println!(
                    "compositor: mode {}x{} in {} us",
                    size.w,
                    size.h,
                    (Instant::now().as_nanos() - t0) / 1000
                );
                self.log_display();
            }
            Err(e) => {
                println!(
                    "compositor: cannot switch to {}x{}: {:?}, staying at {}x{}",
                    w, h, e, old.w, old.h
                );
                if self.fb.mode_serial() != self.display.info().map_or(0, |i| i.mode_serial) {
                    // The mode changed but mapping failed: there is no way back; stay up
                    // with the old mapping (not shown) rather than crash.
                    println!("compositor: framebuffer lost after a mode switch");
                }
                self.eng.resolution_changed(old);
            }
        }
    }

    /// `wmlog`: prints the window list when it changed (after animations settle).
    fn log_windows(&mut self) {
        let (l, s) = (self.eng.launcher_open(), self.eng.switcher_open());
        let wins = self.eng.windows();
        if wins == self.wm_seen.0 && (l, s) == (self.wm_seen.1, self.wm_seen.2) {
            return;
        }
        println!(
            "compositor: windows {} launcher {} switcher {}",
            wins.len(),
            l as u8,
            s as u8
        );
        for w in &wins {
            let (f, c) = (w.frame, w.content);
            println!(
                "compositor: window c{}w{} {:?} frame {},{} {}x{} content {},{} {}x{} {:?}{}{}{}",
                w.client.0,
                w.id,
                w.title,
                f.x,
                f.y,
                f.w,
                f.h,
                c.x,
                c.y,
                c.w,
                c.h,
                w.mode,
                if w.minimized { " minimized" } else { "" },
                if w.focused { " focused" } else { "" },
                if w.mapped { "" } else { " unmapped" },
            );
        }
        self.wm_seen = (wins, l, s);
    }

    fn upload_cursor(&mut self, kind: Option<yarixos_wm::CursorKind>) {
        if self.opts.sw_cursor {
            return;
        }
        let Some(kind) = kind else {
            self.cursor_hidden = true;
            let _ = self.display.hide_cursor();
            return;
        };
        // Hardware tracking integrates relative motion even while hidden.
        // Restore the WM hit-test position before showing the cursor again.
        if self.cursor_hidden {
            let p = self.eng.pointer();
            let _ = self.display.move_cursor(p.x, p.y);
            self.cursor_hidden = false;
        }
        let img = self.eng.cursor_image(kind);
        let n = display::CURSOR_SIZE as usize;
        self.cursor.fill(0);
        let (w, h) = (
            img.width.clamp(0, n as i32) as usize,
            img.height.clamp(0, n as i32) as usize,
        );
        for y in 0..h {
            let src = &img.pixels[y * img.width as usize..][..w];
            self.cursor[y * n..y * n + w].copy_from_slice(src);
        }
        let hx = img.hotspot.x.clamp(0, n as i32 - 1) as u32;
        let hy = img.hotspot.y.clamp(0, n as i32 - 1) as u32;
        if let Err(e) = self.display.set_cursor(&self.cursor[..], hx, hy) {
            println!("compositor: set_cursor: {:?}", e);
        }
    }

    fn perf_log(&mut self) {
        let now = Instant::now().as_nanos();
        let p = &mut self.perf;
        if p.frames == 0 && p.completed == 0 {
            p.window_start = now;
            return;
        }
        let dt = now.saturating_sub(p.window_start);
        if dt < 2_000_000_000 {
            return;
        }
        let f = u64::from(p.frames).max(1);
        p.render_us.sort_unstable();
        let p95 = p.render_us.get((p.render_us.len() * 95).div_ceil(100).saturating_sub(1)).copied().unwrap_or(0);
        let fps = (u64::from(p.completed) * 1_000_000_000 + dt / 2) / dt;
        if let Some(meter) = &mut self.meter {
            use core::fmt::Write;
            meter.label.clear();
            let _ = write!(meter.label, "FPS {fps}   p95 {p95} us");
        }
        let (lat_avg, lat_max) = if p.key_lat.is_empty() {
            (0, 0)
        } else {
            (
                p.key_lat.iter().sum::<u64>() / p.key_lat.len() as u64,
                p.key_lat.iter().copied().max().unwrap_or(0),
            )
        };
        println!(
            "compositor: perf {} frames in {} ms ({} fps), render avg {} us max {} us, present {} us, {} KPix/frame, key-to-photon {} x avg {} us max {} us, render p95 {} us, over 16.67ms {}, staged {}",
            p.completed,
            dt / 1_000_000,
            fps,
            p.render_ns / f / 1000,
            p.render_max / 1000,
            p.present_ns / u64::from(p.completed).max(1) / 1000,
            p.pixels / f / 1000,
            p.key_lat.len(),
            lat_avg / 1000,
            lat_max / 1000, p95, p.over_budget, p.staged
        );
        p.render_us.clear();
        p.key_lat.clear();
        *p = Perf {
            render_us: core::mem::take(&mut p.render_us),
            key_lat: core::mem::take(&mut p.key_lat),
            key_pending: p.key_pending.take(),
            window_start: now,
            ..Perf::default()
        };
    }
}

// The `process`/`network` grants (BASIC plus these rights) never carry the secret store's.
const _: () = {
    use yarixos_rt::abi::rights;
    assert!((rights::BASIC | rights::OPEN_PROCESS | rights::NET_ADMIN) & rights::SECRETS == 0);
};

impl Compositor {
    /// The startup handles `apps.conf` grants `command`: a duplicate of the root resource
    /// reduced to what `process`/`network`/`power` need, for `secrets` a separate
    /// duplicate with exactly `BASIC | SECRETS` (so no other right travels with it into the
    /// terminal and the program it runs), and for `services` a write-only duplicate of
    /// init's service-control channel. None for other commands.
    fn grant(&self, command: &str) -> Vec<Handle> {
        use yarixos_rt::abi::rights;
        let mut out = Vec::new();
        if !matches!(auth_uid(),0|1000){return out;}
        if command == "/bin/partitioner --eject" {
            if let Some(handle)=self.root.as_ref().and_then(|r|r.duplicate(rights::BASIC | rights::MEDIA_EJECT).ok()){
                out.push(handle);
            }
            return out;
        }
        let Some(g) = self.grants.iter().find(|g| g.command == command) else {
            return out;
        };
        let mut r = if matches!(command, "/bin/monitor" | "/bin/settings") { rights::PACKET_INSPECT } else { 0 };
        if g.caps & options::caps::DISK_RESIZE != 0 { r |= rights::DISK_RESIZE; }
        if g.caps & options::caps::DISK_READ != 0 { r |= rights::DISK_READ; }
        if g.caps & options::caps::FILE_INSPECT != 0 { r |= rights::FILE_INSPECT; }
        if g.caps & options::caps::PROCESS != 0 {
            r |= rights::OPEN_PROCESS;
        }
        if g.caps & options::caps::NETWORK != 0 {
            r |= rights::NET_ADMIN;
        }
        if g.caps & options::caps::POWER != 0 {
            r |= rights::POWER;
        }
        if g.caps & options::caps::AUTOMATE != 0 {
            r |= rights::AUTOMATE;
        }
        if r != 0
            && let Some(h) = self
                .root
                .as_ref()
                .and_then(|root| {
                    let available = root.info().ok()?.rights & r;
                    (available != 0).then(|| root.duplicate(rights::BASIC | available).ok()).flatten()
                })
        {
            out.push(h);
        }
        if g.caps & options::caps::SECRETS != 0
            && let Some(h) = self
                .root
                .as_ref()
                .and_then(|root| root.duplicate(yarixos_rt::secret::LAUNCH_RIGHTS).ok())
        {
            out.push(h);
        }
        if g.caps & options::caps::SERVICES != 0
            && let Some(h) = self
                .services
                .as_ref()
                .and_then(|s| yarixos_rt::initctl::duplicate_for_app(s).ok())
        {
            out.push(h);
        }
        out
    }
}

impl Compositor {
    fn queue_launch(&mut self, key: Option<String>, job: impl FnOnce() -> yarixos_rt::Result<process::Process> + Send + 'static) {
        if self.launch_queue.len() >= 32 {
            println!("compositor: launch queue full");
            return;
        }
        self.launch_queue.push_back((key, Box::new(job)));
    }
}

/// Starts an app: `command` is a path followed by whitespace-separated arguments; `caps` are
/// passed as startup handles.
fn launch(command: &str, caps: Vec<Handle>) -> yarixos_rt::Result<process::Process> {
    let result = if let Some(id) = command.strip_prefix("app:") {
        yarixos_rt::launch::app(id)
    } else if command.ends_with(".app") {
        yarixos_rt::bundle::Bundle::load(command).and_then(|b| b.launch())
    } else {
        let mut words = command.split_whitespace();
        let mut cmd = Command::new(words.next().ok_or(Error::INVALID)?).args(words);
        for handle in caps {
            cmd = cmd.handle(handle);
        }
        cmd.spawn()
    };
    if let Ok(p) = &result {
        println!("compositor: launched {} (pid {})", command, p.pid());
    }
    result
}

fn auth_uid()->u32{yarixos_rt::fs::raw::identity(yarixos_rt::abi::identity::UID,0,0).unwrap_or(65534)as u32}
