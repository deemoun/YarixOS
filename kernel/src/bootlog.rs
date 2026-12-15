//! Bounded boot diagnostics. Never capture shell input or arbitrary callers' output.
#[path = "linux_log.rs"]
mod linux_log;
pub use linux_log::linux_call;
const CAP: usize = yarixos_abi::info::LOG_CAPACITY;
struct Ring {
    bytes: [u8; CAP],
    next: usize,
    end: u64,
    len: usize,
}
const EMPTY: Ring = Ring {
    bytes: [0; CAP],
    next: 0,
    end: 0,
    len: 0,
};

#[cfg(target_arch = "aarch64")]
fn access<T>(f: impl FnOnce(&mut Ring) -> T) -> T {
    static LOG: crate::sync::SpinLock<Ring> = crate::sync::SpinLock::new(EMPTY);
    f(&mut LOG.lock())
}
#[cfg(target_arch = "x86_64")]
fn access<T>(f: impl FnOnce(&mut Ring) -> T) -> T {
    struct Local(core::cell::UnsafeCell<Ring>);
    // SAFETY: the native bootstrap starts a single CPU and access masks interrupts.
    unsafe impl Sync for Local {}
    static LOG: Local = Local(core::cell::UnsafeCell::new(EMPTY));
    let flags: usize;
    // SAFETY: privileged kernel execution. Restore the caller's IF after bounded ring access.
    unsafe {
        core::arch::asm!("pushfq","pop {}","cli",out(reg) flags);
        let result = f(&mut *LOG.0.get());
        if flags & 512 != 0 {
            core::arch::asm!("sti", options(nostack));
        }
        result
    }
}

#[cfg(target_arch = "aarch64")]
static PENDING: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(target_arch = "aarch64")]
pub fn wake_readers() {
    if PENDING.swap(false, core::sync::atomic::Ordering::AcqRel) {
        crate::drivers::inventory::log_changed()
    }
}
pub fn record(parts: &[&[u8]]) {
    access(|r| {
        #[cfg(target_arch = "x86_64")]
        let mut millis = crate::tasks::uptime_ms();
        #[cfg(target_arch = "aarch64")]
        let mut millis = crate::time::now_ns() / 1_000_000;
        // Keep early boot and interrupt diagnostics allocation-free.
        let mut stamp = *b"[+00000000000000000000ms] ";
        let mut start = 22;
        loop {
            start -= 1;
            stamp[start] = b'0' + (millis % 10) as u8;
            millis /= 10;
            if millis == 0 { break }
        }
        stamp[start - 2..start].copy_from_slice(b"[+");
        let prefix = &stamp[start - 2..];
        for data in parts.iter().flat_map(|part| part.split_inclusive(|b| *b == b'\n')) {
            let new_line = r.len == 0 || r.bytes[(r.next + CAP - 1) % CAP] == b'\n';
            if new_line && !data.is_empty() {
                for &byte in prefix {
                    r.bytes[r.next] = byte;
                    r.next = (r.next + 1) % CAP;
                }
                r.end += prefix.len() as u64;
                r.len = (r.len + prefix.len()).min(CAP);
            }
            let tail = &data[data.len().saturating_sub(CAP)..];
            let first = tail.len().min(CAP - r.next);
            r.bytes[r.next..r.next + first].copy_from_slice(&tail[..first]);
            r.bytes[..tail.len() - first].copy_from_slice(&tail[first..]);
            r.end = r.end.wrapping_add(data.len() as u64);
            r.next = (r.next + tail.len()) % CAP;
            r.len = (r.len + tail.len()).min(CAP);
        }
    });
    #[cfg(target_arch = "aarch64")]
    PENDING.store(true, core::sync::atomic::Ordering::Release);
}
// Only the system runner can emit these single-line records. The PID comes
// from the kernel, never from a guest image or a user-supplied process name.
pub fn w16_event(pid: u64, data: &[u8]) {
    let Some(body) = data.strip_prefix(b"w16run image=").and_then(|b| b.strip_suffix(b"\n")) else { return };
    if body.len() > 512 || body.iter().any(|&c| c.is_ascii_control() && c != b'\t') {
        return;
    }
    let prefix = alloc::format!("w16run pid={pid} image=");
    record(&[prefix.as_bytes(), body, b"\n"]);
}

pub fn append(data: &[u8]) {
    record(&[data]);
    #[cfg(target_arch = "aarch64")]
    wake_readers();
}
#[cfg(target_arch = "x86_64")]
pub fn end() -> u64 {
    access(|r| r.end)
}
pub fn stream(limit: usize) -> alloc::vec::Vec<u8> {
    snapshot_inner(true, limit)
}
pub fn snapshot() -> alloc::vec::Vec<u8> {
    snapshot_inner(false, CAP)
}
fn snapshot_inner(header: bool, limit: usize) -> alloc::vec::Vec<u8> {
    let mut out = alloc::vec::Vec::with_capacity(CAP + 8);
    access(|r| {
        if header {
            out.extend_from_slice(&r.end.to_le_bytes())
        }
        let len = r.len.min(limit);
        let start = (CAP + r.next - len) % CAP;
        let first = len.min(CAP - start);
        out.extend_from_slice(&r.bytes[start..start + first]);
        out.extend_from_slice(&r.bytes[..len - first]);
    });
    out
}

static DEVICES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
#[cfg(target_arch = "x86_64")]
pub fn generation(log: bool) -> u64 {
    if log {
        end()
    } else {
        DEVICES.load(core::sync::atomic::Ordering::Relaxed)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceState {
    Attached,
    Ready,
    NoMedia,
    MediaChanged,
    #[cfg(target_arch="x86_64")]
    Updated,
    Removed,
    Failed,
}
impl DeviceState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Attached => "Attached",
            Self::Ready => "Ready",
            Self::NoMedia => "No media",
            #[cfg(target_arch="x86_64")]
            Self::Updated => "Updated",
            Self::MediaChanged => "Media changed",
            Self::Removed => "Removed",
            Self::Failed => "Failed",
        }
    }
}
pub fn device(state: DeviceState, name: &str) {
    record(&[
        b"[",
        state.label().as_bytes(),
        b"] ",
        name.as_bytes(),
        b"\n",
    ]);
    #[cfg(target_arch = "aarch64")]
    wake_readers();
    DEVICES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    #[cfg(target_arch = "aarch64")]
    crate::drivers::inventory::changed();
}
