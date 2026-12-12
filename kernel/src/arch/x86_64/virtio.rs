//! Modern virtio PCI configuration access via the optional PCI_CFG capability.
//! This access method also works for firmware-assigned 64-bit BARs.
use super::{memory, pci::Function};
use crate::once::Once;
use core::{
    arch::asm,
    sync::atomic::{AtomicU32, Ordering, fence},
};
#[derive(Clone, Copy)]
struct Region {
    bar: u8,
    off: u32,
    len: u32,
}
#[derive(Clone, Copy)]
pub struct Device {
    f: Function,
    cfg: u8,
    common: Region,
    notify: Region,
    isr: Region,
    device: Region,
    mult: u32,
    irq: u8,
}
static BLOCK: Once<Device> = Once::new();
static SHARE: Once<Device> = Once::new();
static NET: Once<Device> = Once::new();
static INTERRUPTS: AtomicU32 = AtomicU32::new(0);
impl Device {
    pub fn bdf(&self)->u32{self.f.bdf()}
    pub fn probe(f: Function, kind: &str) {
        let mut regs = [None; 4];
        let mut cfg = None;
        let mut mult = 0;
        let mut cap = (f.read(0x34) & 0xfc) as u8;
        let mut seen = 0u64;
        while cap >= 0x40 && cap <= 0xec && seen & (1u64 << (cap / 4)) == 0 {
            seen |= 1u64 << (cap / 4);
            let h = f.read(cap);
            let kind = h >> 24;
            if h & 255 == 9 && ((h >> 16) & 255) >= 16 {
                if (1..=4).contains(&kind) {
                    let r = Region {
                        bar: f.read(cap + 4) as u8,
                        off: f.read(cap + 8),
                        len: f.read(cap + 12),
                    };
                    if r.bar < 6 && r.len > 0 && r.off.checked_add(r.len).is_some() {
                        regs[(kind - 1) as usize] = Some(r);
                    }
                    if kind == 2 && (h >> 16) & 255 >= 20 {
                        mult = f.read(cap + 16);
                    }
                } else if kind == 5 && (h >> 16) & 255 >= 20 {
                    cfg = Some(cap);
                }
            }
            cap = ((h >> 8) & 0xfc) as u8;
        }
        let ([Some(common), Some(notify), Some(isr), Some(device)], Some(cfg)) = (regs, cfg) else {
            return;
        };
        let irq = f.read(0x3c) as u8;
        if !(3..=15).contains(&irq) || matches!(irq, 4 | 12) {
            crate::warn!("virtio: no legacy IRQ route ({irq})");
            return;
        }
        if common.len < 56 || isr.len < 1 || notify.len < 2 {
            return;
        }
        let dev = Self {
            f,
            cfg,
            common,
            notify,
            isr,
            device,
            mult,
            irq,
        };
        let _ = match kind { "virtio-net" => NET.set(dev), "virtio-9p" => SHARE.set(dev), _ => BLOCK.set(dev) };
    }
    fn select(&self, r: Region, off: u32, width: u8) {
        assert!(
            off.checked_add(width as u32)
                .is_some_and(|end| end <= r.len)
        );
        self.f.write(self.cfg + 4, 1, r.bar as u32);
        self.f.write(self.cfg + 8, 4, r.off + off);
        self.f.write(self.cfg + 12, 4, width as u32);
    }
    fn get(&self, r: Region, off: u32, w: u8) -> u32 {
        self.select(r, off, w);
        self.f.read_width(self.cfg + 16, w)
    }
    fn set(&self, r: Region, off: u32, w: u8, v: u32) {
        self.select(r, off, w);
        self.f.write(self.cfg + 16, w, v);
    }
    pub fn config(&self, off: u32, w: u8) -> u32 {
        self.get(self.device, off, w)
    }
    pub fn config_len(&self) -> u32 {
        self.device.len
    }
    pub fn begin(&self, wanted: u32) -> Option<u32> {
        self.f.write(4, 2, (self.f.read(4) | 6) & !0x400);
        self.set(self.common, 20, 1, 0);
        if self.get(self.common, 20, 1) != 0 {
            return None;
        }
        self.set(self.common, 20, 1, 3);
        self.set(self.common, 0, 4, 1);
        if self.get(self.common, 4, 4) & 1 == 0 {
            return None;
        }
        self.set(self.common, 0, 4, 0);
        let features = self.get(self.common, 4, 4) & wanted;
        self.set(self.common, 8, 4, 0);
        self.set(self.common, 12, 4, features);
        self.set(self.common, 8, 4, 1);
        self.set(self.common, 12, 4, 1);
        self.set(self.common, 20, 1, 11);
        (self.get(self.common, 20, 1) & 8 != 0).then_some(features)
    }
    pub fn queue(&self, id: u16) -> Option<Queue> {
        self.set(self.common, 22, 2, id as _);
        let n = self.get(self.common, 24, 2).min(16) as u16;
        if n < 4 || !n.is_power_of_two() || self.get(self.common, 28, 2) != 0 {
            return None;
        }
        let notify = self.get(self.common, 30, 2).checked_mul(self.mult)?;
        if notify.checked_add(2)? > self.notify.len {
            return None;
        }
        let page = memory::pages(0);
        let avail = page + 512;
        let used = page + 1024;
        self.set(self.common, 24, 2, n as _);
        for (field, address) in [(32, page), (40, avail), (48, used)] {
            self.set(self.common, field, 4, address as u32);
            self.set(self.common, field + 4, 4, (address >> 32) as u32);
        }
        self.set(self.common, 28, 2, 1);
        Some(Queue {
            page,
            avail,
            used,
            n,
            id,
            notify,
            sent: 0,
            completed: 0,
        })
    }
    pub fn enable(&self) {
        let port = if self.irq < 8 { 0x21 } else { 0xa1 };
        super::console::write(port, super::console::read(port) & !(1 << (self.irq % 8)));
        super::console::write(0x21, super::console::read(0x21) & !4);
        self.set(self.common, 20, 1, 15);
    }
}
pub fn share() -> Option<&'static Device> { SHARE.get() }
pub fn block() -> Option<&'static Device> {
    BLOCK.get()
}
pub fn net() -> Option<&'static Device> {
    NET.get()
}
#[unsafe(no_mangle)]
extern "sysv64" fn pci_interrupt() {
    super::battery::ec::irq();
    super::ethernet::irq();
    super::ac97::irq();
    super::hda::irq();
    super::uhci::irq();
    super::xhci::irq();
    super::ahci::irq();
    super::nvme::irq();
    for d in [block(), net(), share()].into_iter().flatten() {
        if d.get(d.isr, 0, 1) != 0 {
            INTERRUPTS.fetch_add(1, Ordering::Relaxed);
        }
    }
}
pub struct Queue {
    page: usize,
    avail: usize,
    used: usize,
    n: u16,
    id: u16,
    notify: u32,
    sent: u16,
    completed: u16,
}
impl Queue {
    pub fn desc(&self, index: u16, addr: usize, len: usize, flags: u16, next: u16) {
        assert!(index < self.n);
        let p = self.page + 16 * index as usize;
        // SAFETY: descriptors are aligned in an exclusively allocated DMA page.
        unsafe {
            (p as *mut u64).write_volatile(addr as _);
            ((p + 8) as *mut u32).write_volatile(len as _);
            ((p + 12) as *mut u16).write_volatile(flags);
            ((p + 14) as *mut u16).write_volatile(next);
        }
    }
    pub fn submit(&mut self, d: &Device, head: u16) {
        let slot = self.sent % (self.n);
        // SAFETY: avail ring fits the allocated page and only the CPU advances its index.
        unsafe {
            ((self.avail + 4 + 2 * slot as usize) as *mut u16).write_volatile(head);
            fence(Ordering::Release);
            self.sent = self.sent.wrapping_add(1);
            ((self.avail + 2) as *mut u16).write_volatile(self.sent);
        }
        fence(Ordering::SeqCst);
        d.set(d.notify, self.notify, 2, self.id as _);
    }
    pub fn pop(&mut self) -> Option<(u32, u32)> {
        // SAFETY: the device publishes initialized used elements before its index.
        unsafe {
            if ((self.used + 2) as *const u16).read_volatile() == self.completed {
                return None;
            }
            fence(Ordering::Acquire);
            let p = self.used + 4 + 8 * (self.completed % self.n) as usize;
            self.completed = self.completed.wrapping_add(1);
            Some((
                (p as *const u32).read_volatile(),
                ((p + 4) as *const u32).read_volatile(),
            ))
        }
    }
    pub fn wait(&mut self) -> bool {
        self.wait_used().is_some()
    }
    pub fn wait_used(&mut self) -> Option<u32> {
        let start = super::tasks::nested_ticks();
        loop {
            if let Some((id, len)) = self.pop() {
                return (id == 0).then_some(len);
            }
            if super::tasks::nested_ticks().wrapping_sub(start) > 200 {
                return None;
            }
            // SAFETY: IRQ gates preserve the kernel context; IF is cleared before inspecting the ring.
            unsafe {
                asm!("sti", "hlt", "cli", options(nostack));
            }
        }
    }
}
