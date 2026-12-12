//! Read-only FAT16/32 on a whole device or an MBR primary partition.
use crate::{Error, Result};
use alloc::{format, sync::Arc};

use crate::SectorReader;
use alloc::{collections::BTreeSet, string::String, vec::Vec};
fn u16at(s: &[u8], i: usize) -> u64 {
    u16::from_le_bytes(s[i..i + 2].try_into().unwrap()) as u64
}
fn u32at(s: &[u8], i: usize) -> u64 {
    u32::from_le_bytes(s[i..i + 4].try_into().unwrap()) as u64
}
struct Fat {
    disk: Arc<dyn SectorReader>,
    fat: u64,
    data: u64,
    spc: u64,
    count: u64,
    wide: bool,
    root: u64,
}
/// A file or directory on a mounted FAT volume.
pub struct Entry {
    fat: Arc<Fat>,
    start: u64,
    len: u64,
    dir: bool,
    depth: u8,
}
/// Locate the root directory using the supplied sector zero and sector reader.
pub fn probe(disk: Arc<dyn SectorReader>, m: &[u8; 512]) -> Option<Entry> {
    if disk.sector_size() != 512 || m[510..] != [85, 170] {
        return None;
    }
    if let Some(root) = boot(&disk, 0, disk.sector_count(), m) {
        return Some(root);
    }
    for p in m[446..510].chunks_exact(16) {
        if !matches!(p[4], 4 | 6 | 11 | 12 | 14) {
            continue;
        }
        let base = u32at(p, 8);
        let len = u32at(p, 12);
        if base == 0 || base + len > disk.sector_count() {
            continue;
        }
        let mut sector = [0; 512];
        disk.read_sector(base, &mut sector).ok()?;
        if let Some(root) = boot(&disk, base, len, &sector) {
            return Some(root);
        }
    }
    None
}
/// Probe a bounded volume starting at its boot sector.
pub fn root(disk: Arc<dyn SectorReader>, sector: &[u8;512]) -> Option<Entry> {
    boot(&disk, 0, disk.sector_count(), sector)
}
fn boot(disk: &Arc<dyn SectorReader>, base: u64, len: u64, s: &[u8]) -> Option<Entry> {
    let spc = s[13] as u64;
    let reserved = u16at(s, 14);
    let copies = s[16] as u64;
    let wide = u16at(s, 22) == 0;
    let fatsz = if wide { u32at(s, 36) } else { u16at(s, 22) };
    let sectors = if u16at(s, 19) == 0 {
        u32at(s, 32)
    } else {
        u16at(s, 19)
    };
    let fixed = u16at(s, 17).div_ceil(16);
    let overhead = reserved + copies * fatsz + fixed;
    if s[510..] != [85, 170]
        || u16at(s, 11) != 512
        || !spc.is_power_of_two()
        || spc > 128
        || reserved == 0
        || !(1..=2).contains(&copies)
        || overhead >= sectors
        || sectors > len
        || wide != (fixed == 0)
    {
        return None;
    }
    let count = (sectors - overhead) / spc;
    if count < 4085
        || wide != (count >= 65525)
        || count > 0xffffff5
        || count + 2 > fatsz * if wide { 128 } else { 256 }
    {
        return None;
    }
    let start = if wide { u32at(s, 44) } else { 0 };
    if wide && !(2..count + 2).contains(&start) {
        return None;
    }
    let fat = Arc::new(Fat {
        disk: disk.clone(),
        fat: base + reserved,
        data: base + overhead,
        spc,
        count,
        wide,
        root: base + overhead - fixed,
    });
    Some(Entry {
        fat,
        start,
        len: 0,
        dir: true,
        depth: 0,
    })
}
impl Fat {
    fn next(&self, c: u64) -> Result<Option<u64>> {
        let pos = c * if self.wide { 4 } else { 2 };
        let mut b = [0; 512];
        self.disk.read_sector(self.fat + pos / 512, &mut b)?;
        let i = (pos % 512) as usize;
        let n = if self.wide {
            u32at(&b, i) & 0xfffffff
        } else {
            u16at(&b, i)
        };
        if n >= if self.wide { 0xffffff8 } else { 0xfff8 } {
            return Ok(None);
        }
        if !(2..self.count + 2).contains(&n) || n >= if self.wide { 0xffffff0 } else { 0xfff0 } {
            return Err(Error::Io);
        }
        Ok(Some(n))
    }
}
impl Entry {
    fn sectors(&self, skip: u64, mut visit: impl FnMut(&[u8; 512]) -> bool) -> Result<()> {
        let f = &self.fat;
        let mut c = self.start;
        let mut seen = BTreeSet::new();
        let mut at = 0;
        let mut b = [0; 512];
        loop {
            let (base, count) = if c == 0 && self.depth == 0 && !f.wide {
                (f.root, f.data - f.root)
            } else {
                if !(2..f.count + 2).contains(&c) || seen.len() >= 16384 || !seen.insert(c) {
                    return Err(Error::Io);
                }
                (f.data + (c - 2) * f.spc, f.spc)
            };
            for j in 0..count {
                if self.dir && at >= 512 {
                    return Err(Error::Io);
                }
                if at >= skip {
                    f.disk.read_sector(base + j, &mut b)?;
                    if !visit(&b) {
                        return Ok(());
                    }
                }
                at += 1;
            }
            if c == 0 {
                break;
            }
            let Some(next) = f.next(c)? else { break };
            c = next
        }
        Ok(())
    }
    /// Visit live directory entries in disk order until the callback returns false.
    pub fn children(&self, mut visit: impl FnMut(&str, Entry) -> bool) -> Result<()> {
        if !self.dir {
            return Err(Error::NotDir);
        }
        if self.depth >= 32 {
            return Err(Error::Io);
        }
        let mut lfn = Vec::<u16>::new();
        let mut expected = 0;
        let mut check = 0;
        self.sectors(0, |sector| {
            for e in sector.chunks_exact(32) {
                if e[0] == 0 {
                    return false;
                }
                if e[11] == 15 {
                    let part = e[0] & 31;
                    if e[0] & 64 != 0 && (1..=20).contains(&part) {
                        lfn.clear();
                        lfn.resize(13 * part as usize, 0xffff);
                        expected = part;
                        check = e[13]
                    }
                    if part == 0 || part != expected || e[13] != check {
                        lfn.clear();
                        expected = 0;
                        continue;
                    }
                    expected -= 1;
                    for (j, i) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
                        .into_iter()
                        .enumerate()
                    {
                        lfn[13 * expected as usize + j] = u16at(e, i) as u16
                    }
                    continue;
                }
                let sum = e[..11]
                    .iter()
                    .fold(0u8, |x, &b| x.rotate_right(1).wrapping_add(b));
                let long = if !lfn.is_empty() && expected == 0 && sum == check {
                    let end = lfn
                        .iter()
                        .position(|&x| x == 0 || x == 65535)
                        .unwrap_or(lfn.len());
                    String::from_utf16(&lfn[..end]).ok()
                } else {
                    None
                };
                lfn.clear();
                expected = 0;
                if e[0] == 229 || e[0] == 46 || e[11] & 8 != 0 {
                    continue;
                }
                let name = long.unwrap_or_else(|| {
                    let stem = core::str::from_utf8(&e[..8]).unwrap_or("").trim_end();
                    let ext = core::str::from_utf8(&e[8..11]).unwrap_or("").trim_end();
                    if ext.is_empty() {
                        String::from(stem)
                    } else {
                        format!("{stem}.{ext}")
                    }
                });
                if name.is_empty()
                    || name.len() > 255
                    || matches!(name.as_str(), "." | "..")
                    || name.contains(['/', '\\'])
                    || name.chars().any(char::is_control)
                {
                    continue;
                }
                let start = u16at(e, 26) + if self.fat.wide { u16at(e, 20) << 16 } else { 0 };
                let dir = e[11] & 16 != 0;
                if !visit(
                    &name,
                    Entry {
                        fat: self.fat.clone(),
                        start,
                        len: if dir { 0 } else { u32at(e, 28) },
                        dir,
                        depth: self.depth + 1,
                    },
                ) {
                    return false;
                }
            }
            true
        })
    }
}
impl Entry {
    /// Whether this entry is a directory.
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    /// File length in bytes, or zero for directories.
    pub fn size(&self) -> u64 {
        self.len
    }
    /// Resolve a single child name with ASCII case folding.
    pub fn lookup(&self, name: &str) -> Result<Entry> {
        let mut found = None;
        self.children(|n, e| {
            if name.eq_ignore_ascii_case(n) {
                found = Some(e);
                false
            } else {
                true
            }
        })?;
        found.ok_or(Error::NotFound)
    }
    /// Read bytes from a file, returning zero at end of file.
    pub fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<usize> {
        if self.dir {
            return Err(Error::IsDir);
        }
        let len = out.len().min(self.len.saturating_sub(offset) as usize);
        if len == 0 {
            return Ok(0);
        }
        let mut done = 0;
        let mut start = (offset % 512) as usize;
        self.sectors(offset / 512, |b| {
            let n = (512 - start).min(len - done);
            out[done..done + n].copy_from_slice(&b[start..start + n]);
            done += n;
            start = 0;
            done < len
        })?;
        if done != len {
            return Err(Error::Io);
        }
        Ok(done)
    }
}
