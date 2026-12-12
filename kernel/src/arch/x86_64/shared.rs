//! Read-only 9P2000.L mount for the native x86 guest.
use super::{memory, removable::Node, virtio};
use alloc::{sync::Arc, vec, vec::Vec};
use core::{
    cell::RefCell,
    sync::atomic::{AtomicU32, Ordering},
};
use yarixos_abi::{DirEntry, Stat, err as Error, fs as abi};
type KResult<T> = Result<T, i64>;
const VERSION: u8 = 100;
const MSIZE: usize = 8192;
include!("../../drivers/virtio/ninep_wire.rs");

struct Client {
    device: &'static virtio::Device,
    queue: virtio::Queue,
    dma: usize,
    next: u32,
    failed: bool,
}
impl Client {
    fn call(&mut self, mut msg: Msg) -> KResult<Vec<u8>> {
        if self.failed {
            return Err(Error::IO);
        }
        let n = msg.0.len();
        if n > MSIZE {
            return Err(Error::INVALID);
        }
        msg.0[..4].copy_from_slice(&(n as u32).to_le_bytes());
        // SAFETY: this client owns four contiguous DMA pages. Calls are serialized,
        // and the device only receives these two disjoint, bounded descriptors.
        unsafe {
            core::ptr::copy_nonoverlapping(msg.0.as_ptr(), self.dma as *mut u8, n);
        }
        self.queue.desc(0, self.dma, n, 1, 1);
        self.queue.desc(1, self.dma + MSIZE, MSIZE, 2, 0);
        self.queue.submit(self.device, 0);
        let Some(n) = self
            .queue
            .wait_used()
            .filter(|n| (7..=MSIZE as u32).contains(n))
        else {
            self.failed = true;
            return Err(Error::IO);
        };
        // SAFETY: the completed descriptor contains at most MSIZE reply bytes.
        let bytes =
            unsafe { core::slice::from_raw_parts((self.dma + MSIZE) as *const u8, n as usize) };
        let mut r = Reply(bytes);
        if r.u32()? != n {
            return Err(Error::IO);
        }
        let op = r.take(1)?[0];
        if r.take(2)? != &msg.0[5..7] {
            return Err(Error::IO);
        }
        if op == 7 {
            return Err(match r.u32()? {
                2 => Error::NOT_FOUND,
                1 | 13 => Error::ACCESS,
                20 => Error::NOT_DIR,
                _ => Error::IO,
            });
        }
        if op != msg.0[4] + 1 {
            return Err(Error::IO);
        }
        Ok(r.0.to_vec())
    }
    fn attach(&mut self) -> KResult<()> {
        let mut m = Msg::new(VERSION);
        m.u32(MSIZE as u32);
        m.string("9P2000.L");
        let b = self.call(m)?;
        let mut r = Reply(&b);
        if r.u32()? < MSIZE as u32 || r.string()? != b"9P2000.L" {
            return Err(Error::UNSUPPORTED);
        }
        let mut m = Msg::fid(104, 1);
        m.u32(u32::MAX);
        m.string("");
        m.string("");
        m.u32(0);
        self.call(m).map(drop)
    }
    fn walk(&mut self, parent: u32, name: Option<&str>) -> KResult<u32> {
        let fid = self.next;
        self.next = fid.checked_add(1).ok_or(Error::NO_SPACE)?;
        let mut m = Msg::fid(110, parent);
        m.u32(fid);
        m.u16(name.is_some() as u16);
        if let Some(s) = name {
            m.string(s);
        }
        if Reply(&self.call(m)?).u16()? != name.is_some() as u16 {
            return Err(Error::NOT_FOUND);
        }
        Ok(fid)
    }
    fn clunk(&mut self, fid: u32) {
        let _ = self.call(Msg::fid(120, fid));
    }
}
struct Share(RefCell<Client>);
// SAFETY: only the bootstrap CPU enters filesystem syscalls. Its IRQ handlers
// acknowledge the PCI ISR and never borrow this client or its virtqueue.
unsafe impl Sync for Share {}
static CLIENT: crate::once::Once<Share> = crate::once::Once::new();
static ROOT: crate::once::Once<Arc<Entry>> = crate::once::Once::new();
pub fn mount() {
    let Some(dev) = virtio::share() else { return };
    if dev.config_len() < 8
        || dev.begin(1) != Some(1)
        || dev.config(0, 2) != 6
        || !(0..6).all(|i| dev.config(i + 2, 1) as u8 == b"shared"[i as usize])
    {
        return;
    }
    let Some(queue) = dev.queue(0) else {
        return;
    };
    let mut client = Client {
        device: dev,
        queue,
        dma: memory::pages(2),
        next: 2,
        failed: false,
    };
    dev.enable();
    if client.attach().is_err() {
        return;
    }
    let Ok(st) = attributes(&mut client, 1) else {
        return;
    };
    CLIENT.call_once(|| Share(RefCell::new(client)));
    ROOT.call_once(|| Arc::new(Entry::new(1, st)));
}
fn attributes(client: &mut Client, fid: u32) -> KResult<Stat> {
    let mut m = Msg::fid(24, fid);
    m.u64(0x7ff);
    let mut st = decode_attributes(&client.call(m)?)?;
    st.mode &= !0o222;
    st.flags |= abi::FLAG_READ_ONLY;
    st.fs_id = 11;
    Ok(st)
}
pub fn root() -> Option<Arc<dyn Node>> {
    Some(ROOT.get()?.clone())
}
struct Entry {
    handle: AtomicU32,
    fid: u32,
    st: Stat,
}
impl Drop for Entry {
    fn drop(&mut self) {
        let handle = *self.handle.get_mut();
        if handle != 0 {
            CLIENT.get().unwrap().0.borrow_mut().clunk(handle);
        }
        if self.fid != 1 {
            CLIENT.get().unwrap().0.borrow_mut().clunk(self.fid);
        }
    }
}
impl Entry {
    fn new(fid: u32, st: Stat) -> Self {
        Self {
            fid,
            st,
            handle: AtomicU32::new(0),
        }
    }
    fn read(&self, off: u64, count: usize, op: u8) -> KResult<Vec<u8>> {
        let mut c = CLIENT.get().unwrap().0.borrow_mut();
        let mut fid = self.handle.load(Ordering::Relaxed);
        if fid == 0 {
            fid = c.walk(self.fid, None)?;
            let mut open = Msg::fid(12, fid);
            open.u32(0);
            if let Err(e) = c.call(open) {
                c.clunk(fid);
                return Err(e);
            }
            self.handle.store(fid, Ordering::Relaxed);
        }
        let mut m = Msg::fid(op, fid);
        m.u64(off);
        m.u32(count as u32);
        let b = c.call(m)?;
        let mut r = Reply(&b);
        let n = r.u32()? as usize;
        if n > count {
            return Err(Error::IO);
        }
        Ok(r.take(n)?.to_vec())
    }
}
impl Node for Entry {
    fn kind(&self) -> u32 {
        self.st.kind
    }
    fn size(&self) -> u64 {
        self.st.size
    }
    fn stat(&self) -> Stat {
        self.st
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>> {
        if name.is_empty()
            || name.len() > yarixos_abi::limits::NAME_MAX
            || name.contains('/')
            || matches!(name, "." | "..")
        {
            return Err(Error::INVALID);
        }
        let mut c = CLIENT.get().unwrap().0.borrow_mut();
        let fid = c.walk(self.fid, Some(name))?;
        match attributes(&mut c, fid) {
            Ok(st) => Ok(Arc::new(Entry::new(fid, st))),
            Err(e) => {
                c.clunk(fid);
                Err(e)
            }
        }
    }
    fn read_at(&self, off: u64, out: &mut [u8]) -> KResult<usize> {
        let b = self.read(off, out.len().min(MSIZE - 24), 116)?;
        out[..b.len()].copy_from_slice(&b);
        Ok(b.len())
    }
    fn readdir(&self, mut cookie: u64, out: &mut [DirEntry]) -> KResult<(usize, u64)> {
        if out.is_empty() {
            return Ok((0, cookie));
        }
        loop {
            let b = self.read(cookie, MSIZE - 24, 40)?;
            if b.is_empty() {
                return Ok((0, cookie));
            }
            let mut r = Reply(&b);
            let mut n = 0;
            while !r.0.is_empty() && n < out.len() {
                r.take(13)?;
                let next = r.u64()?;
                r.take(1)?;
                if next == cookie {
                    return Err(Error::IO);
                }
                cookie = next;
                let Ok(name) = core::str::from_utf8(r.string()?) else {
                    continue;
                };
                if matches!(name, "." | "..") || name.len() > yarixos_abi::limits::NAME_MAX {
                    continue;
                }
                let st = match self.lookup(name) {
                    Ok(entry) => entry.stat(),
                    Err(Error::UNSUPPORTED | Error::NOT_FOUND) => continue,
                    Err(e) => return Err(e),
                };
                let mut d = DirEntry::empty();
                d.kind = st.kind;
                d.size = st.size;
                d.mtime = st.mtime;
                d.name[..name.len()].copy_from_slice(name.as_bytes());
                d.name_len = name.len() as u32;
                out[n] = d;
                n += 1;
            }
            if n > 0 {
                return Ok((n, cookie));
            }
        }
    }
}
