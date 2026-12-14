//! Event-driven polling and the native terminal's byte-at-a-time modes.
use super::*;
use alloc::{vec, boxed::Box};
use yarixos_abi::identity as id;

pub(super) struct Pty {
    pub master: bool,
    mux: Option<Box<Multiplexer>>,
    // Keep the canonical slave reachable while a restricted alias is open.
    origin: Option<Fd>,
    input: Mutex<(Vec<u8>, bool)>,
}
impl Pty {
    pub fn new(master: bool) -> Box<Self> {
        Box::new(Self { master, mux: None, origin: None, input: Mutex::new((Vec::new(), false)) })
    }
}

// A master capability owns its unopened slave. The first successful
// open transfers that reference, so closing the slave still produces EOF.
struct Multiplexer {
    number: u32,
    unlocked: core::sync::atomic::AtomicBool,
    slave: Mutex<Option<Fd>>,
    weak: alloc::sync::Weak<Description>,
}
static NEXT_PTY: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);

fn endpoint(ch: yarixos_rt::channel::Channel, master: bool) -> Result<Slot> {
    let mut file = description(ch.into_handle(), true, true)?;
    Arc::get_mut(&mut file).ok_or(5)?.pty = Some(Pty::new(master));
    Ok(Slot::new(file))
}

pub(super) fn device(path: &str, flags: i32, slots: &[Option<Slot>]) -> Result<Slot> {
    use core::sync::atomic::Ordering;
    if flags & !(3 | 256 | 2048 | 0x80000) != 0 || flags & 3 == 3 { return Err(22); }
    let file = if path == "/dev/ptmx" {
        if flags & 3 != 2 { return Err(22); }
        let (a, b) = yarixos_rt::channel::Channel::terminal_pair().map_err(errno)?;
        let mut master = endpoint(a, true)?.file;
        let slave = endpoint(b, false)?.file;
        let pair = Box::new(Multiplexer {
            number: NEXT_PTY.fetch_add(1, Ordering::Relaxed),
            unlocked: false.into(),
            weak: Arc::downgrade(&slave),
            slave: Mutex::new(Some(slave)),
        });
        Arc::get_mut(&mut master).ok_or(5)?.pty.as_mut().ok_or(5)?.mux = Some(pair);
        control(&master, id::TTY_RESIZE, 24 | (80 << 16))?;
        master.status.store(2 | (flags & 2048), Ordering::Relaxed);
        master
    } else {
        let source = if path == "/dev/tty" {
            let sid = yarixos_rt::fs::raw::identity(id::GETSID, 0, 0).map_err(errno)?;
            slots.iter().flatten().map(|s| &s.file).find(|d| {
                d.pty.as_ref().is_some_and(|p| !p.master) && control(d, id::TTY_SESSION, 0) == Ok(sid)
            }).cloned().ok_or(6)?
        } else {
            let number = path.strip_prefix("/dev/pts/").ok_or(2)?.parse::<u32>().map_err(|_| 2)?;
            let mux = slots.iter().flatten().filter_map(|s| s.file.pty.as_ref()?.mux.as_ref())
                .find(|m| m.number == number).ok_or(2)?;
            if !mux.unlocked.load(Ordering::Acquire) { return Err(13); }
            mux.slave.lock().take().or_else(|| mux.weak.upgrade()).ok_or(2)?
        };
        let source = source.pty.as_ref().and_then(|p| p.origin.clone()).unwrap_or(source);
        if flags & 3 == 2 && flags & 2048 == 0 && source.status.load(Ordering::Relaxed) & 2048 == 0 {
            source
        } else {
            let handle = source.stream.lock().handle().duplicate(yarixos_abi::rights::SAME).map_err(errno)?;
            let mut fd = description(handle, flags & 3 != 1, flags & 3 != 0)?;
            let mut slave = Pty::new(false);
            slave.origin = Some(source);
            Arc::get_mut(&mut fd).ok_or(5)?.pty = Some(slave);
            fd.status.store(flags & (3 | 2048), Ordering::Relaxed);
            fd
        }
    };
    Ok(Slot { file, cloexec: flags & 0x80000 != 0 })
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pts(fd: i32, unlock: i32) -> i32 {
    finish((|| {
        let file = get(fd)?;
        let mux = file.pty.as_ref().and_then(|p| p.mux.as_ref()).ok_or(25)?;
        if unlock != 0 { mux.unlocked.store(true, core::sync::atomic::Ordering::Release); }
        Ok(mux.number as i64)
    })()) as i32
}

fn control(d: &Fd, op: u64, value: u64) -> Result<u64> {
    if d.pty.is_none() { return Err(25); }
    yarixos_rt::fs::raw::identity(op, d.raw as u64, value)
        .map_err(|e| if e == Error::ACCESS { 1 } else { errno(e) })
}

fn tty_op(fd: i32, op: u64, value: u64) -> i32 {
    finish((|| {
        let n = control(&get(fd)?, op, value)?;
        if n == 0 && matches!(op, id::TTY_SESSION | id::TTY_GROUP) { return Err(25); }
        Ok(n as i64)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn tcgetpgrp(fd: i32) -> i32 { tty_op(fd, id::TTY_GROUP, 0) }
#[unsafe(no_mangle)]
extern "C" fn tcgetsid(fd: i32) -> i32 { tty_op(fd, id::TTY_SESSION, 0) }
#[unsafe(no_mangle)]
extern "C" fn tcsetpgrp(fd: i32, pgid: i32) -> i32 {
    if pgid <= 0 { return finish(Err(22)) as i32; }
    tty_op(fd, id::TTY_FOREGROUND, pgid as u64)
}
#[unsafe(no_mangle)]
extern "C" fn yarix_claim_tty(fd: i32) -> i32 { tty_op(fd, id::TTY_CLAIM, 0) }
#[unsafe(no_mangle)]
extern "C" fn yarix_setsize(fd: i32, size: Option<&Size>) -> i32 {
    let Some(size) = size else { return finish(Err(14)) as i32; };
    let previous = get(fd).and_then(|d| control(&d, id::TTY_SIZE, 0)).ok();
    let bits = size.encode() as u64;
    let rc = tty_op(fd, id::TTY_RESIZE, bits);
    if rc == 0 && previous != Some(bits) {
        if let Ok(group) = get(fd).and_then(|d| control(&d, id::TTY_GROUP, 0))
            && group != 0 {
            let _ = super::paths::killpg(group as i32, 28);
        }
    }
    rc
}

pub(super) fn master_write(d: &Fd, input: &[u8]) -> Result<Option<usize>> {
    if !d.pty.as_ref().is_some_and(|p| p.master) || !input.iter().any(|b| matches!(b, 3 | 26)) ||
        control(d, id::TTY_MODES, 0)? & 1 == 0 { return Ok(None); }
    let group = control(d, id::TTY_GROUP, 0)? as i32;
    if group <= 0 { return Ok(None); }
    let mut start = 0;
    for (i, &key) in input.iter().enumerate() {
        if !matches!(key, 3 | 26) { continue; }
        if start < i { d.stream.lock().write(&input[start..i]).map_err(errno)?; }
        if super::paths::killpg(group, if key == 3 { 2 } else { 20 }) != 0 { return Err(3); }
        start = i + 1;
    }
    if start < input.len() { d.stream.lock().write(&input[start..]).map_err(errno)?; }
    Ok(Some(input.len()))
}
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
#[derive(Clone, Copy, PartialEq)]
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
        let modes = if get(fd)?.pty.is_some() { Modes { local: control(&get(fd)?, id::TTY_MODES, 0)? as u32, ..RAW } } else { TTY.lock().modes };
        // SAFETY: C caller provides writable termios storage.
        unsafe { out.write(modes) };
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
        if get(fd)?.pty.is_some() {
            if action != 0 || !valid_modes(&m) { return Err(95); }
            control(&get(fd)?, id::TTY_SET_MODES, m.local as u64)?;
            return Ok(0);
        }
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
#[derive(Clone, Copy)]
pub(super) struct Size {
    rows: u16,
    cols: u16,
    x: u16,
    y: u16,
}
impl Size {
    pub(super) fn encode(self) -> usize {
        self.rows as usize | ((self.cols as usize) << 16)
            | ((self.x as usize) << 32) | ((self.y as usize) << 48)
    }

    pub(super) fn decode(bits: usize) -> Self {
        Self { rows: bits as u16, cols: (bits >> 16) as u16,
               x: (bits >> 32) as u16, y: (bits >> 48) as u16 }
    }
}
#[unsafe(no_mangle)]
extern "C" fn yarix_winsize(fd: i32, out: *mut Size) -> i32 {
    finish((|| {
        check(fd)?;
        if out.is_null() {
            return Err(14);
        }
        if get(fd)?.pty.is_some() {
            let size = Size::decode(control(&get(fd)?, id::TTY_SIZE, 0)? as usize);
            // SAFETY: C caller provides writable winsize storage.
            unsafe { out.write(size) };
            return Ok(0);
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
fn valid_modes(m: &Modes) -> bool {
    m.input | m.output | m.control == 0 && m.local & !11 == 0 && m.cc == RAW.cc
}

pub(super) fn read(d: &Fd, out: &mut [u8]) -> Result<usize> {
    if let Some(pty) = &d.pty && !pty.master {
        let mode = control(d, id::TTY_MODES, 0)?;
        if mode & 2 != 0 {
            let mut line = pty.input.lock();
            while !line.1 {
                let mut byte = [0];
                if raw_read(d, &mut byte)? == 0 { line.1 = true; break; }
                match byte[0] {
                    4 => { line.1 = true; break; }
                    8 | 127 => { line.0.pop(); }
                    b => {
                        line.0.push(b);
                        line.1 = b == 10 || line.0.len() == 4096;
                    }
                }
                if mode & 8 != 0 { d.stream.lock().write(&byte).map_err(errno)?; }
            }
            let n = out.len().min(line.0.len());
            out[..n].copy_from_slice(&line.0[..n]);
            line.0.drain(..n);
            line.1 = !line.0.is_empty();
            return Ok(n);
        }
        let n = raw_read(d, out)?;
        if mode & 8 != 0 && n > 0 { d.stream.lock().write(&out[..n]).map_err(errno)?; }
        return Ok(n);
    }
    raw_read(d, out)
}

fn raw_read(d: &Fd, out: &mut [u8]) -> Result<usize> {
    if d.pty.is_some() || !marked(d)? {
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
                    let tty = d.pty.is_none() && marked(d)?;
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

/// Allocate both descriptors atomically. Anonymous raw pairs do not use the
/// controlling terminal's resize, interrupt or input queues.
#[unsafe(no_mangle)]
extern "C" fn openpty(
    master: *mut i32,
    slave: *mut i32,
    name: *mut c_char,
    modes: Option<&Modes>,
    size: Option<&Size>,
) -> i32 {
    finish((|| {
        if master.is_null() || slave.is_null() || master == slave {
            return Err(22);
        }
        if !name.is_null() || modes.is_some_and(|m| !valid_modes(m)) {
            return Err(95);
        }
        let size = size.copied().unwrap_or(Size { rows: 24, cols: 80, x: 0, y: 0 });
        let (a, b) = yarixos_rt::channel::Channel::terminal_pair().map_err(errno)?;
        let pair = (endpoint(a, true)?, endpoint(b, false)?);
        control(&pair.0.file, id::TTY_RESIZE, size.encode() as u64)?;
        control(&pair.0.file, id::TTY_SET_MODES, modes.unwrap_or(&RAW).local as u64)?;
        let mut table = TABLE.lock();
        let mut slots = table.iter().enumerate().filter(|(_, s)| s.is_none());
        let i = slots.next().ok_or(24)?.0;
        let j = slots.next().ok_or(24)?.0;
        table[i] = Some(pair.0);
        table[j] = Some(pair.1);
        // SAFETY: openpty requires distinct writable int outputs, checked above.
        unsafe {
            master.write(i as i32);
            slave.write(j as i32);
        }
        Ok(0)
    })()) as i32
}
