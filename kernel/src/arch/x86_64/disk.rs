//! A single writable data volume. Probe existing vibe-fs media; formatting is a host operation.
use super::{
    memory,
    virtio::{self, Device, Queue},
};
use alloc::{string::String, vec::Vec};
use core::cell::{RefCell, UnsafeCell};
use vibe_fs::{BlockDevice, Error, Fs, MountOptions};
struct Blk {
    dev: &'static Device,
    queue: RefCell<Queue>,
    buf: usize,
    hdr: usize,
    sectors: u64,
    ro: bool,
    failed: core::cell::Cell<bool>,
}
impl Blk {
    fn new() -> Option<Self> {
        let dev = virtio::block()?;
        if dev.config_len() < 8 {
            return None;
        }
        let features = dev.begin((1 << 5) | (1 << 9))?;
        let queue = dev.queue(0)?;
        let sectors = dev.config(0, 4) as u64 | ((dev.config(4, 4) as u64) << 32);
        dev.enable();
        Some(Self {
            dev,
            queue: RefCell::new(queue),
            buf: memory::pages(0),
            hdr: memory::pages(0),
            sectors,
            ro: features & (1 << 5) != 0 || features & (1 << 9) == 0,
            failed: false.into(),
        })
    }
    fn request(&self, op: u32, lba: u64, len: usize) -> vibe_fs::Result<()> {
        if self.failed.get()
            || !len.is_multiple_of(512)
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
    fn read_blocks(&self, lba: u64, out: &mut [u8]) -> vibe_fs::Result<()> {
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
    fn write_blocks(&self, lba: u64, input: &[u8]) -> vibe_fs::Result<()> {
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
    fn flush(&self) -> vibe_fs::Result<()> {
        if self.ro {
            Ok(())
        } else {
            self.request(4, 0, 0)
        }
    }
}
struct Volume(UnsafeCell<Option<Fs<alloc::boxed::Box<dyn BlockDevice>>>>);
// SAFETY: this single-CPU bootstrap only accesses the volume from masked syscall
// and boot contexts. Interrupt handlers acknowledge hardware and never enter the filesystem.
unsafe impl Sync for Volume {}
static VOLUME: Volume = Volume(UnsafeCell::new(None));
static DEVICE:crate::once::Once<vibe_abi::hardware::Node>=crate::once::Once::new();
pub fn device()->Option<vibe_abi::hardware::Node>{DEVICE.get().copied()}
pub fn mount() {
    let dev = Blk::new()
        .map(|d| {let parent=d.dev.bdf();(alloc::boxed::Box::new(d) as alloc::boxed::Box<dyn BlockDevice>,Some(parent),"virtio-blk")})
        .or_else(|| super::ahci::Disk::new().map(|d| (alloc::boxed::Box::new(d) as _,super::ahci::bdf(),"SATA AHCI")));
    if let Some((dev,parent,driver)) = dev {
        use vibe_abi::hardware as hw;
        let mut disk=hw::Device{category:hw::DISK,first:dev.block_size() as u32,second:dev.read_only() as u32,blocks:dev.num_blocks(),..hw::Device::EMPTY};
        disk.name[..driver.len()].copy_from_slice(driver.as_bytes());
        let mut node=hw::Node::new(disk,0,hw::BUS_PCI,hw::BOUND,driver);
        if let Some(bdf)=parent {node.parent=((hw::PCI as u64)<<32)|bdf as u64;}
        let _=DEVICE.set(node);
        crate::warn!("data disk: {} sectors", dev.num_blocks());
        let options = MountOptions {clock: Some(alloc::boxed::Box::new(crate::tasks::file_time_ns)), ..Default::default()};
        match Fs::mount(dev, options) {
            Ok(fs) => {
                // SAFETY: one-time installation before init starts.
                unsafe {
                    *VOLUME.0.get() = Some(fs);
                }
                crate::bootlog::append(b"Mounted /data\n");
                crate::warn!("mounted vibe-fs at /data");
            }
            Err(e) => crate::warn!("data disk: /data not mounted: {e}"),
        }
    }
}
fn errno(e: Error) -> i64 {
    use vibe_abi::err::*;
    match e {
        Error::NotFound => NOT_FOUND,
        Error::Exists => ALREADY_EXISTS,
        Error::NotDir => NOT_DIR,
        Error::IsDir => IS_DIR,
        Error::NoSpace => NO_SPACE,
        Error::ReadOnly => READ_ONLY,
        Error::NotEmpty => NOT_EMPTY,
        Error::Invalid | Error::InvalidName => INVALID,
        _ => IO,
    }
}
pub fn path(raw: &[u8]) -> Result<Option<String>, i64> {
    let path = core::str::from_utf8(raw).map_err(|_| vibe_abi::err::INVALID)?;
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
        return Err(vibe_abi::err::ACCESS);
    }
    Ok(Some(alloc::format!("/{}", parts[1..].join("/"))))
}
fn with<T>(
    f: impl FnOnce(&mut Fs<alloc::boxed::Box<dyn BlockDevice>>) -> vibe_fs::Result<T>,
) -> Result<T, i64> {
    // SAFETY: no reentrancy; IRQ handlers do not access the mounted FS.
    let volume = unsafe { &mut *VOLUME.0.get() };
    f(volume.as_mut().ok_or(vibe_abi::err::NOT_FOUND)?).map_err(errno)
}
pub fn sync() -> Result<(), i64> {
    with(|fs| fs.sync())
}
pub fn lookup(path: &str) -> Result<u64, i64> {
    with(|fs| fs.resolve(path))
}
/// Reconstruct the directory path at lookup time so rename does not stale a dirfd.
pub fn directory_path(mut ino: u64) -> Result<String, i64> {
    with(|fs| {
        if fs.stat(ino)?.kind != vibe_fs::Kind::Dir { return Err(vibe_fs::Error::NotDir); }
        let mut parts = Vec::new();
        let mut bytes = 0;
        while ino != vibe_fs::ROOT_INO {
            let parent = fs.stat(ino)?.parent;
            let entry = fs.read_dir(parent)?.into_iter().find(|e| e.ino == ino)
                .ok_or(vibe_fs::Error::NotFound)?;
            bytes += entry.name().len() + 1;
            if bytes > 4096 { return Err(vibe_fs::Error::Invalid); }
            parts.push(String::from(entry.name()));
            ino = parent;
        }
        parts.reverse();
        Ok(alloc::format!("/data/{}", parts.join("/")))
    })
}
pub struct OpenFile { pub ino: u64, writable: bool }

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
    use vibe_abi::fs as abi;
    with(|fs| {
        let ino = match fs.resolve(path) {
            Ok(i) => {
                if flags & (abi::CREATE | abi::EXCL) == abi::CREATE | abi::EXCL {
                    return Err(Error::Exists);
                }
                i
            }
            Err(Error::NotFound) if flags & abi::CREATE != 0 => {
                let (p, n) = fs.resolve_parent(path)?;
                fs.create_mode(p, n, vibe_fs::Kind::File, mode)?
            }
            Err(e) => return Err(e),
        };
        if flags & abi::DIRECTORY != 0 && fs.stat(ino)?.kind != vibe_fs::Kind::Dir {
            return Err(Error::NotDir);
        }
        if flags & abi::TRUNC != 0 {
            if flags & abi::WRITE == 0 {
                return Err(Error::Invalid);
            }
            fs.truncate(ino, 0)?;
        }
        fs.open(ino)?;
        Ok(OpenFile { ino, writable: flags & abi::WRITE != 0 })
    })
}
pub fn stat(ino: u64) -> Result<vibe_abi::Stat, i64> {
    with(|fs| {
        let s = fs.stat(ino)?;
        let dir = s.kind == vibe_fs::Kind::Dir;
        Ok(vibe_abi::Stat {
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
pub fn truncate(ino: u64, length: u64) -> Result<(), i64> {
    with(|fs| fs.truncate(ino, length))
}
pub fn mkdir(path: &str) -> Result<(), i64> {
    mkdir_mode(path, 0o755)
}
pub fn mkdir_mode(path: &str, mode: u16) -> Result<(), i64> {
    with(|fs| {
        let (p, n) = fs.resolve_parent(path)?;
        fs.create_mode(p, n, vibe_fs::Kind::Dir, mode)?;
        fs.sync()
    })
}
pub fn entries(ino: u64) -> Result<Vec<vibe_abi::DirEntry>, i64> {
    with(|fs| {
        let mut out = Vec::new();
        for e in fs.read_dir(ino)? {
            if ino == vibe_fs::ROOT_INO && e.name() == ".secrets" {
                continue;
            }
            let mut d = vibe_abi::DirEntry::empty();
            d.name[..e.name().len()].copy_from_slice(e.name().as_bytes());
            d.name_len = e.name().len() as _;
            d.kind = if e.kind == vibe_fs::Kind::Dir { 2 } else { 1 };
            d.size = fs.stat(e.ino)?.size;
            out.push(d);
        }
        Ok(out)
    })
}
pub fn remove(path: &str, directory: bool) -> Result<(),i64> {
    if path == "/" { return Err(vibe_abi::err::BUSY); }
    with(|fs| {
        let (parent, name) = fs.resolve_parent(path)?;
        if directory { fs.rmdir(parent, name)?; } else { fs.unlink(parent, name)?; }
        fs.sync()
    })
}
pub fn rename(from: &str, to: &str) -> Result<(), i64> {
    with(|fs| {fs.rename_path(from,to)?; fs.sync()})
}

pub fn stats()->Result<vibe_abi::StatFs,i64>{with(|fs|{let s=fs.statfs();let mut st=vibe_abi::StatFs{fs_id:2,flags:if fs.is_read_only(){vibe_abi::fs::FLAG_READ_ONLY}else{0},block_size:s.block_size,total_blocks:s.total_blocks,free_blocks:s.free_blocks,avail_blocks:s.avail_blocks,..Default::default()};st.name[..7].copy_from_slice(b"vibe-fs");Ok(st)})}
