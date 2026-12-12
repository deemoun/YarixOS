//! Event-driven game windows using the regular compositor and shared graphics library.
pub use crate::Event;
use crate::{Connection, Request, Window, WindowOptions, WindowStates};
pub use yarixos_gfx::{self as gfx, Canvas, Color, Point, Rect, Region, Surface, game::*};
pub use yarixos_proto::{Button, Key, KeyState};
use yarixos_rt::{
    Error, Result,
    time::{Duration, Instant},
};

/// Single-window loop. Drain input with poll, then call frame once per iteration.
pub struct GameWindow {
    conn: Connection,
    win: Window,
    last: Instant,
    next: Instant,
    interval: Duration,
    focused: bool,
    dirty: bool,
}

impl GameWindow {
    /// Open centered at 60 fps. Frame completion always provides backpressure.
    pub fn open(name: &str, title: &str, width: u32, height: u32) -> Result<Self> {
        let mut conn = Connection::connect(name, None)?;
        let win = conn.create_window(&WindowOptions::new(title, width, height).centered())?;
        let now = Instant::now();
        Ok(Self {
            conn,
            win,
            last: now,
            next: now,
            interval: Duration::from_micros(16_667),
            focused: true,
            dirty: true,
        })
    }

    /// Zero disables the additional clock limit for benchmarks.
    pub fn set_fps(&mut self, fps: u32) {
        self.interval = Duration::from_nanos(1_000_000_000u64.checked_div(fps.into()).unwrap_or(0));
    }

    pub fn title(&mut self, title: &str) -> Result<()> {
        self.win.set_title(&mut self.conn, title)
    }

    pub fn capture(&mut self, on: bool) -> Result<()> {
        self.conn.send(&Request::SetPointerCapture {
            window: self.win.id(),
            on,
        })
    }

    /// F11 toggles fullscreen. Escape requests close. Focus events still reach the game.
    pub fn poll(&mut self) -> Result<Option<Event>> {
        let mut event = self.poll_with_escape()?;
        if let Some(Event::Key {
            key: Key::Escape,
            state: KeyState::Pressed,
            ..
        }) = event
        {
            event = Some(Event::CloseRequested {
                window: self.win.id(),
            });
        }
        Ok(event)
    }

    /// Switch between windowed and fullscreen presentation.
    pub fn toggle_fullscreen(&mut self) -> Result<()> {
        self.conn.send(&Request::SetFullscreen {
            window: self.win.id(),
            on: !self.win.states().has(WindowStates::FULLSCREEN),
        })
    }

    /// Like poll, but let games with menus handle Escape themselves.
    pub fn poll_with_escape(&mut self) -> Result<Option<Event>> {
        let Some(e) = self.conn.poll()? else {
            return Ok(None);
        };
        self.win.handle(&e);
        match e {
            Event::FocusIn { .. } => {
                self.focused = true;
                self.redraw();
            }
            Event::FocusOut { .. } => self.focused = false,
            Event::Key {
                key: Key::F(11),
                state: KeyState::Pressed,
                ..
            } => {
                self.toggle_fullscreen()?;
            }
            _ => {}
        }
        Ok(Some(e))
    }

    /// Refresh a static scene or resume without accumulating paused time.
    pub fn redraw(&mut self) {
        self.dirty = true;
        self.last = Instant::now();
        self.next = self.last;
    }

    /// Sleep until input, frame completion or deadline when no drawing is due.
    /// Draw directly into the window buffer. Returns true only on presentation.
    pub fn frame(&mut self, animate: bool, draw: impl FnOnce(&mut Canvas, f32)) -> Result<bool> {
        self.dirty |= self.win.apply_configure(&mut self.conn)?.is_some();
        if !self.focused || !self.win.visible() || !self.win.can_draw() || !(animate || self.dirty)
        {
            self.conn.wait(None, &mut [])?;
            return Ok(false);
        }
        let now = Instant::now();
        if !self.dirty && now < self.next {
            self.conn.wait(Some(self.next), &mut [])?;
            return Ok(false);
        }
        let dt = (now - self.last).as_secs_f32().min(0.075);
        self.last = now;
        self.next = now + self.interval;
        self.dirty = false;
        let mut canvas = self.win.canvas().ok_or(Error::INVALID)?;
        let bounds = canvas.bounds();
        draw(&mut canvas, dt);
        self.win
            .commit(&mut self.conn, &Region::from_rect(bounds))?;
        Ok(true)
    }
}
