//! Immutable native leaf-process policy. No child creation or shared address spaces.
//! Explicitly delegated handles remain capabilities, including standard streams.
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use yarixos_abi::{err, fs, identity, sandbox::*, sys};

extern crate alloc;
use alloc::{boxed::Box, string::String};
use core::sync::atomic::AtomicU64;

struct Extra {
    scope: String,
    percent: u8,
    cpu: AtomicU64,
    window: AtomicU64,
    digest: Option<[u8; 32]>,
}

#[derive(Default)]
pub struct Policy {
    pub flags: AtomicU32,
    extra: Option<Box<Extra>>,
    pages: AtomicU32,
    denied: AtomicU32,
}
impl Policy {
    pub fn decode(flags: u32, args: &[u8]) -> Result<(Self, &[u8]), i64> {
        let bits = flags & !1;
        let linux = flags & 1 != 0;
        let mut policy = Self::default();
        if bits == 0 {
            return Ok((policy, args));
        }
        if !valid(bits) || (linux && (bits & EXTENDED == 0 || bits & (GUI | NETWORK | WRITE) != 0))
        {
            return Err(err::INVALID);
        }
        policy.flags.store(bits, Relaxed);
        if bits & EXTENDED == 0 {
            return Ok((policy, args));
        }
        let [percent, hash, tail @ ..] = args else {
            return Err(err::INVALID);
        };
        if !(1..=100).contains(percent) || *hash > 1 {
            return Err(err::INVALID);
        }
        let (digest, tail) = if *hash == 1 {
            let (raw, tail) = tail.split_at_checked(32).ok_or(err::INVALID)?;
            (Some(raw.try_into().unwrap()), tail)
        } else {
            (None, tail)
        };
        let len = tail.iter().position(|b| *b == 0).ok_or(err::INVALID)?;
        let path = core::str::from_utf8(&tail[..len]).map_err(|_| err::INVALID)?;
        if !path.is_empty()
            && (len > 256
                || !path.starts_with("/data/")
                || path.contains(char::is_control)
                || path[1..].split('/').any(|s| matches!(s, "" | "." | "..")))
        {
            return Err(err::INVALID);
        }
        policy.extra = Some(Box::new(Extra {
            percent: *percent,
            scope: path.into(),
            cpu: 0.into(),
            window: 0.into(),
            digest,
        }));
        Ok((policy, &tail[len + 1..]))
    }
    // Keep the desktop preload and session bus out of confined CLI launches.
    pub fn linux_env(&self) -> Option<String> {
        if self.bits() == 0 {
            return None;
        }
        let dir = if self.scope().is_empty() {
            "/"
        } else {
            self.scope()
        };
        Some(alloc::format!(
            "MALLOC_ARENA_MAX=1\0LD_LIBRARY_PATH=/linux/lib\0PATH=/linux/bin\0TERM=xterm-256color\0HOME={dir}\0YARIX_APP_DIR={dir}\0"
        ))
    }
    pub fn digest(&self) -> Option<[u8; 32]> {
        self.extra.as_ref()?.digest
    }
    pub fn scope(&self) -> &str {
        self.extra.as_ref().map_or("", |e| &e.scope)
    }
    pub fn percent(&self) -> u8 {
        self.extra.as_ref().map_or(100, |e| e.percent)
    }
    /// One shared 100 ms CPU window across all workers. Returns sleep time in ns.
    pub fn account(&self, now: u64, delta: u64) -> (bool, u64) {
        let Some(e) = &self.extra else {
            return (false, 0);
        };
        let used = e.cpu.fetch_add(delta, Relaxed).saturating_add(delta);
        if self.expired(used) {
            return (true, 0);
        }
        if e.percent == 100 {
            return (false, 0);
        }
        let epoch = (now / 100_000_000) << 32;
        let add = delta.min(u32::MAX as u64) as u32;
        let mut old = e.window.load(Relaxed);
        loop {
            let sum = if old >> 32 == epoch >> 32 {
                (old as u32).saturating_add(add)
            } else {
                add
            };
            match e
                .window
                .compare_exchange_weak(old, epoch | sum as u64, Relaxed, Relaxed)
            {
                Ok(_) => {
                    return (
                        false,
                        if sum >= e.percent as u32 * 1_000_000 {
                            100_000_000 - now % 100_000_000
                        } else {
                            0
                        },
                    );
                }
                Err(next) => old = next,
            }
        }
    }
    pub fn oversized(&self, bytes: u64) -> bool {
        self.bits() & EXTENDED != 0 && bytes > ((self.bits() >> 8) & 255) as u64 * 1048576
    }
    pub fn linux_open(&self, path: &str, flags: u64) -> Result<(), i64> {
        if self.bits() == 0 {
            return Ok(());
        }
        if flags & (3 | 64 | 512 | 1024 | 0x400000) != 0 {
            return Err(self.deny());
        }
        if path.starts_with("/linux/") && !path.split('/').any(|s| s == "..") {
            return Ok(());
        }
        self.path(path, fs::READ)
    }
    // Only shared-process clone is allowed. Never delegate fork or vfork.
    pub fn linux_clone(&self, flags: u64) -> bool {
        let shared = 0x10f00;
        let allowed = shared | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000;
        if self.bits() == 0
            || (self.bits() & THREADS != 0 && flags & shared == shared && flags & !allowed == 0)
        {
            return true;
        }
        self.deny();
        false
    }
    // Open and stat paths are checked at lookup.
    pub fn linux_call(&self, n: u64, arm: bool) -> bool {
        if self.bits() == 0 {
            return true;
        }
        let ok = if arm {
            matches!(n,17|25|29|56|57|62..=68|72|73|79|80|93|94|96|98|99|101|113..=115|123|124|132|134|135|139|160|163|168|169|172..=178|214..=216|220|222|226|233|261|278|291|293)
        } else {
            matches!(n,0..=6|7..=17|19|20|23|24|25|28|35|39|56|60|63|72|79|96..=99|102|104|107|108|131|158|186|202|204|218|228..=231|257|262|270|271|273|302|309|318|332|334)
        };
        if !ok {
            self.deny();
        }
        ok
    }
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
                    && (path == "/data" || path.starts_with("/data/"))
                    && (self.scope().is_empty()
                        || path == self.scope()
                        || path
                            .strip_prefix(self.scope())
                            .is_some_and(|s| s.starts_with('/')))))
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
                        | identity::PPID
                        | identity::MASK
                        | identity::NOFILE
                        | identity::NICE
                ) => {}
            sys::THREAD_CREATE if bits & THREADS != 0 => {}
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
