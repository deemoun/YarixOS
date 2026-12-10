//! Enumerate PC PCI functions through configuration mechanism 1 before IRQs are enabled.
use core::arch::asm;
fn read(bus: u8, slot: u8, function: u8, offset: u8) -> u32 {
    let selector = 0x8000_0000
        | (u32::from(bus) << 16)
        | (u32::from(slot) << 11)
        | (u32::from(function) << 8)
        | u32::from(offset & 0xfc);
    let value: u32;
    // SAFETY: the boot CPU owns the configuration ports during this scan.
    unsafe {
        asm!("out dx,eax",in("dx")0xcf8u16,in("eax")selector,options(nostack,nomem));
        asm!("in eax,dx",in("dx")0xcfcu16,out("eax")value,options(nostack,nomem));
    }
    value
}
#[derive(Clone, Copy)]
pub struct Function(u8, u8, u8);
impl Function {
    pub fn read(self, offset: u8) -> u32 {
        read(self.0, self.1, self.2, offset)
    }
    pub fn read_width(self, offset: u8, w: u8) -> u32 {
        let selector = 0x80000000u32
            | (self.0 as u32) << 16
            | (self.1 as u32) << 11
            | (self.2 as u32) << 8
            | (offset as u32 & !3);
        let port = 0xcfcu16 + (offset as u16 & 3);
        let v: u32;
        // SAFETY: configuration access is serialized on the boot CPU with interrupts masked.
        unsafe {
            asm!("out dx,eax",in("dx")0xcf8u16,in("eax")selector,options(nostack,nomem));
            match w {
                1 => {
                    let byte: u8;
                    asm!("in al,dx",in("dx")port,out("al")byte,options(nostack,nomem));
                    v = byte as _;
                }
                2 => {
                    let word: u16;
                    asm!("in ax,dx",in("dx")port,out("ax")word,options(nostack,nomem));
                    v = word as _;
                }
                4 => asm!("in eax,dx",in("dx")port,out("eax")v,options(nostack,nomem)),
                _ => unreachable!(),
            }
        }
        v
    }
    pub fn write(self, offset: u8, w: u8, value: u32) {
        let selector = 0x80000000u32
            | (self.0 as u32) << 16
            | (self.1 as u32) << 11
            | (self.2 as u32) << 8
            | (offset as u32 & !3);
        let port = 0xcfcu16 + (offset as u16 & 3);
        // SAFETY: the boot CPU has exclusive access to the configuration address/data pair.
        unsafe {
            asm!("out dx,eax",in("dx")0xcf8u16,in("eax")selector,options(nostack,nomem));
            match w {
                1 => asm!("out dx,al",in("dx")port,in("al")value as u8,options(nostack,nomem)),
                2 => asm!("out dx,ax",in("dx")port,in("ax")value as u16,options(nostack,nomem)),
                4 => asm!("out dx,eax",in("dx")port,in("eax")value,options(nostack,nomem)),
                _ => unreachable!(),
            }
        }
    }
}
pub fn discover() {
    let mut buses = [false; 256];
    buses[0] = true;
    for bus in 0..=255u8 {
        if !buses[bus as usize] {
            continue;
        }
        for slot in 0..32 {
            if read(bus, slot, 0, 0) as u16 == 0xffff {
                continue;
            }
            let functions = if read(bus, slot, 0, 12) & 0x0080_0000 != 0 {
                8
            } else {
                1
            };
            for f in 0..functions {
                let id = read(bus, slot, f, 0);
                if id as u16 == 0xffff {
                    continue;
                }
                let class = read(bus, slot, f, 8) >> 8;
                if class >> 8 == 0x0604 {
                    let child = (read(bus, slot, f, 24) >> 8) as u8;
                    if child > bus {
                        buses[child as usize] = true;
                    }
                }
                let kind = match (id as u16, (id >> 16) as u16, class) {
                    (0x1af4, 0x1000 | 0x1041, _) => "virtio-net",
                    (0x1af4, 0x1001 | 0x1042, _) => "virtio-blk",
                    (_, _, 0x010601) => "AHCI",
                    (_, _, 0x0c0330) => "xHCI",
                    _ => continue,
                };
                if kind == "AHCI" {
                    super::ahci::probe(Function(bus, slot, f));
                }
                if kind.starts_with("virtio-") {
                    super::virtio::Device::probe(Function(bus, slot, f), kind == "virtio-net");
                }
                crate::warn!(
                    "PCI {bus:02x}:{slot:02x}.{f} {kind} {:04x}:{:04x}",
                    id as u16,
                    id >> 16
                );
            }
        }
    }
}
