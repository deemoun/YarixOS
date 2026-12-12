//! Non-mutating readability check through the same filesystem drivers as Files.
use crate::image::Result;
use alloc::{format, string::String, vec};
use yarixos_rt::fs;

pub fn mounted(root: &str) -> Result<String> {
    let volume = fs::statfs(root).map_err(|e| format!("{root}: {e}"))?;
    let mut pending = vec![(String::from(root), 0)];
    let mut buffer = vec![0u8; 32768];
    let (mut files, mut dirs, mut bytes) = (0u64, 0u64, 0u64);
    while let Some((dir, depth)) = pending.pop() {
        dirs += 1;
        for entry in fs::read_dir(&dir).map_err(|e| format!("{dir}: {e}"))? {
            let entry = entry.map_err(|e| format!("{dir}: {e}"))?;
            if entry.name == "." || entry.name == ".." {
                continue;
            }
            let path = fs::path::join(&dir, &entry.name);
            if entry.is_dir() {
                if depth >= 128 || pending.len() >= 16384 {
                    return Err(format!("Scan limit reached at {path}"));
                }
                if fs::statfs(&path).map_err(|e| format!("{path}: {e}"))?.fs_id == volume.fs_id {
                    pending.push((path, depth + 1));
                }
            } else if entry.is_file() {
                let file = fs::File::open(&path).map_err(|e| format!("{path}: {e}"))?;
                let mut offset = 0;
                while offset < entry.size {
                    let count = (entry.size - offset).min(buffer.len() as u64) as usize;
                    let n = file
                        .read_at(&mut buffer[..count], offset)
                        .map_err(|e| format!("{path} at byte {offset}: {e}"))?;
                    if n == 0 {
                        return Err(format!("{path}: unexpected EOF at byte {offset}"));
                    }
                    offset += n as u64;
                }
                files += 1;
                bytes += offset;
            }
        }
    }
    Ok(format!(
        "{root} ({}): read {files} files, {dirs} directories and {bytes} bytes. Allocation maps and unused space were outside this scan.",
        volume.name
    ))
}

/// Validate the GPT and the filesystem metadata needed to locate each partition's root.
pub fn image(path: &str) -> Result<String> {
    use crate::image::{Slice, err, read};
    use alloc::sync::Arc;
    use yarix_fs::{Fs, MountOptions, SectorReader, gpt};
    struct View(Arc<fs::File>, u64, u64);
    impl SectorReader for View {
        fn sector_size(&self) -> usize {
            512
        }
        fn sector_count(&self) -> u64 {
            self.2
        }
        fn read_sector(&self, lba: u64, out: &mut [u8]) -> yarix_fs::Result<()> {
            if lba >= self.2 || out.len() != 512 {
                return Err(yarix_fs::Error::Invalid);
            }
            read(&self.0, (self.1 + lba) * 512, out).map_err(|_| yarix_fs::Error::Io)
        }
    }
    let file = Arc::new(fs::File::open(path).map_err(err)?);
    let size = file.metadata().map_err(err)?.len();
    let parts = gpt::read_indexed(size / 512, |pos, out| read(&file, pos, out))?;
    let mut report = String::from("Primary and backup GPT agree.");
    for (slot, p) in parts {
        let n = p.last_lba - p.first_lba + 1;
        let view = Arc::new(View(file.clone(), p.first_lba, n));
        let mut boot = [0; 512];
        view.read_sector(0, &mut boot)
            .map_err(|e| format!("Slot {slot}: {e}"))?;
        macro_rules! root {
            ($entry:expr,$name:expr) => {{
                $entry
                    .children(|_, _| true)
                    .map_err(|e| format!("Slot {slot} root directory: {e}"))?;
                format!("{} root directory verified", $name)
            }};
        }
        let detail = if p.type_guid == gpt::YARIX_DATA_TYPE {
            let mut fs = Fs::mount(
                Slice {
                    file: &file,
                    start: p.first_lba * 512,
                    len: n * 512,
                },
                MountOptions {
                    read_only: true,
                    ..Default::default()
                },
            )
            .map_err(|e| format!("Slot {slot}: {e}"))?;
            let result = fs.fsck().map_err(|e| format!("Slot {slot}: {e}"))?;
            if let Some(e) = result.errors.first() {
                return Err(format!("Slot {slot}: {e}"));
            }
            format!(
                "yarix-fs allocation and inode check passed ({} files)",
                result.files
            )
        } else if let Some(e) = yarix_fs::fat::root(view.clone(), &boot) {
            root!(e, "FAT")
        } else if let Some(e) = yarix_fs::exfat::Entry::probe(view.clone(), 0, n) {
            root!(e, "exFAT")
        } else if let Some(e) = yarix_fs::ext::Entry::probe(view.clone(), 0, n) {
            root!(e, e.filesystem_name())
        } else if let Some(e) = yarix_fs::ntfs::Entry::probe(view.clone()) {
            root!(e, "NTFS")
        } else if let Some(e) = yarix_fs::btrfs::Entry::probe(view) {
            root!(e, "Btrfs")
        } else {
            return Err(format!(
                "{report}\nSlot {slot}: unreadable, unformatted or unsupported filesystem"
            ));
        };
        report.push_str(&format!("\nSlot {slot}: {detail}"));
    }
    Ok(report)
}
