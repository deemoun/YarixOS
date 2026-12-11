//! Thread-confined opaque windows for C and C++ raster toolkits.
use alloc::boxed::Box;
use core::ffi::{CStr, c_char};
use vibe_app::{Connection, Event, Window, WindowOptions};
use vibe_gfx::{BlitMode, Point, Region, View};
use vibe_proto::Key;

struct Surface {
    connection: Connection,
    window: Window,
}
#[repr(C)]
#[derive(Default)]
struct Input {
    kind: u32,
    x: i32,
    y: i32,
    a: i32,
    b: i32,
    mods: u32,
    text: u32,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_window_open(
    title: *const c_char,
    width: u32,
    height: u32,
) -> *mut Surface {
    if title.is_null() || !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller supplies a live NUL-terminated title.
    let Ok(title) = unsafe { CStr::from_ptr(title) }.to_str() else {
        return core::ptr::null_mut();
    };
    let Ok(mut connection) = Connection::connect(title, None) else {
        return core::ptr::null_mut();
    };
    let Ok(window) = connection.create_window(&WindowOptions::new(title, width, height)) else {
        return core::ptr::null_mut();
    };
    Box::into_raw(Box::new(Surface { connection, window }))
}
#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_window_close(surface: *mut Surface) {
    if !surface.is_null() {
        // SAFETY: ownership of the live pointer returned by open transfers back exactly once.
        let Surface {
            mut connection,
            window,
        } = *unsafe { Box::from_raw(surface) };
        let _ = window.destroy(&mut connection);
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_window_set_fullscreen(surface: Option<&mut Surface>, on: i32) -> i32 {
    let Some(s) = surface else { return -1 };
    let request = vibe_proto::Request::SetFullscreen {
        window: s.window.id(),
        on: on != 0,
    };
    if s.connection.send(&request).is_ok() {
        0
    } else {
        -1
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_window_watch_theme(surface: Option<&mut Surface>) -> i32 {
    let Some(s) = surface else { return -1 };
    match s.connection.send(&vibe_proto::Request::GetAppearanceSettings) {
        Ok(_) => 0,
        Err(_) => -1,
    }
}

fn key_code(key: Key) -> i32 {
    let special = match key {
        Key::Char(c) => return c as i32,
        Key::Escape => 0,
        Key::Tab => 1,
        Key::Backspace => 3,
        Key::Enter => 4,
        Key::Insert => 6,
        Key::Delete => 7,
        Key::Pause => 8,
        Key::PrintScreen => 9,
        Key::Home => 0x10,
        Key::End => 0x11,
        Key::Left => 0x12,
        Key::Up => 0x13,
        Key::Right => 0x14,
        Key::Down => 0x15,
        Key::PageUp => 0x16,
        Key::PageDown => 0x17,
        Key::Shift => 0x20,
        Key::Ctrl => 0x21,
        Key::Logo => 0x22,
        Key::Alt => 0x23,
        Key::CapsLock => 0x24,
        Key::F(n) => 0x2f + n as i32,
        Key::Menu => 0x55,
        Key::VolumeDown => 0x70,
        Key::Mute => 0x71,
        Key::VolumeUp => 0x72,
        Key::AltGr => 0x1103,
        Key::Unknown(_) => 0xffffff,
    };
    0x01000000 | special
}

impl Surface {
    fn next(&mut self, wait: bool) -> vibe_rt::Result<Option<Input>> {
        loop {
            let mut e = Input::default();
            if let Some(size) = self.window.apply_configure(&mut self.connection)? {
                e.kind = 1;
                e.x = size.w;
                e.y = size.h;
                e.a = self
                    .window
                    .states()
                    .has(vibe_proto::WindowStates::FULLSCREEN) as i32;
                return Ok(Some(e));
            }
            let Some(event) = self.connection.poll()? else {
                if !wait {
                    return Ok(None);
                }
                self.connection.wait(None, &mut [])?;
                continue;
            };
            self.window.handle(&event);
            e.kind = match event {
                Event::FrameDone { .. } => 2,
                Event::CloseRequested { .. } => 3,
                Event::FocusIn { .. } => {
                    e.a = 1;
                    4
                }
                Event::FocusOut { .. } => 4,
                Event::PointerEnter { x, y, .. } | Event::PointerMotion { x, y, .. } => {
                    e.x = x;
                    e.y = y;
                    5
                }
                Event::PointerButton {
                    x,
                    y,
                    button,
                    pressed,
                    mods,
                    ..
                } => {
                    e.x = x;
                    e.y = y;
                    e.a = button as i32;
                    e.b = pressed as i32;
                    e.mods = mods.0.into();
                    6
                }
                Event::Scroll { x, y, dx, dy, .. } => {
                    e.x = x;
                    e.y = y;
                    e.a = dx;
                    e.b = dy;
                    7
                }
                Event::Key {
                    key,
                    state,
                    mods,
                    text,
                    ..
                } => {
                    e.a = key_code(key);
                    e.b = state as i32;
                    e.mods = mods.0.into();
                    e.text = text.map_or(0, u32::from);
                    8
                }
                Event::PointerLeave { .. } => 9,
                Event::FullSettings { settings } => {
                    e.a = if settings.classic { 2 } else { settings.dark as i32 };
                    10
                }
                _ => continue,
            };
            return Ok(Some(e));
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_window_event(
    surface: Option<&mut Surface>,
    out: Option<&mut Input>,
    wait: i32,
) -> i32 {
    let (Some(surface), Some(out)) = (surface, out) else {
        return -1;
    };
    match surface.next(wait != 0) {
        Ok(Some(event)) => {
            *out = event;
            1
        }
        Ok(None) => 0,
        Err(_) => -1,
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_window_present(
    surface: Option<&mut Surface>,
    pixels: *const u32,
    width: u32,
    height: u32,
    stride: u32,
) -> i32 {
    let Some(surface) = surface else { return -1 };
    if pixels.is_null()
        || width == 0
        || height == 0
        || stride < width
        || width > 8192
        || height > 8192
    {
        return -1;
    }
    let size = surface.window.size();
    if size.w != width as i32 || size.h != height as i32 || !surface.window.can_draw() {
        return 0;
    }
    // SAFETY: caller provides height full rows of aligned pixels, each stride pixels wide.
    let data = unsafe { core::slice::from_raw_parts(pixels, stride as usize * height as usize) };
    let Some(view) = View::new(data, size.w, size.h, stride as usize) else {
        return -1;
    };
    let Some(mut canvas) = surface.window.canvas() else {
        return 0;
    };
    canvas.blit(&view, view.bounds(), Point::ZERO, BlitMode::Copy);
    match surface
        .window
        .commit(&mut surface.connection, &Region::from_rect(view.bounds()))
    {
        Ok(()) => 1,
        Err(_) => -1,
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_window_event_fd(surface: *const Surface) -> i32 {
    use vibe_rt::handle::AsHandle;
    super::finish((|| {
        // SAFETY: caller retains the live window on its owning thread during this call.
        let surface = unsafe { surface.as_ref() }.ok_or(22)?;
        let handle = surface
            .connection
            .as_handle()
            .duplicate(vibe_abi::rights::SAME)
            .map_err(super::errno)?;
        let file = super::description(handle, true, false)?;
        let mut table = super::TABLE.lock();
        let fd = super::vacant(&*table)?;
        table[fd] = Some(super::Slot {
            file,
            cloexec: true,
        });
        Ok(fd as i64)
    })()) as i32
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_screen_size(width: *mut i32, height: *mut i32) -> i32 {
    if width.is_null() || height.is_null() {
        return -1;
    }
    let Ok(conn) = Connection::connect("Qt", None) else {
        return -1;
    };
    // SAFETY: caller provides two writable integer outputs for this call.
    unsafe {
        width.write(conn.screen.w);
        height.write(conn.screen.h);
    }
    0
}
