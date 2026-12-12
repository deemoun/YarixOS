//! Firmware-assigned PCI controller resources for the native boot CPU.
use super::{console, memory, pci::Function, tasks};
#[derive(Clone, Copy)]
pub struct Resource {
    pub f: Function,
    phys: usize,
    pub irq: u8,
}
impl Resource {
    pub fn probe(f: Function) -> Option<Self> {
        Self::bar(f).filter(|r| r.has_intx())
    }
    pub fn has_intx(self) -> bool {
        matches!(self.irq,3|5..=7|9..=11|13..=15)
    }
    pub fn bar(f: Function) -> Option<Self> {
        Self::at(f, 16)
    }
    pub fn at(f: Function, offset: u8) -> Option<Self> {
        let lo = f.read(offset);
        let irq = f.read(0x3c) as u8;
        if !matches!(lo & 7, 0 | 4) {
            return None;
        }
        let hi = if lo & 4 != 0 { f.read(offset + 4) } else { 0 };
        let phys = ((hi as usize) << 32) | (lo as usize & !15);
        (phys != 0 && phys & 4095 == 0 && phys < (1usize << 52) - 0x10000).then_some(Self {
            f,
            phys,
            irq,
        })
    }
    pub fn map(self, root: &memory::Root, base: usize, len: usize) {
        for off in (0..len).step_by(4096) {
            root.map_borrowed(
                base + off,
                self.phys + off,
                memory::NX | memory::WRITE | 0x18,
            );
        }
    }
    pub fn enable(self) {
        if !self.has_intx() {
            return;
        }
        self.f.write(4, 2, (self.f.read_width(4, 2) | 6) & !0x400);
        let pic = if self.irq < 8 { 0x21 } else { 0xa1 };
        console::write(pic, console::read(pic) & !(1 << (self.irq % 8)));
        console::write(0x21, console::read(0x21) & !4);
    }
}
pub fn sleep_irq() {
    // SAFETY: native entry holds IF clear. Device completion or PIT wakes this CPU.
    unsafe { core::arch::asm!("sti", "hlt", "cli", options(nostack)) }
}
pub fn delay(ticks: u64) {
    let start = tasks::nested_ticks();
    while tasks::nested_ticks().wrapping_sub(start) < ticks {
        sleep_irq()
    }
}
pub fn wait(ticks: u64, ready: impl Fn() -> bool) -> bool {
    let start = tasks::nested_ticks();
    while !ready() {
        if tasks::nested_ticks().wrapping_sub(start) >= ticks {
            return false;
        }
        sleep_irq()
    }
    true
}
