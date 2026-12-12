//! Stream a raw, restorable image from a file or a capability-authorized disk.
use crate::image::{Result, err, read};
use alloc::{format, string::String, vec};
use yarix_fs::gpt;
use yarixos_rt::{
    Handle,
    fs::{self, File},
};

pub const MODES: [&str; 3] = ["Full disk", "MBR sector", "EFI System Partition"];
enum Reader {
    Image(File),
    Disk(u32, u32, usize),
}
impl Reader {
    fn read(&self, at: u64, out: &mut [u8]) -> Result<()> {
        match self {
            Self::Image(f) => read(f, at, out),
            Self::Disk(handle, index, bs) => {
                if !at.is_multiple_of(*bs as u64) || !out.len().is_multiple_of(*bs) {
                    return Err("Unaligned disk read".into());
                }
                let mut lba = at / *bs as u64;
                // Keep the single-CPU USB driver responsive between synchronous reads.
                let max = if index & 0x8000_0000 != 0 { 4096 } else { 65536 };
                for chunk in out.chunks_mut(max) {
                    yarixos_rt::sys::disk_read(*handle, *index, lba, chunk).map_err(err)?;
                    lba += (chunk.len() / bs) as u64;
                }
                Ok(())
            }
        }
    }
}

pub fn copy(source: &str, dest: &str, mode: usize, cap: Option<&Handle>) -> Result<String> {
    let parent = fs::path::parent(dest)
        .filter(|s| !s.is_empty())
        .unwrap_or(".");
    let target = fs::statfs(parent).map_err(err)?;
    let (reader, total, bs) = if let Some(id) = source.strip_prefix("disk:") {
        let index: u32 = id.parse().map_err(|_| "Invalid disk index")?;
        let cap =
            cap.ok_or("Launch Disk Partitioner from the desktop menu to read a physical disk")?;
        let nodes = yarixos_rt::sysinfo::hardware_nodes().map_err(err)?;
        let dev = nodes
            .iter()
            .find(|n| n.device.category == yarixos_rt::abi::hardware::DISK && n.id as u32 == index)
            .ok_or("Disk is no longer available")?
            .device;
        let bs = dev.first as usize;
        if !(512..=4096).contains(&bs) || !bs.is_power_of_two() {
            return Err("Unsupported disk sector size".into());
        }
        let name = core::str::from_utf8(dev.name.split(|v| *v == 0).next().unwrap_or_default())
            .unwrap_or("");
        // /data is a whole disk on x86 and may be a registered GPT slice on ARM.
        if mode == 0
            && fs::statfs("/data").ok().is_some_and(|s| {
                s.fs_id == target.fs_id
                    && ((cfg!(target_arch = "x86_64") && index == 0)
                        || s.name.strip_prefix("yarix-fs ").is_some_and(|d| {
                            d.strip_prefix(name)
                                .is_some_and(|rest| rest.bytes().all(|c| c.is_ascii_digit()))
                        }))
            })
        {
            return Err("Choose a destination on another volume for a full disk backup".into());
        }
        if fs::statfs("/data").is_ok() { fs::sync().map_err(err)?; }
        (
            Reader::Disk(cap.raw(), index, bs),
            dev.blocks.checked_mul(bs as u64).ok_or("Disk too large")?,
            bs,
        )
    } else {
        let f = File::open(source).map_err(err)?;
        let m = f.metadata().map_err(err)?;
        if m.is_dir() {
            return Err("Choose a disk image file".into());
        }
        (Reader::Image(f), m.len(), 512)
    };
    let (start, len) = match mode {
        0 if total > 0 => (0, total),
        1 if total >= bs as u64 => (0, 512),
        2 if bs == 512 => {
            let mut sector = [0; 512];
            reader.read(0, &mut sector)?;
            if sector[510..] != [0x55, 0xaa] {
                return Err("No MBR or GPT signature".into());
            }
            let entries = &sector[446..510];
            let ranges: alloc::vec::Vec<(u64, u64)> =
                if entries.chunks_exact(16).any(|e| e[4] == 0xee) {
                    gpt::read_at(total / 512, |off, b| reader.read(off, b))?
                        .into_iter()
                        .filter(|p| p.type_guid == gpt::ESP_TYPE)
                        .map(|p| (p.first_lba, p.last_lba - p.first_lba + 1))
                        .collect()
                } else {
                    entries
                        .chunks_exact(16)
                        .filter(|e| e[4] == 0xef)
                        .map(|e| {
                            (
                                u32::from_le_bytes(e[8..12].try_into().unwrap()) as u64,
                                u32::from_le_bytes(e[12..16].try_into().unwrap()) as u64,
                            )
                        })
                        .collect()
                };
            let (lba, count) = match ranges.as_slice() {
                [range] => *range,
                [] => return Err("No EFI System Partition found".into()),
                _ => {
                    return Err(
                        "Multiple EFI System Partitions found; choose a full disk backup".into(),
                    );
                }
            };
            if lba == 0 || count == 0 || lba.checked_add(count).is_none_or(|v| v > total / 512) {
                return Err("EFI partition exceeds disk bounds".into());
            }
            (lba * 512, count * 512)
        }
        _ => return Err("Unsupported backup mode or source geometry".into()),
    };
    if target.total_blocks > 0 && target.avail_bytes() < len {
        return Err("Insufficient space on the destination volume".into());
    }
    let mut buf = vec![0; 65536];
    // Verify source access before creating the destination.
    let first = if mode == 1 {
        bs
    } else {
        len.min(65536) as usize
    };
    reader.read(start, &mut buf[..first])?;
    let out = File::create_new(dest).map_err(err)?;
    let result = (|| {
        let mut done = len.min(first as u64);
        out.write_all(&buf[..done as usize]).map_err(err)?;
        while done < len {
            let n = (len - done).min(buf.len() as u64) as usize;
            reader.read(start + done, &mut buf[..n])?;
            out.write_all(&buf[..n]).map_err(err)?;
            done += n as u64;
        }
        out.sync_all().map_err(err)?;
        Ok(format!("Saved {len} bytes to {dest}"))
    })();
    drop(out);
    if result.is_err() {
        fs::remove_file(dest)
            .map_err(|e| format!("Backup failed; incomplete file at {dest}: {e}"))?;
    }
    result
}
