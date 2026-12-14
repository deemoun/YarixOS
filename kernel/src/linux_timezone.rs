//! Linux readers get an immutable snapshot of the desktop's fixed UTC offset.
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

static ZONE: AtomicU64 = AtomicU64::new(0);

pub fn offset_minutes() -> i16 {
    ZONE.load(Ordering::Acquire) as i16
}

pub fn set(minutes: i64, now_ns: u64) -> bool {
    if !(-720..=840).contains(&minutes) {
        return false;
    }
    // Keep the offset and its file modification time in the same snapshot.
    let _ = ZONE.try_update(Ordering::AcqRel, Ordering::Acquire, |old| {
        if old != 0 && old as i16 as i64 == minutes {
            return None;
        }
        let millis = (now_ns / 1_000_000).max((old >> 16) + 1);
        Some(millis << 16 | u64::from(minutes as i16 as u16))
    });
    true
}

pub struct SnapshotFile {
    data: Vec<u8>,
    mtime: u64,
}

impl SnapshotFile {
    pub fn new(data: Vec<u8>, mtime: u64) -> Self {
        Self { data, mtime }
    }

    pub fn open(path: &str) -> Option<Self> {
        if !matches!(
            path,
            "/etc/localtime"
                | "/etc/timezone"
                | "/usr/share/zoneinfo/Yarix/Local"
                | "/usr/share/zoneinfo/Etc/UTC"
        ) {
            return None;
        }
        let zone = ZONE.load(Ordering::Acquire);
        let minutes = if path.ends_with("/Etc/UTC") {
            0
        } else {
            i32::from(zone as i16)
        };
        let data = if path == "/etc/timezone" {
            if minutes == 0 {
                b"Etc/UTC\n".to_vec()
            } else {
                b"Yarix/Local\n".to_vec()
            }
        } else {
            // TZif v2 with a single fixed time type. YarixOS stores minutes east of UTC.
            let abbreviation = if minutes == 0 {
                alloc::string::String::from("UTC")
            } else {
                let m = minutes.unsigned_abs();
                alloc::format!(
                    "{}{:02}{:02}",
                    if minutes < 0 { '-' } else { '+' },
                    m / 60,
                    m % 60
                )
            };
            let mut header = [0u8; 44];
            header[..5].copy_from_slice(b"TZif2");
            header[35] = 1; // transition at the Unix epoch, same type on either side
            header[39] = 1;
            header[43] = abbreviation.len() as u8 + 1;
            let mut data = Vec::new();
            for width in [4, 8] {
                data.extend_from_slice(&header);
                data.resize(data.len() + width + 1, 0);
                data.extend_from_slice(&(minutes * 60).to_be_bytes());
                data.extend_from_slice(&[0, 0]);
                data.extend_from_slice(abbreviation.as_bytes());
                data.push(0);
            }
            // POSIX specifies hours west of UTC, the reverse of the TZif offset.
            let m = minutes.unsigned_abs();
            let footer = if minutes == 0 {
                alloc::string::String::from("UTC0")
            } else {
                alloc::format!(
                    "<{abbreviation}>{}{}:{:02}",
                    if minutes > 0 { "-" } else { "" },
                    m / 60,
                    m % 60
                )
            };
            data.extend_from_slice(b"\n");
            data.extend_from_slice(footer.as_bytes());
            data.push(b'\n');
            data
        };
        Some(Self {
            data,
            mtime: (zone >> 16) * 1_000_000,
        })
    }
    pub fn metadata(&self) -> yarixos_abi::Stat {
        yarixos_abi::Stat {
            kind: yarixos_abi::fs::KIND_FILE,
            mode: 0o444,
            flags: yarixos_abi::fs::FLAG_READ_ONLY,
            nlink: 1,
            size: self.data.len() as u64,
            mtime: self.mtime,
            ..Default::default()
        }
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> usize {
        let bytes = self.data.get(offset as usize..).unwrap_or_default();
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        n
    }
}

#[cfg(target_arch = "aarch64")]
impl crate::fs::Node for SnapshotFile {
    fn kind(&self) -> u32 {
        yarixos_abi::fs::KIND_FILE
    }
    fn size(&self) -> u64 {
        self.data.len() as u64
    }
    fn stat(&self) -> crate::object::KResult<yarixos_abi::Stat> {
        Ok(self.metadata())
    }
    fn read_at(&self, offset: u64, out: &mut [u8]) -> crate::object::KResult<usize> {
        Ok(self.read(offset, out))
    }
}
#[cfg(target_arch = "x86_64")]
impl crate::removable::Node for SnapshotFile {
    fn kind(&self) -> u32 {
        yarixos_abi::fs::KIND_FILE
    }
    fn size(&self) -> u64 {
        self.data.len() as u64
    }
    fn stat(&self) -> yarixos_abi::Stat {
        self.metadata()
    }
    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<usize, i64> {
        Ok(self.read(offset, out))
    }
    fn lookup(&self, _: &str) -> Result<alloc::sync::Arc<dyn crate::removable::Node>, i64> {
        Err(yarixos_abi::err::NOT_DIR)
    }
    fn readdir(&self, _: u64, _: &mut [yarixos_abi::DirEntry]) -> Result<(usize, u64), i64> {
        Err(yarixos_abi::err::NOT_DIR)
    }
}
