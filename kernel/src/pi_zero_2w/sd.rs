//! SDHCI and SDHOST share the card protocol and one-sector I/O policy.
//! Expose only designated data partitions, never the boot disk.
mod station;
use crate::{
    drivers::{
        block::{
            self, BlockDevice,
            BlockError::{self, Io},
        },
        partition,
    },
    mm::mmio::MmioRegion,
    sync::{Event, Mutex, Once},
};
use alloc::sync::Arc;
use core::time::Duration;
type Result<T> = core::result::Result<T, BlockError>;
const STATUS: usize = 0x30;
const SIGNAL: usize = 0x38;
const ERRORS: u32 = 0x03ff8000;
const COMPLETE: u32 = 1;
const TRANSFER: u32 = 2;
const READ: u32 = 32;
const WRITE: u32 = 16;
const R1: u32 = 0x1a;
struct Host {
    io: MmioRegion,
    irq: MmioRegion,
    done: Event,
}
static HOST: Once<Host> = Once::new();
pub fn interrupt() {
    if let Some(h) = HOST.get()
        && h.irq.read32(8) & (1 << 30) != 0
        && h.io.read32(STATUS) & h.io.read32(SIGNAL) != 0
    {
        let signal = h.io.read32(SIGNAL);
        h.io.write32(SIGNAL, 0);
        if signal == station::CARD {
            station::irq()
        } else {
            h.done.set()
        }
    }
}
impl Host {
    fn wait(&self, bit: u32) -> Result<()> {
        self.done.reset();
        self.io.write32(SIGNAL, bit | ERRORS);
        let ok = self.done.wait_timeout(Duration::from_millis(500));
        self.io.write32(SIGNAL, 0);
        let value = self.io.read32(STATUS);
        if !ok || value & (bit | ERRORS) != bit {
            crate::warn!("SD: waiting for {bit:x}, status {value:x}");
            return Err(Io);
        }
        self.io.write32(STATUS, bit);
        Ok(())
    }
    fn command(&self, cmd: u32, arg: u32, flags: u32) -> Result<u32> {
        let io = self.io;
        if io.read32(0x24) & 3 != 0 {
            return Err(Io);
        }
        io.write32(STATUS, u32::MAX);
        io.write32(8, arg);
        let read = cmd == 17 || (cmd == 53 && arg >> 31 == 0);
        io.write32(12, cmd << 24 | flags << 16 | if read { 16 } else { 0 });
        self.wait(COMPLETE)?;
        Ok(io.read32(16))
    }
    fn clock(&self, divider: u32) -> Result<()> {
        self.io.write32(0x2c, 0);
        self.io.write32(
            0x2c,
            0xe0001 | ((divider & 255) << 8) | ((divider >> 8) << 6),
        );
        crate::sched::sleep(Duration::from_millis(5));
        let value = self.io.read32(0x2c);
        if value & 2 == 0 {
            return Err(Io);
        }
        self.io.write32(0x2c, value | 4);
        crate::sched::sleep(Duration::from_millis(2));
        Ok(())
    }
    fn reset(&self) -> Result<()> {
        let io = self.io;
        io.write32(0x2c, 1 << 24);
        crate::sched::sleep(Duration::from_millis(5));
        io.write32(0x28, 0xf00);
        self.clock(512)?;
        io.write32(0x34, ERRORS | COMPLETE | TRANSFER | READ | WRITE);
        self.command(0, 0, 0)?;
        Ok(())
    }
}
#[derive(Clone, Copy)]
enum Storage {
    Sdhci(&'static Host),
    Sdhost(&'static super::sdhost::Controller),
}
impl Storage {
    fn command(&self, cmd: u32, arg: u32, flags: u32) -> Result<u32> {
        match self {
            Self::Sdhci(h) => h.command(cmd, arg, flags),
            Self::Sdhost(h) => h.command(cmd, arg),
        }
    }
    fn init(self) -> Result<Card> {
        match self {
            Self::Sdhci(h) => h.reset()?,
            Self::Sdhost(h) => {
                h.command(0, 0)?;
            }
        }
        if self.command(8, 0x1aa, R1)? & 0xfff != 0x1aa {
            return Err(Io);
        }
        self.command(55, 0, R1)?;
        let mut ocr = self.command(41, 0x40ff8000, 2)?;
        if ocr >> 31 == 0 {
            crate::sched::sleep(Duration::from_secs(1));
            self.command(55, 0, R1)?;
            ocr = self.command(41, 0x40ff8000, 2)?;
        }
        if ocr >> 31 == 0 {
            return Err(Io);
        }
        self.command(2, 0, 9)?;
        let rca = self.command(3, 0, R1)? & 0xffff0000;
        self.command(9, rca, 9)?;
        // SDHCI strips the CRC and shifts the CSD down by eight bits.
        let csd = match self {
            Self::Sdhci(h) => (0..4).fold(0u128, |a, i| {
                a | ((h.io.read32(16 + 4 * i) as u128) << (8 + 32 * i))
            }),
            Self::Sdhost(h) => h.csd(),
        };
        let high = ocr & (1 << 30) != 0;
        let blocks = match (csd >> 126, high) {
            (1, true) => (((csd >> 48) & 0x3fffff) + 1) * 1024,
            (0, false) => {
                ((((csd >> 62) & 4095) + 1) << (((csd >> 47) & 7) + 2 + ((csd >> 80) & 15))) / 512
            }
            _ => return Err(Io),
        };
        self.command(7, rca, 0x1b)?;
        if let Self::Sdhci(h) = self {
            h.wait(TRANSFER)?;
        }
        if !high {
            self.command(16, 512, R1)?;
        }
        match self {
            Self::Sdhci(h) => h.clock(16)?,
            Self::Sdhost(h) => h.fast_clock(),
        }
        crate::info!("SD: {blocks} sectors");
        Ok(Card {
            storage: self,
            blocks: blocks as u64,
            high,
            failed: Mutex::new(false),
        })
    }
}
struct Card {
    storage: Storage,
    blocks: u64,
    high: bool,
    failed: Mutex<bool>,
}
impl Card {
    fn request(
        &self,
        lba: u64,
        len: usize,
        mut data: impl FnMut(usize, &mut u32),
        read: bool,
    ) -> Result<()> {
        let n = block::check_range(self, lba, len)?;
        let mut failed = self.failed.lock();
        if *failed {
            return Err(Io);
        }
        *failed = true;
        for i in 0..n {
            let addr = (lba + i) * if self.high { 1 } else { 512 };
            let h = match self.storage {
                Storage::Sdhci(h) => h,
                Storage::Sdhost(host) => {
                    host.transfer(addr.try_into().map_err(|_| Io)?, read, |j, w| {
                        data(i as usize * 512 + j * 4, w)
                    })?;
                    continue;
                }
            };
            h.io.write32(4, 1 << 16 | 512);
            let r = h.command(
                if read { 17 } else { 24 },
                addr.try_into().map_err(|_| Io)?,
                R1 | 32,
            )?;
            if r & 0xfdffe008 != 0 {
                return Err(Io);
            }
            h.wait(if read { READ } else { WRITE })?;
            for j in 0..128 {
                let mut word = if read { h.io.read32(32) } else { 0 };
                data(i as usize * 512 + j * 4, &mut word);
                if !read {
                    h.io.write32(32, word)
                }
            }
            h.wait(TRANSFER)?;
        }
        *failed = false;
        Ok(())
    }
}
impl BlockDevice for Card {
    fn name(&self) -> &str {
        "sd"
    }
    fn num_blocks(&self) -> u64 {
        self.blocks
    }
    fn read_only(&self) -> bool {
        false
    }
    fn block_size(&self) -> usize {
        512
    }
    fn read_blocks(&self, lba: u64, b: &mut [u8]) -> Result<()> {
        self.request(
            lba,
            b.len(),
            |i, word| b[i..i + 4].copy_from_slice(&word.to_le_bytes()),
            true,
        )
    }
    fn write_blocks(&self, lba: u64, b: &[u8]) -> Result<()> {
        self.request(
            lba,
            b.len(),
            |i, word| *word = u32::from_le_bytes(b[i..i + 4].try_into().unwrap()),
            false,
        )
    }
    fn flush(&self) -> Result<()> {
        if *self.failed.lock() { Err(Io) } else { Ok(()) }
    }
}
pub fn probe() -> Result<()> {
    let storage = if crate::bootargs::has("pi-sd") {
        Storage::Sdhci(controller()?)
    } else if crate::bootargs::has("pi-sdhost") {
        Storage::Sdhost(super::sdhost::init()?)
    } else {
        return Ok(());
    };
    let card = storage.init()?;
    partition::register_data(Arc::new(card));
    Ok(())
}
fn controller() -> Result<&'static Host> {
    let soc = crate::dtb::get().find_path("/soc").ok_or(Io)?;
    let regs = super::registers;
    let io = regs(soc, "brcm,bcm2835-sdhci", 0x100, Some((2, 30))).ok_or(Io)?;
    let irq = super::arm_irq(soc).ok_or(Io)?;
    let h = HOST
        .set(Host {
            io,
            irq,
            done: Event::new(),
        })
        .map_err(|_| Io)?;
    irq.write32(0x14, 1 << 30);
    Ok(h)
}

// SDIO direct byte access. Reject R5 errors before interpreting returned data.
impl Host {
    fn direct(&self, function: u32, address: u32, write: Option<u8>) -> Result<u8> {
        if address >= 1 << 17 || function > 7 {
            return Err(Io);
        }
        let arg = (function << 28) | (address << 9) | write.map_or(0, |v| 1 << 31 | v as u32);
        let r = self.command(52, arg, R1)?;
        if r & 0xcb00 != 0 {
            return Err(Io);
        }
        Ok(r as u8)
    }
    fn backplane_id(&self) -> Result<u32> {
        // Broadcom function 1, 32 KiB window on ChipCommon.
        for (addr, value) in [(0x1000a, 0), (0x1000b, 0), (0x1000c, 0x18)] {
            self.direct(1, addr, Some(value))?;
        }
        // CMD53 byte mode, incrementing address. The window's bit 15
        // selects a single aligned 32-bit backplane access.
        self.io.write32(4, 1 << 16 | 4);
        let r = self.command(53, 1 << 28 | 1 << 26 | 0x8000 << 9 | 4, R1 | 32)?;
        if r & 0xcb00 != 0 {
            return Err(Io);
        }
        self.wait(READ)?;
        let id = self.io.read32(32);
        self.wait(TRANSFER)?;
        Ok(id)
    }
}
pub fn wifi() -> Result<()> {
    let h = controller()?;
    h.reset()?;
    let ocr = h.command(5, 0, 2)?;
    let voltage = ocr & 0x00ff8000;
    if voltage == 0 || (ocr >> 28) & 7 < 2 {
        return Err(Io);
    }
    let mut ready = h.command(5, voltage, 2)?;
    if ready >> 31 == 0 {
        crate::sched::sleep(Duration::from_secs(1));
        ready = h.command(5, voltage, 2)?;
    }
    if ready >> 31 == 0 {
        return Err(Io);
    }
    let rca = h.command(3, 0, R1)? & 0xffff0000;
    if rca == 0 {
        return Err(Io);
    }
    h.command(7, rca, 0x1b)?;
    h.wait(TRANSFER)?;
    // Verify the CIS manufacturer before touching vendor-specific registers.
    let mut cis = 0;
    for i in 0..3 {
        cis |= (h.direct(0, 9 + i, None)? as u32) << (8 * i)
    }
    let mut broadcom = false;
    for _ in 0..64 {
        let tag = h.direct(0, cis, None)?;
        cis += 1;
        if tag == 0xff {
            break;
        }
        if tag == 0 {
            continue;
        }
        let len = h.direct(0, cis, None)? as u32;
        cis += 1;
        if tag == 0x20 && len >= 4 {
            let vendor = u16::from_le_bytes([h.direct(0, cis, None)?, h.direct(0, cis + 1, None)?]);
            broadcom = vendor == 0x02d0;
            break;
        }
        cis += len;
    }
    if !broadcom {
        return Err(BlockError::Unsupported);
    }
    h.direct(0, 2, Some(2))?;
    crate::sched::sleep(Duration::from_millis(100));
    if h.direct(0, 3, None)? & 2 == 0 {
        return Err(Io);
    }
    // Request the low-power backplane clock before reading ChipCommon.
    h.direct(1, 0x1000e, Some(0x28))?;
    crate::sched::sleep(Duration::from_millis(20));
    if h.direct(1, 0x1000e, None)? & 0x40 == 0 {
        return Err(Io);
    }
    let id = h.backplane_id()?;
    if id == 0 || id == u32::MAX {
        return Err(Io);
    }
    crate::info!(
        "Wi-Fi: Broadcom SDIO chip {} rev {}",
        id & 0xffff,
        (id >> 16) & 15
    );
    let fw = include_bytes!(concat!(env!("OUT_DIR"), "/wifi.bin"));
    if fw.is_empty() {
        crate::info!("Wi-Fi: no firmware embedded");
        return Ok(());
    }
    let vars = include_bytes!(concat!(env!("OUT_DIR"), "/wifi.txt"));
    let rev = include_bytes!(concat!(env!("OUT_DIR"), "/wifi.rev"))[0];
    h.clock(16)?;
    let mut bus = Backplane { h, window: None };
    yarix_brcm::download(&mut bus, id, rev, fw, vars).map_err(|e| {
        crate::warn!("Wi-Fi: {e}");
        Io
    })?;
    crate::info!("Wi-Fi: firmware readback verified, CM3 released");
    h.direct(1, 0x1000e, Some(0x10))?;
    crate::sched::sleep(Duration::from_millis(150));
    if h.direct(1, 0x1000e, None)? & 0x80 == 0 {
        return Err(Io);
    }
    // SDPCM version 4 in the host-to-device mailbox.
    yarix_brcm::Bus::transfer(&mut bus, 0x18002048, &mut (4u32 << 16).to_le_bytes(), true)
        .map_err(|_| Io)?;
    h.io.write32(0x34, h.io.read32(0x34) | station::CARD);
    h.direct(0, 2, Some(6))?;
    crate::sched::sleep(Duration::from_millis(250));
    if h.direct(0, 3, None)? & 6 != 6 {
        return Err(Io);
    }
    crate::info!("Wi-Fi: SDIO function 2 ready");
    station::start(h).map_err(|e| {
        crate::warn!("Wi-Fi: {e}");
        Io
    })
}

struct Backplane<'a> {
    h: &'a Host,
    window: Option<u32>,
}
impl yarix_brcm::Bus for Backplane<'_> {
    fn delay_ms(&self, ms: u64) {
        crate::sched::sleep(Duration::from_millis(ms))
    }
    fn transfer(&mut self, addr: u32, data: &mut [u8], write: bool) -> yarix_brcm::Result<()> {
        let base = addr & !0x7fff;
        let offset = addr & 0x7fff;
        if addr % 4 != 0
            || data.is_empty()
            || data.len() > 256
            || data.len() % 4 != 0
            || offset as usize + data.len() > 32768
        {
            return Err("bad backplane range");
        }
        let h = self.h;
        if self.window != Some(base) {
            for (i, b) in base.to_le_bytes()[1..].iter().enumerate() {
                h.direct(1, 0x1000a + i as u32, Some(*b))
                    .map_err(|_| "backplane window")?;
            }
            self.window = Some(base);
        }
        let len = data.len() as u32;
        let reg = offset | if len == 4 { 0x8000 } else { 0 };
        h.io.write32(4, 1 << 16 | len);
        let arg = (write as u32) << 31 | 1 << 28 | 1 << 26 | reg << 9 | len;
        let r = h.command(53, arg, R1 | 32).map_err(|_| "CMD53 failed")?;
        if r & 0xcb00 != 0 {
            return Err("SDIO rejected CMD53");
        }
        h.wait(if write { WRITE } else { READ })
            .map_err(|_| "SDIO FIFO unavailable")?;
        for word in data.chunks_exact_mut(4) {
            if write {
                h.io.write32(32, u32::from_le_bytes(word.try_into().unwrap()))
            } else {
                word.copy_from_slice(&h.io.read32(32).to_le_bytes())
            }
        }
        h.wait(TRANSFER).map_err(|_| "SDIO transfer failed")
    }
}
