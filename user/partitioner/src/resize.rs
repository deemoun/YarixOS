//! Stage and verify an offline resize in a new image. Preserve GPT slots, flags and IDs.
use crate::image::{Result, Slice, err, read};
use alloc::{format, string::String, vec};
use yarix_fs::{Fs, MountOptions, gpt};
use yarixos_rt::fs::{self, File};

fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn u64at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

pub fn copy(source: &str, dest: &str, slot: usize, mib: u64) -> Result<String> {
    let input = File::open(source).map_err(err)?;
    let bytes = input.metadata().map_err(err)?.len();
    if bytes % 512 != 0 {
        return Err("Image size is not sector aligned".into());
    }
    let sectors = bytes / 512;
    let parts = gpt::read_indexed(sectors, |at, b| read(&input, at, b))?;
    let (_, p) = parts
        .iter()
        .find(|(n, _)| *n == slot)
        .ok_or("Unknown GPT slot")?;
    let count = mib
        .checked_mul(2048)
        .filter(|n| *n > 0)
        .ok_or("Invalid size")?;
    let last = p.first_lba.checked_add(count - 1).ok_or("Invalid size")?;
    let mut header = [0; 512];
    read(&input, 512, &mut header)?;
    let limit = parts
        .iter()
        .filter(|(_, q)| q.first_lba > p.first_lba)
        .map(|(_, q)| q.first_lba - 1)
        .min()
        .unwrap_or(u64at(&header, 48));
    if last > limit {
        return Err("Insufficient adjacent unallocated space".into());
    }
    let start = p.first_lba * 512;
    let old_len = (p.last_lba - p.first_lba + 1) * 512;
    let new_len = count * 512;
    let original = Slice {
        file: &input,
        start,
        len: old_len,
    };
    let mut original = Fs::mount(
        original,
        MountOptions {
            read_only: true,
            ..Default::default()
        },
    )
    .map_err(|_| String::from("Resize requires a valid yarix-fs filesystem"))?;
    if !original.fsck().map_err(|e| format!("{e}"))?.is_clean() {
        return Err("Filesystem check failed before resize".into());
    }
    drop(original);
    let out = File::create_new(dest).map_err(err)?;
    let result = (|| {
        let mut buf = vec![0; 65536];
        let mut pos = 0;
        while pos < bytes {
            let n = (bytes - pos).min(buf.len() as u64) as usize;
            read(&input, pos, &mut buf[..n])?;
            out.write_all_at(&buf[..n], pos).map_err(err)?;
            pos += n as u64;
        }
        if gpt::read_indexed(sectors, |at, b| read(&out, at, b))? != parts {
            return Err("Source partition table changed during copy".into());
        }
        let mut volume = Fs::mount(
            Slice {
                file: &out,
                start,
                len: old_len.max(new_len),
            },
            Default::default(),
        )
        .map_err(|e| format!("{e}"))?;
        volume.resize(new_len / 4096).map_err(|e| {
            format!(
                "Cannot resize yarix-fs: {e} (the tail must be free and the bitmap layout must fit)"
            )
        })?;
        drop(volume);
        for lba in [sectors - 1, 1] {
            read(&out, lba * 512, &mut header)?;
            let width = u32at(&header, 84) as usize;
            let mut table = vec![0; u32at(&header, 80) as usize * width];
            let table_pos = u64at(&header, 72) * 512;
            read(&out, table_pos, &mut table)?;
            let end = (slot - 1) * width + 40;
            table[end..end + 8].copy_from_slice(&last.to_le_bytes());
            header[88..92].copy_from_slice(&gpt::crc32(&table).to_le_bytes());
            header[16..20].fill(0);
            let crc = gpt::crc32(&header[..u32at(&header, 12) as usize]);
            header[16..20].copy_from_slice(&crc.to_le_bytes());
            out.write_all_at(&table, table_pos).map_err(err)?;
            out.write_all_at(&header, lba * 512).map_err(err)?;
        }
        out.sync_all().map_err(err)?;
        let mut expected = parts.clone();
        expected
            .iter_mut()
            .find(|(i, _)| *i == slot)
            .unwrap()
            .1
            .last_lba = last;
        if gpt::read_indexed(sectors, |at, b| read(&out, at, b))? != expected {
            return Err("GPT verification failed".into());
        }
        let mut reopened = Fs::mount(
            Slice {
                file: &out,
                start,
                len: new_len,
            },
            MountOptions {
                read_only: true,
                ..Default::default()
            },
        )
        .map_err(|e| format!("{e}"))?;
        if reopened.statfs().total_blocks != new_len / 4096
            || !reopened.fsck().map_err(|e| format!("{e}"))?.is_clean()
        {
            return Err("Resized filesystem failed verification".into());
        }
        Ok(format!("Verified partition {slot} at {mib} MiB in {dest}"))
    })();
    drop(out);
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

/// Publish the verified image by same-directory rename on the guest's transactional filesystem.
pub fn apply(path: &str, slot: usize, mib: u64) -> Result<String> {
    let volume = fs::statfs(path).map_err(err)?;
    if volume.read_only() || !volume.name.starts_with("yarix-fs") {
        return Err("Apply requires an offline image on writable yarix-fs storage".into());
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(err)?;
    let original = file.metadata().map_err(err)?;
    if !original.is_file() || original.nlink > 1 {
        return Err("Choose a regular image with a single directory entry".into());
    }
    let staging = format!("{path}.resize-tmp");
    copy(path, &staging, slot, mib)?;
    let publish = (|| -> Result<()> {
        if fs::metadata(path).map_err(err)? != original {
            return Err("Source image changed during resize".into());
        }
        fs::chmod(&staging, original.mode & 0o777).map_err(err)?;
        fs::rename(&staging, path).map_err(err)
    })();
    if let Err(e) = publish {
        let _ = fs::remove_file(&staging);
        return Err(e);
    }
    fs::sync().map_err(|e| format!("Resize applied, but storage sync failed: {e}"))?;
    Ok(format!("Applied and verified partition {slot} at {mib} MiB in {path}"))
}
