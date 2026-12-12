//! Legacy ECDT, GPE0 and PIC SCI. Only EC_READ is allowed. No mode
//! switches, guessed I/O addresses, EC writes or SCI query consumption.
use crate::console::{read, write};
use core::sync::atomic::{AtomicUsize, Ordering::*};
#[derive(Default)]
pub(crate) struct Controller {
    gpe: Option<u8>,
    gpe0: Option<(u16, u8, u16)>,
}
static STATUS: AtomicUsize = AtomicUsize::new(0);
static PHASE: AtomicUsize = AtomicUsize::new(0);
const COMMAND: u16 = 0x66;
const DATA: u16 = 0x62;
const DEAD: usize = 0x400;
impl Controller {
    pub(crate) fn table(&mut self, t: &[u8]) {
        if t.starts_with(b"ECDT") && t.len() >= 66 {
            let gas = |off: usize| {
                t[off] == 1
                    && t[off + 1] == 8
                    && t[off + 2] == 0
                    && u64::from_le_bytes(t[off + 4..off + 12].try_into().unwrap())
                        == if off == 36 { COMMAND } else { DATA } as u64
            };
            if gas(36) && gas(48) {
                self.gpe = Some(t[64]);
            }
        }
        if t.starts_with(b"FACP") && t.len() >= 116 && t[46..48] == [9, 0] && t[92] % 2 == 0 {
            let port = |off: usize| u32::from_le_bytes(t[off..off + 4].try_into().unwrap());
            let (base, pm) = (port(80), port(64));
            if base >= 0x400 && base <= 65536 - t[92] as u32 && (0x400..65535).contains(&pm) {
                self.gpe0 = Some((base as u16, t[92] / 2, pm as u16));
            }
        }
    }
    pub(super) fn enable(&self) -> Option<()> {
        let (base, len, pm) = self.gpe0?;
        let gpe = self.gpe?;
        if gpe / 8 >= len || read(pm) & 1 == 0 || read(COMMAND) & 0x23 != 0 {
            return None;
        }
        let port = base + (gpe / 8) as u16;
        let mask = 1u8 << (gpe % 8);
        // Never take over an existing GPE user or a pending event.
        let en = port + len as u16;
        if (read(en) | read(port)) & mask != 0 {
            return None;
        }
        STATUS.store(
            port as usize | ((mask as usize) << 16) | ((len as usize) << 24),
            Release,
        );
        write(en, read(en) | mask);
        write(0xa1, read(0xa1) & !2);
        write(0x21, read(0x21) & !4);
        Some(())
    }
}
pub(super) fn request(addr: u8) -> bool {
    if STATUS.load(Acquire) == 0 || PHASE.load(Acquire) != 0 || read(COMMAND) & 0x23 != 0 {
        return false;
    }
    PHASE.store(0x100 | addr as usize, Release);
    write(COMMAND, 0x80);
    true
}
fn disable() {
    let desc = STATUS.swap(0, AcqRel);
    if desc != 0 {
        let en = (desc as u16) + (desc >> 24) as u16;
        write(en, read(en) & !((desc >> 16) as u8));
    }
    PHASE.store(DEAD, Release);
}
pub(super) fn answer(expired: bool) -> Option<Result<u8, ()>> {
    let v = PHASE.load(Acquire);
    if v >> 8 == 3 {
        PHASE.store(0, Release);
        return Some(Ok(v as u8));
    }
    if expired || v == DEAD {
        disable();
        return Some(Err(()));
    }
    None
}
pub(crate) fn irq() {
    let desc = STATUS.load(Acquire);
    if desc == 0 {
        return;
    }
    let port = desc as u16;
    let mask = (desc >> 16) as u8;
    if read(port) & mask == 0 {
        return;
    }
    let status = read(COMMAND);
    let phase = PHASE.load(Acquire);
    if status & 0x20 != 0 {
        disable();
        return;
    }
    write(port, mask);
    match phase >> 8 {
        1 if status & 3 == 0 => {
            PHASE.store(0x200, Release);
            write(DATA, phase as u8);
        }
        2 if status & 1 != 0 => PHASE.store(0x300 | read(DATA) as usize, Release),
        _ => {}
    }
}
