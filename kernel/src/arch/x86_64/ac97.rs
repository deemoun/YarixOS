//! Intel ICH AC'97 PCM-out. The boot CPU serializes setup, syscalls and IRQs.
//! Descriptors and sample buffers stay owned by the driver for its lifetime.
use super::{console, memory, pci::Function};
use core::{
    arch::asm,
    sync::atomic::{AtomicU8, AtomicUsize, Ordering, fence},
};
use yarixos_abi::err;
const CHUNK: usize = 8192;
const LIMIT: usize = 48000 * 4;
struct Device {
    out: u16,
    descriptors: usize,
    buffers: [usize; LIMIT.div_ceil(CHUNK)],
}
static DEVICE: crate::once::Once<Device> = crate::once::Once::new();
static OWNER: AtomicUsize = AtomicUsize::new(0);
static STATUS: AtomicU8 = AtomicU8::new(0);
static VOLUME: AtomicU8 = AtomicU8::new(65);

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
        out: bus + 0x10,
        descriptors: memory::pages(0),
        buffers: core::array::from_fn(|_| memory::pages(1)),
    };
    let _ = DEVICE.set(device);
    let pic = if irq < 8 { 0x21 } else { 0xa1 };
    console::write(pic, console::read(pic) & !(1 << (irq % 8)));
    console::write(0x21, console::read(0x21) & !4);
    crate::warn!("audio: Intel AC97 ready, stereo 48000 Hz (IRQ {})", irq);
}
pub fn volume() -> Result<u8, i64> {
    DEVICE.get().ok_or(err::NOT_FOUND)?;
    Ok(VOLUME.load(Ordering::Relaxed))
}
pub fn set_volume(value: u8) -> Result<(), i64> {
    volume()?;
    VOLUME.store(value, Ordering::Relaxed);
    Ok(())
}
pub fn start(tid: usize, pcm: &[u8]) -> Result<(), i64> {
    let d = DEVICE.get().ok_or(err::NOT_FOUND)?;
    if pcm.is_empty() || pcm.len() > LIMIT || pcm.len() % 4 != 0 {
        return Err(err::INVALID);
    }
    if OWNER.load(Ordering::Relaxed) != 0 {
        return Err(err::BUSY);
    }
    console::write(d.out + 11, 2); // Reset the halted output engine and its current descriptor.
    if console::read(d.out + 11) & 2 != 0 {
        return Err(err::BUSY);
    }
    let gain = i32::from(VOLUME.load(Ordering::Relaxed));
    for (i, chunk) in pcm.chunks(CHUNK).enumerate() {
        // SAFETY: these permanently owned aligned DMA buffers are idle until RUN is set.
        unsafe {
            let buf = core::slice::from_raw_parts_mut(d.buffers[i] as *mut i16, chunk.len() / 2);
            for (sample, bytes) in buf.iter_mut().zip(chunk.chunks_exact(2)) {
                *sample = (i32::from(i16::from_le_bytes([bytes[0], bytes[1]])) * gain / 100) as i16;
            }
            let entry = (d.descriptors as *mut u32).add(2 * i);
            entry.write_volatile(d.buffers[i] as u32);
            entry.add(1).write_volatile((chunk.len() / 2) as u32);
        }
    }
    fence(Ordering::SeqCst);
    STATUS.store(0, Ordering::Relaxed);
    OWNER.store(tid, Ordering::Relaxed);
    dword(d.out, d.descriptors as u32);
    word(d.out + 6, 0x1c);
    console::write(d.out + 5, (pcm.len().div_ceil(CHUNK) - 1) as u8);
    console::write(d.out + 11, 1 | 4 | 8); // Run, last valid buffer and FIFO-error interrupts.
    Ok(())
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
        STATUS.store(status, Ordering::Release);
    }
}
pub fn owns(tid: usize) -> bool {
    OWNER.load(Ordering::Relaxed) == tid
}
pub fn done(tid: usize) -> bool {
    owns(tid) && STATUS.load(Ordering::Acquire) != 0
}
pub fn finish(tid: usize) -> Result<(), i64> {
    if !owns(tid) {
        return Ok(());
    }
    let d = DEVICE.get().ok_or(err::NOT_FOUND)?;
    console::write(d.out + 11, 0);
    let status = STATUS.swap(0, Ordering::Relaxed);
    OWNER.store(0, Ordering::Relaxed);
    if status & 16 != 0 {
        Err(err::IO)
    } else if status & 4 == 0 {
        Err(err::TIMED_OUT)
    } else {
        Ok(())
    }
}
