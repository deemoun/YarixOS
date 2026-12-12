//! Read-only foreign filesystems on registered block disks.
use crate::{
    drivers::block,
    fs::{self, FileSystem, Node},
    object::{Error, KResult},
};
use alloc::sync::Arc;
use yarix_fs::SectorReader;
use yarixos_abi::{
    DirEntry,
    fs::{KIND_DIR, KIND_FILE},
};

#[path = "readonly_nodes.rs"]
mod readonly_nodes;
pub(crate) use readonly_nodes::volumes;

use core::sync::atomic::{AtomicBool, Ordering};
struct Reader(Arc<dyn block::BlockDevice>, Arc<AtomicBool>);
impl SectorReader for Reader {
    fn sector_size(&self) -> usize {
        self.0.block_size()
    }
    fn sector_count(&self) -> u64 {
        self.0.num_blocks()
    }
    fn read_sector(&self, lba: u64, out: &mut [u8]) -> yarix_fs::Result<()> {
        if !self.1.load(Ordering::Acquire) {
            return Err(yarix_fs::Error::Io);
        }
        self.0
            .read_blocks(lba, out)
            .map_err(|_| yarix_fs::Error::Io)
    }
}
struct Mount(Arc<dyn Node>, &'static str, u64, Option<Arc<AtomicBool>>);
impl FileSystem for Mount {
    fn media_attachment(&self) -> Option<&Arc<AtomicBool>> {
        self.3.as_ref()
    }
    fn root(&self) -> Arc<dyn Node> {
        self.0.clone()
    }
    fn name(&self) -> &str {
        self.1
    }
    fn statfs(&self) -> KResult<yarixos_abi::StatFs> {
        let mut st = yarixos_abi::StatFs {
            block_size: 512,
            total_blocks: self.2,
            flags: yarixos_abi::fs::FLAG_READ_ONLY,
            ..Default::default()
        };
        fs::put_name(&mut st.name, self.1);
        Ok(st)
    }
    fn read_only(&self) -> bool {
        true
    }
}
// The VFS adds the names of child mounts to this directory during readdir.
struct MediaDirectory;
impl Node for MediaDirectory {
    fn kind(&self) -> u32 {
        KIND_DIR
    }
    fn size(&self) -> u64 {
        0
    }
    fn lookup(&self, _: &str) -> KResult<Arc<dyn Node>> {
        Err(Error::NOT_FOUND)
    }
    fn readdir(&self, cookie: u64, _: &mut [DirEntry]) -> KResult<(usize, u64)> {
        Ok((0, cookie))
    }
}
pub(super) fn mount_disks() {
    for device in block::devices() {
        mount_device(device);
    }
}
fn mount_device(device: Arc<dyn block::BlockDevice>) {
    let path = alloc::format!("/media/{}", device.name());
    let attached = Arc::new(AtomicBool::new(true));
    let disk = Arc::new(Reader(device, attached.clone()));
    let mut sector = [0; 512];
    if disk.sector_size() != 512 || disk.read_sector(0, &mut sector).is_err() {
        return;
    }
    for v in volumes(disk, &sector) {
        let path = match v.slot {
            Some(n) => alloc::format!("{path}p{n}"),
            None => path.clone(),
        };
        let mount = Mount(v.root, v.label, v.sectors, Some(attached.clone()));
        if !super::MOUNTS.lock().iter().any(|m| m.path == "/media") {
            if let Err(e) = fs::mount(
                "/media",
                Arc::new(Mount(Arc::new(MediaDirectory), "Media", 0, None)),
            ) {
                crate::warn!("fs: mount /media: {:?}", e);
                return;
            }
        }
        if let Err(e) = fs::mount(&path, Arc::new(mount)) {
            crate::warn!("fs: mount {}: {:?}", path, e)
        }
    }
}

pub(super) static MAINTENANCE: super::fairlock::FairMutex<()> = super::fairlock::FairMutex::new(());
pub fn resize(index: usize, slot: usize, mib: u64, token: u64) -> KResult<u64> {
    let _exclusive = MAINTENANCE.lock();
    let dev = block::devices()
        .get(index)
        .cloned()
        .ok_or(Error::NOT_FOUND)?;
    let name = dev.name();
    if name.len() != 3 || !name.starts_with("vd") || !name.as_bytes()[2].is_ascii_lowercase() {
        return Err(Error::UNSUPPORTED);
    }
    if super::MOUNTS.lock().iter().any(|m| {
        m.protect
            && m.fs
                .name()
                .strip_prefix("yarix-fs ")
                .and_then(|n| n.strip_prefix(name))
                .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
    }) {
        return Err(Error::ACCESS);
    }
    let disk = super::disk::KDev(dev.clone());
    let preview = yarix_fs::resize::physical(&disk, slot, mib, 0).map_err(super::disk::map_err)?;
    if token == 0 {
        return Ok(preview);
    }
    if token != preview {
        return Err(Error::INVALID);
    }
    let base = alloc::format!("/media/{name}");
    super::MOUNTS.lock().retain(|m| {
        let matches = m.path.strip_prefix(&base).is_some_and(|s| {
            s.is_empty()
                || s.strip_prefix('p')
                    .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
        });
        if matches && let Some(flag) = m.fs.media_attachment() {
            flag.store(false, Ordering::Release);
            return false;
        }
        true
    });
    let result = yarix_fs::resize::physical(&disk, slot, mib, token).map_err(super::disk::map_err);
    if result.is_ok()
        && let Some(alias) = block::find(&alloc::format!("{name}{slot}"))
    {
        alias.update_partition_length(mib * 2048);
    }
    crate::drivers::partition::refresh_inventory(dev.clone(), index as u32);
    mount_device(dev);
    result
}
