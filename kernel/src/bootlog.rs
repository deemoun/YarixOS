//! Bounded boot diagnostics. Never capture shell input or arbitrary callers' output.
const CAP: usize = 8192;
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
        for data in parts {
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
pub fn append(data: &[u8]) {
    record(&[data]);
    #[cfg(target_arch = "aarch64")]
    wake_readers();
}
#[cfg(target_arch = "x86_64")]
pub fn end() -> u64 {
    access(|r| r.end)
}
pub fn stream() -> alloc::vec::Vec<u8> {
    snapshot_inner(true)
}
pub fn snapshot() -> alloc::vec::Vec<u8> {
    snapshot_inner(false)
}
fn snapshot_inner(header: bool) -> alloc::vec::Vec<u8> {
    let mut out = alloc::vec::Vec::with_capacity(CAP + 8);
    access(|r| {
        if header {
            out.extend_from_slice(&r.end.to_le_bytes())
        }
        let start = (CAP + r.next - r.len) % CAP;
        let first = r.len.min(CAP - start);
        out.extend_from_slice(&r.bytes[start..start + first]);
        out.extend_from_slice(&r.bytes[..r.len - first]);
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
    Removed,
    Failed,
}
impl DeviceState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Attached => "Attached",
            Self::Ready => "Ready",
            Self::NoMedia => "No media",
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
