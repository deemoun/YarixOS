//! Disk partition discovery and bounded volume readers.
use crate::SectorReader;
use alloc::sync::Arc;
/// Discover the first readable volume on a raw, primary MBR or GPT disk.
pub(crate) fn discover<T>(
    disk: Arc<dyn SectorReader>,
    sector: &[u8; 512],
    partition_type: u8,
    probe: impl Fn(Arc<dyn SectorReader>, u64, u64) -> Option<T>,
) -> Option<T> {
    let count = disk.sector_count();
    if sector[510..] == [85, 170] {
        if sector[450] == 0xee {
            let parts = crate::gpt::read_at(count, |pos, out| {
                let mut buf = [0; 512];
                for (i, chunk) in out.chunks_mut(512).enumerate() {
                    disk.read_sector(pos / 512 + i as u64, &mut buf)
                        .map_err(|_| alloc::string::String::from("sector read failed"))?;
                    chunk.copy_from_slice(&buf[..chunk.len()]);
                }
                Ok(())
            })
            .ok()?;
            return parts
                .into_iter()
                .find_map(|p| probe(disk.clone(), p.first_lba, p.last_lba - p.first_lba + 1));
        }
        for p in sector[446..510]
            .chunks_exact(16)
            .filter(|p| p[4] == partition_type)
        {
            if let Some(e) = probe(
                disk.clone(),
                u32::from_le_bytes(p[8..12].try_into().unwrap()).into(),
                u32::from_le_bytes(p[12..16].try_into().unwrap()).into(),
            ) {
                return Some(e);
            }
        }
    }
    probe(disk, 0, count)
}

/// One possible filesystem. Whole disks and single partitions retain the original mount name.
pub struct Candidate {
    /// Number suffix on a multi-partition disk.
    pub slot: Option<usize>,
    /// Reader confined to the candidate's sectors.
    pub disk: Arc<dyn SectorReader>,
}
fn mbr_entry(record: &[u8], base: u64, end: u64) -> Option<(u8, u64, u64)> {
    let relative = u32::from_le_bytes(record[8..12].try_into().unwrap()) as u64;
    let len = u32::from_le_bytes(record[12..16].try_into().unwrap()) as u64;
    let first = base.checked_add(relative)?;
    (matches!(record[0], 0 | 0x80)
        && record[4] != 0
        && relative != 0
        && len != 0
        && first.checked_add(len)? <= end)
        .then_some((record[4], first, len))
}
fn extended(kind: u8) -> bool {
    matches!(kind, 0x05 | 0x0f | 0x85)
}
fn logical_partitions(
    disk: &dyn SectorReader,
    base: u64,
    len: u64,
) -> alloc::vec::Vec<(usize, u64, u64)> {
    let end = base + len;
    let mut seen = alloc::collections::BTreeSet::new();
    let mut ranges = alloc::vec::Vec::new();
    let mut ebr = base;
    while seen.len() < 128 && seen.insert(ebr) {
        let mut bytes = [0; 512];
        if disk.read_sector(ebr, &mut bytes).is_err() || bytes[510..] != [85, 170] {
            break;
        }
        if let Some((kind, start, len)) = mbr_entry(&bytes[446..462], ebr, end)
            && !extended(kind)
        {
            ranges.push((4 + seen.len(), start, len));
        }
        let Some((kind, next, _)) = mbr_entry(&bytes[462..478], base, end) else {
            break;
        };
        if !extended(kind) {
            break;
        }
        ebr = next;
    }
    ranges
}
/// Enumerate primary and logical MBR partitions or GPT partitions in table order, or one unpartitioned disk.
pub fn candidates(disk: Arc<dyn SectorReader>, sector: &[u8; 512]) -> alloc::vec::Vec<Candidate> {
    use alloc::{vec, vec::Vec};
    let total = disk.sector_count();
    if disk.sector_size() != 512 {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    if sector[510..] == [85, 170] {
        if sector[450] == 0xee {
            let Ok(parts) = crate::gpt::read_indexed(total, |pos, out| {
                crate::volume::bytes(&*disk, pos, out)
                    .map_err(|_| alloc::string::String::from("disk read failed"))
            }) else {
                return Vec::new();
            };
            for (i, p) in parts {
                ranges.push((i, p.first_lba, p.last_lba - p.first_lba + 1))
            }
            if ranges.is_empty() {
                return Vec::new();
            }
        } else {
            for (i, p) in sector[446..510].chunks_exact(16).enumerate() {
                if let Some((kind, start, len)) = mbr_entry(p, 0, total) {
                    if extended(kind) {
                        ranges.extend(logical_partitions(&*disk, start, len))
                    } else {
                        ranges.push((i + 1, start, len))
                    }
                }
            }
        }
    }
    if ranges.is_empty() {
        return vec![Candidate { slot: None, disk }];
    }
    let multi = ranges.len() > 1;
    ranges
        .into_iter()
        .map(|(slot, first, count)| Candidate {
            slot: multi.then_some(slot),
            disk: Arc::new(crate::volume::Slice {
                disk: disk.clone(),
                first,
                count,
            }),
        })
        .collect()
}
