//! DWC2 boot HID, direct or through one full-speed hub.
pub(crate) mod gadget;
mod storage;
use crate::{
    arch::cpu,
    drivers::input::{self, DeviceKind, InputDeviceInfo, InputEvent, ev::*},
    mm::{frame::PhysPages, mmio::MmioRegion},
    sched,
    sync::{Event, Mutex, Once},
};
use core::time::Duration;
const HPRT: usize = 0x440;
const HCCHAR: usize = 0x500;
const HCINT: usize = 0x508;
const HCINTMSK: usize = 0x50c;
const HCTSIZ: usize = 0x510;
const HCDMA: usize = 0x514;
const POWER: u32 = 1 << 12;
const RESET: u32 = 1 << 8;
const HALT: u32 = 2;
const NAK: u32 = 16;
const IN: u32 = 1 << 15;
const DATA1: u32 = 2;
type Result<T> = core::result::Result<T, &'static str>;
struct Host {
    channel: Mutex<bool>,
    io: MmioRegion,
    done: Event,
}
static HOST: Once<Host> = Once::new();
pub fn interrupt() {
    gadget::interrupt();
    if let Some(h) = HOST.get()
        && h.io.read32(HCINT) & h.io.read32(HCINTMSK) & HALT != 0
    {
        h.io.write32(HCINTMSK, 0);
        h.done.set();
    }
}
fn delay(ms: u64) {
    sched::sleep(Duration::from_millis(ms))
}
pub fn start() {
    if sched::spawn("usb-hid", || {
        if let Err(e) = run() {
            crate::warn!("USB: {e}")
        }
    })
    .is_err()
    {
        crate::warn!("USB: cannot start worker")
    }
}
#[derive(Clone, Copy)]
struct Port {
    host: &'static Host,
    dma: u32,
    buffer: usize,
    address: u32,
    mps: u32,
}
impl Port {
    fn packet(&self, chars: u32, pid: u32, buf: &mut [u8]) -> Result<Option<usize>> {
        let h = self.host;
        let mut available = h.channel.lock();
        if !*available {
            return Err("channel stopped");
        }
        let io = h.io;
        let ptr = self.buffer as *mut u8;
        let len = buf.len();
        if len > 512 {
            return Err("oversize packet");
        }
        // SAFETY: one permanently reserved DMA page, channel halted before reuse.
        unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr(), ptr, len) }
        cpu::dcache_clean_poc(self.buffer, len.max(1));
        h.done.reset();
        io.write32(HCINT, 0x7ff);
        io.write32(HCINTMSK, HALT);
        io.write32(HCTSIZ, pid << 29 | 1 << 19 | len as u32);
        io.write32(HCDMA, self.dma);
        let odd = (!io.read32(0x408) & 1) << 29;
        io.write32(HCCHAR, chars | self.address | odd | 1 << 31);
        if !h.done.wait_timeout(Duration::from_secs(2)) {
            *available = false;
            io.write32(HCINTMSK, 0);
            crate::warn!(
                "USB timeout: int {:x}, global {:x}, port {:x}",
                io.read32(HCINT),
                io.read32(20),
                io.read32(HPRT)
            );
            return Err("channel timeout");
        }
        let status = io.read32(HCINT);
        if status & NAK != 0 {
            return Ok(None);
        }
        if status & 1 == 0 {
            crate::warn!("USB channel status {status:x}");
            return Err("transfer failed");
        }
        let size = len
            .checked_sub((io.read32(HCTSIZ) & 0x7ffff) as usize)
            .ok_or("bad transfer count")?;
        if chars & IN != 0 {
            // SAFETY: DMA has halted. Invalidate only this dedicated page's transfer range.
            unsafe {
                for offset in (0..len).step_by(cpu::dcache_line_size()) {
                    core::arch::asm!("dc ivac, {}",in(reg) self.buffer+offset,options(nostack));
                }
                core::arch::asm!("dsb sy", options(nostack));
                core::ptr::copy_nonoverlapping(ptr, buf.as_mut_ptr(), size);
            }
        }
        Ok(Some(size))
    }
    fn control(&self, mut setup: [u8; 8], out: &mut [u8]) -> Result<usize> {
        setup[6] = out.len() as u8;
        self.packet(self.mps, 3, &mut setup)?
            .ok_or("setup rejected")?;
        let mut n = 0;
        let mut pid = DATA1;
        while n < out.len() {
            let mut buf = [0; 64];
            let got = self
                .packet(self.mps | IN, pid, &mut buf[..self.mps as usize])?
                .ok_or("descriptor rejected")?;
            let count = got.min(out.len() - n);
            out[n..n + count].copy_from_slice(&buf[..count]);
            n += count;
            if got < self.mps as usize {
                break;
            }
            pid ^= DATA1;
        }
        self.packet(
            self.mps | if out.is_empty() { IN } else { 0 },
            DATA1,
            &mut [],
        )?
        .ok_or("status rejected")?;
        Ok(n)
    }
}
fn run() -> Result<()> {
    let soc = crate::dtb::get().find_path("/soc").ok_or("missing soc")?;
    if crate::bootargs::has("pi-gadget") {
        return gadget::run();
    }
    let regs = super::registers;
    let io = regs(soc, "brcm,bcm2835-usb", 0x600, Some((1, 9)))
        .or_else(|| regs(soc, "snps,dwc2", 0x600, Some((1, 9))))
        .ok_or("missing DWC2")?;
    let irq = super::arm_irq(soc).ok_or("missing IRQ controller")?;
    let host = HOST
        .set(Host {
            io,
            done: Event::new(),
            channel: Mutex::new(true),
        })
        .map_err(|_| "duplicate host")?;
    io.write32(0x18, 0);
    io.write32(0xc, io.read32(0xc) | 1 << 29);
    delay(30);
    io.write32(HPRT, POWER);
    delay(100);
    if io.read32(HPRT) & 1 == 0 {
        return Err("no attached device");
    }
    io.write32(HPRT, POWER | RESET);
    delay(60);
    io.write32(HPRT, POWER);
    delay(20);
    let port = io.read32(HPRT);
    if port & 4 == 0 {
        return Err("port disabled");
    }
    let low = if (port >> 17) & 3 == 2 { 1 << 17 } else { 0 };
    io.write32(0x418, 1); // HAINTMSK, channel 0
    io.write32(0x18, 1 << 25);
    io.write32(8, 0x21); // DMA and global interrupt enable
    irq.write32(0x10, 1 << 9);
    let page = PhysPages::zeroed(1).ok_or("DMA allocation")?;
    let buffer = page.as_mut_ptr() as usize;
    let dma = page.pa().as_usize();
    if dma >= 1 << 30 {
        return Err("DMA address");
    }
    // Keep DMA memory reserved even if a transfer times out.
    page.leak();
    let mut p = Port {
        host,
        dma: dma as u32 | 0xc0000000,
        buffer,
        address: low,
        mps: 8,
    };
    let mut devices = alloc::vec::Vec::new();
    enumerate(&mut p, 1, &mut devices)?;
    while let Some(index) = devices
        .iter()
        .enumerate()
        .min_by_key(|(_, d)| d.next)
        .map(|(i, _)| i)
    {
        let d = &mut devices[index];
        sched::sleep_until(d.next);
        p.address = d.address;
        let mut report = [0; 64];
        d.next = crate::time::Instant::now() + d.interval;
        match p.packet(d.chars, d.pid, &mut report[..d.size]) {
            Ok(Some(n)) => {
                d.pid ^= DATA1;
                if let Some((ports, mps)) = d.hub {
                    p.mps = mps;
                    let mask = u16::from_le_bytes([report[0], report[1]]);
                    for i in 1..=ports {
                        if mask & (1 << i) != 0 {
                            hub_change(&mut p, i, &mut devices, false)?
                        }
                    }
                } else if publish(d.kind, d.device, &mut d.old, &report[..n]) && d.trace {
                    crate::info!("USB: {:?} input delivered", d.kind);
                    d.trace = false;
                }
            }
            Ok(None) => {}
            Err("transfer failed") if d.hub.is_none() => {
                let mut removed = devices.swap_remove(index);
                publish(removed.kind, removed.device, &mut removed.old, &[0; 8]);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
fn hub_change(
    p: &mut Port,
    i: u8,
    devices: &mut alloc::vec::Vec<Hid>,
    initial: bool,
) -> Result<()> {
    let mut status = [0; 4];
    p.control([0xa3, 0, 0, 0, i, 0, 0, 0], &mut status)?;
    for bit in 0..5 {
        if status[2] & (1 << bit) != 0 {
            p.control([0x23, 1, 16 + bit, 0, i, 0, 0, 0], &mut [])?;
        }
    }
    if !initial && status[2] & 1 == 0 {
        return Ok(());
    }
    let address = i + 1;
    devices.retain_mut(|d| {
        if d.address >> 22 != address as u32 {
            return true;
        }
        publish(d.kind, d.device, &mut d.old, &[0; 8]);
        false
    });
    storage::detach(address);
    if status[0] & 1 == 0 {
        if !initial {
            crate::info!("USB: port {i} detached")
        }
        return Ok(());
    }
    if !initial {
        delay(100)
    }
    p.control([0x23, 3, 4, 0, i, 0, 0, 0], &mut [])?;
    delay(60);
    p.control([0xa3, 0, 0, 0, i, 0, 0, 0], &mut status)?;
    if status[0] & 3 != 3 {
        return Ok(());
    }
    let mut child = *p;
    child.address = if status[1] & 2 != 0 { 1 << 17 } else { 0 };
    child.mps = 8;
    if let Err(e) = enumerate(&mut child, address, devices) {
        crate::warn!("USB: port {i}: {e}")
    }
    Ok(())
}
struct Hid {
    hub: Option<(u8, u32)>,

    trace: bool,
    kind: DeviceKind,
    device: u8,
    address: u32,
    chars: u32,
    size: usize,
    pid: u32,
    old: [u8; 8],
    next: crate::time::Instant,
    interval: Duration,
}
fn enumerate(p: &mut Port, address: u8, devices: &mut alloc::vec::Vec<Hid>) -> Result<()> {
    let mut dev = [0; 18];
    if p.control([128, 6, 0, 1, 0, 0, 0, 0], &mut dev[..8])? != 8
        || !matches!(dev[7], 8 | 16 | 32 | 64)
    {
        return Err("invalid device");
    }
    p.mps = dev[7] as u32;
    p.control([0, 5, address, 0, 0, 0, 0, 0], &mut [])?;
    p.address |= (address as u32) << 22;
    delay(5);
    if p.control([128, 6, 0, 1, 0, 0, 0, 0], &mut dev)? != 18 {
        return Err("short device descriptor");
    }
    let mut config = [0; 255];
    let n = p.control([128, 6, 0, 2, 0, 0, 0, 0], &mut config)?;
    if n < 9 || config[1] != 2 {
        return Err("invalid configuration");
    }
    if dev[4] == 9 && address == 1 {
        p.control([0, 9, config[5], 0, 0, 0, 0, 0], &mut [])?;
        let mut hub = [0; 7];
        if p.control([0xa0, 6, 0, 0x29, 0, 0, 0, 0], &mut hub)? != 7 {
            return Err("bad hub");
        }
        let ports = hub[2].min(8);
        for i in 1..=ports {
            p.control([0x23, 3, 8, 0, i, 0, 0, 0], &mut [])?;
        }
        delay(100 + 2 * hub[5] as u64);
        for i in 1..=ports {
            hub_change(p, i, devices, true)?;
        }
        let mut rest = &config[..n];
        while rest.len() >= 2 && rest[0] >= 2 && rest[0] as usize <= rest.len() {
            let (d, tail) = rest.split_at(rest[0] as usize);
            rest = tail;
            if d.len() >= 7 && d[1] == 5 && d[2] & 0x80 != 0 && d[3] & 3 == 3 {
                let size = u16::from_le_bytes([d[4], d[5]]) as usize;
                if !(1..=64).contains(&size) {
                    return Err("invalid hub endpoint");
                }
                devices.push(Hid {
                    hub: Some((ports, p.mps)),
                    trace: false,
                    kind: DeviceKind::Other,
                    device: 0,
                    address: p.address,
                    chars: size as u32 | ((d[2] & 15) as u32) << 11 | IN | 3 << 18,
                    size,
                    pid: 0,
                    old: [0; 8],
                    next: crate::time::Instant::now(),
                    interval: Duration::from_millis(d[6].max(1) as u64),
                });
                break;
            }
        }
        return Ok(());
    }
    if storage::attach(*p, address, &config[..n])? {
        return Ok(());
    }
    let mut desc = &config[..n];
    let mut interface = None;
    let mut configured = false;
    let mut claimed = 0u16;
    while !desc.is_empty() {
        if desc.len() < 2 || desc[0] < 2 || desc[0] as usize > desc.len() {
            return Err("malformed configuration descriptor");
        }
        let (d, rest) = desc.split_at(desc[0] as usize);
        desc = rest;
        if d[1] == 4 {
            interface = if d.len() >= 9 && d[3] == 0 && d[5..7] == [3, 1] {
                Some((d[2], d[7]))
            } else {
                None
            };
        }
        if d[1] == 5
            && d.len() >= 7
            && d[2] & 0x80 != 0
            && d[3] & 3 == 3
            && let Some((id, protocol)) = interface
        {
            let kind = match protocol {
                1 => DeviceKind::Keyboard,
                2 => DeviceKind::Mouse,
                _ => continue,
            };
            let size = u16::from_le_bytes([d[4], d[5]]) as usize;
            if !(3..=64).contains(&size) || d[2] & 15 == 0 {
                return Err("bad HID endpoint");
            }
            let ep = (d[2] & 15) as u32;
            if claimed & (1 << ep) != 0 || (kind == DeviceKind::Keyboard && size < 8) {
                continue;
            }
            claimed |= 1 << ep;
            interface = None;
            if !configured {
                p.control([0, 9, config[5], 0, 0, 0, 0, 0], &mut [])?;
                configured = true;
            }
            let interval = d[6];
            p.control([0x21, 11, 0, 0, id, 0, 0, 0], &mut [])?;
            let device = input::register_port(
                address,
                ep as u8,
                InputDeviceInfo {
                    id: 0,
                    kind,
                    name: alloc::format!("USB {kind:?}"),
                    abs: [None, None],
                    keys: if kind == DeviceKind::Mouse { 3 } else { 104 },
                    ids: (
                        3,
                        u16::from_le_bytes([dev[8], dev[9]]),
                        u16::from_le_bytes([dev[10], dev[11]]),
                        u16::from_le_bytes([dev[12], dev[13]]),
                    ),
                },
            );
            crate::info!("USB: {kind:?} ready");
            devices.push(Hid {
                hub: None,
                trace: crate::bootargs::has("pi-input-test"),
                kind,
                device,
                address: p.address,
                chars: size as u32 | ep << 11 | IN | 3 << 18,
                size,
                pid: 0,
                old: [0; 8],
                next: crate::time::Instant::now(),
                interval: Duration::from_millis(interval.max(1) as u64),
            });
        }
    }
    if !configured {
        crate::info!("USB: no boot HID interface, skipping device")
    }
    Ok(())
}
pub(super) fn publish(kind: DeviceKind, device: u8, old: &mut [u8; 8], r: &[u8]) -> bool {
    let mut batch = [InputEvent::default(); 24];
    let mut n = 0;
    let time_ns = crate::time::now_ns();
    let mut push = |ev_type, code, value| {
        batch[n] = InputEvent {
            device,
            kind: kind as u8,
            time_ns,
            ev_type,
            code,
            value,
            raw: value,
            ..Default::default()
        };
        n += 1;
    };
    if kind == DeviceKind::Mouse && r.len() >= 3 {
        for i in 0..3 {
            if (old[0] ^ r[0]) & (1 << i) != 0 {
                push(EV_KEY, BTN_LEFT + i, ((r[0] >> i) & 1) as i32)
            }
        }
        for i in 1..=2 {
            if r[i] != 0 {
                push(EV_REL, (i - 1) as u16, r[i] as i8 as i32)
            }
        }
        // Some boot mice append a signed wheel delta after X and Y.
        if let Some(&wheel) = r.get(3)
            && wheel != 0
        {
            push(EV_REL, REL_WHEEL, wheel as i8 as i32);
            if crate::bootargs::has("pi-input-test") {
                crate::info!("USB: wheel delivered")
            }
        }
        old[0] = r[0];
    } else if kind == DeviceKind::Keyboard
        && r.len() == 8
        && !r[2..].iter().any(|k| matches!(k, 1..=3))
    {
        for (i, key) in [29, 42, 56, 125, 97, 54, 100, 126].into_iter().enumerate() {
            if (old[0] ^ r[0]) & (1 << i) != 0 {
                push(EV_KEY, key, ((r[0] >> i) & 1) as i32)
            }
        }
        for (from, to, value) in [(&old[2..], &r[2..], 0), (&r[2..], &old[2..], 1)] {
            for &k in from {
                if !to.contains(&k)
                    && let Some(&code) = KEYS.get(k as usize)
                    && code != 0
                {
                    push(EV_KEY, code, value)
                }
            }
        }
        old.copy_from_slice(r);
    } else {
        return false;
    }
    push(EV_SYN, SYN_REPORT, 0);
    if n > 1 {
        input::publish(&batch[..n]);
    }
    n > 1
}
#[rustfmt::skip]
const KEYS:&[u16]=&[
0,0,0,0,30,48,46,32,18,33,34,35,23,36,37,38,50,49,24,25,16,19,31,20,22,47,17,45,21,44,
2,3,4,5,6,7,8,9,10,11,28,1,14,15,57,12,13,26,27,43,43,39,40,41,51,52,53,58,
59,60,61,62,63,64,65,66,67,68,87,88,99,70,119,110,102,104,111,107,109,106,105,108,103,
69,98,55,74,78,96,79,80,81,75,76,77,71,72,73,82,83,86,127];
