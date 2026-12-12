//! Probe read-only filesystems on USB disks and optical media.
use super::{Arc, Disk, Node};
use yarix_fs::SectorReader;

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
pub(super) fn optical(disk: &Arc<Disk>) -> Option<Arc<dyn Node>> {
    yarix_fs::iso9660::Entry::probe(disk.clone()).map(|n| Arc::new(n) as _)
}
