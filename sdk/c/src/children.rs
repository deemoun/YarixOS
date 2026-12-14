//! Pipe descriptors, spawn file actions and waitable direct children.
use super::*;
use alloc::{boxed::Box, format, string::String};
use core::{
    ffi::CStr,
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};
use yarixos_rt::{
    channel::Channel,
    handle::{AsHandle, wait_item, wait_many},
    process::{Command, Process},
};

#[unsafe(no_mangle)]
static environ: AtomicPtr<*mut c_char> = AtomicPtr::new(ptr::null_mut());
pub(super) fn init_environ() -> (Vec<Vec<u8>>, Vec<*mut c_char>) {
    let mut strings: Vec<_> = env::vars()
        .iter()
        .map(|(k, v)| {
            CString::new(format!("{k}={v}"))
                .unwrap()
                .into_bytes_with_nul()
        })
        .collect();
    let mut pointers: Vec<_> = strings.iter_mut().map(|s| s.as_mut_ptr().cast()).collect();
    pointers.push(ptr::null_mut());
    environ.store(pointers.as_mut_ptr(), Ordering::Release);
    (strings, pointers)
}

#[unsafe(no_mangle)]
extern "C" fn pipe(ends: *mut i32) -> i32 {
    pair(ends, 0, false)
}

#[unsafe(no_mangle)]
extern "C" fn pipe2(ends: *mut i32, flags: i32) -> i32 {
    pair(ends, flags, false)
}

#[unsafe(no_mangle)]
extern "C" fn socketpair(domain: i32, kind: i32, protocol: i32, ends: *mut i32) -> i32 {
    if domain != 1 || kind & 15 != 1 || protocol != 0 {
        return finish(Err(95)) as i32;
    }
    pair(ends, kind & !15, true)
}

fn pair(ends: *mut i32, flags: i32, duplex: bool) -> i32 {
    if flags & !(2048 | 0x80000) != 0 { return finish(Err(22)) as i32; }
    finish((|| {
        if ends.is_null() {
            return Err(14);
        }
        let mut t = TABLE.lock();
        let mut free = t
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is_none())
            .map(|(i, _)| i);
        let a = free.next().ok_or(24)?;
        let b = free.next().ok_or(24)?;
        let (r, w) = Channel::create().map_err(errno)?;
        let (mut r, mut w) = if duplex {
            (Slot::new(description(r.into_handle(), true, true)?),
             Slot::new(description(w.into_handle(), true, true)?))
        } else {
            let r = Slot::new(description(
                r.as_handle()
                    .duplicate(yarixos_abi::rights::BASIC | yarixos_abi::rights::READ)
                    .map_err(errno)?,
                true,
                false,
            )?);
            let w = Slot::new(description(
                w.as_handle()
                    .duplicate(yarixos_abi::rights::BASIC | yarixos_abi::rights::WRITE)
                    .map_err(errno)?,
                false,
                true,
            )?);
            (r, w)
        };
        for slot in [&mut r, &mut w] {
            slot.cloexec = flags & 0x80000 != 0;
            slot.file.status.fetch_or(flags & 2048, Ordering::Relaxed);
        }
        t[a] = Some(r);
        t[b] = Some(w);
        // SAFETY: pipe takes a writable array of two ints.
        unsafe {
            ends.write(a as i32);
            ends.add(1).write(b as i32);
        }
        Ok(0)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_fd_flags(fd: i32, cmd: i32, arg: i32) -> i32 {
    finish((|| {
        let mut table = TABLE.lock();
        let s = table
            .get_mut(fd as usize)
            .and_then(Option::as_mut)
            .ok_or(9)?;
        match cmd {
            0 | 1030 => {
                let minimum = usize::try_from(arg).map_err(|_| 22)?;
                if minimum >= MAX_FDS { return Err(22); }
                let slot = Slot { file: s.file.clone(), cloexec: cmd == 1030 };
                let pos = table[minimum..].iter().position(Option::is_none).ok_or(24)? + minimum;
                table[pos] = Some(slot);
                Ok(pos as i64)
            }
            3 => Ok(s.file.status.load(Ordering::Relaxed) as i64),
            4 => {
                let old = s.file.status.load(Ordering::Relaxed);
                if (arg ^ old) & 1024 != 0 { return Err(95); }
                s.file.status.store((old & !2048) | (arg & 2048), Ordering::Relaxed);
                Ok(0)
            }
            1 => Ok(s.cloexec as i64),
            2 if arg & !1 == 0 => {
                s.cloexec = arg != 0;
                Ok(0)
            }
            _ => Err(22),
        }
    })()) as i32
}

enum Action {
    Open(usize, String, i32),
    Close(usize),
    Dup(usize, usize),
}
#[repr(C)]
struct Actions {
    state: *mut Vec<Action>,
}
#[unsafe(no_mangle)]
extern "C" fn posix_spawn_file_actions_init(a: *mut Actions) -> i32 {
    if a.is_null() {
        return 22;
    }
    // SAFETY: initializes the caller's uninitialized actions object.
    unsafe {
        a.write(Actions {
            state: Box::into_raw(Box::new(Vec::new())),
        })
    };
    0
}
#[unsafe(no_mangle)]
extern "C" fn posix_spawn_file_actions_destroy(a: *mut Actions) -> i32 {
    // SAFETY: caller passes an initialized, exclusively owned actions object.
    unsafe {
        let Some(a) = a.as_mut() else { return 22 };
        if a.state.is_null() {
            return 22;
        }
        drop(Box::from_raw(core::mem::replace(
            &mut a.state,
            ptr::null_mut(),
        )));
    }
    0
}
fn add(a: *mut Actions, action: Action) -> i32 {
    // SAFETY: caller supplies initialized actions with exclusive access.
    if let Some(v) = unsafe { a.as_mut().and_then(|a| a.state.as_mut()) } {
        v.push(action);
        0
    } else {
        22
    }
}
#[unsafe(no_mangle)]
extern "C" fn posix_spawn_file_actions_addopen(
    a: *mut Actions,
    fd: i32,
    path: *const c_char,
    flags: i32,
    _mode: u32,
) -> i32 {
    if fd as usize >= MAX_FDS {
        return 9;
    }
    // SAFETY: copy the caller's C pathname into the action list.
    match unsafe { paths::path(path) } {
        Ok(s) => add(a, Action::Open(fd as usize, s.into(), flags)),
        Err(e) => e,
    }
}
#[unsafe(no_mangle)]
extern "C" fn posix_spawn_file_actions_addclose(a: *mut Actions, fd: i32) -> i32 {
    if fd as usize >= MAX_FDS {
        return 9;
    }
    add(a, Action::Close(fd as usize))
}
#[unsafe(no_mangle)]
extern "C" fn posix_spawn_file_actions_adddup2(a: *mut Actions, src: i32, dst: i32) -> i32 {
    if src as usize >= MAX_FDS || dst as usize >= MAX_FDS {
        return 9;
    }
    add(a, Action::Dup(src as usize, dst as usize))
}

static CHILDREN: Mutex<Vec<(i32, Arc<Process>)>> = Mutex::new(Vec::new());
fn strings(p: *const *const c_char) -> Result<Vec<String>> {
    let mut result = Vec::new();
    let mut size = 0;
    if !p.is_null() {
        loop {
            // SAFETY: spawn receives a null-terminated vector of valid C strings.
            let s = unsafe { *p.add(result.len()) };
            if s.is_null() {
                break;
            }
            // SAFETY: non-null entries are NUL-terminated by the caller.
            let s = unsafe { CStr::from_ptr(s) }.to_str().map_err(|_| 22)?;
            size += s.len() + 1;
            if size > limits::ARGS_MAX {
                return Err(7);
            }
            result.push(s.into());
        }
    }
    Ok(result)
}
fn dup_handle(d: &Description) -> Result<Handle> {
    let raw = sys::handle_duplicate(d.raw, yarixos_abi::rights::SAME).map_err(errno)?;
    // SAFETY: handle_duplicate returns a fresh process-local handle.
    Ok(unsafe { Handle::from_raw(raw) })
}
/// Older native children require handles at positions 0 and 1. A closed
/// channel provides EOF/broken-pipe there; SDK children restore closed slots.
fn absent() -> Result<Handle> {
    let (h, _peer) = Channel::create().map_err(errno)?;
    Ok(h.into_handle())
}
pub(super) fn restore() {
    if env::declared("cfdmap").is_none() {
        return;
    }
    super::signals::restore_exec(env::declared("csig").unwrap_or(0));
    if let Some(start) = env::declared("cchildren") {
        let mut children = CHILDREN.lock();
        for i in start..process::startup_handle_count().saturating_sub(1) {
            if let Some(h) = process::take_startup_handle(i) {
                let child = Process::from_handle(h);
                if let Ok(info) = child.info() { children.push((info.pid as i32, Arc::new(child))); }
            }
        }
    }
    let mut t = TABLE.lock();
    for (fd, slot) in t.iter_mut().enumerate() {
        let Some(meta) = env::declared(&format!("cfd{fd}")) else {
            *slot = None;
            continue;
        };
        let read = meta & 1 != 0;
        let write = meta & 2 != 0;
        if fd < 3 {
            if let Some(s) = slot {
                // Startup has independent owned handles even when stderr aliases stdout.
                if s.file.readable != read || s.file.writable != write {
                    *slot = dup_handle(&s.file)
                        .and_then(|h| description(h, read, write))
                        .ok()
                        .map(Slot::new);
                }
            }
        } else {
            *slot = process::take_startup_handle(meta >> 2)
                .and_then(|h| description(h, read, write).ok())
                .map(Slot::new);
        }
        if let Some(s) = slot
            && let Some(size) = env::declared(&format!("pty{fd}"))
            && let Some(file) = Arc::get_mut(&mut s.file)
        {
            file.pty = Some(terminal::Pty::new(size == 1));
        }
    }
}
#[repr(C)]
struct SpawnAttr { flags: i32, group: i32 }

#[unsafe(no_mangle)]
extern "C" fn posix_spawn(
    pid: *mut i32,
    path: *const c_char,
    actions: *const Actions,
    attrs: *const SpawnAttr,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> i32 {
    // SAFETY: optional attributes are initialized by the caller for this call.
    let group = match unsafe { attrs.as_ref() } {
        None | Some(SpawnAttr { flags: 0, .. }) => None,
        Some(a) if a.flags != 2 => return 95,
        Some(a) if a.group < 0 => return 22,
        Some(a) => Some(a.group as u32),
    };
    spawn_impl(pid, path, actions, argv, envp, ptr::null(), 0, group, false)
}

#[unsafe(no_mangle)]
extern "C" fn yarix_spawn(
    pid: *mut i32, path: *const c_char, actions: *const Actions,
    argv: *const *const c_char, envp: *const *const c_char,
    cwd: *const c_char, detached: i32,
) -> i32 {
    spawn_impl(pid, path, actions, argv, envp, cwd, detached, None, false)
}

type ForkHook = Option<extern "C" fn()>;
static HOOKS: yarixos_rt::sync::Mutex<Vec<[ForkHook; 3]>> =
    yarixos_rt::sync::Mutex::new(Vec::new());

#[unsafe(no_mangle)]
extern "C" fn pthread_atfork(prepare: ForkHook, parent: ForkHook, child: ForkHook) -> i32 {
    let mut hooks = HOOKS.lock();
    if hooks.try_reserve(1).is_err() { return 12; }
    hooks.push([prepare, parent, child]);
    0
}

#[unsafe(no_mangle)]
extern "C" fn fork() -> i32 {
    // Callbacks can register further hooks. Never hold the registry across one.
    let hooks = HOOKS.lock().clone();
    for hook in hooks.iter().rev().filter_map(|h| h[0]) { hook(); }
    let pid = fork_inner();
    let saved = super::__yarix_errno();
    // SAFETY: the runtime owns a stable errno slot for the calling thread.
    let error = unsafe { *saved };
    for hook in hooks.iter().filter_map(|h| h[if pid == 0 { 2 } else { 1 }]) { hook(); }
    if pid < 0 {
        // SAFETY: restore the same thread's slot after parent callbacks.
        unsafe { *saved = error };
    }
    pid
}

fn fork_inner() -> i32 {
    finish((|| {
        let mut children = CHILDREN.lock();
        if children.len() >= limits::WAIT_MANY_MAX { return Err(11); }
        let h = {
            let _table = TABLE.try_lock().ok_or(11)?;
            let _hooks = HOOKS.try_lock().ok_or(11)?;
            super::posix_threads::snapshot()?
        };
        if h == 0 {
            children.clear();
            super::mapping::after_fork();
            super::signals::after_fork();
            return Ok(0);
        }
        // SAFETY: only the parent receives an owned nonzero process handle.
        let child = Process::from_handle(unsafe { Handle::from_raw(h as u32) });
        let id = child.pid() as i32;
        children.push((id, Arc::new(child)));
        Ok(id as i64)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn _exit(status: i32) -> ! { process::exit((status & 255) as i64) }

#[unsafe(no_mangle)]
extern "C" fn execve(path: *const c_char, argv: *const *const c_char, envp: *const *const c_char) -> i32 {
    let e = spawn_impl(ptr::null_mut(), path, ptr::null(), argv, envp, ptr::null(), 0, None, true);
    finish(Err(e)) as i32
}

#[unsafe(no_mangle)]
extern "C" fn execv(path: *const c_char, argv: *const *const c_char) -> i32 {
    execve(path, argv, environ.load(Ordering::Acquire).cast())
}

fn spawn_impl(
    pid: *mut i32, path: *const c_char, actions: *const Actions,
    argv: *const *const c_char, envp: *const *const c_char,
    cwd: *const c_char, detached: i32, group: Option<u32>, exec: bool,
) -> i32 {
    let run = || -> Result<()> {
        // SAFETY: caller supplies a valid pathname.
        let path = env::absolute(unsafe { paths::path(path)? });
        let args = strings(argv)?;
        let mut cmd = Command::new(&path)
            .argv0(args.first().ok_or(22)?)
            .args(args.iter().skip(1).map(String::as_str))
            .env_clear();
        if let Some(g) = group { cmd = cmd.process_group(g); }
        if !cwd.is_null() {
            // SAFETY: an optional child directory is a live C pathname.
            let directory = env::absolute(unsafe { paths::path(cwd)? });
            if yarixos_rt::fs::raw::stat(&directory).map_err(errno)?.kind != fs::KIND_DIR { return Err(20); }
            cmd = cmd.current_dir(&directory);
        }
        for pair in strings(envp)? {
            let (k, v) = pair.split_once('=').ok_or(22)?;
            cmd = cmd.env(k, v);
        }
        let mut slots = TABLE.lock().clone();
        // SAFETY: optional actions object and its vector remain live throughout spawn.
        if let Some(a) = unsafe { actions.as_ref() } {
            let actions = unsafe { a.state.as_ref() }.ok_or(22)?;
            for action in actions {
                match *action {
                    Action::Open(i, ref path, flags) => {
                        slots[i] = Some(open_file(path, flags)?);
                    }
                    Action::Close(i) => {
                        slots[i].take().ok_or(9)?;
                    }
                    Action::Dup(i, j) => {
                        let src = slots[i].as_ref().ok_or(9)?.file.clone();
                        slots[j] = Some(Slot::new(src));
                    }
                }
            }
        }
        cmd = cmd.startup_number("cfdmap", 1);
        let mut index = 2;
        for (fd, slot) in slots.iter().enumerate() {
            let file = slot.as_ref().filter(|s| !s.cloexec).map(|s| &s.file);
            if let Some(d) = file {
                let mode = (d.readable as usize) | ((d.writable as usize) << 1);
                let position = if fd > 2 { index } else { 0 };
                cmd = cmd.startup_number(&format!("cfd{fd}"), position * 4 + mode);
                if let Some(pty) = &d.pty {
                    cmd = cmd.startup_number(&format!("pty{fd}"), if pty.master { 1 } else { 2 });
                }
                let h = dup_handle(d)?;
                if fd == 2 {
                    cmd = cmd.stderr(h);
                } else {
                    cmd = cmd.handle(h);
                    if fd > 2 {
                        index += 1;
                    }
                }
            } else if fd < 2 {
                cmd = cmd.handle(absent()?);
            } else if fd == 2 {
                cmd = cmd.stderr(absent()?);
            }
        }
        if index + 1 > limits::SPAWN_HANDLES_MAX {
            return Err(7);
        }
        let signal_state = super::signals::exec_state();
        if signal_state != 0 { cmd = cmd.startup_number("csig", signal_state); }
        if exec {
            // Stderr is appended last by Command. Preserve waitable children before it.
            let children = CHILDREN.lock();
            if index + children.len() + 1 > limits::SPAWN_HANDLES_MAX { return Err(7); }
            if !children.is_empty() {
                cmd = cmd.startup_number("cchildren", index);
                for (_, child) in children.iter() {
                    cmd = cmd.handle(child.as_handle().duplicate(yarixos_abi::rights::SAME).map_err(errno)?);
                }
            }
            return cmd.exec().map(|_| ()).map_err(errno);
        }
        let mut children = CHILDREN.lock();
        if detached == 0 && children.len() >= limits::WAIT_MANY_MAX {
            return Err(11);
        }
        let proc = cmd.spawn().map_err(errno)?;
        let id = proc.pid() as i32;
        if detached == 0 { children.push((id, Arc::new(proc))); }
        if !pid.is_null() {
            // SAFETY: optional writable pid_t for the successful spawn.
            unsafe { pid.write(id) };
        }
        Ok(())
    };
    run().err().unwrap_or(0)
}
#[unsafe(no_mangle)]
extern "C" fn yarix_terminate_child(pid: i32) -> i32 {
    finish((|| {
        let children = CHILDREN.lock();
        let (_, child) = children.iter().find(|(id, _)| *id == pid).ok_or(10)?;
        child.kill().map_err(errno)?;
        Ok(0)
    })()) as i32
}

/// Waitable, close-on-exec descriptor for a direct child. Opening or polling
/// this descriptor never consumes the exit status returned by waitpid.
#[unsafe(no_mangle)]
extern "C" fn yarix_child_fd(pid: i32) -> i32 {
    finish((|| {
        let handle = {
            let children = CHILDREN.lock();
            let (_, child) = children.iter().find(|(id, _)| *id == pid).ok_or(10)?;
            child.as_handle().duplicate(yarixos_abi::rights::SAME).map_err(errno)?
        };
        let file = description(handle, false, false)?;
        let mut table = TABLE.lock();
        let fd = vacant(&*table)?;
        table[fd] = Some(Slot { file, cloexec: true });
        Ok(fd as i64)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn wait(status: *mut i32) -> i32 {
    waitpid(-1, status, 0)
}

#[unsafe(no_mangle)]
extern "C" fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32 {
    finish((|| {
        if options & !11 != 0 { return Err(22); }
        use yarixos_abi::identity::{GETPGID, CHILD_PGID};
        use yarixos_rt::fs::raw::identity;
        let group = match pid {
            0 => Some(identity(GETPGID, 0, 0).map_err(errno)?),
            ..=-2 => Some(pid.unsigned_abs() as u64),
            _ => None,
        };
        loop {
            let mut children = CHILDREN.lock();
            let mut pending = Vec::new();
            for i in 0..children.len() {
                let (id, child) = &children[i];
                if pid > 0 && pid != *id { continue; }
                if let Some(g) = group
                    && identity(CHILD_PGID, child.as_handle().raw() as u64, 0).map_err(errno)? != g {
                    continue;
                }
                if let Some(code) = child.try_wait().map_err(errno)? {
                    let (id, _) = children.swap_remove(i);
                    if !status.is_null() {
                        let encoded = match code {
                            -15 | -13 | -12 | -10 | -9 | -2 | -1 => -code as i32,
                            _ => ((code as i32) & 255) << 8,
                        };
                        // SAFETY: optional writable int supplied by caller.
                        unsafe { status.write(encoded) };
                    }
                    return Ok(id as i64);
                }
                if options & 10 != 0 {
                    let event = identity(yarixos_abi::identity::CHILD_EVENT,
                        child.as_handle().raw() as u64, options as u64).map_err(errno)?;
                    if event != 0 {
                        if !status.is_null() {
                            // SAFETY: caller supplies a writable status slot when nonnull.
                            unsafe { status.write(event as i32) };
                        }
                        return Ok(*id as i64);
                    }
                }
                pending.push(child.clone());
            }
            drop(children);
            if pending.is_empty() {
                return Err(10);
            }
            if options & 1 != 0 {
                return Ok(0);
            }
            let mut mask = yarixos_abi::signals::TERMINATED;
            if options & 2 != 0 { mask |= yarixos_abi::signals::STOPPED; }
            if options & 8 != 0 { mask |= yarixos_abi::signals::CONTINUED; }
            let mut waits: Vec<_> = pending
                .iter()
                .map(|c| wait_item(c.as_handle(), mask))
                .collect();
            super::signals::restartable(|| wait_many(&mut waits, None).map_err(errno))?;
        }
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn yarix_process_exists(pid: i64) -> i32 {
    finish(yarixos_rt::sysinfo::processes().map_err(errno).map(|items|
        i64::from(items.iter().any(|item| item.pid as i64 == pid && item.state != yarixos_abi::state::EXITED))
    )) as i32
}
