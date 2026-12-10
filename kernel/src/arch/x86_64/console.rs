//! COM1 diagnostic console. IRQ4 wakes the boot CPU when input arrives.
use core::arch::asm;

fn write(port: u16, byte: u8) {
    // SAFETY: this port is owned by the single-CPU console or its IRQ controller.
    unsafe { asm!("out dx,al",in("dx")port,in("al")byte,options(nostack,nomem)) }
}
fn read(port: u16) -> u8 {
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
fn output(bytes: &[u8]) {
    for &b in bytes {
        while read(0x3fd) & 0x20 == 0 {
            write(0x3f9, 3);
            wait();
        }
        write(0x3f9, 1);
        write(0x3f8, b);
    }
}
pub fn shell() -> ! {
    write(0x21, 0xef);
    write(0x3f9, 0);
    write(0x3fb, 0x80);
    write(0x3f8, 1);
    write(0x3f9, 0);
    write(0x3fb, 3);
    write(0x3fc, 0x0b);
    write(0x3fa, 7);
    write(0x3f9, 1);
    output(b"YarixOS x86-64 diagnostic console\r\nyarix> ");
    let mut buf = [0u8; 64];
    let mut n = 0;
    let mut previous_cr = false;
    loop {
        if read(0x3fd) & 1 == 0 {
            wait();
            continue;
        }
        let b = read(0x3f8);
        if b == b'\n' && previous_cr {
            previous_cr = false;
            continue;
        }
        previous_cr = b == b'\r';
        match b {
            b'\r' | b'\n' => {
                output(b"\r\n");
                match &buf[..n] {
                    b"help" => output(b"help  status\r\n"),
                    b"status" => {
                        output(b"x86-64 native; single CPU; ring-3 boot checks passed\r\n")
                    }
                    b"" => (),
                    _ => output(b"Unknown command. Type help.\r\n"),
                }
                n = 0;
                output(b"yarix> ");
            }
            8 | 127 if n > 0 => {
                n -= 1;
                output(b"\x08 \x08");
            }
            32..=126 if n < buf.len() => {
                buf[n] = b;
                n += 1;
                output(&[b]);
            }
            _ => (),
        }
    }
}
