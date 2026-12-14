//! USB bulk-only media, mounted read-only under /media.
pub(super) enum Bus { Uhci(super::uhci::Bus), Xhci(super::xhci::Bus) }
impl From<super::uhci::Bus> for Bus {fn from(b:super::uhci::Bus)->Self{Self::Uhci(b)}}
impl From<super::xhci::Bus> for Bus {fn from(b:super::xhci::Bus)->Self{Self::Xhci(b)}}
impl Bus {
    fn connected(&self,addr:u8)->bool {match self{Self::Uhci(bus)=>bus.connected(addr),Self::Xhci(bus)=>bus.connected(addr)}}
    fn bulk(&self,addr:u8,ep:u8,toggle:bool,buf:&mut[u8])->Option<usize>{
        match self{Self::Uhci(bus)=>bus.bulk(addr,ep,toggle,buf),Self::Xhci(bus)=>bus.bulk(addr,ep,buf)}
    }
}
use alloc::{format, sync::Arc};
use core::cell::{Cell, RefCell};
use yarixos_abi::{
    DirEntry, err as Error,
    fs::{KIND_DIR, KIND_FILE},
};
type KResult<T> = Result<T, i64>;
#[path = "../../fs/fat_node.rs"]
mod fat;
#[path = "../../fs/readonly_nodes.rs"]
mod readonly_nodes;
pub trait Node: Send + Sync {
    fn proc_pid(&self) -> Option<u64> { None }
    fn kind(&self) -> u32;
    fn size(&self) -> u64;
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>>;
    fn readdir(&self, cookie: u64, out: &mut [DirEntry]) -> KResult<(usize, u64)>;
    fn read_at(&self, offset: u64, out: &mut [u8]) -> KResult<usize>;
    fn stat(&self) -> yarixos_abi::Stat {
        yarixos_abi::Stat {
            kind: self.kind(),
            size: self.size(),
            mode: if self.kind() == KIND_DIR {
                0o555
            } else {
                0o444
            },
            nlink: 1,
            flags: yarixos_abi::fs::FLAG_READ_ONLY,
            ..Default::default()
        }
    }
}
mod fs {
    pub(super) fn dirent(name: &str, kind: u32, size: u64, _: u64) -> super::DirEntry {
        let mut d = super::DirEntry::empty();
        let n = name.len().min(d.name.len());
        d.name[..n].copy_from_slice(&name.as_bytes()[..n]);
        d.name_len = n as _;
        d.kind = kind;
        d.size = size;
        d
    }
}
struct Transport {
    bus: Bus,
    addr: u8,
    pipes: [(u8, usize); 2],
    toggles: [bool; 2],
    tag: u32,
    failed: bool,
}
impl Transport {
    fn transfer(&mut self, dir: usize, data: &mut [u8]) -> Option<usize> {
        let (ep, max) = self.pipes[dir];
        let mut total = 0;
        for chunk in data.chunks_mut(max) {
            let n = self.bus.bulk(self.addr, ep, self.toggles[dir], chunk)?;
            self.toggles[dir] = !self.toggles[dir];
            total += n;
            if n < chunk.len() {
                break;
            }
        }
        Some(total)
    }
    fn command(&mut self, cdb: &[u8], data: &mut [u8]) -> KResult<bool> {
        if self.failed {
            return Err(Error::IO);
        }
        self.tag = self.tag.wrapping_add(1);
        let tag = self.tag;
        let result = crate::usb_mass::command(self, tag, cdb, data);
        self.failed = result.is_err();
        result
    }
}
impl crate::usb_mass::Bulk for Transport {
    type Error = i64;
    fn invalid() -> Self::Error {
        Error::IO
    }
    fn transfer(
        &mut self,
        input: bool,
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error> {
        Transport::transfer(self, input as usize, data).ok_or(Error::IO)
    }
}
struct Disk {
    transport: Arc<Drive>,
    epoch: u64,
    blocks: u64,
    block_size: usize,
}
// SAFETY: the native kernel runs one CPU. Only boot and serialized syscalls read
// media. IRQ handlers acknowledge controller status and never access this object.
unsafe impl Sync for Disk {}
impl Disk {
    fn sector(&self, lba: u64, out: &mut [u8]) -> KResult<()> {
        if self.transport.epoch.get() != self.epoch
            || lba >= self.blocks
            || out.len() != self.block_size
        {
            return Err(Error::IO);
        }
        let c = crate::usb_mass::read_block(lba as u32);
        if self.transport.bus.borrow_mut().command(&c, out)? {
            Ok(())
        } else {
            Err(Error::IO)
        }
    }
}
impl yarix_fs::BlockDevice for Disk {
    fn block_size(&self) -> usize {
        self.block_size
    }
    fn num_blocks(&self) -> u64 {
        self.blocks
    }
    fn read_only(&self) -> bool {
        self.transport.optical
    }
    fn read_blocks(&self, lba: u64, out: &mut [u8]) -> yarix_fs::Result<()> {
        if !out.len().is_multiple_of(self.block_size) {
            return Err(yarix_fs::Error::Invalid);
        }
        for (i, b) in out.chunks_exact_mut(self.block_size).enumerate() {
            self.sector(lba.checked_add(i as u64).ok_or(yarix_fs::Error::Io)?, b)
                .map_err(|_| yarix_fs::Error::Io)?;
        }
        Ok(())
    }
    fn write_blocks(&self, lba:u64, data:&[u8]) -> yarix_fs::Result<()> {
        if self.transport.optical || self.epoch != self.transport.epoch.get() || self.block_size!=512 ||
            data.len()%512!=0 || lba.checked_add((data.len()/512) as u64).is_none_or(|n|n>self.blocks) {
            return Err(yarix_fs::Error::ReadOnly)
        }
        for (i,b) in data.chunks_exact(512).enumerate() {
            let mut c=crate::usb_mass::read_block((lba+i as u64) as u32); c[0]=0x2a;
            let mut sector=[0;512];sector.copy_from_slice(b);
            if self.transport.bus.borrow_mut().command(&c,&mut sector)!=Ok(true){return Err(yarix_fs::Error::Io)}
        }
        Ok(())
    }
    fn flush(&self) -> yarix_fs::Result<()> {
        if self.transport.bus.borrow_mut().command(&[0x35,0,0,0,0,0,0,0,0,0],&mut [])==Ok(true){Ok(())}else{Err(yarix_fs::Error::Io)}
    }
}
struct Drive {
    ejected:Cell<bool>,
    bus: RefCell<Transport>,
    epoch: Cell<u64>,
    optical: bool,
    partitions: RefCell<alloc::vec::Vec<yarixos_abi::hardware::Node>>,
    roots: RefCell<alloc::vec::Vec<readonly_nodes::Mounted>>,
    state: Cell<Option<crate::bootlog::DeviceState>>,
    geometry: Cell<(u64, usize)>,
}
// SAFETY: single CPU, only boot and serialized syscalls access the registry.
// Controller IRQs acknowledge transfers without entering storage.
unsafe impl Sync for Drive {}
static DRIVES: [crate::once::Once<Arc<Drive>>; 8] = [const { crate::once::Once::new() }; 8];
fn state(slot: usize, d: &Drive, next: crate::bootlog::DeviceState) {
    if d.state.replace(Some(next)) != Some(next) {
        crate::bootlog::device(
            next,
            &format!(
                "USB {} /media/usb{slot}",
                if d.optical { "CD drive" } else { "disk" }
            ),
        );
    }
}
fn refresh(slot: usize, d: &Arc<Drive>) {
    let transport=d.bus.borrow();
    let lost=if !transport.bus.connected(transport.addr){Some(crate::bootlog::DeviceState::Removed)}else if transport.failed{Some(crate::bootlog::DeviceState::Failed)}else{None};
    drop(transport);
    if let Some(event)=lost{
        if d.state.get() != Some(event) {
            d.roots.borrow_mut().clear();
            d.partitions.borrow_mut().clear();
            d.epoch.set(d.epoch.get().wrapping_add(1));
        }
        d.bus.borrow_mut().failed=true;d.geometry.set((0,0));state(slot,d,event);return
    }
    // A partitioned disk can be healthy even when none of its filesystems has a
    // removable-volume driver. Do not rescan it on every desktop inventory poll.
    if d.ejected.get() || (!d.optical && d.geometry.get().0 != 0) {return}
    if !d.roots.borrow().is_empty() {
        if !d.optical {
            return;
        }
        if d.bus.borrow_mut().command(&crate::usb_mass::READY, &mut []) == Ok(true) {
            return;
        }
        d.roots.borrow_mut().clear();
        d.epoch.set(d.epoch.get() + 1);
        state(slot, d, crate::bootlog::DeviceState::MediaChanged);
    }
    let cap = crate::usb_mass::capacity(|cmd, b| d.bus.borrow_mut().command(cmd, b), || Error::IO);
    let (blocks, block_size) = match cap {
        Ok(Some(v)) => v,
        Ok(None) => {
            d.geometry.set((0, 0));
            state(slot, d, crate::bootlog::DeviceState::NoMedia);
            return;
        }
        Err(_) => {
            d.geometry.set((0, 0));
            state(slot, d, crate::bootlog::DeviceState::Failed);
            return;
        }
    };
    d.geometry.set((blocks, block_size));
    let disk = Arc::new(Disk {
        transport: d.clone(),
        epoch: d.epoch.get(),
        blocks,
        block_size,
    });
    if block_size == 512 {
        *d.partitions.borrow_mut() = crate::storage_inventory::partitions(&*disk, 0x80000000 | slot as u32);
    }
    let root = if block_size == 2048 {
        fat::optical(&disk).into_iter().map(|root| readonly_nodes::Mounted{root,label:"ISO 9660",sectors:blocks,slot:None}).collect()
    } else {
        let mut b = [0; 512];
        disk.sector(0, &mut b)
            .ok()
            .map(|_| readonly_nodes::volumes(disk.clone(), &b)).unwrap_or_default()
    };
    let mounted = !root.is_empty();
    *d.roots.borrow_mut() = root;
    state(
        slot,
        d,
        if mounted || !d.partitions.borrow().is_empty() {
            crate::bootlog::DeviceState::Ready
        } else {
            crate::bootlog::DeviceState::Failed
        },
    );
}
pub fn backup_read(slot: usize, lba: u64, out: &mut [u8]) -> KResult<()> {
    let d = DRIVES.get(slot).and_then(|r| r.get()).ok_or(Error::NOT_FOUND)?;
    let (blocks, block_size) = d.geometry.get();
    if block_size == 0 || !out.len().is_multiple_of(block_size) ||
        lba.checked_add((out.len()/block_size) as u64).is_none_or(|end| end > blocks) {
        return Err(Error::INVALID);
    }
    let disk = Disk {transport:d.clone(), epoch:d.epoch.get(), blocks, block_size};
    for (offset,sector) in out.chunks_exact_mut(block_size).enumerate() {
        disk.sector(lba + offset as u64, sector)?;
    }
    Ok(())
}
pub fn resize(slot: usize, part: usize, mib: u64, token: u64) -> KResult<u64> {
    let d = DRIVES
        .get(slot)
        .and_then(|r| r.get())
        .ok_or(Error::NOT_FOUND)?;
    if d.optical || d.ejected.get() || !d.bus.borrow().bus.connected(d.bus.borrow().addr) {
        return Err(Error::READ_ONLY);
    }
    let mut mode = [0u8; 4];
    if d.bus
        .borrow_mut()
        .command(&[0x1a, 8, 0x3f, 0, 4, 0], &mut mode)?
        && mode[2] & 0x80 != 0
    {
        return Err(Error::READ_ONLY);
    }
    let (blocks, block_size) = d.geometry.get();
    let disk = Disk {
        transport: d.clone(),
        epoch: d.epoch.get(),
        blocks,
        block_size,
    };
    // All storage syscalls on this guest serialize on the boot CPU. Retire open nodes before resuming clients.
    let result = yarix_fs::resize::physical(&disk, part, mib, token).map_err(crate::disk::errno);
    if token != 0 {
        d.epoch.set(d.epoch.get() + 1);
        d.roots.borrow_mut().clear();
        d.geometry.set((0,0));
        refresh(slot, d);
    }
    result
}
pub fn inventory() -> impl Iterator<Item = yarixos_abi::hardware::Node> {
    use yarixos_abi::hardware as hw;
    DRIVES
        .iter()
        .enumerate()
        .filter_map(|(slot, r)| {
            let d = r.get()?;
            refresh(slot, d);
            let (blocks, size) = d.geometry.get();
            let mut device = hw::Device {
                category: hw::DISK,
                first: size as u32,
                second: 1,
                blocks,
                ..hw::Device::EMPTY
            };
            let name = format!(
                "USB {} {} ({})",
                if d.optical { "CD" } else { "disk" },
                slot,
                d.state.get().map_or("Detected", |s| s.label())
            );
            let n = name.len().min(device.name.len());
            device.name[..n].copy_from_slice(&name.as_bytes()[..n]);
            let disk_node = hw::Node::new(
                device,
                0x80000000 | slot as u32,
                hw::BUS_USB,
                if d.state.get() == Some(crate::bootlog::DeviceState::Failed) {
                    hw::FAILED
                } else {
                    hw::BOUND
                },
                "USB mass storage",
            );
            let mut nodes = alloc::vec![disk_node];
            if blocks > 0 {
                nodes.extend_from_slice(&d.partitions.borrow());
            }
            Some(nodes)
        })
        .flatten()
}
fn media_id(slot:usize,partition:Option<usize>,epoch:u64)->u64 {
    (epoch<<32) | partition.map_or(3+slot as u64,|p|100+slot as u64*2048+p as u64)
}
pub fn eject(id:u64)->KResult<()> {
    for (slot,entry) in DRIVES.iter().enumerate(){
        let Some(d)=entry.get() else{continue};
        if !d.roots.borrow().iter().any(|v|media_id(slot,v.slot,d.epoch.get())==id){continue}
        if d.optical {
            if !d.bus.borrow_mut().command(&[0x1b,0,0,0,2,0],&mut [])?{return Err(Error::IO)}
        }else{d.ejected.set(true)}
        d.epoch.set(d.epoch.get()+1);
        d.roots.borrow_mut().clear();
        state(slot,d,crate::bootlog::DeviceState::Removed);
        return Ok(())
    }
    Err(Error::NOT_FOUND)
}
pub fn stats(path: &str) -> Option<yarixos_abi::StatFs> {
    if (path == "/shared" || path.starts_with("/shared/")) && crate::shared::root().is_some() {
        let mut st = yarixos_abi::StatFs { fs_id: 11, block_size: 4096, flags: yarixos_abi::fs::FLAG_READ_ONLY, ..Default::default() };
        st.name[..9].copy_from_slice(b"virtio-9p");
        return Some(st);
    }
    let name = path.strip_prefix("/media/")?.split('/').next()?;
    let (i, part)=parse_name(name)?;
    let d=DRIVES[i].get()?;
    let (_,size)=d.geometry.get();
    let roots=d.roots.borrow();
    let vol=roots.iter().find(|v|v.slot==part)?;
    let (blocks,label)=(vol.sectors,vol.label);
    let mut st = yarixos_abi::StatFs {
        fs_id: media_id(i,part,d.epoch.get()),
        block_size: size as u32,
        total_blocks: blocks,
        flags: yarixos_abi::fs::FLAG_READ_ONLY,
        ..Default::default()
    };
    st.name[..label.len()].copy_from_slice(label.as_bytes());
    Some(st)
}
const NAMES: [&str; 8] = [
    "usb0", "usb1", "usb2", "usb3", "usb4", "usb5", "usb6", "usb7",
];
fn parse_name(name: &str) -> Option<(usize, Option<usize>)> {
    let (name, part) = match name.split_once('p') {
        Some((name, n)) => (name, Some(n.parse().ok()?)),
        None => (name, None),
    };
    Some((NAMES.iter().position(|n| *n == name)?, part))
}
pub(super) fn disconnect(port: usize) {
    for (i, entry) in DRIVES.iter().enumerate() {
        if let Some(d) = entry.get() {
            if matches!(&d.bus.borrow().bus, Bus::Xhci(b) if b.port == port) {
                refresh(i, d);
            }
        }
    }
}

pub fn attach(bus: Bus, addr: u8, pipes: [(u8, usize); 2]) -> bool {
    let mut t = Transport {
        bus,
        addr,
        pipes,
        toggles: [false; 2],
        tag: 0,
        failed: false,
    };
    let mut inquiry = [0; 36];
    if t.command(&[0x12, 0, 0, 0, 36, 0], &mut inquiry) != Ok(true) {
        return false;
    }
    // Reuse a detached port without allowing old file handles to read the new medium.
    if let Bus::Xhci(new) = &t.bus {
        for (i, entry) in DRIVES.iter().enumerate() {
            let Some(d) = entry.get() else { continue };
            if d.optical == (inquiry[0] & 31 == 5)
                && d.state.get() == Some(crate::bootlog::DeviceState::Removed)
                && matches!(&d.bus.borrow().bus, Bus::Xhci(old) if old.port == new.port)
            {
                *d.bus.borrow_mut() = t;
                d.ejected.set(false);
                state(i, d, crate::bootlog::DeviceState::Attached);
                refresh(i, d);
                return true;
            }
        }
    }
    let Some((i, slot)) = DRIVES.iter().enumerate().find(|(_, s)| s.get().is_none()) else {
        return false;
    };
    let d = Arc::new(Drive {
        ejected:Cell::new(false),
        bus: RefCell::new(t),
        epoch: Cell::new(0),
        optical: inquiry[0] & 31 == 5,
        partitions:RefCell::default(),
        roots: RefCell::default(),
        state: Cell::new(None),
        geometry: Cell::new((0, 0)),
    });
    let _ = slot.set(d.clone());
    state(i, &d, crate::bootlog::DeviceState::Attached);
    refresh(i, &d);
    true
}
struct Mounts;
impl Node for Mounts {
    fn kind(&self) -> u32 {
        KIND_DIR
    }
    fn size(&self) -> u64 {
        DRIVES
            .iter()
            .filter_map(|s| s.get())
            .map(|d| d.roots.borrow().len() as u64)
            .sum()
    }
    fn read_at(&self, _: u64, _: &mut [u8]) -> KResult<usize> {
        Err(Error::IS_DIR)
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>> {
        let (i, part) = parse_name(name).ok_or(Error::NOT_FOUND)?;
        let d = DRIVES[i].get().ok_or(Error::NOT_FOUND)?;
        refresh(i, d);
        d.roots
            .borrow()
            .iter()
            .find(|v| v.slot == part)
            .map(|v| v.root.clone())
            .ok_or(Error::NOT_FOUND)
    }
    fn readdir(&self, c: u64, out: &mut [DirEntry]) -> KResult<(usize, u64)> {
        if c == 0 {
            for (i, d) in DRIVES.iter().enumerate() {
                if let Some(d) = d.get() {
                    refresh(i, d)
                }
            }
        }
        let mut n = 0;
        let mut idx = 0;
        for (slot, drive) in DRIVES.iter().enumerate() {
            let Some(d) = drive.get() else { continue };
            for v in d.roots.borrow().iter() {
                if idx >= c && n < out.len() {
                    let name = match v.slot {
                        Some(p) => format!("usb{slot}p{p}"),
                        None => format!("usb{slot}"),
                    };
                    out[n] = fs::dirent(&name, KIND_DIR, 0, 0);
                    n += 1;
                }
                idx += 1;
            }
        }
        Ok((n, c + n as u64))
    }
}
#[path = "../../procfs.rs"]
pub(crate) mod procfs;
pub fn path(raw: &[u8]) -> Option<KResult<Arc<dyn Node>>> {
    let path = core::str::from_utf8(raw).ok()?;
    let mut parts = alloc::vec::Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    let root: Arc<dyn Node> = match parts.first().copied() {
        Some("media") => Arc::new(Mounts),
        Some("shared") => crate::shared::root()?,
        _ => return None,
    };
    Some(
        parts[1..]
            .iter()
            .try_fold(root, |n, p| n.lookup(p)),
    )
}
