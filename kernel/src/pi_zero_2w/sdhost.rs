//! BCM2835 SDHOST. A single sector is staged in kernel memory so the IRQ
//! never sees a caller's pointer, including after a timed-out operation.
use crate::{
    drivers::block::BlockError::{self, Io},
    mm::mmio::MmioRegion,
    sync::{Event, Once, SpinLock},
};
use core::time::Duration;
type Result<T> = core::result::Result<T, BlockError>;
const CMD: usize = 0;
const STATUS: usize = 0x20;
const CONFIG: usize = 0x38;
const FIFO: usize = 0x40;
const BUSY: u32 = 1 << 10;
const DATA: u32 = 1 << 4;
const BLOCK: u32 = 1 << 8;
const ERRORS: u32 = 0xf8;
struct Transfer {
    words: [u32; 128],
    index: usize,
    read: bool,
    active: bool,
    error: bool,
}
pub struct Controller {
    io: MmioRegion,
    irq: MmioRegion,
    transfer: SpinLock<Transfer>,
    done: Event,
}
static SLOT: Once<Controller> = Once::new();
pub fn init() -> Result<&'static Controller> {
    let soc = crate::dtb::get().find_path("/soc").ok_or(Io)?;
    let io = super::registers(soc, "brcm,bcm2835-sdhost", 0x54, Some((2, 24))).ok_or(Io)?;
    let gpio = super::registers(soc, "brcm,bcm2835-gpio", 0x40, None).ok_or(Io)?;
    let irq = super::arm_irq(soc).ok_or(Io)?;
    // ALT0 connects the SD slot to SDHOST, leaving SD1 available to Wi-Fi.
    super::route(gpio, super::BOARD.sdhost);
    io.write32(CONFIG, 0);
    io.write32(0x30, 1);
    io.write32(0xc, 0x00ff_ffff);
    io.write32(8, 1250);
    io.write32(STATUS, 0x7ff);
    let h = SLOT
        .set(Controller {
            io,
            irq,
            transfer: SpinLock::new(Transfer {
                words: [0; 128],
                index: 0,
                read: false,
                active: false,
                error: false,
            }),
            done: Event::new(),
        })
        .map_err(|_| Io)?;
    irq.write32(0x14, 1 << 24);
    crate::sched::sleep(Duration::from_millis(15));
    Ok(h)
}
impl Controller {
    pub fn fast_clock(&self) {
        self.io.write32(8, 24)
    }
    pub fn csd(&self) -> u128 {
        (0..4).fold(0, |a, i| {
            a | ((self.io.read32(16 + i * 4) as u128) << (32 * i))
        })
    }
    pub fn command(&self, cmd: u32, arg: u32) -> Result<u32> {
        self.done.reset();
        self.io.write32(STATUS, 0x7ff);
        self.io.write32(CONFIG, BUSY);
        self.io.write32(4, arg);
        let flags = match cmd {
            0 => 0x400,
            2 | 9 => 0x200,
            _ => 0,
        };
        self.io.write32(CMD, 0x8800 | flags | cmd);
        if !self.done.wait_timeout(Duration::from_millis(500)) || self.io.read32(CMD) & 0xc000 != 0
        {
            crate::warn!(
                "SDHOST: command {cmd} failed status {:x}",
                self.io.read32(STATUS)
            );
            return Err(Io);
        }
        Ok(self.io.read32(16))
    }
    pub fn transfer(
        &self,
        addr: u32,
        read: bool,
        mut data: impl FnMut(usize, &mut u32),
    ) -> Result<()> {
        self.done.reset();
        {
            let mut t = self.transfer.lock();
            t.index = 0;
            t.read = read;
            t.error = false;
            t.active = true;
            if !read {
                for (i, w) in t.words.iter_mut().enumerate() {
                    data(i, w)
                }
            }
            self.io.write32(STATUS, 0x7ff);
            self.io.write32(CONFIG, DATA | BLOCK);
            self.io.write32(0x3c, 512);
            self.io.write32(0x50, 1);
            self.io.write32(4, addr);
            self.io
                .write32(CMD, 0x8000 | if read { 0x40 | 17 } else { 0x80 | 24 });
        }
        let ok = self.done.wait_timeout(Duration::from_millis(500));
        let mut t = self.transfer.lock();
        t.active = false;
        self.io.write32(CONFIG, 0);
        if !ok
            || t.error
            || t.index != 128
            || self.io.read32(CMD) & 0xc000 != 0
            || self.io.read32(16) & 0xfdffe008 != 0
        {
            crate::warn!(
                "SDHOST: read={read} words={} status={:x}",
                t.index,
                self.io.read32(STATUS)
            );
            return Err(Io);
        }
        if read {
            for (i, w) in t.words.iter_mut().enumerate() {
                data(i, w)
            }
        }
        Ok(())
    }
}
pub fn interrupt() {
    let Some(h) = SLOT.get() else { return };
    if h.irq.read32(8) & (1 << 24) == 0 {
        return;
    }
    let mut t = h.transfer.lock();
    let status = h.io.read32(STATUS);
    h.io.write32(STATUS, status);
    if !t.active {
        if status & (BUSY | ERRORS) != 0 {
            h.done.set()
        }
        return;
    }
    t.error |= status & ERRORS != 0;
    let level = ((h.io.read32(0x34) >> 4) & 31) as usize;
    let available = if t.read {
        level
    } else {
        16usize.saturating_sub(level)
    };
    for _ in 0..available.min(128 - t.index) {
        let i = t.index;
        if t.read {
            t.words[i] = h.io.read32(FIFO)
        } else {
            h.io.write32(FIFO, t.words[i])
        }
        t.index += 1;
    }
    if t.error || (t.index == 128 && (t.read || status & BLOCK != 0)) {
        h.io.write32(CONFIG, 0);
        t.active = false;
        h.done.set()
    }
}
