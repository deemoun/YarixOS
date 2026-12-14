//! One PCI INTx NIC. Only the boot CPU's trap/idle paths own the stack.
//! IRQ handlers acknowledge causes and schedule deferred receive/transmit work.
use super::{
    memory,
    once::Once,
    pci::Function,
    pcio::{Resource, delay},
};
use core::{
    cell::RefCell,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::*, fence},
};
use yarixos_abi::{NetConfig, NetInfoV2, SockAddr, err, net as nabi};
use yarixos_net::{Config, Ipv4Addr, Link, MacAddr, Stack, rng::Seed};
const BASE: usize = 0xffff_c500_0000_0000;
const N: usize = 32;
#[derive(Clone, Copy, PartialEq)]
enum Model {
    Intel,
    Express,
    Fast,
    Gigabit,
}
impl Model {
    fn intel(self) -> bool {
        matches!(self, Self::Intel | Self::Express)
    }
    fn name(self) -> &'static str {
        match self {
            Self::Intel => "e1000",
            Self::Express => "e1000e",
            Self::Fast => "rtl8139",
            Self::Gigabit => "rtl8169",
        }
    }
}
static PCI: Once<(Resource, Model)> = Once::new();
static DIRTY: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU64 = AtomicU64::new(u64::MAX);
static GEN: AtomicU64 = AtomicU64::new(1);
struct State(RefCell<(Stack, Nic)>);
// SAFETY: native x86 runs one CPU. Only serialized trap paths borrow this
// state. Nested IRQs touch the separate atomic flags and cause registers.
unsafe impl Sync for State {}
static DRIVER: Once<State> = Once::new();
pub fn probe(f: Function, id: u32) {
    let model = match id {
        0x100e8086 | 0x100f8086 | 0x10088086 => Model::Intel,
        0x10d38086 => Model::Express,
        0x813910ec => Model::Fast,
        0x816910ec => Model::Gigabit,
        _ => return,
    };
    if let Some(r) = Resource::at(f, if model.intel() { 16 } else { 20 }).filter(|r| r.has_intx()) {
        let _ = PCI.set((r, model));
    }
}
pub fn map(root: &memory::Root) {
    if let Some((r, m)) = PCI.get() {
        r.map(root, BASE, if m.intel() { 0x20000 } else { 4096 })
    }
}
pub fn binding(id: u32) -> Option<&'static str> {
    let (r, m) = PCI.get()?;
    (DRIVER.is_ready() && r.f.bdf() == id).then(|| m.name())
}
macro_rules! io {
    ($r:ident,$w:ident,$ty:ty) => {
        fn $r(o: usize) -> $ty {
            // SAFETY: register offsets are aligned and inside the mapped PCI BAR.
            unsafe { ((BASE + o) as *const $ty).read_volatile() }
        }
        fn $w(o: usize, v: $ty) {
            // SAFETY: register access is serialized on the native boot CPU.
            unsafe { ((BASE + o) as *mut $ty).write_volatile(v) }
        }
    };
}
io!(r8, w8, u8);
io!(r16, w16, u16);
io!(rd, wr, u32);
fn load(p: usize) -> u32 {
    // SAFETY: aligned word inside a pinned descriptor or receive ring.
    unsafe { (p as *const u32).read_volatile() }
}
fn store(p: usize, v: u32) {
    // SAFETY: descriptor belongs to the driver until ownership is released.
    unsafe { (p as *mut u32).write_volatile(v) }
}
fn base(o: usize, p: usize) {
    wr(o, p as u32);
    wr(o + 4, (p >> 32) as u32)
}
fn end(i: usize) -> u32 {
    if i == N - 1 { 1 << 30 } else { 0 }
}
struct Nic {
    model: Model,
    rx: usize,
    tx: usize,
    rb: usize,
    tb: usize,
    head: usize,
    tail: usize,
    admin: bool,
    used: usize,
}
impl Nic {
    fn link(&self) -> bool {
        self.admin
            && match self.model {
                Model::Fast => r8(0x58) & 4 == 0,
                Model::Gigabit => r8(0x6c) & 2 != 0,
                _ => rd(8) & 2 != 0,
            }
    }
    fn setup(&self) {
        let intel = self.model.intel();
        if self.model == Model::Fast {
            wr(0x30, self.rb as u32);
            w16(0x38, 0xfff0);
            w8(0x37, 12);
            wr(0x44, 0x78a);
            wr(0x40, 0x3000700);
            return;
        }
        for i in 0..N {
            for (ring, buf) in [(self.rx, self.rb), (self.tx, self.tb)] {
                let p = ring + i * 16;
                let a = buf + i * 2048;
                let offset = if intel { 0 } else { 8 };
                store(p + offset, a as u32);
                store(p + offset + 4, (a >> 32) as u32);
                if !intel {
                    store(p, end(i) | if ring == self.rx { 0x80000800 } else { 0 });
                }
            }
        }
        fence(Release);
        if intel {
            wr(0, rd(0) | 64);
            base(0x2800, self.rx);
            wr(0x2808, (16 * N) as u32);
            wr(0x2810, 0);
            base(0x3800, self.tx);
            wr(0x3808, (16 * N) as u32);
            wr(0x3810, 0);
            wr(0x3818, 0);
            wr(0x410, 0x60200a);
            wr(0x400, 0x400fa);
            wr(0x100, 0x4008002);
            wr(0x2818, N as u32 - 1);
        } else {
            w8(0x50, 0xc0);
            w16(0xe0, 0x28);
            base(0x20, self.tx);
            base(0xe4, self.rx);
            w16(0xda, 2048);
            w8(0xec, 0x3f);
            w8(0x37, 12);
            wr(0x40, 0x3000700);
            wr(0x44, 0xe70a);
            w8(0x50, 0);
        }
    }
    fn receive(&mut self, stack: &mut Stack, now: u64) {
        for _ in 0..N {
            let i = self.head;
            let (ptr, n, valid) = if self.model == Model::Fast {
                if r8(0x37) & 1 != 0 {
                    return;
                }
                let header = load(self.rb + i);
                let len = (header >> 16) as usize;
                if !(4..=2048).contains(&len) {
                    w8(0x37, 4);
                    w8(0x37, 12);
                    self.head = 0;
                    return;
                }
                (self.rb + i + 4, len - 4, header & 1 != 0)
            } else if self.model.intel() {
                let status = load(self.rx + i * 16 + 12);
                if status & 1 == 0 {
                    return;
                }
                fence(Acquire);
                (
                    self.rb + i * 2048,
                    (load(self.rx + i * 16 + 8) & 65535) as usize,
                    status & 0xff02 == 2,
                )
            } else {
                let v = load(self.rx + i * 16);
                if v >> 31 != 0 {
                    return;
                }
                (
                    self.rb + i * 2048,
                    ((v & 0x3fff) as usize).saturating_sub(4),
                    v & 0x30080000 == 0x30000000,
                )
            };
            fence(Acquire);
            if valid && (14..=1518).contains(&n) {
                // SAFETY: completed descriptor remains host-owned through ingest. The
                // 8139 ring has additional spill space for a wrapped maximum-size frame.
                stack.ingest(
                    unsafe { core::slice::from_raw_parts(ptr as *const u8, n) },
                    now,
                );
            }
            fence(Release);
            if self.model == Model::Fast {
                self.head = (i + n + 8).next_multiple_of(4) % 8192;
                w16(0x38, (self.head as u16).wrapping_sub(16))
            } else {
                if self.model.intel() {
                    store(self.rx + i * 16 + 12, 0);
                    wr(0x2818, i as u32)
                } else {
                    store(self.rx + i * 16, end(i) | 0x80000800);
                }
                self.head = (i + 1) % N
            }
        }
        DIRTY.store(true, Release);
    }
}
impl Link for Nic {
    fn tx_buffer(&mut self) -> Option<&mut [u8]> {
        let i = self.tail;
        let ready = match self.model {
            Model::Fast => rd(0x10 + i * 4) & 0x2000 != 0,
            Model::Gigabit => load(self.tx + i * 16) >> 31 == 0,
            _ => self.used < N - 1 || load(self.tx + ((i + 1) % N) * 16 + 12) & 1 != 0,
        };
        if !ready {
            return None;
        }
        fence(Acquire);
        // SAFETY: the descriptor is no longer owned by the NIC and &mut self
        // makes this frame exclusive until commit publishes the descriptor.
        Some(unsafe { core::slice::from_raw_parts_mut((self.tb + i * 2048) as *mut u8, 2048) })
    }
    fn commit(&mut self, len: usize) {
        let i = self.tail;
        let p = self.tx + i * 16;
        let len = len as u32;
        self.tail = (i + 1) % if self.model == Model::Fast { 4 } else { N };
        fence(Release);
        match self.model {
            Model::Fast => {
                wr(0x20 + i * 4, (self.tb + 2048 * i) as u32);
                wr(0x10 + i * 4, len)
            }
            Model::Gigabit => {
                store(p, end(i) | 0xb0000000 | len);
                w8(0x38, 64)
            }
            _ => {
                store(p + 12, 0);
                store(p + 8, 0x0b000000 | len);
                fence(Release);
                wr(0x3818, self.tail as u32);
                self.used = (self.used + 1).min(N - 1)
            }
        }
    }
}
pub fn init() {
    let Some(&(r, model)) = PCI.get() else { return };
    let mut seed = Seed {
        isn_key: [0; 16],
        stream: [0; 32],
    };
    if !super::tasks::hw_random(&mut seed.isn_key) || !super::tasks::hw_random(&mut seed.stream) {
        crate::warn!("Ethernet: no entropy");
        return;
    }
    r.enable();
    if model.intel() {
        wr(0xd8, u32::MAX);
        wr(0, rd(0) | (1 << 26));
        delay(3);
        wr(0xd8, u32::MAX);
        let _ = rd(0xc0);
        if rd(0) & (1 << 26) != 0 {
            return;
        }
    } else {
        w16(0x3c, 0);
        w8(0x37, 16);
        delay(2);
        if r8(0x37) & 16 != 0 {
            return;
        }
        w16(0x3e, 65535)
    }
    let mac = MacAddr(core::array::from_fn(|i| {
        // Intel's receive-address registers require aligned dword accesses.
        if model.intel() {
            rd(0x5400 + (i & !3)).to_le_bytes()[i % 4]
        } else {
            r8(i)
        }
    }));
    if mac.0 == [0; 6] || mac.0[0] & 1 != 0 {
        return;
    }
    let nic = Nic {
        model,
        rx: memory::pages(0),
        tx: memory::pages(0),
        rb: memory::pages(4),
        tb: memory::pages(4),
        head: 0,
        tail: 0,
        admin: true,
        used: 0,
    };
    if model == Model::Fast && (nic.rb | nic.tb) >> 32 != 0 {
        return;
    }
    let mut stack = Stack::new(
        Config {
            mac: Some(mac),
            ..Config::default()
        },
        &seed,
        0,
    );
    nic.setup();
    stack.set_link(nic.link(), 0);
    stack.start_dhcp(0);
    let _ = DRIVER.set(State(RefCell::new((stack, nic))));
    if model.intel() {
        wr(0xd0, 0xdd)
    } else {
        w16(0x3c, 0x7f)
    }
    crate::warn!("eth0: {} IRQ {} DHCP", model.name(), r.irq);
    DIRTY.store(true, Release);
}
pub fn irq() {
    if !DRIVER.is_ready() {
        return;
    }
    let Some((_, model)) = PCI.get() else { return };
    let cause = if model.intel() {
        rd(0xc0) & 0xffff
    } else {
        let v = r16(0x3e);
        w16(0x3e, v);
        v as u32
    };
    if cause != 0 {
        DIRTY.store(true, Release)
    }
}
pub fn generation() -> u64 {
    GEN.load(Acquire)
}
pub fn timed() -> bool {
    NEXT.load(Relaxed) != u64::MAX
}
pub fn process(ticks: u64) {
    let now = ticks * 10_000_000;
    if !DIRTY.swap(false, Acquire) && now < NEXT.load(Relaxed) {
        return;
    }
    let Some(d) = DRIVER.get() else { return };
    let mut state = d.0.borrow_mut();
    let (stack, nic) = &mut *state;
    let before = stack.info();
    let up = nic.link();
    if up != before.link_up {
        stack.set_link(up, now)
    }
    nic.receive(stack, now);
    stack.process(nic, now);
    NEXT.store(stack.next_deadline().unwrap_or(u64::MAX), Relaxed);
    let after = stack.info();
    if before.addr != after.addr
        || before.dhcp != after.dhcp
        || before.link_up != after.link_up
        || before.dns != after.dns
        || before.addr6 != after.addr6
    {
        GEN.fetch_add(1, Release);
        if before.addr != after.addr
            && let Some((ip, p)) = after.addr
        {
            crate::warn!("eth0: {ip}/{p}");
        }
    }
}
pub fn loopback_counts() -> (u64, u64) {
    let Some(d) = DRIVER.get() else { return (0,0) };
    let c = d.0.borrow().0.info().counters;
    (c.loopback_packets, c.loopback_bytes)
}

pub fn info(now: u64) -> NetInfoV2 {
    let mut snap = NetInfoV2::default();
    let ni = &mut snap.base;
    let Some(d) = DRIVER.get() else { return snap };
    let i = d.0.borrow().0.info();
    if i.present {
        ni.flags |= nabi::FLAG_PRESENT;
        ni.mac[..6].copy_from_slice(&i.mac.0);
    }
    if i.present && i.link_up {
        ni.flags |= nabi::FLAG_LINK_UP;
    }
    if let Some((a, p)) = i.addr {
        ni.flags |= nabi::FLAG_CONFIGURED;
        ni.addr = SockAddr::v4(a.0, 0);
        ni.prefix = p as u32;
        ni.configured_ns = 0;
    }
    if let Some(g) = i.gateway {
        ni.gateway = SockAddr::v4(g.0, 0);
    }
    for (slot, d) in ni.dns.iter_mut().zip(i.dns) {
        if let Some(d) = d {
            *slot = SockAddr::v4(d.0, 53);
        }
    }
    if let Some(s) = i.dhcp {
        use yarixos_net::dhcp::State as D;
        ni.flags |= nabi::FLAG_DHCP;
        ni.dhcp_state = match s {
            D::Init | D::Selecting => nabi::DHCP_SELECTING,
            D::Requesting => nabi::DHCP_REQUESTING,
            D::Bound => nabi::DHCP_BOUND,
            D::Renewing => nabi::DHCP_RENEWING,
            D::Rebinding => nabi::DHCP_REBINDING,
            D::Stopped => nabi::DHCP_OFF,
        };
        if let Some(l) = i.lease {
            ni.lease_secs = l.lease_secs;
            ni.lease_remaining_ns = l.expires_at.saturating_sub(now);
        }
    }
    ni.mtu = i.mtu as u32;
    let c = i.counters;
    ni.rx_packets = c.rx_frames;
    ni.rx_bytes = c.rx_bytes;
    ni.tx_packets = c.tx_frames;
    ni.tx_bytes = c.tx_bytes;
    ni.rx_dropped = c.rx_dropped + c.rx_errors + c.fragments_dropped;
    ni.tx_dropped = c.tx_dropped;
    ni.sockets = i.sockets as u32;
    ni.tcp_connections = i.tcp_connections as u32;
    ni.buffer_bytes = i.buffer_bytes as u64;
    ni.tcp_retransmits = c.tcp_retransmits;
    ni.generation = generation() as u32;
    if i.preferred6 {
        ni.flags |= nabi::FLAG_IPV6_PREFERRED;
    }
    if let Some(a) = i.addr6 {
        snap.addr6 = SockAddr::v6(a.octets(), 0, 0);
    }
    if let Some(a) = i.dns6 {
        snap.dns6 = SockAddr::v6(a.octets(), 53, u32::from(a.is_unicast_link_local()));
    }
    if let Some(a) = i.router6 {
        snap.router6 = SockAddr::v6(a.octets(), 0, 1);
    }
    snap
}

pub fn configure(c: NetConfig, now: u64) -> Result<(), i64> {
    let d = DRIVER.get().ok_or(err::NET_DOWN)?;
    let mut state = d.0.borrow_mut();
    let (stack, nic) = &mut *state;
    let opt = |a: &SockAddr| match a.family {
        0 => Ok(None),
        nabi::FAMILY_IPV4 => Ok(Some(Ipv4Addr(a.addr[..4].try_into().unwrap()))),
        _ => Err(err::INVALID),
    };
    match c.op {
        nabi::CONFIG_DHCP => stack.start_dhcp(now),
        nabi::CONFIG_STATIC => {
            let mut dns = alloc::vec::Vec::new();
            for s in &c.dns {
                if let Some(a) = opt(s)? {
                    dns.push(a)
                }
            }
            stack
                .configure_static(
                    opt(&c.addr)?.map(|a| (a, c.prefix.min(255) as u8)),
                    opt(&c.gateway)?,
                    &dns,
                )
                .map_err(|_| err::INVALID)?;
        }
        nabi::CONFIG_LINK_UP | nabi::CONFIG_LINK_DOWN => {
            nic.admin = c.op == nabi::CONFIG_LINK_UP;
            stack.set_link(nic.link(), now);
        }
        _ => return Err(err::INVALID),
    }
    GEN.fetch_add(1, Release);
    DIRTY.store(true, Release);
    Ok(())
}

pub fn stack<T>(f: impl FnOnce(&mut Stack) -> T) -> Result<T, i64> {
    let d = DRIVER.get().ok_or(err::NET_DOWN)?;
    DIRTY.store(true, Release);
    Ok(f(&mut d.0.borrow_mut().0))
}
pub fn readiness(id: yarixos_net::SocketId) -> yarixos_net::Readiness {
    DRIVER
        .get()
        .map(|d| d.0.borrow().0.readiness(id))
        .unwrap_or_default()
}
