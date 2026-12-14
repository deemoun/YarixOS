//! Linux x86-64 ABI for static and dynamically linked executables. All user pointers go through Root.
#[path = "../../linux_eventfd.rs"]
pub(super) mod eventfd;
#[path="../../linux_net.rs"]
pub(super) mod inet;
use super::*;
#[path="linux_local.rs"] mod local;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
};
#[derive(Clone)]
struct ChildState {
    pgid: Rc<Cell<u64>>,
    exit: Rc<Cell<Option<i64>>>,
    event: Rc<Cell<u32>>,
}
impl ChildState {
    fn matches(&self, id: usize, pid: i64) -> bool {
        pid == -1 || id as i64 == pid || (pid < -1 && self.pgid.get() + 5 == (-pid) as u64)
    }
    fn status(&self, options: usize) -> Option<i32> {
        if let Some(code) = self.exit.get() {
            return Some(match code {
                -15 | -13 | -9 | -2 | -1 => -code as i32,
                _ => ((code & 255) << 8) as i32,
            });
        }
        match self.event.get() {
            signals::STOPPED if options & 2 != 0 => Some(0x137f),
            signals::CONTINUED if options & 8 != 0 => Some(0xffff),
            _ => None,
        }
    }
}
type ResultL<T> = Result<T, i64>;
const MAP_BASE: usize = 0x30_0000_0000;
#[derive(Clone)]
pub(in super::super) struct State {
    pub(in super::super) image_name: Rc<str>,
    pub(super) tty_io: [Option<Object>; 2],
    pub(super) resize: Option<Rc<(Endpoint, Cell<[u8; 8]>)>>,
    pub(super) cwd: String,
    next: usize,
    brk: usize,
    maps: BTreeSet<usize>,
    relro: BTreeSet<usize>,
    cloexec: BTreeSet<usize>,
    children: BTreeMap<usize, ChildState>,
    pub(in super::super) vfork_wait: Option<Rc<Cell<bool>>>,
    release: Option<Rc<Cell<bool>>>,
    waiting: Option<(i64, usize)>,
    pub(super) foreground: Rc<Cell<u64>>,
    term: [u8; 36],
    pub(super) umask: u16,
    signals: BTreeMap<usize, [u8; 32]>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            image_name: Rc::from(""),
            tty_io: [None, None],
            resize: None,
            cwd: "/data".into(),
            next: MAP_BASE,
            brk: 0x28_0000_0000,
            maps: Default::default(),
            relro: Default::default(),
            cloexec: Default::default(),
            children: Default::default(),
            vfork_wait: None,
            release: None,
            waiting: None,
            foreground: Rc::new(Cell::new(0)),
            term: crate::linux_tty::initial_modes(),
            umask: 0o022,
            signals: Default::default(),
        }
    }
}
impl State {
    pub(super) fn detach(&self) {
        if let Some(done) = &self.release {
            done.set(true)
        }
    }
    pub(super) fn wait_ready(&self) -> bool {
        self.vfork_wait.as_ref().is_some_and(|v| v.get())
            || self.waiting.is_some_and(|(pid, options)| {
                self.children
                    .iter()
                    .any(|(id, s)| s.matches(*id, pid) && s.status(options).is_some())
            })
    }
}
pub(in super::super) fn set_fs(base: u64) {
    // SAFETY: FS.base is a canonical user address or zero; selector belongs to the boot CPU.
    unsafe {
        asm!("wrmsr",in("ecx")0xc0000100u32,in("eax")base as u32,in("edx")(base>>32) as u32,options(nostack));
    }
}
pub(super) fn startup_args(args: &[u8]) -> (&[u8], String) {
    if let Some(i) = args.windows(3).position(|w| w == b"\0\x1e\0") {
        (
            &args[..i],
            String::from_utf8_lossy(&args[i + 3..]).into_owned(),
        )
    } else {
        (args, "/".into())
    }
}
// Hardware entropy for glibc's AT_RANDOM stack and pointer guards.
pub(crate) fn hw_random(bytes: &mut [u8]) -> bool {
    use core::arch::x86_64::{__cpuid, _rdrand64_step};
    if __cpuid(1).ecx & (1 << 30) == 0 { return false; }
    for chunk in bytes.chunks_mut(8) {
        let mut word = 0;
        // SAFETY: CPUID above confirms RDRAND. CF reports whether a sample was available.
        if !(0..10).any(|_| unsafe { _rdrand64_step(&mut word) } == 1) { return false; }
        chunk.copy_from_slice(&word.to_ne_bytes()[..chunk.len()]);
    }
    true
}
pub(super) fn stack(root: &Root, args: &[u8], env: &[u8], data: &[u8], bias: usize, interpreter: usize) -> ResultL<usize> {
    let mut top = STACK + 256 * 1024;
    let mut words = vec![args.split(|b| *b == 0).count() as u64];
    for list in [args, env] {
        for item in list.split(|b| *b == 0) {
            top -= item.len() + 1;
            root.copy_out(top, item)?;
            root.copy_out(top + item.len(), &[0])?;
            words.push(top as u64);
        }
        words.push(0);
    }
    let offset = u64::from_le_bytes(data[32..40].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(data[56..58].try_into().unwrap()) as usize;
    let mut phdr = 0;
    for ph in data[offset..offset + 56 * count].chunks_exact(56) {
        let field = |i| u64::from_le_bytes(ph[i..i + 8].try_into().unwrap());
        if ph[..4] == 1u32.to_le_bytes()
            && field(8) == 0
            && field(32) >= (offset + 56 * count) as u64
        {
            phdr = bias as u64 + field(16) + offset as u64;
        }
    }
    let mut random = [0; 16];
    if hw_random(&mut random) {
        top -= random.len();
        root.copy_out(top, &random)?;
        words.extend_from_slice(&[25, top as u64]);
    } else if interpreter != 0 {
        return Err(err::UNSUPPORTED);
    }
    words.extend_from_slice(&[
        3,
        phdr,
        4,
        56,
        5,
        count as u64,
        6,
        4096,
        7, interpreter as u64,
        9,
        bias as u64 + u64::from_le_bytes(data[24..32].try_into().unwrap()),
        0,
        0,
    ]);
    top = (top - words.len() * 8) & !15;
    for (i, v) in words.iter().enumerate() {
        put(root, top + i * 8, v)?;
    }
    Ok(top)
}
fn errno(e: i64) -> i64 {
    match e {
        err::NET_DOWN => -100,
        err::CONN_REFUSED => -111,
        err::CONN_RESET => -104,
        err::NOT_CONNECTED => -107,
        err::UNREACHABLE => -113,
        err::TIMED_OUT => -110,
        err::BAD_ELF => -8,
        err::NOT_FOUND => -2,
        err::BAD_HANDLE => -9,
        err::SHOULD_WAIT => -11,
        err::NO_MEMORY => -12,
        err::ACCESS => -13,
        err::FAULT => -14,
        err::ALREADY_EXISTS => -17,
        err::NOT_DIR => -20,
        err::READ_ONLY => -30,
        err::PEER_CLOSED => -32,
        err::UNSUPPORTED => -38,
        _ => -22,
    }
}
pub(in super::super) fn string(r: &Root, addr: usize) -> ResultL<Vec<u8>> {
    let mut s = Vec::new();
    for i in 0..4096 {
        let mut b = [0];
        r.copy_in(addr.checked_add(i).ok_or(-14)?, &mut b)
            .map_err(errno)?;
        if b[0] == 0 {
            return Ok(s);
        }
        s.push(b[0]);
    }
    Err(-36)
}
fn list(r: &Root, addr: usize) -> ResultL<Vec<u8>> {
    let mut out = Vec::new();
    if addr == 0 {
        return Ok(out);
    }
    for i in 0..512 {
        let ptr: usize = get(r, addr.checked_add(i * 8).ok_or(-14)?).map_err(errno)?;
        if ptr == 0 {
            return Ok(out);
        }
        let s = string(r, ptr)?;
        if i != 0 {
            out.push(0)
        }
        if s.len() + out.len() > 4096 {
            return Err(-7);
        }
        out.extend(s);
    }
    Err(-7)
}
fn path(cwd: &str, raw: Vec<u8>) -> ResultL<String> {
    let s = core::str::from_utf8(&raw).map_err(|_| -22)?;
    if s.is_empty() {
        return Err(-2);
    }
    let absolute = if s.starts_with('/') {
        s.into()
    } else {
        alloc::format!("{cwd}/{s}")
    };
    let mut parts = Vec::new();
    for part in absolute.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    Ok(alloc::format!("/{}", parts.join("/")))
}
fn at_path(p: &ProcessState, dirfd: usize, raw: Vec<u8>) -> ResultL<String> {
    if raw.starts_with(b"/") || dirfd as i32 == -100 { return path(&p.lx.cwd, raw) }
    let base = match p.get(dirfd.checked_add(1).ok_or(-9)?).map_err(errno)? {
        Object::Media(node, _) => match node.proc_pid().ok_or(-20)? {
            0 => "/proc".into(),
            pid => alloc::format!("/proc/{pid}"),
        },
        Object::Disk(node, _, _) => crate::disk::directory_path(node.ino).map_err(errno)?,
        Object::File(node, _) if node.data.is_none() => alloc::format!("/{}", node.path),
        _ => return Err(-20),
    };
    path(&base, raw)
}
fn disk(name: &str) -> ResultL<Option<String>> {
    let d = crate::disk::path(name.as_bytes()).map_err(errno)?;
    if d.as_deref()
        .is_some_and(|s| s == "/modules" || s.starts_with("/modules/"))
    {
        return Err(-13);
    }
    Ok(d)
}
fn proc_node(s: &Scheduler, p: &ProcessState, path: &str) -> ResultL<Arc<dyn crate::removable::Node>> {
    use crate::removable::{Node, procfs::Tree};
    if path == "/proc/loadavg" {
        let running = s.queue.len() + 1;
        let text = crate::loadavg::snapshot(running, running + s.parked.len(), s.next_pid.saturating_sub(6) as u64);
        return Ok(Arc::new(crate::linux_timezone::SnapshotFile::new(text.into_bytes(), 1)));
    }
    if matches!(path, "/proc/stat" | "/proc/uptime") {
        let idle = s.idle_ticks;
        let busy = s.ticks.saturating_sub(idle);
        let boot = super::super::file_time_ns().saturating_sub(s.ticks * 10_000_000) / 1_000_000_000;
        let text = if path == "/proc/uptime" {
            alloc::format!("{}.{:02} {}.{:02}\n", s.ticks / 100, s.ticks % 100, idle / 100, idle % 100)
        } else {
            alloc::format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\nbtime {boot}\n")
        };
        return Ok(Arc::new(crate::linux_timezone::SnapshotFile::new(text.into_bytes(), 1)));
    }
    let mut parts = path.trim_end_matches('/').split('/').skip(2);
    let id = match parts.next() {
        None => 0,
        Some("self") => (s.current.pid - 5) as u64,
        Some(n) => n.parse::<u64>().ok().filter(|n| *n > 0).ok_or(-2)?,
    };
    let tasks = || core::iter::once((&s.current, abi::state::RUNNING))
        .chain(s.queue.iter().map(|t| (t, abi::state::READY)))
        .chain(s.parked.iter().map(|t| (t, abi::state::BLOCKED)))
        .filter(|(t, _)| t.pid >= 6);
    let mut tree = Tree::linux_dir(id);
    for (task, state) in tasks().filter(|(t, _)| t.id == t.pid) {
        let pid = (task.pid - 5) as u64;
        if id == 0 { tree.list_pid(pid); continue; }
        if id != pid { continue; }
        let owner = if task.pid == s.current.pid { p } else {
            // SAFETY: other processes cannot run during this boot CPU syscall.
            unsafe { &*task.process.get() }
        };
        // SAFETY: ProcInfo contains integer fields and arrays only.
        let mut row: abi::ProcInfo = unsafe { core::mem::zeroed() };
        row.pid = pid;
        row.parent = owner.parent;
        row.state = state;
        row.name = task.name;
        row.mem_bytes = task.root.private_bytes();
        for (worker, _) in tasks().filter(|(t, _)| t.pid == task.pid) {
            row.threads += 1;
            row.cpu_ns += worker.cpu_ticks.load(Ordering::Relaxed) * 10_000_000;
        }
        tree.linux_process(&row, owner.uid);
        return match parts.next() {
            None => Ok(Arc::new(tree)),
            Some(name) if parts.next().is_none() => tree.lookup(name).map_err(errno),
            _ => Err(-2),
        };
    }
    if id == 0 { Ok(Arc::new(tree)) } else { Err(-2) }
}
fn stat(s: &Scheduler, p: &ProcessState, name: &str) -> ResultL<abi::Stat> {
    if let Some(zone) = inet::snapshot(name) { return Ok(zone.metadata()); }
    if name == "/proc" || name.starts_with("/proc/") { return Ok(proc_node(s, p, name)?.stat()); }
    if matches!(name, "/dev/null" | "/dev/urandom") {
        return Ok(crate::linux_statx::byte_device(name == "/dev/urandom"));
    }
    if matches!(name, "/dev/tty" | "/dev/console") { return Ok(crate::linux_statx::tty_stat()); }
    if let Some(d) = disk(name)? {
        let mut stat = crate::disk::stat(crate::disk::lookup(&d).map_err(errno)?).map_err(errno)?;
        if s.local_names.get(&super::super::local_names::path_key(name, p.uid),
            |e| e.signals() & signals::PEER_CLOSED == 0).is_ok() { stat.mode |= 0o140000; }
        Ok(stat)
    } else {
        let mut s = crate::image::lookup(name.as_bytes()).ok_or(-2)?.stat();
        if name.starts_with("/linux/bin/") {
            s.mode |= 0o111;
        }
        Ok(s)
    }
}
fn statout(root: &Root, addr: usize, s: abi::Stat) -> ResultL<()> {
    let mut b = [0u8; 144];
    b[..8].copy_from_slice(&(s.fs_id as u64).to_le_bytes());
    b[8..16].copy_from_slice(&s.ino.to_le_bytes());
    b[16..24].copy_from_slice(&(s.nlink as u64).to_le_bytes());
    b[24..28].copy_from_slice(
        &(s.mode
            | if s.kind == abi::fs::KIND_DEVICE { 0o020000 } else if s.kind == abi::fs::KIND_DIR {
                0o040000
            } else {
                0o100000
            })
        .to_le_bytes(),
    );
    b[28..32].copy_from_slice(&s.uid.to_le_bytes());
    b[32..36].copy_from_slice(&s.gid.to_le_bytes());
    if let Some((major, minor)) = crate::linux_statx::rdev(&s) {
        b[40..48].copy_from_slice(&u64::from(major << 8 | minor).to_le_bytes());
    }
    b[48..56].copy_from_slice(&s.size.to_le_bytes());
    b[56..64].copy_from_slice(&4096u64.to_le_bytes());
    root.copy_out(addr, &b).map_err(errno)
}
fn map(root: &Root, start: usize, size: usize, flags: u64) -> ResultL<()> {
    if size > 64 << 20 || size / 4096 + 1536 > memory::available() {
        return Err(-12);
    }
    for off in (0..size).step_by(4096) {
        if root.mapped(start + off) {
            return Err(-12);
        }
    }
    for off in (0..size).step_by(4096) {
        root.map(start + off, memory::pages(0), USER | flags);
    }
    Ok(())
}
fn mapping_end(addr: usize, len: usize) -> ResultL<usize> {
    if addr % 4096 != 0 { return Err(-22); }
    addr.checked_add(len).and_then(|v| v.checked_next_multiple_of(4096))
        .filter(|&v| v <= 1 << 47).ok_or(-12)
}

fn page_flags(prot: usize) -> ResultL<u64> {
    if prot & !7 != 0 { return Err(-22); }
    if prot & 6 == 6 { return Err(-13); }
    if prot == 0 { return Ok(memory::NO_ACCESS | NX); }
    Ok(USER | if prot & 4 == 0 { NX } else { 0 } | if prot & 2 != 0 { WRITE } else { 0 })
}

fn mmap(p: &mut ProcessState, root: &Root, hint: usize, size: usize, prot: usize, flags: usize,
        fd: usize, offset: u64) -> ResultL<usize> {
    let anonymous = flags & 0x20 != 0;
    let fixed = flags & 0x10 != 0;
    let perms = page_flags(prot)?;
    // Retain read-only MAP_SHARED for immutable synthetic files such as /etc/localtime.
    let shared = flags & 3 == 1;
    if size == 0 || offset % 4096 != 0 { return Err(-22); }
    if flags & 3 != 2 && !(shared && prot == 1 && !anonymous) { return Err(-95); }
    let base = if fixed { hint } else { p.lx.next };
    let end = mapping_end(base, size)?;
    if base < MAP_BASE || end > MAP_BASE + (1 << 32) || size > 128 << 20 { return Err(-12); }
    let count = (end - base) / 4096;
    // Anonymous leaves initially share a zero page. B-tree nodes amortize their storage
    // across entries and the page tables cover 512 leaves per leaf table.
    // Keep headroom for metadata and for the rest of the kernel.
    let frames = if anonymous { 0 } else { count };
    if frames + count.div_ceil(4) + 1536 > memory::available() { return Err(-12); }
    for va in (base..end).step_by(4096) {
        if root.mapped(va) && !(fixed && p.lx.maps.contains(&va)) { return Err(-12); }
    }
    if anonymous {
        for va in (base..end).step_by(4096) {
            if !p.lx.maps.insert(va) { root.release_private(va); }
            root.map_zero(va, perms);
        }
        p.lx.next = p.lx.next.max(end);
        return Ok(base);
    }
    let file = Some(p.get(fd.checked_add(1).ok_or(-9)?).map_err(errno)?);
    if shared && !matches!(file, Some(Object::File(..) | Object::Media(..))) { return Err(-95); }

    enum Backing {
        Image(&'static [u8]),
        Private(memory::FramePage),
    }
    // Prepare all pages before replacing any part of an existing mapping.
    let mut pages = Vec::with_capacity(count);
    for i in 0..count {
        if perms & WRITE == 0 && let Some(Object::File(node, _)) = file {
            let off = offset.checked_add((i * 4096) as u64).ok_or(-75)? as usize;
            if let Some(bytes) = node.data.and_then(|data| data.get(off..)?.get(..4096))
                && bytes.as_ptr() as usize % 4096 == 0
            {
                pages.push(Backing::Image(bytes));
                continue;
            }
        }
        let page = memory::FramePage(memory::pages(0));
        if let Some(object) = file {
            let off = offset.checked_add((i * 4096) as u64).ok_or(-75)?;
            // SAFETY: the fresh zeroed page is exclusive until committed below.
            let dst = unsafe { core::slice::from_raw_parts_mut(page.0 as *mut u8, 4096) };
            match object {
                Object::File(node, _) => {
                    let data = node.data.ok_or(-19)?;
                    if let Some(src) = data.get(off as usize..) {
                        let n = src.len().min(dst.len());
                        dst[..n].copy_from_slice(&src[..n]);
                    }
                }
                Object::Media(node, _) => { node.read_at(off, dst).map_err(errno)?; }
                Object::Disk(file, mode, _) if mode & abi::fs::READ != 0 => {
                    crate::disk::read(file.ino, off, dst).map_err(errno)?;
                }
                _ => return Err(-19),
            }
        }
        pages.push(Backing::Private(page));
    }
    for (va, page) in (base..end).step_by(4096).zip(pages) {
        if !p.lx.maps.insert(va) { root.release_private(va); }
        match page {
            Backing::Image(bytes) => root.map_image(va, bytes, perms),
            Backing::Private(page) => {
                root.map(va, page.0, perms);
                core::mem::forget(page); // Root now owns the frame.
            }
        }
    }
    p.lx.next = p.lx.next.max(end);
    Ok(base)
}

fn forget_epoll_fd(p: &ProcessState, fd: usize) {
    for obj in p.handles.iter().flatten() {
        if let Object::Epoll(set) = obj { set.borrow_mut().remove(&fd); }
    }
}
fn park(s: &mut Scheduler, handle: usize, signals: u32) {
    let t = s.current.clone();
    *t.waiting.borrow_mut() = vec![abi::WaitItem {
        handle: handle as u32,
        signals,
        observed: 0,
        _reserved: 0,
    }];
    t.deadline.set(u64::MAX);
    s.parked.push(t);
}
fn transfer(
    s: &mut Scheduler,
    fd: usize,
    addr: usize,
    len: usize,
    write: bool,
    dontwait: bool,
) -> ResultL<Option<i64>> {
    let handle = fd.checked_add(1).ok_or(-9)?;
    // Dispatch runs on the boot CPU. Release the process borrow before parking.
    let object = unsafe { (&*s.current.process.get()).get(handle).cloned() };
    if let Ok(Object::Socket(sock)) = &object {
        let frame = Frame {
            rax: if write {
                sys::SOCKET_SEND
            } else {
                sys::SOCKET_RECV
            },
            rdi: handle as u64,
            rsi: addr as u64,
            rdx: len as u64,
            ..Frame::default()
        };
        let result = sockets::transfer(sock.id, &s.current.root, &frame, s.ticks * 10_000_000);
        if result == Err(err::SHOULD_WAIT) && !dontwait && !sock.nonblocking.get() {
            let ready = if write {
                signals::WRITABLE
            } else {
                signals::READABLE
            };
            park(s, handle, ready | signals::PEER_CLOSED);
            return Ok(None);
        }
        return result.map(Some).map_err(errno);
    }
    if matches!(object, Ok(Object::Urandom)) {
        if write { return Err(-9); }
        let mut bytes = [0; 256];
        let n = len.min(bytes.len());
        if !hw_random(&mut bytes[..n]) { return Err(-11); }
        s.current.root.copy_out(addr, &bytes[..n]).map_err(errno)?;
        return Ok(Some(n as i64));
    }
    if matches!(object, Ok(Object::Null)) { return Ok(Some(if write { len as i64 } else { 0 })) }
    if let Ok(Object::EventFd(count, nonblock)) = object {
        if len < 8 { return Err(-22) }
        let mut counter = count.borrow_mut();
        let done = if write {
            let n: u64 = get(&s.current.root, addr).map_err(errno)?;
            if n == u64::MAX { return Err(-22) }
            counter.add(n)
        } else {
            let n = counter.readable();
            if n != 0 {
                put(&s.current.root, addr, &n).map_err(errno)?;
                counter.consume(n);
            }
            n != 0
        };
        if done { return Ok(Some(8)) }
        if nonblock.get() { return Err(-11) }
        drop(counter);
        park(s, handle, if write { signals::WRITABLE } else { signals::READABLE });
        return Ok(None)
    }
    let packet = !write && len > 0 && matches!(&object, Ok(Object::Channel(ch))
        if ch.terminal && matches!(*ch.local.borrow(), Some(channel::Local::Pty(_, true))));
    let (addr, len) = if packet {
        s.current.root.copy_out(addr, &[0]).map_err(errno)?;
        if len == 1 { return Ok(Some(1)); }
        (addr.checked_add(1).ok_or(-14)?, len - 1)
    } else { (addr, len) };
    let mut f = Frame::default();
    f.rax = if write {
        sys::FILE_WRITE
    } else {
        sys::FILE_READ
    };
    f.rdi = fd.checked_add(1).ok_or(-9)? as u64;
    f.rsi = addr as u64;
    f.rdx = len.min(4096) as u64;
    match super::call(s, &mut f, &mut FpState::initial()) {
        Err(err::SHOULD_WAIT) => {
            // SAFETY: userspace dispatch and endpoint flag updates run on the boot CPU.
            let process = unsafe { &*s.current.process.get() };
            if dontwait || matches!(process.get(fd + 1), Ok(Object::Channel(ep)) if ep.nonblocking.get()) {
                return Err(-11);
            }
            park(
                s,
                fd + 1,
                signals::PEER_CLOSED
                    | if write {
                        signals::WRITABLE
                    } else {
                        signals::READABLE
                    },
            );
            Ok(None)
        }
        Ok(Some(n)) if packet && n > 0 => Ok(Some(n + 1)),
        other => other.map_err(errno),
    }
}
pub(in super::super) fn clear_thread_tid(s: &mut Scheduler) {
    let addr = s.current.clear_tid.replace(0);
    if addr != 0 && put(&s.current.root, addr, &0u32).is_ok() {
        wake_futex(s, addr, 1);
    }
}
fn wake_futex(s: &mut Scheduler, addr: usize, limit: usize) -> i64 {
    let mut n = 0;
    for i in (0..s.parked.len()).rev() {
        if n == limit { break }
        if s.parked[i].pid == s.current.pid && s.parked[i].futex.get() == Some(addr) {
            let w = s.parked.swap_remove(i);
            w.futex.set(Some(usize::MAX));
            s.enqueue_woken(w);
            n += 1;
        }
    }
    n as i64
}
fn update_size(control: &(Endpoint, Cell<[u8; 8]>)) -> bool {
    let previous = control.1.get();
    // Match ARM64: consume queued resize notices without blocking.
    for _ in 0..64 {
        if control.0.front(|bytes, _| {
            if let [1, c0, c1, r0, r1, w0, w1, h0, h1] = *bytes {
                control.1.set([r0, r1, c0, c1, w0, w1, h0, h1]);
            }
            Ok(())
        }).is_err() { break; }
    }
    previous != control.1.get()
}

pub(in super::super) fn call(
    s: &mut Scheduler,
    f: &mut Frame,
    fp: &mut FpState,
) -> ResultL<Option<i64>> {
    let t = s.current.clone();
    let r = &t.root;
    let (a, b, c, d) = (
        f.rdi as usize,
        f.rsi as usize,
        f.rdx as usize,
        f.r10 as usize,
    );
    // SAFETY: only the boot CPU can enter here; nested IRQs do not schedule userspace.
    let p = unsafe { &mut *t.process.get() };
    let _actor = crate::disk::caller(p.uid);
    p.lx.vfork_wait = None;
    // A vfork child shares the suspended parent's root only until exec or exit.
    if p.lx.release.is_some() && (matches!(f.rax, 9 | 10 | 11 | 56 | 57 | 58) || f.rax == 12 && a != 0) {
        return Err(-38);
    }
    let fd = |n: usize| n.checked_add(1).ok_or(-9);
    if matches!(f.rax, 16 | 44 | 45 | 49 | 51) {
        if let Ok(Object::Route(route)) = p.get(fd(a)?) {
            let address = |ptr: usize, size: usize, port| -> ResultL<()> {
                let mut len = [0;4];
                r.copy_in(size,&mut len).map_err(errno)?;
                r.copy_out(ptr,&inet::sockaddr(port)[..u32::from_ne_bytes(len).min(12) as usize]).map_err(errno)?;
                r.copy_out(size,&12u32.to_ne_bytes()).map_err(errno)
            };
            return Ok(Some(match f.rax {
                49 if c >= 12 => 0,
                51 => { address(b,c,t.pid as u32)?; 0 }
                16 if b == 0x5421 => { r.copy_in(c,&mut [0;4]).map_err(errno)?; 0 }
                44 if c >= 16 => {
                    let mut hdr = [0;16];
                    r.copy_in(b,&mut hdr).map_err(errno)?;
                    if !route.request(hdr,c) { return Err(-22); }
                    c as i64
                }
                45 => {
                    let data = route.receive(d & 2 != 0).ok_or(-11)?;
                    let n = data.len().min(c);
                    r.copy_out(b,&data[..n]).map_err(errno)?;
                    if f.r8 != 0 { address(f.r8 as usize,f.r9 as usize,0)?; }
                    if d & 32 != 0 { data.len() as i64 } else { n as i64 }
                }
                _ => return Err(-22),
            }));
        }
        if f.rax == 16 && b == 0x8933 && matches!(p.get(fd(a)?), Ok(Object::Socket(_))) {
            let mut name = [0;16];
            r.copy_in(c,&mut name).map_err(errno)?;
            let index = inet::index(&name).ok_or(-19)?;
            r.copy_out(c.checked_add(16).ok_or(-14)?,&index.to_ne_bytes()).map_err(errno)?;
            return Ok(Some(0));
        }
    }
    let value = match f.rax {
        41 if a == 16 && c == 0 && matches!(b & 15, 2 | 3) => {
            let fd = p.add(Object::Route(Rc::default())).map_err(errno)? - 1;
            if b & 0x80000 != 0 { p.lx.cloexec.insert(fd as usize); }
            fd as i64
        }
        0x59580005 | 0x59580006 => {
            let mut native = *f;
            native.rax = if f.rax == 0x59580005 { sys::AUDIO_PLAY } else { sys::AUDIO_VOLUME };
            native.rdx = 0;
            return super::call(s, &mut native, fp).map_err(errno);
        }
        0x59580001 | 0x59580002 => {
            let target = path(&p.lx.cwd, string(r, a)?)?;
            if p.lx.children.len() >= 64 || s.queue.len() + s.parked.len() >= 64 { return Err(-11) }
            if memory::available() < 1536 { return Err(-12) }
            let mut args = b"/bin/xdg-open\0".to_vec();
            if f.rax == 0x59580002 && b != 0 { args.extend_from_slice(b"--explain\0"); }
            args.extend_from_slice(target.as_bytes());
            let id = s.next_pid;
            let data = program(b"/bin/xdg-open").ok_or(-2)?;
            let handles = if f.rax == 0x59580002 { alloc::vec![p.get(1).map_err(errno)?.clone(), p.get(2).map_err(errno)?.clone()] } else { Vec::new() };
            let child = super::super::thread(s.image, id, Some(data), &args, handles);
            // The child is private until inserted into the run queue.
            unsafe {
                let cp = &mut *child.process.get();
                cp.parent = p.parent;
                cp.pgid = p.pgid.clone();
                cp.sid = p.sid;
                cp.nice = p.nice;
                cp.nofile = p.nofile;
                cp.uid = p.uid;
                cp.lx.umask = p.lx.umask;
                cp.main = Some(Arc::downgrade(&child));
                p.lx.children.insert(id, ChildState { pgid: cp.pgid.clone(), exit: cp.exit.clone(), event: cp.event.clone() });
            }
            s.next_pid += 1;
            s.enqueue_new(child);
            id as i64
        }
        0 | 1 => return transfer(s, a, b, c, f.rax == 1,false),
        202 => {
            if a == 0 || a % 4 != 0 { return Err(-22) }
            // glibc uses WAIT_BITSET | CLOCK_REALTIME in pthread_join.
            if b & 256 != 0 && b & 127 != 9 { return Err(-38); }
            match b & !(128 | 256) {
                1 => wake_futex(s, a, c),
                op @ (0 | 9) => {
                    if op == 9 && f.r9 as u32 != u32::MAX { return Err(-38) }
                    match t.futex.take() {
                        Some(usize::MAX) => return Ok(Some(0)),
                        Some(_) => return Err(-110),
                        None => {}
                    }
                    if get::<u32>(r, a).map_err(errno)? != c as u32 { return Err(-11) }
                    let deadline = if d == 0 { u64::MAX } else {
                        let [sec, ns]: [i64; 2] = get(r, d).map_err(errno)?;
                        if sec < 0 || !(0..1_000_000_000).contains(&ns) { return Err(-22) }
                        let time = (sec as u64).saturating_mul(1_000_000_000).saturating_add(ns as u64);
                        let now = s.ticks * 10_000_000;
                        if op == 0 { now.saturating_add(time) }
                        else if b & 256 == 0 { time }
                        else {
                            let wall = crate::rtc::wall_ns(s.ticks).ok_or(-38)? as u64;
                            now.saturating_add(time.saturating_sub(wall))
                        }
                    };
                    t.futex.set(Some(a));
                    t.deadline.set(deadline);
                    t.waiting.borrow_mut().clear();
                    s.parked.push(t);
                    return Ok(None)
                }
                _ => return Err(-38),
            }
        }
        318 => {
            if c & !3 != 0 { return Err(-22); }
            let mut buf = [0; 256];
            let n = b.min(buf.len());
            if !hw_random(&mut buf[..n]) { return Err(-11); }
            r.copy_out(a, &buf[..n]).map_err(errno)?;
            n as i64
        }
        17 => {
            if (d as i64) < 0 { return Err(-22); }
            let obj = p.get(fd(a)?).map_err(errno)?;
            let mut chunk = [0u8; 4096];
            let mut count = 0;
            while count < c.min(1 << 20) {
                let max = chunk.len().min(c - count);
                let offset = d + count;
                let n = match obj {
                    Object::File(node, _) => {
                        let src = node.data.ok_or(-21)?.get(offset..).unwrap_or_default();
                        let n = max.min(src.len());
                        chunk[..n].copy_from_slice(&src[..n]);
                        n
                    }
                    Object::Media(node, _) => node.read_at(offset as u64, &mut chunk[..max]).map_err(errno)?,
                    Object::Disk(file, mode, _) if mode & abi::fs::READ != 0 =>
                        crate::disk::read(file.ino, offset as u64, &mut chunk[..max]).map_err(errno)?,
                    Object::Disk(..) => return Err(-9),
                    _ => return Err(-29),
                };
                r.copy_out(b.checked_add(count).ok_or(-14)?, &chunk[..n]).map_err(errno)?;
                count += n;
                if n < max { break; }
            }
            count as i64
        }
        19 | 20 => {
            let mut done = 0;
            if c > 1024 {
                return Err(-22);
            }
            for i in 0..c {
                let [addr, len]: [usize; 2] =
                    get(r, b.checked_add(i * 16).ok_or(-14)?).map_err(errno)?;
                if len == 0 {
                    continue;
                }
                let n = match transfer(s, a, addr, len, f.rax == 20, done != 0) {
                    Ok(Some(n)) => n,
                    Ok(None) => return Ok(None),
                    Err(_) if done != 0 => break,
                    Err(e) => return Err(e),
                };
                done += n;
                if n as usize != len {
                    break;
                }
            }
            done
        }
        2 | 257 => {
            let (at, ptr, flags) = if f.rax == 2 {
                (-100isize, a, b)
            } else {
                (a as isize, b, c)
            };
            // Let QSaveFile fall back to a named temporary file.
            if flags & 0x400000 != 0 { return Err(-95); }
            let name = at_path(p, at as usize, string(r, ptr)?)?;
            p.sandbox.linux_open(&name,flags as u64).map_err(|_|-13)?;
            let obj = if name == "/dev/ptmx" || name.starts_with("/dev/pts/") {
                if flags & 3 != 2 || flags & 0x10000 != 0 { return Err(-22); }
                s.ptys.retain(channel::Published::live);
                let ch = if name == "/dev/ptmx" {
                    if s.ptys.len() >= 128 { return Err(-16); }
                    let (mut master, mut slave) = Endpoint::pair();
                    master.terminal = true;
                    slave.terminal = true;
                    master.tty = Some(Default::default());
                    slave.tty = master.tty.clone();
                    s.ptys.push(channel::Published::new(&master, &slave, p.uid).ok_or(-22)?);
                    master
                } else {
                    let n = name[9..].parse::<u32>().map_err(|_| -2)?;
                    let entry = s.ptys.iter().find(|e| e.number == n).ok_or(-2)?;
                    if !entry.unlocked || (p.uid != 0 && entry.uid != p.uid) { return Err(-13); }
                    entry.open().ok_or(-2)?
                };
                ch.nonblocking.set(flags & 2048 != 0);
                Object::Channel(ch)
            } else if let Some(zone) = inet::snapshot(&name) {
                if flags & 3 != 0 { return Err(-30); }
                if flags & 0x10000 != 0 { return Err(-20); }
                Object::Media(alloc::sync::Arc::new(zone), Rc::default())
            } else if name == "/proc" || name.starts_with("/proc/") {
                if flags & 3 != 0 { return Err(-30); }
                let node = proc_node(s, p, &name)?;
                if flags & 0x10000 != 0 && node.kind() != abi::fs::KIND_DIR { return Err(-20); }
                Object::Media(node, Rc::default())
            } else if name == "/dev/urandom" {
                if flags & 3 != 0 { return Err(-13); }
                Object::Urandom
            } else if name == "/dev/null" { Object::Null
            } else if matches!(name.as_str(), "/dev/tty" | "/dev/console") {
                if flags & 0x10000 != 0 { return Err(-20); }
                let mode = flags & 3;
                if mode == 3 { return Err(-22); }
                let first = p.lx.tty_io[usize::from(mode == 1)].as_ref().ok_or(-6)?;
                let last = if mode == 2 { p.lx.tty_io[1].as_ref().ok_or(-6)? } else { first };
                match (first, last) {
                    (Object::Console, Object::Console) => Object::Console,
                    (Object::Channel(input), Object::Channel(output)) => {
                        let access = rights::BASIC | if mode == 1 { 0 } else { rights::READ }
                            | if mode == 0 { 0 } else { rights::WRITE };
                        Object::Channel(input.terminal_io(output, access))
                    }
                    _ => return Err(-6),
                }
            } else if let Some(local) = disk(&name)? {
                let mut mode = match flags & 3 {
                    0 => abi::fs::READ,
                    1 => abi::fs::WRITE,
                    2 => abi::fs::READ | abi::fs::WRITE,
                    _ => return Err(-22),
                };
                for (l, n) in [
                    (64, abi::fs::CREATE),
                    (128, abi::fs::EXCL),
                    (512, abi::fs::TRUNC),
                    (1024, abi::fs::APPEND),
                    (65536, abi::fs::DIRECTORY),
                ] {
                    if flags & l != 0 {
                        mode |= n
                    }
                }
                Object::Disk(
                    Rc::new(crate::disk::open_mode(&local, mode, (if f.rax == 2 { c } else { d }) as u16 & 0o777 & !p.lx.umask).map_err(errno)?),
                    mode,
                    Rc::default(),
                )
            } else {
                if flags & 3 != 0 {
                    return Err(-30);
                }
                Object::File(
                    crate::image::lookup(name.as_bytes()).ok_or(-2)?,
                    Rc::default(),
                )
            };
            let n = p.add(obj).map_err(errno)? - 1;
            if flags & 0x80000 != 0 {
                p.lx.cloexec.insert(n as usize);
            }
            n
        }
        436 => {
            let (first, last, flags) = (a as u32 as usize, b as u32 as usize, c as u32);
            if first > last || !matches!(flags, 0 | 4) { return Err(-22); }
            for n in first..p.handles.len().min(last + 1) {
                if p.handles[n].is_none() { continue; }
                if flags == 4 { p.lx.cloexec.insert(n); } else {
                    forget_epoll_fd(p, n);
                    p.handles[n] = None;
                    p.lx.cloexec.remove(&n);
                }
            }
            0
        }
        3 => {
            p.get(fd(a)?).map_err(errno)?;
            forget_epoll_fd(p,a);
            p.handles[a] = None;
            p.lx.cloexec.remove(&a);
            0
        }
        332 => {
            if !crate::linux_statx::valid(c as u64, d as u64) { return Err(-22); }
            let raw = if b == 0 && c & 0x1000 != 0 { Vec::new() } else { string(r, b)? };
            let st = if raw.is_empty() && c & 0x1000 != 0 && a as i32 == -100 {
                p.sandbox.linux_open(&p.lx.cwd, 0).map_err(|_| -13)?;
                stat(s, p, &p.lx.cwd)?
            } else if raw.is_empty() && c & 0x1000 != 0 {
                match p.get(fd(a)?).map_err(errno)? {
                    Object::Null => crate::linux_statx::byte_device(false),
                    Object::Urandom => crate::linux_statx::byte_device(true),
                    Object::Media(n, _) => n.stat(),
                    Object::File(node, _) => node.stat(),
                    Object::Disk(node, _, _) => crate::disk::stat(node.ino).map_err(errno)?,
                    Object::Console | Object::Channel(Endpoint { terminal: true, .. }) => crate::linux_statx::tty_stat(),
                    _ => return Err(-22),
                }
            } else {
                if raw.is_empty() { return Err(-2); }
                let name = at_path(p, a, raw)?;
                p.sandbox.linux_open(&name, 0).map_err(|_| -13)?;
                stat(s, p, &name)?
            };
            r.copy_out(f.r8 as usize, &crate::linux_statx::encode(&st)).map_err(errno)?;
            0
        }
        4 | 6 | 262 if !(f.rax == 262 && d & 0x1000 != 0
            && (b == 0 || string(r, b)?.is_empty()) && a as i32 != -100) => {
            let (ptr, out) = if f.rax == 262 { (b, c) } else { (a, b) };
            let raw = if ptr == 0 && f.rax == 262 && d & 0x1000 != 0 {
                Vec::new()
            } else { string(r, ptr)? };
            let name = if f.rax == 262 && raw.is_empty() && d & 0x1000 != 0 {
                p.lx.cwd.clone()
            } else if f.rax == 262 { at_path(p, a, raw)? }
            else { path(&p.lx.cwd, raw)? };
            p.sandbox.linux_open(&name,0).map_err(|_| -13)?;
            statout(r, out, stat(s, p, &name)?)?;
            0
        }
        5 | 262 => {
            let st = match p.get(fd(a)?).map_err(errno)? {
                Object::Null => crate::linux_statx::byte_device(false),
                Object::Urandom => crate::linux_statx::byte_device(true),
                Object::Media(n, _) => n.stat(),
                Object::File(n, _) => n.stat(),
                Object::Disk(n, _, _) => crate::disk::stat(n.ino).map_err(errno)?,
                Object::Console | Object::Channel(Endpoint { terminal: true, .. }) => crate::linux_statx::tty_stat(),
                _ => abi::Stat {
                    mode: 0o600,
                    ..Default::default()
                },
            };
            statout(r, if f.rax == 262 { c } else { b }, st)?;
            0
        }
        95 => core::mem::replace(&mut p.lx.umask, a as u16 & 0o777) as i64,
        115 => {
            if (a as i32) < 0 {
                return Err(-22);
            }
            let groups = crate::accounts::memberships(p.uid, crate::disk::snapshot("accounts list", false).ok());
            if a != 0 {
                if a < groups.len() {
                    return Err(-22);
                }
                for (n, g) in groups.iter().enumerate() {
                    put(r, b.checked_add(4 * n).ok_or(-14)?, g).map_err(errno)?;
                }
            }
            groups.len() as i64
        }
        92 | 93 | 260 => {
            let (u, g) = if f.rax == 260 { (c, d) } else { (b, c) };
            let id = |v: usize| (v as u32 != u32::MAX).then_some(v as u32);
            if f.rax == 93 {
                let Object::Disk(file, ..) = p.get(fd(a)?).map_err(errno)? else {
                    return Err(-30);
                };
                crate::disk::chown_inode(file.ino, id(u), id(g)).map_err(errno)?;
            } else {
                if f.rax == 260 && f.r8 != 0 {
                    return Err(-22);
                }
                let (dir, ptr) = if f.rax == 260 { (a, b) } else { (-100isize as usize, a) };
                let local = disk(&at_path(p, dir, string(r, ptr)?)?)?.ok_or(-30)?;
                crate::disk::chown(&local, id(u), id(g)).map_err(errno)?;
            }
            0
        }
        132 | 235 | 280 => {
            if f.rax == 280 && d != 0 { return Err(-95); }
            let (dir, ptr, times) = if f.rax == 280 { (a,b,c) } else { (-100isize as usize,a,b) };
            let ino = if ptr == 0 && f.rax == 280 {
                let Object::Disk(file, flags, _) = p.get(fd(dir)?).map_err(errno)? else { return Err(-30) };
                if flags & abi::fs::WRITE == 0 { return Err(-13); }
                file.ino
            } else {
                let local = disk(&at_path(p, dir, string(r, ptr)?)?)?.ok_or(-30)?;
                crate::disk::lookup(&local).map_err(errno)?
            };
            let mtime = if times == 0 { abi::fs::TIME_NOW } else {
                let (sec, nsec) = if f.rax == 132 {
                    let pair: [u64; 2] = get(r,times).map_err(errno)?;
                    (pair[1],0)
                } else {
                    let pair: [u64; 4] = get(r,times).map_err(errno)?;
                    (pair[2], if f.rax == 235 {
                        if pair[3] >= 1_000_000 { return Err(-22); }
                        pair[3]*1000
                    } else { pair[3] })
                };
                match nsec {
                    1073741822 => abi::fs::TIME_OMIT,
                    1073741823 => abi::fs::TIME_NOW,
                    ns if ns < 1_000_000_000 => sec.checked_mul(1_000_000_000)
                        .and_then(|v| v.checked_add(ns)).filter(|v| *v < abi::fs::TIME_NOW.min(abi::fs::TIME_OMIT)).ok_or(-22)?,
                    _ => return Err(-22),
                }
            };
            crate::disk::set_times(ino, abi::fs::TIME_OMIT, mtime).map_err(errno)?;
            0
        }
        90 | 268 => {
            let (dir, ptr, mode) = if f.rax == 90 { (-100isize as usize, a, b) } else { (a, b, c) };
            let local = disk(&at_path(p, dir, string(r, ptr)?)?)?.ok_or(-30)?;
            let ino = crate::disk::lookup(&local).map_err(errno)?;
            crate::disk::chmod(ino, mode as u16 & 0o3777).map_err(errno)?;
            0
        }
        91 => {
            let Object::Disk(file, ..) = p.get(fd(a)?).map_err(errno)? else { return Err(-30) };
            crate::disk::chmod(file.ino, b as u16 & 0o3777).map_err(errno)?;
            0
        }
        74 | 75 => {
            match p.get(fd(a)?).map_err(errno)? {
                Object::Disk(..) => crate::disk::sync().map_err(errno)?,
                Object::File(..) => (),
                _ => return Err(-22),
            }
            0
        }
        82 | 264 | 316 => {
            if f.rax == 316 && f.r8 != 0 { return Err(-22); }
            let cwd = -100isize as usize;
            let (src, old, dst, new) = if f.rax == 82 { (cwd, a, cwd, b) } else { (a, b, c, d) };
            let from = disk(&at_path(p, src, string(r, old)?)?)?;
            let to = disk(&at_path(p, dst, string(r, new)?)?)?;
            if from.is_some() != to.is_some() { return Err(-18); }
            let (Some(from), Some(to)) = (from, to) else { return Err(-30) };
            crate::disk::rename(&from, &to).map_err(errno)?;
            0
        }
        84 | 87 | 263 => {
            let (dir, ptr, flags) = if f.rax == 263 { (a, b, c) } else {
                (-100isize as usize, a, if f.rax == 84 { 0x200 } else { 0 })
            };
            if flags & !0x200 != 0 { return Err(-22); }
            let local = disk(&at_path(p, dir, string(r, ptr)?)?)?.ok_or(-30)?;
            crate::disk::remove(&local, flags != 0).map_err(errno)?;
            0
        }
        83 | 258 => {
            let (dirfd, ptr, mode) = if f.rax == 258 { (a, b, c) } else { (-100isize as usize, a, b) };
            let name = at_path(p, dirfd, string(r, ptr)?)?;
            let local = disk(&name)?.ok_or(-30)?;
            crate::disk::mkdir_mode(&local, mode as u16 & 0o777 & !p.lx.umask).map_err(errno)?;
            0
        }
        45 if f.r8 != 0 && d & !0x40 == 0 => {
            let Object::Socket(sock) = p.get(fd(a)?).map_err(errno)? else {
                return Err(-88);
            };
            let peer = sockets::info(sock.id).map_err(errno)?.peer;
            if peer.family == 0 {
                return Err(-107);
            }
            let len = get::<u32>(r, f.r9 as usize).map_err(errno)?.min(16);
            let Some(count) = transfer(s, a, b, c, false, d & 0x40 != 0)? else {
                return Ok(None);
            };
            r.copy_out(f.r8 as usize, &inet::encode(peer)[..len as usize])
                .map_err(errno)?;
            put(r, f.r9 as usize, &16u32).map_err(errno)?;
            count
        }
        44|45 if d & !(0x4000|0x40)==0 && f.r8==0 && f.r9==0 => {
            if !matches!(p.get(fd(a)?).map_err(errno)?,Object::Channel(_)|Object::Socket(_)){return Err(-88)}
            return transfer(s,a,b,c,f.rax==44,d&0x40!=0)
        }
        46|47=>{
            if c & !(0x40000000|0x4000|0x40)!=0{return Err(-95)}
            let Object::Channel(ep)=p.get(fd(a)?).map_err(errno)?.clone() else { return Err(-88) };
            let send=f.rax==46;
            let access=if send {rights::WRITE} else {rights::READ};
            if ep.rights & access == 0 {return Err(-13)}
            let control=super::super::local_names::Control::parse(b,send,|ptr,buf|r.copy_in(ptr,buf).map_err(errno))?;
            // Preserve msg_controllen when the scheduler retries a blocked call.
            let ready=if send {signals::WRITABLE} else {signals::READABLE};
            if c & 0x40 == 0 && !ep.nonblocking.get() && ep.signals() & (ready|signals::PEER_CLOSED)==0 {
                park(s,fd(a)?,ready|signals::PEER_CLOSED);
                return Ok(None)
            }
            let (ptr,len)=super::super::local_names::message_span(b,send,|p,buf|r.copy_in(p,buf).map_err(errno),|p,buf|r.copy_out(p,buf).map_err(errno))?;
            if len==0{return Ok(Some(0))}
            if control.file.is_some() || (!send && ep.has_file()) {
                if !matches!(*ep.local.borrow(),Some(super::super::channel::Local::Connected(_))) {return Err(-107)}
                if let Some(source)=control.file {
                    let obj=p.get(fd(source as usize)?).map_err(errno)?.clone();
                    if !matches!(obj,Object::File(..)|Object::Disk(..)|Object::Media(..)|Object::Null|Object::Console|Object::Channel(Endpoint { terminal: true, .. })) {return Err(-95)}
                    let byte=get::<u8>(r,ptr).map_err(errno)?;
                    // The descriptor travels with the first byte. The boot CPU
                    // executes both enqueues uninterrupted in this syscall.
                    let n = len.min(yarixos_abi::limits::MSG_BYTES_MAX);
                    let mut tail = Vec::new();
                    tail.try_reserve_exact(n-1).map_err(|_| -12)?;
                    tail.resize(n-1,0);
                    if n > 1 { r.copy_in(ptr.checked_add(1).ok_or(-14)?, &mut tail).map_err(errno)?; }
                    ep.send(alloc::vec![byte],alloc::vec![obj]).map_err(errno)?;
                    if n > 1 && ep.send(tail,Vec::new()).is_ok() { return Ok(Some(n as i64)); }
                } else {
                    ep.front(|bytes,objects|{
                        if bytes.len()!=1 || objects.len()!=1 {return Err(-22)}
                        if !matches!(objects[0],Object::File(..)|Object::Disk(..)|Object::Media(..)|Object::Null|Object::Console|Object::Channel(Endpoint { terminal: true, .. })) {return Err(-95)}
                        r.copy_out(ptr,bytes).map_err(errno)?;
                        let received=if control.fits(){p.add(objects[0].clone()).ok().map(|h|(h-1) as u32)}else{None};
                        if let Err(e)=control.deliver(received,|addr,data|r.copy_out(addr,data).map_err(errno)){
                            if let Some(n)=received {p.handles[n as usize]=None;}
                            return Err(e)
                        }
                        if let Some(n)=received {
                            if c&0x40000000!=0 {p.lx.cloexec.insert(n as usize);}
                        }
                        Ok(())
                    })?;
                }
                return Ok(Some(1))
            }
            return transfer(s,a,ptr,len,send,c&0x40!=0)
        }
        41 if a == 10 => return Err(-97),
        41 if a == 2 => {
            let kind = inet::kind(f.rsi, f.rdx).ok_or(-93)?;
            let frame = Frame {
                rax: sys::SOCKET_CREATE,
                rdi: 4,
                rsi: kind,
                ..Frame::default()
            };
            let h = sockets::call(p, r, &frame, s.ticks * 10_000_000).map_err(errno)? as usize;
            if let Ok(Object::Socket(sock)) = p.get(h) {
                sock.nonblocking.set(b & 2048 != 0);
            }
            if b & 0x80000 != 0 {
                p.lx.cloexec.insert(h - 1);
            }
            (h - 1) as i64
        }
        42 if matches!(p.get(fd(a)?), Ok(Object::Socket(_))) => {
            if c < 16 {
                return Err(-22);
            }
            let Object::Socket(sock) = p.get(fd(a)?).map_err(errno)? else {
                return Err(-88);
            };
            let mut raw = [0; 16];
            r.copy_in(b, &mut raw).map_err(errno)?;
            let addr = sockets::from_sockaddr(&inet::decode(raw).ok_or(-97)?).map_err(errno)?;
            let result = crate::ethernet::stack(|st| {
                let info = st.socket_info(sock.id)?;
                if info.kind != Some(yarixos_net::Kind::Tcp) || info.remote.is_none() {
                    st.connect(sock.id, addr, s.ticks * 10_000_000)?;
                } else if info.remote != Some(addr) {
                    return Err(yarixos_net::Error::BadState);
                }
                if info.kind == Some(yarixos_net::Kind::Tcp) {
                    st.connect_status(sock.id)
                } else {
                    Ok(())
                }
            })
            .map_err(errno)?
            .map_err(sockets::map_err);
            if result == Err(err::SHOULD_WAIT) {
                if sock.nonblocking.get() {
                    return Err(-115);
                }
                park(s, fd(a)?, signals::WRITABLE | signals::PEER_CLOSED);
                return Ok(None);
            }
            result.map_err(errno)?;
            0
        }
        // Connected UDP already reports peer errors. Accept glibc's
        // IP_RECVERR request without allocating a separate ancillary queue.
        54 if b == 0 && c == 11 && f.r8 >= 4 => {
            let Object::Socket(sock) = p.get(fd(a)?).map_err(errno)? else {
                return Err(-88);
            };
            if sockets::info(sock.id).map_err(errno)?.kind != abi::net::KIND_DGRAM
                || get::<i32>(r, d).map_err(errno)? == 0
            {
                return Err(-92);
            }
            0
        }
        51 | 52 | 55 if matches!(p.get(fd(a)?), Ok(Object::Socket(_))) => {
            let Object::Socket(sock) = p.get(fd(a)?).map_err(errno)? else {
                return Err(-88);
            };
            let info = sockets::info(sock.id).map_err(errno)?;
            if f.rax == 55 {
                if b != 1 || c != 4 {
                    return Err(-92);
                }
                let size = f.r8 as usize;
                let len = get::<u32>(r, size).map_err(errno)?.min(4);
                let error = if info.error == 0 {
                    0
                } else {
                    -errno(info.error as i32 as i64) as i32
                };
                r.copy_out(d, &error.to_ne_bytes()[..len as usize])
                    .map_err(errno)?;
                put(r, size, &len).map_err(errno)?;
            } else {
                let addr = if f.rax == 51 { info.local } else { info.peer };
                if addr.family == 0 {
                    return Err(-107);
                }
                let len = get::<u32>(r, c).map_err(errno)?.min(16);
                r.copy_out(b, &inet::encode(addr)[..len as usize])
                    .map_err(errno)?;
                put(r, c, &16u32).map_err(errno)?;
            }
            0
        }
        51 => {
            let Object::Channel(ep)=p.get(fd(a)?).map_err(errno)? else {return Err(-88)};
            if !matches!(*ep.local.borrow(),Some(super::super::channel::Local::Connected(_))) {return Err(-95)}
            let len=get::<u32>(r,c).map_err(errno)?.min(2);
            r.copy_out(b,&1u16.to_ne_bytes()[..len as usize]).map_err(errno)?;
            put(r,c,&2u32).map_err(errno)?;
            0
        }
        41|42|43|49|50|55|288 => {
            let blocking_accept = matches!(f.rax,43|288) &&
                matches!(p.get(fd(a)?),Ok(Object::Channel(ep)) if !ep.nonblocking.get());
            let result=local::call(s,f);
            if blocking_accept && result==Err(-11) {
                park(s,fd(a)?,signals::READABLE);
                return Ok(None);
            }
            return result.map(Some)
        }
        291 => {
            if a & !0x80000 != 0 { return Err(-22) }
            let fd = p.add(Object::Epoll(Default::default())).map_err(errno)? - 1;
            if a != 0 { p.lx.cloexec.insert(fd as usize); }
            fd
        }
        233 => {
            let Object::Epoll(set) = p.get(fd(a)?).map_err(errno)? else { return Err(-22) };
            if matches!(p.get(fd(c)?).map_err(errno)?, Object::Epoll(_)) { return Err(-22) }
            let mut set = set.borrow_mut();
            match b {
                1 | 3 => {
                    if b == 1 && set.contains_key(&c) { return Err(-17) }
                    if b == 3 && !set.contains_key(&c) { return Err(-2) }
                    let mut record = [0;12];
                    r.copy_in(d,&mut record).map_err(errno)?;
                    let flags = u32::from_le_bytes(record[..4].try_into().unwrap());
                    let token = u64::from_le_bytes(record[4..].try_into().unwrap());
                    set.insert(c,(flags,token));
                }
                2 => { set.remove(&c).ok_or(-2)?; }
                _ => return Err(-22),
            }
            0
        }
        232 | 281 | 0x59580004 => {
            if c == 0 || c > i32::MAX as usize { return Err(-22) }
            let Object::Epoll(set) = p.get(fd(a)?).map_err(errno)? else { return Err(-22) };
            let now = s.ticks*10_000_000;
            let deadline = t.poll_deadline.take().unwrap_or_else(|| if (d as i32) < 0 {
                u64::MAX
            } else { now.saturating_add(d as u64 * 1_000_000) });
            let mut waits = Vec::new();
            if f.rax == 0x59580004 && let Some(control) = &p.lx.resize {
                if update_size(control) { return Ok(Some(0x5958)); }
                // Zero is reserved for the private terminal control endpoint.
                waits.push(abi::WaitItem { handle: 0, signals: signals::READABLE, observed: 0, _reserved: 0 });
            }
            let mut count = 0;
            for (&watched, (flags, token)) in set.borrow_mut().iter_mut() {
                if *flags == 0 { continue }
                let mut mask = signals::PEER_CLOSED;
                if *flags & 1 != 0 { mask |= signals::READABLE }
                if *flags & 4 != 0 { mask |= signals::WRITABLE }
                let item = abi::WaitItem { handle: watched as u32 + 1, signals: mask, observed: 0, _reserved: 0 };
                let ready = readiness(p,&item,now).map_err(errno)?;
                let mut ev = 0u32;
                if ready & signals::READABLE != 0 { ev |= 1 }
                if ready & signals::WRITABLE != 0 { ev |= 4 }
                if ready & signals::PEER_CLOSED != 0 { ev |= 16 }
                if ev != 0 {
                    let mut row = [0;12];
                    row[..4].copy_from_slice(&ev.to_le_bytes());
                    row[4..].copy_from_slice(&token.to_le_bytes());
                    r.copy_out(b.checked_add(12*count).ok_or(-14)?, &row).map_err(errno)?;
                    if *flags & (1<<30) != 0 { *flags=0 }
                    count += 1;
                    if count == c { break }
                }
                waits.push(item);
            }
            if count == 0 && now < deadline {
                t.poll_deadline.set(Some(deadline));
                *t.waiting.borrow_mut() = waits;
                t.deadline.set(deadline);
                s.parked.push(t);
                return Ok(None)
            }
            count as i64
        }
        290 => {
            if b & !(1 | 2048 | 0x80000) != 0 { return Err(-22) }
            let counter = eventfd::Counter::new(a as u32, b & 1 != 0);
            let obj = Object::EventFd(Rc::new(core::cell::RefCell::new(counter)), Rc::new(Cell::new(b & 2048 != 0)));
            let fd = p.add(obj).map_err(errno)? - 1;
            if b & 0x80000 != 0 { p.lx.cloexec.insert(fd as usize); }
            fd as i64
        }
        302 if a == 0 && b == 7 && c == 0 && d != 0 => {
            put(r, d, &[p.nofile as u64, p.nofile as u64]).map_err(errno)?;
            0
        }
        7 | 271 | 0x59580003 => {
            if b > 1064 {
                return Err(-22);
            }
            let now = s.ticks * 10_000_000;
            let timeout = if matches!(f.rax, 271 | 0x59580003) && c != 0 {
                let [sec, ns]: [i64; 2] = get(r, c).map_err(errno)?;
                if sec < 0 || !(0..1_000_000_000).contains(&ns) { return Err(-22) }
                Some(now.saturating_add((sec as u64).saturating_mul(1_000_000_000)).saturating_add(ns as u64))
            } else if matches!(f.rax, 271 | 0x59580003) { Some(u64::MAX) } else { None };
            let deadline = t.poll_deadline.take().or(timeout).unwrap_or_else(|| {
                if (c as i32) < 0 {
                    u64::MAX
                } else {
                    now.saturating_add(c as u64 * 1_000_000)
                }
            });
            let mut waits = Vec::new();
            if f.rax == 0x59580003 && let Some(control) = &p.lx.resize {
                if update_size(control) { return Ok(Some(0x5958)); }
                // Zero is reserved for the private terminal control endpoint.
                waits.push(abi::WaitItem { handle: 0, signals: signals::READABLE, observed: 0, _reserved: 0 });
            }
            let mut count = 0;
            for i in 0..b {
                let ptr = a.checked_add(i * 8).ok_or(-14)?;
                let mut row = [0; 8];
                r.copy_in(ptr, &mut row).map_err(errno)?;
                let fd = i32::from_ne_bytes(row[..4].try_into().unwrap());
                let events = i16::from_ne_bytes(row[4..6].try_into().unwrap());
                let mut result = 0i16;
                if fd >= 0 {
                    let mut mask = signals::PEER_CLOSED;
                    if events & 1 != 0 {
                        mask |= signals::READABLE;
                    }
                    if events & 4 != 0 {
                        mask |= signals::WRITABLE;
                    }
                    let it = abi::WaitItem {
                        handle: fd as u32 + 1,
                        signals: mask,
                        observed: 0,
                        _reserved: 0,
                    };
                    match readiness(p, &it, now) {
                        Ok(ready) => {
                            if ready & signals::READABLE != 0 {
                                result |= 1
                            }
                            if ready & signals::WRITABLE != 0 {
                                result |= 4
                            }
                            if ready & signals::PEER_CLOSED != 0 {
                                result |= 16
                            }
                            waits.push(it);
                        }
                        Err(_) => result = 32,
                    }
                }
                put(r, ptr + 6, &result).map_err(errno)?;
                count += i64::from(result != 0);
            }
            if count == 0 && now < deadline {
                t.poll_deadline.set(Some(deadline));
                *t.waiting.borrow_mut() = waits;
                t.deadline.set(deadline);
                s.parked.push(t);
                return Ok(None);
            }
            count
        }
        8 | 73 => {
            let mut native = *f;
            native.rax = if f.rax == 73 { sys::FILE_LOCK } else { sys::FILE_SEEK };
            native.rdi = fd(a)? as u64;
            return super::call(s, &mut native, fp).map_err(errno);
        }
        63 => {
            let mut uts = [0; 390];
            for (slot, value) in uts.chunks_exact_mut(65).zip([
                "Linux",
                "yarix",
                concat!(env!("CARGO_PKG_VERSION"), "-yarix"),
                "YarixOS",
                "x86_64",
                "(none)",
            ]) {
                slot[..value.len()].copy_from_slice(value.as_bytes());
            }
            r.copy_out(a, &uts).map_err(errno)?;
            0
        }
        217 => {
            let (entries, cursor): (Vec<_>, _) = match p.get(fd(a)?).map_err(errno)? {
                Object::Media(node, pos) if node.proc_pid().is_some() => {
                    let mut entries = vec![abi::DirEntry::empty(); 64];
                    let (n, _) = node.readdir(pos.get() as u64, &mut entries).map_err(errno)?;
                    entries.truncate(n);
                    (entries, pos)
                }
                Object::File(node, pos) if node.data.is_none() => {
                    (node.entries(pos.get()).take(64).collect(), pos)
                }
                Object::Disk(ino, _, pos) => (
                    crate::disk::entries(ino.ino)
                        .map_err(errno)?
                        .into_iter()
                        .skip(pos.get())
                        .take(64)
                        .collect(),
                    pos,
                ),
                _ => return Err(-20),
            };
            let mut used = 0;
            for item in entries {
                let name = &item.name[..item.name_len as usize];
                let len = (20 + name.len()).next_multiple_of(8);
                if len > c - used {
                    if used == 0 {
                        return Err(-22);
                    }
                    break;
                }
                let mut rec = vec![0; len];
                let next = (cursor.get() + 1) as u64;
                rec[..8].copy_from_slice(&next.to_ne_bytes());
                rec[8..16].copy_from_slice(&next.to_ne_bytes());
                rec[16..18].copy_from_slice(&(len as u16).to_ne_bytes());
                rec[18] = if item.kind == abi::fs::KIND_DIR { 4 } else { 8 };
                rec[19..19 + name.len()].copy_from_slice(name);
                r.copy_out(b.checked_add(used).ok_or(-14)?, &rec)
                    .map_err(errno)?;
                used += len;
                cursor.set(next as usize);
            }
            used as i64
        }
        204 => {
            if ![0, t.id as usize, t.pid as usize].contains(&a) { return Err(-3); }
            if b < 8 || b % 8 != 0 { return Err(-22); }
            // The x86 scheduler runs guest processes on the boot CPU.
            put(r, c, &1u64).map_err(errno)?;
            8
        }
        309 => {
            if a != 0 { put(r, a, &0u32).map_err(errno)?; }
            if b != 0 { put(r, b, &0u32).map_err(errno)?; }
            0
        }
        229 => {
            if !matches!(a, 0 | 1 | 4..=7) { return Err(-22); }
            if b != 0 { put(r, b, &[0u64, 10_000_000]).map_err(errno)?; }
            0
        }
        35 | 230 => {
            // The scheduler re-enters blocked calls. Preserve the original
            // monotonic deadline across wakeups just as poll does.
            let now = s.ticks * 10_000_000;
            let deadline = if let Some(end) = t.poll_deadline.take() { end } else {
                let (clock, flags, ptr) = if f.rax == 35 { (1, 0, a) } else { (a, b, c) };
                if !matches!(clock, 0 | 1 | 7) || flags > 1 { return Err(-22); }
                let [sec, sub]: [i64; 2] = get(r, ptr).map_err(errno)?;
                if sec < 0 || !(0..1_000_000_000).contains(&sub) { return Err(-22); }
                let ns = (sec as u64).saturating_mul(1_000_000_000).saturating_add(sub as u64);
                let base = match (flags, clock) {
                    (0, _) => 0,
                    (_, 0) => crate::rtc::wall_ns(s.ticks).ok_or(-38)? as u64,
                    _ => now,
                };
                now.saturating_add(ns.saturating_sub(base)).min(u64::MAX - 1)
            };
            if now < deadline {
                t.poll_deadline.set(Some(deadline));
                t.waiting.borrow_mut().clear();
                t.deadline.set(deadline);
                s.parked.push(t);
                return Ok(None);
            }
            0
        }
        228 | 96 | 201 => {
            let ns = if f.rax == 228 && matches!(a, 1 | 4 | 6 | 7) { s.ticks * 10_000_000 }
                else if f.rax != 228 || matches!(a, 0 | 5) { crate::rtc::wall_ns(s.ticks).ok_or(-38)? as u64 }
                else { return Err(-22); };
            let sec = ns / 1_000_000_000;
            if f.rax == 201 {
                if a != 0 { r.copy_out(a, &sec.to_ne_bytes()).map_err(errno)?; }
                sec as i64
            } else {
                let ptr = if f.rax == 228 { b } else { a };
                let sub = if f.rax == 228 { ns % 1_000_000_000 } else { ns % 1_000_000_000 / 1000 };
                if ptr != 0 || f.rax == 228 {
                    let mut value = [0u8;16];
                    value[..8].copy_from_slice(&sec.to_ne_bytes());
                    value[8..].copy_from_slice(&sub.to_ne_bytes());
                    r.copy_out(ptr, &value).map_err(errno)?;
                }
                if f.rax == 96 && b != 0 { r.copy_out(b, &[0;8]).map_err(errno)?; }
                0
            }
        }
        9 => mmap(p, r, a, b, c, d, f.r8 as usize, f.r9)? as i64,
        10 => {
            let end = mapping_end(a, b)?;
            let flags = page_flags(c)?;
            for va in (a..end).step_by(4096) {
                if !p.lx.maps.contains(&va) && !(c == 1 && p.lx.relro.contains(&va)) { return Err(-12); }
            }
            for va in (a..end).step_by(4096) {
                if !r.protect_private(va, flags) { return Err(-12); }
            }
            0
        }
        11 => {
            if b == 0 { return Err(-22); }
            let end = mapping_end(a, b)?;
            if a < MAP_BASE || end > MAP_BASE + (1 << 32) { return Err(-22); }
            let pages: Vec<_> = p.lx.maps.range(a..end).copied().collect();
            for va in pages {
                p.lx.maps.remove(&va);
                r.release_private(va);
            }
            0
        }
        12 => {
            if a > p.lx.brk && a <= 0x28_0400_0000 {
                let old = p.lx.brk.next_multiple_of(4096);
                let new = a.next_multiple_of(4096);
                if map(r, old, new - old, NX | WRITE).is_ok() {
                    p.lx.brk = a;
                }
            }
            p.lx.brk as i64
        }
        13 => {
            if !(1..=64).contains(&a) || d != 8 || (b != 0 && matches!(a, 9 | 19)) {
                return Err(-22);
            }
            let mut sa = [0; 32];
            if b != 0 { r.copy_in(b, &mut sa).map_err(errno)?; }
            if c != 0 {
                let old = p.lx.signals.get(&a).copied().unwrap_or([0; 32]);
                r.copy_out(c, &old).map_err(errno)?;
            }
            if b != 0 { p.lx.signals.insert(a, sa); }
            0
        }
        14 => {
            if d != 8 { return Err(-22); }
            let old = t.signal_mask.get();
            let mut next = old;
            if b != 0 {
                let bits: u64 = get(r, b).map_err(errno)?;
                next = match a {
                    0 => old | bits,
                    1 => old & !bits,
                    2 => bits,
                    _ => return Err(-22),
                } & !((1 << 8) | (1 << 18));
            }
            if c != 0 { put(r, c, &old).map_err(errno)?; }
            t.signal_mask.set(next);
            0
        }
        16 => {
            if !matches!(
                p.get(fd(a)?),
                Ok(Object::Console) | Ok(Object::Channel(Endpoint { terminal: true, .. }))
            ) {
                return Err(-25);
            }
            match b {
                0x5420 => {
                    let Object::Channel(ch) = p.get(fd(a)?).map_err(errno)? else { return Err(-25); };
                    let mut local = ch.local.borrow_mut();
                    let Some(channel::Local::Pty(_, enabled)) = local.as_mut() else { return Err(-25); };
                    *enabled = get::<u32>(r, c).map_err(errno)? != 0;
                    Ok(())
                }
                0x80045430 | 0x40045431 | 0x540e | 0x5414 => {
                    let Object::Channel(ch) = p.get(fd(a)?).map_err(errno)?.clone() else { return Err(-25); };
                    if matches!(b, 0x80045430 | 0x40045431) {
                        let entry = s.ptys.iter_mut().find(|e| e.matches(&ch)).ok_or(-25)?;
                        if b == 0x80045430 { r.copy_out(c, &entry.number.to_ne_bytes()) } else {
                            entry.unlocked = get::<u32>(r, c).map_err(errno)? == 0;
                            Ok(())
                        }
                    } else {
                        let tty = ch.tty.as_ref().ok_or(-25)?;
                        let pid = (t.pid - 5) as u64;
                        if b == 0x540e {
                            tty.control(abi::identity::TTY_CLAIM, 0, pid, p.sid, p.pgid.get(), |_| false).map_err(errno)?;
                            p.lx.tty_io = [Some(Object::Channel(ch.clone())), Some(Object::Channel(ch))];
                        } else {
                            let size = get::<u64>(r, c).map_err(errno)?;
                            tty.control(abi::identity::TTY_RESIZE, size, pid, p.sid, p.pgid.get(), |_| false).map_err(errno)?;
                        }
                        Ok(())
                    }
                }
                0x5401 => r.copy_out(c, &p.lx.term),
                0x5402..=0x5404 => r.copy_in(c, &mut p.lx.term),
                0x540f => {
                    let group = p.lx.foreground.get();
                    let native = if group == 0 { p.pgid.get() } else { group };
                    r.copy_out(c, &((native + 5) as u32).to_ne_bytes())
                }
                0x5410 => {
                    let mut buf = [0; 4];
                    r.copy_in(c, &mut buf).map_err(errno)?;
                    let group = (u32::from_ne_bytes(buf) as u64).checked_sub(5).ok_or(-22i64)?;
                    if group != p.pgid.get() && !s.queue.iter().chain(s.parked.iter()).any(|peer| {
                        if peer.pid == t.pid { return false; }
                        // SAFETY: the scheduler serializes access to other processes.
                        let q = unsafe { &*peer.process.get() };
                        q.sid == p.sid && q.pgid.get() == group
                    }) { return Err(-1); }
                    p.lx.foreground.set(group);
                    Ok(())
                }
                0x5413 => {
                    let size = if let Some(control) = &p.lx.resize {
                        update_size(control);
                        control.1.get()
                    } else { [28, 0, 80, 0, 0, 0, 0, 0] };
                    r.copy_out(c, &size)
                }
                _ => return Err(-25),
            }
            .map_err(errno)?;
            0
        }
        21 | 269 | 439 | 89 | 267 => {
            let at = matches!(f.rax, 269 | 439 | 267);
            let raw = string(r, if at { b } else { a })?;
            let name = at_path(p, if at { a } else { -100isize as usize }, raw)?;
            if matches!(f.rax, 89 | 267) {
                if matches!(name.as_str(), "/dev" | "/dev/pts" | "/dev/ptmx") { return Err(-22); }
                if let Some(number) = name.strip_prefix("/proc/self/fd/") {
                    let index = number.parse::<usize>().map_err(|_| -2)?;
                    let target = match p.get(fd(index)?).map_err(|_| -2)? {
                        Object::Channel(Endpoint { terminal: true, .. }) | Object::Console => "/dev/console",
                        Object::Null => "/dev/null",
                        Object::Urandom => "/dev/urandom",
                        _ => return Err(-2),
                    };
                    let (dst, len) = if at { (c, d) } else { (b, c) };
                    if len == 0 { return Err(-22); }
                    let n = len.min(target.len());
                    r.copy_out(dst, &target.as_bytes()[..n]).map_err(errno)?;
                    return Ok(Some(n as i64));
                }
            }
            let st = stat(s, p, &name)?;
            if matches!(f.rax, 89 | 267) { return Err(-22) } // No symlinks on these volumes.
            let mode = if at { c } else { b };
            if mode & !7 != 0 || f.rax == 439 && d & !(0x100 | 0x200) != 0 { return Err(-22) }
            if let Some(local)=disk(&name)?{crate::disk::check_access(&local,mode as u16).map_err(errno)?;}else if !yarix_fs::permissions::allowed(p.uid,st.uid,st.gid,st.mode as u16,st.kind==abi::fs::KIND_DIR,mode as u16){return Err(-13);}
            0
        }
        22 | 53 | 293 => {
            let pair = f.rax == 53;
            if pair && (a != 1 || b & 15 != 1 || c != 0) { return Err(-93); }
            let flags = if pair { b & !15 } else if f.rax == 293 { b } else { 0 };
            if flags & !(0x80000 | 2048) != 0 {
                return Err(-22);
            }
            let (mut left, mut right) = Endpoint::pair();
            if flags & 2048 != 0 { left.nonblocking.set(true); right.nonblocking.set(true); }
            if pair {
                *left.local.borrow_mut() = Some(channel::Local::Connected(t.pid as u64));
                *right.local.borrow_mut() = Some(channel::Local::Connected(t.pid as u64));
            } else {
                left.rights &= !rights::WRITE;
                right.rights &= !rights::READ;
            }
            let x = p.add(Object::Channel(left)).map_err(errno)? - 1;
            let y = match p.add(Object::Channel(right)) {
                Ok(y) => y - 1,
                Err(e) => {
                    p.handles[x as usize] = None;
                    return Err(errno(e));
                }
            };
            if let Err(e) = put(r, if pair { f.r10 as usize } else { a }, &[x as i32, y as i32]) {
                p.handles[x as usize] = None;
                p.handles[y as usize] = None;
                return Err(errno(e));
            }
            if flags & 0x80000 != 0 {
                p.lx.cloexec.extend([x as usize, y as usize]);
            }
            0
        }
        32 | 33 | 292 | 72 => {
            let obj = p.get(fd(a)?).map_err(errno)?.clone();
            if f.rax == 72 && !matches!(b, 0 | 1030) {
                return Ok(Some(match b {
                    1 => p.lx.cloexec.contains(&a) as i64,
                    2 => {
                        if c & 1 != 0 {
                            p.lx.cloexec.insert(a);
                        } else {
                            p.lx.cloexec.remove(&a);
                        }
                        0
                    }
                    3 => match &obj {
                        Object::Disk(_, flags, _) if flags & abi::fs::WRITE != 0 => {
                            if flags & abi::fs::READ != 0 { 2 } else { 1 }
                        }
                        Object::Socket(sock) => 2 | if sock.nonblocking.get() {2048} else {0},
                        Object::EventFd(_, nb) => 2 | if nb.get() { 2048 } else { 0 },
                        Object::Channel(ep) => i64::from(ep.rights & rights::READ == 0)
                            | if ep.nonblocking.get() { 2048 } else { 0 },
                        _ => 0,
                    },
                    4 if c & !(3 | 2048) == 0 => {
                        if let Object::EventFd(_, nb) = &obj { nb.set(c & 2048 != 0); }
                        if let Object::Socket(sock) = &obj { sock.nonblocking.set(c & 2048 != 0); }
                        if let Object::Channel(ep) = &obj { ep.nonblocking.set(c & 2048 != 0); }
                        0
                    },
                    _ => return Err(-22),
                }));
            }
            let exact = matches!(f.rax, 33 | 292);
            if exact && a == b {
                return if f.rax == 33 {
                    Ok(Some(a as i64))
                } else {
                    Err(-22)
                };
            }
            let new = if exact {
                b
            } else {
                (if f.rax == 72 { c } else { 0 }..64)
                    .find(|i| p.handles.get(*i).is_none_or(Option::is_none))
                    .ok_or(-24)?
            };
            if new >= 64 {
                return Err(-9);
            }
            if p.handles.len() <= new {
                p.handles.resize(new + 1, None);
            }
            forget_epoll_fd(p,new);
            p.handles[new] = Some(obj);
            p.lx.cloexec.remove(&new);
            if (f.rax == 292 && c == 0x80000) || (f.rax == 72 && b == 1030) {
                p.lx.cloexec.insert(new);
            }
            new as i64
        }
        // Linux PIDs include the scheduler offset, native group IDs do not.
        124 if a == 0 || a == t.pid => p.sid as i64 + 5,
        112 => {
            let id = (t.pid - 5) as u64;
            if p.pgid.get() == id || p.lx.children.values().any(|ch| ch.pgid.get() == id) {
                return Err(-1);
            }
            p.sid = id;
            p.pgid.set(id);
            p.lx.foreground = Rc::new(Cell::new(id));
            p.lx.tty_io = [None, None];
            t.pid as i64
        }
        111 => p.pgid.get() as i64 + 5,
        121 if a == 0 || a == t.pid => p.pgid.get() as i64 + 5,
        121 => p.lx.children.get(&a).ok_or(-3)?.pgid.get() as i64 + 5,
        109 => {
            let target = if a == 0 { t.pid } else { a };
            let group = if b == 0 { target } else { b };
            let pgid = if target == t.pid { &p.pgid } else {
                let child = p.lx.children.get(&target).ok_or(-3)?;
                if child.exit.get().is_some() { return Err(-3); }
                &child.pgid
            };
            if p.sid + 5 == target as u64 || group < 5 { return Err(-1); }
            if group != target && group as u64 != p.pgid.get() + 5 &&
                !p.lx.children.values().any(|ch| ch.exit.get().is_none() && ch.pgid.get() + 5 == group as u64) {
                return Err(-1);
            }
            pgid.set((group - 5) as u64);
            0
        }
        39 => t.pid as i64,
        186 => t.id as i64,
        218 => { t.clear_tid.set(a); t.id as i64 }
        56 if a & 0x10000 != 0 => {
            const SHARED: usize = 0x10f00;
            if a & SHARED != SHARED || a & !(SHARED | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000) != 0 { return Err(-38) }
            if b < 16 || b >= (1 << 47) || f.r8 >= (1 << 47) { return Err(-22) }
            p.workers.retain(|w| w.strong_count() != 0);
            if p.workers.len() >= 32 { return Err(-11) }
            let id = s.next_pid;
            let mut frame = *f;
            frame.rax = 0;
            frame.rsp = b as u64;
            let worker = worker_thread(&t, id, frame);
            worker.fsbase.set(if a & 0x80000 != 0 { f.r8 } else { t.fsbase.get() });
            if a & 0x1000000 != 0 { put(r, d, &(id as u32)).map_err(errno)? }
            if a & 0x100000 != 0 { put(r, c, &(id as u32)).map_err(errno)? }
            if a & 0x200000 != 0 { worker.clear_tid.set(d) }
            // New worker is private until enqueued.
            unsafe { *worker.fp.get() = *fp; }
            p.workers.push(Arc::downgrade(&worker));
            s.next_pid += 1;
            s.enqueue_new(worker);
            id as i64
        }
        105 | 106 => {
            if a as u32 != p.uid { return Err(-1); }
            0
        }
        102 | 104 | 107 | 108 => p.uid as i64,
        110 => if p.parent != 0 && s.queue.iter().chain(s.parked.iter())
            .any(|peer| peer.pid as u64 == p.parent + 5) {
            p.parent as i64 + 5
        } else { 1 },
        56 | 57 | 58 => {
            if f.rax == 56 && (!matches!(a & !(0x1200000 | 255), 0 | 0x4100) || a & 255 != 17) {
                return Err(-38);
            }
            let vfork = f.rax == 58 || f.rax == 56 && a & 0x4000 != 0;
            if p.lx.children.len() >= 64 || s.queue.len() + s.parked.len() >= 64 {
                return Err(-11);
            }
            let id = s.next_pid;
            let root = if vfork {
                r.clone()
            } else {
                Rc::new(r.fork(s.image, |_, _| false).map_err(errno)?)
            };
            let mut child_frame = *f;
            child_frame.rax = 0;
            if f.rax == 56 && b != 0 {
                child_frame.rsp = b as u64
            }
            let child = make_thread(id, b"linux", Vec::new(), root, child_frame);
            // SAFETY: new child is private until it enters the run queue.
            unsafe {
                let cs = &mut *child.process.get();
                cs.linux = true;
                cs.parent = (t.pid - 5) as u64;
                cs.pgid.set(p.pgid.get());
                cs.sid = p.sid;
                cs.nice = p.nice;
                cs.nofile = p.nofile;
                cs.uid = p.uid;
                cs.mask = p.lx.umask;
                cs.handles = p.handles.clone();
                cs.lx = p.lx.clone();
                cs.lx.children.clear();
                cs.lx.waiting = None;
                cs.lx.release = None;
                if vfork {
                    let done = Rc::new(Cell::new(false));
                    cs.lx.release = Some(done.clone());
                    p.lx.vfork_wait = Some(done);
                    t.waiting.borrow_mut().clear();
                    t.deadline.set(u64::MAX);
                    s.parked.push(t.clone());
                }
                cs.main = Some(Arc::downgrade(&child));
                *child.fp.get() = *fp;
                child.fsbase.set(t.fsbase.get());
                child.signal_mask.set(t.signal_mask.get());
                p.lx.children.insert(id, ChildState { pgid: cs.pgid.clone(), exit: cs.exit.clone(), event: cs.event.clone() });
            }
            s.next_pid += 1;
            s.enqueue_new(child);
            id as i64
        }
        62 => {
            // Linux getpid/clone expose scheduler IDs. The native signal API
            // expects the public process number, five below the scheduler ID.
            let target = a as i32;
            let sent = if target > 0 {
                signal(s, p.uid, a.checked_sub(5).ok_or(-3)?, b, None)
            } else if target == -1 {
                return Err(-38);
            } else {
                let group = if target == 0 { p.pgid.get() } else {
                    target.unsigned_abs().checked_sub(5).ok_or(-3)? as u64
                };
                let ids: BTreeSet<_> = s.queue.iter().chain(s.parked.iter())
                    .filter(|peer| peer.pid != t.pid && peer.pid >= 5)
                    .filter(|peer| {
                        // SAFETY: serialized scheduler, excluding the current address space.
                        unsafe { (*peer.process.get()).pgid.get() == group }
                    }).map(|peer| peer.pid - 5).collect();
                let mut result = Err(err::NOT_FOUND);
                for id in ids {
                    let sent = signal(s, p.uid, id, b, None);
                    if result.is_err() { result = sent; }
                }
                result
            };
            sent.map_err(|e| match e {
                err::NOT_FOUND => -3,
                err::ACCESS => -1,
                _ => errno(e),
            })?;
            0
        }
        59 => {
            let name = path(&p.lx.cwd, string(r, a)?)?;
            let argv = list(r, b)?;
            let env = list(r, c)?;
            let stored;
            let data = if let Some(local) = disk(&name)? {
                stored = crate::disk::executable(&local).map_err(errno)?;
                stored.as_slice()
            } else {
                program(if name == "/bin/sh" { b"/linux/bin/sh" } else { name.as_bytes() }).ok_or(-2)?
            };
            let child = prepare(r, data).and_then(|load| load.thread(s.image, t.pid, &argv, Vec::new(), &env)).map_err(errno)?;
            // SAFETY: new image has never run. Preserve the PID and exit status object across exec.
            unsafe {
                let cp = &mut *child.process.get();
                cp.parent = p.parent;
                cp.pgid = p.pgid.clone();
                cp.sid = p.sid;
                cp.nice = p.nice;
                cp.nofile = p.nofile;
                cp.uid = p.uid;
                cp.lx.umask = p.lx.umask;
                cp.handles = p.handles.clone();
                for &fd in &p.lx.cloexec {
                    if let Some(h) = cp.handles.get_mut(fd) {
                        *h = None;
                    }
                }
                cp.linux = true;
                cp.exit = p.exit.clone();
                cp.event = p.event.clone();
                cp.main = Some(Arc::downgrade(&child));
                cp.lx.image_name = Rc::from(name.rsplit('/').next().unwrap_or(&name));
                cp.lx.tty_io = p.lx.tty_io.clone();
                cp.lx.resize = p.lx.resize.clone();
                cp.lx.cwd = p.lx.cwd.clone();
                cp.lx.umask = p.lx.umask;
                cp.lx.children = core::mem::take(&mut p.lx.children);
                cp.lx.foreground = p.lx.foreground.clone();
                cp.lx.term = p.lx.term;
                // Ignored dispositions survive exec, caught ones reset to default.
                cp.lx.signals = core::mem::take(&mut p.lx.signals);
                cp.lx.signals.retain(|_, sa| sa[..8] == 1u64.to_ne_bytes());
                child.signal_mask.set(t.signal_mask.get());
                *f = *child.context.get();

                *fp = *child.fp.get();
            }
            p.lx.detach();
            set_fs(0);
            s.retired = Some(t.clone());
            s.current = child;
            0
        }
        61 => {
            if c & !(1 | 2 | 8 | 0x40000000 | 0x80000000 | 0x20000000) != 0 { return Err(-22); }
            let pid = if a as i32 == 0 { -(p.pgid.get() as i64 + 5) } else { a as i32 as i64 };
            let child = p.lx.children.iter().find_map(|(&id, child)| {
                if !child.matches(id, pid) { return None; }
                child.status(c).map(|status| (id, status, child))
            });
            if let Some((id, status, child)) = child {
                if b != 0 { put(r, b, &status).map_err(errno)?; }
                if child.exit.get().is_some() {
                    p.lx.children.remove(&id);
                } else {
                    child.event.set(0);
                }
                p.lx.waiting = None;
                id as i64
            } else {
                if !p
                    .lx
                    .children
                    .iter()
                    .any(|(id, child)| child.matches(*id, pid))
                {
                    return Err(-10);
                }
                if c & 1 != 0 {
                    return Ok(Some(0));
                }
                p.lx.waiting = Some((pid, c));
                t.waiting.borrow_mut().clear();
                t.deadline.set(u64::MAX);
                s.parked.push(t);
                return Ok(None);
            }
        }
        79 => {
            if b <= p.lx.cwd.len() {
                return Err(-34);
            }
            r.copy_out(a, p.lx.cwd.as_bytes()).map_err(errno)?;
            r.copy_out(a + p.lx.cwd.len(), &[0]).map_err(errno)?;
            (p.lx.cwd.len() + 1) as i64
        }
        80 => {
            let name = path(&p.lx.cwd, string(r, a)?)?;
            let st = stat(s, p, &name)?;
            if st.kind != abi::fs::KIND_DIR {
                return Err(-20);
            }
            if let Some(local) = disk(&name)? {
                crate::disk::check_access(&local, 1).map_err(errno)?;
            } else if !yarix_fs::permissions::allowed(p.uid, st.uid, st.gid, st.mode as u16, true, 1) {
                return Err(-13);
            }
            p.lx.cwd = name;
            0
        }
        158 if a == 0x1002 && b < 1 << 47 => {
            set_fs(b as u64);
            t.fsbase.set(b as u64);
            0
        }
        _ => return Err(-38),
    };
    Ok(Some(value))
}
pub(super) struct Image<'a> {
    data: &'a [u8],
    parsed: elf::Parsed,
    bias: usize,
}

pub(super) struct Load<'a> {
    main: Image<'a>,
    interpreter: Option<Image<'static>>,
}

impl<'a> Image<'a> {
    fn parse(data: &'a [u8], pie_base: usize) -> ResultL<Self> {
        let bias = if data.get(16..18) == Some(&[3, 0]) { pie_base } else { 0 };
        let parsed = elf::parse_with_bias(&|off, out| {
            out.copy_from_slice(data.get(off..off.checked_add(out.len()).ok_or(err::BAD_ELF)?)
                .ok_or(err::BAD_ELF)?);
            Ok(())
        }, data.len(), 62, CODE, err::BAD_ELF, bias)?;
        Ok(Self { data, parsed, bias })
    }

    fn interpreter(&self) -> ResultL<Option<&[u8]>> {
        let offset = u64::from_le_bytes(self.data[32..40].try_into().unwrap()) as usize;
        let count = u16::from_le_bytes(self.data[56..58].try_into().unwrap()) as usize;
        let mut result = None;
        for ph in self.data[offset..offset + count * 56].chunks_exact(56) {
            if ph[..4] != 3u32.to_le_bytes() { continue; }
            let start = u64::from_le_bytes(ph[8..16].try_into().unwrap()) as usize;
            let size = u64::from_le_bytes(ph[32..40].try_into().unwrap()) as usize;
            let name = self.data.get(start..start.checked_add(size).ok_or(err::BAD_ELF)?)
                .and_then(|s| s.strip_suffix(&[0])).ok_or(err::BAD_ELF)?;
            if result.replace(name).is_some() { return Err(err::BAD_ELF); }
        }
        Ok(result)
    }
}

pub(super) fn prepare<'a>(current: &Root, data: &'a [u8]) -> ResultL<Load<'a>> {
    let main = Image::parse(data, 0x4_0000_0000)?;
    let interpreter = match main.interpreter()? {
        None => None,
        Some(name) => {
            let file = match name {
                b"/lib64/ld-linux-x86-64.so.2" => &b"/linux/lib/ld-linux-x86-64.so.2"[..],
                b"/lib/ld-musl-x86_64.so.1" => &b"/linux/lib/ld-musl-x86_64.so.1"[..],
                _ => return Err(err::UNSUPPORTED),
            };
            let ld = Image::parse(program(file).ok_or(err::NOT_FOUND)?, 0x8_0000_0000)?;
            if ld.bias == 0 || ld.interpreter()?.is_some() { return Err(err::BAD_ELF); }
            Some(ld)
        }
    };
    let mut ranges = Vec::new();
    let mut budget = memory::available().saturating_sub(1536);
    for seg in main.parsed.segments.iter().chain(interpreter.iter().flat_map(|ld| ld.parsed.segments.iter())) {
        let base = seg.vaddr & !4095;
        let pages = (seg.vaddr + seg.memsz - base).div_ceil(4096);
        let end = base + pages * 4096;
        if ranges.iter().any(|&(lo, hi)| base < hi && end > lo) { return Err(err::BAD_ELF); }
        ranges.push((base, end));
        budget = budget.checked_sub(pages).ok_or(err::NO_MEMORY)?;
        for i in 0..pages {
            let va = base + i * 4096;
            if current.mapped(va) && current.copy_in(va, &mut [0]).is_err() {
                return Err(err::BAD_ELF);
            }
        }
    }
    Ok(Load { main, interpreter })
}

impl Load<'_> {
    pub(super) fn thread(&self, kernel: usize, id: usize, args: &[u8], handles: Vec<Object>, env: &[u8]) -> ResultL<Arc<Thread>> {
        let root = Rc::new(Root::kernel(kernel));
        map_image(&root, self.main.data, &self.main.parsed);
        let mut entry = self.main.parsed.entry;
        let mut base = 0;
        if let Some(ld) = &self.interpreter {
            map_image(&root, ld.data, &ld.parsed);
            entry = ld.parsed.entry;
            base = ld.bias;
        }
        let child = start_thread(root, entry, id, args, handles);
        // SAFETY: this new process is unpublished and exclusively initialized here.
        let state = unsafe { &mut *child.process.get() };
        for segment in self.main.parsed.segments.iter().chain(self.interpreter.iter().flat_map(|ld| ld.parsed.segments.iter())) {
            if segment.flags & elf::PF_W != 0 {
                state.lx.relro.extend(((segment.vaddr & !4095)..segment.vaddr + segment.memsz).step_by(4096));
            }
        }
        let sp = stack(&child.root, startup_args(args).0, env, self.main.data, self.main.bias, base)?;
        // SAFETY: the scheduler has not received this new thread.
        unsafe { (*child.context.get()).rsp = sp as u64; }
        Ok(child)
    }
}
