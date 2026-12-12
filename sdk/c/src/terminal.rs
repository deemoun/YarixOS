//! Event-driven polling and the native terminal's byte-at-a-time modes.
use super::*;
use alloc::vec;
use yarixos_abi::{WaitItem, signals};
use yarixos_rt::{
    handle::{AsHandle, object_info, wait_many},
    time::{Duration, Instant},
    tty::{Control, Notice, WinSize},
};

const IN: i16 = 1;
const PRI: i16 = 2;
const OUT: i16 = 4;
const ERR: i16 = 8;
const HUP: i16 = 16;
const NVAL: i16 = 32;
#[repr(C)]
#[derive(Clone, Copy)]
struct Modes {
    input: u32,
    output: u32,
    control: u32,
    local: u32,
    cc: [u8; 2],
}
const RAW: Modes = Modes {
    input: 0,
    output: 0,
    control: 0,
    local: 0,
    cc: [1, 0],
};
struct Terminal {
    control: Option<Control>,
    size: Option<WinSize>,
    resized: bool,
    key: bool,
    modes: Modes,
}
static TTY: Mutex<Terminal> = Mutex::new(Terminal {
    control: None,
    size: None,
    resized: false,
    key: false,
    modes: Modes { local: 1, ..RAW },
});
pub(super) fn init() {
    TTY.lock().control = Control::from_startup();
}
impl Terminal {
    fn drain(&mut self) -> Result<()> {
        while let Some(ctl) = &mut self.control {
            match ctl.try_recv() {
                Ok(Some(Notice::WinSize(w))) => {
                    self.size = Some(w);
                    self.resized = true;
                }
                Ok(Some(Notice::Interrupt)) => self.key = true,
                Ok(Some(Notice::CatchInterrupt(_))) => (),
                Ok(None) => break,
                Err(Error::PEER_CLOSED) => {
                    self.control = None;
                    break;
                }
                Err(e) => return Err(errno(e)),
            }
        }
        Ok(())
    }
}
fn marked(d: &Fd) -> Result<bool> {
    object_info::<u32>(d.raw, yarixos_abi::info::IS_TERMINAL)
        .map(|n| n != 0)
        .map_err(errno)
}
fn check(fd: i32) -> Result<()> {
    if marked(&get(fd)?)? { Ok(()) } else { Err(25) }
}
#[unsafe(no_mangle)]
extern "C" fn isatty(fd: i32) -> i32 {
    finish(check(fd).map(|()| 1)).max(0) as i32
}
#[unsafe(no_mangle)]
extern "C" fn tcgetattr(fd: i32, out: *mut Modes) -> i32 {
    finish((|| {
        check(fd)?;
        if out.is_null() {
            return Err(14);
        }
        // SAFETY: C caller provides writable termios storage.
        unsafe { out.write(TTY.lock().modes) };
        Ok(0)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn cfmakeraw(out: *mut Modes) {
    if !out.is_null() {
        // SAFETY: caller provides a writable termios.
        unsafe { out.write(RAW) };
    }
}
#[unsafe(no_mangle)]
extern "C" fn tcsetattr(fd: i32, action: i32, m: *const Modes) -> i32 {
    finish((|| {
        check(fd)?;
        if m.is_null() {
            return Err(14);
        }
        // SAFETY: caller provides an initialized termios.
        let m = unsafe { m.read() };
        if action != 0
            || m.input | m.output | m.control != 0
            || m.local & !1 != 0
            || m.cc[0] > 1
            || m.cc[1] != 0
        {
            return Err(95);
        }
        let mut t = TTY.lock();
        if (m.local ^ t.modes.local) & 1 != 0 {
            t.control
                .as_ref()
                .ok_or(95)?
                .send(Notice::CatchInterrupt(m.local & 1 == 0))
                .map_err(errno)?;
        }
        t.modes = m;
        Ok(0)
    })()) as i32
}
#[repr(C)]
struct Size {
    rows: u16,
    cols: u16,
    x: u16,
    y: u16,
}
#[unsafe(no_mangle)]
extern "C" fn yarix_winsize(fd: i32, out: *mut Size) -> i32 {
    finish((|| {
        check(fd)?;
        if out.is_null() {
            return Err(14);
        }
        let mut t = TTY.lock();
        t.drain()?;
        let w = t.size.ok_or(11)?;
        t.resized = false;
        // SAFETY: caller supplies writable winsize storage.
        unsafe {
            out.write(Size {
                rows: w.rows,
                cols: w.cols,
                x: w.width_px,
                y: w.height_px,
            })
        };
        Ok(0)
    })()) as i32
}
pub(super) fn read(d: &Fd, out: &mut [u8]) -> Result<usize> {
    if !marked(d)? {
        if d.status.load(core::sync::atomic::Ordering::Relaxed) & 2048 != 0 {
            return sys::file_read(d.raw, out).map_err(errno);
        }
        if d.kind != obj::CHANNEL {
            return d.stream.lock().read(out).map_err(errno);
        }
        loop {
            match sys::file_read(d.raw, out) {
                Err(Error::SHOULD_WAIT) => {
                    wait_many(&mut [item(d.raw, Control::SIGNALS)], None).map_err(errno)?;
                }
                result => return result.map_err(errno),
            }
        }
    }
    loop {
        let mut t = TTY.lock();
        t.drain()?;
        if t.key {
            t.key = false;
            out[0] = 3;
            return Ok(1);
        }
        match sys::file_read(d.raw, out) {
            Err(Error::SHOULD_WAIT) => (),
            result => return result.map_err(errno),
        }
        if d.status.load(core::sync::atomic::Ordering::Relaxed) & 2048 != 0 { return Err(11); }
        if t.modes.cc[0] == 0 {
            return Ok(0);
        }
        let ctl = t
            .control
            .as_ref()
            .map(|c| c.as_handle().duplicate(yarixos_abi::rights::SAME))
            .transpose()
            .map_err(errno)?;
        drop(t);
        let mut waits = vec![item(d.raw, Control::SIGNALS)];
        if let Some(h) = &ctl {
            waits.push(item(h.raw(), Control::SIGNALS));
        }
        wait_many(&mut waits, None).map_err(errno)?;
    }
}
fn item(handle: u32, signals: u32) -> WaitItem {
    WaitItem {
        handle,
        signals,
        ..Default::default()
    }
}
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}
#[unsafe(no_mangle)]
extern "C" fn poll(fds: *mut PollFd, n: usize, timeout: i32) -> i32 {
    finish((|| {
        if n > limits::WAIT_MANY_MAX {
            return Err(22);
        }
        if n > 0 && fds.is_null() {
            return Err(14);
        }
        // SAFETY: caller supplies n initialized pollfd entries for the duration of poll.
        let entries = if n == 0 {
            &mut [][..]
        } else {
            unsafe { core::slice::from_raw_parts_mut(fds, n) }
        };
        let desc: Vec<_> = entries.iter().map(|e| get(e.fd).ok()).collect();
        let deadline =
            (timeout >= 0).then(|| Instant::after(Duration::from_millis(timeout as u64)));
        loop {
            let mut t = TTY.lock();
            t.drain()?;
            let mut waits = Vec::new();
            let mut control_needed = false;
            let mut ready = 0;
            for (e, d) in entries.iter_mut().zip(&desc) {
                e.revents = 0;
                if e.fd < 0 {
                    continue;
                }
                let Some(d) = d else {
                    e.revents = NVAL;
                    ready += 1;
                    continue;
                };
                if d.kind == obj::FILE {
                    e.revents = e.events & (IN | OUT);
                } else if d.kind == obj::PROCESS {
                    if e.events & IN != 0 {
                        let mut query = [item(d.raw, signals::TERMINATED)];
                        match wait_many(&mut query, Some(Instant::from_nanos(0))) {
                            Ok(_) => e.revents = IN,
                            Err(Error::TIMED_OUT) => waits.push(item(d.raw, signals::TERMINATED)),
                            Err(error) => return Err(errno(error)),
                        }
                    }
                } else {
                    let tty = marked(d)?;
                    let mut mask = signals::PEER_CLOSED;
                    if d.readable && e.events & IN != 0 {
                        mask |= signals::READABLE;
                    }
                    if d.writable && e.events & OUT != 0 {
                        mask |= signals::WRITABLE;
                    }
                    let mut query = [item(d.raw, mask)];
                    match wait_many(&mut query, Some(Instant::from_nanos(0))) {
                        Ok(_) | Err(Error::TIMED_OUT) => (),
                        Err(e) => return Err(errno(e)),
                    }
                    let observed = query[0].observed;
                    if mask & signals::READABLE != 0
                        && (observed & signals::READABLE != 0 || tty && t.key)
                    {
                        e.revents |= IN;
                    }
                    if mask & signals::WRITABLE != 0 && observed & signals::WRITABLE != 0 {
                        e.revents |= OUT;
                    }
                    if observed & signals::PEER_CLOSED != 0 {
                        e.revents |= if d.writable { ERR } else { HUP };
                    }
                    if tty && e.events & PRI != 0 && t.resized {
                        e.revents |= PRI;
                    }
                    control_needed |=
                        tty && (e.events & PRI != 0 || d.readable && e.events & IN != 0);
                    waits.push(item(d.raw, mask));
                }
                if e.revents != 0 {
                    ready += 1;
                }
            }
            if ready > 0 {
                return Ok(ready);
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(0);
            }
            let ctl = if control_needed {
                t.control
                    .as_ref()
                    .map(|c| c.as_handle().duplicate(yarixos_abi::rights::SAME))
                    .transpose()
                    .map_err(errno)?
            } else {
                None
            };
            drop(t);
            if let Some(h) = &ctl {
                waits.push(item(h.raw(), Control::SIGNALS));
            }
            if waits.len() > limits::WAIT_MANY_MAX {
                return Err(22);
            }
            match wait_many(&mut waits, deadline) {
                Ok(_) => (),
                Err(Error::TIMED_OUT) => return Ok(0),
                Err(e) => return Err(errno(e)),
            }
        }
    })()) as i32
}
