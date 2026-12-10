//! Read-only ISO 9660 primary-volume filesystem.
use crate::{Error, Result, SectorReader};
use alloc::sync::Arc;
/// An ISO 9660 primary-volume directory or file.
pub struct Entry {
    disk: Arc<dyn SectorReader>,
    sector: u64,
    len: u64,
    dir: bool,
}
impl Entry {
    fn record(disk: &Arc<dyn SectorReader>, r: &[u8]) -> Option<Self> {
        if r.len() < 34 || r[26] != 0 || r[27] != 0 || r[25] & 0x80 != 0 {
            return None;
        }
        let sector = u32::from_le_bytes(r[2..6].try_into().ok()?) as u64 + r[1] as u64;
        let len = u32::from_le_bytes(r[10..14].try_into().ok()?) as u64;
        (sector + len.div_ceil(2048) <= disk.sector_count()).then(|| Self {
            disk: disk.clone(),
            sector,
            len,
            dir: r[25] & 2 != 0,
        })
    }
    /// Locate a primary volume descriptor and open its root.
    pub fn probe(disk: Arc<dyn SectorReader>) -> Option<Self> {
        let mut b = [0; 2048];
        if disk.sector_size() != 2048 {
            return None;
        }
        for s in 16..48 {
            disk.read_sector(s, &mut b).ok()?;
            if &b[1..6] != b"CD001" || b[6] != 1 || b[0] == 255 {
                return None;
            }
            if b[0] == 1 && b[128..130] == [0, 8] {
                let n = Self::record(&disk, &b[156..190])?;
                return n.dir.then_some(n);
            }
        }
        None
    }
    /// Visit directory entries until the callback returns false.
    pub fn children(&self, mut emit: impl FnMut(&str, Self) -> bool) -> Result<()> {
        if !self.dir {
            return Err(Error::NotDir);
        }
        if self.len > 16 << 20 {
            return Err(Error::Io);
        }
        let mut buf = [0; 2048];
        for i in 0..self.len.div_ceil(2048) {
            self.disk.read_sector(self.sector + i, &mut buf)?;
            let mut at = 0;
            let limit = (self.len - i * 2048).min(2048) as usize;
            while at < limit && buf[at] != 0 {
                let end = at + buf[at] as usize;
                if end > limit || end - at < 34 {
                    return Err(Error::Io);
                }
                let r = &buf[at..end];
                at = end;
                let name = r.get(33..33 + r[32] as usize).ok_or(Error::Io)?;
                if name == [0] || name == [1] {
                    continue;
                }
                let Some(n) = Self::record(&self.disk, r) else {
                    continue;
                };
                let Ok(name) = core::str::from_utf8(name) else {
                    continue;
                };
                let name = name.split(';').next().unwrap_or("").trim_end_matches('.');
                if name.is_empty() || name.contains('/') || name.chars().any(char::is_control) {
                    continue;
                }
                if !emit(name, n) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}
impl Entry {
    /// Whether this entry is a directory.
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    /// File length in bytes.
    pub fn size(&self) -> u64 {
        self.len
    }
    /// Resolve a child name.
    pub fn lookup(&self, name: &str) -> Result<Self> {
        let mut hit = None;
        self.children(|s, n| {
            if s.eq_ignore_ascii_case(name) {
                hit = Some(n);
                false
            } else {
                true
            }
        })?;
        hit.ok_or(Error::NotFound)
    }
    /// Read a bounded portion of the file.
    pub fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<usize> {
        if self.dir {
            return Err(Error::IsDir);
        }
        let n = out.len().min(self.len.saturating_sub(offset) as usize);
        let mut done = 0;
        let mut b = [0; 2048];
        while done < n {
            let pos = offset + done as u64;
            self.disk.read_sector(self.sector + pos / 2048, &mut b)?;
            let start = pos as usize % 2048;
            let k = (n - done).min(2048 - start);
            out[done..done + k].copy_from_slice(&b[start..start + k]);
            done += k
        }
        Ok(n)
    }
}
