//! Boot-attached root-port HID keyboard and pointer on a PCI UHCI controller.
use super::{console, memory, pci, tasks};
use crate::once::Once;
use core::{
    arch::asm,
    sync::atomic::{AtomicU8, AtomicU64, Ordering, fence},
};

fn input(port: u16) -> u16 {
    let v: u16;
    // SAFETY: these ports belong to the selected PCI UHCI function.
    unsafe { asm!("in ax,dx",in("dx")port,out("ax")v,options(nostack)) }
    v
}
fn output(port: u16, v: u16) {
    // SAFETY: the boot CPU owns the selected UHCI register bank.
    unsafe { asm!("out dx,ax",in("dx")port,in("ax")v,options(nostack)) }
}
fn put(addr: usize, v: u32) {
    // SAFETY: callers pass aligned words inside pinned controller DMA pages.
    unsafe { (addr as *mut u32).write_volatile(v) }
}
fn get(addr: usize) -> u32 {
    // SAFETY: callers pass aligned words inside pinned controller DMA pages.
    unsafe { (addr as *const u32).read_volatile() }
}
fn sleep_tick() {
    // SAFETY: boot enumeration runs with IF clear and the PIT gate installed.
    unsafe { asm!("sti", "hlt", "cli", options(nostack)) }
}
fn delay(ticks: u64) {
    let start = tasks::nested_ticks();
    while tasks::nested_ticks().wrapping_sub(start) < ticks {
        sleep_tick()
    }
}
const ACTIVE: u32 = 1 << 23;
#[derive(Clone, Copy)]
pub(super) struct Bus {
    io: u16,
    td: usize,
    low: bool,
    ep0: usize,
}
impl Bus {
    pub(super) fn connected(&self,address:u8)->bool{matches!(address,1|2)&&input(self.io+16+2*(u16::from(address)-1))&5==5}

    fn arm(
        &self,
        pid: u8,
        address: u8,
        ep: u8,
        toggle: bool,
        len: usize,
        data: usize,
        interrupt: bool,
    ) {
        let token = (len.wrapping_sub(1) as u32 & 2047) << 21
            | (u32::from(toggle) << 19)
            | (u32::from(ep) << 15)
            | (u32::from(address) << 8)
            | u32::from(pid);
        put(self.td + 8, token);
        put(self.td + 12, data as u32);
        fence(Ordering::Release);
        put(
            self.td + 4,
            ACTIVE | (3 << 27) | (u32::from(self.low) << 26) | (u32::from(interrupt) << 24) | 2047,
        );
    }
    fn packet(&self, pid: u8, addr: u8, toggle: bool, len: usize, data: usize) -> Option<usize> {
        self.arm(pid, addr, 0, toggle, len, data, false);
        self.wait_packet()
    }
    fn wait_packet(&self) -> Option<usize> {
        let start = tasks::nested_ticks();
        loop {
            let status = get(self.td + 4);
            if status & ACTIVE == 0 {
                fence(Ordering::Acquire);
                return (status & 0x007e0000 == 0).then_some(((status as usize & 2047) + 1) & 2047);
            }
            if tasks::nested_ticks().wrapping_sub(start) > 30 {
                return None;
            }
            sleep_tick()
        }
    }
    pub(super) fn bulk(&self, addr: u8, pipe: u8, toggle: bool, buf: &mut [u8]) -> Option<usize> {
        if buf.len() > 64 {
            return None;
        }
        let dma = self.td + 64;
        if pipe & 128 == 0 {
            // SAFETY: the caller serializes transfers and the pinned DMA buffer holds 64 bytes.
            unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr(), dma as *mut u8, buf.len()) }
        }
        self.arm(
            if pipe & 128 == 0 { 0xe1 } else { 0x69 },
            addr,
            pipe & 15,
            toggle,
            buf.len(),
            dma,
            true,
        );
        let n = self.wait_packet()?;
        if n > buf.len() {
            return None;
        }
        if pipe & 128 != 0 {
            // SAFETY: successful completion transfers n validated bytes to the CPU.
            unsafe { core::ptr::copy_nonoverlapping(dma as *const u8, buf.as_mut_ptr(), n) }
        }
        Some(n)
    }
    fn control(&self, addr: u8, setup: [u8; 8], buff: &mut [u8]) -> Option<usize> {
        let data = self.td + 64;
        // SAFETY: the setup packet fits in the dedicated DMA buffer.
        unsafe { core::ptr::copy_nonoverlapping(setup.as_ptr(), data as *mut u8, 8) }
        self.packet(0x2d, addr, false, 8, data)?;
        let mut used = 0;
        let mut toggle = true;
        while used < buff.len() {
            let count = self.ep0.min(buff.len() - used);
            let got = self.packet(0x69, addr, toggle, count, data)?;
            if got > count {
                return None;
            }
            // SAFETY: a completed IN packet initialized exactly got bytes.
            unsafe {
                core::ptr::copy_nonoverlapping(data as *const u8, buff[used..].as_mut_ptr(), got)
            }
            used += got;
            toggle = !toggle;
            if got < count {
                break;
            }
        }
        self.packet(
            if setup[0] & 128 == 0 { 0x69 } else { 0xe1 },
            addr,
            true,
            0,
            data,
        )?;
        Some(used)
    }
    fn descriptor(&self, addr: u8, kind: u8, index: u8, lang: u16, b: &mut [u8]) -> Option<usize> {
        let [lo, hi] = (b.len() as u16).to_le_bytes();
        let [l, h] = lang.to_le_bytes();
        self.control(addr, [128, 6, index, kind, l, h, lo, hi], b)
    }
    fn enumerate(&mut self, addr: u8) -> Option<(u8, usize, bool, bool)> {
        let mut dev = [0; 18];
        self.descriptor(0, 1, 0, 0, &mut dev[..8])?;
        self.ep0 = match dev[7] {
            v @ (8 | 16 | 32 | 64) => v as usize,
            _ => return None,
        };
        self.control(0, [0, 5, addr, 0, 0, 0, 0, 0], &mut [])?;
        delay(1);
        if self.descriptor(addr, 1, 0, 0, &mut dev)? != 18 {
            return None;
        }
        let tablet = if dev[8..10] == [0x27, 0x06] && dev[15] != 0 {
            let mut name = [0; 64];
            let n = self
                .descriptor(addr, 3, dev[15], 0x409, &mut name)
                .unwrap_or(0);
            name[..n].windows(12).any(|w| w == b"T\0a\0b\0l\0e\0t\0")
        } else {
            false
        };
        let mut b = [0; 256];
        self.descriptor(addr, 2, 0, 0, &mut b[..9])?;
        let total = u16::from_le_bytes([b[2], b[3]]) as usize;
        if !(9..=b.len()).contains(&total)
            || self.descriptor(addr, 2, 0, 0, &mut b[..total])? != total
        {
            return None;
        }
        let mut storage = false;
        let mut pipes = [(0u8, 0usize); 2];
        let mut iface = None;
        let mut pos = 0;
        while pos + 2 <= total {
            let end = pos + b[pos] as usize;
            if end <= pos + 1 || end > total {
                return None;
            }
            let d = &b[pos..end];
            pos = end;
            match d[1] {
                4 if d.len() >= 9 => {
                    storage = d[3] == 0 && d[5] == 8 && matches!(d[6], 2 | 5 | 6) && d[7] == 0x50;
                    pipes = [(0, 0); 2];
                    iface =
                        (d[3] == 0 && d[5] == 3 && (tablet || (d[6] == 1 && matches!(d[7], 1 | 2))))
                            .then_some((d[2], d[7] == 1))
                }
                5 if storage && d.len() >= 7 && d[3] & 3 == 2 => {
                    let len = u16::from_le_bytes([d[4], d[5]]) as usize;
                    if !matches!(len, 8 | 16 | 32 | 64) || d[2] & 15 == 0 {
                        return None;
                    }
                    pipes[(d[2] >> 7) as usize] = (d[2], len);
                    if pipes.iter().all(|p| p.1 != 0) {
                        self.control(addr, [0, 9, b[5], 0, 0, 0, 0, 0], &mut [])?;
                        if !crate::platform::try_mode() && super::removable::attach((*self).into(), addr, pipes) {
                            return Some((0, 0, false, false));
                        }
                        return None;
                    }
                }
                5 if d.len() >= 7 && d[2] & 128 != 0 && d[3] & 3 == 3 && iface.is_some() => {
                    let len = u16::from_le_bytes([d[4], d[5]]) as usize;
                    if !(3..=64).contains(&len) {
                        return None;
                    }
                    self.control(addr, [0, 9, b[5], 0, 0, 0, 0, 0], &mut [])?;
                    if !tablet {
                        self.control(addr, [0x21, 11, 0, 0, iface?.0, 0, 0, 0], &mut [])?;
                    }
                    return Some((d[2] & 15, len, tablet, iface?.1));
                }
                _ => {}
            }
        }
        None
    }
}
struct Endpoint {
    bus: Bus,
    ep: u8,
    len: usize,
    addr: u8,
    keyboard: bool,
    previous: AtomicU64,
    tablet: bool,
    toggle: AtomicU8,
    buttons: AtomicU8,
}
static PORTS: [Once<Endpoint>; 8] = [const { Once::new() }; 8];
static CONTROLLERS: [Once<(u16, u32)>; 4] = [const { Once::new() }; 4];
pub fn keyboard() -> bool {
    PORTS.iter().filter_map(Once::get).any(|p| p.keyboard)
}
impl Endpoint {
    fn submit(&self) {
        self.bus.arm(
            0x69,
            self.addr,
            self.ep,
            self.toggle.load(Ordering::Relaxed) != 0,
            self.len,
            self.bus.td + 64,
            true,
        )
    }
}
pub fn bound(bdf: u32) -> bool {
    CONTROLLERS.iter().filter_map(Once::get).any(|&(_, id)| id == bdf)
}
pub fn irq() {
    for (io, _) in CONTROLLERS.iter().filter_map(Once::get) {
        let status = input(*io + 2) & 0x1f;
        if status != 0 {
            output(*io + 2, status);
            for p in PORTS
                .iter()
                .filter_map(Once::get)
                .filter(|p| p.bus.io == *io)
            {
                complete(p)
            }
        }
    }
}
fn complete(p: &Endpoint) {
    let td = get(p.bus.td + 4);
    if td & ACTIVE != 0 || td & 0x007e0000 != 0 {
        return;
    }
    fence(Ordering::Acquire);
    let n = ((td as usize & 2047) + 1) & 2047;
    if p.keyboard {
        if n == 8 {
            let data = p.bus.td + 64;
            let report = (get(data) as u64 | (get(data + 4) as u64) << 32).to_le_bytes();
            if !report[2..].iter().any(|k| matches!(k, 1..=3)) {
                let old = p
                    .previous
                    .swap(u64::from_le_bytes(report), Ordering::Relaxed)
                    .to_le_bytes();
                super::ps2::usb_keyboard(old, report);
            }
        }
    } else if n <= p.len && n >= if p.tablet { 6 } else { 3 } {
        // SAFETY: the TD is inactive and the checked report fits the DMA buffer.
        let r = unsafe { core::slice::from_raw_parts((p.bus.td + 64) as *const u8, n) };
        let previous=p.buttons.swap(r[0],Ordering::Relaxed);
        if p.tablet {super::ps2::usb_pointer(true,u16::from_le_bytes([r[1],r[2]]) as i32,u16::from_le_bytes([r[3],r[4]]) as i32,previous,r[0],r[5] as i8 as i32)}else{super::ps2::usb_mouse(previous,r)}
    }
    p.toggle.fetch_xor(1, Ordering::Relaxed);
    p.submit()
}
pub fn init() {
    for (index, dev) in pci::devices()
        .iter()
        .filter(|d| d.second == 0x0c0300)
        .take(4)
        .enumerate()
    {
        let f = pci::Function::from_bdf(dev.first);
        let bar = f.read(0x20);
        let io = (bar & !31) as u16;
        let irq = f.read(0x3c) as u8;
        if bar & 1 == 0
            || bar > 65535
            || io == 0
            || !(3..=15).contains(&irq)
            || matches!(irq, 4 | 8 | 12)
        {
            continue;
        }
        f.write(4, 2, (f.read(4) | 5) & !0x400);
        if (0..2).all(|i| input(io + 16 + 2 * i) & 1 == 0) {
            continue;
        }
        // Route completions to PCI INTx and disable legacy keyboard emulation.
        if f.read(0) as u16 == 0x8086 {
            f.write(0xc0, 2, 0x2000);
        }
        output(io + 4, 0);
        output(io, 2);
        delay(2);
        if input(io) & 2 != 0 {
            continue;
        }
        let frames = memory::pages(0);
        let td = memory::pages(0);
        if frames > u32::MAX as usize || td > u32::MAX as usize {
            continue;
        }
        put(td, 1);
        put(td + 256, 1);
        for i in 0..1024 {
            put(frames + i * 4, (td + 256 * (i % 2)) as u32)
        }
        // SAFETY: FRBASEADD requires one 32-bit port write of an aligned DMA address.
        unsafe { asm!("out dx,eax",in("dx")io+8,in("eax")frames as u32,options(nostack)) }
        output(io + 6, 0);
        output(io + 2, 0x3f);
        output(io, 0xc1);
        let mut bound = false;
        for i in 0..2 {
            let td = td + 256 * i as usize;
            let port = io + 16 + i * 2;
            if input(port) & 1 == 0 {
                continue;
            }
            output(port, 0x200);
            delay(6);
            output(port, 0);
            delay(2);
            output(port, 0xe);
            delay(1);
            if input(port) & 5 != 5 {
                continue;
            }
            let mut bus = Bus {
                io,
                td,
                low: input(port) & 256 != 0,
                ep0: 8,
            };
            let addr = i as u8 + 1;
            if let Some((ep, len, tablet, keyboard)) = bus.enumerate(addr) {
                bound = true;
                if ep == 0 {
                    continue;
                }
                crate::warn!("UHCI port {addr}: keyboard={keyboard} tablet={tablet}");
                let _ = PORTS[2 * index + i as usize].set(Endpoint {
                    addr,
                    keyboard,
                    previous: AtomicU64::new(0),
                    bus,
                    ep,
                    len,
                    tablet,
                    toggle: AtomicU8::new(0),
                    buttons: AtomicU8::new(0),
                });
                crate::bootlog::device(crate::bootlog::DeviceState::Ready,if keyboard {
                    "UHCI USB keyboard ready"
                } else if tablet {
                    "UHCI USB tablet ready"
                } else {
                    "UHCI USB mouse ready"
                });
                continue;
            }
            output(port, 0);
            delay(1);
            put(td + 4, 0);
        }
        if bound {
            let _ = CONTROLLERS[index].set((io, dev.first));
            output(io + 2, 0x3f);
            output(io + 4, 4);
            let pic = if irq >= 8 { 0xa1 } else { 0x21 };
            console::write(pic, console::read(pic) & !(1 << (irq % 8)));
            console::write(0x21, console::read(0x21) & !4);
            for p in PORTS
                .iter()
                .filter_map(Once::get)
                .filter(|p| p.bus.io == io)
            {
                p.submit();
            }
            continue;
        }
        output(io, 0)
    }
}
