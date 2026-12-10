use alloc::{format, vec::Vec};
use vibe_app::{Connection, Event, WindowOptions};
use vibe_gfx::{BlitMode, Point, Rect, Region, View};
use vibe_rt::{Error, Result, abi::signals, fs, handle::wait_item, process::{self, Command}, session::Session};

/// Clock and other single-window Qt raster clients send complete RGB32 frames.
const MAGIC: &[u8] = b"YQR1";
const MAX_DIM: usize = 2048;
const BUDGET: usize = 32 * 1024;

pub fn run<'a>(path: &str, args: impl Iterator<Item = &'a str>) -> Result<i32> {
    let dir = fs::path::parent(path).ok_or(Error::INVALID)?;
    let title = path.rsplit('/').next().ok_or(Error::INVALID)?;
    let mut conn = Connection::connect(title, None)?;
    let cmd = Command::new("/linux/bin/busybox").linux().arg("env")
        .arg(&format!("LD_LIBRARY_PATH={dir}/lib:/linux/lib"))
        .arg(&format!("QT_QPA_PLATFORM_PLUGIN_PATH={dir}/platforms"))
        .arg("XDG_RUNTIME_DIR=/data/home/.qt-runtime")
        .arg("QT_QPA_PLATFORM=yarix").arg(path).args(args);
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
    let mut window: Option<vibe_app::Window> = None;
    let mut bytes = Vec::new();
    let mut pixels = Vec::new();
    let mut size = (0, 0);
    let mut dirty = false;
    let mut first = true;
    loop {
        child.read_output(BUDGET, |part| bytes.extend_from_slice(part));
        let mut consumed = 0;
        while bytes.len() - consumed >= 12 {
            let header = &bytes[consumed..consumed + 12];
            if &header[..4] != MAGIC { return Err(Error::INVALID); }
            let w = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
            let h = u32::from_le_bytes(header[8..].try_into().unwrap()) as usize;
            if !(1..=MAX_DIM).contains(&w) || !(1..=MAX_DIM).contains(&h) { return Err(Error::INVALID); }
            let start = consumed + 12;
            let end = start + 4 * w * h;
            if end > bytes.len() { break; }
            pixels.clear();
            pixels.extend(bytes[start..end].chunks_exact(4).map(|p| u32::from_le_bytes(p.try_into().unwrap())));
            size = (w as i32, h as i32);
            if window.is_none() {
                window = Some(conn.create_window(&WindowOptions::new(title, w as u32, h as u32).fixed())?);
            }
            consumed = end;
            dirty = true;
        }
        bytes.drain(..consumed);
        while let Some(ev) = conn.poll()? {
            if let Some(win) = window.as_mut() { win.handle(&ev); }
            if matches!(ev, Event::CloseRequested { .. }) { return Ok(0); }
        }
        if let Some(win) = window.as_mut() {
            if win.apply_configure(conn)?.is_some() { dirty = true; }
            if dirty && win.visible() && win.can_draw() {
                let image = View::new(&pixels, size.0, size.1, size.0 as usize).ok_or(Error::INVALID)?;
                let rect = Rect::new(0, 0, size.0, size.1);
                win.canvas().ok_or(Error::INVALID)?.blit(&image, rect, Point::ZERO, BlitMode::Copy);
                win.commit(conn, &Region::from_rect(rect))?;
                if first {
                    vibe_rt::println!("linuxrun: {title}: presented {}x{} Qt frame", size.0, size.1);
                    first = false;
                }
                dirty = false;
            }
        }
        if let Some(code) = child.try_status() { return Ok(code as i32); }
        if child.output_closed() { return Err(Error::PEER_CLOSED); }
        conn.wait(None, &mut [wait_item(child.output(), signals::READABLE | signals::PEER_CLOSED),
            wait_item(child.process(), signals::TERMINATED)])?;
    }
}
