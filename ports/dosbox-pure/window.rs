//! Guest compositor frontend. The UI owns the window and consumes the newest frame.
use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};
use yarixos_app::{Connection, Event, WindowOptions};
use yarixos_gfx::{Color, Filter, Rect, Region, View};
use yarixos_proto::{Button, Key, KeyState};
use yarixos_rt::{Result, channel::Channel, handle::wait_item, abi::signals, sync::Mutex, thread};
use yarixos_ui::Icon;

#[derive(Default)]
struct Frame {
    pixels: Vec<u32>,
    width: usize,
    height: usize,
    pending: bool,
}
#[derive(Clone, Copy)]
#[repr(C)]
struct Input {
    kind: u32,
    code: i32,
    value: i32,
}

struct Session {
    frame: Mutex<Frame>,
    inputs: Mutex<VecDeque<Input>>,
    wake: Channel,
    closed: AtomicBool,
}

static SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);

fn keycode(key: Key) -> Option<i32> {
    Some(match key {
        Key::Char(c) if c.is_ascii() => c.to_ascii_lowercase() as i32,
        Key::Enter => 13,
        Key::Escape => 27,
        Key::Tab => 9,
        Key::Backspace => 8,
        Key::Delete => 127,
        Key::Up => 273,
        Key::Down => 274,
        Key::Right => 275,
        Key::Left => 276,
        Key::Insert => 277,
        Key::Home => 278,
        Key::End => 279,
        Key::PageUp => 280,
        Key::PageDown => 281,
        Key::F(n @ 1..=15) => 281 + n as i32,
        Key::CapsLock => 301,
        Key::Shift => 304,
        Key::Ctrl => 306,
        Key::AltGr => 307,
        Key::Alt => 308,
        Key::Logo => 311,
        Key::Menu => 319,
        Key::Pause => 19,
        _ => return None,
    })
}

impl Session {
    fn input(&self, kind: u32, code: i32, value: i32) {
        let mut inputs = self.inputs.lock();
        if inputs.len() >= 512 {
            inputs.clear();
            inputs.push_back(Input {
                kind: 3,
                code: 0,
                value: 0,
            });
        }
        inputs.push_back(Input { kind, code, value });
    }
    fn run(&self, frames: Channel, ready: Channel) -> Result<()> {
        let mut conn = Connection::connect("DOSBox Pure", Some(Icon::Terminal))?;
        let mut win = conn.create_window(&WindowOptions::new("DOSBox Pure", 1024, 640).centered())?;
        ready.write(&[1], &mut Vec::new())?;
        let mut dirty = true;
        let mut pointer = None;
        let mut message = Vec::new();
        let mut handles = Vec::new();
        loop {
            while let Some(event) = conn.poll()? {
                win.handle(&event);
                match event {
                    Event::CloseRequested { .. } => return Ok(()),
                    Event::FocusOut { .. } => {
                        self.input(3, 0, 0);
                        pointer = None;
                    }
                    Event::PointerLeave { .. } => pointer = None,
                    Event::PointerEnter { x, y, .. } => pointer = Some((x, y)),
                    Event::PointerMotion { x, y, .. } => {
                        if let Some((px, py)) = pointer {
                            self.input(1, x - px, y - py);
                        }
                        pointer = Some((x, y));
                    }
                    Event::PointerButton {
                        button, pressed, ..
                    } => {
                        let id = match button {
                            Button::Left => 2,
                            Button::Right => 3,
                            Button::Middle => 6,
                            _ => continue,
                        };
                        self.input(2, id, pressed as i32);
                    }
                    Event::Key { key, state, .. } if state != KeyState::Repeat => {
                        if let Some(code) = keycode(key) {
                            self.input(0, code, (state == KeyState::Pressed) as i32);
                        }
                    }
                    _ => {}
                }
            }
            while frames.read(&mut message, &mut handles).is_ok() {
                dirty = true;
            }
            if win.apply_configure(&mut conn)?.is_some() {
                dirty = true;
            }
            if dirty && win.visible() && win.can_draw() {
                let size = win.size();
                let bounds = Rect::new(0, 0, size.w, size.h);
                if let Some(mut canvas) = win.canvas() {
                    canvas.clear(Color::hex(0));
                    let mut frame = self.frame.lock();
                    if frame.width > 0 && frame.height > 0 {
                        let w = frame.width as i32;
                        let h = frame.height as i32;
                        if let Some(view) = View::new(&frame.pixels, w, h, frame.width) {
                            let dw = size
                                .w
                                .min((size.h as i64 * w as i64 / h as i64) as i32)
                                .max(1);
                            let dh = (dw as i64 * h as i64 / w as i64) as i32;
                            canvas.blit_scaled(
                                &view,
                                view.bounds(),
                                Rect::new((size.w - dw) / 2, (size.h - dh) / 2, dw, dh),
                                Filter::Nearest,
                            );
                        }
                    }
                    frame.pending = false;
                }
                win.commit(&mut conn, &Region::from_rect(bounds))?;
                dirty = false;
            }
            conn.wait(None, &mut [wait_item(&frames, signals::READABLE)])?;
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_dos_open() -> i32 {
    let result = (|| -> Result<()> {
        let (wake, frames) = Channel::create()?;
        let (ready, initialized) = Channel::create()?;
        let session = Arc::new(Session {
            frame: Mutex::new(Frame::default()),
            inputs: Mutex::new(VecDeque::new()),
            wake,
            closed: AtomicBool::new(false),
        });
        let ui = session.clone();
        thread::spawn(move || {
            let _ = ui.run(frames, ready);
            ui.closed.store(true, Ordering::Release);
        })?;
        initialized.recv(&mut Vec::new(), &mut Vec::new(), None)?;
        *SESSION.lock() = Some(session);
        Ok(())
    })();
    if result.is_ok() { 0 } else { -1 }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_dos_closed() -> bool {
    SESSION
        .lock()
        .as_ref()
        .is_none_or(|s| s.closed.load(Ordering::Acquire))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dos_input(out: *mut Input) -> bool {
    let Some(event) = SESSION
        .lock()
        .as_ref()
        .and_then(|s| s.inputs.lock().pop_front())
    else {
        return false;
    };
    // SAFETY: the C frontend passes a writable Input.
    unsafe {
        out.write(event);
    }
    true
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dos_frame(data: *const u32, w: u32, h: u32, pitch: usize) {
    if data.is_null()
        || w == 0
        || h == 0
        || w > 4096
        || h > 4096
        || pitch % 4 != 0
        || pitch / 4 < w as usize
        || pitch > 65536
    {
        return;
    }
    let session = SESSION.lock().clone();
    let Some(s) = session else {
        return;
    };
    let mut frame = s.frame.lock();
    frame.width = w as usize;
    frame.height = h as usize;
    frame.pixels.resize(w as usize * h as usize, 0);
    for (y, row) in frame.pixels.chunks_exact_mut(w as usize).enumerate() {
        // SAFETY: libretro guarantees h live rows with pitch bytes between starts throughout the callback.
        let src = unsafe { core::slice::from_raw_parts(data.add(y * (pitch / 4)), w as usize) };
        for (dst, px) in row.iter_mut().zip(src) {
            *dst = *px | 0xff000000;
        }
    }
    if !frame.pending {
        frame.pending = true;
        let _ = s.wake.write(&[1], &mut Vec::new());
    }
}
