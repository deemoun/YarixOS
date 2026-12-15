use alloc::{format, vec::Vec};
use yarixos_app::{Connection, Event, WindowOptions};
use yarixos_gfx::{BlitMode, Point, Rect, Region, View};
use yarixos_proto::{Button, Key, KeyState, MAX_CLIPBOARD, Request};
use yarixos_rt::{
    Error, Result,
    abi::signals,
    fs,
    handle::wait_item,
    process::{self, Command},
    session::Session,
};

/// Clock and other single-window Qt raster clients send complete RGB32 frames.
const MAGIC: &[u8] = b"YQR2";
const MAX_DIM: usize = 2048;
const BUDGET: usize = 32 * 1024;

pub fn run<'a>(path: &str, args: impl Iterator<Item = &'a str>) -> Result<i32> {
    let dir = fs::path::parent(path).ok_or(Error::INVALID)?;
    let title = path.rsplit('/').next().ok_or(Error::INVALID)?;
    let mut conn = Connection::connect(title, None)?;
    let cmd = Command::new("/linux/bin/busybox")
        .linux()
        .arg("env")
        .arg(&format!("LD_LIBRARY_PATH={dir}/lib:/linux/lib"))
        .arg(&format!("QT_QPA_PLATFORM_PLUGIN_PATH={dir}/platforms"))
        .arg("XDG_RUNTIME_DIR=/data/home/.qt-runtime")
        .arg("QT_QPA_FONTDIR=/fonts")
        .arg("QT_QPA_PLATFORM=yarix")
        .arg(path)
        .args(args);
    let stderr = process::take_stderr().or_else(|| process::take_startup_handle(1));
    let mut child = Session::spawn_with(cmd, None, stderr.into_iter().collect())?;
    let result = display(&mut conn, &mut child, title);
    if child.try_status().is_none() {
        child.process().kill()?;
        child.wait()?;
    }
    result
}

fn display(conn: &mut Connection, child: &mut Session, title: &str) -> Result<i32> {
    let mut window: Option<yarixos_app::Window> = None;
    let mut bytes = Vec::new();
    let mut pixels = Vec::new();
    let mut size = (0, 0);
    let mut dirty = false;
    let mut first = true;
    let mut focused = false;
    let mut interactive = false;
    loop {
        child.read_output(BUDGET, |part| bytes.extend_from_slice(part));
        let mut consumed = 0;
        while bytes.len() - consumed >= 12 {
            let header = &bytes[consumed..consumed + 12];
            if &header[..4] == b"YQC1" {
                let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
                let kind = u32::from_le_bytes(header[8..12].try_into().unwrap());
                if len > (if kind == 2 { 4096 } else { MAX_CLIPBOARD }) {
                    return Err(Error::INVALID);
                }
                let end = consumed + 12 + len;
                if end > bytes.len() {
                    break;
                }
                let text =
                    core::str::from_utf8(&bytes[consumed + 12..end]).map_err(|_| Error::INVALID)?;
                let request = match kind {
                    0 => Request::SetClipboard { text: text.into() },
                    1 => Request::SetFileClipboard {
                        paths: text.into(),
                        cut: false,
                    },
                    2 => Request::DropFile { path: text.into() },
                    _ => return Err(Error::INVALID),
                };
                conn.send(&request)?;
                consumed = end;
                continue;
            }
            interactive = &header[..4] == MAGIC;
            if !interactive && &header[..4] != b"YQR1" {
                return Err(Error::INVALID);
            }
            let w = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
            let h = u32::from_le_bytes(header[8..].try_into().unwrap()) as usize;
            if !(1..=MAX_DIM).contains(&w) || !(1..=MAX_DIM).contains(&h) {
                return Err(Error::INVALID);
            }
            let start = consumed + 12;
            let end = start + 4 * w * h;
            if end > bytes.len() {
                break;
            }
            pixels.clear();
            pixels.extend(
                bytes[start..end]
                    .chunks_exact(4)
                    .map(|p| u32::from_le_bytes(p.try_into().unwrap())),
            );
            size = (w as i32, h as i32);
            if window.is_none() {
                window = Some(
                    conn.create_window(&WindowOptions::new(title, w as u32, h as u32).fixed())?,
                );
            }
            consumed = end;
            dirty = true;
        }
        bytes.drain(..consumed);
        while let Some(ev) = conn.poll()? {
            if let Some(win) = window.as_mut() {
                win.handle(&ev);
            }
            match ev {
                Event::CloseRequested { .. } if !interactive => return Ok(0),
                _ if !interactive => continue,
                Event::CloseRequested { .. } => input(child, [6, 0, 0, 0, 0], &[])?,
                Event::Scroll { x, y, dx, dy, .. } => {
                    input(child, [7, x as u32, y as u32, dx as u32, dy as u32], &[])?
                }

                Event::FileDropped { path, .. } => {
                    input(child, [4, path.len() as u32, 0, 0, 0], path.as_bytes())?
                }
                Event::FocusOut { .. } => focused = false,
                Event::FocusIn { .. } => {
                    focused = true;
                    conn.send(&Request::WatchFileClipboard)?;
                }
                Event::FileClipboard { paths, .. } if focused && !paths.is_empty() => {
                    input(child, [5, paths.len() as u32, 0, 0, 0], paths.as_bytes())?
                }
                // A text copy or a completed cut invalidates the previous Qt URL list.
                Event::FileClipboard { .. } if focused => conn.send(&Request::GetClipboard)?,
                Event::Clipboard { text } if focused => {
                    input(child, [3, text.len() as u32, 0, 0, 0], text.as_bytes())?
                }
                Event::Key {
                    key,
                    mods,
                    state,
                    text,
                    ..
                } => {
                    let code = match key {
                        Key::Char(c) => c.to_ascii_uppercase() as u32,
                        Key::Escape => 0x1000000,
                        Key::Tab => 0x1000001,
                        Key::Backspace => 0x1000003,
                        Key::Enter => 0x1000004,
                        Key::Insert => 0x1000006,
                        Key::Delete => 0x1000007,
                        Key::Home => 0x1000010,
                        Key::End => 0x1000011,
                        Key::Left => 0x1000012,
                        Key::Up => 0x1000013,
                        Key::Right => 0x1000014,
                        Key::Down => 0x1000015,
                        Key::PageUp => 0x1000016,
                        Key::PageDown => 0x1000017,
                        Key::F(n) => 0x100002f + n as u32,
                        _ => continue,
                    };
                    let action = match state {
                        KeyState::Pressed => 1,
                        KeyState::Released => 0,
                        KeyState::Repeat => 2,
                    };
                    input(
                        child,
                        [1, code, text.map_or(0, |c| c as u32), action, mods.0 as u32],
                        &[],
                    )?;
                }
                Event::PointerMotion { x, y, .. } => {
                    input(child, [2, x as u32, y as u32, 0, 0], &[])?
                }
                Event::PointerButton {
                    x,
                    y,
                    button,
                    pressed,
                    mods,
                    ..
                } => {
                    let bit = match button {
                        Button::Left => 1,
                        Button::Right => 2,
                        Button::Middle => 4,
                        _ => continue,
                    };
                    input(
                        child,
                        [
                            2,
                            x as u32,
                            y as u32,
                            bit | ((pressed as u32) << 3),
                            mods.0 as u32,
                        ],
                        &[],
                    )?;
                }
                _ => {}
            }
        }
        if let Some(win) = window.as_mut() {
            if win.apply_configure(conn)?.is_some() {
                dirty = true;
            }
            if dirty && win.visible() && win.can_draw() {
                let image =
                    View::new(&pixels, size.0, size.1, size.0 as usize).ok_or(Error::INVALID)?;
                let rect = Rect::new(0, 0, size.0, size.1);
                win.canvas()
                    .ok_or(Error::INVALID)?
                    .blit(&image, rect, Point::ZERO, BlitMode::Copy);
                win.commit(conn, &Region::from_rect(rect))?;
                if first {
                    yarixos_rt::println!(
                        "linuxrun: {title}: presented {}x{} Qt frame",
                        size.0,
                        size.1
                    );
                    first = false;
                }
                dirty = false;
            }
        }
        if let Some(code) = child.try_status() {
            return Ok(code as i32);
        }
        if child.output_closed() {
            // Linux closes stdout during exit before the process signals termination.
            // A client that closes only its display stream must not hang the launcher.
            use yarixos_rt::time::{Duration, Instant};
            let mut item = [wait_item(child.process(), signals::TERMINATED)];
            yarixos_rt::handle::wait_many(&mut item, Some(Instant::now() + Duration::from_secs(2)))?;
            return child.wait().map(|status| status as i32);
        }
        child.flush();
        let mut waits = alloc::vec![
            wait_item(child.output(), signals::READABLE | signals::PEER_CLOSED),
            wait_item(child.process(), signals::TERMINATED)
        ];
        if child.input_blocked() {
            if let Some(channel) = child.input() {
                waits.push(wait_item(channel, signals::WRITABLE | signals::PEER_CLOSED));
            }
        }
        conn.wait(None, &mut waits)?;
    }
}

fn input(child: &mut Session, words: [u32; 5], payload: &[u8]) -> Result<()> {
    let mut packet = Vec::with_capacity(20 + payload.len());
    for word in words {
        packet.extend_from_slice(&word.to_le_bytes());
    }
    packet.extend_from_slice(payload);
    if child.send(&packet) != packet.len() {
        return Err(Error::SHOULD_WAIT);
    }
    Ok(())
}
