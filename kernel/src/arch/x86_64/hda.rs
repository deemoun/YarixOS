//! Intel HD Audio. Discover codec routes via CORB/RIRB.
//! Command responses and final PCM buffer completion use the shared PCI IRQ.
use super::{
    memory,
    pci::Function,
    pcio::{Resource, delay, wait},
};
use crate::once::Once;
use core::sync::atomic::{AtomicUsize, Ordering::*, fence};
const BASE: usize = 0xffff_c400_0000_0000;
const FMT: u16 = 0x11; // 48 kHz, 16 bit, two channels
static PCI: Once<Resource> = Once::new();
static CODEC: Once<Codec> = Once::new();
static STREAM: Once<usize> = Once::new();
pub fn probe(f: Function) {
    if let Some(r) = Resource::probe(f) {
        let _ = PCI.set(r);
    }
}
pub fn map(root: &memory::Root) {
    if let Some(r) = PCI.get() {
        r.map(root, BASE, 0x4000)
    }
}
pub fn bound(id: u32) -> bool {
    STREAM.is_ready() && PCI.get().is_some_and(|r| r.f.bdf() == id)
}
pub fn ready() -> bool {
    STREAM.is_ready()
}
macro_rules! reg {
    ($read:ident,$write:ident,$t:ty) => {
        fn $read(off: usize) -> $t {
            // SAFETY: aligned Intel HDA register in the mapped 16 KiB BAR.
            unsafe { ((BASE + off) as *const $t).read_volatile() }
        }
        fn $write(off: usize, v: $t) {
            // SAFETY: boot CPU serializes aligned controller register writes.
            unsafe { ((BASE + off) as *mut $t).write_volatile(v) }
        }
    };
}
reg!(r8, w8, u8);
reg!(r16, w16, u16);
reg!(r32, w32, u32);
fn addr(reg: usize, pa: usize) {
    w32(reg, pa as u32);
    w32(reg + 4, (pa >> 32) as u32)
}
struct Codec {
    corb: usize,
    rirb: usize,
    next: AtomicUsize,
    reply: AtomicUsize,
    cad: AtomicUsize,
}
mod route;
use route::Routing;
impl Routing for Codec {
    fn verb(&self, nid: u32, v: u32) -> Option<u32> {
        let pos = (self.next.load(Relaxed) + 1) & 255;
        self.reply.store(0, Relaxed);
        // SAFETY: a single command is outstanding. The slot belongs to this DMA page.
        unsafe {
            ((self.corb + pos * 4) as *mut u32)
                .write_volatile((self.cad.load(Relaxed) as u32) << 28 | nid << 20 | v)
        }
        self.next.store(pos, Relaxed);
        fence(Release);
        w16(0x48, pos as u16);
        if !wait(20, || self.reply.load(Acquire) != 0) {
            crate::warn!("HDA verb timeout nid={nid} verb={v:#x}");
            return None;
        }
        Some(self.reply.load(Relaxed) as u32)
    }
}
impl Codec {
    fn configure(&self) -> Option<()> {
        for group in self.nodes(0)? {
            if self.verb(group, 0xf0005)? & 255 != 1 {
                continue;
            }
            self.verb(group, 0x70500)?;
            let nodes = self.nodes(group)?;
            for pin in nodes.clone() {
                if (self.verb(pin, 0xf0009)? >> 20) & 15 != 4 {
                    continue;
                }
                let pc = self.verb(pin, 0xf000c)?;
                let cfg = self.verb(pin, 0xf1c00)?;
                if pc & 16 == 0 || cfg >> 30 == 1 || (cfg >> 20) & 15 > 2 {
                    continue;
                }
                let Some(dac) = self.route(group, pin, false) else {
                    continue;
                };
                self.verb(
                    pin,
                    if pc & 8 != 0 && (cfg >> 20) & 15 == 2 {
                        0x707c0
                    } else {
                        0x70740
                    },
                )?;
                if pc & (1 << 16) != 0 {
                    self.verb(pin, 0x70c02)?;
                }
                self.verb(dac, 0x20000 | u32::from(FMT))?;
                self.verb(dac, 0x70610)?;
                crate::warn!("HDA codec {} DAC {dac} pin {pin}", self.cad.load(Relaxed));
                if r16(0) & 0xf00 != 0 {
                    for adc in nodes.clone() {
                        let Some(c) = self.verb(adc, 0xf0009) else {
                            break;
                        };
                        if c & 0xf00201 != 0x100001 {
                            continue;
                        }
                        if let Some(input) = self.route(group, adc, true) {
                            let bias = if self.verb(input, 0xf000c)? & 0x1000 != 0 {
                                4
                            } else {
                                0
                            };
                            self.verb(input, 0x70720 | bias)?;
                            self.verb(adc, 0x20000 | u32::from(FMT))?;
                            self.verb(adc, 0x70620)?;
                            crate::warn!("HDA ADC {adc} input pin {input}");
                            let _ = INPUT.set(Input {
                                bdl: memory::pages(0),
                                pcm: memory::pages(3),
                            });
                            break;
                        }
                    }
                }
                return Some(());
            }
        }
        None
    }
}
pub fn init() -> Option<()> {
    let r = PCI.get()?;
    r.enable();
    w32(0x20, 0);
    w32(8, 0);
    delay(1);
    if r32(8) & 1 != 0 {
        return None;
    }
    w32(8, 1);
    delay(1);
    let present = r16(14) & 0x7fff;
    let cap = r16(0);
    if present == 0 || cap >> 12 == 0 || r32(8) & 1 == 0 {
        return None;
    }
    let stream = ((cap >> 8) & 15) as usize;
    let sd = 0x80 + 32 * stream;
    w8(0x4c, 0);
    w8(0x5c, 0);
    if r8(0x4e) & 64 == 0 || r8(0x5e) & 64 == 0 {
        return None;
    }
    let c = CODEC
        .set(Codec {
            corb: memory::pages(0),
            rirb: memory::pages(0),
            cad: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            reply: AtomicUsize::new(0),
        })
        .ok()?;
    w8(0x4e, 2);
    w8(0x5e, 2);
    addr(0x40, c.corb);
    addr(0x50, c.rirb);
    w16(0x48, 0);
    w16(0x4a, 0x8000);
    w16(0x4a, 0);
    w16(0x58, 0x8000);
    w16(0x5a, 1);
    w8(0x5d, 5);
    w32(0x20, 0xc0000000);
    w8(0x5c, 3);
    w8(0x4c, 2);
    // Some laptops expose HDMI at the first address and analogue I/O later.
    if !(0..15).any(|address| {
        if present & (1 << address) == 0 {
            return false;
        }
        c.cad.store(address, Relaxed);
        c.configure().is_some()
    }) {
        w32(0x20, 0);
        w8(0x4c, 0);
        w8(0x5c, 0);
        return None;
    }
    w8(sd, 1);
    delay(1);
    w8(sd, 0);
    delay(1);
    if r8(sd) & 3 != 0 {
        return None;
    }
    w8(sd + 2, 16);
    w16(sd + 18, FMT);
    STREAM.set(sd).ok()?;
    if INPUT.is_ready() {
        w8(0x80, 1);
        delay(1);
        w8(0x80, 0);
        delay(1);
        w8(0x82, 32);
        w16(0x92, FMT);
    }
    w32(0x20, 0xc0000000 | (1 << stream) | INPUT.is_ready() as u32);
    crate::warn!("audio: Intel HDA ready, stereo 48000 Hz (IRQ {})", r.irq);
    Some(())
}
pub fn irq() {
    let Some(c) = CODEC.get() else { return };
    if INPUT.is_ready() && r8(0x83) & 28 != 0 {
        let status = r8(0x83) & 28;
        w8(0x80, 0);
        w8(0x83, status);
        STATUS.store(status as usize, Release);
    }
    let status = r8(0x5d);
    if status & 1 != 0 {
        let pos = (r16(0x58) & 255) as usize;
        fence(Acquire);
        // SAFETY: hardware advanced the response pointer in the pinned RIRB.
        let answer = unsafe { ((c.rirb + pos * 8) as *const u64).read_volatile() };
        if (answer >> 32) & 31 == c.cad.load(Relaxed) as u64 {
            c.reply.store((answer as u32 as usize) | (1 << 32), Release)
        }
    }
    if status & 5 != 0 {
        w8(0x5d, status & 5)
    }
    if let Some(&sd) = STREAM.get() {
        let st = r8(sd + 3) & 0x1c;
        if st != 0 {
            w8(sd, 0);
            w8(sd + 3, st);
            super::audio::complete(if st & 24 == 0 { 4 } else { 16 })
        }
    }
}
pub fn stop() {
    if let Some(&sd) = STREAM.get() {
        w8(sd, 0);
        w8(sd + 3, 0x1c)
    }
}
pub fn play(bdl: usize, bytes: usize, count: usize) {
    let sd = *STREAM.get().unwrap();
    w8(sd + 3, 0x1c);
    w32(sd + 8, bytes as u32);
    w16(sd + 12, (count - 1) as u16);
    addr(sd + 24, bdl);
    w8(sd, 30)
}

struct Input {
    bdl: usize,
    pcm: usize,
}
static INPUT: Once<Input> = Once::new();
static OWNER: AtomicUsize = AtomicUsize::new(0);
static STATUS: AtomicUsize = AtomicUsize::new(0);
use yarixos_abi::err;
pub fn recording(tid: usize) -> bool {
    tid != 0 && OWNER.load(Relaxed) == tid
}
pub fn captured(tid: usize) -> bool {
    recording(tid) && STATUS.load(Acquire) != 0
}
pub fn cancel(tid: usize) {
    if recording(tid) {
        w8(0x80, 0);
        w8(0x83, 28);
        OWNER.store(0, Release);
    }
}
pub fn record(tid: usize) -> Result<(), i64> {
    let input = INPUT.get().filter(|_| ready()).ok_or(err::NOT_FOUND)?;
    if OWNER.load(Relaxed) != 0 || r8(0x80) & 3 != 0 {
        return Err(err::BUSY);
    }
    // A second descriptor absorbs late IRQ latency without overwriting the sample.
    // SAFETY: stream stopped, exclusive pinned 32 KiB PCM and 4 KiB descriptor pages.
    unsafe {
        core::ptr::write_bytes(input.pcm as *mut u8, 0, 32768);
        (input.bdl as *mut [u64; 4]).write([
            input.pcm as u64,
            19200 | (1 << 32),
            (input.pcm + 19200) as u64,
            13568,
        ]);
    }
    STATUS.store(0, Relaxed);
    OWNER.store(tid, Release);
    w8(0x83, 28);
    w32(0x88, 32768);
    w16(0x8c, 1);
    addr(0x98, input.bdl);
    fence(Release);
    w8(0x80, 30);
    Ok(())
}
pub fn read_pcm(tid: usize, copy: impl FnOnce(&[u8]) -> Result<(), i64>) -> Result<(), i64> {
    if !recording(tid) {
        return Err(err::ACCESS);
    }
    let status = STATUS.load(Acquire);
    cancel(tid);
    if status == 0 {
        return Err(err::TIMED_OUT);
    }
    if status != 4 || r8(0x80) & 2 != 0 {
        return Err(err::IO);
    }
    // SAFETY: DMA stopped after IOC. Serialized syscall copies the completed region.
    copy(unsafe { core::slice::from_raw_parts(INPUT.get().unwrap().pcm as *const u8, 19200) })
}
