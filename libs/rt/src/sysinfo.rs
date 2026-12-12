//! System information: memory, CPUs, uptime, processes and threads (for a system monitor),
//! plus timers and power off.

use alloc::vec::Vec;
use core::mem::{MaybeUninit, size_of};

use yarixos_abi::{ProcInfo, SysInfo, ThreadInfo, info};

use crate::error::Result;
use crate::handle::{AsHandle, Handle};
use crate::sys;
use crate::time::Instant;

pub fn system() -> Result<SysInfo> {
    let mut v = MaybeUninit::<SysInfo>::uninit();
    sys::sys_info(
        info::SYSTEM,
        v.as_mut_ptr() as *mut u8,
        size_of::<SysInfo>(),
    )?;
    // SAFETY: the kernel filled the whole struct (plain integers).
    Ok(unsafe { v.assume_init() })
}

fn list<T: Copy>(topic: u32, empty: T) -> Result<Vec<T>> {
    let mut cap = 32;
    loop {
        let mut v = alloc::vec![empty; cap];
        let total = sys::sys_info(topic, v.as_mut_ptr() as *mut u8, cap * size_of::<T>())? as usize;
        if total <= cap {
            v.truncate(total);
            return Ok(v);
        }
        cap = total + 8;
    }
}

/// Registered hardware at the time of the call; no device handles or raw MMIO access.
pub fn hardware_nodes()->Result<Vec<yarixos_abi::hardware::Node>> {list(info::HARDWARE_NODES,yarixos_abi::hardware::Node::EMPTY)}

pub fn hardware() -> Result<Vec<yarixos_abi::hardware::Device>> {
    list(info::HARDWARE, yarixos_abi::hardware::Device::EMPTY)
}

pub fn processes() -> Result<Vec<ProcInfo>> {
    list(
        info::PROCESSES,
        ProcInfo {
            pid: 0,
            parent: 0,
            name: [0; 32],
            state: 0,
            threads: 0,
            exit_code: 0,
            cpu_ns: 0,
            mem_bytes: 0,
            handles: 0,
            _reserved: 0,
            start_ns: 0,
            private_bytes: 0,
            shared_bytes: 0,
            pss_bytes: 0,
        },
    )
}

pub fn threads() -> Result<Vec<ThreadInfo>> {
    list(
        info::THREADS,
        ThreadInfo {
            tid: 0,
            pid: 0,
            name: [0; 32],
            state: 0,
            cpu: 0,
            cpu_ns: 0,
            exit_code: 0,
        },
    )
}

/// The kernel command line (`-append` in QEMU), e.g. `"kbd=fr theme=dark"`.
pub fn cmdline() -> Result<alloc::string::String> {
    let mut v = alloc::vec![0u8; 256];
    loop {
        let total = sys::sys_info(info::CMDLINE, v.as_mut_ptr(), v.len())? as usize;
        if total <= v.len() {
            v.truncate(total);
            return Ok(alloc::string::String::from_utf8_lossy(&v).into_owned());
        }
        v.resize(total, 0);
    }
}

/// A NUL-padded name field as a string.
pub fn name_str(name: &[u8]) -> &str {
    let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    core::str::from_utf8(&name[..n]).unwrap_or("?")
}

/// Powers the machine off (needs the root resource handle init received). `reboot`: reset.
pub fn poweroff(resource: &Handle, reboot: bool) -> Result<()> {
    sys::sys_poweroff(resource.raw(), reboot as u32).map(|_| ())
}

/// A one-shot timer object: wait for `yarixos_abi::signals::SIGNALED`.
#[derive(Debug)]
pub struct Timer(Handle);

impl Timer {
    pub fn create() -> Result<Timer> {
        // SAFETY: fresh handle owned by us.
        sys::timer_create().map(|h| Timer(unsafe { Handle::from_raw(h) }))
    }

    /// Arms the timer (clears `SIGNALED`); `None` disarms.
    pub fn set(&self, deadline: Option<Instant>) -> Result<()> {
        let d = deadline.map_or(yarixos_abi::DEADLINE_INFINITE, |d| d.as_nanos());
        sys::timer_set(self.0.raw(), d).map(|_| ())
    }
}

impl AsHandle for Timer {
    fn as_handle(&self) -> &Handle {
        &self.0
    }
}

/// Per-client hardware change signal. Acknowledge before taking a fresh snapshot.
pub struct HardwareWatch(Handle);
impl HardwareWatch {
    pub fn new()->Result<Self>{
        let raw=sys::hardware_watch(0)? as u32;
        // SAFETY: successful creation transfers a fresh watch handle.
        Ok(Self(unsafe{Handle::from_raw(raw)}))
    }
    pub fn acknowledge(&self)->Result<()> {sys::hardware_watch(self.0.raw()).map(drop)}
}
impl AsHandle for HardwareWatch {fn as_handle(&self)->&Handle{&self.0}}

/// Per-client system event signal. Acknowledge before taking a fresh snapshot.
pub struct LogWatch(Handle);
impl LogWatch {
    pub fn new()->Result<Self>{
        let raw=sys::log_watch(0)? as u32;
        // SAFETY: successful creation transfers a fresh watch handle.
        Ok(Self(unsafe{Handle::from_raw(raw)}))
    }
    pub fn acknowledge(&self)->Result<()> {sys::log_watch(self.0.raw()).map(drop)}
}
impl AsHandle for LogWatch {fn as_handle(&self)->&Handle{&self.0}}

pub fn event_log()->Result<(u64,Vec<u8>)>{
    let mut b=alloc::vec![0;info::LOG_CAPACITY + 8];let n=sys::sys_info(info::LOG_STREAM,b.as_mut_ptr(),b.len())? as usize;
    if !(8..=b.len()).contains(&n){return Err(crate::Error::BAD_STATE)}b.truncate(n);
    let end=u64::from_le_bytes(b[..8].try_into().unwrap());b.drain(..8);Ok((end,b))
}
