//! Native PCI NVMe, one namespace, one outstanding command. As with AHCI,
//! kernel entry serializes disk access on the boot CPU. DMA pages are pinned
//! for the life of the controller, including after a failed or timed-out I/O.
use super::{console, memory, pci::Function, tasks};
use crate::once::Once;
use core::{
    arch::asm,
    cell::Cell,
    sync::atomic::{AtomicUsize, Ordering, fence},
};
use yarix_fs::{BlockDevice, Error, Result};

const BASE: usize = 0xffff_c200_0000_0000;
const DEPTH: usize = 16;
static HOST: Once<(Function, usize, u8)> = Once::new();
// Aligned completion status address with the expected phase in bit zero.
static PENDING: AtomicUsize = AtomicUsize::new(0);

pub fn probe(f: Function) {
    let lo = f.read(0x10);
    let irq = f.read(0x3c) as u8;
    if !matches!(lo & 7, 0 | 4) || !matches!(irq, 3 | 5..=7 | 9..=11 | 13..=15) {
        return;
    }
    let hi = if lo & 4 != 0 { f.read(0x14) } else { 0 };
    let pa = ((hi as usize) << 32) | (lo as usize & !15);
    if pa != 0 && pa & 4095 == 0 && pa < (1usize << 52) - 8192 {
        let _ = HOST.set((f, pa, irq));
    }
}
pub fn bdf() -> Option<u32> {
    HOST.get().map(|h| h.0.bdf())
}
pub fn map(root: &memory::Root) {
    if let Some(&(_, pa, _)) = HOST.get() {
        for off in [0, 4096] {
            root.map_borrowed(BASE + off, pa + off, memory::NX | memory::WRITE | 0x18);
        }
    }
}
fn read(p: usize) -> u32 {
    // SAFETY: aligned, mapped device register or pinned completion word.
    unsafe { (p as *const u32).read_volatile() }
}
fn write(off: usize, v: u32) {
    // SAFETY: supervisor MMIO mapping covers registers and validated doorbells.
    unsafe { ((BASE + off) as *mut u32).write_volatile(v) }
}
fn address(off: usize, pa: usize) {
    write(off, pa as u32);
    write(off + 4, (pa >> 32) as u32)
}
fn sleep_irq() {
    // SAFETY: called with IF clear. Wake on device completion or PIT timeout.
    unsafe { asm!("sti", "hlt", "cli", options(nostack)) }
}
fn ready(on: bool) -> bool {
    let start = tasks::nested_ticks();
    loop {
        let status = read(BASE + 0x1c);
        if (status & 1 != 0) == on {
            return true;
        }
        if tasks::nested_ticks().wrapping_sub(start) >= 500 {
            return false;
        }
        sleep_irq();
    }
}
pub fn irq() {
    let token = PENDING.load(Ordering::Acquire);
    if token != 0 && ((read(token & !1) >> 16) & 1) == (token & 1) as u32 {
        // Deassert INTx until the waiter consumes this entry and advances CQH.
        write(0x0c, 1);
        PENDING.store(0, Ordering::Release);
    }
}

struct Queue {
    sq: usize,
    cq: usize,
    id: u32,
    door: usize,
    stride: usize,
    index: Cell<usize>,
    phase: Cell<bool>,
    failed: Cell<bool>,
}
impl Queue {
    fn new(id: u32, stride: usize) -> Self {
        Self {
            sq: memory::pages(0),
            cq: memory::pages(0),
            id,
            door: 0x1000 + 2 * id as usize * stride,
            stride,
            index: Cell::new(0),
            phase: Cell::new(true),
            failed: Cell::new(false),
        }
    }
    fn submit(&self, op: u8, ns: u32, pa: usize, params: [u32; 3]) -> Result<()> {
        if self.failed.get() {
            return Err(Error::Io);
        }
        let i = self.index.get();
        let mut cmd = [0u32; 16];
        cmd[0] = (i as u32) << 16 | u32::from(op);
        cmd[1] = ns;
        cmd[6] = pa as u32;
        cmd[7] = (pa >> 32) as u32;
        cmd[10..13].copy_from_slice(&params);
        // SAFETY: queue is idle, slot i is in the private 4 KiB submission page.
        unsafe { ((self.sq + i * 64) as *mut [u32; 16]).write_volatile(cmd) }
        let cqe = self.cq + 16 * i;
        let next = (i + 1) % DEPTH;
        let start = tasks::nested_ticks();
        PENDING.store((cqe + 12) | self.phase.get() as usize, Ordering::Release);
        fence(Ordering::Release);
        write(self.door, next as u32);
        while PENDING.load(Ordering::Acquire) != 0 {
            if tasks::nested_ticks().wrapping_sub(start) >= 500 {
                write(0x0c, 1);
                PENDING.store(0, Ordering::Release);
                self.failed.set(true);
                crate::warn!("NVMe queue {} command {op} timed out", self.id);
                return Err(Error::Io);
            }
            sleep_irq();
        }
        let status = read(cqe + 12);
        let sqid = read(cqe + 8) >> 16;
        self.index.set(next);
        if next == 0 {
            self.phase.set(!self.phase.get())
        }
        write(self.door + self.stride, next as u32);
        write(0x10, 1);
        if sqid != self.id || status & 0xffff != i as u32 || status >> 17 != 0 {
            self.failed.set(true);
            crate::warn!("NVMe queue {} command {op} status {status:#x}", self.id);
            return Err(Error::Io);
        }
        Ok(())
    }
}
pub struct Disk {
    io: Queue,
    buf: usize,
    sectors: u64,
}
impl Disk {
    pub fn new() -> Option<Self> {
        let &(f, _, line) = HOST.get()?;
        f.write(4, 2, (f.read(4) | 6) & !0x400);
        let cap = read(BASE);
        let high = read(BASE + 4);
        let stride = 4usize << (high & 15);
        if (cap & 0xffff) + 1 < DEPTH as u32
            || high & (1 << 5) == 0
            || high & 0xf0000 != 0
            || 3 * stride >= 4096
        {
            return None;
        }
        write(0x0c, u32::MAX);
        write(0x14, 0);
        if !ready(false) {
            return None;
        }
        let admin = Queue::new(0, stride);
        let size = DEPTH as u32 - 1;
        write(0x24, size | (size << 16));
        address(0x28, admin.sq);
        address(0x30, admin.cq);
        write(0x14, 1 | (6 << 16) | (4 << 20));
        if !ready(true) {
            return None;
        }
        let port = if line < 8 { 0x21 } else { 0xa1 };
        console::write(port, console::read(port) & !(1 << (line % 8)));
        write(0x10, 1);
        let buf = memory::pages(0);
        // Identify namespace 1. Only plain 512-byte LBAs fit the disk adapter.
        admin.submit(6, 1, buf, [0; 3]).ok()?;
        let sectors = read(buf) as u64 | ((read(buf + 4) as u64) << 32);
        let format = (read(buf + 24) >> 16) & 0xff; // FLBAS is byte 26.
        let lbaf = read(buf + 128 + 4 * (format & 15) as usize);
        if sectors == 0 || format & 0x70 != 0 || lbaf & 0xffffff != 9 << 16 {
            crate::warn!("NVMe: namespace 1 unavailable or unsupported LBA format");
            return None;
        }
        let io = Queue::new(1, stride);
        // Request one queue pair, then create contiguous CQ (INTx vector 0) and SQ.
        admin.submit(9, 0, 0, [7, 0, 0]).ok()?;
        admin.submit(5, 0, io.cq, [1 | (size << 16), 3, 0]).ok()?;
        admin
            .submit(1, 0, io.sq, [1 | (size << 16), 1 | (1 << 16), 0])
            .ok()?;
        crate::warn!("NVMe namespace 1: {sectors} sectors, IRQ {line}");
        Some(Self { io, buf, sectors })
    }
    fn check(&self, lba: u64, n: usize) -> Result<()> {
        if self.io.failed.get()
            || !n.is_multiple_of(512)
            || lba
                .checked_add((n / 512) as u64)
                .is_none_or(|end| end > self.sectors)
        {
            return Err(Error::Io);
        }
        Ok(())
    }
    fn transfer(&self, op: u8, lba: u64, n: usize) -> Result<()> {
        self.io.submit(
            op,
            1,
            self.buf,
            [lba as u32, (lba >> 32) as u32, (n / 512 - 1) as u32],
        )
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
        self.check(lba, out.len())?;
        for (i, b) in out.chunks_mut(4096).enumerate() {
            self.transfer(2, lba + i as u64 * 8, b.len())?;
            // SAFETY: completed inbound DMA to a distinct, pinned bounce page.
            unsafe {
                core::ptr::copy_nonoverlapping(self.buf as *const u8, b.as_mut_ptr(), b.len())
            }
        }
        Ok(())
    }
    fn write_blocks(&self, lba: u64, data: &[u8]) -> Result<()> {
        self.check(lba, data.len())?;
        for (i, b) in data.chunks(4096).enumerate() {
            // SAFETY: no outstanding command, chunk fits the private bounce page.
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), self.buf as *mut u8, b.len()) }
            self.transfer(1, lba + i as u64 * 8, b.len())?;
        }
        Ok(())
    }
    fn flush(&self) -> Result<()> {
        self.io.submit(0, 1, 0, [0; 3])
    }
}
