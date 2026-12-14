//! Filesystem portion of the C SDK. Layouts correspond to dirent.h and sys/stat.h.
use super::{Result, errno, finish, get};
use alloc::boxed::Box;
use core::{
    ffi::{CStr, c_char},
    ptr,
};
use yarixos_rt::{env, fs};

pub(super) unsafe fn path<'a>(p: *const c_char) -> Result<&'a str> {
    if p.is_null() {
        return Err(14);
    }
    // SAFETY: caller guarantees a NUL-terminated string valid for the borrow.
    let s = unsafe { CStr::from_ptr(p) }.to_str().map_err(|_| 22)?;
    if s.is_empty() { Err(2) } else { Ok(s) }
}

fn on_path(p: *const c_char, op: fn(&str) -> yarixos_rt::Result<()>) -> i32 {
    // SAFETY: each exported caller takes a C pathname.
    finish(
        unsafe { path(p) }
            .and_then(|s| op(s).map_err(errno))
            .map(|()| 0),
    ) as i32
}
#[unsafe(no_mangle)]
extern "C" fn mkdir(p: *const c_char, mode: u32) -> i32 {
    // SAFETY: mkdir accepts a live NUL-terminated pathname.
    finish(unsafe { path(p) }.and_then(|s| fs::raw::mkdir_mode(s,mode).map(|_|0).map_err(errno))) as i32
}
#[unsafe(no_mangle)]
extern "C" fn unlink(p: *const c_char) -> i32 {
    on_path(p, fs::remove_file)
}
#[unsafe(no_mangle)]
extern "C" fn remove(p: *const c_char) -> i32 {
    on_path(p, |name| match fs::remove_file(name) {
        Err(yarixos_rt::Error::IS_DIR) => fs::remove_dir(name),
        result => result,
    })
}
#[unsafe(no_mangle)]
extern "C" fn rmdir(p: *const c_char) -> i32 {
    on_path(p, fs::remove_dir)
}
#[unsafe(no_mangle)]
extern "C" fn chdir(p: *const c_char) -> i32 {
    on_path(p, env::set_current_dir)
}
#[unsafe(no_mangle)]
extern "C" fn rename(src: *const c_char, dst: *const c_char) -> i32 {
    finish((|| {
        // SAFETY: rename receives two NUL-terminated C strings.
        let (src, dst) = unsafe { (path(src)?, path(dst)?) };
        fs::rename(src, dst).map_err(errno)?;
        Ok(0)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn getcwd(out: *mut c_char, size: usize) -> *mut c_char {
    let cwd = env::current_dir();
    if out.is_null() || size == 0 {
        finish(Err(22));
        return ptr::null_mut();
    }
    if size <= cwd.len() {
        finish(Err(34));
        return ptr::null_mut();
    }
    // SAFETY: caller supplies size writable bytes, including room for the terminator.
    unsafe {
        ptr::copy_nonoverlapping(cwd.as_ptr(), out.cast(), cwd.len());
        out.add(cwd.len()).write(0);
    }
    out
}

#[repr(C)]
pub(super) struct Stat {
    dev: u64,
    ino: u64,
    size: i64,
    mtime: i64,
    mode: u32,
    nlink: u32,
}
pub(super) fn store_stat(out: *mut Stat, s: yarixos_abi::Stat) -> Result<i64> {
    if out.is_null() {
        return Err(14);
    }
    let kind = match s.kind {
        fs::KIND_DIR => 0o040000,
        fs::KIND_FILE => 0o100000,
        fs::KIND_DEVICE => 0o020000,
        super::metadata::LINK => 0o120000,
        _ => 0,
    };
    let value = Stat {
        dev: s.fs_id,
        ino: s.ino,
        size: s.size.try_into().map_err(|_| 75)?,
        mtime: (s.mtime / 1_000_000_000) as i64,
        mode: kind | (s.mode & 0o7777),
        nlink: s.nlink,
    };
    // SAFETY: C caller provides aligned writable storage for struct stat.
    unsafe { out.write(value) };
    Ok(0)
}
#[unsafe(no_mangle)]
extern "C" fn stat(p: *const c_char, out: *mut Stat) -> i32 {
    // SAFETY: the C caller supplies a NUL-terminated pathname.
    finish(
        unsafe { path(p) }
            .and_then(|s| fs::raw::stat(s).map_err(errno))
            .and_then(|s| store_stat(out, s)),
    ) as i32
}
#[unsafe(no_mangle)]
extern "C" fn fstat(fd: i32, out: *mut Stat) -> i32 {
    finish((|| {
        let d = get(fd)?;
        let s = fs::raw::file_stat(d.stream.lock().handle().raw()).map_err(errno)?;
        store_stat(out, s)
    })()) as i32
}

#[repr(C)]
struct Dirent {
    kind: u8,
    name: [u8; fs::NAME_MAX + 1],
}
struct Dir {
    iter: fs::ReadDir,
    entry: Dirent,
}
#[unsafe(no_mangle)]
extern "C" fn opendir(p: *const c_char) -> *mut Dir {
    // SAFETY: the C caller supplies a NUL-terminated pathname.
    match unsafe { path(p) }.and_then(|s| fs::read_dir(s).map_err(errno)) {
        Ok(iter) => Box::into_raw(Box::new(Dir {
            iter,
            entry: Dirent {
                kind: 0,
                name: [0; fs::NAME_MAX + 1],
            },
        })),
        Err(e) => {
            finish(Err(e));
            ptr::null_mut()
        }
    }
}
#[unsafe(no_mangle)]
extern "C" fn readdir(dir: *mut Dir) -> *mut Dirent {
    // SAFETY: callers use a live DIR from opendir and serialize access to it.
    let Some(d) = (unsafe { dir.as_mut() }) else {
        finish(Err(9));
        return ptr::null_mut();
    };
    match d.iter.next() {
        Some(Ok(e)) => {
            let n = e.name.len();
            if n > fs::NAME_MAX {
                finish(Err(36));
                return ptr::null_mut();
            }
            d.entry.name[..n].copy_from_slice(e.name.as_bytes());
            d.entry.name[n] = 0;
            d.entry.kind = match e.kind {
                fs::KIND_DIR => 4,
                fs::KIND_FILE => 8,
                fs::KIND_DEVICE => 2,
                _ => 0,
            };
            &raw mut d.entry
        }
        Some(Err(e)) => {
            finish(Err(errno(e)));
            ptr::null_mut()
        }
        None => ptr::null_mut(),
    }
}
#[unsafe(no_mangle)]
extern "C" fn rewinddir(dir: *mut Dir) {
    // SAFETY: rewinddir takes a live DIR pointer exclusively for this call.
    let result = unsafe { dir.as_mut() }.ok_or(9)
        .and_then(|d| d.iter.rewind().map_err(errno));
    finish(result.map(|_|0));
}
#[unsafe(no_mangle)]
extern "C" fn closedir(dir: *mut Dir) -> i32 {
    if dir.is_null() {
        return finish(Err(9)) as i32;
    }
    // SAFETY: caller returns ownership of this live opendir allocation exactly once.
    drop(unsafe { Box::from_raw(dir) });
    0
}

#[unsafe(no_mangle)]
extern "C" fn ftruncate(fd: i32, length: i64) -> i32 {
    finish((|| {
        let d = get(fd)?;
        if !d.writable { return Err(22); }
        let length = u64::try_from(length).map_err(|_| 22)?;
        fs::raw::file_truncate(d.stream.lock().handle().raw(), length).map_err(errno)?;
        Ok(0)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn fsync(fd: i32) -> i32 {
    finish((|| {
        let file = get(fd)?;
        if file.kind != yarixos_abi::obj::FILE { return Err(22); }
        super::mapping::sync_file(&file)?;
        fs::raw::file_sync(file.raw).map_err(errno)?;
        Ok(0)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn fdatasync(fd: i32) -> i32 { fsync(fd) }

#[unsafe(no_mangle)]
extern "C" fn yarix_uid() -> u32 {
    yarixos_rt::fs::raw::identity(yarixos_abi::identity::UID, 0, 0).unwrap_or(u64::MAX) as u32
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn getpid() -> i32 { group_op(yarixos_abi::identity::PID, 0, 0) }

#[unsafe(no_mangle)]
extern "C" fn access(p: *const c_char, mode: i32) -> i32 {
    finish((|| {
        if mode & !7 != 0 { return Err(22); }
        // SAFETY: access accepts a NUL-terminated pathname.
        let name = unsafe { path(p)? };
        let s = fs::raw::stat(name).map_err(errno)?;
        if mode & 2 != 0 && s.flags & yarixos_abi::fs::FLAG_READ_ONLY != 0 {
            return Err(30);
        }
        let uid = yarix_uid();
        let shift = if uid == s.uid { 6 } else if uid == s.gid { 3 } else { 0 };
        if uid != 0 && (s.mode >> shift) & mode as u32 != mode as u32 { return Err(13); }
        if mode & 1 != 0 && s.kind != fs::KIND_DIR && s.mode & 0o111 == 0 {
            return Err(13);
        }
        Ok(0)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn pathconf(p: *const c_char, name: i32) -> i64 {
    finish((|| {
        if name != 3 { return Err(22); }
        // SAFETY: pathconf takes a NUL-terminated pathname.
        fs::raw::stat(unsafe { path(p)? }).map_err(errno)?;
        Ok(fs::NAME_MAX as i64)
    })())
}

#[unsafe(no_mangle)]
extern "C" fn umask(bits: u32) -> u32 {
    finish(fs::raw::identity(yarixos_abi::identity::MASK, u64::from(bits & 0o777), 0)
        .map(|previous| previous as i64).map_err(errno)) as u32
}

#[unsafe(no_mangle)]
extern "C" fn getppid() -> i32 { group_op(yarixos_abi::identity::PPID, 0, 0) }

fn group_op(op: u64, pid: i32, group: i32) -> i32 {
    if pid < 0 || group < 0 { return finish(Err(22)) as i32; }
    finish(fs::raw::identity(op, pid as u64, group as u64).map(|n| n as i64)
        .map_err(|e| if e == yarixos_rt::Error::NOT_FOUND { 3 }
            else if e == yarixos_rt::Error::ACCESS && (pid == 0 || pid == getpid()) { 1 }
            else { errno(e) })) as i32
}

#[unsafe(no_mangle)]
extern "C" fn getsid(pid: i32) -> i32 { group_op(yarixos_abi::identity::GETSID, pid, 0) }
#[unsafe(no_mangle)]
extern "C" fn setsid() -> i32 { group_op(yarixos_abi::identity::SETSID, 0, 0) }
#[unsafe(no_mangle)]
extern "C" fn getpgrp() -> i32 { getpgid(0) }
#[unsafe(no_mangle)]
extern "C" fn getpgid(pid: i32) -> i32 { group_op(yarixos_abi::identity::GETPGID, pid, 0) }
#[unsafe(no_mangle)]
extern "C" fn setpgid(pid: i32, group: i32) -> i32 {
    group_op(yarixos_abi::identity::SETPGID, pid, group)
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn killpg(group: i32, signal: i32) -> i32 {
    if group < 0 || !matches!(signal, 0 | 1 | 2 | 3 | 9 | 10 | 12 | 13 | 14 | 15 | 17 | 18 | 19 | 20 | 21 | 22 | 28) {
        return finish(Err(22)) as i32;
    }
    let own = getpgrp();
    if own < 0 { return -1; }
    let group = if group == 0 { own } else { group };
    let result = fs::raw::identity(yarixos_abi::identity::SIGNAL, (1 << 63) | group as u64, signal as u64);
    if group == own { return kill(getpid(), signal); }
    finish(result.map(|_| 0).map_err(|e| if e == yarixos_rt::Error::NOT_FOUND { 3 } else { errno(e) })) as i32
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn kill(pid: i32, signal: i32) -> i32 {
    if pid == i32::MIN { return finish(Err(3)) as i32; }
    if pid == 0 || pid < -1 { return killpg(-pid, signal); }
    if pid == -1 || !matches!(signal, 0 | 1 | 2 | 3 | 9 | 10 | 12 | 13 | 14 | 15 | 17 | 18 | 19 | 20 | 21 | 22 | 28) {
        return finish(Err(22)) as i32;
    }
    if pid == getpid() {
        if signal == 0 { return 0; }
        if signal == 19 {
            return group_op(yarixos_abi::identity::SIGNAL, pid, signal);
        }
        super::signals::deliver(signal);
        return 0;
    }
    finish(fs::raw::identity(yarixos_abi::identity::SIGNAL, pid as u64, signal as u64)
        .map(|_| 0)
        .map_err(|e| if e == yarixos_rt::Error::NOT_FOUND { 3 } else { errno(e) })) as i32
}

#[unsafe(no_mangle)]
extern "C" fn raise(signal: i32) -> i32 { kill(getpid(), signal) }
