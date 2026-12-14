//! Raw system calls: one thin `unsafe`-free function per syscall (pointers are passed as
//! integers; the kernel validates them). Prefer the typed wrappers in the other modules.

use core::arch::asm;

use yarixos_abi::sys;

use crate::error::{Error, Result};

#[inline(always)]
fn raw(n: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> i64 {
    let r: i64;
    // SAFETY: `svc #0` enters the kernel, which validates every argument (bad pointers give
    // FAULT) and preserves every register but x0.
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0",
             inlateout("x0") a0 => r, in("x1") a1, in("x2") a2, in("x3") a3, in("x4") a4,
             in("x5") a5, in("x8") n, options(nostack));
    }
    #[cfg(target_arch = "x86_64")]
    // SAFETY: the x64 interrupt gate preserves all registers except the result.
    unsafe {
        asm!("int 0x80", inlateout("rax") n as i64 => r, in("rdi") a0, in("rsi") a1,
             in("rdx") a2, in("r10") a3, in("r8") a4, in("r9") a5, options(nostack));
    }
    r
}

#[inline(always)]
fn ret(r: i64) -> Result<u64> {
    if r < 0 { Err(Error(-r)) } else { Ok(r as u64) }
}

/// Raw syscall returning the unprocessed result (tests use it to pass hostile arguments).
#[inline(always)]
pub fn syscall(n: u64, a: [u64; 6]) -> i64 {
    raw(n, a[0], a[1], a[2], a[3], a[4], a[5])
}

/// Plays a short clip of interleaved stereo samples at 48 kHz, waiting for completion.
pub fn audio_play(samples: &[i16]) -> Result<()> {
    ret(raw(sys::AUDIO_PLAY, samples.as_ptr() as u64, core::mem::size_of_val(samples) as u64, 0, 0, 0, 0)).map(|_| ())
}
pub fn audio_volume() -> Result<u8> {
    ret(raw(sys::AUDIO_VOLUME, 0, 0, 0, 0, 0, 0)).map(|v| v as u8)
}
pub fn clock_set_timezone(display: u32, minutes: i32) -> Result<()> {
    ret(raw(sys::CLOCK_SET_TIMEZONE, display as u64, minutes as i64 as u64, 0, 0, 0, 0)).map(|_| ())
}

pub fn audio_set_volume(root: u32, value: u8) -> Result<()> {
    ret(raw(sys::AUDIO_SET_VOLUME, root as u64, value as u64, 0, 0, 0, 0)).map(|_| ())
}

/// Subscribe to filesystem activity with a FILE_INSPECT resource.
pub fn file_activity(resource: &crate::Handle) -> Result<crate::channel::Channel> {
    let raw = ret(raw(sys::FS_ACTIVITY, resource.raw() as u64, 0, 0, 0, 0, 0))?;
    // SAFETY: a successful FS_ACTIVITY returns a new owned channel endpoint.
    Ok(crate::channel::Channel::from_handle(unsafe { crate::Handle::from_raw(raw as u32) }))
}

pub fn nop() -> i64 {
    raw(sys::NOP, 0, 0, 0, 0, 0, 0)
}

pub fn debug_write(b: &[u8]) -> Result<u64> {
    ret(raw(
        sys::DEBUG_WRITE,
        b.as_ptr() as u64,
        b.len() as u64,
        0,
        0,
        0,
        0,
    ))
}

pub fn clock_get() -> u64 {
    raw(sys::CLOCK_GET, 0, 0, 0, 0, 0, 0) as u64
}

pub fn handle_close(h: u32) -> Result<u64> {
    ret(raw(sys::HANDLE_CLOSE, h as u64, 0, 0, 0, 0, 0))
}

pub fn handle_duplicate(h: u32, rights: u32) -> Result<u32> {
    ret(raw(
        sys::HANDLE_DUPLICATE,
        h as u64,
        rights as u64,
        0,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn object_info(h: u32, topic: u32, buf: *mut u8, len: usize) -> Result<u64> {
    ret(raw(
        sys::OBJECT_INFO,
        h as u64,
        topic as u64,
        buf as u64,
        len as u64,
        0,
        0,
    ))
}

pub fn object_wait_many(
    items: *mut yarixos_abi::WaitItem,
    count: usize,
    deadline: u64,
) -> Result<u64> {
    ret(raw(
        sys::OBJECT_WAIT_MANY,
        items as u64,
        count as u64,
        deadline,
        0,
        0,
        0,
    ))
}

pub fn process_spawn(args: &yarixos_abi::SpawnArgs) -> Result<u32> {
    process_spawn_group(args, None)
}

pub fn process_exec(args: &yarixos_abi::SpawnArgs) -> Result<u32> {
    ret(raw(sys::PROCESS_SPAWN, args as *const _ as u64, u64::MAX, 0, 0, 0, 0))
        .and_then(|_| Err(crate::Error::INVALID))
}

/// A zero second argument preserves the original ABI. Otherwise encode PGID+1.
pub fn process_spawn_group(args: &yarixos_abi::SpawnArgs, group: Option<u32>) -> Result<u32> {
    ret(raw(
        sys::PROCESS_SPAWN,
        args as *const _ as u64,
        group.map_or(0, |g| u64::from(g) + 1),
        0,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn process_exit(code: i64) -> ! {
    raw(sys::PROCESS_EXIT, code as u64, 0, 0, 0, 0, 0);
    unreachable_exit()
}

pub fn process_kill(h: u32) -> Result<u64> {
    ret(raw(sys::PROCESS_KILL, h as u64, 0, 0, 0, 0, 0))
}

pub fn process_open(resource: u32, pid: u64, rights: u32) -> Result<u32> {
    ret(raw(
        sys::PROCESS_OPEN,
        resource as u64,
        pid,
        rights as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn thread_create(entry: u64, sp: u64, arg: u64, cpu: u32) -> Result<u32> {
    ret(raw(sys::THREAD_CREATE, entry, sp, arg, cpu as u64, 0, 0)).map(|v| v as u32)
}

pub fn thread_exit(code: i64, unmap_addr: usize, unmap_len: usize) -> ! {
    raw(
        sys::THREAD_EXIT,
        code as u64,
        unmap_addr as u64,
        unmap_len as u64,
        0,
        0,
        0,
    );
    unreachable_exit()
}

pub fn thread_yield() {
    raw(sys::THREAD_YIELD, 0, 0, 0, 0, 0, 0);
}

pub fn library_vmo(image: &[u8]) -> Result<u32> {
    ret(raw(sys::VMO_CREATE, image.len() as u64, yarixos_abi::vm::LIBRARY,
            image.as_ptr() as u64, 0, 0, 0)).map(|v| v as u32)
}

pub fn shared_file_vmo(h: u32, offset: u64, length: usize) -> Result<u32> {
    ret(raw(sys::VMO_CREATE, length as u64, yarixos_abi::vm::FILE_SHARED, h as u64, offset, 0, 0))
        .map(|v| v as u32)
}

pub fn vmo_create(size: usize) -> Result<u32> {
    ret(raw(sys::VMO_CREATE, size as u64, 0, 0, 0, 0, 0)).map(|v| v as u32)
}

pub fn vm_map(vmo: u32, offset: usize, len: usize, flags: u32, addr: usize) -> Result<usize> {
    ret(raw(
        sys::VM_MAP,
        vmo as u64,
        offset as u64,
        len as u64,
        flags as u64,
        addr as u64,
        0,
    ))
    .map(|v| v as usize)
}

pub fn vm_unmap(addr: usize, len: usize) -> Result<u64> {
    ret(raw(sys::VM_UNMAP, addr as u64, len as u64, 0, 0, 0, 0))
}

pub fn vm_protect(addr: usize, len: usize, flags: u32) -> Result<u64> {
    ret(raw(
        sys::VM_PROTECT,
        addr as u64,
        len as u64,
        flags as u64,
        0,
        0,
        0,
    ))
}

pub fn channel_create() -> Result<(u32, u32)> {
    channel_create_with(0)
}

pub(crate) fn channel_create_with(flags: u64) -> Result<(u32, u32)> {
    let mut out = [0u32; 2];
    ret(raw(
        sys::CHANNEL_CREATE,
        out.as_mut_ptr() as u64,
        flags,
        0,
        0,
        0,
        0,
    ))?;
    Ok((out[0], out[1]))
}

pub fn channel_write(h: u32, bytes: &[u8], handles: &[u32]) -> Result<u64> {
    ret(raw(
        sys::CHANNEL_WRITE,
        h as u64,
        bytes.as_ptr() as u64,
        bytes.len() as u64,
        handles.as_ptr() as u64,
        handles.len() as u64,
        0,
    ))
}

pub fn channel_read(
    h: u32,
    bytes: &mut [u8],
    handles: &mut [u32],
    actual: &mut yarixos_abi::ReadResult,
) -> Result<u64> {
    ret(raw(
        sys::CHANNEL_READ,
        h as u64,
        bytes.as_mut_ptr() as u64,
        bytes.len() as u64,
        handles.as_mut_ptr() as u64,
        handles.len() as u64,
        actual as *mut _ as u64,
    ))
}

pub fn local_bind(name: &[u8]) -> Result<u32> {
    ret(raw(sys::LOCAL_BIND, name.as_ptr() as u64, name.len() as u64, 0,0,0,0)).map(|v|v as u32)
}
pub fn local_listen(h:u32) -> Result<()> {
    ret(raw(sys::LOCAL_LISTEN, h as u64, 0,0,0,0,0)).map(drop)
}
pub fn local_connect(name: &[u8]) -> Result<u32> {
    ret(raw(sys::LOCAL_CONNECT,name.as_ptr() as u64,name.len() as u64,0,0,0,0)).map(|v|v as u32)
}

pub fn service_register(name: &str) -> Result<u32> {
    service_register_with(name, 0)
}

pub fn service_register_with(name: &str, resource: u32) -> Result<u32> {
    ret(raw(
        sys::SERVICE_REGISTER,
        name.as_ptr() as u64,
        name.len() as u64,
        resource as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn service_connect(name: &str) -> Result<u32> {
    service_connect_with(name, 0)
}

pub fn service_connect_with(name: &str, resource: u32) -> Result<u32> {
    ret(raw(
        sys::SERVICE_CONNECT,
        name.as_ptr() as u64,
        name.len() as u64,
        resource as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn futex_wait(addr: *const u32, expected: u32, deadline: u64) -> Result<u64> {
    ret(raw(
        sys::FUTEX_WAIT,
        addr as u64,
        expected as u64,
        deadline,
        0,
        0,
        0,
    ))
}

pub fn futex_wake(addr: *const u32, count: u32) -> Result<u64> {
    ret(raw(sys::FUTEX_WAKE, addr as u64, count as u64, 0, 0, 0, 0))
}

pub fn timer_create() -> Result<u32> {
    ret(raw(sys::TIMER_CREATE, 0, 0, 0, 0, 0, 0)).map(|v| v as u32)
}

pub fn timer_set(h: u32, deadline: u64) -> Result<u64> {
    ret(raw(sys::TIMER_SET, h as u64, deadline, 0, 0, 0, 0))
}

pub fn fs_open(path: &str, flags: u32) -> Result<u32> {
    ret(raw(
        sys::FS_OPEN,
        path.as_ptr() as u64,
        path.len() as u64,
        flags as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn file_read(h: u32, buf: &mut [u8]) -> Result<usize> {
    ret(raw(
        sys::FILE_READ,
        h as u64,
        buf.as_mut_ptr() as u64,
        buf.len() as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as usize)
}

pub fn file_write(h: u32, buf: &[u8]) -> Result<usize> {
    ret(raw(
        sys::FILE_WRITE,
        h as u64,
        buf.as_ptr() as u64,
        buf.len() as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as usize)
}

pub fn file_seek(h: u32, offset: i64, whence: u32) -> Result<u64> {
    ret(raw(
        sys::FILE_SEEK,
        h as u64,
        offset as u64,
        whence as u64,
        0,
        0,
        0,
    ))
}

pub fn file_readdir(h: u32, out: &mut [yarixos_abi::DirEntry]) -> Result<usize> {
    ret(raw(
        sys::FILE_READDIR,
        h as u64,
        out.as_mut_ptr() as u64,
        out.len() as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as usize)
}

pub fn file_get_vmo(h: u32) -> Result<u32> {
    ret(raw(sys::FILE_GET_VMO, h as u64, 0, 0, 0, 0, 0)).map(|v| v as u32)
}

pub fn sys_info(topic: u32, buf: *mut u8, len: usize) -> Result<u64> {
    ret(raw(
        sys::SYS_INFO,
        topic as u64,
        buf as u64,
        len as u64,
        0,
        0,
        0,
    ))
}

pub fn sys_poweroff(resource: u32, mode: u32) -> Result<u64> {
    ret(raw(
        sys::SYS_POWEROFF,
        resource as u64,
        mode as u64,
        0,
        0,
        0,
        0,
    ))
}

pub fn display_info(h: u32, out: &mut yarixos_abi::DisplayInfo) -> Result<u64> {
    ret(raw(
        sys::DISPLAY_INFO,
        h as u64,
        out as *mut _ as u64,
        core::mem::size_of::<yarixos_abi::DisplayInfo>() as u64,
        0,
        0,
        0,
    ))
}

pub fn display_framebuffer(h: u32, cache: u32) -> Result<u32> {
    ret(raw(
        sys::DISPLAY_FRAMEBUFFER,
        h as u64,
        cache as u64,
        0,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn display_present(h: u32, rects: &[yarixos_abi::DisplayRect]) -> Result<u64> {
    ret(raw(
        sys::DISPLAY_PRESENT,
        h as u64,
        rects.as_ptr() as u64,
        rects.len() as u64,
        0,
        0,
        0,
    ))
}

/// `image` must hold `CURSOR_SIZE * CURSOR_SIZE` pixels (`INVALID` otherwise).
pub fn display_set_cursor(h: u32, image: &[u32], hot_x: u32, hot_y: u32) -> Result<u64> {
    let n = (yarixos_abi::display::CURSOR_SIZE * yarixos_abi::display::CURSOR_SIZE) as usize;
    if image.len() != n {
        return Err(Error::INVALID);
    }
    ret(raw(
        sys::DISPLAY_SET_CURSOR,
        h as u64,
        image.as_ptr() as u64,
        hot_x as u64,
        hot_y as u64,
        0,
        0,
    ))
}

pub fn display_move_cursor(h: u32, x: i32, y: i32) -> Result<u64> {
    ret(raw(
        sys::DISPLAY_MOVE_CURSOR,
        h as u64,
        x as u32 as u64,
        y as u32 as u64,
        0,
        0,
        0,
    ))
}

pub fn display_hide_cursor(h: u32) -> Result<u64> {
    ret(raw(sys::DISPLAY_HIDE_CURSOR, h as u64, 0, 0, 0, 0, 0))
}

pub fn display_track_cursor(h: u32, enable: bool) -> Result<bool> {
    ret(raw(
        sys::DISPLAY_TRACK_CURSOR,
        h as u64,
        enable as u64,
        0,
        0,
        0,
        0,
    ))
    .map(|v| v != 0)
}

pub fn display_set_mode(h: u32, width: u32, height: u32) -> Result<u64> {
    ret(raw(
        sys::DISPLAY_SET_MODE,
        h as u64,
        width as u64,
        height as u64,
        0,
        0,
        0,
    ))
}

pub fn input_read(h: u32, out: &mut [yarixos_abi::InputEvent]) -> Result<usize> {
    ret(raw(
        sys::INPUT_READ,
        h as u64,
        out.as_mut_ptr() as u64,
        out.len() as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as usize)
}

pub fn input_devices(h: u32, out: &mut [yarixos_abi::InputDeviceInfo]) -> Result<usize> {
    ret(raw(
        sys::INPUT_DEVICES,
        h as u64,
        out.as_mut_ptr() as u64,
        out.len() as u64,
        0,
        0,
        0,
    ))
    .map(|v| v as usize)
}

pub fn input_info(h: u32, out: &mut yarixos_abi::InputQueueInfo) -> Result<u64> {
    ret(raw(
        sys::INPUT_INFO,
        h as u64,
        out as *mut _ as u64,
        core::mem::size_of::<yarixos_abi::InputQueueInfo>() as u64,
        0,
        0,
        0,
    ))
}

// ---- network -------------------------------------------------------------------------------

pub fn socket_create(family: u16, kind: u32) -> Result<u32> {
    ret(raw(
        sys::SOCKET_CREATE,
        family as u64,
        kind as u64,
        0,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn socket_bind(h: u32, addr: &yarixos_abi::SockAddr) -> Result<u64> {
    ret(raw(
        sys::SOCKET_BIND,
        h as u64,
        addr as *const _ as u64,
        0,
        0,
        0,
        0,
    ))
}

pub fn socket_connect(h: u32, addr: &yarixos_abi::SockAddr, deadline: u64) -> Result<u64> {
    ret(raw(
        sys::SOCKET_CONNECT,
        h as u64,
        addr as *const _ as u64,
        deadline,
        0,
        0,
        0,
    ))
}

pub fn socket_listen(h: u32, backlog: u32) -> Result<u64> {
    ret(raw(
        sys::SOCKET_LISTEN,
        h as u64,
        backlog as u64,
        0,
        0,
        0,
        0,
    ))
}

pub fn socket_accept(h: u32, peer: &mut yarixos_abi::SockAddr, deadline: u64) -> Result<u32> {
    ret(raw(
        sys::SOCKET_ACCEPT,
        h as u64,
        peer as *mut _ as u64,
        deadline,
        0,
        0,
        0,
    ))
    .map(|v| v as u32)
}

pub fn socket_send(h: u32, buf: &[u8], deadline: u64) -> Result<usize> {
    ret(raw(
        sys::SOCKET_SEND,
        h as u64,
        buf.as_ptr() as u64,
        buf.len() as u64,
        0,
        deadline,
        0,
    ))
    .map(|v| v as usize)
}

pub fn socket_recv(h: u32, buf: &mut [u8], deadline: u64) -> Result<usize> {
    ret(raw(
        sys::SOCKET_RECV,
        h as u64,
        buf.as_mut_ptr() as u64,
        buf.len() as u64,
        0,
        deadline,
        0,
    ))
    .map(|v| v as usize)
}

pub fn socket_sendto(h: u32, buf: &[u8], to: &yarixos_abi::SockAddr, deadline: u64) -> Result<usize> {
    ret(raw(
        sys::SOCKET_SENDTO,
        h as u64,
        buf.as_ptr() as u64,
        buf.len() as u64,
        to as *const _ as u64,
        0,
        deadline,
    ))
    .map(|v| v as usize)
}

pub fn socket_recvfrom(
    h: u32,
    buf: &mut [u8],
    info: &mut yarixos_abi::DatagramInfo,
    deadline: u64,
) -> Result<usize> {
    ret(raw(
        sys::SOCKET_RECVFROM,
        h as u64,
        buf.as_mut_ptr() as u64,
        buf.len() as u64,
        info as *mut _ as u64,
        0,
        deadline,
    ))
    .map(|v| v as usize)
}

pub fn socket_shutdown(h: u32, how: u32) -> Result<u64> {
    ret(raw(sys::SOCKET_SHUTDOWN, h as u64, how as u64, 0, 0, 0, 0))
}

pub fn socket_info(h: u32, out: &mut yarixos_abi::SocketInfo) -> Result<u64> {
    ret(raw(
        sys::SOCKET_INFO,
        h as u64,
        out as *mut _ as u64,
        core::mem::size_of::<yarixos_abi::SocketInfo>() as u64,
        0,
        0,
        0,
    ))
}

pub fn net_info(out: &mut yarixos_abi::NetInfo) -> Result<u64> {
    net_info_watched(out, 0)
}

/// `NET_INFO` clearing net watch `watch` (0: none) first.
pub fn net_info_watched(out: &mut yarixos_abi::NetInfo, watch: u32) -> Result<u64> {
    ret(raw(
        sys::NET_INFO,
        out as *mut _ as u64,
        core::mem::size_of::<yarixos_abi::NetInfo>() as u64,
        watch as u64,
        0,
        0,
        0,
    ))
}

pub fn net_info_v2(out: &mut yarixos_abi::NetInfoV2, watch: u32) -> Result<u64> {
    ret(raw(sys::NET_INFO, out as *mut _ as u64,
        core::mem::size_of::<yarixos_abi::NetInfoV2>() as u64,watch as u64,0,0,0))
}

pub fn net_sockets(out: &mut [yarixos_abi::NetSocket]) -> Result<usize> {
    ret(raw(
        sys::NET_SOCKETS,
        out.as_mut_ptr() as u64,
        out.len() as u64,
        0,
        0,
        0,
        0,
    ))
    .map(|v| v as usize)
}

pub fn net_request_note(text: &str) {
    let _ = raw(sys::NET_REQUEST_NOTE, text.as_ptr() as u64, text.len() as u64, 0, 0, 0, 0);
}

pub fn net_request_history(out: &mut [u8]) -> Result<usize> {
    ret(raw(sys::NET_REQUEST_HISTORY, out.as_mut_ptr() as u64, out.len() as u64, 0, 0, 0, 0))
        .map(|n| n as usize)
}

pub fn net_packet_detail(resource: u32, id: u64, out: &mut [u8]) -> Result<usize> {
    ret(raw(sys::NET_PACKET_DETAIL, out.as_mut_ptr() as u64, out.len() as u64, id, resource as u64, 0, 0)).map(|n| n as usize)
}

pub fn net_packet_history(out: &mut [u8]) -> Result<usize> {
    ret(raw(sys::NET_PACKET_HISTORY, out.as_mut_ptr() as u64, out.len() as u64, 0, 0, 0, 0))
        .map(|n| n as usize)
}

pub fn hardware_watch(h:u32)->Result<u64>{ret(raw(sys::HARDWARE_WATCH,h.into(),0,0,0,0,0))}

pub fn net_watch() -> Result<u32> {
    ret(raw(sys::NET_WATCH, 0, 0, 0, 0, 0, 0)).map(|v| v as u32)
}

pub fn net_configure(resource: u32, cfg: &yarixos_abi::NetConfig) -> Result<u64> {
    ret(raw(
        sys::NET_CONFIGURE,
        resource as u64,
        cfg as *const _ as u64,
        core::mem::size_of::<yarixos_abi::NetConfig>() as u64,
        0,
        0,
        0,
    ))
}

/// Nanoseconds since the Unix epoch (UTC); `UNSUPPORTED` without an RTC.
pub fn clock_wall() -> Result<u64> {
    ret(raw(sys::CLOCK_WALL, 0, 0, 0, 0, 0, 0))
}

#[cold]
fn unreachable_exit() -> ! {
    // The kernel never returns from an exit; if it somehow did, stop here.
    // SAFETY: an undefined instruction kills the process.
    unsafe {
        #[cfg(target_arch = "aarch64")]
        asm!("udf #0", options(noreturn));
        #[cfg(target_arch = "x86_64")]
        asm!("ud2", options(noreturn));
    }
}

pub fn random(buf: &mut [u8]) -> Result<u64> {
    ret(raw(
        sys::RANDOM,
        buf.as_mut_ptr() as u64,
        buf.len() as u64,
        0,
        0,
        0,
        0,
    ))
}

pub fn secret_read(resource: u32, name: &[u8], buf: &mut [u8]) -> Result<u64> {
    ret(raw(
        sys::SECRET_READ,
        resource as u64,
        name.as_ptr() as u64,
        name.len() as u64,
        buf.as_mut_ptr() as u64,
        buf.len() as u64,
        0,
    ))
}

pub fn secret_write(resource: u32, name: &[u8], data: &[u8]) -> Result<u64> {
    ret(raw(
        sys::SECRET_WRITE,
        resource as u64,
        name.as_ptr() as u64,
        name.len() as u64,
        data.as_ptr() as u64,
        data.len() as u64,
        0,
    ))
}

pub fn secret_remove(resource: u32, name: &[u8]) -> Result<u64> {
    ret(raw(
        sys::SECRET_REMOVE,
        resource as u64,
        name.as_ptr() as u64,
        name.len() as u64,
        0,
        0,
        0,
    ))
}

pub fn http_begin(label: &str) -> u64 {
    ret(raw(sys::HTTP_INSPECT, 0, 0, 0, label.as_ptr() as u64, label.len() as u64, 0)).unwrap_or(0)
}
pub fn http_append(id: u64, response: bool, bytes: &[u8]) {
    for chunk in bytes.chunks(16384) {
        if raw(sys::HTTP_INSPECT, 1, id, response as u64, chunk.as_ptr() as u64, chunk.len() as u64, 0) <= 0 { break; }
    }
}
pub fn http_capture(resource: u32, enable: bool) -> Result<u64> {
    ret(raw(sys::HTTP_INSPECT, 2, 0, enable as u64, 0, 0, resource as u64))
}
/// Read the HTTP capture switch without fetching exchange metadata.
pub fn http_capture_active(resource: u32) -> Result<bool> {
    ret(raw(sys::HTTP_INSPECT, 6, 0, 0, 0, 0, resource as u64)).map(|on| on != 0)
}
pub fn http_view(resource: u32, id: u64, response: bool, offset: usize, buf: &mut [u8]) -> Result<usize> {
    ret(raw(sys::HTTP_INSPECT, if id == 0 { 3 } else { 4 + response as u64 }, id, offset as u64,
        buf.as_mut_ptr() as u64, buf.len() as u64, resource as u64)).map(|n| n as usize)
}

pub fn log_watch(h:u32)->Result<u64>{ret(raw(sys::LOG_WATCH,h.into(),0,0,0,0,0))}

pub fn disk_resize(resource: u32, disk: u32, slot: u32, mib: u64, token: u64) -> Result<u64> {
    ret(raw(
        sys::DISK_RESIZE,
        resource.into(),
        disk.into(),
        slot.into(),
        mib,
        token,
        0,
    ))
}
pub fn media_eject(resource:u32, fs_id:u64)->Result<()> {
    ret(raw(sys::MEDIA_EJECT,resource.into(),fs_id,0,0,0,0)).map(|_| ())
}
pub fn disk_read(resource: u32, index: u32, lba: u64, buf: &mut [u8]) -> Result<()> {
    ret(raw(sys::DISK_READ,resource.into(),index.into(),lba,buf.as_mut_ptr() as u64,buf.len() as u64,0)).map(|_| ())
}

/// Desktop sink. An empty slice drains the last queued hardware period.
pub(crate) fn audio_stream(display:u32,samples:&[i16])->Result<()> {
    #[cfg(target_arch="x86_64")]
    {
        let _=display;
        if samples.is_empty(){return Ok(())}
        audio_play(samples)
    }
    #[cfg(target_arch="aarch64")]
    ret(raw(sys::AUDIO_PLAY,samples.as_ptr() as u64,core::mem::size_of_val(samples) as u64,display as u64,0,0,0)).map(|_|())
}

/// Record 100 ms of 48 kHz stereo PCM with a MANAGE resource.
pub fn audio_capture(root: u32, pcm: &mut [u8; 19200]) -> Result<()> {
    ret(raw(sys::AUDIO_CAPTURE, root as u64, pcm.as_mut_ptr() as u64, pcm.len() as u64, 0, 0, 0)).map(|_| ())
}
