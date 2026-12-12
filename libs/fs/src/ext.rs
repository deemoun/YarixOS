//! Read-only classic ext2 and clean ext3 volumes with 512-byte hardware sectors.
use crate::{Error, Result, SectorReader};
use alloc::{sync::Arc, vec};

fn word(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}
fn long(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

struct Volume {
    disk: Arc<dyn SectorReader>,
    first: u64,
    blocks: u32,
    bs: usize,
    inodes: u32,
    per_group: u32,
    inode_size: usize,
    first_data: u32,
    journal: bool,
}

/// A regular file or directory in a read-only mounted volume.
pub struct Entry {
    vol: Arc<Volume>,
    pointers: [u32; 15],
    size: u64,
    dir: bool,
}

impl Volume {
    fn read(&self, mut offset: u64, mut out: &mut [u8]) -> Result<()> {
        if offset + out.len() as u64 > u64::from(self.blocks) * self.bs as u64 {
            return Err(Error::Corrupt);
        }
        let mut sector = [0; 512];
        while !out.is_empty() {
            self.disk
                .read_sector(self.first + offset / 512, &mut sector)?;
            let start = (offset % 512) as usize;
            let n = out.len().min(512 - start);
            out[..n].copy_from_slice(&sector[start..start + n]);
            out = &mut out[n..];
            offset += n as u64;
        }
        Ok(())
    }
    fn inode(self: &Arc<Self>, number: u32) -> Result<Entry> {
        if number == 0 || number > self.inodes {
            return Err(Error::Corrupt);
        }
        let index = number - 1;
        let group = index / self.per_group;
        let mut desc = [0; 32];
        self.read(
            u64::from(self.first_data + 1) * self.bs as u64 + u64::from(group) * 32,
            &mut desc,
        )?;
        let table = long(&desc, 8);
        if table == 0 {
            return Err(Error::Corrupt);
        }
        let mut raw = [0; 128];
        self.read(
            u64::from(table) * self.bs as u64
                + u64::from(index % self.per_group) * self.inode_size as u64,
            &mut raw,
        )?;
        let dir = match word(&raw, 0) & 0xf000 {
            0x4000 => true,
            0x8000 => false,
            _ => return Err(Error::Unsupported),
        };
        let mut size = u64::from(long(&raw, 4));
        if !dir {
            size |= u64::from(long(&raw, 108)) << 32
        }
        let pointers = core::array::from_fn(|i| long(&raw, 40 + 4 * i));
        Ok(Entry {
            vol: self.clone(),
            size,
            dir,
            pointers,
        })
    }
}

impl Entry {
    /// Probe a bounded partition. Refuse journal replay and unsupported feature layouts.
    pub fn probe(disk: Arc<dyn SectorReader>, first: u64, sectors: u64) -> Option<Self> {
        if disk.sector_size() != 512
            || sectors < 4
            || first.checked_add(sectors)? > disk.sector_count()
        {
            return None;
        }
        let mut sb = [0; 512];
        disk.read_sector(first + 2, &mut sb).ok()?;
        if word(&sb, 56) != 0xef53
            || word(&sb, 58) != 1
            || long(&sb, 96) & !2 != 0
            || long(&sb, 100) & !7 != 0
            || long(&sb, 76) > 1
        {
            return None;
        }
        let shift = long(&sb, 24);
        if shift > 2 {
            return None;
        }
        let bs = 1024usize << shift;
        let blocks = long(&sb, 4);
        let per_group = long(&sb, 40);
        let first_data = long(&sb, 20);
        let inode_size = if long(&sb, 76) == 0 {
            128
        } else {
            word(&sb, 88) as usize
        };
        if first_data != u32::from(bs == 1024)
            || per_group == 0
            || !(128..=bs).contains(&inode_size)
            || !inode_size.is_power_of_two()
            || u64::from(blocks) * (bs as u64 / 512) > sectors
        {
            return None;
        }
        let vol = Arc::new(Volume {
            disk,
            first,
            blocks,
            bs,
            inodes: long(&sb, 0),
            per_group,
            inode_size,
            first_data,
            journal: long(&sb, 92) & 4 != 0,
        });
        vol.inode(2).ok().filter(Self::is_dir)
    }
    /// Filesystem label for mount tables.
    pub fn filesystem_name(&self) -> &'static str {
        if self.vol.journal { "ext3" } else { "ext2" }
    }
    /// File length in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }
    /// Whether this inode is a directory.
    pub fn is_dir(&self) -> bool {
        self.dir
    }

    fn block(&self, mut index: u64) -> Result<u32> {
        if index < 12 {
            return Ok(self.pointers[index as usize]);
        }
        index -= 12;
        let fan = (self.vol.bs / 4) as u64;
        for depth in 1..=3 {
            let span = fan.pow(depth);
            if index >= span {
                index -= span;
                continue;
            }
            let mut block = self.pointers[11 + depth as usize];
            for level in (0..depth).rev() {
                if block == 0 {
                    break;
                }
                let slot = (index / fan.pow(level)) % fan;
                let mut raw = [0; 4];
                self.vol
                    .read(u64::from(block) * self.vol.bs as u64 + slot * 4, &mut raw)?;
                block = u32::from_le_bytes(raw);
            }
            return Ok(block);
        }
        Err(Error::Corrupt)
    }

    fn data(&self, mut pos: u64, mut out: &mut [u8]) -> Result<()> {
        let bs = self.vol.bs as u64;
        while !out.is_empty() {
            let block = self.block(pos / bs)?;
            let start = pos % bs;
            let n = out.len().min((bs - start) as usize);
            if block == 0 {
                out[..n].fill(0)
            } else {
                self.vol
                    .read(u64::from(block) * bs + start, &mut out[..n])?
            }
            pos += n as u64;
            out = &mut out[n..];
        }
        Ok(())
    }

    /// Read from an arbitrary byte offset, including sparse holes.
    pub fn read_at(&self, pos: u64, out: &mut [u8]) -> Result<usize> {
        if self.dir {
            return Err(Error::IsDir);
        }
        let n = self.size.saturating_sub(pos).min(out.len() as u64) as usize;
        self.data(pos, &mut out[..n])?;
        Ok(n)
    }
    /// Visit named regular files and subdirectories.
    pub fn children(&self, mut visit: impl FnMut(&str, Self) -> bool) -> Result<()> {
        if !self.dir {
            return Err(Error::NotDir);
        }
        let mut buf = vec![0; self.vol.bs];
        if self.size % buf.len() as u64 != 0 {
            return Err(Error::Corrupt);
        }
        for block in 0..self.size / buf.len() as u64 {
            self.data(block * buf.len() as u64, &mut buf)?;
            let mut entries = &buf[..];
            while !entries.is_empty() {
                if entries.len() < 8 {
                    return Err(Error::Corrupt);
                }
                let len = word(entries, 4) as usize;
                let name_len = entries[6] as usize;
                if len < 8 + name_len || len % 4 != 0 || len > entries.len() {
                    return Err(Error::Corrupt);
                }
                let ino = long(entries, 0);
                let name = core::str::from_utf8(&entries[8..8 + name_len]).ok();
                entries = &entries[len..];
                if ino == 0 {
                    continue;
                }
                if let Some(name) = name.filter(|n| {
                    !n.is_empty() && *n != "." && *n != ".." && !n.contains(['/', '\0'])
                }) {
                    match self.vol.inode(ino) {
                        Ok(e) => {
                            if !visit(name, e) {
                                return Ok(());
                            }
                        }
                        Err(Error::Unsupported) => continue,
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        Ok(())
    }
    /// Look up one case-sensitive component.
    pub fn lookup(&self, name: &str) -> Result<Self> {
        let mut found = None;
        self.children(|n, e| {
            if n == name {
                found = Some(e);
                false
            } else {
                true
            }
        })?;
        found.ok_or(Error::NotFound)
    }
}

/// Discover a raw, MBR or GPT ext volume.
pub fn discover(disk: Arc<dyn SectorReader>, sector: &[u8; 512]) -> Option<Entry> {
    crate::partitions::discover(disk, sector, 0x83, Entry::probe)
}
