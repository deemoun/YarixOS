//! Bound installed persistent data to its own GPT partition.
use yarix_fs::{BlockDevice, Error, Result, gpt};

struct Slice {
    disk: &'static dyn BlockDevice,
    first: u64,
    count: u64,
    readonly: bool,
}

impl Slice {
    fn sector(&self, offset: u64, bytes: usize) -> Result<u64> {
        if !bytes.is_multiple_of(512)
            || offset
                .checked_add((bytes / 512) as u64)
                .is_none_or(|end| end > self.count)
        {
            return Err(Error::Invalid);
        }
        self.first.checked_add(offset).ok_or(Error::Invalid)
    }
}
impl BlockDevice for Slice {
    fn block_size(&self) -> usize {
        512
    }
    fn num_blocks(&self) -> u64 {
        self.count
    }
    fn read_only(&self) -> bool {
        self.readonly || self.disk.read_only()
    }
    fn read_blocks(&self, lba: u64, out: &mut [u8]) -> Result<()> {
        self.disk.read_blocks(self.sector(lba, out.len())?, out)
    }
    fn write_blocks(&self, lba: u64, data: &[u8]) -> Result<()> {
        if self.read_only() {
            return Err(Error::ReadOnly);
        }
        self.disk.write_blocks(self.sector(lba, data.len())?, data)
    }
    fn flush(&self) -> Result<()> {
        self.disk.flush()
    }
    fn discard(&self, lba: u64, n: u64) -> Result<()> {
        if self.read_only() {
            return Err(Error::ReadOnly);
        }
        if lba.checked_add(n).is_none_or(|end| end > self.count) {
            return Err(Error::Invalid);
        }
        self.disk.discard(self.first.checked_add(lba).ok_or(Error::Invalid)?, n)
    }
}

pub(super) fn data_device(
    disk: &'static dyn BlockDevice,
) -> Result<alloc::boxed::Box<dyn BlockDevice>> {
    if disk.block_size() != 512 {
        return Ok(alloc::boxed::Box::new(disk));
    }
    let mut sector = [0; 512];
    disk.read_blocks(0, &mut sector)?;
    if sector[510..] != [0x55, 0xaa] || !sector[446..510].chunks_exact(16).any(|e| e[4] == 0xee) {
        return Ok(alloc::boxed::Box::new(disk));
    }
    let parts = gpt::read_indexed(disk.num_blocks(), |off, b| {
        disk.read_blocks(off / 512, b)
            .map_err(|_| "GPT read failed".into())
    })
    .map_err(|_| Error::Corrupt)?;
    let mut candidates = parts
        .iter()
        .filter(|(_, p)| p.type_guid == gpt::YARIX_DATA_TYPE);
    let (slot, p) = candidates.next().ok_or(Error::NotFound)?;
    if candidates.next().is_some() {
        return Err(Error::Unsupported);
    }
    disk.read_blocks(1, &mut sector)?;
    let array = u64::from_le_bytes(sector[72..80].try_into().unwrap());
    let width = u32::from_le_bytes(sector[84..88].try_into().unwrap()) as u64;
    let attr = (*slot as u64 - 1) * width + 48;
    if attr % 512 > 504 {
        return Err(Error::Unsupported);
    }
    disk.read_blocks(array + attr / 512, &mut sector)?;
    let i = (attr % 512) as usize;
    let flags = u64::from_le_bytes(sector[i..i + 8].try_into().unwrap());
    Ok(alloc::boxed::Box::new(Slice {
        disk,
        first: p.first_lba,
        count: p.last_lba - p.first_lba + 1,
        readonly: flags & (1 << 60) != 0,
    }))
}
