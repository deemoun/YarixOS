//! A single writable data volume. Probe existing yarix-fs media; formatting is a host operation.
#[path = "data_partition.rs"]
mod data_partition;
use super::{
    memory,
    virtio::{self, Device, Queue},
};
use alloc::{string::String, vec::Vec};
use core::cell::{RefCell, UnsafeCell};
use yarix_fs::{BlockDevice, Error, Fs, MountOptions};
struct Blk {
    dev: &'static Device,
    queue: RefCell<Queue>,
    buf: usize,
    hdr: usize,
    sectors: u64,
    discard_max: u32,
    ro: bool,
    failed: core::cell::Cell<bool>,
}
impl Blk {
    fn new() -> Option<Self> {
        let dev = virtio::block()?;
        if dev.config_len() < 8 {
            return None;
        }
        let features = dev.begin((1 << 5) | (1 << 9) | (1 << 13))?;
        let queue = dev.queue(0)?;
        let sectors = dev.config(0, 4) as u64 | ((dev.config(4, 4) as u64) << 32);
        dev.enable();
        Some(Self {
            dev,
            queue: RefCell::new(queue),
            buf: memory::pages(0),
            hdr: memory::pages(0),
            sectors,
            discard_max: if features & (1 << 13) != 0 && dev.config_len() >= 48 && dev.config(40, 4) > 0 {
                dev.config(36, 4)
            } else {
                0
            },
            ro: features & (1 << 5) != 0 || features & (1 << 9) == 0,
            failed: false.into(),
        })
    }
    fn request(&self, op: u32, lba: u64, len: usize) -> yarix_fs::Result<()> {
        if self.failed.get()
            || (!len.is_multiple_of(512) && !(op == 11 && len == 16))
            || len > 4096
            || lba
                .checked_add((len / 512) as u64)
                .is_none_or(|end| end > self.sectors)
        {
            return Err(Error::Io);
        }
        let mut q = self.queue.borrow_mut();
        // SAFETY: one request at a time owns both exclusively allocated DMA pages.
        unsafe {
            (self.hdr as *mut u32).write_volatile(op);
            ((self.hdr + 8) as *mut u64).write_volatile(lba);
            ((self.hdr + 16) as *mut u8).write_volatile(255);
        }
        q.desc(0, self.hdr, 16, 1, if len == 0 { 2 } else { 1 });
        if len != 0 {
            q.desc(1, self.buf, len, if op == 0 { 3 } else { 1 }, 2);
        }
        q.desc(2, self.hdr + 16, 1, 2, 0);
        q.submit(self.dev, 0);
        if !q.wait() {
            self.failed.set(true);
            return Err(Error::Io);
        }
        // SAFETY: a used-ring completion transfers the status byte back to the CPU.
        if unsafe { ((self.hdr + 16) as *const u8).read_volatile() } != 0 {
            return Err(Error::Io);
        }
        Ok(())
    }
}
impl BlockDevice for Blk {
    fn block_size(&self) -> usize {
        512
    }
    fn num_blocks(&self) -> u64 {
        self.sectors
    }
    fn read_only(&self) -> bool {
        self.ro
    }
    fn read_blocks(&self, lba: u64, out: &mut [u8]) -> yarix_fs::Result<()> {
        for (i, chunk) in out.chunks_mut(4096).enumerate() {
            self.request(0, lba + i as u64 * 8, chunk.len())?;
            // SAFETY: completed device read into the page, disjoint bounded destination.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    self.buf as *const u8,
                    chunk.as_mut_ptr(),
                    chunk.len(),
                );
            }
        }
        Ok(())
    }
    fn write_blocks(&self, lba: u64, input: &[u8]) -> yarix_fs::Result<()> {
        if self.ro {
            return Err(Error::ReadOnly);
        }
        if self.failed.get() {
            return Err(Error::Io);
        }
        for (i, chunk) in input.chunks(4096).enumerate() {
            // SAFETY: the bounce page is idle before each serialized request.
            unsafe {
                core::ptr::copy_nonoverlapping(chunk.as_ptr(), self.buf as *mut u8, chunk.len());
            }
            self.request(1, lba + i as u64 * 8, chunk.len())?;
        }
        Ok(())
    }
    fn discard(&self, mut lba: u64, mut n: u64) -> yarix_fs::Result<()> {
        if self.ro {
            return Err(Error::ReadOnly);
        }
        if self.discard_max == 0 {
            return Err(Error::Unsupported);
        }
        if self.failed.get() || lba.checked_add(n).is_none_or(|end| end > self.sectors) {
            return Err(Error::Io);
        }
        while n > 0 {
            let chunk = n.min(self.discard_max as u64);
            // SAFETY: serialized requests own the aligned bounce page until completion.
            // The high 32 bits of chunk encode zero flags on little endian x86.
            unsafe {
                (self.buf as *mut u64).write_volatile(lba);
                ((self.buf + 8) as *mut u64).write_volatile(chunk);
            }
            self.request(11, 0, 16)?;
            n -= chunk;
            lba += chunk;
        }
        Ok(())
    }
    fn flush(&self) -> yarix_fs::Result<()> {
        if self.ro {
            Ok(())
        } else {
            self.request(4, 0, 0)
        }
    }
}
struct RawDisk(UnsafeCell<Option<&'static dyn BlockDevice>>);
// SAFETY: the native x86 kernel serializes boot and disk syscalls on one CPU.
unsafe impl Sync for RawDisk {}
static RAW: RawDisk = RawDisk(UnsafeCell::new(None));
pub fn backup_read(index: usize, lba: u64, buf: &mut [u8]) -> Result<(), i64> {
    use yarixos_abi::err;
    if index & 0x8000_0000 != 0 { return crate::removable::backup_read(index & 0x7fff_ffff, lba, buf); }
    if index != 0 { return Err(err::UNSUPPORTED); }
    // SAFETY: boot installs the device permanently before starting userspace.
    let dev = unsafe { *RAW.0.get() }.ok_or(err::NOT_FOUND)?;
    let bs = dev.block_size();
    if !buf.len().is_multiple_of(bs) || lba.checked_add((buf.len()/bs) as u64).is_none_or(|end| end > dev.num_blocks()) {
        return Err(err::INVALID);
    }
    dev.read_blocks(lba,buf).map_err(errno)
}
struct Volume(UnsafeCell<Option<Fs<alloc::boxed::Box<dyn BlockDevice>>>>);
// SAFETY: this single-CPU bootstrap only accesses the volume from masked syscall
// and boot contexts. Interrupt handlers acknowledge hardware and never enter the filesystem.
unsafe impl Sync for Volume {}
static VOLUME: Volume = Volume(UnsafeCell::new(None));
static DEVICE:crate::once::Once<yarixos_abi::hardware::Node>=crate::once::Once::new();
struct PartitionInventory(RefCell<Vec<yarixos_abi::hardware::Node>>);
// SAFETY: initialized at boot and accessed only by serialized syscalls with interrupts masked.
unsafe impl Sync for PartitionInventory {}
static PARTITIONS: PartitionInventory = PartitionInventory(RefCell::new(Vec::new()));
pub fn partitions() -> Vec<yarixos_abi::hardware::Node> {
    PARTITIONS.0.borrow().clone()
}
pub fn resize(index: usize, slot: usize, mib: u64, token: u64) -> Result<u64, i64> {
    use yarixos_abi::err;
    if index & 0x8000_0000 != 0 {
        return crate::removable::resize(index & 0x7fff_ffff, slot, mib, token);
    }
    if index != 0 {
        return Err(err::NOT_FOUND);
    }
    // SAFETY: the syscall runs exclusively on the boot CPU. RAW remains valid for its lifetime.
    let disk = unsafe {
        if (*VOLUME.0.get()).is_some() {
            return Err(err::ACCESS);
        }
        (*RAW.0.get()).ok_or(err::NOT_FOUND)?
    };
    let result = yarix_fs::resize::physical(disk, slot, mib, token).map_err(errno);
    if token != 0 {
        *PARTITIONS.0.borrow_mut() = crate::storage_inventory::partitions(disk, 0);
    }
    result
}
pub fn device()->Option<yarixos_abi::hardware::Node>{DEVICE.get().copied()}
pub fn mount() {
    if super::platform::try_mode() {
        let ram = yarix_fs::MemDevice::new(8 << 20);
        yarix_fs::format(&ram, &Default::default()).expect("format temporary RAM volume");
        let dev: alloc::boxed::Box<dyn BlockDevice> = alloc::boxed::Box::new(ram);
        let fs = Fs::mount(dev, MountOptions { clock: Some(alloc::boxed::Box::new(crate::tasks::file_time_ns)), ..Default::default() }).expect("mount temporary RAM volume");
        // SAFETY: boot CPU installs the sole data volume before starting userspace.
        unsafe { *VOLUME.0.get() = Some(fs); }
        crate::console::output(b"Try YarixOS: temporary /data in RAM; persistent disks skipped\n");
        return;
    }
    let dev = Blk::new()
        .map(|d| {let parent=d.dev.bdf();(alloc::boxed::Box::new(d) as alloc::boxed::Box<dyn BlockDevice>,Some(parent),"virtio-blk")})
        .or_else(|| super::ahci::Disk::new().map(|d| (alloc::boxed::Box::new(d) as _,super::ahci::bdf(),"SATA AHCI")))
        .or_else(|| super::nvme::Disk::new().map(|d| (alloc::boxed::Box::new(d) as _,super::nvme::bdf(),"NVMe")));
    if let Some((dev,parent,driver)) = dev {
        use yarixos_abi::hardware as hw;
        let mut disk=hw::Device{category:hw::DISK,first:dev.block_size() as u32,second:dev.read_only() as u32,blocks:dev.num_blocks(),..hw::Device::EMPTY};
        disk.name[..driver.len()].copy_from_slice(driver.as_bytes());
        let mut node=hw::Node::new(disk,0,hw::BUS_PCI,hw::BOUND,driver);
        if let Some(bdf)=parent {node.parent=((hw::PCI as u64)<<32)|bdf as u64;}
        let _=DEVICE.set(node);
        *PARTITIONS.0.borrow_mut()=crate::storage_inventory::partitions(&*dev,0);
        crate::warn!("data disk: {} sectors", dev.num_blocks());
        let options = MountOptions {read_only: super::platform::recovery(), clock: Some(alloc::boxed::Box::new(crate::tasks::file_time_ns)), ..Default::default()};
        let dev: &'static dyn BlockDevice = alloc::boxed::Box::leak(dev);
        // SAFETY: boot owns this slot until userspace starts.
        unsafe { *RAW.0.get() = Some(dev); }
        match data_partition::data_device(dev).and_then(|data|Fs::mount(data, options)) {
            Ok(fs) => {
                if fs.is_read_only() { crate::console::output(b"Read-only /data recovery\n"); }
                if !fs.data_checksums() { crate::warn!("legacy /data: no data checksums"); }
                // SAFETY: one-time installation before init starts.
                unsafe {
                    *VOLUME.0.get() = Some(fs);
                }
                MOUNTED.store(true,Ordering::Release);
                crate::bootlog::append(b"Mounted /data\n");
                crate::warn!("mounted yarix-fs at /data");
            }
            Err(e) => crate::warn!("data disk: /data not mounted: {e}"),
        }
    }
}
pub(super) fn errno(e: Error) -> i64 {
    use yarixos_abi::err::*;
    match e {
        Error::Access => ACCESS,
        Error::NotFound => NOT_FOUND,
        Error::Exists => ALREADY_EXISTS,
        Error::NotDir => NOT_DIR,
        Error::IsDir => IS_DIR,
        Error::NoSpace => NO_SPACE,
        Error::Unsupported => UNSUPPORTED,
        Error::ReadOnly => READ_ONLY,
        Error::NotEmpty => NOT_EMPTY,
        Error::Invalid | Error::InvalidName => INVALID,
        _ => IO,
    }
}
pub fn path(raw: &[u8]) -> Result<Option<String>, i64> {
    let path = core::str::from_utf8(raw).map_err(|_| yarixos_abi::err::INVALID)?;
    let mut parts = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(name),
        }
    }
    if parts.first() != Some(&"data") {
        return Ok(None);
    }
    if parts.get(1) == Some(&".secrets") {
        return Err(yarixos_abi::err::ACCESS);
    }
    Ok(Some(alloc::format!("/{}", parts[1..].join("/"))))
}
fn with<T>(
    f: impl FnOnce(&mut Fs<alloc::boxed::Box<dyn BlockDevice>>) -> yarix_fs::Result<T>,
) -> Result<T, i64> {
    if FS_BUSY.swap(true,Ordering::Acquire){return Err(yarixos_abi::err::BUSY)}
    // SAFETY: no reentrancy; IRQ handlers do not access the mounted FS.
    let volume = unsafe { &mut *VOLUME.0.get() };
    let result = volume.as_mut().map(|fs| fs.as_user(ACTOR.load(Ordering::Relaxed), f));
    if let Some(fs) = volume.as_ref()
        && (fs.is_poisoned() || fs.data_fault().is_some()
            || (!fs.is_read_only() && matches!(result, Some(Err(Error::Corrupt | Error::Io)))))
    {
        DATA_ERROR.store(true, Ordering::Release);
        crate::warn!("/data failure {:?}, reopening read-only", fs.data_fault());
        crate::bootlog::append(b"/data error: reopening read-only\n");
        let dev = volume.take().unwrap().into_device();
        *volume = Fs::mount(dev, MountOptions { read_only:true, ..Default::default() }).ok();
    }
    FS_BUSY.store(false,Ordering::Release);
    result.ok_or(yarixos_abi::err::NOT_FOUND)?.map_err(errno)
}
pub fn account(uid: u32, change: Option<&[u8]>) -> Result<[u8; 48], i64> {
    with(|fs| crate::accounts::record(fs, uid, change))
}
pub fn snapshot(request: &str, updater: bool) -> Result<Vec<u8>, i64> {
    with(|fs| fs.snapshot_request(request, super::platform::recovery(), updater))
}

pub fn scrub(cursor: &mut yarix_fs::Scrub) -> bool {
    match with(|fs| if fs.data_checksums() {fs.scrub_step(cursor)} else {Ok(true)}) {
        Ok(done) => done,
        Err(e) => {
            crate::warn!("scrub stopped after {} blocks: {}", cursor.blocks, e);
            true
        }
    }
}
pub fn sync() -> Result<(), i64> {
    with(|fs| fs.sync())
}
/// Authorize and read one executable under the same filesystem lock.
pub fn executable(path: &str) -> Result<Vec<u8>, i64> {
    with(|fs| {
        let ino = fs.resolve(path)?;
        fs.access(ino, 1)?;
        let st = fs.stat(ino)?;
        if st.kind != yarix_fs::Kind::File {
            return Err(Error::Access);
        }
        if st.size > 64 << 20 {
            return Err(Error::FileTooLarge);
        }
        let len = st.size as usize;
        let mut buf = Vec::new();
        buf.try_reserve_exact(len).map_err(|_| Error::FileTooLarge)?;
        buf.resize(len, 0);
        if fs.read_at(ino, 0, &mut buf)? != len {
            return Err(Error::Corrupt);
        }
        Ok(buf)
    })
}
pub fn lookup(path: &str) -> Result<u64, i64> {
    with(|fs| fs.resolve(path))
}
/// Reconstruct the directory path at lookup time so rename does not stale a dirfd.
pub fn directory_path(mut ino: u64) -> Result<String, i64> {
    with(|fs| {
        if fs.stat(ino)?.kind != yarix_fs::Kind::Dir { return Err(yarix_fs::Error::NotDir); }
        let mut parts = Vec::new();
        let mut bytes = 0;
        while ino != yarix_fs::ROOT_INO {
            let parent = fs.stat(ino)?.parent;
            let entry = fs.read_dir(parent)?.into_iter().find(|e| e.ino == ino)
                .ok_or(yarix_fs::Error::NotFound)?;
            bytes += entry.name().len() + 1;
            if bytes > 4096 { return Err(yarix_fs::Error::Invalid); }
            parts.push(String::from(entry.name()));
            ino = parent;
        }
        parts.reverse();
        Ok(alloc::format!("/data/{}", parts.join("/")))
    })
}
pub struct OpenFile { pub ino: u64, pub path: String, writable: bool }

impl Drop for OpenFile {
    fn drop(&mut self) {
        let result = with(|fs| {
            fs.close(self.ino)?;
            if self.writable || fs.has_unsynced_changes() { fs.sync()?; }
            Ok(())
        });
        if let Err(error) = result { crate::warn!("data disk: final close failed ({})", error); }
    }
}

pub fn open(path: &str, flags: u32) -> Result<OpenFile, i64> {
    open_mode(path, flags, 0o644)
}
pub fn open_mode(path: &str, flags: u32, mode: u16) -> Result<OpenFile, i64> {
    use yarixos_abi::fs as abi;
    with(|fs| {
        let ino = match fs.resolve(path) {
            Ok(i) => {
                if flags & (abi::CREATE | abi::EXCL) == abi::CREATE | abi::EXCL {
                    return Err(Error::Exists);
                }
                let write = flags & abi::WRITE != 0;
                let read = flags & abi::READ != 0 || !write;
                fs.access(i, if read { 4 } else { 0 } | if write { 2 } else { 0 })?;
                i
            }
            Err(Error::NotFound) if flags & abi::CREATE != 0 => {
                let (p, n) = fs.resolve_parent(path)?;
                fs.create_mode(p, n, yarix_fs::Kind::File, mode)?
            }
            Err(e) => return Err(e),
        };
        if flags & abi::DIRECTORY != 0 && fs.stat(ino)?.kind != yarix_fs::Kind::Dir {
            return Err(Error::NotDir);
        }
        if flags & abi::TRUNC != 0 {
            if flags & abi::WRITE == 0 {
                return Err(Error::Invalid);
            }
            fs.truncate(ino, 0)?;
        }
        fs.open(ino)?;
        Ok(OpenFile { ino, path: String::from(path), writable: flags & abi::WRITE != 0 })
    })
}
pub fn stat(ino: u64) -> Result<yarixos_abi::Stat, i64> {
    with(|fs| {
        let s = fs.stat(ino)?;
        let dir = s.kind == yarix_fs::Kind::Dir;
        Ok(yarixos_abi::Stat {
            uid: s.uid,
            gid: s.gid,
            ino,
            size: if dir { s.entries } else { s.size },
            alloc_bytes: s.blocks * 4096,
            kind: if dir { 2 } else { 1 },
            mode: s.mode as _,
            crtime: s.crtime,
            mtime: s.mtime,
            nlink: s.nlink.into(),
            fs_id: 2,
            ..Default::default()
        })
    })
}
pub fn read(ino: u64, off: u64, buf: &mut [u8]) -> Result<usize, i64> {
    with(|fs| fs.read_at(ino, off, buf))
}
pub fn write(ino: u64, off: u64, buf: &[u8]) -> Result<usize, i64> {
    with(|fs| fs.write_at(ino, off, buf))
}
pub fn seek_extent(ino: u64, off: u64, data: bool) -> Result<Option<u64>, i64> {
    with(|fs| fs.seek_extent(ino, off, data))
}
pub fn truncate(ino: u64, length: u64) -> Result<(), i64> {
    with(|fs| fs.truncate(ino, length))
}
pub fn mkdir(path: &str) -> Result<(), i64> {
    mkdir_mode(path, 0o755)
}
pub fn mkdir_mode(path: &str, mode: u16) -> Result<(), i64> {
    with(|fs| {
        let (p, n) = fs.resolve_parent(path)?;
        fs.create_mode(p, n, yarix_fs::Kind::Dir, mode)?;
        fs.sync()
    })
}
pub fn entries(ino: u64) -> Result<Vec<yarixos_abi::DirEntry>, i64> {
    with(|fs| {
        let mut out = Vec::new();
        for e in fs.read_dir(ino)? {
            if ino == yarix_fs::ROOT_INO && e.name() == ".secrets" {
                continue;
            }
            let mut d = yarixos_abi::DirEntry::empty();
            d.name[..e.name().len()].copy_from_slice(e.name().as_bytes());
            d.name_len = e.name().len() as _;
            d.kind = if e.kind == yarix_fs::Kind::Dir { 2 } else { 1 };
            d.size = fs.stat(e.ino)?.size;
            out.push(d);
        }
        Ok(out)
    })
}
pub fn remove(path: &str, directory: bool) -> Result<(),i64> {
    if path == "/" { return Err(yarixos_abi::err::BUSY); }
    with(|fs| {
        let (parent, name) = fs.resolve_parent(path)?;
        if directory { fs.rmdir(parent, name)?; } else { fs.unlink(parent, name)?; }
        fs.sync()
    })
}
pub fn rename(from: &str, to: &str) -> Result<(), i64> {
    with(|fs| {fs.rename_path(from,to)?; fs.sync()})
}

pub fn stats()->Result<yarixos_abi::StatFs,i64>{with(|fs|{let s=fs.statfs();let mut st=yarixos_abi::StatFs{fs_id:2,flags:if DATA_ERROR.load(Ordering::Acquire){yarixos_abi::fs::FLAG_READ_ONLY | yarixos_abi::fs::FLAG_ERRORS}else if fs.is_read_only(){yarixos_abi::fs::FLAG_READ_ONLY}else{0},block_size:s.block_size,total_blocks:s.total_blocks,free_blocks:s.free_blocks,avail_blocks:s.avail_blocks,..Default::default()};st.name[..b"yarix-fs".len()].copy_from_slice(b"yarix-fs");Ok(st)})}

pub fn chown_inode(ino: u64, uid: Option<u32>, gid: Option<u32>) -> Result<(), i64> {
    with(|fs| {
        fs.chown(ino, uid, gid)?;
        fs.sync()
    })
}
pub fn set_times(ino: u64, created: u64, modified: u64) -> Result<(), i64> {
    let now = crate::tasks::file_time_ns();
    let timestamp = |value| match value {
        yarixos_abi::fs::TIME_NOW => Some(now),
        yarixos_abi::fs::TIME_OMIT => None,
        n => Some(n),
    };
    with(|fs| {
        fs.set_times(ino, timestamp(created), timestamp(modified))?;
        fs.sync()
    })
}

pub fn chmod(ino: u64, mode: u16) -> Result<(),i64> {
    with(|fs| { fs.set_mode(ino,mode)?; fs.sync() })
}

// Keep the last fault on a mounted data volume. Never enter a failing
// filesystem recursively, allocate during allocator failure or touch raw media.
use core::sync::atomic::{AtomicBool,Ordering};
static DATA_ERROR:AtomicBool=AtomicBool::new(false);
static FS_BUSY:AtomicBool=AtomicBool::new(false);
static MOUNTED:AtomicBool=AtomicBool::new(false);
static SAVING:AtomicBool=AtomicBool::new(false);
pub fn save_crash(){
    use yarixos_abi::fs::{CREATE,WRITE,EXCL};
    if !MOUNTED.load(Ordering::Acquire)||FS_BUSY.load(Ordering::Relaxed)||
        !memory::can_log()||SAVING.swap(true,Ordering::AcqRel){return}
    let save=||->Result<(),i64>{
        let log=crate::bootlog::snapshot();
        let _=mkdir("/log");
        let tmp=alloc::format!("/log/crash-{}.tmp",crate::tasks::uptime_ms());
        let file=open_mode(&tmp,WRITE|CREATE|EXCL,0o600)?;
        if write(file.ino,0,&log)?!=log.len(){return Err(yarixos_abi::err::IO)}
        drop(file);
        rename(&tmp,"/log/last-crash.log")
    };
    if save().is_ok(){crate::warn!("Saved /data/log/last-crash.log");}
    SAVING.store(false,Ordering::Release);
}

// The bootstrap CPU serializes disk access across native and Linux syscall gates.
static ACTOR: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1000);
pub struct Caller(u32);
pub fn caller(uid: u32) -> Caller {
    Caller(ACTOR.swap(uid, Ordering::Relaxed))
}
impl Drop for Caller {
    fn drop(&mut self) {
        ACTOR.store(self.0, Ordering::Relaxed);
    }
}
pub fn chown(path: &str, uid: Option<u32>, gid: Option<u32>) -> Result<(), i64> {
    with(|fs| {
        let ino = fs.resolve(path)?;
        fs.chown(ino, uid, gid)?;
        fs.sync()
    })
}

pub fn check_access(path: &str, bits: u16) -> Result<(), i64> {
    with(|fs| {
        let i = fs.resolve(path)?;
        fs.access(i, bits)
    })
}
