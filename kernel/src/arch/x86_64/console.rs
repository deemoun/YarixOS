//! COM1 console for native userspace. IRQ4 wakes the boot CPU when input arrives.
use core::arch::asm;

pub(super) fn write(port: u16, byte: u8) {
    // SAFETY: this port is owned by the single-CPU console or its IRQ controller.
    unsafe { asm!("out dx,al",in("dx")port,in("al")byte,options(nostack,nomem)) }
}
pub(super) fn read(port: u16) -> u8 {
    let value: u8;
    // SAFETY: COM1 register access by its sole kernel owner.
    unsafe { asm!("in al,dx",in("dx")port,out("al")value,options(nostack,nomem)) }
    value
}

// With the console active, THRE and RX interrupts both wake this loop.
// Checking the condition with IRQs masked prevents losing an arriving event.
fn wait() {
    // SAFETY: IRQ4 is the only unmasked interrupt and has an installed gate.
    unsafe { asm!("sti", "hlt", "cli", options(nostack)) }
}
pub fn output(bytes: &[u8]) {
    super::screen::output(bytes);
    if read(0x3fd) == 0xff {return;}
    for &b in bytes {
        while read(0x3fd) & 0x20 == 0 {
            write(0x3f9, 3);
            wait();
        }
        write(0x3f9, 1);
        write(0x3f8, b);
    }
}
pub fn init() {
    write(0x21, if super::ps2::init() { 0xe8 } else { 0xee });
    write(0x3f9, 0);
    write(0x3fb, 0x80);
    write(0x3f8, 1);
    write(0x3f9, 0);
    write(0x3fb, 3);
    write(0x3fc, 0x0b);
    // Let short escape sequences arrive together. The 16550 receiver timeout
    // still interrupts for a lone key below the eight-byte FIFO trigger.
    write(0x3fa, 0x87);
    write(0x3f9, 1);
}

pub fn ready() -> bool {
    (!super::screen::graphical() && super::ps2::key_ready()) || matches!(read(0x3fd), v if v != 0xff && v & 1 != 0)
}
pub fn try_input() -> Option<u8> {
    (!super::screen::graphical()).then(super::ps2::key).flatten().or_else(|| matches!(read(0x3fd), v if v != 0xff && v & 1 != 0).then(|| read(0x3f8)))
}
pub fn idle(timed: bool) {
    let mask = read(0x21);
    if !timed {
        write(0x21, mask | 1);
    }
    wait();
    if !timed {
        write(0x21, mask);
    }
}
