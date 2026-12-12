//! Translate a FAT directory entry into the kernel port's file interface.
use super::{Arc, DirEntry, Disk, Error, KIND_DIR, KIND_FILE, KResult, Node, fs};
use yarix_fs::{SectorReader, fat::Entry};

impl SectorReader for Disk {
    fn sector_count(&self) -> u64 {
        self.blocks
    }
    fn sector_size(&self) -> usize {
        self.block_size
    }
    fn read_sector(&self, lba: u64, out: &mut [u8]) -> yarix_fs::Result<()> {
        self.sector(lba, out).map_err(|_| yarix_fs::Error::Io)
    }
}
pub(super) fn probe(disk: &Arc<Disk>, sector: &[u8; 512]) -> Option<Arc<dyn Node>> {
    yarix_fs::fat::probe(disk.clone(), sector).map(|entry| Arc::new(entry) as _)
}
fn convert<T>(r: yarix_fs::Result<T>) -> KResult<T> {
    r.map_err(|e| match e {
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
node_impl!(Entry);
node_impl!(yarix_fs::iso9660::Entry);
pub(super) fn optical(disk: &Arc<Disk>) -> Option<Arc<dyn Node>> {
    yarix_fs::iso9660::Entry::probe(disk.clone()).map(|n| Arc::new(n) as _)
}
