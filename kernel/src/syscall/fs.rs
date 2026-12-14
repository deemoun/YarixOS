//! Filesystem syscalls (`yarixos_abi::sys::FS_FIRST..=FS_LAST`): path operations, stat/statfs,
//! truncate, sync, positional I/O, times, and the secret store (`SECRET_*`, behind a resource
//! with `rights::SECRETS`). `FS_OPEN` and the stream calls live in `handlers`.

use alloc::string::String;
use alloc::vec;
use core::mem::size_of;

use yarixos_abi::{Stat, StatFs, fs as vfs, limits, rights, sys};

use super::SysResult;
use crate::fs::{self, File, ops, secrets};
use crate::object::{Error, KResult, Resource};
use crate::proc::usercopy::{Pod, check_range, copy_from_user, copy_to_user, copy_vec_from_user, write_user};
use crate::proc;

// SAFETY: repr(C) structs of integers and byte arrays without padding (sizes asserted in
// yarixos-abi), so every byte is initialised and any bit pattern is valid.
unsafe impl Pod for Stat {}
// SAFETY: as above.
unsafe impl Pod for StatFs {}

/// Bytes moved per filesystem call by the read/write syscalls: big enough for yarix-fs to do
/// direct multi-block I/O, small enough that one call holds a volume's lock only briefly.
pub const IO_CHUNK: usize = 256 * 1024;

pub fn call(nr: u64, a: &[u64; 6]) -> SysResult {
    match nr {
        sys::FS_IDENTITY => {
            use core::sync::atomic::Ordering::*;
            use yarixos_abi::identity::*;
            let p = proc::current();
            let caller = p.uid.load(Acquire);
            match a[0] {
                UID => Ok(caller as u64),
                PID => Ok(p.pid()),
                THREAD_CPU_NS => Ok(crate::sched::current().cpu_time_ns()),
                SCHED_GET | SCHED_SET => {
                    // A complemented TID selects a sibling in this process.
                    let target = if a[2] >> 63 != 0 {
                        p.threads().into_iter().find(|t| t.tid() == !a[2] && !t.has_exited())
                            .ok_or(Error::NOT_FOUND)?
                    } else if a[2] == 0 || a[2] == p.pid() {
                        proc::current_thread().ok_or(Error::BAD_STATE)?
                    } else {
                        let peer = proc::find(a[2]).filter(|q| !q.is_terminated()).ok_or(Error::NOT_FOUND)?;
                        if p.sandbox.bits() != 0 || (caller != 0 && peer.uid.load(Acquire) != caller)
                            || peer.auth.load(Acquire) != 0 || peer.parent_pid() == 0 {
                            return Err(Error::ACCESS);
                        }
                        peer.threads().into_iter().next().ok_or(Error::NOT_FOUND)?
                    };
                    if a[0] == SCHED_GET { return Ok(target.schedule.load(Relaxed)); }
                    if !valid_schedule(a[1]) { return Err(Error::INVALID); }
                    if a[1] != 0 && (caller != 0 || p.sandbox.bits() != 0) { return Err(Error::ACCESS); }
                    Ok(target.schedule.swap(a[1], Relaxed))
                }
                THREAD_SIGNAL if matches!(a[2],0..=8 | 10..=15 | 17..=18 | 20..=31) => {
                    let target = p.threads().into_iter().find(|t| t.tid() == a[1]).ok_or(Error::NOT_FOUND)?;
                    target.send_directed(a[2])?;
                    Ok(0)
                }
                CALLER_TID => Ok(proc::current_thread().ok_or(Error::BAD_STATE)?.tid()),
                CANCEL_THREAD if (limits::USER_MIN as u64..limits::USER_END as u64).contains(&a[2]) => {
                    let target = p.threads().into_iter().find(|t| t.tid() == a[1]).ok_or(Error::NOT_FOUND)?;
                    target.cancel_to(a[2])?;
                    Ok(0)
                }
                SIGNAL_ENTRY if a[1] < limits::USER_END as u64 => {
                    p.notify_child.store(a[2] & (1 << 17) != 0, core::sync::atomic::Ordering::Release);
                    p.signal_entry.store(a[1], core::sync::atomic::Ordering::Release);
                    Ok(0)
                }
                CHILD_EVENT => Ok(p.get::<proc::Process>(a[1] as u32, rights::WAIT)?.take_event(a[2])),
                GETSID => {
                    let target = if a[1] == 0 { p.clone() } else { proc::find(a[1]).ok_or(Error::NOT_FOUND)? };
                    Ok(target.sid.load(Relaxed))
                }
                SETSID => p.new_session(),
                TTY_GROUP if p.get::<proc::Process>(a[1] as u32, rights::READ).is_ok() => {
                    let child = p.get::<proc::Process>(a[1] as u32, rights::READ)?;
                    if child.parent_pid() != p.pid() { return Err(Error::ACCESS); }
                    let linux = child.linux.as_ref().ok_or(Error::WRONG_TYPE)?;
                    let group = linux.foreground.lock().load(Acquire);
                    Ok(group)
                }
                PTY_PUBLISH | PTY_OPEN | PTY_UNLOCK => {
                    use crate::object::channel::Channel;
                    let access = rights::BASIC | rights::READ | rights::WRITE;
                    if a[0] == PTY_OPEN {
                        return p.add_handle(pts::open(a[1])?, access).map(u64::from);
                    }
                    let master = p.get::<Channel>(a[1] as u32, access)?;
                    if a[0] == PTY_UNLOCK { return pts::lock(&master, false); }
                    pts::publish(&master, &p.get::<Channel>(a[2] as u32, access)?)
                }
                TTY_SIZE..=TTY_SESSION => {
                    let ch = p.get::<crate::object::channel::Channel>(a[1] as u32, 0)?;
                    let sid = p.sid.load(Relaxed);
                    ch.tty().ok_or(Error::WRONG_TYPE)?.control(a[0], a[2], p.pid(), sid, p.group(),
                        |g| proc::all_processes().iter().any(|q| q.group() == g &&
                            q.sid.load(Relaxed) == sid && !q.is_terminated())).map_err(Error)
                }
                PPID => Ok(p.visible_parent()),
                GETPGID | SETPGID => {
                    let target = if a[1] == 0 { p.clone() } else {
                        proc::find(a[1]).ok_or(Error::NOT_FOUND)?
                    };
                    if a[0] == GETPGID { return Ok(target.group()); }
                    if target.pid() != p.pid() {
                        if target.parent_pid() != p.pid() { return Err(Error::NOT_FOUND); }
                        if target.sid.load(Relaxed) != p.sid.load(Relaxed) { return Err(Error::ACCESS); }
                        if !target.before_exec.load(core::sync::atomic::Ordering::Acquire) {
                            return Err(Error::ACCESS);
                        }
                    }
                    target.set_group(a[2])?;
                    Ok(0)
                }
                CHILD_PGID => Ok(p.get::<proc::Process>(a[1] as u32, yarixos_abi::rights::READ)?.group()),
                PROCESS_NICE | BACKGROUND => {
                    let h = u32::try_from(a[1]).map_err(|_| Error::INVALID)?;
                    p.get::<Resource>(h, rights::OPEN_PROCESS)?;
                    let target = proc::find(a[2]).ok_or(Error::NOT_FOUND)?;
                    if target.parent_pid() == 0 || target.auth.load(Acquire) != 0
                        || caller != 0 && caller != target.uid.load(Acquire)
                    {
                        return Err(Error::ACCESS);
                    }
                    if a[0] == BACKGROUND {
                        target.nice.fetch_max(10, Relaxed);
                    }
                    Ok(target.nice.load(Relaxed))
                }
                NICE if a[1] == KEEP => Ok(p.nice.load(Relaxed)),
                NICE if a[1] <= 19 => Ok(p.nice.fetch_max(a[1], Relaxed)),
                NOFILE if a[1] == KEEP => Ok(p.nofile.load(Relaxed)),
                NOFILE if a[1] >= 4 && a[1] <= p.nofile.load(Relaxed) => {
                    p.with_handles(|table| table.lower_limit(a[1] as usize));
                    Ok(p.nofile.fetch_min(a[1], Relaxed))
                }
                // Bit 63 selects group peers. libc delivers to the caller last.
                SIGNAL if a[1] >> 63 != 0 => {
                    let group = a[1] & !(1 << 63);
                    let mut result = Err(Error::NOT_FOUND);
                    for peer in proc::all_processes() {
                        if peer.pid() != p.pid() && peer.group() == group && !peer.is_terminated() {
                            let sent = proc::signal(peer.pid(), a[2]);
                            if result.is_err() { result = sent; }
                        }
                    }
                    result.map(|_| 0)
                }
                SIGNAL_QUEUE => proc::send_signal(a[1] >> 8, a[1] & 255, Some(a[2])).map(|_| 0),
                SIGNAL => proc::signal(a[1], a[2]).map(|_| 0),
                CRASH_TRACE => {
                    let data = crate::crash::trace(caller).ok_or(Error::NOT_FOUND)?;
                    if a[2] < data.len() as u64 {
                        return Err(Error::BUFFER_TOO_SMALL);
                    }
                    copy_to_user(a[1] as usize, &data)?;
                    Ok(data.len() as u64)
                }
                CORE => {
                    let data = crate::crash::core(caller).ok_or(Error::NOT_FOUND)?;
                    if a[2] < data.len() as u64 {
                        return Err(Error::BUFFER_TOO_SMALL);
                    }
                    copy_to_user(a[1] as usize, &data)?;
                    Ok(data.len() as u64)
                }
                MASK if a[1] == KEEP => Ok(p.mask.load(Acquire) as u64),
                MASK if a[1] <= 0o777 => Ok(p.mask.swap(a[1] as u32, AcqRel) as u64),
                FCHOWN => {
                    let f = file(a[1], 0)?;
                    if f.filesystem().is_some_and(|fs| fs.read_only()) { return Err(Error::READ_ONLY); }
                    let (uid, gid) = (a[2] as u32, (a[2] >> 32) as u32);
                    f.node().chown((uid != u32::MAX).then_some(uid), (gid != u32::MAX).then_some(gid))?;
                    fs::activity::note("Chown", &f.opened_path, None, None);
                    Ok(0)
                }
                CHOWN => {
                    let name = path(a[1], a[2])?;
                    let node = fs::OpenNode::new(&name)?;
                    node.chown(
                        (a[3] != KEEP).then_some(a[3] as u32),
                        (a[4] != KEEP).then_some(a[4] as u32),
                    )?;
                    fs::activity::note("Chown", &name, None, None);
                    Ok(0)
                }
                GET | REPLACE | SWITCH => {
                    let target = a[1] as u32;
                    if !crate::accounts::authorized(p.auth.load(Acquire), caller, target, a[0]) {
                        return Err(Error::ACCESS);
                    }
                    if a[0] == SWITCH {
                        if p.auth.load(Acquire) != 4 {
                            p.auth.store(0, Release);
                        }
                        p.uid.store(target, Release);
                        return Ok(0);
                    }
                    let fs = fs::secret_volume().ok_or(Error::NOT_FOUND)?;
                    if a[0] == GET {
                        copy_to_user(a[2] as usize, &fs.account(target, None)?)?;
                    } else {
                        let data = copy_vec_from_user(a[2] as usize, 96, 96)?;
                        fs.account(target, Some(&data))?;
                    }
                    Ok(0)
                }
                _ => Err(Error::INVALID),
            }
        }
        sys::FS_SNAPSHOT => {
            let request = path(a[0], a[1])?;
            let updater = proc::current().module_updater.load(core::sync::atomic::Ordering::Acquire);
            let volume = fs::secret_volume().ok_or(Error::NOT_FOUND)?;
            if let Some(s) = request.strip_prefix("gui-admin ") {
                if proc::current().auth.load(core::sync::atomic::Ordering::Acquire) != 4 {
                    return Err(Error::ACCESS);
                }
                volume.gui_admin(s)?;
                return Ok(0);
            }
            let package_snapshot = request == "auto" && proc::current().auth.load(core::sync::atomic::Ordering::Acquire)==5;
            let out = volume.snapshot(&request, updater || package_snapshot)?;
            if out.len() > a[3] as usize { return Err(Error::BUFFER_TOO_SMALL); }
            if !out.is_empty() { copy_to_user(a[2] as usize, &out)?; }
            Ok(out.len() as u64)
        }
        sys::FS_CHMOD => {
            if a[2] > 0o3777 {
                return Err(Error::INVALID);
            }
            let p = path(a[0], a[1])?;
            ops::chmod(&p, a[2] as u16)?;
            fs::activity::note("Chmod", &p, None, None);
            Ok(0)
        }
        sys::FS_MKDIR => {
            let p = path(a[0], a[1])?;
            let mode = vfs::creation_mode(a[2], 0o777);
            ops::mkdir_mode(&p, mode & !(proc::caller_mask() as u16))?;
            fs::activity::note("Mkdir", &p, None, None);
            Ok(0)
        },
        sys::FS_UNLINK => {
            let p = path(a[0], a[1])?;
            ops::unlink(&p)?;
            fs::activity::note("Unlink", &p, None, None);
            Ok(0)
        },
        sys::FS_RMDIR => {
            let p = path(a[0], a[1])?;
            ops::rmdir(&p)?;
            fs::activity::note("Rmdir", &p, None, None);
            Ok(0)
        },
        sys::FS_RENAME => {
            let from = path(a[0], a[1])?;
            let to = path(a[2], a[3])?;
            ops::rename(&from, &to)?;
            fs::activity::note("Rename", &from, None, Some(&to));
            Ok(0)
        }
        sys::FS_STAT => {
            let p = path(a[0], a[1])?;
            proc::current().sandbox.path(&p,0).map_err(Error)?;
            put_stat(a[2], a[3], &ops::stat(&p)?)
        }
        sys::FS_STATFS => {
            let p = path(a[0], a[1])?;
            put(a[2], a[3], &ops::statfs(&p)?)
        }
        sys::FS_SYNC => fs::sync_all().map(|_| 0),
        sys::FILE_CHMOD => {
            if a[1] > 0o3777 { return Err(Error::INVALID); }
            let f = file(a[0], 0)?;
            if f.filesystem().is_some_and(|fs| fs.read_only()) { return Err(Error::READ_ONLY); }
            f.node().chmod(a[1] as u16)?;
            fs::activity::note("Chmod", &f.opened_path, None, None);
            Ok(0)
        }
        sys::FILE_LOCK => {
            if !matches!(a[1], 1 | 2 | 5 | 6 | 8 | 12) { return Err(Error::INVALID); }
            let f = file(a[0], 0)?;
            super::linux::flock(f.clone(), a[1])?;
            let op = match a[1] & !4 { 8 => "Unlock", 2 => "Lock EX", _ => "Lock SH" };
            fs::activity::note(op, &f.opened_path, None, None);
            Ok(0)
        }
        sys::FILE_STAT => {
            let f = file(a[0], 0)?;
            put_stat(a[1], a[2], &f.stat()?)
        }
        sys::FILE_TRUNCATE => {
            let f = file(a[0], rights::WRITE)?;
            f.node().truncate(a[1])?;
            fs::activity::note("Truncate", &f.opened_path, Some(a[1]), None);
            Ok(0)
        }
        sys::FILE_SYNC => {
            let f = file(a[0], 0)?;
            match f.filesystem() {
                Some(fs) => fs.sync().map(|_| 0),
                None => Ok(0),
            }
        }
        sys::FILE_READ_AT => read_at(a[0], a[1], a[2], a[3]),
        sys::FILE_WRITE_AT => write_at(a[0], a[1], a[2], a[3]),
        sys::SECRET_READ => secret_read(a[0], a[1], a[2], a[3], a[4]),
        sys::SECRET_WRITE => secret_write(a[0], a[1], a[2], a[3], a[4]),
        sys::SECRET_REMOVE => {
            let (vol, name) = secret_target(a[0], a[1], a[2])?;
            secrets::remove(&*vol, &name)?;
            secrets::note("removed", &name, proc::current().pid());
            Ok(0)
        }
        sys::FILE_SET_TIMES => {
            let f = file(a[0], rights::WRITE)?;
            let now = crate::drivers::rtc::wall_ns().unwrap_or_else(crate::time::now_ns);
            let t = |v: u64| match v {
                vfs::TIME_OMIT => None,
                vfs::TIME_NOW => Some(now),
                v => Some(v),
            };
            f.node().set_times(t(a[1]), t(a[2])).map(|_| 0)
        }
        _ => Err(Error::NOSYS),
    }
}

/// Copies a path argument in (`NAME_TOO_LONG` over `PATH_MAX`, `INVALID` if not UTF-8).
pub fn path(ptr: u64, len: u64) -> KResult<String> {
    let len = len as usize;
    if len > limits::PATH_MAX {
        return Err(Error::NAME_TOO_LONG);
    }
    let v = copy_vec_from_user(ptr as usize, len, limits::PATH_MAX)?;
    String::from_utf8(v).map_err(|_| Error::INVALID)
}

fn put_stat(buf: u64, len: u64, s: &Stat) -> SysResult {
    if len == 64 {
        for (i, v) in s.legacy().iter().enumerate() {
            write_user((buf as usize).checked_add(i * 8).ok_or(Error::FAULT)?, v)?;
        }
        return Ok(64);
    }
    put(buf, len, s)
}
fn put<T: Pod>(buf: u64, len: u64, v: &T) -> SysResult {
    if (len as usize) < size_of::<T>() {
        return Err(Error::BUFFER_TOO_SMALL);
    }
    write_user(buf as usize, v)?;
    Ok(size_of::<T>() as u64)
}

fn file(h: u64, need: u32) -> KResult<alloc::sync::Arc<File>> {
    let h = u32::try_from(h).map_err(|_| Error::BAD_HANDLE)?;
    proc::current().get::<File>(h, need)
}

fn read_at(h: u64, buf: u64, len: u64, off: u64) -> SysResult {
    let (buf, len) = (buf as usize, len as usize);
    check_range(buf, len)?;
    let f = file(h, rights::READ)?;
    let mut tmp = vec![0u8; len.min(IO_CHUNK)];
    let mut done = 0;
    while done < len {
        let want = (len - done).min(tmp.len());
        let pos = off.checked_add(done as u64).ok_or(Error::OUT_OF_RANGE)?;
        let n = f.node().read_at(pos, &mut tmp[..want])?;
        if n == 0 {
            break;
        }
        copy_to_user(buf + done, &tmp[..n])?;
        done += n;
        if n < want {
            break;
        }
    }
    fs::activity::note("Read at", &f.opened_path, Some(done as u64), None);
    Ok(done as u64)
}

fn write_at(h: u64, buf: u64, len: u64, off: u64) -> SysResult {
    let (buf, len) = (buf as usize, len as usize);
    check_range(buf, len)?;
    let f = file(h, rights::WRITE)?;
    if off.checked_add(len as u64).is_none_or(|e| e > i64::MAX as u64) {
        return Err(Error::OUT_OF_RANGE);
    }
    let mut tmp = vec![0u8; len.min(IO_CHUNK)];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(tmp.len());
        copy_from_user(&mut tmp[..n], buf + done)?;
        let w = match f.node().write_at(off + done as u64, &tmp[..n]) {
            Ok(w) => w,
            Err(_) if done > 0 => break, // report the bytes written
            Err(e) => return Err(e),
        };
        f.update_views(off + done as u64, &tmp[..w]);
        done += w;
        if w < n {
            break;
        }
    }
    fs::activity::note("Write at", &f.opened_path, Some(done as u64), None);
    Ok(done as u64)
}

/// Checks the authority (a resource with `SECRETS`: handle, type, then rights), copies and
/// validates the record name, and finds the volume holding the store.
fn secret_target(
    res: u64,
    name: u64,
    len: u64,
) -> KResult<(alloc::sync::Arc<dyn fs::FileSystem>, String)> {
    let res = u32::try_from(res).map_err(|_| Error::BAD_HANDLE)?;
    proc::current().get::<Resource>(res, rights::SECRETS)?;
    let len = len as usize;
    if len == 0 || len > limits::SECRET_NAME_MAX {
        return Err(Error::INVALID);
    }
    let v = copy_vec_from_user(name as usize, len, limits::SECRET_NAME_MAX)?;
    if !vfs::valid_secret_name(&v) {
        return Err(Error::INVALID);
    }
    let name = String::from_utf8(v).map_err(|_| Error::INVALID)?;
    let vol = fs::secret_volume().ok_or(Error::NOT_FOUND)?;
    Ok((vol, name))
}

fn secret_read(res: u64, name: u64, len: u64, buf: u64, cap: u64) -> SysResult {
    let (buf, cap) = (buf as usize, cap as usize);
    let (vol, name) = secret_target(res, name, len)?;
    check_range(buf, cap)?;
    let rec = secrets::read(&*vol, &name)?;
    let data = rec.as_slice();
    if cap < data.len() {
        return Err(Error::BUFFER_TOO_SMALL);
    }
    copy_to_user(buf, data)?;
    Ok(data.len() as u64)
}

fn secret_write(res: u64, name: u64, len: u64, buf: u64, n: u64) -> SysResult {
    let (buf, n) = (buf as usize, n as usize);
    let (vol, name) = secret_target(res, name, len)?;
    if n == 0 || n > limits::SECRET_MAX {
        return Err(Error::INVALID);
    }
    check_range(buf, n)?;
    let mut data = secrets::SecretBuf::zeroed(n);
    copy_from_user(data.as_mut_slice(), buf)?;
    secrets::write(&*vol, &name, data.as_slice())?;
    secrets::note("replaced", &name, proc::current().pid());
    Ok(0)
}

/// Shared by the native SDK and LinuxRun. Only the master can unlock its slave.
pub(super) mod pts {
    use alloc::sync::{Arc, Weak};
    use crate::object::{channel::{Channel, Local}, Error, KResult};
    struct Entry {
        number: u64, uid: u32, unlocked: bool,
        master: Weak<Channel>, slave: Weak<Channel>,
    }
    static PTYS: crate::sync::SpinLock<alloc::vec::Vec<Entry>> =
        crate::sync::SpinLock::new(alloc::vec::Vec::new());

    pub fn open(number: u64) -> KResult<Arc<Channel>> {
        let uid = crate::proc::caller_uid();
        let entries = PTYS.lock();
        let entry = entries.iter().find(|e| e.number == number).ok_or(Error::NOT_FOUND)?;
        let master = entry.master.upgrade().ok_or(Error::NOT_FOUND)?;
        if !entry.unlocked || (uid != 0 && uid != entry.uid) { return Err(Error::ACCESS); }
        let slave = entry.slave.upgrade().ok_or(Error::NOT_FOUND)?;
        drop(entries);
        if let Some(Local::Pty(initial, _)) = master.local.lock().as_mut() { initial.take(); }
        Ok(slave)
    }
    pub fn lock(master: &Arc<Channel>, locked: bool) -> KResult<u64> {
        let weak = Arc::downgrade(master);
        let mut entries = PTYS.lock();
        let entry = entries.iter_mut().find(|e| e.master.ptr_eq(&weak)).ok_or(Error::NOT_FOUND)?;
        entry.unlocked = !locked;
        Ok(0)
    }
    pub fn number(master: &Arc<Channel>) -> KResult<u64> {
        let weak = Arc::downgrade(master);
        PTYS.lock().iter().find(|e| e.master.ptr_eq(&weak)).map(|e| e.number).ok_or(Error::WRONG_TYPE)
    }
    pub fn publish(master: &Arc<Channel>, slave: &Arc<Channel>) -> KResult<u64> {
        if Arc::ptr_eq(master, slave) || !master.same_pair(slave) || master.tty().is_none() {
            return Err(Error::INVALID);
        }
        let uid = crate::proc::caller_uid();
        let weak = Arc::downgrade(master);
        let mut entries = PTYS.lock();
        entries.retain(|e| e.master.strong_count() != 0 && e.slave.strong_count() != 0);
        if entries.len() >= 128 || entries.iter().any(|e| e.master.ptr_eq(&weak) || e.slave.ptr_eq(&weak)) {
            return Err(Error::BUSY);
        }
        static NEXT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);
        let number = u64::from(NEXT.fetch_add(1, core::sync::atomic::Ordering::Relaxed));
        // Transfer the initial slave reference on the first successful lookup.
        *master.local.lock() = Some(Local::Pty(Some(slave.clone()), false));
        entries.push(Entry { number, uid, unlocked: false, master: weak, slave: Arc::downgrade(slave) });
        Ok(number)
    }
}
