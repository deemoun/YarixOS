//! Read-only NTFS files and directories. Handles resident, sparse and ordinary nonresident streams.
use crate::{
    Error, Result, SectorReader,
    volume::{bytes, u16at, u32at, u64at},
};
use alloc::{string::String, sync::Arc, vec, vec::Vec};
enum Data {
    Resident(Vec<u8>),
    Runs(Vec<(u64, Option<u64>, u64)>),
}
struct Stream {
    data: Data,
    size: u64,
    valid: u64,
}
impl Stream {
    fn parse(a: &[u8], cluster: u64) -> Result<Self> {
        if u16at(a, 12)? & 0x4001 != 0 {
            return Err(Error::Unsupported);
        }
        if a.get(8) == Some(&0) {
            let offset = u16at(a, 20)? as usize;
            let size = u32at(a, 16)? as usize;
            let b = a.get(offset..offset + size).ok_or(Error::Corrupt)?;
            return Ok(Self {
                data: Data::Resident(b.to_vec()),
                size: size as u64,
                valid: size as u64,
            });
        }
        if a.get(8) != Some(&1) || u64at(a, 16)? != 0 {
            return Err(Error::Unsupported);
        }
        let mut raw = a.get(u16at(a, 32)? as usize..).ok_or(Error::Corrupt)?;
        let size = u64at(a, 48)?;
        let valid = u64at(a, 56)?;
        if valid > size {
            return Err(Error::Corrupt);
        }
        let mut offset = 0i64;
        let mut pos = 0u64;
        let mut runs = Vec::new();
        loop {
            let header = *raw.first().ok_or(Error::Corrupt)?;
            if header == 0 {
                break;
            }
            let n = (header & 15) as usize;
            let d = (header >> 4) as usize;
            if n == 0 || n > 8 || d > 8 || raw.len() < 1 + n + d {
                return Err(Error::Corrupt);
            }
            let mut len = [0; 8];
            len[..n].copy_from_slice(&raw[1..1 + n]);
            let len = u64::from_le_bytes(len)
                .checked_mul(cluster)
                .filter(|&v| v > 0)
                .ok_or(Error::Corrupt)?;
            let physical = if d == 0 {
                None
            } else {
                let mut delta = [if raw[n + d] & 128 != 0 { 255 } else { 0 }; 8];
                delta[..d].copy_from_slice(&raw[1 + n..1 + n + d]);
                offset = offset
                    .checked_add(i64::from_le_bytes(delta))
                    .ok_or(Error::Corrupt)?;
                Some(
                    u64::try_from(offset)
                        .ok()
                        .and_then(|n| n.checked_mul(cluster))
                        .ok_or(Error::Corrupt)?,
                )
            };
            runs.push((pos, physical, len));
            pos = pos.checked_add(len).ok_or(Error::Corrupt)?;
            raw = &raw[1 + n + d..]
        }
        if pos < size {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            data: Data::Runs(runs),
            size,
            valid,
        })
    }
    fn read(&self, disk: &dyn SectorReader, pos: u64, out: &mut [u8]) -> Result<usize> {
        let n = self.size.saturating_sub(pos).min(out.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        match &self.data {
            Data::Resident(b) => out[..n].copy_from_slice(&b[pos as usize..pos as usize + n]),
            Data::Runs(runs) => {
                out[..n].fill(0);
                let end = (pos + n as u64).min(self.valid);
                for &(start, physical, len) in runs {
                    let a = start.max(pos);
                    let b = (start + len).min(end);
                    if a < b
                        && let Some(p) = physical
                    {
                        bytes(
                            disk,
                            p.checked_add(a - start).ok_or(Error::Corrupt)?,
                            &mut out[(a - pos) as usize..(b - pos) as usize],
                        )?;
                    }
                    if start >= end {
                        break;
                    }
                }
            }
        }
        Ok(n)
    }
}
fn fixup(b: &mut [u8], sig: &[u8; 4]) -> Result<()> {
    if b.get(..4) != Some(sig) {
        return Err(Error::Corrupt);
    }
    let at = u16at(b, 4)? as usize;
    let count = u16at(b, 6)? as usize;
    if count != b.len() / 512 + 1 || at + count * 2 > 510 {
        return Err(Error::Corrupt);
    }
    let check = u16at(b, at)?;
    for i in 1..count {
        let end = i * 512 - 2;
        if u16at(b, end)? != check {
            return Err(Error::Corrupt);
        }
        let word = u16at(b, at + i * 2)?;
        b[end..end + 2].copy_from_slice(&word.to_le_bytes())
    }
    Ok(())
}
fn attr<'a>(record: &'a [u8], kind: u32, name: &[u8]) -> Result<&'a [u8]> {
    let end = u32at(record, 24)? as usize;
    let mut b = record
        .get(u16at(record, 20)? as usize..end)
        .ok_or(Error::Corrupt)?;
    loop {
        let ty = u32at(b, 0)?;
        if ty == u32::MAX {
            return Err(Error::NotFound);
        }
        let len = u32at(b, 4)? as usize;
        if len < 24 || len > b.len() {
            return Err(Error::Corrupt);
        }
        let a = &b[..len];
        b = &b[len..];
        let at = u16at(a, 10)? as usize;
        if ty == kind
            && a[9] as usize == name.len()
            && (name.is_empty()
                || a.get(at..at + 2 * name.len())
                    .is_some_and(|raw| raw.chunks_exact(2).zip(name).all(|(p, c)| p == [*c, 0])))
        {
            return Ok(a);
        }
    }
}
struct Volume {
    disk: Arc<dyn SectorReader>,
    cluster: u64,
    record: usize,
    mft: Stream,
}
/// An NTFS file record.
pub struct Entry {
    vol: Arc<Volume>,
    record: Vec<u8>,
    dir: bool,
    size: u64,
}
impl Volume {
    fn entry(self: &Arc<Self>, reference: u64) -> Result<Entry> {
        let id = reference & 0xffffffffffff;
        let mut record = vec![0; self.record];
        if self.mft.read(
            &*self.disk,
            id.checked_mul(self.record as u64).ok_or(Error::Corrupt)?,
            &mut record,
        )? != self.record
        {
            return Err(Error::Corrupt);
        }
        fixup(&mut record, b"FILE")?;
        let flags = u16at(&record, 22)?;
        if flags & 1 == 0
            || reference >> 48 != 0 && reference >> 48 != u64::from(u16at(&record, 16)?)
        {
            return Err(Error::Corrupt);
        }
        let dir = flags & 2 != 0;
        let size = if !dir {
            match attr(&record, 128, b"") {
                Ok(a) => {
                    if a[8] == 0 {
                        u64::from(u32at(a, 16)?)
                    } else {
                        u64at(a, 48)?
                    }
                }
                Err(Error::NotFound) => 0,
                Err(e) => return Err(e),
            }
        } else {
            0
        };
        Ok(Entry {
            vol: self.clone(),
            record,
            dir,
            size,
        })
    }
}
impl Entry {
    /// Open the root directory on a bounded NTFS volume.
    pub fn probe(disk: Arc<dyn SectorReader>) -> Option<Self> {
        let mut b = [0; 512];
        disk.read_sector(0, &mut b).ok()?;
        if &b[3..11] != b"NTFS    "
            || b[510..] != [85, 170]
            || u16at(&b, 11).ok()? != 512
            || !b[13].is_power_of_two()
            || u64at(&b, 40).ok()? > disk.sector_count()
        {
            return None;
        }
        let cluster = u64::from(b[13]) * 512;
        let code = b[64] as i8;
        let record = if code < 0 {
            1usize.checked_shl(code.unsigned_abs().into())?
        } else {
            code as usize * cluster as usize
        };
        if !(512..=65536).contains(&record) || !record.is_power_of_two() {
            return None;
        }
        let mut m = vec![0; record];
        bytes(&*disk, u64at(&b, 48).ok()?.checked_mul(cluster)?, &mut m).ok()?;
        fixup(&mut m, b"FILE").ok()?;
        let mft = Stream::parse(attr(&m, 128, b"").ok()?, cluster).ok()?;
        Arc::new(Volume {
            disk,
            cluster,
            record,
            mft,
        })
        .entry(5)
        .ok()
        .filter(|e| e.dir)
    }
    /// File size in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }
    /// Whether this record is a directory.
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    /// Read an unnamed data stream.
    pub fn read_at(&self, pos: u64, out: &mut [u8]) -> Result<usize> {
        if self.dir {
            return Err(Error::IsDir);
        }
        let stream = Stream::parse(attr(&self.record, 128, b"")?, self.vol.cluster)?;
        stream.read(&*self.vol.disk, pos, out)
    }
    fn index(&self, b: &[u8], visit: &mut impl FnMut(&str, u64) -> Result<bool>) -> Result<bool> {
        let mut entries = b
            .get(u32at(b, 0)? as usize..u32at(b, 4)? as usize)
            .ok_or(Error::Corrupt)?;
        loop {
            let len = u16at(entries, 8)? as usize;
            if len < 16 || len > entries.len() {
                return Err(Error::Corrupt);
            }
            let e = &entries[..len];
            entries = &entries[len..];
            if u16at(e, 12)? & 2 != 0 {
                return Ok(true);
            }
            let reference = u64at(e, 0)?;
            let name = e
                .get(16..16 + u16at(e, 10)? as usize)
                .ok_or(Error::Corrupt)?;
            if name.len() < 66 {
                return Err(Error::Corrupt);
            }
            if reference & 0xffffffffffff < 16 || name[65] == 2 {
                continue;
            }
            let utf = name
                .get(66..66 + 2 * name[64] as usize)
                .ok_or(Error::Corrupt)?
                .chunks_exact(2)
                .map(|x| u16::from_le_bytes([x[0], x[1]]))
                .collect::<Vec<_>>();
            let name = String::from_utf16(&utf).map_err(|_| Error::Corrupt)?;
            if name.is_empty() || name.contains(['/', '\0']) {
                return Err(Error::Corrupt);
            }
            if !visit(&name, reference)? {
                return Ok(false);
            }
        }
    }
    /// Enumerate active entries from the root and allocated directory index buffers.
    pub fn children(&self, mut visit: impl FnMut(&str, Self) -> bool) -> Result<()> {
        self.references(|name, reference| Ok(visit(name, self.vol.entry(reference)?)))
    }
    fn references(&self, mut visit: impl FnMut(&str, u64) -> Result<bool>) -> Result<()> {
        if !self.dir {
            return Err(Error::NotDir);
        }
        let a = attr(&self.record, 0x90, b"$I30")?;
        let root = Stream::parse(a, self.vol.cluster)?;
        let Data::Resident(root) = root.data else {
            return Err(Error::Corrupt);
        };
        if root.len() < 32 || u32at(&root, 0)? != 0x30 {
            return Err(Error::Corrupt);
        }
        if !self.index(&root[16..], &mut visit)? || root[28] & 1 == 0 {
            return Ok(());
        }
        let size = u32at(&root, 8)? as usize;
        if !(512..=65536).contains(&size) || !size.is_power_of_two() {
            return Err(Error::Corrupt);
        }
        let map = Stream::parse(attr(&self.record, 0xb0, b"$I30")?, self.vol.cluster)?;
        let alloc = Stream::parse(attr(&self.record, 0xa0, b"$I30")?, self.vol.cluster)?;
        let mut block = vec![0; size];
        let mut bits = [0];
        for i in 0..alloc.size / size as u64 {
            if i % 8 == 0 && map.read(&*self.vol.disk, i / 8, &mut bits)? != 1 {
                return Err(Error::Corrupt);
            }
            if bits[0] & (1 << (i % 8)) == 0 {
                continue;
            }
            if alloc.read(&*self.vol.disk, i * size as u64, &mut block)? != size {
                return Err(Error::Corrupt);
            }
            fixup(&mut block, b"INDX")?;
            if !self.index(&block[24..], &mut visit)? {
                break;
            }
        }
        Ok(())
    }
    /// Look up a displayed name or an ASCII case variant.
    pub fn lookup(&self, name: &str) -> Result<Self> {
        let mut found = None;
        self.references(|n, reference| {
            if n.eq_ignore_ascii_case(name) {
                found = Some(reference);
                Ok(false)
            } else {
                Ok(true)
            }
        })?;
        self.vol.entry(found.ok_or(Error::NotFound)?)
    }
}
