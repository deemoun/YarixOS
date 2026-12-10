//! QEMU host directory, using 9P2000.L over one synchronous virtqueue.
use super::{
    Buf, Driver, Transport, VirtioError, Virtqueue, dma::DmaBuf, irq_ctx, leak, register_irq,
};
use crate::{
    fs::{self, FileSystem, Node},
    object::{Error, KResult},
    sync::{Mutex, SpinLock},
};
use alloc::{sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};
use vibe_abi::{DirEntry, Stat, fs as abi};

pub const DRIVER: Driver = Driver {
    device_id: 9,
    name: "virtio-9p",
    probe,
};
const MSIZE: usize = 16384;
const DATA: usize = MSIZE - 24;
const VERSION: u8 = 100;
const ATTACH: u8 = 104;
const WALK: u8 = 110;
const READ: u8 = 116;
const WRITE: u8 = 118;
const CLUNK: u8 = 120;
const LOPEN: u8 = 12;
const LCREATE: u8 = 14;
const GETATTR: u8 = 24;
const SETATTR: u8 = 26;
const READDIR: u8 = 40;
const MKDIR: u8 = 72;
const RENAMEAT: u8 = 74;
const UNLINKAT: u8 = 76;

struct Device {
    t: Transport,
    queue: Virtqueue,
    dma: Mutex<DmaBuf>,
    next: AtomicU32,
    retired: SpinLock<Vec<u32>>,
    append_lock: Mutex<()>,
}
struct Msg(Vec<u8>);
impl Msg {
    fn new(op: u8) -> Self {
        let tag = if op == VERSION { u16::MAX } else { 0 };
        let mut m = Self(vec![0, 0, 0, 0, op]);
        m.u16(tag);
        m
    }
    fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend(v.to_le_bytes());
    }
    fn string(&mut self, s: &str) {
        self.u16(s.len() as u16);
        self.0.extend(s.as_bytes());
    }
    fn fid(op: u8, f: u32) -> Self {
        let mut m = Self::new(op);
        m.u32(f);
        m
    }
}
struct Reply<'a>(&'a [u8]);
impl<'a> Reply<'a> {
    fn take(&mut self, n: usize) -> KResult<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or(Error::IO)?;
        self.0 = b;
        Ok(a)
    }
    fn u16(&mut self) -> KResult<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> KResult<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> KResult<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> KResult<&'a [u8]> {
        let n = self.u16()?;
        self.take(n as usize)
    }
}
fn probe(mut t: Transport) -> Result<(), VirtioError> {
    let features = t.negotiate(1)?;
    if features & 1 == 0
        || t.config_read16(0) != 6
        || !(0..6).all(|i| t.config_read8(i + 2) == b"shared"[i])
    {
        return Err(VirtioError::DeviceError);
    }
    let queue = t.setup_queue(0, 8)?;
    let dma = Mutex::new(DmaBuf::new(MSIZE * 2).ok_or(VirtioError::NoMemory)?);
    let d = leak(Device {
        t,
        queue,
        dma,
        next: AtomicU32::new(2),
        retired: SpinLock::new(Vec::new()),
        append_lock: Mutex::new(()),
    });
    register_irq(&d.t, interrupt, d)?;
    d.t.driver_ok();
    mount(d).map_err(|_| VirtioError::DeviceError)
}
fn interrupt(_: u32, ctx: usize) {
    // SAFETY: probe registers this leaked device as its IRQ context.
    let d: &Device = unsafe { irq_ctx(ctx) };
    d.t.ack_interrupt();
    d.queue.complete_irq();
}
impl Device {
    fn exchange(&self, dma: &DmaBuf, mut m: Msg) -> KResult<Vec<u8>> {
        let len = m.0.len();
        if len > MSIZE {
            return Err(Error::INVALID);
        }
        m.0[..4].copy_from_slice(&(len as u32).to_le_bytes());
        dma.write_bytes(0, &m.0);
        let n = self
            .queue
            .request(&[
                Buf::out(dma.pa(0), len as u32),
                Buf::inp(dma.pa(MSIZE), MSIZE as u32),
            ])
            .map_err(|_| Error::IO)? as usize;
        if !(7..=MSIZE).contains(&n) {
            return Err(Error::IO);
        }
        let mut bytes = vec![0; n];
        dma.read_bytes(MSIZE, &mut bytes);
        let mut r = Reply(&bytes);
        if r.u32()? as usize != n {
            return Err(Error::IO);
        }
        let op = r.take(1)?[0];
        if r.take(2)? != &m.0[5..7] {
            return Err(Error::IO);
        }
        if op == 7 {
            return Err(match r.u32()? {
                2 => Error::NOT_FOUND,
                1 | 13 => Error::ACCESS,
                17 => Error::ALREADY_EXISTS,
                20 => Error::NOT_DIR,
                21 => Error::IS_DIR,
                28 => Error::NO_SPACE,
                39 => Error::NOT_EMPTY,
                _ => Error::IO,
            });
        }
        if op != m.0[4] + 1 {
            return Err(Error::IO);
        }
        Ok(bytes.split_off(7))
    }
    fn call(&self, m: Msg) -> KResult<Vec<u8>> {
        let dma = self.dma.lock();
        // Dropping a file can happen under a spinlock. Reclaim its server handles on the next I/O.
        let old = core::mem::take(&mut *self.retired.lock());
        for id in old {
            self.exchange(&dma, Msg::fid(CLUNK, id))?;
        }
        self.exchange(&dma, m)
    }
    fn walk(&'static self, parent: u32, name: Option<&str>) -> KResult<Fid> {
        let id = self
            .next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| Error::NO_SPACE)?;
        let mut m = Msg::fid(WALK, parent);
        m.u32(id);
        m.u16(name.is_some() as u16);
        if let Some(s) = name {
            m.string(s);
        }
        let b = self.call(m)?;
        if Reply(&b).u16()? != name.is_some() as u16 {
            return Err(Error::NOT_FOUND);
        }
        Ok(Fid(self, id))
    }
}
struct Fid(&'static Device, u32);
impl Drop for Fid {
    fn drop(&mut self) {
        self.0.retired.lock().push(self.1);
    }
}
struct Share(Arc<Entry>);
struct Entry {
    fid: Fid,
    kind: u32,
    reader: Mutex<Option<Fid>>,
    writer: Mutex<Option<Fid>>,
}
impl Entry {
    fn new(fid: Fid, kind: u32) -> Self {
        Self {
            fid,
            kind,
            reader: Mutex::new(None),
            writer: Mutex::new(None),
        }
    }
    fn handle(&self, write: bool) -> KResult<u32> {
        let mut slot = if write {
            self.writer.lock()
        } else {
            self.reader.lock()
        };
        if let Some(f) = slot.as_ref() {
            return Ok(f.1);
        }
        let f = self.fid.0.walk(self.fid.1, None)?;
        let mut m = Msg::fid(LOPEN, f.1);
        m.u32(if write { 1 } else { 0 });
        self.fid.0.call(m)?;
        let id = f.1;
        *slot = Some(f);
        Ok(id)
    }
}
fn mount(d: &'static Device) -> KResult<()> {
    let mut m = Msg::new(VERSION);
    m.u32(MSIZE as u32);
    m.string("9P2000.L");
    let b = d.call(m)?;
    let mut r = Reply(&b);
    if r.u32()? < MSIZE as u32 || r.string()? != b"9P2000.L" {
        return Err(Error::UNSUPPORTED);
    }
    let mut m = Msg::fid(ATTACH, 1);
    m.u32(u32::MAX);
    m.string("");
    m.string("");
    m.u32(0);
    d.call(m)?;
    fs::mount(
        "/shared",
        Arc::new(Share(Arc::new(Entry::new(Fid(d, 1), abi::KIND_DIR)))),
    )
}
fn attributes(f: &Fid) -> KResult<Stat> {
    let mut m = Msg::fid(GETATTR, f.1);
    m.u64(0x7ff);
    let bytes = f.0.call(m)?;
    let mut r = Reply(&bytes);
    r.take(8 + 13)?;
    let mode = r.u32()?;
    let kind = match mode & 0o170000 {
        0o040000 => abi::KIND_DIR,
        0o100000 => abi::KIND_FILE,
        _ => return Err(Error::UNSUPPORTED),
    };
    r.take(8)?;
    let nlink = r.u64()? as u32;
    r.take(8)?;
    let size = r.u64()?;
    r.take(8)?;
    let alloc_bytes = r.u64()?.saturating_mul(512);
    r.take(16)?;
    let mtime = r
        .u64()?
        .saturating_mul(1_000_000_000)
        .saturating_add(r.u64()?);
    let ino = u64::from_le_bytes(bytes[13..21].try_into().unwrap());
    Ok(Stat {
        ino,
        size,
        mode: mode & 0o7777,
        kind,
        nlink,
        mtime,
        alloc_bytes,
        ..Default::default()
    })
}
fn child(d: &'static Device, parent: u32, name: &str) -> KResult<Arc<dyn Node>> {
    let f = d.walk(parent, Some(name))?;
    let attr = attributes(&f)?;
    Ok(Arc::new(Entry::new(f, attr.kind)))
}
impl Node for Entry {
    fn kind(&self) -> u32 {
        self.kind
    }
    fn size(&self) -> u64 {
        self.stat().map_or(0, |s| s.size)
    }
    fn stat(&self) -> KResult<Stat> {
        attributes(&self.fid)
    }
    fn remote_fid(&self) -> KResult<u32> {
        Ok(self.fid.1)
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>> {
        child(self.fid.0, self.fid.1, name)
    }
    fn read_at(&self, off: u64, out: &mut [u8]) -> KResult<usize> {
        let mut m = Msg::fid(READ, self.handle(false)?);
        m.u64(off);
        let max = out.len().min(DATA);
        m.u32(max as u32);
        let b = self.fid.0.call(m)?;
        let mut r = Reply(&b);
        let n = r.u32()? as usize;
        if n > max {
            return Err(Error::IO);
        }
        out[..n].copy_from_slice(r.take(n)?);
        Ok(n)
    }
    fn write_at(&self, off: u64, data: &[u8]) -> KResult<usize> {
        let mut m = Msg::fid(WRITE, self.handle(true)?);
        m.u64(off);
        let n = data.len().min(DATA);
        m.u32(n as u32);
        m.0.extend(&data[..n]);
        let b = self.fid.0.call(m)?;
        let wrote = Reply(&b).u32()? as usize;
        if wrote > n {
            return Err(Error::IO);
        }
        Ok(wrote)
    }
    fn append(&self, data: &[u8]) -> KResult<(usize, u64)> {
        let _guard = self.fid.0.append_lock.lock();
        let start = self.stat()?.size;
        let n = self.write_at(start, data)?;
        Ok((n, start + n as u64))
    }
    fn truncate(&self, size: u64) -> KResult<()> {
        let mut m = Msg::fid(SETATTR, self.fid.1);
        m.u32(8);
        m.0.extend([0; 12]);
        m.u64(size);
        m.0.extend([0; 32]);
        self.fid.0.call(m)?;
        Ok(())
    }
    fn readdir(&self, mut cookie: u64, out: &mut [DirEntry]) -> KResult<(usize, u64)> {
        let handle = self.handle(false)?;
        loop {
            let mut m = Msg::fid(READDIR, handle);
            m.u64(cookie);
            m.u32(DATA as u32);
            let b = self.fid.0.call(m)?;
            let mut r = Reply(&b);
            let len = r.u32()? as usize;
            if len == 0 {
                return Ok((0, cookie));
            }
            let mut r = Reply(r.take(len)?);
            let mut count = 0;
            while !r.0.is_empty() && count < out.len() {
                r.take(13)?;
                cookie = r.u64()?;
                r.take(1)?;
                let Ok(name) = core::str::from_utf8(r.string()?) else {
                    continue;
                };
                if matches!(name, "." | "..") {
                    continue;
                }
                let f = match self.fid.0.walk(self.fid.1, Some(name)) {
                    Ok(f) => f,
                    Err(Error::NOT_FOUND) => continue,
                    Err(e) => return Err(e),
                };
                let a = match attributes(&f) {
                    Ok(a) => a,
                    Err(Error::UNSUPPORTED | Error::NOT_FOUND) => continue,
                    Err(e) => return Err(e),
                };
                out[count] = fs::dirent(name, a.kind, a.size, a.mtime);
                count += 1;
            }
            if count > 0 {
                return Ok((count, cookie));
            }
        }
    }
}
impl Share {
    fn create_inode(&self, dir: &dyn Node, name: &str, kind: u32, excl: bool, mode:u16) -> KResult<Arc<dyn Node>> {
        let d = self.0.fid.0;
        let parent = dir.remote_fid()?;
        if kind == abi::KIND_DIR {
            let mut m = Msg::fid(MKDIR, parent);
            m.string(name);
            m.u32(mode.into());
            m.u32(u32::MAX);
            d.call(m)?;
        } else {
            let f = d.walk(parent, None)?;
            let mut m = Msg::fid(LCREATE, f.1);
            m.string(name);
            m.u32(1 | 0x80);
            m.u32(mode.into());
            m.u32(u32::MAX);
            match d.call(m) {
                Ok(_) => (),
                Err(Error::ALREADY_EXISTS) if !excl => (),
                Err(e) => return Err(e),
            }
        }
        child(d, parent, name)
    }
}
impl FileSystem for Share {
    fn root(&self) -> Arc<dyn Node> {
        self.0.clone()
    }
    fn name(&self) -> &str {
        "virtio-9p"
    }
    fn read_only(&self) -> bool {
        false
    }
    fn create(&self, dir:&dyn Node, name:&str, kind:u32, excl:bool) -> KResult<Arc<dyn Node>> {
        self.create_inode(dir,name,kind,excl,if kind == abi::KIND_DIR {0o755} else {0o644})
    }
    fn create_file_mode(&self,dir:&dyn Node,name:&str,excl:bool,mode:u16) -> KResult<Arc<dyn Node>> {
        self.create_inode(dir,name,abi::KIND_FILE,excl,mode)
    }
    fn mkdir_mode(&self,dir:&dyn Node,name:&str,mode:u16) -> KResult<()> {
        self.create_inode(dir,name,abi::KIND_DIR,true,mode).map(drop)
    }
    fn unlink(&self, dir: &dyn Node, name: &str) -> KResult<()> {
        self.remove(dir, name, 0)
    }
    fn rmdir(&self, dir: &dyn Node, name: &str) -> KResult<()> {
        self.remove(dir, name, 0x200)
    }
    fn rename(&self, src: &dyn Node, name: &str, dst: &dyn Node, new: &str) -> KResult<()> {
        let mut m = Msg::fid(RENAMEAT, src.remote_fid()?);
        m.string(name);
        m.u32(dst.remote_fid()?);
        m.string(new);
        self.0.fid.0.call(m)?;
        Ok(())
    }
}
impl Share {
    fn remove(&self, dir: &dyn Node, name: &str, flags: u32) -> KResult<()> {
        let mut m = Msg::fid(UNLINKAT, dir.remote_fid()?);
        m.string(name);
        m.u32(flags);
        self.0.fid.0.call(m)?;
        Ok(())
    }
}
