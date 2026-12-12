//! Intel ICH AC'97 PCM-out. The boot CPU serializes setup, syscalls and IRQs.
//! Descriptors and sample buffers stay owned by the driver for its lifetime.
use super::{console, pci::Function};
use core::arch::asm;
use yarixos_abi::err;
struct Device {
    bdf: u32,
    out: u16,
}
static DEVICE: crate::once::Once<Device> = crate::once::Once::new();
fn word(port: u16, value: u16) {
    // SAFETY: the PCI probe validated this I/O BAR and only this driver programs it.
    unsafe { asm!("out dx,ax",in("dx")port,in("ax")value,options(nostack,nomem)) }
}
fn dword(port: u16, value: u32) {
    // SAFETY: the PCI probe validated this I/O BAR and only this driver programs it.
    unsafe { asm!("out dx,eax",in("dx")port,in("eax")value,options(nostack,nomem)) }
}
fn io_bar(f: Function, offset: u8, length: u32) -> Option<u16> {
    let bar = f.read(offset);
    let base = bar & !3;
    (bar & 1 != 0 && base != 0 && base <= 65536 - length).then_some(base as u16)
}
pub fn init() {
    let Some(dev) = super::pci::devices().iter().find(|d| d.ids == 0x8086_2415) else {
        return;
    };
    let f = Function::from_bdf(dev.first);
    let (Some(mixer), Some(bus)) = (io_bar(f, 0x10, 256), io_bar(f, 0x14, 64)) else {
        return;
    };
    let irq = f.read_width(0x3c, 1) as u8;
    if !matches!(irq,3|5..=7|9..=11|13..=15) {
        return;
    }
    f.write(4, 2, (f.read_width(4, 2) | 5) & !0x400);
    dword(bus + 0x2c, 2); // Release the AC-link cold reset, stereo output.
    word(mixer, 0);
    word(mixer + 2, 0); // Master and PCM DAC unmuted, unity gain.
    word(mixer + 0x18, 0x0808);
    let device = Device {
        bdf: dev.first,
        out: bus + 0x10,
    };
    let _ = DEVICE.set(device);
    let pic = if irq < 8 { 0x21 } else { 0xa1 };
    console::write(pic, console::read(pic) & !(1 << (irq % 8)));
    console::write(0x21, console::read(0x21) & !4);
    crate::warn!("audio: Intel AC97 ready, stereo 48000 Hz (IRQ {})", irq);
}
pub fn bound(bdf: u32) -> bool {
    DEVICE.get().is_some_and(|d| d.bdf == bdf)
}
pub fn ready() -> bool {
    DEVICE.is_ready()
}
pub fn stop() {
    if let Some(d) = DEVICE.get() {
        console::write(d.out + 11, 0)
    }
}
pub fn prepare() -> Result<(), i64> {
    let d = DEVICE.get().ok_or(err::NOT_FOUND)?;
    console::write(d.out + 11, 2); // Reset the halted output engine and its current descriptor.
    if console::read(d.out + 11) & 2 != 0 {
        return Err(err::BUSY);
    }
    Ok(())
}
pub fn play(descriptors: usize, entries: usize) {
    let d = DEVICE.get().unwrap();
    dword(d.out, descriptors as u32);
    word(d.out + 6, 0x1c);
    console::write(d.out + 5, (entries - 1) as u8);
    console::write(d.out + 11, 1 | 4 | 8);
}
pub fn irq() {
    let Some(d) = DEVICE.get() else { return };
    let status = console::read(d.out + 6) & 0x1c;
    if status == 0 {
        return;
    }
    word(d.out + 6, status as u16);
    if status & 0x14 != 0 {
        console::write(d.out + 11, 0);
        super::audio::complete(status);
    }
}
