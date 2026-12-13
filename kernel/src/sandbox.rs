//! Immutable native leaf-process policy. No child creation or shared address spaces.
//! Explicitly delegated handles remain capabilities, including standard streams.
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use yarixos_abi::{err, fs, identity, sandbox::*, sys};

#[derive(Default)]
pub struct Policy {
    pub flags: AtomicU32,
    pages: AtomicU32,
    denied: AtomicU32,
}
impl Policy {
    pub fn bits(&self) -> u32 {
        self.flags.load(Relaxed)
    }
    pub fn expired(&self, ns: u64) -> bool {
        let seconds = self.bits() >> 16;
        seconds != 0 && ns >= seconds as u64 * 1_000_000_000
    }
    pub fn usage(&self) -> (u32, u64, u32) {
        (
            self.bits(),
            self.pages.load(Relaxed) as u64 * 4096,
            self.denied.load(Relaxed),
        )
    }
    fn deny(&self) -> i64 {
        self.denied.fetch_add(1, Relaxed);
        err::ACCESS
    }
    pub fn path(&self, path: &str, mode: u32) -> Result<(), i64> {
        let bits = self.bits();
        if bits == 0 {
            return Ok(());
        }
        let write = mode & !(fs::READ | fs::DIRECTORY) != 0;
        if !path.contains('\0')
            && !path.split('/').any(|p| p == ".." || p == ".")
            && ((!write && path.starts_with("/fonts/"))
                || (bits & DATA != 0
                    && (!write || bits & WRITE != 0)
                    && (path == "/data" || path.starts_with("/data/"))))
        {
            Ok(())
        } else {
            Err(self.deny())
        }
    }
    pub fn service(&self, name: &[u8]) -> Result<(), i64> {
        if self.bits() == 0 || name == b"compositor" {
            Ok(())
        } else {
            Err(self.deny())
        }
    }
    /// Returns a diagnostic result or passes execution to the native handler.
    pub fn check(&self, n: u64, a: u64) -> Result<Option<u64>, i64> {
        let bits = self.bits();
        if n == sys::SANDBOX {
            return Ok(Some(match a {
                0 => bits as u64,
                1 => self.pages.load(Relaxed) as u64 * 4096,
                2 => self.denied.load(Relaxed) as u64,
                3 => core::mem::size_of::<Self>() as u64,
                _ => return Err(err::INVALID),
            }));
        }
        if bits == 0 {
            return Ok(None);
        }
        match n {
            sys::NOP
            | sys::CLOCK_GET
            | sys::CLOCK_WALL
            | sys::CLOCK_TIMEZONE
            | sys::RANDOM
            | sys::PROCESS_EXIT
            | sys::THREAD_EXIT
            | sys::THREAD_YIELD
            | sys::THREAD_LOCAL_PTR
            | sys::HANDLE_CLOSE
            | sys::HANDLE_DUPLICATE
            | sys::OBJECT_INFO
            | sys::OBJECT_WAIT_MANY
            | sys::VM_MAP
            | sys::VM_UNMAP
            | sys::VM_PROTECT
            | sys::FUTEX_WAIT
            | sys::FUTEX_WAKE
            | sys::TIMER_CREATE
            | sys::TIMER_SET
            | sys::FS_OPEN
            | sys::FS_STAT
            | sys::FILE_GET_VMO
            | sys::FILE_READ
            | sys::FILE_READ_AT
            | sys::FILE_SEEK
            | sys::FILE_STAT
            | sys::FILE_READDIR
            | sys::FILE_WRITE
            | sys::FILE_WRITE_AT
            | sys::FILE_SYNC
            | sys::CHANNEL_READ
            | sys::CHANNEL_WRITE => {}
            sys::FS_IDENTITY
                if matches!(
                    a,
                    identity::UID
                        | identity::PID
                        | identity::MASK
                        | identity::NOFILE
                        | identity::NICE
                ) => {}
            sys::SERVICE_CONNECT | sys::CHANNEL_CREATE if bits & GUI != 0 => {}
            sys::SOCKET_CREATE..=sys::SOCKET_INFO if bits & NETWORK != 0 => {}
            sys::VMO_CREATE => {
                // Lifetime allocation budget. Charge before allocation, never refund on close.
                let pages = a.div_ceil(4096);
                let limit = ((bits >> 8) & 255) * 256;
                if pages > limit as u64
                    || self
                        .pages
                        .try_update(Relaxed, Relaxed, |used| {
                            used.checked_add(pages as u32).filter(|&p| p <= limit)
                        })
                        .is_err()
                {
                    self.deny();
                    return Err(err::NO_MEMORY);
                }
            }
            _ => return Err(self.deny()),
        }
        Ok(None)
    }
}
