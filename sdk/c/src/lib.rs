//! C entry point and process-local file descriptors for static YarixOS executables.
#![cfg_attr(target_os = "none", no_std)]
#![cfg(target_os = "none")]
extern crate alloc;
mod audio;
#[cfg(feature = "window")]
mod window;
mod children;
mod dynamic;
mod clocks;
mod mapping;
mod signals;
mod threads;
mod posix_threads;
#[cfg(feature = "dosbox")]
#[path = "../../../ports/dosbox-pure/window.rs"]
mod dos_window;
#[cfg(any(feature="port-math", all(feature = "dosbox", target_arch = "x86_64")))]
mod dos_math;
mod entropy;
mod allocation;
mod paths;
mod metadata;
mod terminal;
mod sockets;
use alloc::{ffi::CString, sync::Arc, vec::Vec};
use core::ffi::c_char;
use yarixos_abi::{fs, limits, obj};
use yarixos_rt::{Error, env, handle::Handle, io::Stream, process, sync::Mutex, sys};

const MAX_FDS: usize = 128;
struct Description {
    pty: Option<alloc::boxed::Box<terminal::Pty>>,
    local: core::sync::atomic::AtomicU8,
    status: core::sync::atomic::AtomicI32,
    stream: Mutex<Stream>,
    raw: u32,
    kind: u32,
    readable: bool,
    writable: bool,
}
type Fd = Arc<Description>;
#[derive(Clone)]
struct Slot {
    file: Fd,
    cloexec: bool,
}
impl Slot {
    fn new(file: Fd) -> Self {
        Self {
            file,
            cloexec: false,
        }
    }
}
static TABLE: Mutex<[Option<Slot>; MAX_FDS]> = Mutex::new([const { None }; MAX_FDS]);
type Result<T> = core::result::Result<T, i32>;

fn errno(e: Error) -> i32 {
    match e {
        Error::NOT_FOUND => 2,
        Error::CANCELED => 4,
        Error::TOO_BIG => 7,
        Error::BAD_ELF => 8,
        Error::BAD_HANDLE => 9,
        Error::SHOULD_WAIT => 11,
        Error::NO_MEMORY => 12,
        Error::ACCESS => 13,
        Error::FAULT => 14,
        Error::BUSY => 16,
        Error::ALREADY_EXISTS => 17,
        Error::ADDR_IN_USE => 98,
        Error::CROSS_DEVICE => 18,
        Error::NOT_EMPTY => 39,
        Error::NOT_DIR => 20,
        Error::IS_DIR => 21,
        Error::UNSUPPORTED => 95,
        Error::INVALID => 22,
        Error::LIMIT => 24,
        Error::NO_SPACE => 28,
        Error::READ_ONLY => 30,
        Error::PEER_CLOSED => 32,
        Error::NAME_TOO_LONG => 36,
        Error::OUT_OF_RANGE => 75,
        _ => 5,
    }
}
#[unsafe(no_mangle)]
extern "C" fn __yarix_errno() -> *mut i32 {
    #[cfg(target_arch="x86_64")]
    let ptr=yarixos_rt::sys::syscall(yarixos_abi::sys::THREAD_LOCAL_PTR,[0;6]) as *mut i32;
    #[cfg(target_arch="aarch64")]
    let ptr;
    // SAFETY: the runtime installs one live errno cell per thread before entry.
    #[cfg(target_arch="aarch64")]
    unsafe {
        core::arch::asm!("mrs {}, tpidr_el0",out(reg) ptr,options(nostack,nomem));
    }
    ptr
}
fn finish(r: Result<i64>) -> i64 {
    match r {
        Ok(n) => n,
        Err(e) => {
            // SAFETY: the runtime owns this thread's errno cell throughout this call.
            unsafe {
                __yarix_errno().write(e);
            }
            -1
        }
    }
}
fn description(h: Handle, readable: bool, writable: bool) -> Result<Fd> {
    let kind = h.info().map_err(errno)?.obj_type;
    Ok(Arc::new(Description {
        pty: None,
        local: core::sync::atomic::AtomicU8::new(0),
        status: core::sync::atomic::AtomicI32::new(match (readable, writable) { (true,true) => 2, (false,true) => 1, _ => 0 }),
        raw: h.raw(),
        stream: Mutex::new(Stream::new(h).map_err(errno)?),
        kind,
        readable,
        writable,
    }))
}
unsafe extern "C" {
    fn fflush(stream: *mut core::ffi::c_void) -> i32;
    fn main(argc: i32, argv: *mut *mut c_char) -> i32;
}
#[unsafe(no_mangle)]
fn __vibe_main() -> i32 {
    let mut table = TABLE.lock();
    for i in 0..2 {
        if process::startup_handle_type(i) == Some(obj::VMO) { continue; }
        if let Some(h) = process::take_startup_handle(i) {
            table[i] = description(h, i == 0, i == 1).ok().map(Slot::new);
        }
    }
    table[2] = match process::take_stderr() {
        Some(h) => description(h, false, true).ok().map(Slot::new),
        None => table[1].clone(),
    };
    drop(table);
    children::restore();
    terminal::init();
    let _environment = children::init_environ();
    let mut args: Vec<_> = process::args()
        .map(|s| CString::new(s).unwrap().into_bytes_with_nul())
        .collect();
    let mut argv: Vec<_> = args.iter_mut().map(|s| s.as_mut_ptr().cast()).collect();
    argv.push(core::ptr::null_mut());
    // SAFETY: writable argument strings and the null-terminated vector live through main.
    unsafe {
        let code = main(args.len() as i32, argv.as_mut_ptr());
        mapping::flush_all();
        fflush(core::ptr::null_mut());
        code
    }
}
fn get(fd: i32) -> Result<Fd> {
    TABLE
        .lock()
        .get(fd as usize)
        .and_then(Option::as_ref)
        .map(|slot| slot.file.clone())
        .ok_or(9)
}
fn vacant(table: &[Option<Slot>]) -> Result<usize> {
    table.iter().position(Option::is_none).ok_or(24)
}
fn open_file(path: &str, flags: i32) -> Result<Slot> {
    open_mode(path, flags, 0o666)
}
fn open_mode(path: &str, flags: i32, mode: u32) -> Result<Slot> {
    if flags & !(3 | 64 | 128 | 512 | 1024 | 2048 | 0x10000 | 0x80000 | 0x10000000) != 0 || flags & 3 == 3 {
        return Err(22);
    }
    let read = flags & 3 != 1;
    let write = flags & 3 != 0;
    let mut native = 0;
    if read {
        native |= fs::READ;
    }
    if write {
        native |= fs::WRITE;
    }
    for (bit, flag) in [
        (64, fs::CREATE),
        (0x10000000, fs::PRIVATE_CREATE),
        (128, fs::EXCL),
        (512, fs::TRUNC),
        (1024, fs::APPEND),
        (0x10000, fs::DIRECTORY),
    ] {
        if flags & bit != 0 {
            native |= flag;
        }
    }
    if path == "/dev/zero" {
        if flags & 0x10000 != 0 { return Err(20); }
        if flags & 192 == 192 { return Err(17); }
        // A VMO handle preserves the descriptor identity across dup and fork.
        let h = yarixos_rt::vmo::Vmo::create(4096).map_err(errno)?.into_handle();
        return Ok(Slot { file: description(h, read, write)?, cloexec: flags & 0x80000 != 0 });
    }
    let raw = yarixos_rt::fs::raw::open_mode(path, native, mode).map_err(errno)?;
    // SAFETY: FS_OPEN transferred this fresh handle to the caller.
    let file = description(unsafe { Handle::from_raw(raw) }, read, write)?;
    file.status.store(flags & (3 | 1024 | 2048), core::sync::atomic::Ordering::Relaxed);
    Ok(Slot {
        file,
        cloexec: flags & 0x80000 != 0,
    })
}
#[unsafe(no_mangle)]
extern "C" fn yarix_local_connect(name: *const u8, len: usize) -> i32 {
    finish((|| {
        if name.is_null() || !(1..=107).contains(&len) { return Err(22); }
        // SAFETY: the C caller supplies len readable bytes.
        let name = unsafe { core::slice::from_raw_parts(name,len) };
        let stream = yarixos_rt::channel::Channel::connect_local(name).map_err(errno)?;
        let file = description(stream.into_handle(),true,true)?;
        let mut table=TABLE.lock();
        let fd=vacant(&table[..])?;
        table[fd]=Some(Slot {file,cloexec:true});
        Ok(fd as i64)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn yarix_open(path: *const c_char, flags: i32) -> i32 {
    yarix_open_mode(path, flags, 0o666)
}
#[unsafe(no_mangle)]
extern "C" fn yarix_open_mode(path: *const c_char, flags: i32, mode: u32) -> i32 {
    finish((|| {
        // SAFETY: the C caller supplies a NUL-terminated pathname.
        let path = unsafe { paths::path(path)? };
        let mut table = TABLE.lock();
        let slot = vacant(&*table)?;
        table[slot] = Some(if matches!(path, "/dev/tty" | "/dev/ptmx") || path.starts_with("/dev/pts/") {
            terminal::device(path, flags, &table[..])?
        } else { open_mode(path, flags & !256, mode)? });
        Ok(slot as i64)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn close(fd: i32) -> i32 {
    finish((|| {
        TABLE
            .lock()
            .get_mut(fd as usize)
            .and_then(Option::take)
            .ok_or(9)?;
        Ok(0)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn dup(fd: i32) -> i32 {
    finish((|| {
        let mut t = TABLE.lock();
        let src = t.get(fd as usize).and_then(Clone::clone).ok_or(9)?;
        let slot = vacant(&*t)?;
        t[slot] = Some(Slot::new(src.file));
        Ok(slot as i64)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn dup2(fd: i32, target: i32) -> i32 {
    finish((|| {
        let mut t = TABLE.lock();
        let src = t.get(fd as usize).and_then(Clone::clone).ok_or(9)?;
        if fd == target {
            return Ok(fd as i64);
        }
        *t.get_mut(target as usize).ok_or(9)? = Some(Slot::new(src.file));
        Ok(target as i64)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn read(fd: i32, buf: *mut u8, count: usize) -> isize {
    finish((|| {
        let d = get(fd)?;
        if !d.readable {
            return Err(9);
        }
        if count == 0 {
            return Ok(0);
        }
        if buf.is_null() {
            return Err(14);
        }
        if count > isize::MAX as usize {
            return Err(22);
        }
        if d.kind == obj::VMO {
            // SAFETY: read requires a writable buffer of count bytes.
            unsafe { core::ptr::write_bytes(buf, 0, count) };
            return Ok(count as i64);
        }
        // C permits an uninitialized output array. Only the bytes actually read
        // may be copied back; do not materialize it as an initialized Rust slice.
        let mut scratch = [0u8; 4096];
        let max = count.min(scratch.len());
        mapping::sync_file(&d)?;
        let n = if d.kind == obj::CHANNEL && d.pty.is_none() {
            signals::restartable(|| terminal::read(&d, &mut scratch[..max]))?
        } else {
            terminal::read(&d, &mut scratch[..max])?
        };
        // SAFETY: the C caller supplies count writable bytes independent of scratch.
        unsafe { core::ptr::copy_nonoverlapping(scratch.as_ptr(), buf, n) };
        Ok(n as i64)
    })()) as isize
}
#[unsafe(no_mangle)]
extern "C" fn write(fd: i32, buf: *const u8, count: usize) -> isize {
    let result = (|| {
        let d = get(fd)?;
        if !d.writable {
            return Err(9);
        }
        if count == 0 {
            return Ok(0);
        }
        if buf.is_null() {
            return Err(14);
        }
        if count > isize::MAX as usize {
            return Err(22);
        }
        if d.kind == obj::VMO { return Ok(count as i64); }
        // SAFETY: the C caller supplies a readable region of count bytes.
        let input = unsafe { core::slice::from_raw_parts(buf, count) };
        if let Some(result) = terminal::master_write(&d, input)? { return Ok(result as i64); }
        let mut stream = d.stream.lock();
        if d.kind == obj::CHANNEL {
            let n = count.min(limits::MSG_BYTES_MAX);
            if d.status.load(core::sync::atomic::Ordering::Relaxed) & 2048 != 0 {
                sys::channel_write(d.raw, &input[..n], &[]).map_err(errno)?;
            } else {
                signals::restartable(|| stream.write(&input[..n]).map_err(errno))?;
            }
            Ok(n as i64)
        } else {
            mapping::sync_file(&d)?;
            let raw = stream.handle().raw();
            let mut n = sys::file_write(raw, input).map_err(errno)?;
            // Native PC writes can stop at a page boundary. Continue only
            // after progress on a regular file, preserving a short count
            // when the following chunk cannot be written.
            if d.kind == obj::FILE && n != 0 && n < count
                && yarixos_rt::fs::raw::file_stat(raw).is_ok_and(|s| s.kind == fs::KIND_FILE)
            {
                while n < count {
                    match sys::file_write(raw, &input[n..]) {
                        Ok(0) | Err(_) => break,
                        Ok(bytes) => n += bytes,
                    }
                }
            }
            mapping::sync_file(&d)?;
            Ok(n as i64)
        }
    })();
    // A handler can itself write, so release the stream lock first.
    if result == Err(32) { signals::deliver(13); }
    finish(result) as isize
}
#[unsafe(no_mangle)]
extern "C" fn lseek(fd: i32, off: i64, whence: i32) -> i64 {
    finish((|| {
        let d = get(fd)?;
        if d.kind != obj::FILE {
            return Err(29);
        }
        let whence = match whence {
            0 => fs::SEEK_SET,
            1 => fs::SEEK_CUR,
            2 => fs::SEEK_END,
            3 => fs::SEEK_DATA,
            4 => fs::SEEK_HOLE,
            _ => return Err(22),
        };
        let pos = sys::file_seek(d.stream.lock().handle().raw(), off, whence)
            .map_err(|e| if whence >= fs::SEEK_DATA && e == Error::NOT_FOUND { 6 } else { errno(e) })?;
        i64::try_from(pos).map_err(|_| 75)
    })())
}

#[unsafe(no_mangle)]
extern "C" fn yarix_exit(code:i32)->! { mapping::flush_all(); process::exit(code as i64) }

#[unsafe(no_mangle)]
pub unsafe extern "C" fn yarix_debug_write(bytes: *const u8, len: usize) {
    if bytes.is_null() || len == 0 || len > yarixos_abi::limits::DEBUG_WRITE_MAX {
        return;
    }
    // SAFETY: the C caller provides a readable buffer of the specified length.
    let _ = sys::debug_write(unsafe { core::slice::from_raw_parts(bytes, len) });
}

#[unsafe(no_mangle)]
extern "C" fn yarix_local_send_file(socket: i32, byte: u8, file: i32) -> i32 {
    finish((|| {
        let sock = get(socket)?;
        let file = get(file)?;
        if sock.kind != obj::CHANNEL || file.kind != obj::FILE { return Err(95) }
        let copy = file.stream.lock().handle().duplicate(yarixos_abi::rights::SAME).map_err(errno)?;
        sys::channel_write(sock.raw, &[byte], &[copy.raw()]).map_err(errno)?;
        // The kernel consumed the duplicate. The sender keeps the original.
        let _ = copy.into_raw();
        Ok(1)
    })()) as i32
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_local_receive(socket: i32, bytes: *mut u8, capacity: usize, out: *mut i32) -> i32 {
    finish((|| {
        let sock = get(socket)?;
        if sock.kind != obj::CHANNEL || bytes.is_null() || out.is_null() { return Err(22) }
        let mut buf = [0;4096];
        let mut handles = Vec::new();
        let n = sock.stream.lock().try_read_handles(&mut buf[..capacity.min(4096)], &mut handles).map_err(errno)?;
        let mut fd = -1;
        if let Some(handle) = handles.pop() {
            let info = handle.info().map_err(errno)?;
            if !handles.is_empty() || info.obj_type != obj::FILE { return Err(95) }
            let file = description(handle, info.rights & yarixos_abi::rights::READ != 0, info.rights & yarixos_abi::rights::WRITE != 0)?;
            let mut table = TABLE.lock();
            let slot = vacant(&table[..])?;
            table[slot] = Some(Slot{file,cloexec:true});
            fd = slot as i32;
        }
        // SAFETY: the caller provides capacity writable bytes and a separate fd output.
        unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr(),bytes,n); *out = fd; }
        Ok(n as i64)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn yarix_file_path(fd: i32, buffer: *mut u8, capacity: usize) -> i32 {
    finish((|| {
        let file = get(fd)?;
        if !file.readable { return Err(13) }
        sys::object_info(file.raw, yarixos_abi::info::FILE_PATH, buffer, capacity).map(|v|v as i64).map_err(errno)
    })()) as i32
}
