//! Linux AArch64 syscall numbers form a separate ABI from native syscalls.
#[path = "../linux_eventfd.rs"]
mod eventfd;
#[path = "../linux_net.rs"]
mod inet;
struct RouteSocket {
    id: u64,
    ready: crate::object::SignalState,
    route: inet::Route,
}
impl crate::object::KernelObject for RouteSocket {
    fn obj_type(&self) -> u32 { yarixos_abi::obj::SOCKET }
    fn koid(&self) -> u64 { self.id }
    fn signals(&self) -> Option<&crate::object::SignalState> { Some(&self.ready) }
}
struct EventFd {
    id: u64,
    count: crate::sync::SpinLock<eventfd::Counter>,
    ready: crate::object::SignalState,
}
impl crate::object::KernelObject for EventFd {
    fn obj_type(&self) -> u32 { yarixos_abi::obj::EVENTFD }
    fn koid(&self) -> u64 { self.id }
    fn signals(&self) -> Option<&crate::object::SignalState> { Some(&self.ready) }
}
mod process;
pub(super) mod local;
pub(super) use process::exec;

use crate::{
    fs,
    object::{Error, KResult, vmo::Vmo},
    proc::{
        self,
        usercopy::{copy_from_user, copy_to_user},
    },
};
use yarixos_abi::{limits, rights, sys};

const RELEASE: &str = concat!(env!("CARGO_PKG_VERSION"), "-yarix");
const HOSTNAME: &str = "yarix";

/// Snapshot on open so short reads see consistent counters, and reopening refreshes them.
struct ProcSnapshot(alloc::string::String);

impl fs::Node for ProcSnapshot {
    fn kind(&self) -> u32 {
        yarixos_abi::fs::KIND_FILE
    }

    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> KResult<usize> {
        let data = self.0.as_bytes().get(offset as usize..).unwrap_or_default();
        let count = data.len().min(buf.len());
        buf[..count].copy_from_slice(&data[..count]);
        Ok(count)
    }
}

fn proc_snapshot(path: &str) -> Option<alloc::sync::Arc<fs::File>> {
    use crate::mm::{self, PAGE_SIZE};
    const PAGE_KIB: usize = PAGE_SIZE / 1024;
    if let Some(zone) = inet::snapshot(path) {
        return Some(fs::File::new(alloc::sync::Arc::new(zone)));
    }
    let text = match path {
        "/proc/sys/kernel/osrelease" => alloc::format!("{RELEASE}\n"),
        "/proc/sys/kernel/hostname" => alloc::format!("{HOSTNAME}\n"),
        "/proc/loadavg" => crate::loadavg::snapshot(
            crate::percpu::online_cpus().map(|cpu| cpu.sched.runnable()).sum(),
            proc::live_threads(), proc::last_pid()),
        "/proc/uptime" => {
            let elapsed = crate::time::now_ns() / 10_000_000;
            let idle = crate::percpu::online_cpus().map(|cpu| crate::sched::cpu_stats(cpu.id()).idle_ns / 10_000_000).sum::<u64>();
            alloc::format!("{}.{:02} {}.{:02}\n", elapsed / 100, elapsed % 100, idle / 100, idle % 100)
        }
        "/proc/stat" => {
            use core::fmt::Write;
            let ticks = crate::time::now_ns() / 10_000_000;
            let mut rows = alloc::string::String::new();
            let (mut total, mut idle) = (0, 0);
            for (i, cpu) in crate::percpu::online_cpus().enumerate() {
                let rest = crate::sched::cpu_stats(cpu.id()).idle_ns / 10_000_000;
                let busy = ticks.saturating_sub(rest);
                total += busy;
                idle += rest;
                let _ = writeln!(rows, "cpu{i} {busy} 0 0 {rest} 0 0 0 0 0 0");
            }
            let boot = crate::drivers::rtc::wall_ns().unwrap_or_default() as u64;
            let boot = boot.saturating_sub(crate::time::now_ns()) / 1_000_000_000;
            alloc::format!("cpu  {total} 0 0 {idle} 0 0 0 0 0 0\n{rows}btime {boot}\n")
        }
        "/proc/meminfo" => {
            let frames = mm::frame::stats();
            let total = frames.managed_pages * PAGE_KIB;
            let free = frames.free_pages * PAGE_KIB;
            // No swap or Linux-style reclaimable buffer/page cache.
            alloc::format!(
                "MemTotal: {total} kB\nMemFree: {free} kB\nMemAvailable: {free} kB\nBuffers: 0 kB\nCached: 0 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n"
            )
        }
        "/proc/self/status" => {
            let rss = proc::current().vm.resident_pages() * PAGE_KIB;
            alloc::format!("VmRSS: {rss} kB\n")
        }
        _ => return None,
    };
    Some(fs::File::new(alloc::sync::Arc::new(ProcSnapshot(text))))
}

struct ByteDevice { random: bool }
impl fs::Node for ByteDevice {
    fn stat(&self) -> KResult<yarixos_abi::Stat> { Ok(crate::linux_statx::byte_device(self.random)) }
    fn kind(&self) -> u32 {
        yarixos_abi::fs::KIND_DEVICE
    }
    fn size(&self) -> u64 {
        0
    }
    fn read_at(&self, _: u64, data: &mut [u8]) -> KResult<usize> {
        if !self.random { return Ok(0); }
        crate::random::fill(data)?;
        Ok(data.len())
    }
    fn write_at(&self, _: u64, data: &[u8]) -> KResult<usize> {
        Ok(data.len())
    }
}

pub(super) fn path(at: u64, ptr: u64) -> KResult<alloc::string::String> {
    let mut bytes = alloc::vec::Vec::new();
    for i in 0..limits::PATH_MAX {
        let mut byte = [0];
        copy_from_user(
            &mut byte,
            (ptr as usize).checked_add(i).ok_or(Error::FAULT)?,
        )?;
        if byte[0] == 0 {
            let s = core::str::from_utf8(&bytes).map_err(|_| Error::INVALID)?;
            if s.is_empty() {
                return Err(Error::NOT_FOUND);
            }
            if s.starts_with('/') {
                return Ok(s.into());
            }
            if at as i32 != -100 {
                let h = *proc::current()
                    .linux
                    .as_ref()
                    .unwrap()
                    .descriptors
                    .lock()
                    .get(&at)
                    .ok_or(Error::BAD_HANDLE)?;
                let f = proc::current().get::<fs::File>(h, 0)?;
                if f.node().kind() != yarixos_abi::fs::KIND_DIR {
                    return Err(Error::NOT_DIR);
                }
                return Ok(alloc::format!(
                    "{}/{s}",
                    f.opened_path.trim_end_matches('/')
                ));
            }
            return Ok(alloc::format!(
                "{}/{s}",
                proc::current()
                    .linux
                    .as_ref()
                    .unwrap()
                    .cwd
                    .lock()
                    .trim_end_matches('/')
            ));
        }
        bytes.push(byte[0]);
    }
    Err(Error::NAME_TOO_LONG)
}
pub(super) fn convert(e: Error) -> i64 {
    match e {
        Error::NET_DOWN => -100,
        Error::CONN_REFUSED => -111,
        Error::CONN_RESET => -104,
        Error::NOT_CONNECTED => -107,
        Error::UNREACHABLE => -113,
        Error::BAD_HANDLE => -9,
        Error::NOT_FOUND => -2,
        Error::FAULT => -14,
        Error::CANCELED => -4,
        Error::ACCESS => -13,
        Error::NO_MEMORY => -12,
        Error::SHOULD_WAIT => -11,
        Error::PEER_CLOSED => -32,
        Error::NOT_DIR => -20,
        Error::READ_ONLY => -30,
        Error::ALREADY_EXISTS => -17,
        Error::IS_DIR => -21,
        Error::TIMED_OUT => -110,
        Error::NO_SPACE => -28,
        Error::UNSUPPORTED => -38,
        Error::WRONG_TYPE => -25,
        Error::BAD_ELF => -8,
        _ => -22,
    }
}
pub fn call(n: u64, a: [u64; 6]) -> i64 {
    if n == 198 && a[0] == 10 {
        return -97;
    }
    let internet = (n == 198 && matches!(a[0], 2 | 16))
        || (n == 200 && proc::current().linux.as_ref()
            .and_then(|l| l.descriptors.lock().get(&a[0]).copied())
            .is_some_and(|h| proc::current().get::<RouteSocket>(h, 0).is_ok()))
        || (matches!(n, 203 | 209)
            && proc::current()
                .linux
                .as_ref()
                .and_then(|l| l.descriptors.lock().get(&a[0]).copied())
                .is_some_and(|h| proc::current().get::<crate::net::Socket>(h, 0).is_ok()));
    if !internet && matches!(n, 198 | 200 | 201 | 202 | 203 | 209 | 242) {
        return local::call(n, a).map(|v| v as i64).unwrap_or_else(|e| e);
    }
    let result = dispatch(n, a);
    if n == 203 && result == Err(Error::SHOULD_WAIT) {
        return -115;
    }
    if crate::bootargs::has("linux-trace") {
        crate::warn!(
            "linux {}({:#x},{:#x},{:#x}) -> {:?}",
            n,
            a[0],
            a[1],
            a[2],
            result
        );
    }
    result.map(|v| v as i64).unwrap_or_else(convert)
}
pub fn clone_thread(tf: &crate::arch::TrapFrame, a: [u64; 6]) -> i64 {
    if a[0] & 0xff == 17 && matches!(a[0] & !(0xff | 0x1200000), 0 | 0x4100) {
        return process::fork(tf, a)
            .map(|pid| pid as i64)
            .unwrap_or_else(convert);
    }
    // glibc pthread clone shares VM, files, signal handlers and the thread group.
    if a[0] & 0x10f00 != 0x10f00 || a[0] & 0xff != 0 || a[1] == 0 || a[1] % 16 != 0 {
        return -38;
    }
    let mut frame = *tf;
    frame.x[0] = 0;
    frame.sp_el0 = a[1];
    proc::current()
        .create_with_frame(
            frame,
            a[3],
            if a[0] & 0x200000 != 0 { a[4] } else { 0 },
            if a[0] & 0x100000 != 0 { a[2] } else { 0 },
            None,
        )
        .map(|t| t.tid() as i64)
        .unwrap_or_else(convert)
}
struct FileLock {
    key: (u64, u64),
    owner: alloc::sync::Weak<fs::File>,
    exclusive: bool,
}

pub(super) fn flock(file: alloc::sync::Arc<fs::File>, operation: u64) -> KResult<u64> {
    use alloc::{sync::Arc, vec::Vec};
    static LOCKS: crate::sync::SpinLock<Vec<FileLock>> = crate::sync::SpinLock::new(Vec::new());
    let mode = operation & !4;
    if !matches!(mode, 1 | 2 | 8) {
        return Err(Error::INVALID);
    }
    let stat = file.stat()?;
    let key = (stat.fs_id, stat.ino);
    let owner = Arc::downgrade(&file);
    let conflicts = |lock: &FileLock| lock.key == key && (lock.exclusive || mode == 2)
        && lock.owner.strong_count() != 0;
    // Conversion releases our old lock before waiting for the new one.
    let mut locks = LOCKS.lock();
    let before = locks.len();
    locks.retain(|l| l.owner.strong_count() != 0 && !l.owner.ptr_eq(&owner));
    if locks.len() != before {
        drop(locks);
        fs::LOCK_CHANGE.wake_all();
        locks = LOCKS.lock();
    }
    if mode == 8 { return Ok(0); }
    let process = proc::current();
    while locks.iter().any(conflicts) {
        if operation & 4 != 0 { return Err(Error::SHOULD_WAIT); }
        drop(locks);
        fs::LOCK_CHANGE.wait_until(|| proc::current_should_stop() || process.signal_waiting() || !LOCKS.lock().iter().any(conflicts));
        if proc::current_should_stop() || process.signal_waiting() { return Err(Error::CANCELED); }
        locks = LOCKS.lock();
    }
    locks.push(FileLock { key, owner, exclusive: mode == 2 });
    Ok(0)
}

fn dispatch(n: u64, a: [u64; 6]) -> KResult<u64> {
    let p = proc::current();
    let state = p.linux.as_ref().ok_or(Error::BAD_STATE)?;
    // The dynamic Linux runtime opts in for waits with a SIGWINCH handler.
    // Consume the control messages here, before calling back into userspace.
    let update_size = || {
        let previous = state.tty.lock().1;
        let ctl = state.tty.lock().0;
        if let Ok(ch) = p.get::<crate::object::channel::Channel>(ctl, rights::READ) {
            for _ in 0..64 {
                let Ok(msg) = ch.read_if(|_, _| Ok(())) else {
                    break;
                };
                if let [1, c0, c1, r0, r1, w0, w1, h0, h1] = msg.data.as_slice() {
                    state.tty.lock().1 = [*r0, *r1, *c0, *c1, *w0, *w1, *h0, *h1];
                }
            }
        }
        let size = state.tty.lock().1;
        previous != size
    };
    let resize = || {
        if !matches!(n, 0x59580003 | 0x59580004) { return None; }
        let ctl = state.tty.lock().0;
        p.get::<crate::object::channel::Channel>(ctl, rights::READ).ok()
    };
    let handle = |fd: u64| -> KResult<u32> {
        state
            .descriptors
            .lock()
            .get(&fd)
            .copied()
            .ok_or(Error::BAD_HANDLE)
    };
    let add_fd = |object: crate::object::ObjRef, rights| -> KResult<u64> {
        let mut descriptors = state.descriptors.lock();
        let fd = (0..1000)
            .find(|fd| !descriptors.contains_key(fd))
            .ok_or(Error::LIMIT)?;
        descriptors.insert(fd, p.add_handle(object, rights)?);
        Ok(fd)
    };
    let close_fd = |fd: u64| -> KResult<()> {
        let mut descriptors = state.descriptors.lock();
        let h = descriptors.remove(&fd).ok_or(Error::BAD_HANDLE)?;
        state.cloexec.lock().remove(&fd);
        state.tty_duplex.lock().remove(&fd);
        state.nonblock.lock().remove(&fd);
        for ep in state.epolls.lock().values_mut() {
            ep.remove(&fd);
        }
        drop(descriptors);
        p.close_handle(h)
    };
    let transfer = |write: bool, fd: u64, ptr: u64, len: u64, dontwait: bool| -> KResult<u64> {
        let h = if write && state.tty_duplex.lock().contains(&fd) {
            state.tty_io.lock()[1]
        } else { handle(fd)? };
        if p.get::<crate::net::Socket>(h, 0).is_ok() {
            let deadline = if dontwait || state.nonblock.lock().contains(&fd) { 0 } else { u64::MAX };
            return super::net::call(if write { sys::SOCKET_SEND } else { sys::SOCKET_RECV },
                &[h as u64, ptr, len, 0, deadline, 0]);
        }
        if let Ok(event) = p.get::<EventFd>(h, if write { rights::WRITE } else { rights::READ }) {
            if len < 8 { return Err(Error::INVALID) }
            let mut bytes = [0; 8];
            if write { copy_from_user(&mut bytes, ptr as usize)?; }
            let value = u64::from_ne_bytes(bytes);
            if write && value == u64::MAX { return Err(Error::INVALID) }
            loop {
                let mut count = event.count.lock();
                let done = if write { count.add(value) } else {
                    let n = count.readable();
                    if n != 0 {
                        copy_to_user(ptr as usize, &n.to_ne_bytes())?;
                        count.consume(n);
                    }
                    n != 0
                };
                if done {
                    event.ready.update(u32::MAX, count.signals());
                    return Ok(8)
                }
                drop(count);
                if state.nonblock.lock().contains(&fd) { return Err(Error::SHOULD_WAIT) }
                if write && value > 1 {
                    if proc::current_should_stop() { return Err(Error::CANCELED) }
                    crate::sched::sleep(core::time::Duration::from_millis(10));
                } else {
                    let mask = if write { yarixos_abi::signals::WRITABLE } else { yarixos_abi::signals::READABLE };
                    if matches!(crate::object::signal::wait(&[(&event.ready, mask)], None, proc::current_should_stop),
                        crate::object::signal::WaitOutcome::Canceled) { return Err(Error::CANCELED) }
                }
            }
        }
        use crate::object::channel::{Channel, Local};
        let packet = !write && len > 0 && p.get::<Channel>(h, rights::READ).is_ok_and(|ch|
            ch.is_terminal() && matches!(*ch.local.lock(), Some(Local::Pty(_, true))));
        let (ptr, len) = if packet {
            copy_to_user(ptr as usize, &[0])?;
            if len == 1 { return Ok(1); }
            (ptr.checked_add(1).ok_or(Error::FAULT)?, len - 1)
        } else { (ptr, len) };
        let len = len.min(limits::MSG_BYTES_MAX as u64);
        let a = [h as u64, ptr, len, 0, 0, 0];
        loop {
            let result = match super::handlers::call(
                if write {
                    sys::FILE_WRITE
                } else {
                    sys::FILE_READ
                },
                &a,
            ) {
                Err(Error::WRONG_TYPE) if write => {
                    super::handlers::call(sys::CHANNEL_WRITE, &a).map(|_| len)
                }
                r => r,
            };
            if result != Err(Error::SHOULD_WAIT) || dontwait || state.nonblock.lock().contains(&fd) {
                return result.map(|n| n + u64::from(packet && n != 0));
            }
            let e = p.handle(h)?;
            e.require(rights::WAIT)?;
            let signals = e.obj.signals().ok_or(Error::WRONG_TYPE)?;
            let mask = if write {
                yarixos_abi::signals::WRITABLE
            } else {
                yarixos_abi::signals::READABLE
            };
            if !matches!(
                crate::object::signal::wait(
                    &[(signals, mask | yarixos_abi::signals::PEER_CLOSED)],
                    None,
                    proc::current_should_stop
                ),
                crate::object::signal::WaitOutcome::Satisfied
            ) {
                return Err(Error::CANCELED);
            }
        }
    };
    if matches!(n, 29 | 200 | 204 | 206 | 207) {
        let h = handle(a[0])?;
        if let Ok(sock) = p.get::<RouteSocket>(h, 0) {
            let required = match n { 206 => rights::WRITE, 207 => rights::READ, _ => 0 };
            p.handle(h)?.require(required)?;
            let address = |ptr: u64, size: u64, port| -> KResult<()> {
                let mut len = [0;4];
                copy_from_user(&mut len,size as usize)?;
                copy_to_user(ptr as usize,&inet::sockaddr(port)[..u32::from_ne_bytes(len).min(12) as usize])?;
                copy_to_user(size as usize,&12u32.to_ne_bytes())
            };
            return match n {
                200 if a[2] >= 12 => Ok(0),
                204 => { address(a[1],a[2],p.pid() as u32)?; Ok(0) }
                29 if a[1] == 0x5421 => { copy_from_user(&mut [0;4],a[2] as usize)?; Ok(0) }
                206 if a[2] >= 16 => {
                    let mut hdr = [0;16];
                    copy_from_user(&mut hdr,a[1] as usize)?;
                    if !sock.route.request(hdr,a[2] as usize) { return Err(Error::INVALID); }
                    sock.ready.update(u32::MAX,sock.route.signals());
                    Ok(a[2])
                }
                207 => {
                    let data = sock.route.receive(a[3] & 2 != 0).ok_or(Error::SHOULD_WAIT)?;
                    sock.ready.update(u32::MAX,sock.route.signals());
                    let size = data.len().min(a[2] as usize);
                    copy_to_user(a[1] as usize,&data[..size])?;
                    if a[4] != 0 { address(a[4],a[5],0)?; }
                    Ok(if a[3] & 32 != 0 { data.len() as u64 } else { size as u64 })
                }
                _ => Err(Error::INVALID),
            };
        }
        if n == 29 && a[1] == 0x8933 && p.get::<crate::net::Socket>(h,0).is_ok() {
            let mut name = [0;16];
            copy_from_user(&mut name,a[2] as usize)?;
            let index = inet::index(&name).ok_or(Error::NOT_FOUND)?;
            copy_to_user((a[2] as usize).checked_add(16).ok_or(Error::FAULT)?,&index.to_ne_bytes())?;
            return Ok(0);
        }
    }
    match n {
        198 if a[0] == 16 => {
            if a[2] != 0 || !matches!(a[1]&15, 2|3) { return Err(Error::INVALID); }
            let socket = RouteSocket {
                id: crate::object::new_koid(),
                ready: crate::object::SignalState::new(yarixos_abi::signals::WRITABLE),
                route: inet::Route::default(),
            };
            let fd = add_fd(alloc::sync::Arc::new(socket),rights::BASIC|rights::READ|rights::WRITE)?;
            if a[1]&0x80000 != 0 { state.cloexec.lock().insert(fd); }
            Ok(fd)
        }
        // Guest desktop bridge used by libyarix-desktop's posix_spawnp.
        0x59580005 => super::handlers::call(sys::AUDIO_PLAY, &[a[0], a[1], 0, 0, 0, 0]),
        0x59580006 => super::handlers::call(sys::AUDIO_VOLUME, &[0; 6]),
        0x59580001 | 0x59580002 => {
            let target = path(-100i64 as u64, a[0])?;
            let mut children = state.children.lock();
            if children.len() >= 256 {
                return Err(Error::LIMIT);
            }
            let mut args = b"/bin/xdg-open\0".to_vec();
            if n == 0x59580002 && a[1] != 0 { args.extend_from_slice(b"--explain\0"); }
            args.extend_from_slice(target.as_bytes());
            let child = proc::spawn::spawn(proc::spawn::Request {
                path: "/bin/xdg-open",
                args: &args,
                handles: if n == 0x59580002 { alloc::vec![p.handle(handle(0)?)?, p.handle(handle(1)?)?] } else { alloc::vec![] },
                name: None,
                parent: p.pid(),
                linux: false,
                cpu: None,
            })?;
            let pid = child.pid();
            children.insert(pid, child);
            Ok(pid)
        }
        261 if a[0] == 0 && a[1] == 7 && a[2] == 0 && a[3] != 0 => {
            let mut limits = [0; 16];
            limits[..8].copy_from_slice(&1064u64.to_le_bytes());
            limits[8..].copy_from_slice(&1064u64.to_le_bytes());
            copy_to_user(a[3] as usize, &limits).map(|_| 0)
        }
        260 => process::wait(state, a),
        17 => {
            let cwd = state.cwd.lock().clone();
            let mut bytes = if cwd.is_empty() {
                b"/".to_vec()
            } else {
                cwd.into_bytes()
            };
            bytes.push(0);
            if bytes.len() as u64 > a[1] {
                return Err(Error::OUT_OF_RANGE);
            }
            copy_to_user(a[0] as usize, &bytes)?;
            Ok(bytes.len() as u64)
        }
        43 => {
            let stat = fs::ops::statfs(&path(-100i64 as u64, a[0])?)?;
            let mut b = [0u8; 120];
            for (i, word) in [
                0,
                stat.block_size as u64,
                stat.total_blocks,
                stat.free_blocks,
                stat.avail_blocks,
                0,
                0,
                stat.fs_id,
                limits::NAME_MAX as u64,
                stat.block_size as u64,
                stat.flags as u64,
            ]
            .into_iter()
            .enumerate()
            {
                b[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
            }
            copy_to_user(a[1] as usize, &b).map(|_| 0)
        }
        49 => {
            let next = path(-100i64 as u64, a[0])?;
            if fs::ops::stat(&next)?.kind != yarixos_abi::fs::KIND_DIR {
                return Err(Error::NOT_DIR);
            }
            fs::OpenNode::new(&next)?.check(1)?;
            *state.cwd.lock() = next;
            Ok(0)
        }
        29 => {
            let e = p.handle(handle(a[0])?)?;
            if !(crate::object::downcast_ref::<crate::object::channel::Channel>(&e.obj)
                .is_some_and(|c| c.is_terminal())
                || crate::object::downcast_ref::<fs::console::Console>(&e.obj).is_some())
            {
                return Err(Error::WRONG_TYPE);
            }
            match a[1] {
                0x5420 => {
                    use crate::object::channel::{Channel, Local};
                    let ch = p.get::<Channel>(handle(a[0])?, rights::READ)?;
                    let mut value = [0; 4];
                    copy_from_user(&mut value, a[2] as usize)?;
                    let mut local = ch.local.lock();
                    let Some(Local::Pty(_, enabled)) = local.as_mut() else { return Err(Error::WRONG_TYPE); };
                    *enabled = u32::from_ne_bytes(value) != 0;
                }
                0x80045430 | 0x40045431 | 0x540e | 0x5414 => {
                    use yarixos_abi::identity as id;
                    let ch = p.get::<crate::object::channel::Channel>(handle(a[0])?, 0)?;
                    if a[1] == 0x80045430 {
                        let n = super::fs::pts::number(&ch)? as u32;
                        copy_to_user(a[2] as usize, &n.to_ne_bytes())?;
                    } else if a[1] == 0x40045431 {
                        let mut b = [0; 4];
                        copy_from_user(&mut b, a[2] as usize)?;
                        super::fs::pts::lock(&ch, u32::from_ne_bytes(b) != 0)?;
                    } else {
                        let tty = ch.tty().ok_or(Error::WRONG_TYPE)?;
                        let sid = p.sid.load(core::sync::atomic::Ordering::Acquire);
                        if a[1] == 0x540e {
                            e.require(rights::BASIC | rights::READ | rights::WRITE)?;
                            tty.control(id::TTY_CLAIM, 0, p.pid(), sid, p.group(), |_| false).map_err(Error)?;
                            let h = p.add_handle(ch, rights::BASIC | rights::READ | rights::WRITE)?;
                            *state.tty_io.lock() = [h, h];
                        } else {
                            let mut b = [0; 8];
                            copy_from_user(&mut b, a[2] as usize)?;
                            tty.control(id::TTY_RESIZE, u64::from_ne_bytes(b), p.pid(), sid, p.group(), |_| false).map_err(Error)?;
                            state.tty.lock().1 = b;
                        }
                    }
                }
                0x5401 => {
                    let attrs = *state.termios.lock();
                    copy_to_user(a[2] as usize, &attrs)?;
                }
                0x5402..=0x5404 => {
                    let mut attrs = [0; 36];
                    copy_from_user(&mut attrs, a[2] as usize)?;
                    *state.termios.lock() = attrs;
                }
                0x540f => {
                    let group = state.foreground.lock().load(core::sync::atomic::Ordering::Acquire);
                    let group = if group == 0 { p.group() } else { group };
                    copy_to_user(a[2] as usize, &(group as u32).to_ne_bytes())?;
                }
                0x5410 => {
                    use core::sync::atomic::Ordering::{Acquire, Release};
                    let mut buf = [0; 4];
                    copy_from_user(&mut buf, a[2] as usize)?;
                    let group = u32::from_ne_bytes(buf) as u64;
                    if !proc::all_processes().iter().any(|q| q.group() == group &&
                        q.sid.load(Acquire) == p.sid.load(Acquire) && !q.is_terminated()) {
                        return Err(Error::ACCESS);
                    }
                    state.foreground.lock().store(group, Release);
                }
                0x5413 => {
                    update_size();
                    let size = state.tty.lock().1;
                    copy_to_user(a[2] as usize, &size)?;
                }
                _ => return Err(Error::WRONG_TYPE),
            }
            Ok(0)
        }
        135 => {
            if a[3] != 8 { return Err(Error::INVALID); }
            let t = proc::current_thread().ok_or(Error::BAD_STATE)?;
            let old = t.linux_mask.load(core::sync::atomic::Ordering::Relaxed);
            if a[1] != 0 {
                let mut b = [0; 8];
                copy_from_user(&mut b, a[1] as usize)?;
                // SIGKILL and SIGSTOP cannot be blocked.
                let bits = u64::from_le_bytes(b) & !((1 << 8) | (1 << 18));
                t.linux_mask.store(
                    match a[0] {
                        0 => old | bits,
                        1 => old & !bits,
                        2 => bits,
                        _ => return Err(Error::INVALID),
                    },
                    core::sync::atomic::Ordering::Relaxed,
                );
            }
            if a[2] != 0 {
                copy_to_user(a[2] as usize, &old.to_le_bytes())?;
            }
            Ok(0)
        }
        98 => match a[1] & 127 {
            1 => super::handlers::call(sys::FUTEX_WAKE, &[a[0], a[2], 0, 0, 0, 0]),
            op @ (0 | 9) => {
                if op == 9 && a[5] as u32 != u32::MAX { return Err(Error::UNSUPPORTED); }
                if op == 0 && a[1] & 256 != 0 { return Err(Error::UNSUPPORTED); }
                let mut deadline = u64::MAX;
                if a[3] != 0 {
                    let mut buf = [0; 16];
                    copy_from_user(&mut buf, a[3] as usize)?;
                    let seconds = i64::from_ne_bytes(buf[..8].try_into().unwrap());
                    let nanos = u64::from_ne_bytes(buf[8..].try_into().unwrap());
                    if seconds < 0 || nanos >= 1_000_000_000 { return Err(Error::INVALID); }
                    let time = (seconds as u64).saturating_mul(1_000_000_000).saturating_add(nanos);
                    let now = crate::time::now_ns();
                    deadline = if op == 0 { now.saturating_add(time) }
                        else if a[1] & 256 == 0 { time }
                        else {
                            let wall = crate::drivers::rtc::wall_ns().ok_or(Error::UNSUPPORTED)?;
                            now.saturating_add(time.saturating_sub(wall))
                        };
                }
                super::handlers::call(sys::FUTEX_WAIT, &[a[0], a[2], deadline, 0, 0, 0])
            }
            _ => Err(Error::UNSUPPORTED),
        },
        20 => {
            let mut sets = state.epolls.lock();
            let id = (1000..1064)
                .find(|n| !sets.contains_key(n))
                .ok_or(Error::LIMIT)?;
            sets.insert(id, Default::default());
            Ok(id)
        }
        21 => {
            let mut data = [0; 16];
            if a[1] != 2 {
                copy_from_user(&mut data, a[3] as usize)?;
            }
            p.handle(handle(a[2])?)?;
            let mut sets = state.epolls.lock();
            let set = sets.get_mut(&a[0]).ok_or(Error::BAD_HANDLE)?;
            match a[1] {
                1 | 3 => {
                    if set.len() >= 64 {
                        return Err(Error::LIMIT);
                    }
                    set.insert(
                        a[2],
                        (
                            u32::from_le_bytes(data[..4].try_into().unwrap()),
                            u64::from_le_bytes(data[8..].try_into().unwrap()),
                        ),
                    );
                }
                2 => {
                    set.remove(&a[2]).ok_or(Error::NOT_FOUND)?;
                }
                _ => return Err(Error::INVALID),
            }
            Ok(0)
        }
        22 | 0x59580004 => {
            if a[2] == 0 || a[2] > i32::MAX as u64 {
                return Err(Error::INVALID);
            }
            let set = state
                .epolls
                .lock()
                .get(&a[0])
                .cloned()
                .ok_or(Error::BAD_HANDLE)?;
            let objects = set
                .iter()
                .filter_map(|(fd, (mask, token))| {
                    p.handle(handle(*fd).ok()?)
                        .ok()
                        .map(|e| (e.obj.clone(), *mask, *token))
                })
                .collect::<alloc::vec::Vec<_>>();
            let mut pairs = alloc::vec::Vec::new();
            for (o, m, _) in &objects {
                if let Some(s) = o.signals() {
                    pairs.push((
                        s,
                        (if m & 1 != 0 { 1 } else { 0 }) | (if m & 4 != 0 { 2 } else { 0 }) | 4,
                    ));
                }
            }
            let timeout = a[3] as i32;
            let deadline = if timeout < 0 {
                None
            } else {
                Some(crate::time::Instant::from_nanos(
                    crate::time::now_ns().saturating_add(timeout as u64 * 1_000_000),
                ))
            };
            use crate::object::KernelObject;
            let control = resize();
            if let Some(signal) = control.as_ref().and_then(|ch| ch.signals()) {
                pairs.push((signal, yarixos_abi::signals::READABLE));
            }
            loop {
                if control.is_some() && update_size() { return Ok(0x5958); }
                let mut count = 0;
                for (o, m, t) in &objects {
                    let v = o.signals().map_or(3, |s| s.get());
                    let events = (if v & 1 != 0 { m & 1 } else { 0 })
                        | (if v & 2 != 0 { m & 4 } else { 0 })
                        | (if v & 4 != 0 { 16 } else { 0 });
                    if events != 0 {
                        let mut b = [0; 16];
                        b[..4].copy_from_slice(&events.to_le_bytes());
                        b[8..].copy_from_slice(&t.to_le_bytes());
                        copy_to_user(
                            a[1].checked_add(count * 16).ok_or(Error::FAULT)? as usize,
                            &b,
                        )?;
                        count += 1;
                        if count == a[2] {
                            break;
                        }
                    }
                }
                if count != 0 || deadline.is_some_and(|d| d <= crate::time::Instant::now()) {
                    return Ok(count);
                }
                if matches!(
                    crate::object::signal::wait(&pairs, deadline, proc::current_should_stop),
                    crate::object::signal::WaitOutcome::Canceled
                ) {
                    return Err(Error::CANCELED);
                }
            }
        }
        23 | 24 => {
            let old = p.handle(handle(a[0])?)?;
            if n == 23 {
                let fd = add_fd(old.obj.clone(), old.rights)?;
                if state.tty_duplex.lock().contains(&a[0]) { state.tty_duplex.lock().insert(fd); }
                return Ok(fd);
            }
            let fd = a[1];
            if fd == a[0] || fd >= 1000 || a[2] & !0x80000 != 0 {
                return Err(Error::INVALID);
            }
            let h = p.add_handle_entry(old)?;
            let mut table = state.descriptors.lock();
            let replaced = table.insert(fd, h);
            let mut duplex = state.tty_duplex.lock();
            if duplex.contains(&a[0]) { duplex.insert(fd); } else { duplex.remove(&fd); }
            drop(duplex);
            let mut flags = state.cloexec.lock();
            flags.remove(&fd);
            if a[2] != 0 {
                flags.insert(fd);
            }
            drop(flags);
            let mut nb = state.nonblock.lock();
            if nb.contains(&a[0]) {
                nb.insert(fd);
            } else {
                nb.remove(&fd);
            }
            drop(nb);
            for ep in state.epolls.lock().values_mut() {
                ep.remove(&fd);
            }
            drop(table);
            if let Some(old) = replaced {
                p.close_handle(old)?;
            }
            Ok(fd)
        }
        25 => {
            p.handle(handle(a[0])?)?;
            match a[1] {
                0 | 1030 => {
                    let old = p.handle(handle(a[0])?)?;
                    let mut table = state.descriptors.lock();
                    let fd = (a[2]..1000)
                        .find(|fd| !table.contains_key(fd))
                        .ok_or(Error::LIMIT)?;
                    table.insert(fd, p.add_handle_entry(old)?);
                    if state.tty_duplex.lock().contains(&a[0]) { state.tty_duplex.lock().insert(fd); }
                    if a[1] == 1030 {
                        state.cloexec.lock().insert(fd);
                    }
                    Ok(fd)
                }
                1 => Ok(state.cloexec.lock().contains(&a[0]) as u64),
                2 => {
                    if a[2] & 1 != 0 {
                        state.cloexec.lock().insert(a[0]);
                    } else {
                        state.cloexec.lock().remove(&a[0]);
                    }
                    Ok(0)
                }
                3 => {
                    // glibc fdopen checks the access mode against the requested stream.
                    let flags = p.handle(handle(a[0])?)?.rights;
                    let access = if flags & rights::WRITE == 0 { 0 }
                        else if flags & rights::READ == 0 { 1 } else { 2 };
                    Ok(access | if state.nonblock.lock().contains(&a[0]) { 2048 } else { 0 })
                }
                4 => {
                    let mut s = state.nonblock.lock();
                    if a[2] & 2048 != 0 {
                        s.insert(a[0]);
                    } else {
                        s.remove(&a[0]);
                    }
                    Ok(0)
                }
                _ => Err(Error::UNSUPPORTED),
            }
        }
        198 => {
            let kind = inet::kind(a[1], a[2]).ok_or(Error::INVALID)?;
            let h = super::net::call(sys::SOCKET_CREATE, &[4, kind, 0, 0, 0, 0])? as u32;
            let mut table = state.descriptors.lock();
            let Some(fd) = (0..1000).find(|fd| !table.contains_key(fd)) else {
                drop(table);
                p.close_handle(h)?;
                return Err(Error::LIMIT);
            };
            table.insert(fd, h);
            drop(table);
            if a[1] & 2048 != 0 {
                state.nonblock.lock().insert(fd);
            }
            if a[1] & 0x80000 != 0 {
                state.cloexec.lock().insert(fd);
            }
            Ok(fd)
        }
        203 => {
            if a[2] < 16 {
                return Err(Error::INVALID);
            }
            let mut raw = [0; 16];
            copy_from_user(&mut raw, a[1] as usize)?;
            let addr = super::net::from_sockaddr(&inet::decode(raw).ok_or(Error::INVALID)?)?;
            let dl = if state.nonblock.lock().contains(&a[0]) {
                0
            } else {
                u64::MAX
            };
            super::net::connect_addr(handle(a[0])?, addr, dl)
        }
        // glibc requires IP_RECVERR for DNS. The native UDP stack already
        // reports peer errors on connected sockets, without an ancillary queue.
        208 if a[1] == 0 && a[2] == 11 && a[4] >= 4 => {
            let sock = p.get::<crate::net::Socket>(handle(a[0])?, 0)?;
            if sock.kind() != yarixos_net::Kind::Udp {
                return Err(Error::UNSUPPORTED);
            }
            let mut value = [0; 4];
            copy_from_user(&mut value, a[3] as usize)?;
            if i32::from_ne_bytes(value) == 0 {
                return Err(Error::UNSUPPORTED);
            }
            Ok(0)
        }
        204 | 205 | 209 if p.get::<crate::net::Socket>(handle(a[0])?, 0).is_ok() => {
            let sock = p.get::<crate::net::Socket>(handle(a[0])?, 0)?;
            let info = crate::net::with(|st, _| st.socket_info(sock.id()))
                .ok_or(Error::NET_DOWN)?
                .map_err(super::net::map_err)?;
            let mut len = [0; 4];
            let (ptr, size) = if n == 209 { (a[3], a[4]) } else { (a[1], a[2]) };
            copy_from_user(&mut len, size as usize)?;
            let max = u32::from_ne_bytes(len) as usize;
            if n == 209 {
                if a[1] != 1 || a[2] != 4 {
                    return Err(Error::UNSUPPORTED);
                }
                let err = info
                    .error
                    .map_or(0, |e| -convert(super::net::map_err(e)) as i32);
                copy_to_user(ptr as usize, &err.to_ne_bytes()[..max.min(4)])?;
                copy_to_user(size as usize, &(max.min(4) as u32).to_ne_bytes())?;
            } else {
                let addr = if n == 204 {
                    info.local
                } else {
                    info.remote.ok_or(Error::NOT_CONNECTED)?
                };
                copy_to_user(
                    ptr as usize,
                    &inet::encode(super::net::to_sockaddr(addr))[..max.min(16)],
                )?;
                copy_to_user(size as usize, &16u32.to_ne_bytes())?;
            }
            Ok(0)
        }
        204 => {
            let ch=p.get::<crate::object::channel::Channel>(handle(a[0])?,0)?;
            if !matches!(*ch.local.lock(),Some(crate::object::channel::Local::Connected(_))) {return Err(Error::UNSUPPORTED)}
            let mut len=[0;4];
            copy_from_user(&mut len,a[2] as usize)?;
            copy_to_user(a[1] as usize,&1u16.to_ne_bytes()[..u32::from_ne_bytes(len).min(2) as usize])?;
            copy_to_user(a[2] as usize,&2u32.to_ne_bytes())?;
            Ok(0)
        }
        211 | 212 => {
            let send = n == 211;
            if a[2] & !(0x40000000 | 0x4000 | 0x40) != 0 { return Err(Error::UNSUPPORTED) }
            use crate::object::channel::{Channel,Local,Message};
            let ch=p.get::<Channel>(handle(a[0])?,if send {rights::WRITE}else{rights::READ})?;
            let control=local::names::Control::parse(a[1] as usize,send,|p,b|copy_from_user(b,p).map_err(convert))
                .map_err(|e|if e == -14 {Error::FAULT} else {Error::INVALID})?;
            let (ptr,len)=local::names::message_span(a[1] as usize,send,
                |p,b|copy_from_user(b,p).map_err(convert),|p,b|copy_to_user(p,b).map_err(convert))
                .map_err(|e|if e == -14 {Error::FAULT} else {Error::UNSUPPORTED})?;
            if len==0 { return Ok(0) }
            // Wait before inspecting the head message. A byte-only read that
            // slept first would miss the ancillary data on wakeup.
            if (control.file.is_some() || !send) && a[2]&0x40==0 && !state.nonblock.lock().contains(&a[0]) {
                let e = p.handle(handle(a[0])?)?;
                e.require(rights::WAIT)?;
                let ready = e.obj.signals().ok_or(Error::WRONG_TYPE)?;
                let mask = if send { yarixos_abi::signals::WRITABLE } else { yarixos_abi::signals::READABLE };
                if !matches!(crate::object::signal::wait(
                    &[(ready, mask | yarixos_abi::signals::PEER_CLOSED)], None, proc::current_should_stop
                ), crate::object::signal::WaitOutcome::Satisfied) { return Err(Error::CANCELED); }
            }
            let transferable = |entry: &crate::object::HandleEntry| {
                crate::object::downcast_ref::<fs::File>(&entry.obj).is_some()
                    || crate::object::downcast_ref::<Channel>(&entry.obj).is_some_and(Channel::is_terminal)
                    || crate::object::downcast_ref::<fs::console::Console>(&entry.obj).is_some()
            };
            if let Some(source)=control.file {
                if !matches!(*ch.local.lock(),Some(Local::Connected(_))) {return Err(Error::BAD_STATE)}
                let entry=p.handle(handle(source as u64)?)?;
                entry.require(rights::TRANSFER|rights::DUPLICATE)?;
                if !transferable(&entry){return Err(Error::UNSUPPORTED)}
                let mut byte=alloc::vec![0];
                copy_from_user(&mut byte,ptr)?;
                let mut msg=Message::new(byte,alloc::vec![entry],Some(p.charge.clone()))?;
                msg.charge_handles(1)?;
                let tail = if len > 1 {
                    let n = len.min(yarixos_abi::limits::MSG_BYTES_MAX) - 1;
                    let mut data = alloc::vec::Vec::new();
                    data.try_reserve_exact(n).map_err(|_| Error::NO_MEMORY)?;
                    data.resize(n, 0);
                    copy_from_user(&mut data, ptr.checked_add(1).ok_or(Error::FAULT)?)?;
                    Some(Message::new(data, alloc::vec![], Some(p.charge.clone()))?)
                } else { None };
                return ch.write_stream(msg, tail).map(|n| n as u64).map_err(|(e,_)| e)
            }
            if !send && matches!(*ch.local.lock(),Some(Local::Connected(_))) {
                match ch.read_if(|bytes,handles| if bytes==1 && handles==1 {Ok(())} else {Err(Error::WRONG_TYPE)}) {
                    Ok(msg)=>{
                        let entry=&msg.handles[0];
                        if !transferable(&entry){return Err(Error::WRONG_TYPE)}
                        copy_to_user(ptr,msg.remaining())?;
                        let received=if control.fits(){add_fd(entry.obj.clone(),entry.rights).ok()}else{None};
                        if control.deliver(received.map(|v|v as u32),|addr,data|copy_to_user(addr,data).map_err(convert)).is_err(){
                            if let Some(fd)=received {let _=close_fd(fd);}
                            return Err(Error::FAULT)
                        }
                        if let Some(fd)=received {
                            if a[2]&0x40000000!=0 {state.cloexec.lock().insert(fd);}
                        }
                        return Ok(1)
                    }
                    Err(Error::WRONG_TYPE | Error::SHOULD_WAIT | Error::PEER_CLOSED)=>(),
                    Err(e)=>return Err(e),
                }
            }
            transfer(send,a[0],ptr as u64,len as u64,a[2]&0x40!=0)
        }
        207 if a[4] != 0 && a[3] & !0x40 == 0 => {
            let sock = p.get::<crate::net::Socket>(handle(a[0])?, 0)?;
            let info = crate::net::with(|st, _| st.socket_info(sock.id()))
                .ok_or(Error::NET_DOWN)?
                .map_err(super::net::map_err)?;
            let peer = info.remote.ok_or(Error::NOT_CONNECTED)?;
            let mut len = [0; 4];
            copy_from_user(&mut len, a[5] as usize)?;
            let count = transfer(false, a[0], a[1], a[2], a[3] & 0x40 != 0)?;
            copy_to_user(
                a[4] as usize,
                &inet::encode(super::net::to_sockaddr(peer))
                    [..u32::from_ne_bytes(len).min(16) as usize],
            )?;
            copy_to_user(a[5] as usize, &16u32.to_ne_bytes())?;
            Ok(count)
        }
        206 | 207 if a[3] & !(0x4000|0x40) == 0 && a[4] == 0 && a[5] == 0 => {
            if p.get::<crate::net::Socket>(handle(a[0])?,0).is_err() {
                p.get::<crate::object::channel::Channel>(handle(a[0])?, 0)?;
            }
            transfer(n == 206, a[0], a[1], a[2],a[3]&0x40!=0)
        }
        19 => {
            if a[1] & !(1 | 2048 | 0x80000) != 0 { return Err(Error::INVALID) }
            let count = eventfd::Counter::new(a[0] as u32, a[1] & 1 != 0);
            let event = EventFd {
                id: crate::object::new_koid(),
                ready: crate::object::SignalState::new(count.signals()),
                count: crate::sync::SpinLock::new(count),
            };
            let fd = add_fd(alloc::sync::Arc::new(event), rights::BASIC | rights::READ | rights::WRITE)?;
            if a[1] & 2048 != 0 { state.nonblock.lock().insert(fd); }
            if a[1] & 0x80000 != 0 { state.cloexec.lock().insert(fd); }
            Ok(fd)
        }
        59 | 199 => {
            // pipe2 exposes one-way ends. AF_UNIX socketpair exposes both directions.
            let (out, flags, left, right) = if n == 59 {
                (a[0], a[1], rights::READ, rights::WRITE)
            } else {
                if a[0] != 1 || !matches!(a[1] & 15, 1 | 2 | 5) || a[2] != 0 {
                    return Err(Error::UNSUPPORTED);
                }
                let rw = rights::READ | rights::WRITE;
                (a[3], a[1] & !15, rw, rw)
            };
            if flags & !(0x80000 | 2048) != 0 {
                return Err(Error::INVALID);
            }
            let (rx, tx) = crate::object::channel::Channel::with_terminal(false);
            if n == 199 {
                use crate::object::channel::Local;
                *rx.local.lock() = Some(Local::Connected(p.pid()));
                *tx.local.lock() = Some(Local::Connected(p.pid()));
            }
            let r = add_fd(rx, rights::BASIC | left)?;
            let w = match add_fd(tx, rights::BASIC | right) {
                Ok(fd) => fd,
                Err(e) => {
                    close_fd(r)?;
                    return Err(e);
                }
            };
            if flags & 2048 != 0 {
                state.nonblock.lock().extend([r, w]);
            }
            if flags & 0x80000 != 0 {
                state.cloexec.lock().extend([r, w]);
            }
            let mut bytes = [0; 8];
            bytes[..4].copy_from_slice(&(r as u32).to_ne_bytes());
            bytes[4..].copy_from_slice(&(w as u32).to_ne_bytes());
            if let Err(e) = copy_to_user(out as usize, &bytes) {
                close_fd(r)?;
                close_fd(w)?;
                return Err(e);
            }
            Ok(0)
        }
        73 | 0x59580003 => {
            if a[1] > 1064 {
                return Err(Error::INVALID);
            }
            let mut arr = alloc::vec![0u8;a[1] as usize*8];
            copy_from_user(&mut arr, a[0] as usize)?;
            let mut objects = alloc::vec::Vec::new();
            for e in arr.chunks_exact_mut(8) {
                let fd = i32::from_le_bytes(e[..4].try_into().unwrap());
                let obj = if fd < 0 {
                    None
                } else {
                    handle(fd as u64)
                        .and_then(|h| p.handle(h))
                        .ok()
                        .map(|h| h.obj.clone())
                };
                objects.push(obj);
            }
            let mut pairs = alloc::vec::Vec::new();
            for (e, obj) in arr.chunks_exact(8).zip(&objects) {
                if let Some(s) = obj.as_ref().and_then(|o| o.signals()) {
                    let events = i16::from_le_bytes([e[4], e[5]]);
                    let mask = (if events & 1 != 0 {
                        yarixos_abi::signals::READABLE
                    } else {
                        0
                    }) | (if events & 4 != 0 {
                        yarixos_abi::signals::WRITABLE
                    } else {
                        0
                    }) | yarixos_abi::signals::PEER_CLOSED;
                    pairs.push((s, mask));
                }
            }
            let deadline = if a[2] == 0 {
                None
            } else {
                let mut t = [0; 16];
                copy_from_user(&mut t, a[2] as usize)?;
                let sec = i64::from_le_bytes(t[..8].try_into().unwrap());
                let ns = i64::from_le_bytes(t[8..].try_into().unwrap());
                if sec < 0 || !(0..1_000_000_000).contains(&ns) {
                    return Err(Error::INVALID);
                }
                Some(crate::time::Instant::from_nanos(
                    crate::time::Instant::now()
                        .as_nanos()
                        .saturating_add((sec as u64).saturating_mul(1_000_000_000))
                        .saturating_add(ns as u64),
                ))
            };
            use crate::object::KernelObject;
            let control = resize();
            if let Some(signal) = control.as_ref().and_then(|ch| ch.signals()) {
                pairs.push((signal, yarixos_abi::signals::READABLE));
            }
            loop {
                if control.is_some() && update_size() { return Ok(0x5958); }
                let mut ready = 0;
                for (e, obj) in arr.chunks_exact_mut(8).zip(&objects) {
                    let fd = i32::from_le_bytes(e[..4].try_into().unwrap());
                    let events = i16::from_le_bytes([e[4], e[5]]);
                    let r = if fd < 0 {
                        0
                    } else if let Some(o) = obj {
                        if let Some(s) = o.signals() {
                            let v = s.get();
                            (if v & yarixos_abi::signals::READABLE != 0 {
                                events & 1
                            } else {
                                0
                            }) | (if v & yarixos_abi::signals::WRITABLE != 0 {
                                events & 4
                            } else {
                                0
                            }) | (if v & yarixos_abi::signals::PEER_CLOSED != 0 {
                                16
                            } else {
                                0
                            })
                        } else {
                            events & 5
                        }
                    } else {
                        32
                    };
                    e[6..].copy_from_slice(&r.to_le_bytes());
                    if r != 0 {
                        ready += 1;
                    }
                }
                if ready != 0 || deadline.is_some_and(|d| d <= crate::time::Instant::now()) {
                    copy_to_user(a[0] as usize, &arr)?;
                    return Ok(ready);
                }
                if matches!(
                    crate::object::signal::wait(&pairs, deadline, proc::current_should_stop),
                    crate::object::signal::WaitOutcome::Canceled
                ) {
                    return Err(Error::CANCELED);
                }
            }
        }
        134 => {
            if !(1..=64).contains(&a[0]) || a[3] != 8 || (a[1] != 0 && matches!(a[0], 9 | 19)) {
                return Err(Error::INVALID);
            }
            let mut action = [0; 32];
            if a[1] != 0 {
                copy_from_user(&mut action, a[1] as usize)?;
            }
            let old = state.signals.lock().get(&a[0]).copied().unwrap_or([0; 32]);
            if a[2] != 0 {
                copy_to_user(a[2] as usize, &old)?;
            }
            if a[1] != 0 {
                state.signals.lock().insert(a[0], action);
            }
            Ok(0)
        }
        261 if a[0] == 0 && a[1] == 3 && a[2] == 0 => {
            let mut buf = [0xff; 16];
            buf[..8].copy_from_slice(&(limits::MAIN_STACK_SIZE as u64).to_le_bytes());
            if a[3] != 0 {
                copy_to_user(a[3] as usize, &buf)?;
            }
            Ok(0)
        }
        169 => {
            if a[0] != 0 {
                let ns = crate::drivers::rtc::wall_ns().ok_or(Error::UNSUPPORTED)?;
                let mut tv = [0; 16];
                tv[..8].copy_from_slice(&(ns / 1_000_000_000).to_le_bytes());
                tv[8..].copy_from_slice(&((ns % 1_000_000_000) / 1000).to_le_bytes());
                copy_to_user(a[0] as usize, &tv)?;
            }
            if a[1] != 0 { copy_to_user(a[1] as usize, &[0; 8])?; }
            Ok(0)
        }
        123 => {
            let tid = proc::current_thread().ok_or(Error::BAD_STATE)?.tid();
            if ![0, tid, p.pid()].contains(&a[0]) { return Ok((-3i64) as u64); }
            if a[1] < 8 || a[1] % 8 != 0 { return Err(Error::INVALID); }
            let mut mask = 0u64;
            for cpu in crate::percpu::online_cpus() {
                mask |= 1u64.checked_shl(cpu.id() as u32).ok_or(Error::INVALID)?;
            }
            copy_to_user(a[2] as usize, &mask.to_ne_bytes())?;
            Ok(8)
        }
        124 => {
            crate::sched::yield_now();
            Ok(0)
        }
        168 => {
            let cpu = crate::percpu::id() as u32;
            if a[0] != 0 { copy_to_user(a[0] as usize, &cpu.to_ne_bytes())?; }
            if a[1] != 0 { copy_to_user(a[1] as usize, &0u32.to_ne_bytes())?; }
            Ok(0)
        }
        114 => {
            if !matches!(a[0], 0 | 1 | 4..=7) { return Err(Error::INVALID); }
            let ns = if matches!(a[0], 0 | 5) { 1_000_000_000u64 } else {
                1_000_000_000u64.div_ceil(crate::time::frequency())
            };
            if a[1] != 0 {
                let mut buf = [0;16];
                buf[..8].copy_from_slice(&(ns / 1_000_000_000).to_ne_bytes());
                buf[8..].copy_from_slice(&(ns % 1_000_000_000).to_ne_bytes());
                copy_to_user(a[1] as usize,&buf)?;
            }
            Ok(0)
        }
        101 | 115 => {
            // nanosleep and clock_nanosleep share the 64-bit Linux timespec.
            let (clock, flags, ptr) = if n == 101 { (1, 0, a[0]) } else { (a[0], a[1], a[2]) };
            if !matches!(clock, 0 | 1 | 7) || flags > 1 { return Err(Error::INVALID); }
            let mut bytes = [0; 16];
            copy_from_user(&mut bytes, ptr as usize)?;
            let sec = i64::from_le_bytes(bytes[..8].try_into().unwrap());
            let sub = u64::from_le_bytes(bytes[8..].try_into().unwrap());
            if sec < 0 || sub >= 1_000_000_000 { return Err(Error::INVALID); }
            let ns = (sec as u64).saturating_mul(1_000_000_000).saturating_add(sub);
            let now = crate::time::now_ns();
            let base = match (flags, clock) {
                (0, _) => 0,
                (_, 0) => crate::drivers::rtc::wall_ns().ok_or(Error::UNSUPPORTED)?,
                _ => now,
            };
            let delay = ns.saturating_sub(base).min(i64::MAX as u64);
            // A killed Linux task must be able to leave a long sleep immediately.
            let end = crate::time::Instant::from_nanos(now.saturating_add(delay));
            match crate::object::signal::wait(&[], Some(end), proc::current_should_stop) {
                crate::object::signal::WaitOutcome::Canceled => Err(Error::CANCELED),
                _ => Ok(0),
            }
        }
        113 => {
            let ns = match a[0] {
                0 | 5 => crate::drivers::rtc::wall_ns().ok_or(Error::UNSUPPORTED)?,
                1 | 4 | 6 | 7 => crate::time::Instant::now().as_nanos(),
                _ => return Err(Error::INVALID),
            };
            let mut buf = [0; 16];
            buf[..8].copy_from_slice(&(ns / 1_000_000_000).to_le_bytes());
            buf[8..].copy_from_slice(&(ns % 1_000_000_000).to_le_bytes());
            copy_to_user(a[1] as usize, &buf).map(|_| 0)
        }
        166 => Ok(state
            .umask
            .swap((a[0] & 0o777) as u32, core::sync::atomic::Ordering::Relaxed)
            as u64),
        // utimensat. YarixFS records mtime, with no independent atime.
        88 => {
            if a[3] != 0 { return Err(Error::UNSUPPORTED); }
            let now = || crate::drivers::rtc::wall_ns().unwrap_or_else(crate::time::now_ns);
            let modified = if a[2] == 0 { Some(now()) } else {
                let mut bytes = [0; 32];
                copy_from_user(&mut bytes, a[2] as usize)?;
                let sec = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
                match u64::from_le_bytes(bytes[24..].try_into().unwrap()) {
                    1073741822 => None,
                    1073741823 => Some(now()),
                    ns if ns < 1_000_000_000 => Some(sec.checked_mul(1_000_000_000)
                        .and_then(|v| v.checked_add(ns)).ok_or(Error::INVALID)?),
                    _ => return Err(Error::INVALID),
                }
            };
            if a[1] == 0 {
                p.get::<fs::File>(handle(a[0])?, rights::WRITE)?.node().set_times(None, modified)?;
            } else {
                fs::OpenNode::new(&path(a[0],a[1])?)?.set_times(None, modified)?;
            }
            Ok(0)
        }
        34 => fs::ops::mkdir_mode(
            &path(a[0], a[1])?,
            (a[2] & 0o777 & !u64::from(state.umask.load(core::sync::atomic::Ordering::Relaxed)))
                as u16,
        )
        .map(|_| 0),
        54 | 55 => {
            let id = |v: u64| (v as u32 != u32::MAX).then_some(v as u32);
            if n == 54 {
                if a[4] != 0 {
                    return Err(Error::INVALID);
                }
                fs::OpenNode::new(&path(a[0], a[1])?)?.chown(id(a[2]), id(a[3]))?;
            } else {
                p.get::<fs::File>(handle(a[0])?, 0)?.node().chown(id(a[1]), id(a[2]))?;
            }
            Ok(0)
        }
        52 => p
            .get::<fs::File>(handle(a[0])?, 0)?
            .node()
            .chmod((a[1] & 0o3777) as u16)
            .map(|_| 0),
        53 => fs::ops::chmod(&path(a[0], a[1])?, (a[2] & 0o3777) as u16)
            .map(|_| 0),
        35 => {
            let path = path(a[0], a[1])?;
            match a[2] {
                0 => fs::ops::unlink(&path),
                512 => fs::ops::rmdir(&path),
                _ => Err(Error::INVALID),
            }
            .map(|_| 0)
        }
        38 | 276 if n == 38 || a[4] <= 1 => fs::ops::rename_mode(
            &path(a[0], a[1])?,
            &path(a[2], a[3])?,
            n == 276 && a[4] == 1,
        )
        .map(|_| 0),
        32 => flock(p.get::<fs::File>(handle(a[0])?, 0)?, a[1]),
        46 => p
            .get::<fs::File>(handle(a[0])?, rights::WRITE)?
            .node()
            .truncate(a[1])
            .map(|_| 0),
        62 => p
            .get::<fs::File>(handle(a[0])?, 0)?
            .seek(a[1] as i64, a[2] as u32),
        82 | 83 => {
            p.get::<fs::File>(handle(a[0])?, 0)?;
            fs::sync_all().map(|_| 0)
        }
        48 => {
            let name = path(a[0], a[1])?;
            let mode = a[2];
            if mode & !7 != 0 { return Err(Error::INVALID); }
            let stat = if matches!(name.as_str(), "/dev/tty" | "/dev/console" | "/dev/ptmx" | "/dev/null" | "/dev/urandom") {
                crate::linux_statx::tty_stat()
            } else if let Some(file) = proc_snapshot(&name) {
                file.stat()?
            } else {
                fs::ops::stat(&name)?
            };
            let bits = if name.starts_with("/linux/bin/") {
                stat.mode | 0o111
            } else {
                stat.mode
            };
            if name.starts_with("/data/") {
                fs::OpenNode::new(&name)?.check(mode as u16)?;
                return Ok(0);
            }
            if !yarix_fs::permissions::allowed(
                crate::proc::caller_uid(),
                stat.uid,
                stat.gid,
                bits as u16,
                stat.kind == yarixos_abi::fs::KIND_DIR,
                mode as u16,
            ) {
                return Ok((-13i64) as u64);
            }
            Ok(0)
        }
        56 => {
            let path = path(a[0], a[1])?;
            proc::current().sandbox.linux_open(&path,a[2]).map_err(Error)?;
            use yarixos_abi::fs as vf;
            let mut flags = match a[2] & 3 {
                0 => vf::READ,
                1 => vf::WRITE,
                2 => vf::READ | vf::WRITE,
                _ => return Err(Error::INVALID),
            };
            for (linux, native) in [
                (64, vf::CREATE),
                (128, vf::EXCL),
                (512, vf::TRUNC),
                (1024, vf::APPEND),
                (0x4000, vf::DIRECTORY),
            ] {
                if a[2] & linux != 0 {
                    flags |= native;
                }
            }
            let open_fd = |file: crate::object::ObjRef, rights| {
                let fd = add_fd(file, rights)?;
                if a[2] & 0x80000 != 0 {
                    state.cloexec.lock().insert(fd);
                }
                Ok(fd)
            };
            if path == "/dev/ptmx" || path.starts_with("/dev/pts/") {
                use crate::object::channel::Channel;
                if a[2] & 3 != 2 || flags & vf::DIRECTORY != 0 { return Err(Error::INVALID); }
                let ch = if path == "/dev/ptmx" {
                    let (master, slave) = Channel::with_terminal(true);
                    super::fs::pts::publish(&master, &slave)?;
                    master
                } else {
                    super::fs::pts::open(path[9..].parse().map_err(|_| Error::NOT_FOUND)?)?
                };
                let fd = open_fd(ch, rights::BASIC | rights::READ | rights::WRITE)?;
                if a[2] & 2048 != 0 { state.nonblock.lock().insert(fd); }
                return Ok(fd);
            }
            if matches!(path.as_str(), "/dev/tty" | "/dev/console") {
                if flags & vf::DIRECTORY != 0 { return Err(Error::NOT_DIR); }
                let [input, output] = *state.tty_io.lock();
                let mode = a[2] & 3;
                if (mode != 1 && input == 0) || (mode != 0 && output == 0) {
                    return Ok((-6i64) as u64); // ENXIO: no controlling terminal
                }
                let e = p.handle(if mode == 1 { output } else { input })?;
                let mut rights = e.rights;
                if mode == 0 { rights &= !rights::WRITE; }
                if mode == 1 { rights &= !rights::READ; }
                let fd = open_fd(e.obj.clone(), rights)?;
                if mode == 2 { state.tty_duplex.lock().insert(fd); }
                if a[2] & 2048 != 0 { state.nonblock.lock().insert(fd); }
                return Ok(fd);
            }
            if matches!(path.as_str(), "/dev/null" | "/dev/urandom") {
                if flags & vf::DIRECTORY != 0 {
                    return Err(Error::NOT_DIR);
                }
                let mut r = rights::BASIC;
                if flags & vf::READ != 0 {
                    r |= rights::READ;
                }
                if flags & vf::WRITE != 0 {
                    r |= rights::WRITE;
                }
                let file = fs::File::new(alloc::sync::Arc::new(ByteDevice { random: path == "/dev/urandom" }));
                return open_fd(file, r);
            }
            if let Some(file) = proc_snapshot(&path) {
                if flags & vf::DIRECTORY != 0 {
                    return Err(Error::NOT_DIR);
                }
                if flags & (vf::WRITE | vf::TRUNC) != 0 {
                    return Err(Error::READ_ONLY);
                }
                if flags & (vf::CREATE | vf::EXCL) == vf::CREATE | vf::EXCL {
                    return Err(Error::ALREADY_EXISTS);
                }
                return open_fd(file, rights::BASIC | rights::READ);
            }
            let (file, r) = fs::ops::open_mode(
                &path,
                flags,
                (a[3] & 0o777 & !u64::from(state.umask.load(core::sync::atomic::Ordering::Relaxed)))
                    as u16,
            )?;
            open_fd(file, r)
        }
        57 => {
            if state.epolls.lock().remove(&a[0]).is_some() {
                return Ok(0);
            }
            close_fd(a[0])?;
            Ok(0)
        }
        63 | 64 => transfer(n == 64, a[0], a[1], a[2],false),
        65 | 66 => {
            if a[2] > 1024 {
                return Err(Error::INVALID);
            }
            let mut total = 0;
            for i in 0..a[2] {
                let mut v = [0; 16];
                copy_from_user(
                    &mut v,
                    a[1].checked_add(i * 16).ok_or(Error::FAULT)? as usize,
                )?;
                let len = u64::from_le_bytes(v[8..].try_into().unwrap());
                if len == 0 { continue; }
                let bytes = match transfer(n == 66, a[0],
                    u64::from_le_bytes(v[..8].try_into().unwrap()), len, total != 0) {
                    Ok(bytes) => bytes,
                    Err(_) if total != 0 => break,
                    Err(e) => return Err(e),
                };
                total += bytes;
                if bytes < len {
                    break;
                }
            }
            Ok(total)
        }
        78 => {
            let name = path(a[0], a[1])?;
            let Some(number) = name.strip_prefix("/proc/self/fd/") else {
                if proc_snapshot(&name).is_none() && !matches!(name.as_str(), "/dev" | "/dev/tty" | "/dev/console" | "/dev/pts" | "/dev/ptmx" | "/dev/null" | "/dev/urandom") {
                    fs::ops::stat(&name)?;
                }
                return Err(Error::INVALID); // Existing non-symlink.
            };
            let fd = number.parse::<u64>()
                .map_err(|_| Error::NOT_FOUND)?;
            if a[3] == 0 {
                return Err(Error::INVALID);
            }
            let e = p.handle(handle(fd)?).map_err(|_| Error::NOT_FOUND)?;
            let target = if let Some(file) = crate::object::downcast_ref::<fs::File>(&e.obj) {
                file.opened_path.clone()
            } else if crate::object::downcast_ref::<fs::console::Console>(&e.obj).is_some() {
                "/dev/console".into()
            } else if let Some(ch) =
                crate::object::downcast_ref::<crate::object::channel::Channel>(&e.obj)
            {
                if ch.is_terminal() {
                    "/dev/console".into()
                } else {
                    alloc::format!("pipe:[{}]", e.obj.koid())
                }
            } else {
                return Err(Error::INVALID);
            };
            if target.is_empty() {
                return Err(Error::NOT_FOUND);
            }
            let len = target.len().min(a[3] as usize);
            copy_to_user(a[2] as usize, &target.as_bytes()[..len])?;
            Ok(len as u64)
        }
        160 => {
            // Linux utsname has six consecutive 65-byte NUL-terminated fields.
            let mut buf = [0u8; 390];
            for (slot, value) in buf
                .chunks_exact_mut(65)
                .zip(["Linux", HOSTNAME, RELEASE, "YarixOS", "aarch64", "(none)"])
            {
                let count = value.len().min(64);
                slot[..count].copy_from_slice(&value.as_bytes()[..count]);
            }
            copy_to_user(a[0] as usize, &buf).map(|_| 0)
        }
        179 => {
            // Linux LP64 sysinfo. Memory counts are pages, scaled by mem_unit.
            let frames = crate::mm::frame::stats();
            let mut buf = [0u8; 112];
            buf[..8].copy_from_slice(&(crate::time::now_ns() / 1_000_000_000).to_le_bytes());
            buf[32..40].copy_from_slice(&(frames.managed_pages as u64).to_le_bytes());
            buf[40..48].copy_from_slice(&(frames.free_pages as u64).to_le_bytes());
            let processes = crate::proc::live_processes().min(u16::MAX as usize) as u16;
            buf[80..82].copy_from_slice(&processes.to_le_bytes());
            buf[104..108].copy_from_slice(&(crate::mm::PAGE_SIZE as u32).to_le_bytes());
            copy_to_user(a[0] as usize, &buf).map(|_| 0)
        }
        79 | 80 | 291 => {
            let flags = if n == 291 { a[2] } else { a[3] };
            if n == 291 && !crate::linux_statx::valid(flags, a[3]) { return Err(Error::INVALID); }
            let mut first = [1];
            if n != 80 && flags & 0x1000 != 0 && a[1] != 0 {
                copy_from_user(&mut first, a[1] as usize)?;
            }
            let empty_fd = n != 80 && flags & 0x1000 != 0 && (a[1] == 0 || first[0] == 0);
            let stat = if n != 80 && !empty_fd {
                let name = path(a[0], a[1])?;
                p.sandbox.linux_open(&name,0).map_err(Error)?;
                if matches!(name.as_str(), "/dev/null" | "/dev/urandom") {
                    crate::linux_statx::byte_device(name == "/dev/urandom")
                } else if matches!(name.as_str(), "/dev/tty" | "/dev/console") {
                    crate::linux_statx::tty_stat()
                } else if let Some(file) = proc_snapshot(&name) {
                    file.stat()?
                } else {
                    let mut stat = fs::ops::stat(&name)?;
                    if local::is_socket(&name) { stat.mode |= 0o140000; }
                    if name.starts_with("/linux/bin/") {
                        stat.mode |= 0o111;
                    }
                    stat
                }
            } else if empty_fd && a[0] as i32 == -100 {
                let cwd = state.cwd.lock();
                p.sandbox.linux_open(&cwd,0).map_err(Error)?;
                fs::ops::stat(&cwd)?
            } else {
                let h = handle(a[0])?;
                let e = p.handle(h)?;
                if crate::object::downcast_ref::<crate::object::channel::Channel>(&e.obj).is_some_and(|c| c.is_terminal())
                    || crate::object::downcast_ref::<fs::console::Console>(&e.obj).is_some() {
                    crate::linux_statx::tty_stat()
                } else { p.get::<fs::File>(h, 0)?.stat()? }
            };
            if n == 291 {
                return copy_to_user(a[4] as usize, &crate::linux_statx::encode(&stat)).map(|_| 0);
            }
            let mut buf = [0u8; 128];
            buf[..8].copy_from_slice(&(stat.fs_id as u64).to_le_bytes());
            buf[8..16].copy_from_slice(&stat.ino.to_le_bytes());
            let mode = stat.mode
                | match stat.kind { yarixos_abi::fs::KIND_DIR => 0o040000, yarixos_abi::fs::KIND_DEVICE => 0o020000, _ => 0o100000 };
            buf[16..20].copy_from_slice(&mode.to_le_bytes());
            buf[20..24].copy_from_slice(&stat.nlink.to_le_bytes());
            buf[24..28].copy_from_slice(&stat.uid.to_le_bytes());
            buf[28..32].copy_from_slice(&stat.gid.to_le_bytes());
            if let Some((major, minor)) = crate::linux_statx::rdev(&stat) {
                buf[32..40].copy_from_slice(&u64::from(major << 8 | minor).to_le_bytes());
            }
            buf[48..56].copy_from_slice(&stat.size.to_le_bytes());
            buf[56..60].copy_from_slice(&4096u32.to_le_bytes());
            buf[64..72].copy_from_slice(&stat.alloc_bytes.div_ceil(512).to_le_bytes());
            buf[88..96].copy_from_slice(&(stat.mtime / 1_000_000_000).to_le_bytes());
            copy_to_user(a[if n == 79 { 2 } else { 1 }] as usize, &buf).map(|_| 0)
        }
        61 => {
            let f = p.get::<fs::File>(handle(a[0])?, rights::READ)?;
            let mut out = alloc::vec::Vec::new();
            let max = (a[2] as usize).min(32768);
            while out.len() + 280 <= max {
                let mut e = [yarixos_abi::DirEntry::empty()];
                if f.readdir(&mut e)? == 0 {
                    break;
                }
                let e = &e[0];
                let len = (20 + e.name_len as usize).next_multiple_of(8);
                let off = out.len();
                out.resize(off + len, 0);
                out[off..off + 8].copy_from_slice(&1u64.to_le_bytes());
                out[off + 16..off + 18].copy_from_slice(&(len as u16).to_le_bytes());
                out[off + 18] = if e.kind == yarixos_abi::fs::KIND_DIR {
                    4
                } else {
                    8
                };
                out[off + 19..off + 19 + e.name_len as usize]
                    .copy_from_slice(&e.name[..e.name_len as usize]);
            }
            if max < 280 {
                return Err(Error::INVALID);
            }
            copy_to_user(a[1] as usize, &out)?;
            Ok(out.len() as u64)
        }
        93 => super::handlers::call(sys::THREAD_EXIT, &[a[0] & 255, 0, 0, 0, 0, 0]),
        94 => super::handlers::call(sys::PROCESS_EXIT, &[a[0] & 255, 0, 0, 0, 0, 0]),
        96 | 178 => {
            let t = proc::current_thread().ok_or(Error::BAD_STATE)?;
            if n == 96 {
                t.linux_clear_tid
                    .store(a[0], core::sync::atomic::Ordering::Relaxed);
            }
            Ok(t.tid())
        }
        129 => {
            let pid = a[0] as i32;
            if pid > 0 { proc::signal(pid as u64, a[1]).map(|_| 0) }
            else if pid == -1 { Err(Error::UNSUPPORTED) }
            else {
                let group = if pid == 0 { p.group() } else { pid.unsigned_abs() as u64 };
                let mut result = Err(Error::NOT_FOUND);
                for peer in proc::all_processes() {
                    if peer.pid() != p.pid() && peer.group() == group && !peer.is_terminated() {
                        let sent = proc::signal(peer.pid(), a[1]);
                        if result.is_err() { result = sent; }
                    }
                }
                result.map(|_| 0)
            }
        }
        436 => {
            let (first, last, flags) = (a[0] as u32 as u64, a[1] as u32 as u64, a[2] as u32);
            if first > last || !matches!(flags, 0 | 4) { return Err(Error::INVALID); }
            let fds: alloc::vec::Vec<_> = state.descriptors.lock().range(first..=last)
                .map(|(&fd, _)| fd).collect();
            if flags == 4 {
                state.cloexec.lock().extend(fds);
            } else {
                for fd in fds { let _ = close_fd(fd); }
            }
            Ok(0)
        }
        156 => {
            let target = if a[0] == 0 { p.clone() } else { proc::find(a[0]).ok_or(Error::NOT_FOUND)? };
            Ok(target.sid.load(core::sync::atomic::Ordering::Acquire))
        }
        157 => {
            let sid = p.new_session()?;
            *state.foreground.lock() = alloc::sync::Arc::new(core::sync::atomic::AtomicU64::new(sid));
            *state.tty_io.lock() = [0; 2];
            Ok(sid)
        }
        154 => {
            let target = if a[0] == 0 || a[0] == p.pid() { p.clone() } else {
                let child = proc::find(a[0]).ok_or(Error::NOT_FOUND)?;
                if child.parent_pid() != p.pid() || child.sid.load(core::sync::atomic::Ordering::Acquire)
                    != p.sid.load(core::sync::atomic::Ordering::Acquire) { return Err(Error::ACCESS); }
                child
            };
            target.set_group(a[1])?;
            Ok(0)
        }
        155 => if a[0] == 0 { Ok(p.group()) } else {
            Ok(proc::find(a[0]).ok_or(Error::NOT_FOUND)?.group())
        },
        172 => Ok(p.pid()),
        173 => Ok(p.visible_parent()),
        158 => {
            if (a[0] as i32) < 0 {
                return Err(Error::INVALID);
            }
            let groups = crate::accounts::memberships(
                crate::proc::caller_uid(),
                fs::secret_volume().and_then(|v| v.snapshot("accounts list", false).ok()),
            );
            if a[0] != 0 {
                if a[0] < groups.len() as u64 {
                    return Err(Error::INVALID);
                }
                for (n, g) in groups.iter().enumerate() {
                    copy_to_user(
                        (a[1] as usize).checked_add(n * 4).ok_or(Error::FAULT)?,
                        &g.to_ne_bytes(),
                    )?;
                }
            }
            Ok(groups.len() as u64)
        }
        // YarixOS uses one identity for the real/effective UID and primary GID.
        144 | 146 => {
            if a[0] as u32 != proc::caller_uid() { return Err(Error::ACCESS); }
            Ok(0)
        }
        174..=177 => Ok(crate::proc::caller_uid() as u64),
        214 => Ok(0),
        215 => p.vm.unmap(a[0] as usize, a[1] as usize).map(|_| 0),
        222 => {
            let len = (a[1] as usize)
                .checked_next_multiple_of(4096)
                .ok_or(Error::INVALID)?;
            let prot = u32::try_from(a[2]).map_err(|_| Error::INVALID)?;
            let flags = a[3];
            let shared_read = flags & 3 == 1 && flags & 32 == 0 && prot == 1;
            if prot & !7 != 0 || prot & 6 == 6 || (flags & 3 != 2 && !shared_read) || len == 0 {
                return Err(Error::INVALID);
            }
            let v = Vmo::new_anon(len)?;
            if flags & 32 == 0 {
                let f = p.get::<fs::File>(handle(a[4])?, rights::READ)?;
                // Only immutable backing can satisfy a shared mapping with a snapshot.
                if shared_read && f.stat()?.flags & yarixos_abi::fs::FLAG_READ_ONLY == 0 {
                    return Err(Error::UNSUPPORTED);
                }
                if a[5] % 4096 != 0 {
                    return Err(Error::INVALID);
                }
                let end = f.node().size().saturating_sub(a[5]).min(len as u64) as usize;
                let mut data = alloc::vec![0;4096];
                let mut at = 0;
                while at < end {
                    let chunk = (end - at).min(data.len());
                    let nr = f.node().read_at(a[5] + at as u64, &mut data[..chunk])?;
                    if nr == 0 {
                        return Err(Error::BAD_STATE);
                    }
                    v.write(at, &data[..nr])?;
                    at += nr;
                }
                if prot & 4 != 0 {
                    for idx in 0..end.div_ceil(4096) {
                        if let Some(pa) = v.page_if_committed(idx) {
                            crate::arch::cpu::dcache_clean_pou(pa.to_virt().as_usize(), 4096);
                        }
                    }
                    crate::arch::cpu::icache_invalidate_all();
                }
            } else if prot & 4 != 0 {
                return Err(Error::ACCESS);
            }
            let fixed = if flags & 16 != 0 {
                p.vm.unmap(a[0] as usize, len)?;
                Some(a[0] as usize)
            } else {
                None
            };
            p.vm.map(
                v,
                0,
                len,
                prot,
                if shared_read { 1 } else if prot & 4 != 0 { 5 } else { 3 },
                fixed,
                false,
            )
            .map(|v| v as u64)
        }
        278 => {
            let len = a[1].min(256 * 1024) as usize;
            crate::random::fill_user(a[0] as usize, len).map(|_| len as u64)
        }
        67 => {
            let f = p.get::<fs::File>(handle(a[0])?, rights::READ)?;
            let mut buf = alloc::vec![0;(a[2] as usize).min(65536)];
            let n = f.node().read_at(a[3], &mut buf)?;
            copy_to_user(a[1] as usize, &buf[..n])?;
            Ok(n as u64)
        }
        226 => {
            p.vm.protect(a[0] as usize, a[1] as usize, a[2] as u32)
                .map(|_| 0)
        }
        _ => Err(Error::UNSUPPORTED),
    }
}
