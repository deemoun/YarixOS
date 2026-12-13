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
    }
}
#[unsafe(no_mangle)]
extern "C" fn posix_spawn(
    pid: *mut i32,
    path: *const c_char,
    actions: *const Actions,
    attrs: *const u8,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> i32 {
    if !attrs.is_null() { return 95; }
    yarix_spawn(pid, path, actions, argv, envp, ptr::null(), 0)
}

#[unsafe(no_mangle)]
extern "C" fn yarix_spawn(
    pid: *mut i32, path: *const c_char, actions: *const Actions,
    argv: *const *const c_char, envp: *const *const c_char,
    cwd: *const c_char, detached: i32,
) -> i32 {
    let run = || -> Result<()> {
        // SAFETY: caller supplies a valid pathname.
        let path = env::absolute(unsafe { paths::path(path)? });
        let args = strings(argv)?;
        let mut cmd = Command::new(&path)
            .argv0(args.first().ok_or(22)?)
            .args(args.iter().skip(1).map(String::as_str))
            .env_clear();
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
extern "C" fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32 {
    finish((|| {
        if options & !1 != 0 || pid == 0 || pid < -1 {
            return Err(95);
        }
        loop {
            let mut children = CHILDREN.lock();
            let mut pending = Vec::new();
            for i in 0..children.len() {
                let (id, child) = &children[i];
                if pid != -1 && pid != *id {
                    continue;
                }
                if let Some(code) = child.try_wait().map_err(errno)? {
                    let (id, _) = children.swap_remove(i);
                    if !status.is_null() {
                        let encoded = match code {
                            -15 | -9 | -2 | -1 => -code as i32,
                            _ => ((code as i32) & 255) << 8,
                        };
                        // SAFETY: optional writable int supplied by caller.
                        unsafe { status.write(encoded) };
                    }
                    return Ok(id as i64);
                }
                pending.push(child.clone());
            }
            drop(children);
            if pending.is_empty() {
                return Err(10);
            }
            if options == 1 {
                return Ok(0);
            }
            let mut waits: Vec<_> = pending
                .iter()
                .map(|c| wait_item(c.as_handle(), yarixos_abi::signals::TERMINATED))
                .collect();
            wait_many(&mut waits, None).map_err(errno)?;
        }
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn yarix_process_exists(pid: i64) -> i32 {
    finish(yarixos_rt::sysinfo::processes().map_err(errno).map(|items|
        i64::from(items.iter().any(|item| item.pid as i64 == pid && item.state != yarixos_abi::state::EXITED))
    )) as i32
}
