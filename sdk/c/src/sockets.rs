//! Guest-local abstract stream sockets. Endpoints use native channel handles.
use super::*;
use core::sync::atomic::Ordering::Relaxed;
use yarixos_rt::channel::Channel;

const NEW: u8 = 1;
const BOUND: u8 = 2;
const LISTENING: u8 = 3;
const CONNECTED: u8 = 4;

fn install(file: Fd, flags: i32) -> Result<i64> {
    let mut table = TABLE.lock();
    let i = vacant(&*table)?;
    file.status.fetch_or(flags & 2048, Relaxed);
    table[i] = Some(Slot {
        file,
        cloexec: flags & 0x80000 != 0,
    });
    Ok(i as i64)
}
#[unsafe(no_mangle)]
extern "C" fn socket(domain: i32, kind: i32, protocol: i32) -> i32 {
    finish((|| {
        if domain != 1 || kind & !(2048 | 0x80000) != 1 || protocol != 0 {
            return Err(95);
        }
        let (end, _) = Channel::create().map_err(errno)?;
        let file = description(end.into_handle(), false, false)?;
        file.local.store(NEW, Relaxed);
        install(file, kind)
    })()) as i32
}
fn attach(fd: i32, ptr: *const u8, len: u32, bind: bool) -> i32 {
    finish((|| {
        if ptr.is_null() || !(4..=110).contains(&len) {
            return Err(22);
        }
        // SAFETY: bind and connect receive an address containing len readable bytes.
        let bytes = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
        if bytes[..3] != [1, 0, 0] {
            return Err(95);
        }
        let mut table = TABLE.lock();
        let original = table
            .get(fd as usize)
            .and_then(Option::as_ref)
            .ok_or(9)?
            .file
            .clone();
        if original.local.load(Relaxed) != NEW {
            return Err(22);
        }
        let raw = if bind {
            sys::local_bind(&bytes[3..])
        } else {
            sys::local_connect(&bytes[3..])
        }
        .map_err(|e| if e == Error::NOT_FOUND { 111 } else { errno(e) })?;
        // SAFETY: both syscalls transfer a fresh, owned channel handle.
        let next = description(unsafe { Handle::from_raw(raw) }, true, !bind)?;
        next.local
            .store(if bind { BOUND } else { CONNECTED }, Relaxed);
        next.status
            .fetch_or(original.status.load(Relaxed) & 2048, Relaxed);
        for slot in table.iter_mut().flatten() {
            if Arc::ptr_eq(&slot.file, &original) {
                slot.file = next.clone();
            }
        }
        Ok(0)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn bind(fd: i32, addr: *const u8, len: u32) -> i32 {
    attach(fd, addr, len, true)
}
#[unsafe(no_mangle)]
extern "C" fn connect(fd: i32, addr: *const u8, len: u32) -> i32 {
    attach(fd, addr, len, false)
}
#[unsafe(no_mangle)]
extern "C" fn listen(fd: i32, _backlog: i32) -> i32 {
    finish((|| {
        let listener = get(fd)?;
        if !matches!(listener.local.load(Relaxed), BOUND | LISTENING) {
            return Err(22);
        }
        sys::local_listen(listener.raw).map_err(errno)?;
        listener.local.store(LISTENING, Relaxed);
        Ok(0)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn accept4(fd: i32, addr: *mut u8, len: *mut u32, flags: i32) -> i32 {
    finish((|| {
        if flags & !(2048 | 0x80000) != 0 || (!addr.is_null() && len.is_null()) {
            return Err(22);
        }
        let listener = get(fd)?;
        if listener.local.load(Relaxed) != LISTENING {
            return Err(22);
        }
        let channel = Channel::from_handle(
            listener
                .stream
                .lock()
                .handle()
                .duplicate(yarixos_abi::rights::SAME)
                .map_err(errno)?,
        );
        let (mut bytes, mut handles) = (Vec::new(), Vec::new());
        if listener.status.load(Relaxed) & 2048 != 0 {
            channel.read(&mut bytes, &mut handles)
        } else {
            channel.recv(&mut bytes, &mut handles, None)
        }
        .map_err(errno)?;
        if !bytes.is_empty() || handles.len() != 1 {
            return Err(5);
        }
        let file = description(handles.remove(0), true, true)?;
        if file.kind != obj::CHANNEL {
            return Err(5);
        }
        file.local.store(CONNECTED, Relaxed);
        if !addr.is_null() {
            // SAFETY: accept supplies a writable length and a buffer of that capacity.
            unsafe {
                core::ptr::copy_nonoverlapping([1u8, 0].as_ptr(), addr, (*len).min(2) as usize);
                *len = 2;
            }
        }
        install(file, flags)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn accept(fd: i32, addr: *mut u8, len: *mut u32) -> i32 {
    accept4(fd, addr, len, 0)
}
