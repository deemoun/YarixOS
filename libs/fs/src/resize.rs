//! Offline GPT resize, limited to 512-byte sectors and filesystems with a free tail.
//! Preview runs all filesystem writes on a bounded in-memory overlay.
use crate::{BlockDevice, Error, Fs, MountOptions, Result, gpt};
use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::cell::RefCell;

fn u16at(b: &[u8], p: usize) -> u16 {
    u16::from_le_bytes(b[p..p + 2].try_into().unwrap())
}
fn u32at(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes(b[p..p + 4].try_into().unwrap())
}
fn u64at(b: &[u8], p: usize) -> u64 {
    u64::from_le_bytes(b[p..p + 8].try_into().unwrap())
}

struct Overlay<'a> {
    dev: &'a dyn BlockDevice,
    start: u64,
    sectors: u64,
    changes: RefCell<BTreeMap<u64, (Vec<u8>, Vec<u8>)>>,
}
impl BlockDevice for Overlay<'_> {
    fn block_size(&self) -> usize {
        512
    }
    fn num_blocks(&self) -> u64 {
        self.sectors
    }
    fn read_only(&self) -> bool {
        false
    }
    fn flush(&self) -> Result<()> {
        Ok(())
    }
    fn read_blocks(&self, lba: u64, b: &mut [u8]) -> Result<()> {
        if b.len() % 512 != 0
            || lba
                .checked_add((b.len() / 512) as u64)
                .is_none_or(|n| n > self.sectors)
        {
            return Err(Error::Invalid);
        }
        self.dev.read_blocks(self.start + lba, b)?;
        let changes = self.changes.borrow();
        for (i, sector) in b.chunks_exact_mut(512).enumerate() {
            if let Some((_, new)) = changes.get(&(lba + i as u64)) {
                sector.copy_from_slice(new)
            }
        }
        Ok(())
    }
    fn write_blocks(&self, lba: u64, b: &[u8]) -> Result<()> {
        if b.len() % 512 != 0
            || lba
                .checked_add((b.len() / 512) as u64)
                .is_none_or(|n| n > self.sectors)
        {
            return Err(Error::Invalid);
        }
        let mut changes = self.changes.borrow_mut();
        for (i, sector) in b.chunks_exact(512).enumerate() {
            let key = lba + i as u64;
            if let Some((_, new)) = changes.get_mut(&key) {
                new.copy_from_slice(sector);
                continue;
            }
            if changes.len() >= 1024 {
                return Err(Error::Unsupported);
            }
            let mut before = vec![0; 512];
            self.dev.read_blocks(self.start + key, &mut before)?;
            changes.insert(key, (before, sector.to_vec()));
        }
        Ok(())
    }
}

// Clean, single-group ext2/3. The ext journal and all allocated blocks stay at their LBAs.
fn ext(dev: &Overlay<'_>, old_sectors: u64, new_sectors: u64) -> Result<u64> {
    let mut sb = [0; 1024];
    dev.read_blocks(2, &mut sb)?;
    if u16at(&sb, 56) != 0xef53 {
        return Err(Error::Unsupported);
    }
    let log = u32at(&sb, 24);
    if log > 2
        || u32at(&sb, 28) != log
        || u16at(&sb, 58) != 1
        || u32at(&sb, 92) & !0x3c != 0
        || u32at(&sb, 96) & !2 != 0
        || u32at(&sb, 100) & !3 != 0
        || u32at(&sb, 232) != 0
    {
        return Err(Error::Unsupported);
    }
    let bs = 1024usize << log;
    let spb = (bs / 512) as u64;
    let old = u32at(&sb, 4) as usize;
    let first = u32at(&sb, 20) as usize;
    let group = u32at(&sb, 32) as usize;
    if first != usize::from(bs == 1024)
        || group == 0
        || group > bs * 8
        || old <= first
        || old - first > group
        || old as u64 * spb > old_sectors
        || new_sectors % spb != 0
    {
        return Err(Error::Unsupported);
    }
    let new = usize::try_from(new_sectors / spb).map_err(|_| Error::Invalid)?;
    if new <= first || new - first > group {
        return Err(Error::Unsupported);
    }
    let desc_lba = (first as u64 + 1) * spb;
    let mut gd = [0; 512];
    dev.read_blocks(desc_lba, &mut gd)?;
    let bitmap = u32at(&gd, 0) as usize;
    let imap = u32at(&gd, 4) as usize;
    let itable = u32at(&gd, 8) as usize;
    let inode_size = u16at(&sb, 88) as usize;
    if !(128..=bs).contains(&inode_size) || !inode_size.is_power_of_two() {
        return Err(Error::Unsupported);
    }
    let table_blocks = (u32at(&sb, 40) as u64 * inode_size as u64).div_ceil(bs as u64);
    if table_blocks == 0
        || [bitmap, imap, itable]
            .iter()
            .any(|&b| b <= first + 1 || b >= old.min(new))
        || bitmap == imap
        || itable as u64 + table_blocks > old.min(new) as u64
        || [bitmap, imap]
            .iter()
            .any(|&b| (itable..itable + table_blocks as usize).contains(&b))
    {
        return Err(Error::Corrupt);
    }
    let mut bits = vec![0; bs];
    dev.read_blocks(bitmap as u64 * spb, &mut bits)?;
    let used = |i: usize| bits[i / 8] & (1 << (i % 8)) != 0;
    let free = (0..old - first).filter(|&i| !used(i)).count();
    if free != u32at(&sb, 12) as usize
        || free != u16at(&gd, 12) as usize
        || (old - first..bs * 8).any(|i| !used(i))
        || [first, first + 1, bitmap, imap]
            .into_iter()
            .chain(itable..itable + table_blocks as usize)
            .any(|b| !used(b - first))
    {
        return Err(Error::Corrupt);
    }
    if (new - first..old - first).any(used) {
        return Err(Error::NoSpace);
    }
    let free = free + new - old;
    if u32at(&sb, 8) as usize > new {
        return Err(Error::NoSpace);
    }
    for i in old.min(new) - first..old.max(new) - first {
        if new > old {
            bits[i / 8] &= !(1 << (i % 8))
        } else {
            bits[i / 8] |= 1 << (i % 8)
        }
    }
    sb[4..8].copy_from_slice(&(new as u32).to_le_bytes());
    sb[12..16].copy_from_slice(&(free as u32).to_le_bytes());
    gd[12..14].copy_from_slice(&(free as u16).to_le_bytes());
    dev.write_blocks(bitmap as u64 * spb, &bits)?;
    dev.write_blocks(desc_lba, &gd)?;
    dev.write_blocks(2, &sb)?;
    Ok(if u32at(&sb, 92) & 4 != 0 { 3 } else { 2 })
}

/// Returns a positive confirmation token. Pass the same token to apply after confirmation.
pub fn physical(disk: &dyn BlockDevice, slot: usize, new_mib: u64, expected: u64) -> Result<u64> {
    if disk.read_only() {
        return Err(Error::ReadOnly);
    }
    if disk.block_size() != 512 || !(1..=2048).contains(&new_mib) {
        return Err(Error::Unsupported);
    }
    let sectors = disk.num_blocks();
    let parts = gpt::read_indexed(sectors, |off, b| {
        if off % 512 != 0 || b.len() % 512 != 0 {
            return Err("unsupported GPT alignment".into());
        }
        disk.read_blocks(off / 512, b)
            .map_err(|_| "GPT read failed".into())
    })
    .map_err(|_| Error::Corrupt)?;
    let (_, p) = parts
        .iter()
        .find(|(i, _)| *i == slot)
        .ok_or(Error::NotFound)?;
    if p.type_guid == gpt::ESP_TYPE {
        return Err(Error::Unsupported);
    }
    let old = p.last_lba - p.first_lba + 1;
    if old > 2048 * 2048 {
        return Err(Error::Unsupported);
    }
    let new = new_mib * 2048;
    let last = p.first_lba.checked_add(new - 1).ok_or(Error::Invalid)?;
    let mut primary = [0; 512];
    disk.read_blocks(1, &mut primary)?;
    if last > u64at(&primary, 48)
        || parts
            .iter()
            .any(|(_, q)| q.first_lba > p.first_lba && q.first_lba <= last)
    {
        return Err(Error::NoSpace);
    }
    if old == new {
        return Err(Error::Invalid);
    }
    let overlay = Overlay {
        dev: disk,
        start: p.first_lba,
        sectors: old.max(new),
        changes: RefCell::default(),
    };
    let kind = if p.type_guid == gpt::YARIX_DATA_TYPE {
        let mut fs = Fs::mount(
            &overlay,
            MountOptions {
                read_only: true,
                ..Default::default()
            },
        )?;
        let check = fs.fsck()?;
        if fs.statfs().total_blocks > old / 8 || !check.is_clean() || check.orphans != 0 {
            return Err(Error::Corrupt);
        }
        drop(fs);
        let mut fs = Fs::mount(&overlay, Default::default())?;
        fs.resize(new / 8)?;
        drop(fs);
        let mut fs = Fs::mount(
            &overlay,
            MountOptions {
                read_only: true,
                ..Default::default()
            },
        )?;
        if fs.statfs().total_blocks != new / 8 || !fs.fsck()?.is_clean() {
            return Err(Error::Corrupt);
        }
        1
    } else {
        ext(&overlay, old, new)?
    };
    let mut identity = primary.to_vec();
    identity.extend_from_slice(&(slot as u64).to_le_bytes());
    identity.extend_from_slice(&new.to_le_bytes());
    let mut edits = Vec::new();
    for (rel, (before, after)) in overlay.changes.into_inner() {
        if before != after {
            identity.extend_from_slice(&rel.to_le_bytes());
            identity.extend_from_slice(&before);
            edits.push((p.first_lba + rel, before, after));
        }
    }
    if kind == 1 {
        // Publish the selected superblock only after its copy-on-write metadata.
        edits.sort_by_key(|(lba, _, _)| *lba - p.first_lba < 16);
    } else {
        // An interrupted ext operation must request a filesystem check. Publish the
        // clean superblock only after the allocation map and group counts are durable.
        let i = edits
            .iter()
            .position(|(lba, _, _)| *lba == p.first_lba + 2)
            .ok_or(Error::Corrupt)?;
        let (lba, old_sb, new_sb) = edits.remove(i);
        let mut dirty = old_sb.clone();
        dirty[58..60].copy_from_slice(&2u16.to_le_bytes());
        edits.insert(0, (lba, old_sb, dirty.clone()));
        edits.push((lba, dirty, new_sb));
    }
    let fs_end = edits.len();
    for lba in [sectors - 1, 1] {
        let mut h = vec![0; 512];
        disk.read_blocks(lba, &mut h)?;
        let array = u64at(&h, 72);
        let width = u32at(&h, 84) as usize;
        let count = u32at(&h, 80) as usize;
        let header_bytes = u32at(&h, 12) as usize;
        if &h[..8] != b"EFI PART"
            || !(92..=512).contains(&header_bytes)
            || slot == 0
            || slot > count
            || width < 128
        {
            return Err(Error::Corrupt);
        }
        let length = count
            .checked_mul(width)
            .filter(|len| *len <= 1 << 20 && len % 512 == 0)
            .ok_or(Error::Unsupported)?;
        let mut table = vec![0; length];
        disk.read_blocks(array, &mut table)?;
        let entry = (slot - 1) * width;
        if u64at(&table, entry + 48) & (1 | (1 << 60)) != 0 {
            return Err(Error::ReadOnly);
        }
        let offset = entry + 40;
        if offset % 512 > 504 {
            return Err(Error::Unsupported);
        }
        let sector = offset / 512 * 512;
        let before = table[sector..sector + 512].to_vec();
        table[offset..offset + 8].copy_from_slice(&last.to_le_bytes());
        edits.push((
            array + sector as u64 / 512,
            before,
            table[sector..sector + 512].to_vec(),
        ));
        let before = h.clone();
        h[88..92].copy_from_slice(&gpt::crc32(&table).to_le_bytes());
        h[16..20].fill(0);
        let crc = gpt::crc32(&h[..u32at(&h, 12) as usize]);
        h[16..20].copy_from_slice(&crc.to_le_bytes());
        edits.push((lba, before, h));
    }
    let token = (old << 35) | ((kind as u64) << 32) | gpt::crc32(&identity) as u64;
    if expected == 0 {
        return Ok(token);
    }
    if expected != token {
        return Err(Error::Invalid);
    }
    if new > old {
        edits.rotate_left(fs_end)
    }
    let mut verify = [0; 512];
    for (i, (lba, _, after)) in edits.iter().enumerate() {
        let result = disk
            .write_blocks(*lba, after)
            .and_then(|_| disk.flush())
            .and_then(|_| disk.read_blocks(*lba, &mut verify));
        if result.is_err() || verify[..] != after[..] {
            for (lba, original, _) in edits[..=i].iter().rev() {
                disk.write_blocks(*lba, original)?;
                disk.flush()?;
            }
            return Err(Error::Io);
        }
    }
    Ok(token)
}
