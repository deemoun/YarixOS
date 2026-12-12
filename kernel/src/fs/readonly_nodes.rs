//! VFS node adapters shared by the removable filesystem readers.
use super::{Arc, DirEntry, Error, KIND_DIR, KIND_FILE, KResult, Node, fs};
fn convert<T>(r: yarix_fs::Result<T>) -> KResult<T> {
    r.map_err(|e| match e {
        yarix_fs::Error::Unsupported => Error::UNSUPPORTED,
        yarix_fs::Error::NotDir => Error::NOT_DIR,
        yarix_fs::Error::IsDir => Error::IS_DIR,
        yarix_fs::Error::NotFound => Error::NOT_FOUND,
        _ => Error::IO,
    })
}
macro_rules! node_impl {
    ($entry:ty) => {
        impl Node for $entry {
            fn kind(&self) -> u32 {
                if self.is_dir() { KIND_DIR } else { KIND_FILE }
            }
            fn size(&self) -> u64 {
                <$entry>::size(self)
            }
            fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>> {
                Ok(Arc::new(convert(<$entry>::lookup(self, name))?))
            }
            fn read_at(&self, offset: u64, out: &mut [u8]) -> KResult<usize> {
                convert(<$entry>::read_at(self, offset, out))
            }
            fn readdir(&self, cookie: u64, out: &mut [DirEntry]) -> KResult<(usize, u64)> {
                if out.is_empty() {
                    return Ok((0, cookie));
                }
                let mut pos = 0;
                let mut count = 0;
                convert(self.children(|name, e| {
                    pos += 1;
                    if pos > cookie {
                        out[count] = fs::dirent(name, e.kind(), e.size(), 0);
                        count += 1
                    }
                    count < out.len()
                }))?;
                Ok((count, cookie + count as u64))
            }
        }
    };
}
node_impl!(yarix_fs::btrfs::Entry);
node_impl!(yarix_fs::ntfs::Entry);
node_impl!(yarix_fs::fat::Entry);
node_impl!(yarix_fs::ext::Entry);
node_impl!(yarix_fs::exfat::Entry);
node_impl!(yarix_fs::iso9660::Entry);

pub(crate) struct Mounted {
    pub root: Arc<dyn Node>,
    pub label: &'static str,
    pub slot: Option<usize>,
    pub sectors: u64,
}
pub(crate) fn volumes(
    disk: Arc<dyn yarix_fs::SectorReader>,
    sector: &[u8; 512],
) -> alloc::vec::Vec<Mounted> {
    yarix_fs::partitions::candidates(disk, sector)
        .into_iter()
        .filter_map(|part| {
            let disk = part.disk;
            let mut boot = [0; 512];
            disk.read_sector(0, &mut boot).ok()?;
            let sectors = disk.sector_count();
            let (root, label): (Arc<dyn Node>, _) =
                if let Some(e) = yarix_fs::fat::root(disk.clone(), &boot) {
                    (Arc::new(e), "FAT")
                } else if let Some(e) = yarix_fs::ntfs::Entry::probe(disk.clone()) {
                    (Arc::new(e), "NTFS")
                } else if let Some(e) = yarix_fs::exfat::Entry::probe(disk.clone(), 0, sectors) {
                    (Arc::new(e), "exFAT")
                } else if let Some(e) = yarix_fs::ext::Entry::probe(disk.clone(), 0, sectors) {
                    let label = e.filesystem_name();
                    (Arc::new(e), label)
                } else {
                    (Arc::new(yarix_fs::btrfs::Entry::probe(disk)?), "Btrfs")
                };
            Some(Mounted {
                root,
                label,
                slot: part.slot,
                sectors,
            })
        })
        .collect()
}
