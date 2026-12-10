//! QEMU standard VGA's Bochs display interface. Use firmware scanout on other adapters.
use core::arch::asm;
use core::sync::atomic::{AtomicUsize, Ordering};
static BYTES: AtomicUsize = AtomicUsize::new(0);
fn out(port: u16, value: u16) {
    // SAFETY: only a positively identified standard VGA adapter uses these ports.
    unsafe { asm!("out dx,ax",in("dx")port,in("ax")value,options(nostack)) }
}
fn read(index: u16) -> u16 {
    out(0x1ce, index);
    let value: u16;
    // SAFETY: caller selected the Bochs register with interrupts disabled.
    unsafe { asm!("in ax,dx",in("dx")0x1cfu16,out("ax")value,options(nostack)) }
    value
}
fn write(index: u16, value: u16) {
    out(0x1ce, index);
    out(0x1cf, value)
}
pub fn probe(framebuffer: usize, bar: u32) {
    if bar & 1 != 0 || (bar & !15) as usize != framebuffer {
        return;
    }
    if (0xb0c0..=0xb0c5).contains(&read(0)) && read(3) == 32 {
        BYTES.store(
            (usize::from(read(10)) << 16).min(64 << 20),
            Ordering::Relaxed,
        )
    }
}
pub fn bytes() -> usize {
    BYTES.load(Ordering::Relaxed)
}
pub fn set(w: usize, h: usize) -> bool {
    if bytes() == 0 || w * h * 4 > bytes() || w % 8 != 0 {
        return false;
    }
    let before = [
        read(1),
        read(2),
        read(3),
        read(6),
        read(8),
        read(9),
        read(4),
    ];
    program([w as u16, h as u16, 32, w as u16, 0, 0, 0x41]);
    if read(1) == w as u16 && read(2) == h as u16 && read(6) == w as u16 {
        return true;
    }
    program(before);
    false
}
fn program(registers: [u16; 7]) {
    write(4, 0);
    for (index, value) in [1, 2, 3, 6, 8, 9, 4].into_iter().zip(registers) {
        write(index, value)
    }
}
