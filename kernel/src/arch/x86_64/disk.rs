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
pub fn mount() {
    let dev = Blk::new()
        .map(|d| alloc::boxed::Box::new(d) as alloc::boxed::Box<dyn BlockDevice>)
        .or_else(|| super::ahci::Disk::new().map(|d| alloc::boxed::Box::new(d) as _));
    if let Some(dev) = dev {
        crate::warn!("data disk: {} sectors", dev.num_blocks());
        match Fs::mount(dev, MountOptions::default()) {
            Ok(fs) => {
                // SAFETY: one-time installation before init starts.
                unsafe {
                    *VOLUME.0.get() = Some(fs);
                }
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
pub fn open(path: &str, flags: u32) -> Result<u64, i64> {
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
                fs.create(p, n, vibe_fs::Kind::File)?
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
        Ok(ino)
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
pub fn mkdir(path: &str) -> Result<(), i64> {
    with(|fs| {
        let (p, n) = fs.resolve_parent(path)?;
        fs.mkdir(p, n).map(drop)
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
