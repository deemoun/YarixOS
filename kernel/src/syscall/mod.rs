//! System call dispatch.
//!
//! `svc #0` from EL0 lands in [`dispatch`] with the caller's registers in `tf` (number in x8,
//! arguments x0..x5; the result goes to x0, negative = -errno). IRQs are enabled; handlers may
//! block. Every argument is validated: pointers through `proc::usercopy`, handles through the
//! process handle table (type + rights). Numbers live in `yarixos_abi::sys`.
//!
//! Handlers never exit the calling thread themselves: exits are requested and carried out in
//! `proc::return_to_user_hook`, so no handler frame holding references is abandoned.

mod fs;
mod gfx;
pub(crate) use gfx::release_gpu_job;
mod handlers;
mod linux;
pub mod net;

use crate::arch::TrapFrame;
use crate::object::Error;
use yarixos_abi::sys;

pub type SysResult = Result<u64, Error>;

pub fn dispatch(tf: &mut TrapFrame) {
    let (number, a) = tf.syscall();
    let process = crate::proc::current();
    if let Some(state) = &process.linux {
        if number == 435 && process.sandbox.bits() != 0 {
            // glibc retries with clone on ENOSYS.
            tf.set_result((-38i64) as u64);
            return;
        }
        if !process.sandbox.linux_call(number,true)
            || (number == 220 && !process.sandbox.linux_clone(a[0])) {
            crate::bootlog::linux_call(process.pid(), &state.image_name.lock(), number, a[0], None, -13);
            tf.set_result((-13i64) as u64);
            return;
        }
        let path = match number {
            34 | 35 | 38 | 48 | 439 | 53 | 56 | 78 | 79 | 276 | 291 => linux::path(a[0], a[1]).ok(),
            49 | 221 => linux::path(-100i64 as u64, a[0]).ok(),
            _ => None,
        };
        let result = if number == 221 {
            match linux::exec(tf, a) {
                Ok(()) => { crate::bootlog::linux_call(process.pid(), &state.image_name.lock(), number, a[0], path.as_deref(), 0); return; },
                Err(e) => linux::convert(e),
            }
        } else if number == 220 {
            linux::clone_thread(tf, a)
        } else {
            linux::call(number, a)
        };
        crate::bootlog::linux_call(process.pid(), &state.image_name.lock(), number, a[0], path.as_deref(), result);
        tf.set_result(result as u64);
        return;
    }
    let decision = process.sandbox.check(number,a[0]);
    drop(process);
    let r = match decision {
        Ok(None) if number == sys::FS_IDENTITY && a[0] == yarixos_abi::identity::SIGNAL_RETURN => {
            let thread = crate::proc::current_thread().unwrap();
            if let Some(saved) = thread.interrupted.lock().take() {
                *tf = saved.0;
                // SAFETY: only the kernel can populate this thread's interrupt record.
                unsafe { crate::arch::fpu::restore(&saved.1); }
                return;
            }
            Err(Error::INVALID)
        }
        Ok(None) if number == sys::FS_IDENTITY && a[0] == yarixos_abi::identity::FORK =>
            crate::proc::current().native_fork(*tf),
        Ok(None) if number == sys::PROCESS_SPAWN && a[1] == u64::MAX =>
            handlers::process_spawn(a[0], a[1], Some(tf)),
        Ok(None) => handlers::call(number, &a),
        Ok(Some(value)) => Ok(value),
        Err(code) => Err(Error(code)),
    };
    tf.set_result(match r {
        Ok(v) => v,
        Err(e) => (-e.0) as u64,
    });
    // Every reference the handler took is dropped: a good moment to free channel cycles
    // its closes or transfers may have left behind.
    crate::object::channel::collect_pending();
}

/// Name of a syscall number (diagnostics).
pub fn name(nr: u64) -> &'static str {
    match nr {
        sys::SANDBOX => "sandbox",
        sys::NOP => "nop",
        sys::DEBUG_WRITE => "debug_write",
        sys::CLOCK_GET => "clock_get",
        sys::HANDLE_CLOSE => "handle_close",
        sys::HANDLE_DUPLICATE => "handle_duplicate",
        sys::OBJECT_INFO => "object_info",
        sys::OBJECT_WAIT_MANY => "object_wait_many",
        sys::PROCESS_SPAWN => "process_spawn",
        sys::PROCESS_EXIT => "process_exit",
        sys::PROCESS_KILL => "process_kill",
        sys::PROCESS_OPEN => "process_open",
        sys::THREAD_CREATE => "thread_create",
        sys::THREAD_EXIT => "thread_exit",
        sys::THREAD_YIELD => "thread_yield",
        sys::VMO_CREATE => "vmo_create",
        sys::VM_MAP => "vm_map",
        sys::VM_UNMAP => "vm_unmap",
        sys::VM_PROTECT => "vm_protect",
        sys::CHANNEL_CREATE => "channel_create",
        sys::CHANNEL_WRITE => "channel_write",
        sys::CHANNEL_READ => "channel_read",
        sys::SERVICE_REGISTER => "service_register",
        sys::SERVICE_CONNECT => "service_connect",
        sys::LOCAL_BIND => "local_bind",
        sys::LOCAL_LISTEN => "local_listen",
        sys::LOCAL_CONNECT => "local_connect",
        sys::FUTEX_WAIT => "futex_wait",
        sys::FUTEX_WAKE => "futex_wake",
        sys::TIMER_CREATE => "timer_create",
        sys::TIMER_SET => "timer_set",
        sys::MEDIA_EJECT => "media_eject",
        sys::DISK_RESIZE => "disk_resize",
        sys::DISK_READ => "disk_read",
        sys::FS_ACTIVITY => "fs_activity",
        sys::FS_OPEN => "fs_open",
        sys::FILE_READ => "file_read",
        sys::FILE_WRITE => "file_write",
        sys::FILE_SEEK => "file_seek",
        sys::FILE_READDIR => "file_readdir",
        sys::FILE_GET_VMO => "file_get_vmo",
        sys::SYS_INFO => "sys_info",
        sys::SYS_POWEROFF => "sys_poweroff",
        sys::GPU_BLIT => "gpu_blit",
        sys::DISPLAY_INFO => "display_info",
        sys::DISPLAY_FRAMEBUFFER => "display_framebuffer",
        sys::DISPLAY_PRESENT => "display_present",
        sys::DISPLAY_SET_CURSOR => "display_set_cursor",
        sys::DISPLAY_MOVE_CURSOR => "display_move_cursor",
        sys::DISPLAY_HIDE_CURSOR => "display_hide_cursor",
        sys::DISPLAY_TRACK_CURSOR => "display_track_cursor",
        sys::DISPLAY_SET_MODE => "display_set_mode",
        sys::INPUT_READ => "input_read",
        sys::INPUT_DEVICES => "input_devices",
        sys::INPUT_INFO => "input_info",
        sys::CLOCK_WALL => "clock_wall",
        sys::CLOCK_TIMEZONE => "clock_timezone",
        sys::CLOCK_SET_TIMEZONE => "clock_set_timezone",
        sys::FS_CHMOD => "fs_chmod",
        sys::FS_SNAPSHOT => "fs_snapshot",
        sys::FS_IDENTITY => "fs_identity",
        sys::FS_MKDIR => "fs_mkdir",
        sys::FS_UNLINK => "fs_unlink",
        sys::FS_RMDIR => "fs_rmdir",
        sys::FS_RENAME => "fs_rename",
        sys::FS_STAT => "fs_stat",
        sys::FS_STATFS => "fs_statfs",
        sys::FS_SYNC => "fs_sync",
        sys::FILE_CHMOD => "file_chmod",
        sys::FILE_LOCK => "file_lock",
        sys::FILE_STAT => "file_stat",
        sys::FILE_TRUNCATE => "file_truncate",
        sys::FILE_SYNC => "file_sync",
        sys::FILE_READ_AT => "file_read_at",
        sys::FILE_WRITE_AT => "file_write_at",
        sys::FILE_SET_TIMES => "file_set_times",
        sys::SECRET_READ => "secret_read",
        sys::SECRET_WRITE => "secret_write",
        sys::SECRET_REMOVE => "secret_remove",
        sys::SOCKET_CREATE => "socket_create",
        sys::SOCKET_BIND => "socket_bind",
        sys::SOCKET_CONNECT => "socket_connect",
        sys::SOCKET_LISTEN => "socket_listen",
        sys::SOCKET_ACCEPT => "socket_accept",
        sys::SOCKET_SEND => "socket_send",
        sys::SOCKET_RECV => "socket_recv",
        sys::SOCKET_SENDTO => "socket_sendto",
        sys::SOCKET_RECVFROM => "socket_recvfrom",
        sys::SOCKET_SHUTDOWN => "socket_shutdown",
        sys::SOCKET_INFO => "socket_info",
        sys::NET_INFO => "net_info",
        sys::NET_CONFIGURE => "net_configure",
        sys::NET_SOCKETS => "net_sockets",
        sys::NET_WATCH => "net_watch",
        sys::NET_REQUEST_NOTE => "net_request_note",
        sys::NET_REQUEST_HISTORY => "net_request_history",
        sys::AUDIO_PLAY => "audio_play",
        sys::AUDIO_VOLUME => "audio_volume",
        sys::AUDIO_SET_VOLUME => "audio_set_volume",
        sys::RANDOM => "random",
        _ => "?",
    }
}
