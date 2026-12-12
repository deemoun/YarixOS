//! Single-slot SATA DMA. Only ATA disks are claimed; ATAPI boot media stays untouched.
use super::{console, memory, pci::Function, tasks};
use crate::once::Once;
use core::{
    arch::asm,
    cell::Cell,
    sync::atomic::{AtomicUsize, Ordering, fence},
};
use yarix_fs::{BlockDevice, Error, Result};
const BASE: usize = 0xffff_c000_0000_0000;
static HBA: Once<(Function, usize, u8)> = Once::new();
static PORT: AtomicUsize = AtomicUsize::new(0);
pub fn bdf()->Option<u32>{HBA.get().map(|(f,_,_)|f.bdf())}
pub fn probe(f: Function) {
    let bar = f.read(0x24);
    let irq = f.read(0x3c) as u8;
    if bar & 7 == 0 && bar & !15 != 0 && (3..=15).contains(&irq) && !matches!(irq, 4 | 12) {
        let _ = HBA.set((f, (bar & !15) as usize, irq));
    }
}
pub fn map(root: &memory::Root) {
    if let Some((_, pa, _)) = HBA.get() {
        let phys = *pa & !4095;
        for off in [0, 4096, 8192] {
            root.map_borrowed(BASE + off, phys + off, memory::NX | memory::WRITE | 0x18);
        }
    }
}
fn rd(p: usize) -> u32 {
    // SAFETY: callers use aligned 32-bit offsets in the supervisor-only HBA mapping.
    unsafe { (p as *const u32).read_volatile() }
}
fn wr(p: usize, v: u32) {
    // SAFETY: callers own the mapped controller and write defined registers.
    unsafe {
        (p as *mut u32).write_volatile(v);
    }
}
fn wait_for(test: impl Fn() -> bool) -> bool {
    let start = tasks::nested_ticks();
    while !test() {
        if tasks::nested_ticks().wrapping_sub(start) > 200 {
            return false;
        }
        // SAFETY: PIT provides a timeout and disk IRQs wake the boot CPU on completion.
        unsafe {
            asm!("sti", "hlt", "cli", options(nostack));
        }
    }
    true
}
pub fn irq() {
    let p = PORT.load(Ordering::Relaxed);
    if p != 0 {
        let (_, bar, _) = *HBA.get().unwrap();
        let base = BASE + (bar & 4095);
        let status = rd(p + 0x10);
        if status != 0 {
            wr(p + 0x10, status);
            wr(base + 8, 1 << ((p - base - 0x100) / 0x80));
        }
    }
}
pub struct Disk {
    p: usize,
    list: usize,
    table: usize,
    buf: usize,
    sectors: u64,
    failed: Cell<bool>,
}
impl Disk {
    pub fn new() -> Option<Self> {
        let &(f, bar, irq) = HBA.get()?;
        let base = BASE + (bar & 4095);
        f.write(4, 2, (f.read(4) | 6) & !0x400);
        if rd(base + 0x24) & 1 != 0 {
            wr(base + 0x28, rd(base + 0x28) | 2);
            if !wait_for(|| rd(base + 0x28) & 0x11 == 0) {
                return None;
            }
        }
        wr(base + 4, rd(base + 4) | 1 << 31);
        for i in 0..32 {
            if rd(base + 12) & (1 << i) == 0 {
                continue;
            }
            let p = base + 0x100 + 0x80 * i;
            if rd(p + 0x28) & 15 != 3 || rd(p + 0x24) != 0x101 {
                continue;
            }
            if rd(p + 0x38) != 0 || rd(p + 0x34) != 0 {
                continue;
            }
            wr(p + 0x18, rd(p + 0x18) & !1);
            if !wait_for(|| rd(p + 0x18) & (1 << 15) == 0) {
                return None;
            }
            wr(p + 0x18, rd(p + 0x18) & !16);
            if !wait_for(|| rd(p + 0x18) & (1 << 14) == 0) {
                return None;
            }
            let list = memory::pages(0);
            let table = memory::pages(0);
            let buf = memory::pages(0);
            wr(p, list as _);
            wr(p + 4, 0);
            wr(p + 8, (list + 1024) as _);
            wr(p + 12, 0);
            wr(p + 0x30, u32::MAX);
            wr(p + 0x10, u32::MAX);
            wr(base + 8, 1 << i);
            PORT.store(p, Ordering::Relaxed);
            let port = if irq < 8 { 0x21 } else { 0xa1 };
            console::write(port, console::read(port) & !(1 << (irq % 8)));
            console::write(0x21, console::read(0x21) & !4);
            wr(p + 0x14, 0x40000001);
            wr(base + 4, rd(base + 4) | 2);
            wr(p + 0x18, rd(p + 0x18) | 0x11);
            let mut disk = Self {
                p,
                list,
                table,
                buf,
                sectors: 0,
                failed: false.into(),
            };
            disk.issue(0xec, 0, 512).ok()?;
            // SAFETY: completed IDENTIFY DEVICE reply occupies 256 little-endian words.
            let words = unsafe { core::slice::from_raw_parts(buf as *const u16, 256) };
            if words[83] & (1 << 10) == 0
                || (words[106] & 0xd000) == 0x5000 && (words[117] != 256 || words[118] != 0)
            {
                return None;
            }
            disk.sectors = (0..4).fold(0, |v, j| v | ((words[100 + j] as u64) << (16 * j)));
            crate::warn!("AHCI SATA port {i}: {} sectors", disk.sectors);
            return Some(disk);
        }
        None
    }
    fn issue(&self, op: u8, lba: u64, n: usize) -> Result<()> {
        if self.failed.get() || n > 4096 || !n.is_multiple_of(512) {
            return Err(Error::Io);
        }
        let write = op == 0x35;
        if !wait_for(|| rd(self.p + 0x20) & 0x88 == 0) {
            return Err(Error::Io);
        }
        // SAFETY: the sole slot is idle and the three DMA buffers are exclusively owned.
        unsafe {
            core::ptr::write_bytes(self.table as *mut u8, 0, 144);
            let fis = core::slice::from_raw_parts_mut(self.table as *mut u8, 20);
            fis[0] = 0x27;
            fis[1] = 0x80;
            fis[2] = op;
            fis[7] = 0x40;
            let addr = lba.to_le_bytes();
            fis[4..7].copy_from_slice(&addr[..3]);
            fis[8..11].copy_from_slice(&addr[3..6]);
            if matches!(op, 0x25 | 0x35) {
                fis[12] = (n / 512) as u8;
            }
            (self.list as *mut u32)
                .write_volatile(5 | (u32::from(write) << 6) | (u32::from(n != 0) << 16));
            ((self.list + 4) as *mut u32).write_volatile(0);
            ((self.list + 8) as *mut u64).write_volatile(self.table as _);
            if n != 0 {
                ((self.table + 128) as *mut u64).write_volatile(self.buf as _);
                ((self.table + 140) as *mut u32).write_volatile((n - 1) as _);
            }
        }
        fence(Ordering::Release);
        wr(self.p + 0x38, 1);
        if !wait_for(|| rd(self.p + 0x38) & 1 == 0 || rd(self.p + 0x20) & 1 != 0) {
            self.failed.set(true);
            return Err(Error::Io);
        }
        fence(Ordering::Acquire);
        if rd(self.p + 0x20) & 1 != 0 {
            self.failed.set(true);
            return Err(Error::Io);
        }
        Ok(())
    }
}
impl BlockDevice for Disk {
    fn block_size(&self) -> usize {
        512
    }
    fn num_blocks(&self) -> u64 {
        self.sectors
    }
    fn read_only(&self) -> bool {
        false
    }
    fn read_blocks(&self, lba: u64, out: &mut [u8]) -> Result<()> {
        if !out.len().is_multiple_of(512)
            || lba
                .checked_add((out.len() / 512) as u64)
                .is_none_or(|e| e > self.sectors)
        {
            return Err(Error::Io);
        }
        for (i, b) in out.chunks_mut(4096).enumerate() {
            self.issue(0x25, lba + 8 * i as u64, b.len())?;
            // SAFETY: the device completed its transfer to our bounce buffer.
            unsafe {
                core::ptr::copy_nonoverlapping(self.buf as *const u8, b.as_mut_ptr(), b.len());
            }
        }
        Ok(())
    }
    fn write_blocks(&self, lba: u64, data: &[u8]) -> Result<()> {
        if self.failed.get()
            || !data.len().is_multiple_of(512)
            || lba
                .checked_add((data.len() / 512) as u64)
                .is_none_or(|e| e > self.sectors)
        {
            return Err(Error::Io);
        }
        for (i, b) in data.chunks(4096).enumerate() {
            // SAFETY: exclusive bounded bounce page, no command in flight.
            unsafe {
                core::ptr::copy_nonoverlapping(b.as_ptr(), self.buf as *mut u8, b.len());
            }
            self.issue(0x35, lba + 8 * i as u64, b.len())?;
        }
        Ok(())
    }
    fn flush(&self) -> Result<()> {
        self.issue(0xea, 0, 0)
    }
}
