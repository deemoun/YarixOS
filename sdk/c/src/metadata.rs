//! Keep the old C stat entry points for prebuilt objects.
use super::{
    Result, errno, finish, get,
    paths::{Stat, path, store_stat},
};
use alloc::format;
use core::ffi::c_char;
use yarixos_abi::Stat as Native;
use yarixos_rt::{env, fs::raw};

pub(super) const LINK: u32 = u32::MAX;

#[repr(C)]
struct Extended {
    base: Stat,
    uid: u32,
    gid: u32,
    ctime: i64,
    atime: i64,
    blocks: i64,
    blksize: i64,
    times: [[i64; 2]; 4],
}
fn extended(out: *mut Extended, st: Native) -> Result<i64> {
    store_stat(out.cast(), st)?;
    // SAFETY: store_stat checked the pointer and initialized the prefix. The v2
    // entry points require a writable Extended object, including these fields.
    unsafe {
        (*out).uid = st.uid;
        (*out).gid = st.gid;
        (*out).ctime = (st.mtime.max(st.crtime) / 1_000_000_000) as i64;
        (*out).atime = (st.mtime / 1_000_000_000) as i64;
        (*out).blocks = st.alloc_bytes.div_ceil(512) as i64;
        (*out).blksize = 4096;
        (*out).times = [st.mtime, st.mtime.max(st.crtime), st.mtime, st.crtime]
            .map(|t| [(t / 1_000_000_000) as i64, (t % 1_000_000_000) as i64]);
    }
    Ok(0)
}
fn lookup(p: *const c_char, follow: bool) -> Result<Native> {
    // SAFETY: the C stat functions take a NUL-terminated pathname.
    let name = env::absolute(unsafe { path(p)? });
    if !follow && name.starts_with("/data/") {
        match raw::storage_response(&format!("storage linkstat {name}"), 64) {
            Ok(bytes) if bytes.len() == 64 => {
                let mut values = [0u64; 8];
                for (v, chunk) in values.iter_mut().zip(bytes.chunks_exact(8)) {
                    *v = u64::from_le_bytes(chunk.try_into().map_err(|_| 5)?);
                }
                let [ino, size, mode, nlink, uid, gid, crtime, mtime] = values;
                return Ok(Native {
                    ino,
                    size,
                    mode: mode as u32,
                    nlink: nlink as u32,
                    uid: uid as u32,
                    gid: gid as u32,
                    crtime,
                    mtime,
                    kind: LINK,
                    fs_id: raw::stat("/data").map_err(errno)?.fs_id,
                    ..Native::default()
                });
            }
            Ok(_) => return Err(5),
            Err(yarixos_rt::Error::INVALID) => (),
            Err(e) => return Err(errno(e)),
        }
    }
    raw::stat(&name).map_err(errno)
}
#[unsafe(no_mangle)]
extern "C" fn lstat(p: *const c_char, out: *mut Stat) -> i32 {
    finish(lookup(p, false).and_then(|s| store_stat(out, s))) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_lstat_v2(p: *const c_char, out: *mut Extended) -> i32 {
    finish(lookup(p, false).and_then(|s| extended(out, s))) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_stat_v2(p: *const c_char, out: *mut Extended) -> i32 {
    finish(lookup(p, true).and_then(|s| extended(out, s))) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_fstat_v2(fd: i32, out: *mut Extended) -> i32 {
    finish(
        get(fd)
            .and_then(|d| raw::file_stat(d.raw).map_err(errno))
            .and_then(|s| extended(out, s)),
    ) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_chmod(p: *const c_char, mode: u32) -> i32 {
    // SAFETY: chmod takes a live NUL-terminated path.
    finish(
        unsafe { path(p) }
            .and_then(|name| raw::chmod(name, mode & 0o7777).map_err(errno))
            .map(|_| 0),
    ) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_fchmod(fd: i32, mode: u32) -> i32 {
    finish(
        get(fd)
            .and_then(|d| raw::file_chmod(d.raw, mode & 0o7777).map_err(errno))
            .map(|_| 0),
    ) as i32
}
#[unsafe(no_mangle)]
extern "C" fn flock(fd: i32, op: i32) -> i32 {
    finish(
        get(fd)
            .and_then(|d| raw::file_lock(d.raw, op as u32).map_err(errno))
            .map(|_| 0),
    ) as i32
}
fn create(a: *const c_char, b: *const c_char, soft: bool) -> Result<i64> {
    // SAFETY: both C link entry points take two NUL-terminated strings.
    let (src, dst) = unsafe { (path(a)?, path(b)?) };
    let dst = env::absolute(dst);
    let src = if soft {
        alloc::borrow::Cow::Borrowed(src)
    } else {
        env::absolute(src)
    };
    if src.contains('\t') {
        return Err(22);
    }
    if !dst.starts_with("/data/") || (!soft && !src.starts_with("/data/")) {
        return Err(18);
    }
    let op = if soft { "symlink" } else { "link" };
    raw::storage_response(&format!("storage {op} {src}\t{dst}"), 8).map_err(errno)?;
    Ok(0)
}
#[unsafe(no_mangle)]
extern "C" fn yarix_link(a: *const c_char, b: *const c_char) -> i32 {
    finish(create(a, b, false)) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_symlink(a: *const c_char, b: *const c_char) -> i32 {
    finish(create(a, b, true)) as i32
}
#[unsafe(no_mangle)]
extern "C" fn readlink(p: *const c_char, out: *mut u8, len: usize) -> i64 {
    finish((|| {
        if len == 0 {
            return Err(22);
        }
        if out.is_null() {
            return Err(14);
        }
        // SAFETY: readlink takes a live NUL-terminated path.
        let name = env::absolute(unsafe { path(p)? });
        let data =
            raw::storage_response(&format!("storage readlink {name}"), 4097).map_err(errno)?;
        let n = data.strip_suffix(b"\n").ok_or(5)?.len().min(len);
        // SAFETY: the caller supplies len writable bytes. The source is a private vector.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), out, n) };
        Ok(n as i64)
    })())
}

#[unsafe(no_mangle)]
extern "C" fn futimens(fd: i32, times: *const [i64; 2]) -> i32 {
    use yarixos_abi::fs::{TIME_NOW, TIME_OMIT};
    finish((|| {
        let d = get(fd)?;
        let modified = if times.is_null() {
            TIME_NOW
        } else {
            // SAFETY: a non-null argument contains two readable timespec records.
            let [[_, access], [seconds, ns]] = unsafe { *times.cast::<[[i64; 2]; 2]>() };
            if !matches!(access, 0..=999_999_999 | 1073741822 | 1073741823) {
                return Err(22);
            }
            match ns {
                1073741823 => TIME_NOW,
                1073741822 => TIME_OMIT,
                0..=999_999_999 if seconds >= 0 => (seconds as u64)
                    .checked_mul(1_000_000_000)
                    .and_then(|n| n.checked_add(ns as u64))
                    .filter(|n| *n < TIME_NOW.min(TIME_OMIT))
                    .ok_or(75)?,
                _ => return Err(22),
            }
        };
        raw::file_set_times(d.raw, TIME_OMIT, modified).map_err(errno)?;
        Ok(0)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn fchown(fd: i32, uid: u32, gid: u32) -> i32 {
    let ids = u64::from(uid) | (u64::from(gid) << 32);
    finish(get(fd).and_then(|d| raw::identity(yarixos_abi::identity::FCHOWN, d.raw as u64, ids)
        .map_err(errno)).map(|_| 0)) as i32
}

#[unsafe(no_mangle)]
extern "C" fn chown(p: *const c_char, uid: u32, gid: u32) -> i32 {
    // SAFETY: chown accepts a live NUL-terminated pathname.
    let result = unsafe { path(p) }.and_then(|name| {
        raw::chown(
            name,
            (uid != u32::MAX).then_some(uid),
            (gid != u32::MAX).then_some(gid),
        )
        .map_err(errno)
    });
    finish(result.map(|_| 0)) as i32
}
