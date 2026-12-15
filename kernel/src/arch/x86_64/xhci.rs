//! xHCI root ports. One synchronous command or control/bulk TD at a time.
//! Interrupt IN endpoints requeue independently. DMA pages stay pinned.
use super::{
    memory,
    pci::Function,
    pcio::{Resource, delay, wait},
    ps2,
};
use crate::once::Once;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*, fence};
const BASE: usize = 0xffff_c300_0000_0000;
const SIZE: usize = 65536;
const PORTS: usize = 32;
const IOC: u32 = 1 << 5;
const CHANGES: u32 = 0xfe0000;
static PCI: Once<Resource> = Once::new();
static HOST: Once<Host> = Once::new();
pub fn probe(f: Function) {
    if let Some(r) = Resource::bar(f) {
        let _ = PCI.set(r);
    }
}
pub fn map(root: &memory::Root) {
    if let Some(r) = PCI.get() {
        r.map(root, BASE, SIZE);
        if let Some(pa) = apic_base() {
            root.map_borrowed(LAPIC, pa, memory::NX | memory::WRITE | 0x18)
        }
    }
}
pub fn bound(bdf: u32) -> bool {
    HOST.get().is_some_and(|h| !h.failed.load(Relaxed))
        && PCI.get().is_some_and(|r| r.f.bdf() == bdf)
}
fn rd(p: usize) -> u32 {
    // SAFETY: aligned register addresses or pinned queue/context words.
    unsafe { (p as *const u32).read_volatile() }
}
fn wr(p: usize, v: u32) {
    // SAFETY: aligned words in a mapped register window or owned DMA page.
    unsafe { (p as *mut u32).write_volatile(v) }
}
fn addr(p: usize, a: usize) {
    wr(p, a as u32);
    wr(p + 4, (a >> 32) as u32)
}
fn clear(p: usize) {
    // SAFETY: the controller has released this private page before reuse.
    unsafe { core::ptr::write_bytes(p as *mut u8, 0, 4096) }
}
fn page() -> usize {
    memory::pages(0)
}
struct Ring {
    base: usize,
    next: AtomicUsize,
}
impl Ring {
    fn new() -> Self {
        Self {
            base: page(),
            next: AtomicUsize::new(0),
        }
    }
    fn reset(&self) {
        clear(self.base);
        self.next.store(0, Relaxed)
    }
    fn put(&self, param: usize, status: u32, flags: u32) -> usize {
        let seq = self.next.load(Relaxed);
        let i = seq % 255;
        let cycle = 1 - ((seq / 255) & 1) as u32;
        let p = self.base + 16 * i;
        if i == 254 {
            addr(p + 16, self.base);
            fence(Release);
            wr(p + 28, (6 << 10) | 2 | cycle | (flags & 16));
        }
        addr(p, param);
        wr(p + 8, status);
        fence(Release);
        wr(p + 12, flags | cycle);
        self.next.store((seq + 1) % 510, Relaxed);
        p
    }
}
struct Port {
    slot: AtomicUsize,
    generation: AtomicUsize,
    ctx: usize,
    control: Ring,
    out: Ring,
    input: Ring,
    buf: usize,
    hid: AtomicUsize,
    previous: AtomicU64,
    companion: AtomicUsize,
    other_previous: AtomicU64,
    ids: AtomicUsize,
}
impl Port {
    fn new() -> Self {
        Self {
            slot: AtomicUsize::new(0),
            generation: AtomicUsize::new(0),
            ctx: page(),
            control: Ring::new(),
            out: Ring::new(),
            input: Ring::new(),
            buf: page(),
            hid: AtomicUsize::new(0),
            previous: AtomicU64::new(0),
            companion: AtomicUsize::new(0),
            other_previous: AtomicU64::new(0),
            ids: AtomicUsize::new(0),
        }
    }
    fn release(&self) {
        Self::release_input(&self.companion, &self.other_previous);
        Self::release_input(&self.hid, &self.previous);
    }
    fn release_input(info:&AtomicUsize, previous:&AtomicU64) {
        let kind = info.swap(0, Relaxed) >> 24;
        let old = previous.swap(0, Relaxed).to_le_bytes();
        if kind == 1 {
            ps2::usb_keyboard(old, [0; 8])
        } else if kind != 0 && old[0] != 0 {
            ps2::usb_mouse(old[0], &[0, 0, 0])
        }
    }
}
struct Host {
    op: usize,
    db: usize,
    ir: usize,
    ports: usize,
    slots: usize,
    cs: usize,
    dcbaa: usize,
    ic: usize,
    command: Ring,
    events: usize,
    head: AtomicUsize,
    devices: [Once<Port>; PORTS + 15],
    hub: AtomicUsize,
    downstream: AtomicUsize,
    notifications: AtomicUsize,
    pending: AtomicUsize,
    result: AtomicU64,
    changes: AtomicUsize,
    failed: AtomicBool,
}
impl Host {
    fn reg(&self, i: usize) -> usize {
        self.op + 0x400 + i * 16
    }
    fn bell(&self, slot: usize, ep: u32) {
        fence(Release);
        wr(self.db + slot * 4, ep)
    }
    fn submit(&self, ptr: usize, slot: usize, ep: u32) -> Option<(usize, usize)> {
        if self.failed.load(Relaxed) {
            return None;
        }
        self.pending.store(ptr, Release);
        self.bell(slot, ep);
        if !wait(150, || self.pending.load(Acquire) == 0) {
            self.failed.store(true, Relaxed);
            crate::warn!(
                "xHCI timeout slot {slot} ep {ep} status {:#x}",
                rd(self.op + 4)
            );
            return None;
        }
        let ev = self.result.load(Relaxed);
        let cc = (ev >> 24) & 255;
        if cc != 1 && cc != 13 {
            crate::warn!("xHCI completion {cc} slot {slot} ep {ep}");
            return None;
        }
        Some(((ev >> 56) as usize, (ev & 0xffffff) as usize))
    }
    fn cmd(&self, ty: u32, slot: usize, param: usize) -> Option<usize> {
        let p = self
            .command
            .put(param, 0, (ty << 10) | ((slot as u32) << 24));
        Some(self.submit(p, 0, 0)?.0)
    }
    fn control(&self, d: &Port, setup: [u8; 8], buf: &mut [u8]) -> Option<()> {
        let n = buf.len();
        if n > 4096 {
            return None;
        }
        let mut req = setup;
        req[6..].copy_from_slice(&(n as u16).to_le_bytes());
        d.control.put(
            usize::from_le_bytes(req),
            8,
            (2 << 10) | (1 << 6) | if n > 0 { 3 << 16 } else { 0 },
        );
        if n > 0 {
            clear(d.buf);
            d.control.put(d.buf, n as u32, (3 << 10) | (1 << 16));
        }
        let p = d
            .control
            .put(0, 0, (4 << 10) | IOC | if n == 0 { 1 << 16 } else { 0 });
        self.submit(p, d.slot.load(Relaxed), 1)?;
        // SAFETY: successful status stage retires the data TRB. Buffer fits one page.
        unsafe { core::ptr::copy_nonoverlapping(d.buf as *const u8, buf.as_mut_ptr(), n) }
        Some(())
    }
    fn arm(&self, d: &Port) {
        self.arm_input(d, false);
    }
    fn arm_input(&self,d:&Port,other:bool){
        let (info,ring,buf)=if other{(d.companion.load(Acquire), &d.out, d.buf+128)}else{(d.hid.load(Acquire), &d.input,d.buf)};
        if info==0{return}
        let ep = (info & 255) as u32;
        let len = ((info >> 8) & 65535) as u32;
        ring.put(buf, len, (1 << 10) | IOC | 4);
        self.bell(d.slot.load(Relaxed), ep)
    }
    fn report(&self, ptr: usize, status: u32, flags: u32) {
        if let Some(d) = speaker()
            && d.slot.load(Relaxed) == (flags >> 24) as usize
            && (d.out.base..d.out.base + 4096).contains(&ptr)
        {
            if QUEUED.load(Relaxed) == 0 {
                return;
            }
            if status >> 24 != 1 {
                QUEUED.store(0, Relaxed);
                SPEAKER.store(0, Relaxed);
                super::audio::complete(16);
            } else {
                QUEUED.fetch_sub(1, Relaxed);
                if !queue_packet(d) && QUEUED.load(Relaxed) == 0 {
                    super::audio::complete(4)
                } else {
                    self.bell(d.slot.load(Relaxed), ISO_EP.load(Relaxed) as u32)
                }
            }
            return;
        }
        let slot = (flags >> 24) as usize;
        for d in self.devices.iter().filter_map(Once::get) {
            if d.slot.load(Relaxed)!=slot {continue;}
            let other=(d.out.base..d.out.base+4096).contains(&ptr);
            let (info,previous,buf)=if other {
                (d.companion.load(Acquire),&d.other_previous,d.buf+128)
            } else if (d.input.base..d.input.base+4096).contains(&ptr) {
                (d.hid.load(Acquire),&d.previous,d.buf)
            } else {continue};
            if info==0 || (info&255)!=((flags>>16)&31) as usize {continue}
            if !matches!(status >> 24, 1 | 13) {
                Port::release_input(if other { &d.companion } else { &d.hid },previous);
                return;
            }
            let len = ((info >> 8) & 65535).saturating_sub((status & 0xffffff) as usize);
            let r = (rd(buf) as u64 | ((rd(buf + 4) as u64) << 32)).to_le_bytes();
            let kind = info >> 24;
            if kind == 5 {
                self.notifications.fetch_or(
                    u16::from_le_bytes([r[0], if len > 1 { r[1] } else { 0 }]) as usize,
                    Release,
                );
                return;
            } else if kind == 1 && len >= 8 && !r[2..].iter().any(|k| matches!(k, 1..=3)) {
                let old = previous.swap(u64::from_le_bytes(r), Relaxed);
                ps2::usb_keyboard(old.to_le_bytes(), r);
            } else if kind == 2 && len >= 3 {
                ps2::usb_mouse(
                    previous.swap(r[0] as u64, Relaxed) as u8,
                    &r[..len.min(4)],
                );
            } else if kind == 3 && len >= 6 {
                let old = previous.swap(r[0] as u64, Relaxed);
                ps2::usb_pointer(
                    true,
                    u16::from_le_bytes([r[1], r[2]]) as i32,
                    u16::from_le_bytes([r[3], r[4]]) as i32,
                    old as u8,
                    r[0],
                    r[5] as i8 as i32,
                );
            }
            self.arm_input(d,other);
            break;
        }
    }
    fn service(&self) {
        if !MSI.load(Acquire) && rd(self.ir) & 1 == 0 {
            return;
        }
        wr(self.op + 4, 8);
        wr(self.ir, 3);
        let mut head = self.head.load(Relaxed);
        for _ in 0..256 {
            let p = self.events + (head % 256) * 16;
            let flags = rd(p + 12);
            if flags & 1 != 1 - (head / 256) as u32 {
                break;
            }
            fence(Acquire);
            let status = rd(p + 8);
            let param = rd(p) as usize | ((rd(p + 4) as usize) << 32);
            let ty = (flags >> 10) & 63;
            match ty {
                32 | 33 if param != 0 && param == self.pending.load(Relaxed) => {
                    self.result
                        .store((flags as u64) << 32 | status as u64, Relaxed);
                    self.pending.store(0, Release);
                }
                32 => self.report(param, status, flags),
                34 => {
                    let port = (param >> 24) & 255;
                    if port > 0 && port <= self.ports {
                        let reg = self.reg(port - 1);
                        let v = rd(reg);
                        if v & (1 << 17) != 0 {
                            self.changes.fetch_or(1 << (port - 1), Release);
                        }
                        wr(reg, (v & CHANGES) | 512);
                    }
                }
                _ => {}
            }
            head = (head + 1) % 512;
        }
        self.head.store(head, Relaxed);
        addr(self.ir + 24, self.events + 16 * (head % 256) + 8);
    }
}
pub fn irq() {
    if MSI.load(Acquire) {
        return;
    }
    if let Some(h) = HOST.get() {
        h.service()
    }
}
fn dci(ep: u8) -> usize {
    (ep & 15) as usize * 2 + (ep >> 7) as usize
}
fn endpoint(p: usize, ty: u32, len: usize, interval: u32, ring: &Ring) {
    wr(p, interval << 16);
    wr(
        p + 4,
        ((len as u32) << 16) | (ty << 3) | if ty == 1 { 0 } else { 6 },
    );
    addr(p + 8, ring.base | 1);
    wr(
        p + 16,
        len as u32
            | if ty == 7 || ty == 1 {
                (len as u32) << 16
            } else {
                0
            },
    );
}
impl Host {
    fn attach(&self, i: usize) -> Option<()> {
        let reg = self.reg(i);
        if rd(reg) & 1 == 0 {
            return Some(());
        }
        if rd(reg) & 2 == 0 {
            wr(reg, 512 | 16 | CHANGES);
            if !wait(60, || rd(reg) & 18 == 2) {
                return None;
            }
        }
        let speed = (rd(reg) >> 10) & 15;
        self.enumerate(i, i, 0, speed)
    }
    fn enumerate(&self, i: usize, root: usize, route: u32, speed: u32) -> Option<()> {
        let max = match speed {
            1 | 2 => 8,
            3 => 64,
            4 | 5 => 512,
            _ => return None,
        };
        let slot = self.cmd(9, 0, 0)?;
        if slot == 0 || slot > self.slots {
            return None;
        }
        let d = self.devices[i].call_once(Port::new);
        d.slot.store(slot, Relaxed);
        d.generation.fetch_add(1, Relaxed);
        clear(d.ctx);
        clear(self.ic);
        for ring in [&d.control, &d.input, &d.out] {
            ring.reset()
        }
        addr(self.dcbaa + slot * 8, d.ctx);
        let sc = self.ic + self.cs;
        wr(self.ic + 4, 3);
        wr(sc, route | (speed << 20) | (1 << 27));
        wr(sc + 4, ((root + 1) as u32) << 16);
        if route != 0 && speed <= 2 && (rd(self.reg(root)) >> 10) & 15 == 3 {
            wr(
                sc + 8,
                self.devices[root].get()?.slot.load(Relaxed) as u32 | route << 8,
            );
        }
        endpoint(sc + self.cs, 4, max, 0, &d.control);
        self.cmd(11, slot, self.ic)?;
        let mut dev = [0u8; 18];
        self.control(d, [128, 6, 0, 1, 0, 0, 0, 0], &mut dev[..8])?;
        if speed == 1 && dev[7] != 8 {
            if !matches!(dev[7], 16 | 32 | 64) {
                return None;
            }
            clear(self.ic);
            wr(self.ic + 4, 2);
            wr(sc + self.cs + 4, (dev[7] as u32) << 16);
            self.cmd(13, slot, self.ic)?;
        }
        self.control(d, [128, 6, 0, 1, 0, 0, 0, 0], &mut dev)?;
        d.ids.store((u16::from_le_bytes([dev[8],dev[9]]) as usize)<<16 | u16::from_le_bytes([dev[10],dev[11]]) as usize, Relaxed);
        let mut config = [0u8; 512];
        let get = [128, 6, 0, 2, 0, 0, 0, 0];
        self.control(d, get, &mut config[..9])?;
        let n = u16::from_le_bytes([config[2], config[3]]) as usize;
        if !(9..=config.len()).contains(&n) {
            return None;
        }
        self.control(d, get, &mut config[..n])?;
        let mut kind = 0;
        let mut iface = 0;
        let mut format_ok = false;
        let mut pipes = [(0u8, 0usize); 2];
        let mut interval = 0;
        let mut b = &config[..n];
        while b.len() >= 2 {
            let size = b[0] as usize;
            if size < 2 || size > b.len() {
                return None;
            }
            let v = &b[..size];
            b = &b[size..];
            match v[1] {
                4 if size >= 9 => {
                    iface = v[2];
                    format_ok = false;
                    pipes = [(0, 0); 2];
                    kind = match (v[3], v[5], v[6], v[7]) {
                        (0, 9, _, _) if route == 0 && speed <= 3 && self.hub.load(Relaxed) == 0 => {
                            5
                        }
                        (1, 1, 2, 0) if speed == 1 && SPEAKER.load(Relaxed) == 0 => 6,
                        (0, 3, 1, 1) => 1,
                        (0, 3, 1, 2) => 2,
                        (0, 3, _, _) if dev[8..10] == [0x27, 6] => 3,
                        (0, 8, 2 | 5 | 6, 80) if !crate::platform::try_mode() => 4,
                        _ => 0,
                    }
                }
                36 if kind == 6 && size >= 11 && v[2] == 2 => {
                    format_ok = v[3..11] == [1, 2, 2, 16, 1, 0x80, 0xbb, 0];
                }
                5 if size >= 7 && kind != 0 && v[2] & 15 != 0 => {
                    let len = u16::from_le_bytes([v[4], v[5]]) as usize;
                    let dir = (v[2] >> 7) as usize;
                    if kind == 6 {
                        if format_ok && dir == 0 && v[3] & 3 == 1 && len == 192 && v[6] == 1 {
                            pipes[0] = (v[2], len);
                            interval = 3;
                            break;
                        }
                        continue;
                    }
                    if kind == 4 && v[3] & 3 == 2 && matches!(len, 8 | 16 | 32 | 64 | 512 | 1024) {
                        pipes[dir] = (v[2], len);
                        if pipes.iter().all(|p| p.1 != 0) {
                            break;
                        }
                    } else if kind != 4
                        && dir == 1
                        && v[3] & 3 == 3
                        && (if kind == 5 { 1 } else { 3 }..=64).contains(&len)
                    {
                        pipes[1] = (v[2], len);
                        interval = if speed <= 2 {
                            3 + v[6].max(1).ilog2()
                        } else {
                            v[6].clamp(1, 16) as u32 - 1
                        };
                        break;
                    }
                }
                _ => {}
            }
        }
        if (kind != 6 && pipes[1].1 == 0) || (matches!(kind, 4 | 6) && pipes[0].1 == 0) {
            return None;
        }
        let mut hub = [0u8; 7];
        if kind == 5 {
            self.control(d, [160, 6, 0, 41, 0, 0, 0, 0], &mut hub)?;
            if !(1..=15).contains(&hub[2]) {
                return None;
            }
        }
        clear(self.ic);
        let pair=super::hid_pair::find(&config[..n],kind,iface,pipes[1].0,speed);
        let max_ep = pipes.iter().map(|p| dci(p.0)).max()?.max(pair.map_or(0,|p|dci(p.endpoint)));
        wr(sc, route | (speed << 20) | ((max_ep as u32) << 27));
        wr(sc + 4, ((root + 1) as u32) << 16);
        if route != 0 && speed <= 2 && (rd(self.reg(root)) >> 10) & 15 == 3 {
            wr(
                sc + 8,
                self.devices[root].get()?.slot.load(Relaxed) as u32 | route << 8,
            );
        }
        if kind == 5 {
            wr(sc, rd(sc) | (1 << 26));
            wr(sc + 4, rd(sc + 4) | ((hub[2] as u32) << 24));
            if speed == 3 {
                wr(sc + 8, ((hub[3] as u32 >> 5) & 3) << 16)
            }
        }
        let mut mask = 1;
        for (ep, len) in pipes {
            if len == 0 {
                continue;
            }
            let id = dci(ep);
            mask |= 1u32 << id;
            let ty = if kind == 6 {
                1
            } else if kind != 4 {
                7
            } else if ep & 128 != 0 {
                6
            } else {
                2
            };
            endpoint(
                sc + id * self.cs,
                ty,
                len,
                interval,
                if ep & 128 != 0 { &d.input } else { &d.out },
            );
        }
        if let Some(p)=pair {
            let id=dci(p.endpoint);
            mask|=1u32<<id;
            endpoint(sc+id*self.cs,7,p.packet,p.interval,&d.out);
        }
        wr(self.ic + 4, mask);
        self.cmd(12, slot, self.ic)?;
        self.control(d, [0, 9, config[5], 0, 0, 0, 0, 0], &mut [])?;
        if kind == 6 {
            self.control(d, [1, 11, 1, 0, iface, 0, 0, 0], &mut [])?;
            ISO_EP.store(dci(pipes[0].0), Relaxed);
            SPEAKER.store(i + 1, Release);
            if !crate::platform::safe(){super::audio::ensure_buffers();}
        } else if kind == 4 {
            let bus = Bus {
                port: i,
                generation: d.generation.load(Relaxed),
            };
            if !super::removable::attach(bus.into(), slot as u8, pipes) {
                return None;
            }
        } else {
            if kind == 5 {
                for n in 1..=hub[2] {
                    self.control(d, [35, 3, 8, 0, n, 0, 0, 0], &mut [])?;
                }
                delay(10 + hub[5] as u64 / 5);
                self.hub.store(i + 1, Relaxed);
                self.downstream.store(hub[2] as usize, Relaxed);
                for n in 1..=hub[2] {
                    self.child(i, n, true);
                }
            } else if kind != 3 {
                self.control(d, [33, 11, 0, 0, iface, 0, 0, 0], &mut [])?
            }
            if let Some(p)=pair {
                self.control(d,[33,11,0,0,p.interface,0,0,0],&mut [])?;
                d.companion.store((p.kind<<24)|(p.packet<<8)|dci(p.endpoint),Release);
                self.arm_input(d,true);
                crate::warn!("xHCI port {}: composite keyboard and mouse",i+1);
            }
            d.hid
                .store((kind << 24) | (pipes[1].1 << 8) | dci(pipes[1].0), Relaxed);
            self.arm(d)
        }
        let name = [
            "",
            "keyboard",
            "mouse",
            "tablet",
            "storage",
            "hub",
            "USB audio",
        ][kind];
        crate::warn!(
            "xHCI port {}: {name} ready (slot {slot}, speed {speed})",
            i + 1
        );
        crate::bootlog::device(crate::bootlog::DeviceState::Ready, name);
        Some(())
    }
    fn child(&self, root: usize, n: u8, initial: bool) -> Option<()> {
        let d = self.devices[root].get()?;
        let mut status = [0; 4];
        let get = [163, 0, 0, 0, n, 0, 0, 0];
        self.control(d, get, &mut status)?;
        for bit in 0..5 {
            if status[2] & (1 << bit) != 0 {
                self.control(d, [35, 1, 16 + bit, 0, n, 0, 0, 0], &mut [])?;
            }
        }
        if !initial && status[2] & 1 == 0 {
            return Some(());
        }
        let i = PORTS + n as usize - 1;
        if !self.detach(i) || status[0] & 1 == 0 {
            return None;
        }
        delay(10);
        self.control(d, [35, 3, 4, 0, n, 0, 0, 0], &mut [])?;
        delay(6);
        self.control(d, get, &mut status)?;
        if status[2] & 16 != 0 {
            self.control(d, [35, 1, 20, 0, n, 0, 0, 0], &mut [])?;
        }
        if status[0] & 0x13 != 3 {
            return None;
        }
        let speed = match status[1] & 6 {
            2 => 2,
            4 => 3,
            _ => 1,
        };
        if self.enumerate(i, root, n as u32, speed).is_none() {
            self.detach(i);
            return None;
        }
        Some(())
    }
    fn detach(&self, i: usize) -> bool {
        if self.hub.load(Relaxed) == i + 1 {
            for j in PORTS..self.devices.len() {
                if !self.detach(j) {
                    return false;
                }
            }
            self.hub.store(0, Relaxed);
            self.notifications.store(0, Relaxed);
        }
        if let Some(d) = self.devices[i].get() {
            let slot = d.slot.load(Relaxed);
            if slot != 0 {
                if SPEAKER.load(Relaxed) == i + 1 {
                    SPEAKER.store(0, Relaxed);
                    if QUEUED.swap(0, Relaxed) != 0 {
                        super::audio::complete(16)
                    }
                }
                d.release();
                if self.cmd(10, slot, 0).is_none() {
                    return false;
                }
                addr(self.dcbaa + slot * 8, 0);
                d.slot.store(0, Relaxed);
                super::removable::disconnect(i);
                crate::warn!("xHCI port {}: disconnected", i + 1);
                crate::bootlog::device(crate::bootlog::DeviceState::Removed, "xHCI device");
            }
        }
        true
    }
}
#[derive(Clone, Copy)]
pub struct Bus {
    pub(super) port: usize,
    generation: usize,
}
impl Bus {
    pub fn connected(&self, slot: u8) -> bool {
        HOST.get().is_some_and(|h| {
            !h.failed.load(Relaxed)
                && rd(h.reg(if self.port < PORTS {
                    self.port
                } else {
                    h.hub.load(Relaxed).saturating_sub(1)
                })) & 3
                    == 3
                && h.devices[self.port].get().is_some_and(|d| {
                    d.slot.load(Relaxed) == slot as usize
                        && d.generation.load(Relaxed) == self.generation
                })
        })
    }
    pub fn bulk(&self, slot: u8, ep: u8, b: &mut [u8]) -> Option<usize> {
        if !self.connected(slot) || b.len() > 4096 {
            return None;
        }
        let h = HOST.get()?;
        let d = h.devices[self.port].get()?;
        let input = ep & 128 != 0;
        if !input {
            // SAFETY: private bounce page, synchronous transfer, bounded length.
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), d.buf as *mut u8, b.len()) }
        }
        let ring = if input { &d.input } else { &d.out };
        let p = ring.put(d.buf, b.len() as u32, (1 << 10) | IOC | 4);
        let (_, left) = h.submit(p, slot as usize, dci(ep) as u32)?;
        let n = b.len().checked_sub(left)?;
        if input {
            // SAFETY: completed inbound TD and checked residual length.
            unsafe { core::ptr::copy_nonoverlapping(d.buf as *const u8, b.as_mut_ptr(), n) }
        }
        Some(n)
    }
}
pub fn keyboard() -> bool {
    HOST.get().is_some_and(|h| {
        h.devices
            .iter()
            .filter_map(Once::get)
            .any(|d| d.hid.load(Relaxed) >> 24 == 1 || d.companion.load(Relaxed)>>24==1)
    })
}
// IRQ only marks changed ports. Reconfiguration may sleep and runs on kernel entry.
pub fn changes() {
    let Some(h) = HOST.get() else { return };
    let bits = h.changes.swap(0, Acquire);
    if h.failed.load(Relaxed) {
        return;
    }
    let pending = h.notifications.swap(0, Acquire);
    if let Some(root) = h.hub.load(Relaxed).checked_sub(1)
        && pending != 0
        && bits & (1 << root) == 0
    {
        for n in 1..=h.downstream.load(Relaxed) {
            if pending & (1 << n) != 0 {
                h.child(root, n as u8, false);
            }
        }
        if let Some(d) = h.devices[root].get() {
            h.arm(d)
        }
    }
    if bits == 0 {
        return;
    }
    for i in 0..h.ports {
        if bits & (1 << i) != 0 && h.detach(i) {
            if rd(h.reg(i)) & 1 != 0 {
                delay(10)
            }
            if h.attach(i).is_none() {
                crate::warn!("xHCI port {}: no supported interface", i + 1);
                h.detach(i);
            }
        }
    }
}
pub fn init() {
    let Some(r) = PCI.get() else { return };
    // Mask legacy interrupts during firmware handoff and reset.
    r.f.write(4, 2, r.f.read_width(4, 2) | 0x406);
    let cap = rd(BASE) & 255;
    let op = BASE + cap as usize;
    let hcs = rd(BASE + 4);
    let hcc = rd(BASE + 16);
    let slots = (hcs & 255).min(64) as usize;
    let ports = ((hcs >> 24) as usize).min(PORTS);
    let db = (rd(BASE + 20) & !3) as usize;
    let rt = (rd(BASE + 24) & !31) as usize;
    if cap < 32
        || cap % 4 != 0
        || db < 32
        || rt < 32
        || db + 4 * slots >= SIZE
        || rt + 64 > SIZE
        || slots == 0
        || ports == 0
    {
        return;
    }
    let mut off = (hcc >> 16) as usize * 4;
    while off >= 32 && off + 8 <= SIZE {
        let v = rd(BASE + off);
        if v & 255 == 1 {
            wr(BASE + off, v | (1 << 24));
            if !wait(100, || rd(BASE + off) & (1 << 16) == 0) {
                return;
            }
            wr(BASE + off + 4, 0);
            break;
        }
        let step = ((v >> 8) & 255) as usize * 4;
        if step == 0 {
            break;
        }
        off += step;
    }
    wr(op, 0);
    if !wait(100, || rd(op + 4) & 1 != 0) {
        return;
    }
    wr(op, 2);
    if !wait(100, || rd(op) & 2 == 0 && rd(op + 4) & 2048 == 0) || rd(op + 8) & 1 == 0 {
        return;
    }
    let dcbaa = page();
    let hcs2 = rd(BASE + 8);
    let count = (((hcs2 >> 21) & 31) << 5) | (hcs2 >> 27);
    if count > 512 {
        return;
    }
    if count != 0 {
        let list = page();
        addr(dcbaa, list);
        for i in 0..count as usize {
            addr(list + 8 * i, page())
        }
    }
    let ir = BASE + rt + 32;
    let host = Host {
        op,
        db: BASE + db,
        ir,
        ports,
        slots,
        cs: if hcc & 4 != 0 { 64 } else { 32 },
        dcbaa,
        ic: page(),
        command: Ring::new(),
        events: page(),
        head: AtomicUsize::new(0),
        hub: AtomicUsize::new(0),
        downstream: AtomicUsize::new(0),
        notifications: AtomicUsize::new(0),
        devices: core::array::from_fn(|_| Once::new()),
        pending: AtomicUsize::new(0),
        result: AtomicU64::new(0),
        changes: AtomicUsize::new(0),
        failed: AtomicBool::new(true),
    };
    let Ok(h) = HOST.set(host) else { return };
    let erst = page();
    addr(erst, h.events);
    wr(erst + 8, 256);
    wr(op + 56, slots as u32);
    addr(op + 48, dcbaa);
    addr(op + 24, h.command.base | 1);
    wr(ir + 8, 1);
    addr(ir + 24, h.events);
    addr(ir + 16, erst);
    wr(ir + 4, 0);
    if crate::platform::safe() || msix(r.f).is_none() {
        if !r.has_intx() {
            crate::warn!("xHCI: no usable interrupt route");
            return;
        }
        r.enable();
    }
    wr(ir, 3);
    wr(op, 5);
    if !wait(100, || rd(op + 4) & 1 == 0) {
        return;
    }
    h.failed.store(false, Relaxed);
    if MSI.load(Acquire) {
        crate::warn!("xHCI running: {ports} ports MSI-X");
    } else {
        crate::warn!("xHCI running: {ports} ports IRQ {}", r.irq);
    }
    for i in 0..ports {
        let reg = h.reg(i);
        let v = rd(reg);
        wr(reg, (v & CHANGES) | 512);
        h.changes.fetch_and(!(1 << i), Relaxed);
        if v & 1 != 0 && h.attach(i).is_none() {
            crate::warn!("xHCI port {}: unsupported", i + 1);
            h.detach(i);
        }
    }
    if DELIVERED.load(Acquire) {
        crate::warn!("xHCI MSI-X vector 48 delivered");
    }
}
pub fn inputs() -> impl Iterator<Item = yarixos_abi::hardware::Node> {
    use yarixos_abi::{hardware as hw, input};
    HOST.get()
        .into_iter()
        .flat_map(|h| h.devices.iter().enumerate())
        .flat_map(|(i,d)|[(i,d,false),(i,d,true)])
        .filter_map(|(i, d, other)| {
            let d=d.get()?;
            let info=if other{&d.companion}else{&d.hid};
            let (kind, name) = match info.load(Acquire) >> 24 {
                1 => (input::KIND_KEYBOARD, "USB keyboard"),
                2 => (input::KIND_MOUSE, "USB mouse"),
                3 => (input::KIND_TABLET, "USB tablet"),
                _ => return None,
            };
            let id = (if other {0x200} else {0x100}) + i as u32;
            let mut dev = hw::Device {
                category: hw::INPUT,
                first: id,
                ids: d.ids.load(Relaxed) as u32,
                second: kind as u32,
                ..hw::Device::EMPTY
            };
            dev.name[..name.len()].copy_from_slice(name.as_bytes());
            let mut node = hw::Node::new(dev, id, hw::BUS_USB, hw::BOUND, "xHCI");
            node.parent = ((hw::PCI as u64) << 32) | PCI.get()?.f.bdf() as u64;
            Some(node)
        })
}

// The boot CPU uses xAPIC MMIO. Leave x2APIC and non-BAR0 tables on INTx.
const LAPIC: usize = BASE + SIZE;
static MSI: AtomicBool = AtomicBool::new(false);
static DELIVERED: AtomicBool = AtomicBool::new(false);
fn apic_base() -> Option<usize> {
    if core::arch::x86_64::__cpuid(1).edx & 512 == 0 {
        return None;
    }
    let (lo, hi): (u32, u32);
    // SAFETY: ring zero with CPUID APIC support, read IA32_APIC_BASE only.
    unsafe {
        core::arch::asm!("rdmsr",in("ecx") 0x1bu32,out("eax") lo,out("edx") hi,options(nostack))
    };
    (lo & 0xc00 == 0x800).then_some(((hi as usize) << 32) | (lo as usize & !4095))
}
fn msix(f: Function) -> Option<()> {
    apic_base()?;
    if f.read(4) & (1 << 20) == 0 {
        return None;
    }
    let mut p = f.read(0x34) as u8;
    for _ in 0..48 {
        if !(64..=244).contains(&p) || p & 3 != 0 {
            return None;
        }
        let cap = f.read(p);
        if cap & 255 == 17 {
            let table = f.read(p + 4) as usize;
            if table & 7 != 0 || !(0x1000..=SIZE - 16).contains(&table) {
                return None;
            }
            let dest = rd(LAPIC + 32) >> 24;
            if dest == 255 {
                return None;
            }
            wr(LAPIC + 0xf0, rd(LAPIC + 0xf0) | 0x1ff);
            let ctl = cap >> 16;
            f.write(p + 2, 2, ctl | 0xc000);
            let t = BASE + table;
            wr(t + 12, 1);
            wr(t, 0xfee00000 | (dest << 12));
            wr(t + 4, 0);
            wr(t + 8, 48);
            wr(t + 12, 0);
            let _ = rd(t + 12);
            MSI.store(true, Release);
            f.write(p + 2, 2, (ctl | 0x8000) & !0x4000);
            return Some(());
        }
        p = (cap >> 8) as u8;
    }
    None
}
#[unsafe(no_mangle)]
extern "sysv64" fn xhci_interrupt() {
    if MSI.load(Acquire) {
        DELIVERED.store(true, Release);
        if let Some(h) = HOST.get() {
            h.service()
        }
        wr(LAPIC + 0xb0, 0)
    }
}

// Full-speed UAC1: 48 stereo frames per 1 ms interval. Sixteen packets
// in flight, each on a separate 256-byte slot in the port's DMA page.
static SPEAKER: AtomicUsize = AtomicUsize::new(0);
static ISO_EP: AtomicUsize = AtomicUsize::new(0);
static QUEUED: AtomicUsize = AtomicUsize::new(0);
static OFFSET: AtomicUsize = AtomicUsize::new(0);
static LENGTH: AtomicUsize = AtomicUsize::new(0);
fn speaker() -> Option<&'static Port> {
    HOST.get()?
        .devices
        .get(SPEAKER.load(Acquire).checked_sub(1)?)?
        .get()
}
pub fn audio_ready() -> bool {
    speaker().is_some()
}
fn queue_packet(d: &Port) -> bool {
    let offset = OFFSET.load(Relaxed);
    let bytes = LENGTH.load(Relaxed);
    if offset >= bytes {
        return false;
    }
    let buf = d.buf + 256 * ((offset / 192) % 16);
    super::audio::packet(buf, offset, (bytes - offset).min(192));
    d.out.put(buf, 192, (5 << 10) | (1 << 31) | IOC);
    OFFSET.store(offset + 192, Relaxed);
    QUEUED.fetch_add(1, Relaxed);
    true
}
pub fn play(bytes: usize) {
    let Some(d) = speaker() else { return };
    OFFSET.store(0, Relaxed);
    LENGTH.store(bytes, Relaxed);
    for _ in 0..16 {
        if !queue_packet(d) {
            break;
        }
    }
    HOST.get()
        .unwrap()
        .bell(d.slot.load(Relaxed), ISO_EP.load(Relaxed) as u32)
}
pub fn cancel_audio() {
    if QUEUED.swap(0, Relaxed) != 0 {
        // Do not reuse DMA slots after an interrupted stream until re-enumeration.
        SPEAKER.store(0, Relaxed);
    }
}
