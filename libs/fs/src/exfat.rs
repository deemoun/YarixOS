//! Read-only exFAT on 512-byte sectors. Supports FAT chains and contiguous streams.
use crate::{Error, Result, SectorReader};
use alloc::{string::String, sync::Arc};
fn long(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn wide(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

struct Volume {
    disk: Arc<dyn SectorReader>,
    fat: u64,
    heap: u64,
    count: u32,
    spc: u64,
}
impl Volume {
    fn valid(&self, c: u32) -> bool {
        c >= 2 && c - 2 < self.count
    }
    fn next(&self, c: u32, contiguous: bool) -> Result<Option<u32>> {
        let n = if contiguous {
            c.checked_add(1).ok_or(Error::Corrupt)?
        } else {
            let mut sec = [0; 512];
            self.disk
                .read_sector(self.fat + u64::from(c) / 128, &mut sec)?;
            long(&sec, (c % 128) as usize * 4)
        };
        if n == u32::MAX {
            return Ok(None);
        }
        if !self.valid(n) {
            return Err(Error::Corrupt);
        }
        Ok(Some(n))
    }
}
/// File or directory from an exFAT stream entry.
pub struct Entry {
    vol: Arc<Volume>,
    start: u32,
    size: u64,
    valid: u64,
    contiguous: bool,
    dir: bool,
    root: bool,
}
impl Entry {
    /// Probe a bounded exFAT volume.
    pub fn probe(disk: Arc<dyn SectorReader>, base: u64, len: u64) -> Option<Self> {
        if disk.sector_size() != 512 || len < 24 || base.checked_add(len)? > disk.sector_count() {
            return None;
        }
        let mut b = [0; 512];
        disk.read_sector(base, &mut b).ok()?;
        if &b[3..11] != b"EXFAT   "
            || b[510..] != [85, 170]
            || b[108] != 9
            || b[109] > 16
            || b[105] != 1
            || !(1..=2).contains(&b[110])
        {
            return None;
        }
        let volume = wide(&b, 72);
        let fats = u64::from(b[110]);
        let active = u64::from(b[106] & 1);
        let fat = u64::from(long(&b, 80));
        let fat_len = u64::from(long(&b, 84));
        let heap = u64::from(long(&b, 88));
        let count = long(&b, 92);
        let start = long(&b, 96);
        let spc = 1u64 << b[109];
        if volume > len
            || fat < 24
            || active >= fats
            || count == 0
            || count > 0xfffffff5
            || fat_len * 128 < u64::from(count) + 2
            || heap < fat + fat_len * fats
            || heap + u64::from(count) * spc > volume
        {
            return None;
        }
        let vol = Arc::new(Volume {
            disk,
            fat: base + fat + active * fat_len,
            heap: base + heap,
            count,
            spc,
        });
        if !vol.valid(start) {
            return None;
        }
        Some(Self {
            vol,
            start,
            size: 0,
            valid: 0,
            contiguous: false,
            dir: true,
            root: true,
        })
    }
    /// Logical stream size.
    pub fn size(&self) -> u64 {
        self.size
    }
    /// Whether this entry contains directory records.
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    // Walk once per request. Brent's cycle check uses constant memory.
    fn sectors(&self, skip: u64, mut visit: impl FnMut(&[u8; 512]) -> Result<bool>) -> Result<()> {
        let mut cluster = self.start;
        let mut checkpoint = cluster;
        let mut period = 1u64;
        let mut distance = 0;
        let end = if self.root {
            u64::from(self.vol.count) * self.vol.spc
        } else {
            self.size.div_ceil(512)
        };
        let mut pos = 0;
        let mut buf = [0; 512];
        while pos < end {
            if !self.vol.valid(cluster) {
                return Err(Error::Corrupt);
            }
            let base = self.vol.heap + u64::from(cluster - 2) * self.vol.spc;
            let n = self.vol.spc.min(end - pos);
            for i in skip.saturating_sub(pos).min(n)..n {
                self.vol.disk.read_sector(base + i, &mut buf)?;
                if !visit(&buf)? {
                    return Ok(());
                }
            }
            pos += n;
            if pos == end {
                return Ok(());
            }
            let Some(next) = self.vol.next(cluster, self.contiguous)? else {
                return if self.root {
                    Ok(())
                } else {
                    Err(Error::Corrupt)
                };
            };
            cluster = next;
            distance += 1;
            if cluster == checkpoint {
                return Err(Error::Corrupt);
            }
            if distance == period {
                checkpoint = cluster;
                period *= 2;
                distance = 0
            }
        }
        Ok(())
    }
    /// Read the initialized portion and zero-fill uninitialized stream bytes.
    pub fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<usize> {
        if self.dir {
            return Err(Error::IsDir);
        }
        let len = self.size.saturating_sub(offset).min(out.len() as u64) as usize;
        let valid = self.valid.saturating_sub(offset).min(len as u64) as usize;
        if valid != 0 {
            let mut inside = (offset % 512) as usize;
            let mut done = 0;
            self.sectors(offset / 512, |b| {
                let n = (512 - inside).min(valid - done);
                out[done..done + n].copy_from_slice(&b[inside..inside + n]);
                inside = 0;
                done += n;
                Ok(done < valid)
            })?;
            if done != valid {
                return Err(Error::Corrupt);
            }
        }
        out[valid..len].fill(0);
        Ok(len)
    }
    /// Enumerate live file sets, validating the entry-set checksum before use.
    pub fn children(&self, mut visit: impl FnMut(&str, Self) -> bool) -> Result<()> {
        if !self.dir {
            return Err(Error::NotDir);
        }
        let mut remaining = 0;
        let mut checksum = 0u16;
        let mut expected = 0;
        let mut stream = [0; 32];
        let mut names = [0u16; 255];
        let mut written = 0;
        let mut dir = false;
        let mut need_stream = false;
        self.sectors(0, |sector| {
            for r in sector.chunks_exact(32) {
                if remaining == 0 {
                    if r[0] == 0 {
                        return Ok(false);
                    }
                    if r[0] != 0x85 {
                        continue;
                    }
                    remaining = r[1];
                    if remaining < 2 {
                        return Err(Error::Corrupt);
                    }
                    expected = u16::from_le_bytes([r[2], r[3]]);
                    checksum = 0;
                    for (i, &b) in r.iter().enumerate() {
                        if i != 2 && i != 3 {
                            checksum = checksum.rotate_right(1).wrapping_add(b.into())
                        }
                    }
                    dir = r[4] & 16 != 0;
                    need_stream = true;
                    written = 0;
                    continue;
                }
                for &b in r {
                    checksum = checksum.rotate_right(1).wrapping_add(b.into())
                }
                if need_stream {
                    if r[0] != 0xc0 || r[3] == 0 {
                        return Err(Error::Corrupt);
                    }
                    stream.copy_from_slice(r);
                    need_stream = false;
                } else if written < usize::from(stream[3]) {
                    if r[0] != 0xc1 {
                        return Err(Error::Corrupt);
                    }
                    for c in r[2..]
                        .chunks_exact(2)
                        .take(usize::from(stream[3]) - written)
                    {
                        names[written] = u16::from_le_bytes([c[0], c[1]]);
                        written += 1;
                    }
                } else if r[0] & 0xe0 != 0xe0 {
                    return Err(Error::Corrupt);
                }
                remaining -= 1;
                if remaining == 0 {
                    if checksum != expected || written != usize::from(stream[3]) {
                        return Err(Error::Corrupt);
                    }
                    let name = String::from_utf16(&names[..written]).map_err(|_| Error::Corrupt)?;
                    if name.contains(['/', '\0']) || name == "." || name == ".." {
                        return Err(Error::Corrupt);
                    }
                    let size = wide(&stream, 24);
                    let valid = wide(&stream, 8);
                    let start = long(&stream, 20);
                    if valid > size
                        || size > u64::from(self.vol.count) * self.vol.spc * 512
                        || (size > 0 && !self.vol.valid(start))
                        || (dir && valid != size)
                    {
                        return Err(Error::Corrupt);
                    }
                    let entry = Self {
                        vol: self.vol.clone(),
                        start,
                        size,
                        valid,
                        contiguous: stream[1] & 2 != 0,
                        dir,
                        root: false,
                    };
                    if !visit(&name, entry) {
                        return Ok(false);
                    }
                }
            }
            Ok(true)
        })?;
        if remaining != 0 {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
    /// Find a displayed name, also accepting ASCII case variants.
    pub fn lookup(&self, name: &str) -> Result<Self> {
        let mut result = None;
        self.children(|n, e| {
            if n.eq_ignore_ascii_case(name) {
                result = Some(e);
                false
            } else {
                true
            }
        })?;
        result.ok_or(Error::NotFound)
    }
}
/// Discover a raw, MBR or GPT exFAT volume.
pub fn discover(disk: Arc<dyn SectorReader>, sector: &[u8; 512]) -> Option<Entry> {
    crate::partitions::discover(disk, sector, 7, Entry::probe)
}
