//! Bounded read-only disk views for filesystem readers.
use crate::{Error, Result, SectorReader};
use alloc::sync::Arc;
pub struct Slice {
    pub disk: Arc<dyn SectorReader>,
    pub first: u64,
    pub count: u64,
}
impl SectorReader for Slice {
    fn sector_size(&self) -> usize {
        512
    }
    fn sector_count(&self) -> u64 {
        self.count
    }
    fn read_sector(&self, lba: u64, out: &mut [u8]) -> Result<()> {
        if lba >= self.count || out.len() != 512 {
            return Err(Error::Corrupt);
        }
        self.disk
            .read_sector(self.first.checked_add(lba).ok_or(Error::Corrupt)?, out)
    }
}
pub(crate) fn bytes(disk: &dyn SectorReader, mut pos: u64, mut out: &mut [u8]) -> Result<()> {
    let end = pos.checked_add(out.len() as u64).ok_or(Error::Corrupt)?;
    if end.div_ceil(512) > disk.sector_count() {
        return Err(Error::Corrupt);
    }
    let mut buf = [0; 512];
    while !out.is_empty() {
        disk.read_sector(pos / 512, &mut buf)?;
        let start = (pos % 512) as usize;
        let n = out.len().min(512 - start);
        out[..n].copy_from_slice(&buf[start..start + n]);
        out = &mut out[n..];
        pos += n as u64;
    }
    Ok(())
}
pub(crate) fn u16at(b: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(i..i + 2).ok_or(Error::Corrupt)?.try_into().unwrap(),
    ))
}
pub(crate) fn u32at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(i..i + 4).ok_or(Error::Corrupt)?.try_into().unwrap(),
    ))
}
pub(crate) fn u64at(b: &[u8], i: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(
        b.get(i..i + 8).ok_or(Error::Corrupt)?.try_into().unwrap(),
    ))
}
