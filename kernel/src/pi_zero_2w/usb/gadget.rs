//! DWC2 full-speed peripheral. Single worker owns PIO FIFOs and endpoint state.
use super::*;
use crate::sync::SpinLock;
use alloc::{collections::VecDeque, vec::Vec};
use yarix_brcm::acm::{Action, Control};
static IO: Once<MmioRegion> = Once::new();
static READY: Event = Event::new();
static ROOM: Event = Event::new();
static TX: SpinLock<VecDeque<u8>> = SpinLock::new(VecDeque::new());
const MASK: u32 = (1 << 12) | (1 << 13) | (1 << 4) | (1 << 18) | (1 << 19) | (1 << 29);
const ENABLE: u32 = 1 << 31 | 1 << 26;
const ACTIVE: u32 = 1 << 15;
const EPIN: usize = 0x900;
const EPOUT: usize = 0xb00;
pub(super) fn interrupt() {
    if let Some(io) = IO.get()
        && io.read32(0x14) & io.read32(0x18) & MASK != 0
    {
        io.write32(0x18, 0);
        READY.set()
    }
}
pub(crate) fn write(buf: &[u8]) -> usize {
    let mut done = 0;
    while done < buf.len() {
        {
            let mut q = TX.lock();
            let n = (8192 - q.len()).min(buf.len() - done);
            q.extend(&buf[done..done + n]);
            done += n;
            ROOM.reset();
        }
        READY.set();
        if done < buf.len() && !ROOM.wait_timeout(Duration::from_secs(2)) {
            break;
        }
    }
    done
}
fn arm(io: MmioRegion, ep: usize) {
    let reg = EPOUT + ep * 32;
    io.write32(reg + 16, (1 << 19) | 64 | if ep == 0 { 3 << 29 } else { 0 });
    io.write32(
        reg,
        ENABLE | ACTIVE | if ep == 0 { 0 } else { 64 | 2 << 18 },
    );
}
fn send(io: MmioRegion, ep: usize, data: &[u8]) {
    let reg = EPIN + ep * 32;
    io.write32(reg + 16, 1 << 19 | data.len() as u32);
    io.write32(
        reg,
        ENABLE | ACTIVE | if ep == 0 { 0 } else { 64 | 2 << 18 | 2 << 22 },
    );
    for c in data.chunks(4) {
        let mut word = [0; 4];
        word[..c.len()].copy_from_slice(c);
        io.write32(0x1000 + ep * 0x1000, u32::from_le_bytes(word))
    }
}
struct Device {
    ctrl: Control,
    open: bool,
    busy: bool,
    line: bool,
    tail: Vec<u8>,
    frame: Vec<u8>,
    offset: usize,
    command: Vec<u8>,
    mouse: u8,
    keyboard: u8,
    buttons: [u8; 8],
    keys: [u8; 8],
}
fn input_device(kind: DeviceKind) -> u8 {
    input::register_device(InputDeviceInfo {
        id: 0,
        kind,
        name: "USB remote".into(),
        keys: if kind == DeviceKind::Mouse { 3 } else { 104 },
        abs: [None, None],
        ids: (3, 0, 0, 0),
    })
}
impl Device {
    fn close(&mut self) {
        self.open = false;
        self.command.clear();
        self.frame.clear();
        self.offset = 0;
        publish(DeviceKind::Mouse, self.mouse, &mut self.buttons, &[0; 3]);
        publish(DeviceKind::Keyboard, self.keyboard, &mut self.keys, &[0; 8]);
    }
    fn setup(&mut self, io: MmioRegion, s: [u8; 8]) {
        self.tail.clear();
        self.line = false;
        match self.ctrl.request(s) {
            Action::Reply(bytes) => {
                let n = bytes.len().min(64);
                self.tail.extend_from_slice(&bytes[n..]);
                send(io, 0, &bytes[..n]);
                return;
            }
            Action::Address(a) => {
                io.write32(0x800, (io.read32(0x800) & !(127 << 4)) | ((a as u32) << 4))
            }
            Action::Configure(on) => {
                self.close();
                self.ctrl.configured = on;
                if on {
                    io.write32(EPIN + 32, ACTIVE | 1 << 28 | 3 << 18 | 1 << 22 | 8);
                    io.write32(EPIN + 64, ACTIVE | 1 << 28 | 2 << 18 | 2 << 22 | 64);
                    io.write32(EPOUT + 64, ACTIVE | 1 << 28 | 2 << 18 | 64);
                    arm(io, 2);
                }
            }
            Action::Line => {
                self.line = true;
                return;
            }
            Action::Open(on) => {
                if !on {
                    self.close()
                } else {
                    self.open = true
                }
            }
            Action::Stall => {
                io.write32(EPIN, ACTIVE | 1 << 21);
                return;
            }
        }
        send(io, 0, &[])
    }
    fn input(&mut self, data: &[u8]) {
        if !self.open {
            return;
        }
        for &b in data {
            if self.command.is_empty() && b != 255 {
                crate::fs::console::usb_input(&[b]);
                continue;
            }
            self.command.push(b);
            if self.command.len() < 2 {
                continue;
            }
            let c = &self.command;
            match c[1] {
                1 => {
                    if self.frame.is_empty() {
                        self.frame = snapshot();
                        self.offset = 0
                    }
                }
                2 if c.len() < 5 => continue,
                2 => {
                    publish(DeviceKind::Mouse, self.mouse, &mut self.buttons, &c[2..]);
                }
                3 if c.len() < 10 => continue,
                3 => {
                    publish(DeviceKind::Keyboard, self.keyboard, &mut self.keys, &c[2..]);
                }
                255 => crate::fs::console::usb_input(&[255]),
                _ => (),
            }
            self.command.clear()
        }
    }
    fn pump(&mut self, io: MmioRegion) {
        if !self.open || self.busy {
            return;
        }
        let mut packet = [0; 64];
        let n = if !self.frame.is_empty() {
            let n = (self.frame.len() - self.offset).min(64);
            packet[..n].copy_from_slice(&self.frame[self.offset..self.offset + n]);
            self.offset += n;
            if self.offset == self.frame.len() {
                self.frame.clear();
                self.offset = 0
            }
            n
        } else {
            let mut q = TX.lock();
            let n = q.len().min(63);
            for (dst, src) in packet.iter_mut().zip(q.drain(..n)) {
                *dst = src
            }
            if n != 0 {
                ROOM.set()
            }
            n
        };
        if n != 0 {
            self.busy = true;
            send(io, 2, &packet[..n])
        }
    }
    fn service(&mut self, io: MmioRegion, status: u32) {
        if status & (1 << 12 | 1 << 29) != 0 {
            self.close();
            self.busy = false;
            self.ctrl = Control::new();
            self.line = false;
            self.tail.clear();
            io.write32(0x800, 1);
            io.write32(0x810, 1);
            io.write32(0x814, 9);
            io.write32(0x81c, 0x50005);
            io.write32(EPIN, ACTIVE);
            arm(io, 0);
            return;
        }
        if status & 1 << 13 != 0 {
            io.write32(0x804, 1 << 8);
            arm(io, 0)
        }
        if status & 16 != 0 {
            let r = io.read32(0x20);
            let n = ((r >> 4) & 2047) as usize;
            let mut buf = [0; 64];
            for i in 0..n.div_ceil(4) {
                let word = io.read32(0x1000).to_le_bytes();
                if i < 16 {
                    buf[i * 4..i * 4 + 4].copy_from_slice(&word)
                }
            }
            match (r & 15, (r >> 17) & 15, n) {
                (0, 6, 8) => self.setup(io, buf[..8].try_into().unwrap()),
                (0, 2, 7) if self.line => {
                    self.ctrl.line.copy_from_slice(&buf[..7]);
                    self.line = false;
                    send(io, 0, &[])
                }
                (2, 2, 0..=64) if self.ctrl.configured => self.input(&buf[..n]),
                _ => (),
            }
        }
        let active = io.read32(0x818);
        for ep in [0, 2] {
            if active & (1 << (16 + ep)) != 0 {
                let reg = EPOUT + 32 * ep + 8;
                let bits = io.read32(reg);
                io.write32(reg, bits);
                if bits & 9 != 0 && (ep == 0 || self.ctrl.configured) {
                    arm(io, ep)
                }
            }
            if active & (1 << ep) != 0 {
                let reg = EPIN + 32 * ep + 8;
                let bits = io.read32(reg);
                io.write32(reg, bits);
                if bits & 1 != 0 {
                    if ep == 2 {
                        self.busy = false
                    } else if !self.tail.is_empty() {
                        send(io, 0, &self.tail);
                        self.tail.clear()
                    }
                }
            }
        }
        self.pump(io)
    }
}
fn snapshot() -> Vec<u8> {
    let Some(d) = crate::drivers::display::get() else {
        return Vec::new();
    };
    let fb = d.framebuffer();
    let m = fb.mode();
    let mut v = Vec::with_capacity(76808);
    v.extend_from_slice(b"YRXUSB01");
    for y in 0..240usize {
        for x in 0..320usize {
            let idx = (y * m.height as usize / 240) * (m.stride as usize / 4)
                + x * m.width as usize / 320;
            // SAFETY: the retained framebuffer covers the complete mode and pitch.
            // Volatile reads sample shared scanout without constructing aliased references.
            let c = unsafe { fb.as_ptr().add(idx).read_volatile() };
            v.push(((c >> 16) & 224 | (c >> 11) & 28 | (c >> 6) & 3) as u8)
        }
    }
    v
}
pub(super) fn run() -> Result<()> {
    let soc = crate::dtb::get().find_path("/soc").ok_or("no SoC")?;
    let io = ["brcm,bcm2835-usb", "snps,dwc2"]
        .into_iter()
        .find_map(|id| super::super::registers(soc, id, 0x4000, Some((1, 9))))
        .ok_or("no gadget controller")?;
    let irq = super::super::arm_irq(soc).ok_or("missing IRQ")?;
    io.write32(0x18, 0);
    io.write32(8, 0);
    io.write32(
        12,
        (io.read32(12) & !(1 << 29 | 15 << 10)) | 1 << 30 | 9 << 10,
    );
    delay(60);
    if io.read32(0x14) & 1 != 0 {
        return Err("controller stayed in host mode");
    }
    io.write32(0x804, 2);
    if io.read32(0x4c) >> 16 < 256 || io.read32(0x50) & (1 << 25) == 0 {
        return Err("dedicated FIFOs required");
    }
    io.write32(0x24, 128);
    io.write32(0x28, 64 << 16 | 128);
    io.write32(0x104, 16 << 16 | 192);
    io.write32(0x108, 48 << 16 | 208);
    io.write32(0x800, 1);
    let mut d = Device {
        ctrl: Control::new(),
        open: false,
        busy: false,
        line: false,
        tail: Vec::new(),
        frame: Vec::new(),
        offset: 0,
        command: Vec::new(),
        mouse: input_device(DeviceKind::Mouse),
        keyboard: input_device(DeviceKind::Keyboard),
        buttons: [0; 8],
        keys: [0; 8],
    };
    IO.set(io).map_err(|_| "duplicate gadget")?;
    io.write32(0x14, u32::MAX);
    irq.write32(0x10, 1 << 9);
    io.write32(8, 1);
    io.write32(0x18, MASK);
    io.write32(0x804, 0);
    crate::info!("USB: ACM gadget waiting for host");
    loop {
        READY.wait();
        READY.reset();
        io.write32(0x18, 0);
        let status = io.read32(0x14) & MASK;
        io.write32(0x14, status & !(16 | 1 << 18 | 1 << 19));
        d.service(io, status);
        io.write32(0x18, MASK);
    }
}
