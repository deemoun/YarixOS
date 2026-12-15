//! Native bootstrap syscall subset. Each process owns its handles and all user
//! copies walk that process's page tables. The boot CPU serializes syscalls.
#[path="linux.rs"]
pub(super) mod linux;
#[path="sockets.rs"] mod sockets;
use super::channel::Endpoint;
use super::*;
use alloc::{rc::Rc, vec};
use core::cell::Cell;
use yarixos_abi::{self as abi, err, info, obj, rights, signals, sys};
// Keep ordinary VMOs contiguous in metadata. File aliases alone need
// independent per-page ownership across different mapping extents.
pub(super) enum Frames {
    Owned(Vec<memory::FramePage>),
    Display(Rc<Vec<memory::FramePage>>),
    Shared(Vec<Rc<memory::FramePage>>),
}
impl Frames {
    fn len(&self) -> usize {
        match self {
            Self::Owned(v) => v.len(),
            Self::Display(v) => v.len(),
            Self::Shared(v) => v.len(),
        }
    }
    fn is_empty(&self) -> bool { self.len() == 0 }
    fn get(&self, i: usize) -> Option<&memory::FramePage> {
        match self {
            Self::Owned(v) => v.get(i),
            Self::Display(v) => v.get(i),
            Self::Shared(v) => v.get(i).map(Rc::as_ref),
        }
    }
}
impl core::ops::Index<usize> for Frames {
    type Output = memory::FramePage;
    fn index(&self, i: usize) -> &Self::Output { self.get(i).unwrap() }
}
const HEAP: usize = 0x20_0000_0000;
const MAX_HEAP: usize = 64 << 20;

pub(super) fn program(path: &[u8]) -> Option<&'static [u8]> {
    crate::image::lookup(path)?
        .data
        .filter(|d| d.starts_with(b"\x7fELF"))
}

#[derive(Clone)]
pub(super) enum Object {
    Resource(u32),
    Media(alloc::sync::Arc<dyn crate::removable::Node>,Rc<Cell<usize>>),
    Disk(Rc<crate::disk::OpenFile>, u32, Rc<Cell<usize>>),
    Display(Rc<core::cell::RefCell<Rc<Vec<memory::FramePage>>>>, Rc<Cell<u64>>),
    Socket(Rc<sockets::Socket>),
    NetWatch(Rc<Cell<u64>>),
    Watch(Rc<Cell<u64>>,bool),
    Epoll(Rc<core::cell::RefCell<alloc::collections::BTreeMap<usize,(u32,u64)>>>),
    Null,
    Urandom,
    Route(Rc<linux::inet::Route>),
    EventFd(Rc<core::cell::RefCell<linux::eventfd::Counter>>, Rc<Cell<bool>>),
    Timer(Rc<Cell<u64>>),
    Worker(Rc<Cell<bool>>),
    Input,
    Console,
    File(crate::image::Node, Rc<core::cell::Cell<usize>>),
    Channel(Endpoint),
    Memory(Rc<Frames>, u32),
    Child(usize, Rc<Cell<Option<i64>>>, alloc::sync::Weak<Thread>, Rc<Cell<u64>>, Rc<Cell<u32>>),
}
pub(super) struct ProcessState {
    pub(super) sandbox: crate::sandbox::Policy,
    pub(super) linux: bool,
    pub(super) lx: linux::State,
    pub(super) parent: u64,
    pub(super) sid: u64,
    pub(super) pgid: Rc<Cell<u64>>,
    event: Rc<Cell<u32>>,
    stopped: Cell<bool>,
    pending: Cell<u32>,
    senders: core::cell::RefCell<Vec<(usize, usize, u32, Option<usize>)>>,
    before_exec: bool,
    notify_child: bool,
    signal_entry: u64,
    pub(super) nice: u64,
    pub(super) nofile: usize,
    pub(super) uid: u32,
    mask: u16,
    pub(super) auth: u32,
    module_updater: bool,
    display_client: bool,
    w16_diagnostics: bool,
    dso_slots: u16,
    terminal: bool,
    handles: Vec<Option<Object>>,
    pub(super) mappings: Vec<(usize, Rc<Frames>, usize, usize, bool)>,
    main: Option<alloc::sync::Weak<Thread>>,
    workers: Vec<alloc::sync::Weak<Thread>>,
    exit: Rc<Cell<Option<i64>>>,
}
impl ProcessState {
    // Callers reserve room for a split before changing any translations.
    fn remove_mappings(&mut self, root: &memory::Root, start: usize, end: usize) {
        for i in (0..self.mappings.len()).rev() {
            let (base, _, _, size, _) = self.mappings[i];
            let lo = start.max(base);
            let hi = end.min(base + size);
            if lo >= hi { continue; }
            let (_, pages, offset, _, writable) = self.mappings.swap_remove(i);
            for va in (lo..hi).step_by(4096) {
                if pages.is_empty() { root.release_private(va); }
                else { root.unmap_vmo(va, pages[(offset + va - base) / 4096].0); }
            }
            if base < lo { self.mappings.push((base,pages.clone(),offset,lo-base,writable)); }
            if hi < base+size { self.mappings.push((hi,pages,offset+hi-base,base+size-hi,writable)); }
            if abi::vm::dso_slot(base) && lo == base && hi == base+size {
                self.dso_slots &= !(1 << ((base-abi::vm::DSO_START)/abi::vm::DSO_STEP));
            }
        }
    }

    pub(super) fn new(handles: Vec<Object>) -> Self {
        Self {
            sandbox: Default::default(),
            linux: false, lx: Default::default(),
            event: Default::default(), stopped: Cell::new(false), pending: Cell::new(0), senders: Default::default(),
            before_exec: false, notify_child: false, signal_entry: 0,
            parent:0,sid:1,pgid:Rc::new(Cell::new(1)),nice:0,nofile:64,uid:1000,mask:0o022,auth:0,
            module_updater: false,
            display_client: false,
            w16_diagnostics: false,
            dso_slots: 0,
            terminal:false,
            workers: Vec::new(),
            main: None,
            handles: handles.into_iter().map(Some).collect(),
            mappings: Vec::new(),
            exit: Rc::new(Cell::new(None)),
        }
    }
    fn get(&self, h: usize) -> Result<&Object, i64> {
        self.handles
            .get(h.wrapping_sub(1))
            .and_then(Option::as_ref)
            .ok_or(err::BAD_HANDLE)
    }
    fn add(&mut self, o: Object) -> Result<i64, i64> {
        if self.handles.iter().filter(|h| h.is_some()).count() >= self.nofile {
            return Err(err::LIMIT);
        }
        if let Some(i) = self.handles.iter().position(Option::is_none) {
            self.handles[i] = Some(o);
            return Ok((i + 1) as i64);
        }
        if self.handles.len() >= 64 {
            return Err(err::NO_MEMORY);
        }
        self.handles.push(Some(o));
        Ok(self.handles.len() as i64)
    }
}
// SAFETY: the following kernel-to-user ABI records consist entirely of integer
// fields without padding (as defined by yarixos_abi).
fn put<T: Copy>(root: &Root, p: usize, v: &T) -> Result<(), i64> {
    // SAFETY: used only with initialized, padding-free ABI records and integers.
    let bytes = unsafe { core::slice::from_raw_parts((v as *const T).cast(), size_of::<T>()) };
    root.copy_out(p, bytes)
}
fn put_stat(root: &Root, ptr: usize, len: usize, s: &abi::Stat) -> Result<(), i64> {
    if len == 64 {
        return put(root, ptr, &s.legacy());
    }
    if len < size_of::<abi::Stat>() {
        return Err(err::BUFFER_TOO_SMALL);
    }
    put(root, ptr, s)
}
fn get<T: Copy>(root: &Root, p: usize) -> Result<T, i64> {
    let mut v = core::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: callers use integer-only ABI records accepting every bit pattern.
    unsafe {
        let bytes = core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), size_of::<T>());
        root.copy_in(p, bytes)?;
        Ok(v.assume_init())
    }
}
pub(super) fn startup(
    root: &Root,
    id: usize,
    base: usize,
    size: usize,
    args: &[u8],
    handles: usize,
) {
    let numbers = base + 128;
    let argv = base + 512;
    for i in 0..handles {
        put(root, numbers + i * 4, &(i as u32 + 1)).unwrap();
    }
    root.copy_out(argv, args).unwrap();
    put(
        root,
        base,
        &abi::StartupInfo {
            magic: abi::STARTUP_MAGIC,
            version: abi::STARTUP_VERSION,
            pid: (id - 5) as _,
            args: argv as _,
            args_len: args.len() as _,
            argc: args.split(|&c| c == 0).count() as _,
            handle_count: handles as _,
            handles: numbers as _,
            stack_base: base as _,
            stack_size: size as _,
        },
    )
    .unwrap();
}
fn worker_thread(current: &Thread, id: usize, frame: Frame) -> Arc<Thread> {
    Arc::new(Thread {
                process: current.process.clone(),
                root: current.root.clone(),
                name: current.name,
                fsbase: Default::default(),
                clear_tid: Default::default(),
                poll_deadline: Default::default(),
                signal_mask: Cell::new(current.signal_mask.get()),
                cancel_entry: Default::default(), directed: Default::default(), interrupted: Default::default(),
                errno_cell: Default::default(),
                cpu_ticks: AtomicU64::new(0),
                pid: current.pid,
                id,
                waiting: Default::default(),
                deadline: Cell::new(u64::MAX),
                lock_wait: Cell::new(None),
                futex: Cell::new(None),
                terminated: Default::default(),
                fp: UnsafeCell::new(FpState::initial()),
                schedule: AtomicU64::new(0),
                vruntime: AtomicU64::new(current.vruntime.load(Ordering::Relaxed)),
                context: UnsafeCell::new(frame),
            })
}
pub(super) fn exit_worker(t: &Thread, addr: usize, len: usize) {
    // SAFETY: native syscall execution is serialized with interrupts masked.
    let state = unsafe { &mut *t.process.get() };
    if let Some(i) = state
        .mappings
        .iter()
        .position(|v| v.0 == addr && v.3 == len)
    {
        for off in (0..len).step_by(4096) {
            t.root.unmap_user(addr + off);
        }
        state.mappings.swap_remove(i);
    }
    t.terminated.set(true);
}
pub(super) fn deliver(task: &Thread, f: &mut Frame, fp: &FpState) {
    // SAFETY: selected thread is quiescent and runs only after this interrupt returns.
    let p = unsafe { &mut *task.process.get() };
    let cancel = task.cancel_entry.replace(0);
    if cancel != 0 {
        f.rip = cancel as u64;
        f.flags &= !(1 << 10);
        f.rsp = (f.rsp.saturating_sub(144) & !15) + 8;
        return;
    }
    let directed = task.directed.get() != 0;
    if !directed && task.id != task.pid { return; }
    let pending = if directed { &task.directed } else { &p.pending };
    let bits = pending.get();
    if bits == 0 || task.interrupted.borrow().is_some() || p.signal_entry == 0 { return; }
    let sig = bits.trailing_zeros();
    pending.set(bits & !(1 << sig));
    *task.interrupted.borrow_mut() = Some(alloc::boxed::Box::new((*f, *fp)));
    f.rdi = sig as u64;
    f.rsi = 0;
    f.rdx = 0;
    f.rcx = 0;
    f.r8 = 0;
    let senders = p.senders.get_mut();
    if directed {
        f.rsi = (task.pid - 5) as u64;
        f.rdx = p.uid as u64;
    } else if let Some(i) = senders.iter().position(|s| s.0 == sig as usize) {
        let (_, pid, uid, value) = senders.swap_remove(i);
        f.rsi = pid as u64;
        f.rdx = uid as u64;
        f.rcx = value.unwrap_or(0) as u64;
        f.r8 = value.is_some() as u64;
    }
    f.rip = p.signal_entry;
    f.flags &= !(1 << 10); // SysV handlers enter with DF clear.
    // Preserve the interrupted SysV red zone and emulate a call's stack alignment.
    f.rsp = (f.rsp.saturating_sub(144) & !15) + 8;
}

fn signal(s: &mut Scheduler, uid: u32, pid: usize, sig: usize, value: Option<usize>) -> Result<(), i64> {
    if !matches!(sig, 0..=15 | 17..=31) {
        return Err(err::INVALID);
    }
    let id = pid.checked_add(5).ok_or(err::INVALID)?;
    if id == s.current.pid {
        return if sig == 0 { Ok(()) } else { Err(err::UNSUPPORTED) };
    }
    let t = s
        .queue
        .iter()
        .chain(s.parked.iter())
        .find(|t| t.pid == id)
        .cloned()
        .ok_or(err::NOT_FOUND)?;
    // SAFETY: this target belongs to another process and the syscall is serialized.
    let state = unsafe { &*t.process.get() };
    if uid != 0 && state.uid != uid {
        return Err(err::ACCESS);
    }
    if sig != 0 {
        if id <= 6 || state.auth != 0 || state.display_client {
            return Err(err::ACCESS);
        }
        if matches!(sig, 17 | 23 | 28) && state.signal_entry == 0 { return Ok(()); }
        let sender = s.current.pid - 5;
        let enqueue = || {
            if state.pending.get() & (1 << sig) == 0 {
                state.senders.borrow_mut().push((sig, sender, uid, value));
                state.pending.set(state.pending.get() | (1 << sig));
            }
        };
        if sig == 19 || (matches!(sig, 20..=22) && state.signal_entry == 0) {
            if !state.stopped.replace(true) {
                state.event.set(signals::STOPPED);
                let tasks: Vec<_> = s.queue.iter().filter(|v| v.pid == id).cloned().collect();
                for task in tasks {
                    s.queue.take(Arc::as_ptr(&task));
                    s.parked.push(task);
                }
            }
        } else if sig == 18 {
            if state.stopped.replace(false) {
                state.event.set(signals::CONTINUED);
                for i in (0..s.parked.len()).rev() {
                    if s.parked[i].pid == id {
                        let task = s.parked.swap_remove(i);
                        s.enqueue_woken(task);
                    }
                }
            }
            if state.signal_entry != 0 { enqueue(); }
        } else if sig != 9 && state.signal_entry != 0 {
            enqueue();
        } else {
            stop_group(s, &t, -(sig as i64));
        }
    }
    Ok(())
}
fn stop_group(s: &mut Scheduler, t: &Thread, code: i64) {
    // SAFETY: caller owns the boot CPU scheduler and the target's state is quiescent.
    let state = unsafe { &*t.process.get() };
    if state.display_client {
        crate::ps2::clear_keys();
        crate::screen::release();
        crate::bootlog::append(b"Compositor exited; framebuffer console restored\n");
    }
    let _=crate::audio::finish(t.id); crate::hda::cancel(t.id);
    state.lx.detach();
    state.exit.set(Some(code));
    if let Some(parent) = s.queue.iter().chain(s.parked.iter())
        .find(|p| p.pid == p.id && p.pid == state.parent as usize + 5 && p.pid != s.current.pid)
    {
        // SAFETY: the parent is off CPU during this scheduler operation.
        let process = unsafe { &*parent.process.get() };
        if process.notify_child && process.signal_entry != 0 {
            process.pending.set(process.pending.get() | (1 << 17));
        }
    }
    for worker in state.workers.iter().filter_map(|w| w.upgrade()) {
        let _=crate::audio::finish(worker.id); crate::hda::cancel(worker.id);
        worker.terminated.set(true);
        s.queue.take(Arc::as_ptr(&worker));
    }
    s.parked.retain(|v| v.pid != t.pid);
    if let Some(main) = state.main.as_ref().and_then(|w| w.upgrade()) {
        s.queue.take(Arc::as_ptr(&main));
    }
}
pub(super) fn finish(s: &mut Scheduler, code: i64) {
    let t = s.current.clone();
    stop_group(s, &t, code);
}
fn readiness(p: &ProcessState, it: &abi::WaitItem, now: u64) -> Result<u32, i64> {
    if it.handle == 0 && p.linux && let Some(control) = &p.lx.resize {
        return Ok(control.0.signals() & signals::READABLE);
    }
    let ready = match p.get(it.handle as usize)? {
        Object::Channel(ch) => {
            if ch.rights & rights::WAIT == 0 {
                return Err(err::ACCESS);
            }
            ch.signals()
        }
        Object::Route(route) => route.signals(),
        Object::EventFd(count, _) => count.borrow().signals(),
        Object::Display(..) => signals::PRESENT_DONE,
        Object::Worker(done) if done.get() => signals::TERMINATED,
        Object::Socket(sock)=>sock.signals(),
        Object::NetWatch(seen) if seen.get()!=crate::ethernet::generation()=>signals::SIGNALED,
        Object::Watch(seen,log) if seen.get()!=crate::bootlog::generation(*log)=>signals::SIGNALED,
        Object::Timer(t) if t.get() <= now => signals::SIGNALED,
        Object::File(..) | Object::Media(..) | Object::Disk(..) => signals::READABLE,
        Object::Input => {
            if crate::ps2::event_ready() {
                signals::READABLE
            } else {
                0
            }
        }
        Object::Console => {
            signals::WRITABLE
                | if crate::console::ready() {
                    signals::READABLE
                } else {
                    0
                }
        }
        Object::Child(_, code, _, _, event) => {
            if code.get().is_none() {
                event.get()
            } else {
                signals::TERMINATED
            }
        }
        _ => 0,
    };
    Ok(ready & it.signals)
}
pub(super) fn has_deadline(t: &Thread) -> bool {
    // SAFETY: only called for parked tasks by the boot CPU with interrupts masked.
    unsafe {
        let p = &*t.process.get();
        t.deadline.get() != abi::DEADLINE_INFINITE || t.waiting.borrow().iter().any(|it|matches!(p.get(it.handle as usize),Ok(Object::Timer(t)) if t.get()!=abi::DEADLINE_INFINITE))
    }
}
pub(super) fn wake(s: &mut Scheduler) {
    for i in (0..s.parked.len()).rev() {
        // SAFETY: parked process state is stable under the boot CPU's interrupt gate.
        let p = unsafe { &*s.parked[i].process.get() };
        if p.stopped.get() { continue; }
        let directed = s.parked[i].directed.get() != 0;
        let interrupted = (directed || (p.pending.get() != 0 && s.parked[i].id == s.parked[i].pid))
            && s.parked[i].interrupted.borrow().is_none();
        let lock_ready = s.parked[i].lock_wait.get().is_some_and(|(ino, exclusive)| {
            !s.file_locks.iter().any(|(key, owner, ex)| *key == ino && (*ex || exclusive)
                && owner.strong_count() != 0)
        });
        if s.parked[i].cancel_entry.get() != 0 || interrupted || lock_ready || p.lx.wait_ready() || s.parked[i]
            .waiting
            .borrow()
            .iter()
            .any(|it| readiness(p, it, s.ticks * 10_000_000).is_ok_and(|r| r != 0))
            || crate::audio::done(s.parked[i].id) || crate::hda::captured(s.parked[i].id)
            || s.parked[i].deadline.get() <= s.ticks * 10_000_000
        {
            let task = s.parked.swap_remove(i);
            task.lock_wait.set(None);
            if interrupted {
                // SAFETY: this task is off both queues and its saved trap frame is private.
                let frame = unsafe { &mut *task.context.get() };
                let sleep = frame.rax == sys::FUTEX_WAIT && (directed || frame.r10 == 1);
                if frame.vector == 128 && (sleep || matches!(frame.rax, sys::OBJECT_WAIT_MANY | sys::FILE_LOCK)) {
                    if sleep { task.futex.set(None); }
                    // The scheduler rewound the blocked int 0x80. Complete it with EINTR.
                    frame.rip += 2;
                    frame.rax = (-err::CANCELED) as u64;
                    task.waiting.borrow_mut().clear();
                }
            }
            s.enqueue_woken(task);
        }
    }
}
pub(super) struct Activity {
    sender: Endpoint,
    observer: usize,
    dropped: u64,
}

fn note(s: &mut Scheduler, op: &str, path: &str, n: Option<usize>, to: Option<&str>) {
    use core::fmt::Write;
    let Some(session) = s.activity.as_mut() else { return };
    if session.sender.signals() & signals::PEER_CLOSED != 0 {
        s.activity = None;
        return;
    }
    if session.observer == s.current.pid { return; }
    let name = core::str::from_utf8(&s.current.name).unwrap_or("?").trim_end_matches('\0');
    let mut line = alloc::format!("{}\t{}\t{}\t{op}\t", session.dropped, s.ticks * 10, s.current.pid - 5);
    if let Some(count) = n { let _ = write!(line, "{count}"); } else { line.push('-'); }
    let _ = write!(line, "\t{}\t/data{}", name.escape_debug(), path.escape_debug());
    if let Some(dst) = to { let _ = write!(line, " -> /data{}", dst.escape_debug()); }
    session.dropped = if session.sender.send(line.into_bytes(), Vec::new()).is_ok() {
        0
    } else { session.dropped.saturating_add(1) };
}

pub(super) fn call(s: &mut Scheduler, f: &mut Frame, fp: &mut FpState) -> Result<Option<i64>, i64> {
    let current = s.current.clone();
    let root = &current.root;
    // SAFETY: this is the sole boot CPU, executing an interrupt gate with IF clear.
    let p = unsafe { &mut *current.process.get() };
    if let Some(value) = p.sandbox.check(f.rax,f.rdi)? {
        return Ok(Some(value as i64));
    }
    let _actor=crate::disk::caller(p.uid);
    let (a, b, c, d) = (
        f.rdi as usize,
        f.rsi as usize,
        f.rdx as usize,
        f.r10 as usize,
    );
    let policy = &p.sandbox;
    let bytes = |addr, size, max| {
        if size > max {
            return Err(err::TOO_BIG);
        }
        let mut out = vec![0; size];
        root.copy_in(addr, &mut out)?;
        if policy.bits()!=0 && matches!(f.rax,sys::FS_STAT|sys::FS_OPEN) {
            policy.path(core::str::from_utf8(&out).map_err(|_|err::INVALID)?,
                if f.rax==sys::FS_OPEN {c as u32} else {0})?;
        }
        Ok(out)
    };
    let disk_path = |raw: &[u8]| {
        let path = crate::disk::path(raw)?;
        if !p.module_updater
            && path
                .as_deref()
                .is_some_and(|s| s == "/modules" || s.starts_with("/modules/"))
        {
            return Err(err::ACCESS);
        }
        Ok(path)
    };
    let threads = || core::iter::once((&s.current,abi::state::RUNNING))
        .chain(s.queue.iter().map(|t|(t,abi::state::READY)))
        .chain(s.parked.iter().map(|t|(t,abi::state::BLOCKED)))
        .filter(|(t,_)|t.pid>=6);
    let peers = || threads().filter(|(t,_)| t.pid != current.pid).map(|(t,_)| {
        // SAFETY: other processes are quiescent during this serialized syscall.
        (t.pid - 5, unsafe { &*t.process.get() })
    });
    let group_exists = |g| p.pgid.get() == g ||
        peers().any(|(_, peer)| peer.uid == p.uid && peer.sid == p.sid && peer.pgid.get() == g);
    // Build a snapshot only on demand. Count distinct address spaces, so
    // splitting a region during unmap does not turn private RAM into shared RAM.
    let memory_accounting = || {
        let process = |t: &Thread| {
            if t.pid == current.pid { &*p } else {
                // SAFETY: other processes are quiescent during this syscall.
                unsafe { &*t.process.get() }
            }
        };
        let mut owners = alloc::collections::BTreeMap::new();
        for (t, _) in threads().filter(|(t, _)| t.id == t.pid) {
            for (_, frames, _, _, _) in &process(t).mappings {
                if Rc::strong_count(frames) == 1 { continue; }
                let (last, count) = owners.entry(Rc::as_ptr(frames)).or_insert((0, 0u64));
                if *last != t.pid {
                    *last = t.pid;
                    *count += 1;
                }
            }
        }
        move |task: &Thread, row: &mut abi::ProcInfo| {
            row.private_bytes = task.root.private_bytes();
            row.pss_bytes = row.private_bytes;
            let mut charge = |bytes: u64, count: u64| {
                if count == 1 { row.private_bytes += bytes; }
                else { row.shared_bytes += bytes; }
                row.pss_bytes += bytes / count;
            };
            for (_, frames, _, length, _) in &process(task).mappings {
                // Lazy reservations have no VMO frames. Faulted pages are
                // already included in root.private_bytes().
                if frames.is_empty() { continue; }
                let count = owners.get(&Rc::as_ptr(frames)).map_or(1, |v| v.1);
                charge(*length as u64, count);
            }
            for text in task.root.3.get().into_iter().chain(task.root.4.get()) {
                charge(text.pages.len() as u64 * 4096, Rc::strong_count(text) as u64);
            }
            row.mem_bytes = row.private_bytes + row.shared_bytes;
        }
    };
    if matches!(f.rax,sys::FS_STAT|sys::FS_OPEN){
        let raw=bytes(a,b,4096)?;
        let mut parts=core::str::from_utf8(&raw).map_err(|_|err::INVALID)?.split('/').filter(|s|!s.is_empty()&&*s!=".");
        if let Some(root_name @ ("proc"|"sys"))=parts.next(){
            let total=crate::bootinfo::get().ram.as_slice().iter().map(|(lo,hi)|(hi-lo) as u64).sum();
            let mut tree=crate::removable::procfs::Tree::new(root_name=="sys",1,total,(memory::available()*4096)as _,s.ticks*10000000);
            if root_name=="proc"{
                let account = memory_accounting();
                for (t,state) in threads().filter(|(t,_)|t.pid==t.id){
                    // SAFETY: ProcInfo contains integers and arrays only.
                    let mut row: abi::ProcInfo = unsafe { core::mem::zeroed() };
                    row.pid = (t.pid - 5) as u64;
                    // SAFETY: other processes cannot execute during this syscall.
                    row.parent = if t.pid == current.pid {
                        p.parent
                    } else {
                        unsafe { (*t.process.get()).parent }
                    };
                    row.name = t.name;
                    row.state = state;
                    account(t, &mut row);
                    for (worker, _) in threads().filter(|(th, _)| th.pid == t.pid) {
                        row.threads += 1;
                        row.cpu_ns += worker.cpu_ticks.load(Ordering::Relaxed) * 10000000;
                    }
                    let state = if t.pid == current.pid {
                        &*p
                    } else {
                        // SAFETY: other processes cannot execute during this syscall.
                        unsafe { &*t.process.get() }
                    };
                    tree.process(&row, t.pid == current.pid, &state.sandbox, (t.root.4.get().is_some(),state.dso_slots.count_ones() as usize))
                }
            }
            let mut node: Arc<dyn crate::removable::Node> = Arc::new(tree);
            for part in parts {
                node = node.lookup(part)?;
            }
            if f.rax == sys::FS_STAT {
                put_stat(root, c, d, &node.stat())?;
                return Ok(Some(0));
            }
            if c as u32 & !(abi::fs::READ | abi::fs::DIRECTORY) != 0 {
                return Err(err::READ_ONLY);
            }
            if c as u32 & abi::fs::DIRECTORY != 0 && node.kind() != abi::fs::KIND_DIR {
                return Err(err::NOT_DIR);
            }
            return Ok(Some(p.add(Object::Media(node, Rc::default()))?));
        }
    }
    let n = match f.rax {
        sys::MEDIA_EJECT => {
            if !matches!(p.get(a)?, Object::Resource(mask) if mask & rights::MEDIA_EJECT != 0) { return Err(err::ACCESS); }
            crate::removable::eject(b as u64)?;
            0
        }
        sys::DISK_RESIZE => {
            if !matches!(p.get(a)?, Object::Resource(mask) if mask & rights::DISK_RESIZE != 0) {return Err(err::ACCESS)}
            crate::disk::resize(b,c,d as u64,f.r8)? as i64
        }
        sys::DISK_READ => {
            if !matches!(p.get(a)?, Object::Resource(mask) if mask & rights::DISK_READ != 0) { return Err(err::ACCESS); }
            let count = f.r8 as usize;
            if count == 0 || count > 65536 { return Err(err::INVALID); }
            let mut data = vec![0; count];
            crate::disk::backup_read(b,c as u64,&mut data)?;
            root.copy_out(d,&data)?;
            0
        }
        sys::SYS_POWEROFF => {
            if !matches!(p.get(a)?, Object::Resource(mask) if mask & rights::POWER != 0) { return Err(err::ACCESS); }
            if b != 0 { return Err(err::UNSUPPORTED); }
            let sleep = crate::platform::SLEEP.get().ok_or(err::UNSUPPORTED)?;
            match crate::disk::sync() {
                Ok(()) | Err(err::NOT_FOUND) => {}
                Err(e) => return Err(e),
            }
            sleep.off();
            return Err(err::UNSUPPORTED);
        }
        sys::RANDOM => {
            // The runtime uses a zero-length request to probe entropy availability.
            if b == 0 && !linux::hw_random(&mut [0u8; 8]) {
                return Err(err::UNSUPPORTED);
            }
            if b > 1 << 20 { return Err(err::LIMIT); }
            let mut buf = [0u8; 256];
            for off in (0..b).step_by(buf.len()) {
                let n = (b-off).min(buf.len());
                if !linux::hw_random(&mut buf[..n]) { return Err(err::UNSUPPORTED); }
                root.copy_out(a.checked_add(off).ok_or(err::FAULT)?, &buf[..n])?;
            }
            b as i64
        }
        sys::SYS_INFO if a==info::PANEL_BATTERY as usize=>{
            if c<2{return Err(err::BUFFER_TOO_SMALL)}
            let Some(reading)=crate::battery::panel() else{return Ok(Some(0))};
            root.copy_out(b,&reading)?;2
        }
        sys::SOCKET_CREATE..=sys::SOCKET_INFO => {
            let now=s.ticks*10_000_000;
            let result=sockets::call(p,root,f,now);
            if result==Err(err::SHOULD_WAIT){
                let deadline=match f.rax{
                    sys::SOCKET_CONNECT|sys::SOCKET_ACCEPT=>f.rdx,
                    sys::SOCKET_SEND|sys::SOCKET_RECV=>f.r8,
                    sys::SOCKET_RECVFROM=>f.r9,
                    _=>0,
                };
                if deadline==0{return Err(err::SHOULD_WAIT)}
                if deadline<=now{return Err(err::TIMED_OUT)}
                let ready=if matches!(f.rax,sys::SOCKET_SEND|sys::SOCKET_CONNECT){signals::WRITABLE}else{signals::READABLE};
                *current.waiting.borrow_mut()=vec![abi::WaitItem{handle:a as u32,signals:ready|signals::PEER_CLOSED,observed:0,_reserved:0}];
                current.deadline.set(deadline);
                s.parked.push(current.clone());
                return Ok(None)
            }
            current.waiting.borrow_mut().clear();
            current.deadline.set(abi::DEADLINE_INFINITE);
            result?
        }
        sys::NET_WATCH => p.add(Object::NetWatch(Rc::new(Cell::new(crate::ethernet::generation()))))?,
        sys::NET_INFO => {
            if b<size_of::<abi::NetInfo>(){return Err(err::BUFFER_TOO_SMALL)}
            let snap=crate::ethernet::info(s.ticks*10_000_000);
            if c!=0 {let Object::NetWatch(seen)=p.get(c)? else{return Err(err::WRONG_TYPE)};seen.set(crate::ethernet::generation());}
            if b>=size_of::<abi::NetInfoV2>(){put(root,a,&snap)?;size_of::<abi::NetInfoV2>() as i64}
            else{put(root,a,&snap.base)?;size_of::<abi::NetInfo>() as i64}
        }
        sys::NET_CONFIGURE => {
            if !matches!(p.get(a)?,Object::Resource(mask) if mask&(rights::NET_ADMIN|rights::MANAGE)!=0){return Err(err::ACCESS)}
            if c<size_of::<abi::NetConfig>(){return Err(err::INVALID)}
            crate::ethernet::configure(get(root,b)?,s.ticks*10_000_000)?;
            0
        }
        sys::AUDIO_VOLUME => crate::audio::volume()? as i64,
        sys::CLOCK_TIMEZONE => 720 + i64::from(crate::linux_timezone::offset_minutes()),
        sys::CLOCK_SET_TIMEZONE => {
            if !matches!(p.get(a)?,Object::Display(..)) { return Err(err::ACCESS); }
            if !crate::linux_timezone::set(b as i64, crate::rtc::wall_ns(s.ticks).unwrap_or(0) as u64) { return Err(err::INVALID); }
            0
        }
        sys::AUDIO_SET_VOLUME => {
            let authority = p.get(a)?;
            if !matches!(authority,Object::Display(..)) && !matches!(authority,Object::Resource(mask) if mask & rights::MANAGE != 0) {return Err(err::ACCESS)}
            if b>100{return Err(err::INVALID)}
            crate::audio::set_volume(b as u8)?;
            0
        }
        sys::AUDIO_CAPTURE => {
            if !matches!(p.get(a)?,Object::Resource(mask) if mask & rights::MANAGE != 0){return Err(err::ACCESS)}
            if c!=19200{return Err(err::INVALID)}
            if crate::hda::recording(current.id){
                current.deadline.set(abi::DEADLINE_INFINITE);
                crate::hda::read_pcm(current.id, |pcm|root.copy_out(b,pcm))?;
                0
            } else {
                crate::hda::record(current.id)?;
                current.waiting.borrow_mut().clear();
                current.deadline.set((s.ticks+100)*10_000_000);
                s.parked.push(current.clone());
                return Ok(None)
            }
        }
        sys::AUDIO_PLAY => {
            if crate::audio::owns(current.id) {
                current.deadline.set(abi::DEADLINE_INFINITE);
                crate::audio::finish(current.id)?;
                0
            } else {
                if b==0 || b%4!=0{return Err(err::INVALID)}
                crate::audio::volume()?;
                crate::audio::start(current.id,&bytes(a,b,48000*4)?)?;
                current.waiting.borrow_mut().clear();
                current.deadline.set((s.ticks+200)*10_000_000);
                s.parked.push(current.clone());
                return Ok(None)
            }
        }
        sys::SYS_INFO if a == info::HARDWARE as usize || a == info::HARDWARE_NODES as usize => {
            use abi::hardware as hw;
            let nodes = a == info::HARDWARE_NODES as usize;
            let stride = if nodes {
                size_of::<hw::Node>()
            } else {
                size_of::<hw::Device>()
            };
            let mut total = 0;
            let mut emit = |node: hw::Node| -> Result<(), i64> {
                if total < c / stride {
                    let addr = b.checked_add(total * stride).ok_or(err::FAULT)?;
                    if nodes {
                        put(root, addr, &node)?
                    } else {
                        put(root, addr, &node.device)?
                    }
                }
                total += 1;
                Ok(())
            };
            if let Some(cells)=crate::battery::BATTERIES.get(){
                for (i,cell) in cells.iter().enumerate(){emit(crate::battery::node(i,*cell))?;emit(crate::battery::capacity(i,*cell))?;}
            }
            if let Some(lid)=crate::battery::lid(){emit(lid)?;}
            for node in crate::xhci::inputs(){emit(node)?;}
            let disk = crate::disk::device();
            for d in crate::pci::devices() {
                let id = ((hw::PCI as u64) << 32) | u64::from(d.first);
                let disk_driver = disk.as_ref().filter(|n| n.parent == id).map(|n| n.driver);
                let driver = if let Some(name)=crate::ethernet::binding(d.first){name}else if crate::hda::bound(d.first) {
                    "Intel HDA"
                } else if crate::ac97::bound(d.first) {
                    "AC97"
                } else if crate::xhci::bound(d.first) {
                    "xHCI"
                } else if crate::uhci::bound(d.first) {
                    "UHCI"
                } else if crate::virtio::share().is_some_and(|v| v.bdf() == d.first)
                    && crate::shared::root().is_some() {
                    "virtio-9p"
                } else {
                    ""
                };
                let mut node = hw::Node::new(
                    *d,
                    d.first,
                    hw::BUS_PCI,
                    if disk_driver.is_some() || !driver.is_empty() {
                        hw::BOUND
                    } else {
                        hw::DETECTED
                    },
                    driver,
                );
                if let Some(name) = disk_driver {
                    node.driver = name;
                }
                emit(node)?;
            }
            if let Some(disk) = disk {
                emit(disk)?;
                for part in crate::disk::partitions() {emit(part)?;}
            }
            for node in crate::removable::inventory(){emit(node)?;}
            let mut device = |category, first, second, name: &str| {
                let mut d = hw::Device {
                    category,
                    first,
                    second,
                    ..hw::Device::EMPTY
                };
                d.name[..name.len()].copy_from_slice(name.as_bytes());
                emit(hw::Node::new(d, 0, hw::BUS_PLATFORM, hw::BOUND, name))
            };
            if let Some(m) = crate::screen::info() {
                device(hw::DISPLAY, m.width, m.height, "Firmware framebuffer")?;
            }
            if crate::ps2::touchpad(){
                device(hw::INPUT,1,abi::input::KIND_MOUSE as u32,"Synaptics PS/2 touchpad")?;
            }
            if crate::ps2::active() {
                device(
                    hw::INPUT,
                    0,
                    abi::input::KIND_KEYBOARD as u32,
                    "i8042 keyboard",
                )?;
            }
            total as i64
        }
        sys::THREAD_LOCAL_PTR => {
            if a!=0 {current.errno_cell.set(a);}
            current.errno_cell.get() as i64
        }
        sys::SYS_INFO if a==info::THREADS as usize => {
            for (i,(t,state)) in threads().take(c/size_of::<abi::ThreadInfo>()).enumerate() {
                let row=abi::ThreadInfo{tid:(t.id-5) as u64,pid:(t.pid-5) as u64,name:t.name,state,cpu:0,cpu_ns:t.cpu_ticks.load(Ordering::Relaxed)*10_000_000,exit_code:0};
                put(root,b+i*size_of::<abi::ThreadInfo>(),&row)?;
            }
            threads().count() as i64
        }
        sys::SYS_INFO if a==info::PROCESSES as usize => {
            let mains=|| threads().filter(|(t,_)|t.id==t.pid);
            let account = memory_accounting();
            for (i,(t,state)) in mains().take(c/size_of::<abi::ProcInfo>()).enumerate() {
                // SAFETY: ProcInfo contains only integers and integer arrays.
                let mut row:abi::ProcInfo=unsafe{core::mem::zeroed()};
                row.pid=(t.pid-5) as u64;
                // SAFETY: different address spaces are quiescent during this serialized syscall.
                row.parent=if t.pid==current.pid{p.parent}else{unsafe{(*t.process.get()).parent}};
                row.sandbox = if t.pid == current.pid {
                    p.sandbox.bits()
                } else {
                    // SAFETY: the boot CPU serializes access to the other process.
                    unsafe { (*t.process.get()).sandbox.bits() }
                };
                row.name=t.name;
                row.state=state;
                for (worker,_) in threads().filter(|(worker,_)|worker.pid==t.pid) {
                    row.threads+=1;
                    row.cpu_ns+=worker.cpu_ticks.load(Ordering::Relaxed)*10_000_000;
                }
                account(t, &mut row);
                put(root,b+i*size_of::<abi::ProcInfo>(),&row)?;
            }
            mains().count() as i64
        }
        sys::CLOCK_WALL => crate::rtc::wall_ns(s.ticks).ok_or(err::UNSUPPORTED)?,
        sys::SYS_INFO if a == info::MEMORY as usize => {
            if c < size_of::<abi::MemInfo>() { return Err(err::BUFFER_TOO_SMALL); }
            put(root, b, &memory::memory_info())?;
            size_of::<abi::MemInfo>() as i64
        }
        sys::SYS_INFO if a == info::SYSTEM as usize => {
            if c < size_of::<abi::SysInfo>() {
                return Err(err::BUFFER_TOO_SMALL);
            }
            // SAFETY: SysInfo contains only integer fields.
            let mut v: abi::SysInfo = unsafe { core::mem::zeroed() };
            v.total_ram = crate::bootinfo::get()
                .ram
                .as_slice()
                .iter()
                .map(|(lo, hi)| (hi - lo) as u64)
                .sum();
            let memory = memory::memory_info();
            v.free_ram = memory.free_ram;
            v.kernel_heap = memory.heap_footprint;
            v.run_queue[0] = 1 + s.queue.len() as u32;
            v.cpu_count = 1;
            v.idle_ns[0]=s.idle_ticks*10_000_000;
            v.process_count=threads().filter(|(t,_)|t.id==t.pid).count() as u32;
            v.thread_count=threads().count() as u32;
            v.uptime_ns = s.ticks * 10_000_000;
            v.context_switches = s.switches as u64;
            put(root, b, &v)?;
            size_of::<abi::SysInfo>() as i64
        }
        sys::SYS_INFO if a == info::BOOT_LOG as usize => {
            let log = crate::bootlog::snapshot();
            root.copy_out(b, &log[..log.len().min(c)])?;
            log.len() as i64
        }
        sys::THREAD_CREATE => {
            if d != abi::CPU_ANY as usize || b < 8 || b % 16 != 0 {
                return Err(err::INVALID);
            }
            root.copy_in(a, &mut [0])?;
            root.copy_out(b - 8, &[0; 8])?;
            p.workers.retain(|w| w.strong_count() != 0);
            if p.workers.len() >= 32 {
                return Err(err::LIMIT);
            }
            let worker = worker_thread(&current, s.next_pid, Frame {
                rip: a as _, rsp: (b - 8) as _, rdi: c as _, cs: 0x23, ss: 0x1b,
                flags: 0x202, ..Default::default()
            });
            let h = p.add(Object::Worker(worker.terminated.clone()))?;
            p.workers.push(Arc::downgrade(&worker));
            s.next_pid += 1;
            s.enqueue_new(worker);
            h
        }
        sys::FUTEX_WAIT => {
            if a % 4 != 0 {
                return Err(err::INVALID);
            }
            let key = root.futex_key(a);
            if current.futex.get().is_some_and(|v| v != usize::MAX) {
                current.futex.set(None);
                return Err(err::TIMED_OUT);
            }
            if current.futex.get() == Some(usize::MAX) {
                current.futex.set(None);
                return Ok(Some(0));
            }
            if get::<u32>(root, a)? != b as u32 {
                return Err(err::SHOULD_WAIT);
            }
            if c as u64 <= s.ticks * 10_000_000 {
                return Err(err::TIMED_OUT);
            }
            current.futex.set(Some(key));
            current.waiting.borrow_mut().clear();
            current.deadline.set(c as _);
            s.parked.push(current.clone());
            return Ok(None);
        }
        sys::FUTEX_WAKE => {
            if a >= 1 << 47 { return Err(err::INVALID); }
            let key = root.futex_key(a);
            if a % 4 != 0 {
                return Err(err::INVALID);
            }
            let mut n = 0;
            for i in (0..s.parked.len()).rev() {
                if n == b {
                    break;
                }
                if (s.parked[i].pid == current.pid || key >> 63 != 0)
                    && s.parked[i].futex.get() == Some(key) {
                    let t = s.parked.swap_remove(i);
                    t.futex.set(Some(usize::MAX));
                    s.enqueue_woken(t);
                    n += 1;
                }
            }
            n as i64
        }
        sys::LOG_WATCH | sys::HARDWARE_WATCH => {
            let log=f.rax==sys::LOG_WATCH;
            if a==0{p.add(Object::Watch(Rc::new(Cell::new(crate::bootlog::generation(log))),log))?}
            else {let Object::Watch(seen,kind)=p.get(a)? else{return Err(err::WRONG_TYPE)}; if *kind!=log{return Err(err::WRONG_TYPE)}seen.set(crate::bootlog::generation(log));0}
        }
        sys::SYS_INFO if a==info::LOG_STREAM as usize=>{let data=crate::bootlog::stream(c.saturating_sub(8));if c<data.len(){return Err(err::BUFFER_TOO_SMALL)}root.copy_out(b,&data)?;data.len() as i64}
        sys::TIMER_CREATE => p.add(Object::Timer(Rc::new(Cell::new(abi::DEADLINE_INFINITE))))?,
        sys::TIMER_SET => {
            let Object::Timer(timer) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            timer.set(b as u64);
            0
        }
        sys::LOCAL_BIND => {
            let name = bytes(a, b, 107)?;
            if name.is_empty() { return Err(err::INVALID); }
            let (listener, sender) = Endpoint::pair();
            s.local_names.bind(&name, (current.pid-5) as u64, sender,
                |e| e.signals() & signals::PEER_CLOSED == 0)
                .map_err(|e| if e == -98 { err::ADDR_IN_USE } else { err::LIMIT })?;
            *listener.local.borrow_mut() = Some(super::channel::Local::Bound(name));
            p.add(Object::Channel(listener))?
        }
        sys::LOCAL_LISTEN => {
            let Object::Channel(listener) = p.get(a)? else { return Err(err::WRONG_TYPE) };
            let state = listener.local.borrow();
            let Some(super::channel::Local::Bound(name)) = state.as_ref() else {
                return Err(err::INVALID);
            };
            s.local_names.listen(name).map_err(|_| err::INVALID)?;
            0
        }
        sys::LOCAL_CONNECT => {
            let name=bytes(a,b,107)?;
            let (pid,listener)=s.local_names.get(&name,|e|e.signals()&signals::PEER_CLOSED==0).map_err(|_|err::NOT_FOUND)?;
            let(client,peer)=Endpoint::pair();
            *client.local.borrow_mut()=Some(super::channel::Local::Connected(pid));
            *peer.local.borrow_mut()=Some(super::channel::Local::Connected((current.pid-5) as u64));
            listener.send(Vec::new(),vec![Object::Channel(peer)])?;
            p.add(Object::Channel(client))?
        }
        sys::SERVICE_REGISTER | sys::SERVICE_CONNECT => {
            let name = bytes(a, b, abi::limits::SERVICE_NAME_MAX)?;
            p.sandbox.service(&name)?;
            let slot = match name.as_slice() {
                b"compositor" => &mut s.compositor,
                b"audio" => &mut s.audio,
                b"services" if matches!(p.uid, 0 | 1000) => &mut s.services,
                b"services" => return Err(err::ACCESS),
                _ => return Err(err::NOT_FOUND),
            };
            if f.rax == sys::SERVICE_REGISTER {
                if (name == b"services" && current.pid != 6)
                    || (name != b"services" && !p.display_client) {
                    return Err(err::ACCESS);
                }
                if slot
                    .as_ref()
                    .is_some_and(|ep| ep.signals() & signals::PEER_CLOSED == 0)
                {
                    return Err(err::ALREADY_EXISTS);
                }
                let (mut listener, sender) = Endpoint::pair();
                listener.rights = rights::BASIC | rights::READ;
                let h = p.add(Object::Channel(listener))?;
                *slot = Some(sender);
                h
            } else {
                let sender = slot
                    .as_ref()
                    .filter(|ep| ep.signals() & signals::PEER_CLOSED == 0)
                    .ok_or(err::NOT_FOUND)?;
                let (client, server) = Endpoint::pair();
                let h = p.add(Object::Channel(client))?;
                if let Err(e) = sender.send(
                    ((current.pid - 5) as u64).to_le_bytes().to_vec(),
                    vec![Object::Channel(server)],
                ) {
                    p.handles[h as usize - 1] = None;
                    return Err(e);
                }
                h
            }
        }
        sys::FILE_GET_VMO => {
            let Object::File(node, _) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            let data = node.data.ok_or(err::IS_DIR)?;
            p.sandbox.check(sys::VMO_CREATE,data.len() as u64)?;
            if data.len().div_ceil(4096) + 1024 > memory::available() {
                return Err(err::NO_MEMORY);
            }
            let mut pages = Vec::new();
            for chunk in data.chunks(4096) {
                let frame = memory::FramePage(memory::pages(0));
                // SAFETY: destination is a fresh zeroed frame, source is immutable boot image.
                unsafe {
                    core::ptr::copy_nonoverlapping(chunk.as_ptr(), frame.0 as *mut u8, chunk.len());
                }
                pages.push(frame);
            }
            p.add(Object::Memory(Rc::new(Frames::Owned(pages)), rights::EXECUTE))?
        }
        sys::DISPLAY_BRIGHTNESS | sys::DISPLAY_INFO | sys::DISPLAY_FRAMEBUFFER | sys::DISPLAY_PRESENT | sys::DISPLAY_SET_MODE => {
            let Object::Display(frames, seq) = p.get(a)?.clone() else {
                return Err(err::WRONG_TYPE);
            };
            let mut mode = crate::screen::info().ok_or(err::UNSUPPORTED)?;
            match f.rax {
                sys::DISPLAY_BRIGHTNESS=>{
                    let level=crate::screen::adjust(b as i64);
                    crate::screen::present(&frames.borrow(),abi::DisplayRect::new(0,0,mode.width,mode.height));
                    level as i64
                }
                sys::DISPLAY_INFO => {
                    if c < size_of::<abi::DisplayInfo>() {
                        return Err(err::BUFFER_TOO_SMALL);
                    }
                    mode.submitted_seq = seq.get();
                    mode.presented_seq = seq.get();
                    put(root, b, &mode)?;
                    size_of::<abi::DisplayInfo>() as i64
                }
                sys::DISPLAY_SET_MODE=>{
                    if !(320..=4096).contains(&b)||!(240..=4096).contains(&c){return Err(err::INVALID)}
                    let count=(b*c*4).div_ceil(4096);
                    if count+2048>memory::available()||count>8192{return Err(err::NO_MEMORY)}
                    *frames.borrow_mut()=Rc::new((0..count).map(|_|memory::FramePage(memory::pages(0))).collect());
                    crate::screen::resize(b,c);0
                }
                sys::DISPLAY_FRAMEBUFFER => {
                    if b != 0 {
                        return Err(err::UNSUPPORTED);
                    }
                    p.add(Object::Memory(Rc::new(Frames::Display(frames.borrow().clone())), rights::WRITE))?
                }
                _ => {
                    if c > abi::display::RECTS_MAX {
                        return Err(err::INVALID);
                    }
                    if c == 0 {
                        return Ok(Some(seq.get() as i64));
                    }
                    let mut rects = Vec::with_capacity(c);
                    for i in 0..c {
                        rects.push(get::<abi::DisplayRect>(
                            root,
                            b.checked_add(i * size_of::<abi::DisplayRect>())
                                .ok_or(err::FAULT)?,
                        )?);
                    }
                    for rect in rects {
                        crate::screen::present(&frames.borrow(), rect);
                    }
                    seq.set(seq.get() + 1);
                    seq.get() as i64
                }
            }
        }
        sys::FS_IDENTITY => {
            use abi::identity::*;
            match a as u64 {
                UID => p.uid as i64,
                PID => (current.pid - 5) as i64,
                SCHED_GET | SCHED_SET => {
                    let target = if c >> 63 != 0 {
                        threads().find(|(t,_)| t.pid == current.pid && t.id - 5 == !c)
                            .ok_or(err::NOT_FOUND)?.0
                    } else if c == 0 || c == current.pid - 5 {
                        &current
                    } else {
                        let (_, peer) = peers().find(|(pid,_)| *pid == c).ok_or(err::NOT_FOUND)?;
                        if p.sandbox.bits() != 0 || (p.uid != 0 && peer.uid != p.uid)
                            || peer.auth != 0 || peer.display_client || c <= 1 {
                            return Err(err::ACCESS);
                        }
                        threads().find(|(t,_)| t.id == t.pid && t.pid - 5 == c)
                            .ok_or(err::NOT_FOUND)?.0
                    };
                    if a as u64 == SCHED_GET { target.schedule.load(Ordering::Relaxed) as i64 }
                    else {
                        if !valid_schedule(b as u64) { return Err(err::INVALID); }
                        if b != 0 && (p.uid != 0 || p.sandbox.bits() != 0) { return Err(err::ACCESS); }
                        target.schedule.swap(b as u64, Ordering::Relaxed) as i64
                    }
                }
                THREAD_SIGNAL if matches!(c,0..=8 | 10..=15 | 17..=18 | 20..=31) => {
                    let target = p.main.iter().chain(p.workers.iter()).filter_map(|w| w.upgrade())
                        .find(|task| task.id - 5 == b && !task.terminated.get()).ok_or(err::NOT_FOUND)?;
                    if c != 0 { target.directed.set(target.directed.get() | (1 << c)); }
                    0
                }
                CALLER_TID => (current.id - 5) as i64,
                CANCEL_THREAD if (abi::limits::USER_MIN..(1usize << 47)).contains(&c) => {
                    let target = p.main.iter().chain(p.workers.iter()).filter_map(|w| w.upgrade())
                        .find(|task| task.id - 5 == b).ok_or(err::NOT_FOUND)?;
                    target.cancel_entry.set(c);
                    0
                }
                THREAD_CPU_NS => (current.cpu_ticks.load(Ordering::Relaxed) * 10_000_000) as i64,
                SIGNAL_ENTRY if b < (1 << 47) => {
                    p.notify_child = c & (1 << 17) != 0;
                    p.signal_entry = b as u64;
                    0
                }
                SIGNAL_RETURN => {
                    let saved = current.interrupted.borrow_mut().take().ok_or(err::INVALID)?;
                    *f = saved.0;
                    *fp = saved.1;
                    return Ok(Some(f.rax as i64));
                }
                CHILD_EVENT => {
                    let Object::Child(_, _, _, _, event) = p.get(b)? else { return Err(err::INVALID); };
                    if c & 2 != 0 && event.get() == signals::STOPPED {
                        event.set(0);
                        (19 << 8) | 127
                    } else if c & 8 != 0 && event.get() == signals::CONTINUED {
                        event.set(0);
                        65535
                    } else { 0 }
                }
                FORK => {
                    if p.sandbox.bits() != 0
                        || p.auth != 0 || p.display_client {
                        return Err(err::UNSUPPORTED);
                    }
                    if s.queue.len() + s.parked.len() >= 64 { return Err(err::LIMIT); }
                    let id = s.next_pid;
                    let mut frame = *f;
                    frame.rax = 0;
                    let copy = Rc::new(root.fork(s.image, |va, pa| {
                        p.mappings.iter().any(|(base, frames, offset, len, _)| {
                            va >= *base && va - base < *len &&
                                frames.get((va - base + offset) / 4096).is_some_and(|page| page.0 == pa)
                        })
                    })?);
                    let child = make_thread(id, &current.name, Vec::new(), copy, frame);
                    // SAFETY: this task is private until enqueue_new publishes it.
                    let cs = unsafe {
                        *child.fp.get() = *fp;
                        &mut *child.process.get()
                    };
                    child.fsbase.set(current.fsbase.get());
                    child.errno_cell.set(current.errno_cell.get());
                    cs.main = Some(Arc::downgrade(&child));
                    cs.parent = (current.pid - 5) as u64;
                    cs.pgid.set(p.pgid.get());
                    cs.sid = p.sid;
                    cs.nice = p.nice;
                    cs.mask = p.mask;
                    cs.nofile = p.nofile;
                    cs.uid = p.uid;
                    cs.dso_slots = p.dso_slots;
                    cs.before_exec = true;
                    cs.notify_child = p.notify_child;
                    cs.signal_entry = p.signal_entry;
                    cs.handles = p.handles.clone();
                    cs.mappings = p.mappings.clone();
                    let h = p.add(Object::Child(id, cs.exit.clone(), Arc::downgrade(&child), cs.pgid.clone(), cs.event.clone()))?;
                    s.next_pid += 1;
                    s.enqueue_new(child);
                    h
                }
                GETSID if b == 0 || b == current.pid - 5 => p.sid as i64,
                GETSID => peers().find(|(id,_)| *id == b).ok_or(err::NOT_FOUND)?.1.sid as i64,
                SETSID => {
                    let id = (current.pid - 5) as u64;
                    if group_exists(id) { return Err(err::ACCESS); }
                    p.sid = id;
                    p.pgid.set(id);
                    id as i64
                }
                TTY_GROUP if matches!(p.get(b)?, Object::Child(..)) => {
                    let Object::Child(id, _, _, _, _) = p.get(b)? else { return Err(err::INVALID); };
                    let (_, child) = peers().find(|(pid, _)| *pid + 5 == *id).ok_or(err::NOT_FOUND)?;
                    if !child.linux || child.parent != (current.pid - 5) as u64 { return Err(err::ACCESS); }
                    child.lx.foreground.get() as i64
                }
                PTY_PUBLISH => {
                    let (Object::Channel(master), Object::Channel(slave)) = (p.get(b)?, p.get(c)?) else {
                        return Err(err::WRONG_TYPE);
                    };
                    s.ptys.retain(channel::Published::live);
                    if s.ptys.len() >= 128 || s.ptys.iter().any(|e| e.matches(&master) || e.matches(&slave)) { return Err(err::BUSY); }
                    let entry = channel::Published::new(&master, &slave, p.uid).ok_or(err::INVALID)?;
                    let number = entry.number;
                    s.ptys.push(entry);
                    number as i64
                }
                PTY_UNLOCK => {
                    let Object::Channel(master) = p.get(b)? else { return Err(err::WRONG_TYPE); };
                    s.ptys.iter_mut().find(|e| e.matches(&master)).ok_or(err::NOT_FOUND)?.unlocked = true;
                    0
                }
                PTY_OPEN => {
                    let entry = s.ptys.iter().find(|e| e.number as usize == b && e.live()).ok_or(err::NOT_FOUND)?;
                    if !entry.unlocked || (p.uid != 0 && p.uid != entry.uid) { return Err(err::ACCESS); }
                    p.add(Object::Channel(entry.open().ok_or(err::NOT_FOUND)?))?
                }
                TTY_SIZE..=TTY_SESSION => {
                    let Object::Channel(ch) = p.get(b)? else { return Err(err::WRONG_TYPE); };
                    ch.tty.as_ref().ok_or(err::WRONG_TYPE)?.control(a as u64, c as u64,
                        (current.pid - 5) as u64, p.sid, p.pgid.get(), group_exists)? as i64
                }
                PPID => if p.parent == 0 || peers().any(|(id, _)| id as u64 == p.parent) {
                    p.parent as i64
                } else { 1 },
                CHILD_PGID => match p.get(b)? {
                    Object::Child(_, _, _, group, _) => group.get() as i64,
                    _ => return Err(err::INVALID),
                },
                GETPGID | SETPGID => {
                    let own = current.pid - 5;
                    if b != 0 && b != own {
                        let (_, peer) = peers().find(|(id,_)| *id == b).ok_or(err::NOT_FOUND)?;
                        if a as u64 == SETPGID {
                            if peer.parent != own as u64 { return Err(err::NOT_FOUND); }
                            if peer.sid != p.sid || peer.sid == b as u64 { return Err(err::ACCESS); }
                            if !peer.before_exec { return Err(err::ACCESS); }
                            let group = if c == 0 { b } else { c };
                            if group != b && !group_exists(group as u64) { return Err(err::ACCESS); }
                            peer.pgid.set(group as u64);
                            0
                        } else {
                            peer.pgid.get() as i64
                        }
                    } else if a as u64 == GETPGID {
                        p.pgid.get() as i64
                    } else {
                        let group = if c == 0 { own } else { c };
                        if p.sid == own as u64 && group != own { return Err(err::ACCESS); }
                        if group != own && !group_exists(group as u64) { return Err(err::ACCESS); }
                        p.pgid.set(group as u64);
                        0
                    }
                }
                SIGNAL if b >> 63 != 0 => {
                    let group = (b & !(1 << 63)) as u64;
                    let ids: Vec<_> = peers().filter(|(_, q)| q.pgid.get() == group)
                        .map(|(pid,_)| pid).collect();
                    let mut result = Err(err::NOT_FOUND);
                    for pid in ids {
                        let sent = signal(s, p.uid, pid, c, None);
                        if result.is_err() { result = sent; }
                    }
                    result?;
                    0
                }
                SIGNAL if c == 19 && b == current.pid - 5 => {
                    if current.pid <= 6 || p.auth != 0 || p.display_client { return Err(err::ACCESS); }
                    p.stopped.set(true);
                    p.event.set(signals::STOPPED);
                    let tasks: Vec<_> = s.queue.iter().filter(|v| v.pid == current.pid).cloned().collect();
                    for task in tasks {
                        s.queue.take(Arc::as_ptr(&task));
                        s.parked.push(task);
                    }
                    s.parked.push(current.clone());
                    return Ok(None);
                }
                SIGNAL_QUEUE => {
                    signal(s, p.uid, b >> 8, b & 255, Some(c))?;
                    0
                }
                SIGNAL => {
                    signal(s, p.uid, b, c, None)?;
                    0
                }
                CRASH_TRACE => {
                    let data = crate::crash::trace(p.uid).ok_or(err::NOT_FOUND)?;
                    if c < data.len() {
                        return Err(err::BUFFER_TOO_SMALL);
                    }
                    root.copy_out(b, &data)?;
                    data.len() as i64
                }
                CORE => {
                    let data = crate::crash::core(p.uid).ok_or(err::NOT_FOUND)?;
                    if c < data.len() {
                        return Err(err::BUFFER_TOO_SMALL);
                    }
                    root.copy_out(b, &data)?;
                    data.len() as i64
                }
                PROCESS_NICE | BACKGROUND => {
                    if !matches!(p.get(b)?, Object::Resource(mask) if mask & rights::OPEN_PROCESS != 0) {
                        return Err(err::ACCESS);
                    }
                    let id = c.checked_add(5).ok_or(err::INVALID)?;
                    if id <= 6 || id == current.pid {
                        return Err(err::ACCESS);
                    }
                    let target = threads().find(|(t, _)| t.pid == id).ok_or(err::NOT_FOUND)?.0;
                    // SAFETY: distinct process, serialized by the boot CPU interrupt gate.
                    let state = unsafe { &mut *target.process.get() };
                    if state.display_client || state.auth != 0 || p.uid != 0 && p.uid != state.uid {
                        return Err(err::ACCESS);
                    }
                    if a as u64 == BACKGROUND {
                        state.nice = state.nice.max(10);
                    }
                    state.nice as i64
                }
                NICE if b as u64 == KEEP => p.nice as i64,
                NICE if b <= 19 => {
                    p.nice = p.nice.max(b as u64);
                    0
                }
                NOFILE if b as u64 == KEEP => p.nofile as i64,
                NOFILE if b >= 4 && b <= p.nofile => {
                    p.nofile = b;
                    0
                }
                MASK if b as u64 == KEEP => p.mask as i64,
                MASK if b <= 0o777 => core::mem::replace(&mut p.mask, b as u16) as i64,
                FCHOWN => {
                    let Object::Disk(file, _, _) = p.get(b)? else { return Err(err::READ_ONLY) };
                    let (uid, gid) = (c as u32, (c >> 32) as u32);
                    crate::disk::chown_inode(file.ino, (uid != u32::MAX).then_some(uid),
                        (gid != u32::MAX).then_some(gid))?;
                        note(s, "Chown", &file.path, None, None);
                    0
                }
                CHOWN => {
                    let path = disk_path(&bytes(b, c, 4096)?)?.ok_or(err::READ_ONLY)?;
                    crate::disk::chown(
                        &path,
                        (d as u64 != KEEP).then_some(d as u32),
                        (f.r8 != KEEP).then_some(f.r8 as u32),
                    )?;
                    note(s, "Chown", &path, None, None);
                    0
                }
                GET | REPLACE | SWITCH => {
                    let target = b as u32;
                    if !crate::accounts::authorized(p.auth, p.uid, target, a as u64) {
                        return Err(err::ACCESS);
                    }
                    if a as u64 == SWITCH {
                        if p.auth != 4 {
                            p.auth = 0;
                        }
                        p.uid = target;
                    } else if a as u64 == GET {
                        root.copy_out(c, &crate::disk::account(target, None)?)?;
                    } else {
                        let data = bytes(c, 96, 96)?;
                        crate::disk::account(target, Some(&data))?;
                    }
                    0
                }
                _ => return Err(err::INVALID),
            }
        }
        sys::FS_SNAPSHOT => {
            let raw = bytes(a, b, abi::limits::PATH_MAX)?;
            let request = core::str::from_utf8(&raw).map_err(|_| err::INVALID)?;
            if let Some(s) = request.strip_prefix("gui-admin ") {
                if p.auth != 4 {
                    return Err(err::ACCESS);
                }
                let _admin = crate::disk::caller(0);
                crate::disk::snapshot(&alloc::format!("accounts {s}"), false)?;
                return Ok(Some(0));
            }
            let out = crate::disk::snapshot(request, p.module_updater || (request=="auto" && p.auth==5))?;
            if out.len() > d { return Err(err::BUFFER_TOO_SMALL); }
            if !out.is_empty() { root.copy_out(c, &out)?; }
            out.len() as i64
        }
        sys::FILE_SET_TIMES => {
            let Object::Disk(file, flags, _) = p.get(a)? else { return Err(err::READ_ONLY) };
            if flags & abi::fs::WRITE == 0 { return Err(err::ACCESS); }
            crate::disk::set_times(file.ino, b as u64, c as u64)?;
            0
        }
        sys::FILE_CHMOD => {
            if b > 0o3777 { return Err(err::INVALID); }
            let Object::Disk(file, _, _) = p.get(a)? else { return Err(err::READ_ONLY) };
            crate::disk::chmod(file.ino, b as u16)?;
            note(s, "Chmod", &file.path, None, None);
            0
        }
        sys::FILE_LOCK => {
            if !matches!(b, 1 | 2 | 5 | 6 | 8 | 12) { return Err(err::INVALID); }
            let Object::Disk(file, _, _) = p.get(a)? else { return Err(err::UNSUPPORTED) };
            let owner = Rc::downgrade(&file);
            let mode = b & !4;
            s.file_locks.retain(|(_, weak, _)| weak.strong_count() != 0 && !weak.ptr_eq(&owner));
            if mode == 8 { note(s, "Unlock", &file.path, None, None); }
            if mode != 8 {
                if s.file_locks.iter().any(|(ino, _, ex)| *ino == file.ino && (*ex || mode == 2)) {
                    if b & 4 != 0 { return Err(err::SHOULD_WAIT); }
                    current.lock_wait.set(Some((file.ino, mode == 2)));
                    current.waiting.borrow_mut().clear();
                    current.deadline.set(abi::DEADLINE_INFINITE);
                    s.parked.push(current.clone());
                    return Ok(None);
                }
                s.file_locks.push((file.ino, owner, mode == 2));
                note(s, if mode == 2 { "Lock exclusive" } else { "Lock shared" }, &file.path, None, None);
            }
            0
        }
        sys::FS_ACTIVITY => {
            let Object::Resource(mask) = p.get(a)? else { return Err(err::WRONG_TYPE); };
            if mask & rights::FILE_INSPECT == 0 { return Err(err::ACCESS); }
            if s.activity.as_ref().is_some_and(|v| v.sender.signals() & signals::PEER_CLOSED == 0) {
                return Err(err::BUSY);
            }
            let (sender, mut receiver) = Endpoint::pair();
            receiver.rights = rights::READ | rights::WAIT;
            let handle = p.add(Object::Channel(receiver))?;
            s.activity = Some(Activity { sender, observer: current.pid, dropped: 0 });
            handle
        }
        sys::FS_CHMOD => {
            if c > 0o3777 { return Err(err::INVALID); }
            let path = disk_path(&bytes(a,b,4096)?)?.ok_or(err::READ_ONLY)?;
            crate::disk::chmod(crate::disk::lookup(&path)?, c as u16)?;
            note(s, "Chmod", &path, None, None);
            0
        }
        sys::FS_UNLINK | sys::FS_RMDIR => {
            let path = disk_path(&bytes(a,b,4096)?)?.ok_or(err::READ_ONLY)?;
            crate::disk::remove(&path, f.rax == sys::FS_RMDIR)?;
            note(s, if f.rax == sys::FS_RMDIR { "Rmdir" } else { "Unlink" }, &path, None, None);
            0
        }
        sys::FS_RENAME => {
            let from = disk_path(&bytes(a, b, 4096)?)?;
            let to = disk_path(&bytes(c, d, 4096)?)?;
            if from.is_some() != to.is_some() { return Err(err::CROSS_DEVICE); }
            let (Some(from), Some(to)) = (from, to) else { return Err(err::READ_ONLY) };
            crate::disk::rename(&from, &to)?;
            note(s, "Rename", &from, None, Some(&to));
            0
        }
        sys::DEBUG_WRITE => {
            let data = bytes(a, b, 4096)?;
            if p.w16_diagnostics {
                crate::bootlog::w16_event((current.pid - 5) as u64, &data);
            }
            if current.id == 6 || p.display_client {
                crate::bootlog::append(&data);
            }
            crate::console::output(&data);
            b as i64
        }
        sys::HANDLE_CLOSE => {
            let writable = matches!(p.get(a)?, Object::Disk(_, flags, _) if flags & abi::fs::WRITE != 0);
            let result = if writable { crate::disk::sync() } else { Ok(()) };
            let last_file_view = matches!(p.get(a)?, Object::Memory(frames, _)
                if Rc::strong_count(frames) == 1 && matches!(frames.as_ref(), Frames::Shared(_)));
            p.handles[a - 1] = None;
            if last_file_view { s.file_pages.retain(|_, page| page.strong_count() != 0); }
            result?;
            0
        }
        sys::HANDLE_DUPLICATE => {
            let mut obj = p.get(a)?.clone();
            if let Object::Resource(mask) = &mut obj {
                if *mask & rights::DUPLICATE == 0 { return Err(err::ACCESS); }
                if b != rights::SAME as usize {
                    if b & !(*mask as usize) != 0 { return Err(err::ACCESS); }
                    *mask = b as u32;
                }
            } else if let Object::Channel(ch) = &mut obj {
                if ch.rights & rights::DUPLICATE == 0 {
                    return Err(err::ACCESS);
                }
                if b != rights::SAME as usize {
                    if b as u32 & !ch.rights != 0 {
                        return Err(err::ACCESS);
                    }
                    ch.rights = b as u32;
                }
            } else if let Object::Memory(_, extra) = &mut obj {
                if b != rights::SAME as usize {
                    let base = rights::BASIC | rights::READ | rights::MAP;
                    if b != base as usize {
                        return Err(err::UNSUPPORTED);
                    }
                    *extra = 0;
                }
            } else if b != rights::SAME as usize {
                return Err(err::UNSUPPORTED);
            }
            p.add(obj)?
        }
        sys::OBJECT_INFO => match b as u32 {
            info::FILE_PATH => {
                let path = match p.get(a)? {
                    Object::File(node, _) if node.data.is_some() => alloc::format!("/{}",node.path),
                    Object::Disk(file, flags, _) if flags & abi::fs::READ != 0 => {
                        if crate::disk::lookup(&file.path)? != file.ino || crate::disk::stat(file.ino)?.kind != abi::fs::KIND_FILE {
                            return Err(err::NOT_FOUND);
                        }
                        alloc::format!("/data{}", file.path)
                    }
                    _ => return Err(err::WRONG_TYPE),
                };
                if d < path.len() { return Err(err::BUFFER_TOO_SMALL); }
                root.copy_out(c,path.as_bytes())?;
                path.len() as i64
            }
            info::HANDLE => {
                let (kind, access) = match p.get(a)? {
                    Object::Disk(_, flags, _) => (
                        obj::FILE,
                        rights::BASIC
                            | if flags & abi::fs::READ != 0 {
                                rights::READ
                            } else {
                                0
                            }
                            | if flags & abi::fs::WRITE != 0 {
                                rights::WRITE
                            } else {
                                0
                            },
                    ),
                    Object::File(..) | Object::Media(..) => (obj::FILE, rights::BASIC | rights::READ),
                    Object::Channel(ch) => (obj::CHANNEL, ch.rights),
                    Object::Resource(mask) => (obj::RESOURCE, *mask),
                    Object::Input => (obj::INPUT_QUEUE, rights::BASIC | rights::READ),
                    Object::Console => (obj::CONSOLE, rights::BASIC | rights::READ | rights::WRITE),
                    Object::Child(..) => (obj::PROCESS, rights::BASIC | rights::MANAGE),
                    Object::Memory(_, extra) => (
                        obj::VMO,
                        rights::BASIC
                            | rights::MAP
                            | rights::READ
                            | *extra,
                    ),
                    Object::Display(..) => (
                        obj::DISPLAY,
                        rights::BASIC | rights::MAP | rights::READ | rights::WRITE,
                    ),
                    Object::Urandom => (obj::FILE, rights::BASIC | rights::READ),
                    Object::Epoll(..) | Object::Null => (obj::FILE, rights::BASIC | rights::READ | rights::WRITE),
                    Object::Route(_) => (obj::SOCKET, rights::BASIC | rights::READ | rights::WRITE),
                    Object::EventFd(..) => (obj::EVENTFD, rights::BASIC | rights::READ | rights::WRITE),
                    Object::Worker(_) => (obj::THREAD, rights::BASIC),
                    Object::Socket(_)=>(obj::SOCKET,rights::BASIC|rights::READ|rights::WRITE),
                    Object::NetWatch(_)=>(obj::NET_WATCH,rights::BASIC|rights::READ),
                    Object::Watch(_,log)=>(if *log{obj::LOG_WATCH}else{obj::HARDWARE_WATCH},rights::BASIC|rights::READ),
                    Object::Timer(_) => (obj::TIMER, rights::BASIC | rights::WRITE),
                };
                if d < size_of::<abi::HandleInfo>() {
                    return Err(err::BUFFER_TOO_SMALL);
                }
                put(
                    root,
                    c,
                    &abi::HandleInfo {
                        koid: a as _,
                        obj_type: kind,
                        rights: access,
                    },
                )?;
                0
            }
            info::IS_TERMINAL => {
                if d<size_of::<u32>() {return Err(err::BUFFER_TOO_SMALL);}
                let tty=match p.get(a)? {Object::Console=>true,Object::Channel(ch)=>ch.terminal,_=>false};
                put(root,c,&u32::from(tty))?;4
            }
            info::VMO => {
                let Object::Memory(pages, _) = p.get(a)? else {
                    return Err(err::WRONG_TYPE);
                };
                if d < size_of::<abi::VmoInfo>() {
                    return Err(err::BUFFER_TOO_SMALL);
                }
                let size = (pages.len() * 4096) as u64;
                put(
                    root,
                    c,
                    &abi::VmoInfo {
                        size,
                        committed: size,
                        kind: 1,
                        _reserved: 0,
                    },
                )?;
                size_of::<abi::VmoInfo>() as i64
            }
            info::PROCESS => {
                let Object::Child(id, status, _, _, _) = p.get(a)? else {
                    return Err(err::WRONG_TYPE);
                };
                if d < size_of::<abi::ProcInfo>() {
                    return Err(err::BUFFER_TOO_SMALL);
                }
                // SAFETY: ProcInfo contains only integer fields and integer arrays.
                let mut value: abi::ProcInfo = unsafe { core::mem::zeroed() };
                let code = status.get();
                value.pid = (id - 5) as _;
                value.parent = (current.pid - 5) as _;
                value.state = if code.is_none() {
                    abi::state::READY
                } else {
                    abi::state::EXITED
                };
                value.exit_code = code.unwrap_or(0);
                if let Some((task, _)) = threads().find(|(task, _)| task.pid == *id) {
                    memory_accounting()(task, &mut value);
                }
                put(root, c, &value)?;
                0
            }
            _ => return Err(err::UNSUPPORTED),
        },
        sys::VMO_CREATE if b == abi::vm::LIBRARY as usize => {
            if policy.bits() != 0 { return Err(err::ACCESS); }
            if a.div_ceil(4096) + 1024 > memory::available() { return Err(err::NO_MEMORY); }
            let data = bytes(c, a, abi::vm::LIBRARY_MAX)?;
            if data.get(..7) != Some(b"\x7fELF\x02\x01\x01") || data.get(16..18) != Some(&[3,0]) {
                return Err(err::INVALID);
            }
            use yarixos_crypto::hash::{Hash,Sha256};
            let id=Sha256::digest(&data);
            s.libraries.retain(|x|x.1.strong_count()!=0);
            if let Some(shared)=s.libraries.iter().find(|x|x.0==id).and_then(|x|x.1.upgrade()) {
                return p.add(Object::Memory(shared,rights::EXECUTE)).map(Some);
            }
            let mut frames = Vec::new();
            for chunk in data.chunks(4096) {
                let frame = memory::FramePage(memory::pages(0));
                // SAFETY: fresh page, at most 4096 bytes, never writable from userspace.
                unsafe { core::ptr::copy_nonoverlapping(chunk.as_ptr(), frame.0 as *mut u8, chunk.len()); }
                frames.push(frame);
            }
            let frames=Rc::new(Frames::Owned(frames));
            if s.libraries.len()<64 {s.libraries.push((id,Rc::downgrade(&frames)));}
            p.add(Object::Memory(frames, rights::EXECUTE))?
        }
        sys::VMO_CREATE if b == abi::vm::FILE_SHARED as usize => {
            let Object::Disk(ino, flags, _) = p.get(c)? else { return Err(err::UNSUPPORTED); };
            if flags & abi::fs::READ == 0 { return Err(err::ACCESS); }
            let extra = if flags & abi::fs::WRITE != 0 { rights::WRITE } else { 0 };
            if a == 0 || a > MAX_HEAP || !d.is_multiple_of(4096) || d.checked_add(a).is_none() {
                return Err(err::INVALID);
            }
            let ino = ino.ino;
            let stat = crate::disk::stat(ino)?;
            if stat.kind != abi::fs::KIND_FILE { return Err(err::INVALID); }
            let count = a.div_ceil(4096);
            let mut pages = Vec::new();
            pages.try_reserve_exact(count).map_err(|_| err::NO_MEMORY)?;
            s.file_pages.retain(|_, v| v.strong_count() != 0);
            for off in (0..a).step_by(4096) {
                let key = [stat.fs_id, stat.ino, (d + off) as u64];
                if let Some(frame) = s.file_pages.get(&key).and_then(alloc::rc::Weak::upgrade) {
                    pages.push(frame);
                    continue;
                }
                if memory::available() <= 1024 { return Err(err::NO_MEMORY); }
                let frame = Rc::new(memory::FramePage(memory::pages(0)));
                // SAFETY: fresh zeroed identity-mapped page, unpublished until the read finishes.
                let buf = unsafe { core::slice::from_raw_parts_mut(frame.0 as *mut u8, 4096) };
                let mut done = 0;
                while done < buf.len() {
                    let n = crate::disk::read(ino, (d + off + done) as _, &mut buf[done..])?;
                    if n == 0 { break; }
                    done += n;
                }
                s.file_pages.insert(key, Rc::downgrade(&frame));
                pages.push(frame);
            }
            let frames = Rc::new(Frames::Shared(pages));
            p.add(Object::Memory(frames, extra))?
        }
        sys::VMO_CREATE => {
            if b != 0 { return Err(err::INVALID); }
            if a == 0 || a > MAX_HEAP {
                return Err(err::NO_MEMORY);
            }
            let count = a.div_ceil(4096);
            if memory::available() < count + 1024 {
                return Err(err::NO_MEMORY);
            }
            p.add(Object::Memory(
                Rc::new(Frames::Owned(
                    (0..count)
                        .map(|_| memory::FramePage(memory::pages(0)))
                        .collect(),
                )),
                rights::WRITE,
            ))?
        }
        sys::VM_MAP => {
            let lazy = d == abi::vm::LAZY as usize;
            let image = if lazy && a != 0 {
                let Object::File(node, _) = p.get(a)? else { return Err(err::UNSUPPORTED); };
                let end = b.checked_add(c).ok_or(err::INVALID)?;
                let bytes = node.data.and_then(|data| data.get(b..end)).ok_or(err::UNSUPPORTED)?;
                if !c.is_multiple_of(4096) || !(bytes.as_ptr() as usize).is_multiple_of(4096) {
                    return Err(err::UNSUPPORTED);
                }
                Some(bytes)
            } else { None };
            let (frames, extra) = if lazy {
                if (image.is_none() && b != 0) || p.sandbox.bits() != 0 { return Err(err::ACCESS); }
                (Rc::new(Frames::Owned(Vec::new())), rights::WRITE)
            } else if let Object::Memory(frames, extra) = p.get(a)?.clone() {
                (frames, extra)
            } else { return Err(err::WRONG_TYPE); };
            let shared = !lazy && d & abi::vm::SHARED as usize != 0;
            let fixed = !lazy && d & abi::vm::FIXED as usize != 0;
            let replace = fixed && d & abi::vm::REPLACE as usize != 0;
            let d = if lazy { 3 } else { d & !((abi::vm::FIXED | abi::vm::SHARED | abi::vm::REPLACE) as usize) };
            if !b.is_multiple_of(4096)
                || c == 0
                || c > MAX_HEAP
                || (!lazy && b.checked_add(c).is_none_or(|end| end > frames.len() * 4096))
                || (d != abi::vm::READ as usize
                    && !(extra == rights::WRITE && d == (abi::vm::READ | abi::vm::WRITE) as usize)
                    && !(extra == rights::EXECUTE && d == (abi::vm::READ | abi::vm::EXEC) as usize))
                || (!fixed && f.r8 != 0)
            {
                return Err(err::UNSUPPORTED);
            }
            let len = c.next_multiple_of(4096);
            let mut start = if fixed { f.r8 as usize } else { HEAP };
            if !start.is_multiple_of(4096) || start < HEAP || start > HEAP + MAX_HEAP * 4 - len {
                return Err(err::INVALID);
            }
            if replace {
                // The interrupt gate serializes page-table and range updates.
                // Reserve split records before removing any translation.
                let end = start + len;
                p.mappings.try_reserve(3).map_err(|_| err::NO_MEMORY)?;
                p.remove_mappings(root, start, end);
            }
            p.mappings.sort_by_key(|v| v.0);
            for (addr, _, _, size, _) in &p.mappings {
                if start + len <= *addr {
                    break;
                }
                if start < addr + size {
                    if fixed { return Err(err::NO_MEMORY); }
                    start = addr + size;
                }
            }
            if start + len > HEAP + MAX_HEAP * 4 {
                return Err(err::NO_MEMORY);
            }
            if lazy && memory::available() < len.div_ceil(2 << 20) + 1024 { return Err(err::NO_MEMORY); }
            for off in (0..len).step_by(4096) {
                if lazy {
                    if let Some(bytes) = image {
                        root.map_image(start + off, &bytes[off..off+4096], USER | memory::COPY_ON_WRITE | NX);
                    } else {
                        root.map_zero(start + off, USER | WRITE | NX);
                    }
                    continue;
                }
                root.map_borrowed(
                    start + off,
                    frames[(b + off) / 4096].0,
                    USER | if shared { memory::SHARED } else { 0 } | if d & abi::vm::EXEC as usize == 0 { NX } else { 0 }
                        | if d & abi::vm::WRITE as usize != 0 {
                            WRITE
                        } else {
                            0
                        },
                );
            }
            if abi::vm::dso_slot(start) && d & abi::vm::EXEC as usize != 0 {
                p.dso_slots |= 1 << ((start-abi::vm::DSO_START)/abi::vm::DSO_STEP);
            }
            p.mappings.push((start, frames, b, len, extra == rights::WRITE));
            start as i64
        }
        sys::VM_PROTECT if (abi::vm::CHECK_RANGE as usize..=abi::vm::DISCARD_PRIVATE as usize).contains(&c) => {
            let end = a.checked_add(b).ok_or(err::INVALID)?;
            if b == 0 || !a.is_multiple_of(4096) || !end.is_multiple_of(4096) { return Err(err::INVALID); }
            let (_, frames, _, _, _) = p.mappings.iter().find(|(start, _, _, len, _)|
                *start <= a && end <= start + len).ok_or(err::NO_MEMORY)?;
            if c == abi::vm::DISCARD_PRIVATE as usize {
                if !frames.is_empty() { return Err(err::UNSUPPORTED); }
                for va in (a..end).step_by(4096) {
                    if !root.discard_zero(va) { return Err(err::NO_MEMORY); }
                }
            }
            // Every present page, including the shared zero page, is nonpageable.
            0
        }
        sys::VM_PROTECT => {
            // Native data VMOs only. Never turn executable library pages into writable data.
            if !a.is_multiple_of(4096) || b == 0 || c > 3 {
                return Err(err::INVALID);
            }
            let size = b.checked_next_multiple_of(4096).ok_or(err::INVALID)?;
            let end = a.checked_add(size).ok_or(err::INVALID)?;
            if !p.mappings.iter().any(|(start, frames, _, len, writable)| {
                (*writable || (c <= 1 && matches!(frames.as_ref(), Frames::Shared(_))))
                    && *start <= a && end <= start + len
            }) {
                return Err(err::ACCESS);
            }
            let flags = NX | match c {
                0 => memory::NO_ACCESS,
                1 => USER,
                _ => USER | WRITE,
            };
            for va in (a..end).step_by(4096) {
                if !root.protect_private(va, flags) {
                    return Err(err::INVALID);
                }
            }
            0
        }
        sys::VM_UNMAP => {
            if !a.is_multiple_of(4096) || !b.is_multiple_of(4096) || b == 0 {
                return Err(err::INVALID);
            }
            let end = a.checked_add(b).ok_or(err::INVALID)?;
            if a < HEAP || end > HEAP + MAX_HEAP * 4 { return Err(err::INVALID); }
            p.mappings.try_reserve(1).map_err(|_| err::NO_MEMORY)?;
            p.remove_mappings(root, a, end);
            s.file_pages.retain(|_, page| page.strong_count() != 0);
            0
        }
        sys::INPUT_READ => {
            if !matches!(p.get(a)?, Object::Input) {
                return Err(err::WRONG_TYPE);
            }
            let mut count = 0;
            while count < c.min(abi::input::READ_MAX) {
                let Some(event) = crate::ps2::event() else {
                    break;
                };
                put(
                    root,
                    b.checked_add(count * size_of::<abi::InputEvent>())
                        .ok_or(err::FAULT)?,
                    &event,
                )?;
                count += 1;
            }
            if count == 0 && c != 0 {
                return Err(err::SHOULD_WAIT);
            }
            count as i64
        }
        sys::FS_OPEN | sys::FS_STAT | sys::FS_MKDIR
            if disk_path(&bytes(a, b, 4096)?)?.is_some() =>
        {
            let path = disk_path(&bytes(a, b, 4096)?)?.unwrap();
            match f.rax {
                sys::FS_OPEN => {
                    let flags = c as u32;
                    let mode = if flags & abi::fs::PRIVATE_CREATE != 0 { 0o600 } else { abi::fs::creation_mode(d as u64, 0o666) };
                    let flags = flags & !abi::fs::PRIVATE_CREATE;
                    let ino = crate::disk::open_mode(&path, flags, mode & !p.mask)?;
                    let handle = p.add(Object::Disk(Rc::new(ino), flags, Rc::default()))?;
                    note(s, "Open", &path, None, None);
                    handle
                }
                sys::FS_STAT => {
                    if d < 64 {
                        return Err(err::BUFFER_TOO_SMALL);
                    }
                    put_stat(root, c, d, &crate::disk::stat(crate::disk::lookup(&path)?)?)?;
                    0
                }
                _ => {
                    crate::disk::mkdir_mode(&path, abi::fs::creation_mode(c as u64, 0o777) & !p.mask)?;
                    note(s, "Mkdir", &path, None, None);
                    0
                }
            }
        }
        sys::FS_SYNC => {
            crate::disk::sync()?;
            0
        }
        sys::FILE_READ
        | sys::FILE_READ_AT
        | sys::FILE_WRITE
        | sys::FILE_WRITE_AT
        | sys::FILE_TRUNCATE
        | sys::FILE_SYNC
        | sys::FILE_STAT
        | sys::FILE_SEEK
        | sys::FILE_READDIR
            if matches!(p.get(a)?, Object::Disk(..)) =>
        {
            let Object::Disk(ino, flags, cursor) = p.get(a)? else {
                unreachable!()
            };
            match f.rax {
                sys::FILE_TRUNCATE => {
                    if flags & abi::fs::WRITE == 0 {
                        return Err(err::ACCESS);
                    }
                    if b > i64::MAX as usize {
                        return Err(err::OUT_OF_RANGE);
                    }
                    crate::disk::truncate(ino.ino, b as u64)?;
                    note(s, "Truncate", &ino.path, Some(b), None);
                    0
                }
                sys::FILE_SYNC => {
                    crate::disk::sync()?;
                    0
                }
                sys::FILE_STAT => {
                    if c < 64 {
                        return Err(err::BUFFER_TOO_SMALL);
                    }
                    put_stat(root, b, c, &crate::disk::stat(ino.ino)?)?;
                    0
                }
                sys::FILE_SEEK => {
                    if matches!(c as u32, abi::fs::SEEK_DATA | abi::fs::SEEK_HOLE) {
                        if b > i64::MAX as usize { return Err(err::INVALID); }
                        let pos = crate::disk::seek_extent(ino.ino, b as u64, c as u32 == abi::fs::SEEK_DATA)?
                            .ok_or(err::NOT_FOUND)?;
                        cursor.set(pos as usize);
                        return Ok(Some(pos as i64));
                    }
                    let base = match c as u32 {
                        abi::fs::SEEK_SET => 0,
                        abi::fs::SEEK_CUR => cursor.get(),
                        abi::fs::SEEK_END => crate::disk::stat(ino.ino)?.size as usize,
                        _ => return Err(err::INVALID),
                    };
                    let pos = base
                        .checked_add_signed(b as isize)
                        .filter(|&v| v <= i64::MAX as usize)
                        .ok_or(err::OUT_OF_RANGE)?;
                    cursor.set(pos);
                    pos as i64
                }
                sys::FILE_READDIR => {
                    if flags & abi::fs::READ == 0 {
                        return Err(err::ACCESS);
                    }
                    let mut n = 0;
                    for entry in crate::disk::entries(ino.ino)?
                        .into_iter()
                        .skip(cursor.get())
                        .take(c.min(64))
                    {
                        put(
                            root,
                            b.checked_add(n * size_of::<abi::DirEntry>())
                                .ok_or(err::FAULT)?,
                            &entry,
                        )?;
                        n += 1;
                    }
                    cursor.set(cursor.get() + n);
                    n as i64
                }
                sys::FILE_READ | sys::FILE_READ_AT => {
                    if flags & abi::fs::READ == 0 {
                        return Err(err::ACCESS);
                    }
                    let off = if f.rax == sys::FILE_READ_AT {
                        d
                    } else {
                        cursor.get()
                    };
                    let mut data = vec![0; c.min(4096)];
                    let n = crate::disk::read(ino.ino, off as _, &mut data)?;
                    root.copy_out(b, &data[..n])?;
                    if f.rax == sys::FILE_READ {
                        cursor.set(off + n);
                    }
                    note(s, "Read", &ino.path, Some(n), None);
                    n as i64
                }
                _ => {
                    if flags & abi::fs::WRITE == 0 {
                        return Err(err::ACCESS);
                    }
                    let off = if f.rax == sys::FILE_WRITE_AT {
                        d
                    } else if flags & abi::fs::APPEND != 0 {
                        crate::disk::stat(ino.ino)?.size as usize
                    } else {
                        cursor.get()
                    };
                    let data = bytes(b, c.min(4096), 4096)?;
                    let n = crate::disk::write(ino.ino, off as _, &data)?;
                    let mut done = 0;
                    while done < n && !s.file_pages.is_empty() {
                        let pos = off + done;
                        let within = pos % 4096;
                        let count = (4096 - within).min(n - done);
                        // The native writable volume has filesystem ID 2.
                        let key = [2, ino.ino, (pos - within) as u64];
                        if let Some(frame) = s.file_pages.get(&key).and_then(alloc::rc::Weak::upgrade) {
                            // SAFETY: the live frame is identity-mapped. Both ranges are bounded
                            // and the syscall staging buffer is separate from the mapped file.
                            unsafe { core::ptr::copy_nonoverlapping(data[done..].as_ptr(),
                                (frame.0 + within) as *mut u8, count); }
                        }
                        done += count;
                    }
                    if f.rax == sys::FILE_WRITE {
                        cursor.set(off + n);
                    }
                    note(s, "Write", &ino.path, Some(n), None);
                    n as i64
                }
            }
        }
        sys::FILE_READ | sys::FILE_READ_AT | sys::FILE_SEEK | sys::FILE_STAT | sys::FILE_READDIR | sys::FILE_WRITE if matches!(p.get(a)?,Object::Media(..)) =>{
            let Object::Media(node,cursor)=p.get(a)? else{unreachable!()};
            match f.rax{
              sys::FILE_STAT=>{if c<64{return Err(err::BUFFER_TOO_SMALL)}put_stat(root,b,c,&node.stat())?;0}
              sys::FILE_SEEK=>{let base=match c as u32{abi::fs::SEEK_SET=>0,abi::fs::SEEK_CUR=>cursor.get(),abi::fs::SEEK_END=>node.size() as usize,_=>return Err(err::INVALID)};let pos=base.checked_add_signed(b as isize).filter(|p|*p<=i64::MAX as usize).ok_or(err::OUT_OF_RANGE)?;cursor.set(pos);pos as i64}
              sys::FILE_READDIR=>{let mut entries=vec![abi::DirEntry::empty();c.min(64)];let (n,next)=node.readdir(cursor.get() as u64,&mut entries)?;for (i,e) in entries[..n].iter().enumerate(){put(root,b.checked_add(i*size_of::<abi::DirEntry>()).ok_or(err::FAULT)?,e)?}cursor.set(next as usize);n as i64}
              sys::FILE_WRITE=>return Err(err::READ_ONLY),
              _=>{let offset=if f.rax==sys::FILE_READ_AT{d}else{cursor.get()};let mut buf=vec![0;c.min(4096)];let n=node.read_at(offset as u64,&mut buf)?;root.copy_out(b,&buf[..n])?;if f.rax==sys::FILE_READ{cursor.set(offset+n)}n as i64}
            }
        }
        sys::FS_STATFS=>{
            if d<size_of::<abi::StatFs>(){return Err(err::BUFFER_TOO_SMALL)}
            let raw=bytes(a,b,4096)?;let path=core::str::from_utf8(&raw).map_err(|_|err::INVALID)?;
            let st=if let Some(s)=crate::removable::stats(path){s}else if let Some(p)=disk_path(&raw)?{crate::disk::lookup(&p)?;crate::disk::stats()?}else{crate::image::lookup(&raw).ok_or(err::NOT_FOUND)?;crate::image::stats()};
            put(root,c,&st)?;0
        }
        sys::FS_STAT => {
            let raw=bytes(a,b,4096)?;
            if let Some(node)=crate::removable::path(&raw){
                let node=node?;
                if f.rax==sys::FS_STAT{if d<64{return Err(err::BUFFER_TOO_SMALL)}put_stat(root,c,d,&node.stat())?;return Ok(Some(0))}
                if c as u32 & !(abi::fs::READ|abi::fs::DIRECTORY)!=0{return Err(err::READ_ONLY)}
                if c as u32 & abi::fs::DIRECTORY!=0 && node.kind()!=abi::fs::KIND_DIR{return Err(err::NOT_DIR)}
                return Ok(Some(p.add(Object::Media(node,Rc::default()))?))
            }
            let node=crate::image::lookup(&raw).ok_or(err::NOT_FOUND)?;
            if d < 64 {
                return Err(err::BUFFER_TOO_SMALL);
            }
            put_stat(root, c, d, &node.stat())?;
            0
        }
        sys::FS_MKDIR => return Err(err::READ_ONLY),
        sys::FS_OPEN => {
            let raw=bytes(a,b,4096)?;
            if let Some(node)=crate::removable::path(&raw){
                let node=node?;
                if f.rax==sys::FS_STAT{if d<64{return Err(err::BUFFER_TOO_SMALL)}put_stat(root,c,d,&node.stat())?;return Ok(Some(0))}
                if c as u32 & !(abi::fs::READ|abi::fs::DIRECTORY)!=0{return Err(err::READ_ONLY)}
                if c as u32 & abi::fs::DIRECTORY!=0 && node.kind()!=abi::fs::KIND_DIR{return Err(err::NOT_DIR)}
                return Ok(Some(p.add(Object::Media(node,Rc::default()))?))
            }
            let node=crate::image::lookup(&raw).ok_or(err::NOT_FOUND)?;
            if c as u32 & !(abi::fs::READ | abi::fs::DIRECTORY) != 0 {
                return Err(err::READ_ONLY);
            }
            if c as u32 & abi::fs::DIRECTORY != 0 && node.data.is_some() {
                return Err(err::NOT_DIR);
            }
            p.add(Object::File(node, Rc::default()))?
        }
        sys::FILE_STAT => {
            let Object::File(node, _) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            if c < 64 {
                return Err(err::BUFFER_TOO_SMALL);
            }
            put_stat(root, b, c, &node.stat())?;
            0
        }
        sys::FILE_SEEK => {
            let Object::File(node, cursor) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            let len = node.data.ok_or(err::IS_DIR)?.len();
            let base = match c as u32 {
                abi::fs::SEEK_SET => 0,
                abi::fs::SEEK_CUR => cursor.get(),
                abi::fs::SEEK_END => len,
                _ => return Err(err::INVALID),
            };
            let pos = base
                .checked_add_signed(b as isize)
                .filter(|v| *v <= i64::MAX as usize)
                .ok_or(err::OUT_OF_RANGE)?;
            cursor.set(pos);
            pos as i64
        }
        sys::FILE_READDIR => {
            let Object::File(node, cursor) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            if node.data.is_some() {
                return Err(err::NOT_DIR);
            }
            let mut n = 0;
            for entry in node.entries(cursor.get()).take(c.min(64)) {
                put(
                    root,
                    b.checked_add(n * size_of::<abi::DirEntry>())
                        .ok_or(err::FAULT)?,
                    &entry,
                )?;
                n += 1;
            }
            cursor.set(cursor.get() + n);
            n as i64
        }
        sys::FILE_READ | sys::FILE_READ_AT if matches!(p.get(a)?, Object::File(..)) => {
            let Object::File(node, cursor) = p.get(a)? else {
                unreachable!()
            };
            let data = node.data.ok_or(err::IS_DIR)?;
            let start = if f.rax == sys::FILE_READ_AT {
                d
            } else {
                cursor.get()
            }
            .min(data.len());
            let n = c.min(data.len() - start);
            root.copy_out(b, &data[start..start + n])?;
            if f.rax == sys::FILE_READ && n > 0 {
                cursor.set(start + n);
            }
            n as i64
        }
        sys::FILE_WRITE if matches!(p.get(a)?,Object::Channel(_)) => {
            let Object::Channel(ch)=p.get(a)? else {unreachable!()};
            if ch.rights & rights::WRITE == 0 {return Err(err::ACCESS)}
            let len=c.min(4096);
            if len>0 {ch.send(bytes(b,len,4096)?,Vec::new())?;}
            len as i64
        }
        sys::FILE_WRITE => {
            if !matches!(p.get(a)?, Object::Console) {
                return Err(err::WRONG_TYPE);
            }
            let data = bytes(b, c.min(4096), 4096)?;
            crate::console::output(&data);
            data.len() as i64
        }
        sys::FILE_READ if matches!(p.get(a)?,Object::Channel(_)) => {
            let Object::Channel(ch)=p.get(a)? else {unreachable!()};
            ch.read_bytes(c,|data|root.copy_out(b,data))? as i64
        }
        sys::FILE_READ => {
            if !matches!(p.get(a)?, Object::Console) {
                return Err(err::WRONG_TYPE);
            }
            if c == 0 {
                0
            } else if let Some(byte) = crate::console::try_input() {
                // A Linux terminal reader may interpret a lone ESC as a complete
                // key. Include already queued bytes of a cursor or function key.
                let mut bytes = [byte; 64];
                let mut n = 1;
                // The native console relay also forwards these sequences
                // to LinuxRun. Keep a queued key in one channel message.
                while n < c.min(bytes.len()) {
                    let Some(next) = crate::console::try_input() else { break };
                    bytes[n] = next;
                    n += 1;
                }
                root.copy_out(b, &bytes[..n])?;
                n as i64
            } else {
                return Err(err::SHOULD_WAIT);
            }
        }
        sys::OBJECT_WAIT_MANY => {
            if b > abi::limits::WAIT_MANY_MAX {
                return Err(err::INVALID);
            }
            let mut items = Vec::new();
            let mut count = 0;
            for i in 0..b {
                let address = a
                    .checked_add(i * size_of::<abi::WaitItem>())
                    .ok_or(err::FAULT)?;
                let mut it: abi::WaitItem = get(root, address)?;
                it.observed = readiness(p, &it, s.ticks * 10_000_000)?;
                count += i64::from(it.observed != 0);
                put(root, address, &it)?;
                items.push(it);
            }
            if count != 0 {
                count
            } else if c as u64 <= s.ticks * 10_000_000 {
                return Err(err::TIMED_OUT);
            } else {
                *current.waiting.borrow_mut() = items;
                current.deadline.set(c as u64);
                s.parked.push(current.clone());
                return Ok(None);
            }
        }
        sys::CHANNEL_CREATE => {
            if b as u64 & !abi::CHANNEL_TERMINAL != 0 {
                return Err(err::UNSUPPORTED);
            }
            let (mut l, mut r) = Endpoint::pair();
            l.terminal=b!=0; r.terminal=b!=0;
            if b != 0 {
                l.tty = Some(Default::default());
                r.tty = l.tty.clone();
            }
            if p.handles.iter().flatten().count()+2 > p.nofile {
                return Err(err::LIMIT);
            }
            let l = p.add(Object::Channel(l))? as u32;
            let r = p.add(Object::Channel(r))? as u32;
            if let Err(e) = put(root, a, &[l, r]) {
                p.handles[l as usize - 1] = None;
                p.handles[r as usize - 1] = None;
                return Err(e);
            }
            0
        }
        sys::CHANNEL_WRITE => {
            let Object::Channel(ch) = p.get(a)?.clone() else {
                return Err(err::WRONG_TYPE);
            };
            if ch.rights & rights::WRITE == 0 {
                return Err(err::ACCESS);
            }
            if f.r8 as usize > abi::limits::MSG_HANDLES_MAX {
                return Err(err::TOO_BIG);
            }
            let data = bytes(b, c, abi::limits::MSG_BYTES_MAX)?;
            let mut ids = Vec::new();
            let mut objects = Vec::new();
            for i in 0..f.r8 as usize {
                let id = get::<u32>(root, d.checked_add(i * 4).ok_or(err::FAULT)?)? as usize;
                let obj = p.get(id)?;
                if ids.contains(&id) {
                    return Err(err::INVALID);
                }
                if let Object::Channel(endpoint) = obj {
                    if endpoint.rights & rights::TRANSFER == 0 {
                        return Err(err::ACCESS);
                    }
                    if ch.related(endpoint) {
                        return Err(err::INVALID);
                    }
                }
                ids.push(id);
                objects.push(obj.clone());
            }
            ch.send(data, objects)?;
            for id in ids {
                p.handles[id - 1] = None;
            }
            0
        }
        sys::CHANNEL_READ => {
            let Object::Channel(ch) = p.get(a)?.clone() else {
                return Err(err::WRONG_TYPE);
            };
            if ch.rights & rights::READ == 0 {
                return Err(err::ACCESS);
            }
            ch.front(|data, objects| {
                put(
                    root,
                    f.r9 as usize,
                    &abi::ReadResult {
                        bytes: data.len() as _,
                        handles: objects.len() as _,
                    },
                )?;
                if data.len() > c || objects.len() > f.r8 as usize {
                    return Err(err::BUFFER_TOO_SMALL);
                }
                if objects.len() + p.handles.iter().flatten().count() > 64 {
                    return Err(err::LIMIT);
                }
                root.copy_out(b, data)?;
                let mut ids = Vec::new();
                for obj in objects {
                    ids.push(p.add(obj.clone())? as u32);
                }
                for (i, id) in ids.iter().enumerate() {
                    if let Err(e) = d
                        .checked_add(i * 4)
                        .ok_or(err::FAULT)
                        .and_then(|addr| put(root, addr, id))
                    {
                        for id in &ids {
                            p.handles[*id as usize - 1] = None;
                        }
                        return Err(e);
                    }
                }
                Ok(0)
            })?
        }
        sys::PROCESS_OPEN => {
            if !matches!(p.get(a)?,Object::Resource(mask) if mask & rights::OPEN_PROCESS!=0)
                || (c != rights::SAME as usize && c != (rights::BASIC | rights::MANAGE) as usize)
            {
                return Err(err::ACCESS);
            }
            let id = b.checked_add(5).ok_or(err::INVALID)?;
            let target = s
                .queue
                .iter()
                .chain(s.parked.iter())
                .find(|t| t.pid == id && t.id == id)
                .cloned()
                .ok_or(err::NOT_FOUND)?;
            // SAFETY: target is not current and cannot run during a syscall.
            let state = unsafe { &*target.process.get() };
            if id <= 6 || id == current.pid || state.display_client || state.auth != 0 || p.uid != 0 && p.uid != state.uid {
                return Err(err::ACCESS);
            }
            p.add(Object::Child(id, state.exit.clone(), Arc::downgrade(&target), state.pgid.clone(), state.event.clone()))?
        }
        sys::PROCESS_KILL => {
            let Object::Child(pid, status, target, _, _) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            if status.get().is_some() { return Ok(Some(0)); }
            // Linux execve replaces the main thread while preserving the process PID.
            let live = s.queue.iter().chain(s.parked.iter()).find(|t| t.pid == *pid).cloned();
            if let Some(t) = live.or_else(|| target.upgrade()) {
                if t.pid == current.pid {
                    return Err(err::UNSUPPORTED);
                }
                stop_group(s, &t, -1);
                status.set(Some(-1));
            }
            0
        }
        sys::PROCESS_SPAWN => {
            let req: abi::SpawnArgs = get(root, a)?;
            let linux = req.flags & abi::SPAWN_LINUX != 0;
            if req.args_len as usize > abi::limits::ARGS_MAX
                || req.handle_count > 16

                || req.cpu != abi::CPU_ANY
            {
                return Err(err::INVALID);
            }
            let packed_args = bytes(req.args as _, req.args_len as _, abi::limits::ARGS_MAX)?;
            let (policy,args) = crate::sandbox::Policy::decode(req.flags,&packed_args)?;
            let path = bytes(req.path as _, req.path_len as _, 4096)?;
            let stored;
            let data = if let Some(local) = crate::disk::path(&path)? {
                if local == "/modules" || local.starts_with("/modules/") {
                    return Err(err::ACCESS);
                }
                stored = crate::disk::executable(&local)?;
                stored.as_slice()
            } else {
                program(&path).ok_or(err::NOT_FOUND)?
            };
            if path.as_slice() == b"/bin/update"
                && s.updater
                    .as_ref()
                    .and_then(|w| w.upgrade())
                    .is_some_and(|exit| exit.get().is_none())
            {
                return Err(err::BUSY);
            }
            let module = core::str::from_utf8(&path).ok().and_then(|name| {
                if crate::platform::base_system() {
                    return None;
                }
                crate::modules::executable(name, yarix_update::Arch::X86_64, |path, max| {
                    if path == "/etc/update.pub" {
                        return Some(crate::image::lookup(path.as_bytes())?.data?.to_vec());
                    }
                    let ino = crate::disk::lookup(path.strip_prefix("/data")?).ok()?;
                    let len = usize::try_from(crate::disk::stat(ino).ok()?.size).ok()?;
                    if len > max {
                        return None;
                    }
                    let mut buf = Vec::new();
                    buf.try_reserve_exact(len).ok()?;
                    buf.resize(len, 0);
                    (crate::disk::read(ino, 0, &mut buf).ok()? == len).then_some(buf)
                })
            });
            let mut library = None;
            // Validate mutable native binaries before the bootstrap loader maps them.
            let data = module.as_deref().unwrap_or(data);
            let data = if policy.digest().is_some() && data.starts_with(yarix_update::ypkg::MAGIC) {
                data.get(yarix_update::ypkg::HEADER..).ok_or(err::BAD_ELF)?
            } else {data};
            if !linux {
                let candidate = data;
                let parsed = elf::parse(
                    &|off, out| {
                        let end = off.checked_add(out.len()).ok_or(err::BAD_ELF)?;
                        out.copy_from_slice(candidate.get(off..end).ok_or(err::BAD_ELF)?);
                        Ok(())
                    },
                    candidate.len(),
                    62,
                    CODE,
                    err::BAD_ELF,
                )?;
                let pages: usize = parsed
                    .segments
                    .iter()
                    .map(|seg| ((seg.vaddr % 4096) + seg.memsz).div_ceil(4096))
                    .sum();
                let mut required = pages;
                if let Some(link) = &parsed.link {
                    if link.provider { return Err(err::BAD_ELF); }
                    let image = program(link.path.as_bytes()).ok_or(err::NOT_FOUND)?;
                    let provider = elf::parse(&|off, out| {
                        let end = off.checked_add(out.len()).ok_or(err::BAD_ELF)?;
                        out.copy_from_slice(image.get(off..end).ok_or(err::BAD_ELF)?);
                        Ok(())
                    }, image.len(), 62, CODE, err::BAD_ELF)?;
                    if !parsed.accepts(&provider) { return Err(err::BAD_ELF); }
                    let group = threads().find_map(|(task, _)| task.root.4.get()
                        .filter(|text| core::ptr::eq(text.image, image)).cloned())
                        .unwrap_or_else(|| Rc::new(memory::Text { image, pages: Vec::new() }));
                    for seg in &provider.segments {
                        if group.pages.is_empty() || seg.flags & elf::PF_W != 0 {
                            required += ((seg.vaddr % 4096) + seg.memsz).div_ceil(4096);
                        }
                    }
                    library = Some((group, provider));
                }
                if required.saturating_add(1536) > memory::available() {
                    return Err(err::NO_MEMORY);
                }
            }
            if linux {
                crate::bootlog::append(alloc::format!("linuxrun launch {:?} parent={}\n", core::str::from_utf8(&path).unwrap_or("?"), s.current.pid).as_bytes());
            }

            if let Some(hash)=policy.digest() {
                use yarixos_crypto::hash::{Hash,Sha256};
                if Sha256::digest(data)!=hash {return Err(err::ACCESS)}
            }
            let mut moved = Vec::new();
            let mut ids = Vec::new();
            for i in 0..req.handle_count as usize {
                let h = get::<u32>(
                    root,
                    (req.handles as usize)
                        .checked_add(i * 4)
                        .ok_or(err::FAULT)?,
                )? as usize;
                if ids.contains(&h) {
                    return Err(err::INVALID);
                }
                let object = p.get(h)?;
                if matches!(object,Object::Channel(ch) if ch.rights & rights::TRANSFER==0) {
                    return Err(err::ACCESS);
                }
                moved.push(object.clone());
                ids.push(h);
            }
            if memory::available() < 1536 || s.queue.len() + s.parked.len() >= 64 {
                return Err(err::NO_MEMORY);
            }
            let exec = b == usize::MAX;
            if exec && (linux || policy.bits() != 0 || p.sandbox.bits() != 0 ||
                current.id != current.pid || p.workers.iter().any(|w| w.strong_count() != 0) ||
                p.auth != 0 || p.display_client) { return Err(err::UNSUPPORTED); }
            let id = if exec { current.pid } else { s.next_pid };
            let group = match b {
                usize::MAX => p.pgid.get(),
                0 => p.pgid.get(),
                1 => (id - 5) as u64,
                n if group_exists((n - 1) as u64) => (n - 1) as u64,
                _ => return Err(err::ACCESS),
            };
            let name = if req.name_len != 0 {
                bytes(req.name as _, req.name_len as _, abi::limits::PROCESS_NAME_MAX)?
            } else { Vec::new() };
            let mut child = if linux {
                let env = b"MALLOC_ARENA_MAX=1\0DBUS_SESSION_BUS_ADDRESS=unix:abstract=yarix-session\0LD_PRELOAD=/linux/lib/libyarix-desktop.so\0LD_LIBRARY_PATH=/linux/lib\0PATH=/linux/bin\0SHELL=/linux/bin/sh\0TERM=xterm-256color\0HOME=/data/home";
                let restricted_env = policy.linux_env();
                let env = restricted_env.as_ref().map_or(env.as_slice(), |v| v.as_bytes());
                linux::prepare(root, data)?.thread(s.image, id, &args, moved, env)?
            } else {
                // Match the permanent image slice by address AND length, never by
                // application name. Disk executables and Linux mappings stay private.
                let text = program(&path).filter(|image| core::ptr::eq(*image, data)).map(|image| {
                    threads().find_map(|(task, _)| task.root.3.get()
                        .filter(|text| core::ptr::eq(text.image, image)).cloned())
                        .unwrap_or_else(|| Rc::new(memory::Text { image, pages: Vec::new() }))
                });
                load_thread(s.image, id, Some(data), &args, moved, text, library)
            };
            if !name.is_empty() && let Some(task) = Arc::get_mut(&mut child) {
                task.name.fill(0);
                task.name[..name.len()].copy_from_slice(&name);
            }
            // SAFETY: child is newly initialized and has never run.
            let (status, child_group, event) = unsafe {
                let state = &mut *child.process.get();
                let confined = policy.bits()!=0;
                state.sandbox=policy;
                state.parent = (current.pid - 5) as u64;
                state.pgid.set(group);
                state.sid = p.sid;
                state.nice = p.nice;
                state.nofile = p.nofile;
                state.uid = p.uid;
                state.mask = p.mask;
                if !linux && !confined && module.is_none() {
                    state.auth = match path.as_slice() {
                        b"/bin/su" => 1,
                        b"/bin/passwd" => 2,
                        b"/bin/sudo" => 3,
                        b"/bin/compositor" => 4,
                        b"/bin/ypkg" => 5,
                        _ => 0,
                    };
                }
                state.linux = linux;
                if linux {
                    let (_,cwd) = linux::startup_args(&args);
                    state.lx.umask=p.mask;
                    state.lx.image_name = Rc::from(core::str::from_utf8(path.rsplit(|&b| b == b'/').next().unwrap_or(&path)).unwrap_or("?"));
                    state.lx.cwd = cwd;
                    (*child.context.get()).rdi = 0;
                    if let Ok(Object::Channel(ctl)) = state.get(4)
                        && ctl.rights & rights::READ != 0
                    {
                        state.lx.resize = Some(Rc::new((ctl.clone(), Cell::new([28,0,80,0,0,0,0,0]))));
                    }
                    state.handles.truncate(3);
                    for i in 0..2 {
                        if let Ok(obj @ (Object::Channel(Endpoint { terminal: true, .. }) | Object::Console)) = state.get(i + 1) {
                            state.lx.tty_io[i] = Some(obj.clone());
                        }
                    }
                }
                state.main = Some(Arc::downgrade(&child));
                state.terminal=!confined && path.as_slice()==b"/bin/terminal";
                state.w16_diagnostics = !confined && !linux && module.is_none()
                    && path.as_slice() == b"/bin/w16run"
                    && program(&path).is_some_and(|image| core::ptr::eq(image, data));
                state.display_client = !confined && path.as_slice() == b"/bin/compositor";
                state.module_updater = !confined && matches!(p.uid, 0 | 1000) && path.as_slice() == b"/bin/update";
                (state.exit.clone(), state.pgid.clone(), state.event.clone())
            };
            if exec {
                // SAFETY: new image is private. Keep the original wait handle and identity.
                unsafe {
                    let cp = &mut *child.process.get();
                    cp.parent = p.parent;
                    cp.pgid = p.pgid.clone();
                    cp.exit = p.exit.clone();
                    cp.event = p.event.clone();
                    cp.mask = p.mask;
                    *f = *child.context.get();
                    *fp = *child.fp.get();
                }
                linux::set_fs(0);
                s.retired = Some(current.clone());
                s.current = child;
                return Ok(Some(f.rax as i64));
            }
            if path.as_slice() == b"/bin/update" {
                s.updater = Some(Rc::downgrade(&status));
            }
            let h = p.add(Object::Child(id, status, Arc::downgrade(&child), child_group, event))?;
            for id in ids {
                p.handles[id - 1] = None;
            }
            s.next_pid += 1;
            if p.terminal && path.as_slice()==b"/bin/sh" {crate::warn!("native desktop: terminal shell started");}
            if path.as_slice()==b"/bin/bootlog"{crate::warn!("native: bootlog started");}
            s.enqueue_new(child);
            h
        }
        _ => return Err(err::UNSUPPORTED),
    };
    Ok(Some(n))
}
