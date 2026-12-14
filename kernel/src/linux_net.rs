//! Shared Linux AF_INET encoding. The native ABI uses host-order ports.
use yarixos_abi::SockAddr;

pub fn kind(flags: u64, protocol: u64) -> Option<u64> {
    if flags & !(0x80000 | 2048 | 15) != 0 {
        return None;
    }
    match (flags & 15, protocol) {
        (1, 0 | 6) => Some(1),
        (2, 0 | 17) => Some(2),
        _ => None,
    }
}

pub fn decode(raw: [u8; 16]) -> Option<SockAddr> {
    (raw[..2] == 2u16.to_ne_bytes()).then(|| {
        SockAddr::v4(
            [raw[4], raw[5], raw[6], raw[7]],
            u16::from_be_bytes([raw[2], raw[3]]),
        )
    })
}

pub fn encode(addr: SockAddr) -> [u8; 16] {
    let mut out = [0; 16];
    out[..2].copy_from_slice(&2u16.to_ne_bytes());
    out[2..4].copy_from_slice(&addr.port.to_be_bytes());
    out[4..8].copy_from_slice(&addr.addr[..4]);
    out
}

// Give libc an immutable resolver snapshot. Single-request keeps A and AAAA
// on the connected UDP path instead of requiring batched message syscalls.
pub fn snapshot(path: &str) -> Option<crate::linux_timezone::SnapshotFile> {
    use crate::linux_timezone::SnapshotFile;
    use alloc::string::String;
    use core::fmt::Write;
    if let Some(text) = sysfs(path) {
        return Some(SnapshotFile::new(text.into_bytes(), 1));
    }
    #[cfg(target_arch = "x86_64")]
    if path == "/proc/meminfo" {
        let total = crate::bootinfo::get()
            .ram
            .as_slice()
            .iter()
            .map(|(lo, hi)| (hi - lo) as u64)
            .sum::<u64>()
            / 1024;
        let free = crate::memory::memory_info().free_ram / 1024;
        let text = alloc::format!(
            "MemTotal: {total} kB\nMemFree: {free} kB\nMemAvailable: {free} kB\nBuffers: 0 kB\nCached: 0 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n"
        );
        return Some(SnapshotFile::new(text.into_bytes(), 1));
    }
    // Avoid external DNS queries for the guest's own host name.
    if path == "/etc/hosts" {
        return Some(SnapshotFile::new(
            b"127.0.0.1 localhost yarix\n".to_vec(),
            1,
        ));
    }
    if path != "/etc/resolv.conf" {
        return SnapshotFile::open(path);
    }
    #[cfg(target_arch = "aarch64")]
    let info = crate::syscall::net::info();
    #[cfg(target_arch = "x86_64")]
    let info = crate::ethernet::info(crate::tasks::uptime_ms() * 1_000_000).base;
    let mut text = String::new();
    for dns in info.dns.iter().filter(|s| s.family == 4) {
        let ip = &dns.addr;
        let _ = writeln!(text, "nameserver {}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]);
    }
    text.push_str("options single-request timeout:3 attempts:2\n");
    let stamp = text
        .bytes()
        .fold(0u32, |v, b| v.wrapping_mul(31).wrapping_add(b as u32));
    Some(SnapshotFile::new(text.into_bytes(), stamp as u64))
}

// Match YarixOS's IPv6 scope IDs. Interface 1 is the external NIC.
const ETH: u32 = 1;
const LO: u32 = 2;

#[cfg(target_arch = "x86_64")]
use crate::ethernet::loopback_counts;
#[cfg(target_arch = "aarch64")]
use crate::syscall::net::loopback_counts;

fn interface() -> yarixos_abi::NetInfoV2 {
    #[cfg(target_arch = "aarch64")]
    {
        crate::syscall::net::info_v2()
    }
    #[cfg(target_arch = "x86_64")]
    {
        crate::ethernet::info(crate::tasks::uptime_ms() * 1_000_000)
    }
}

fn present(info: &yarixos_abi::NetInfo) -> bool {
    info.flags & yarixos_abi::net::FLAG_PRESENT != 0
}

pub fn index(name: &[u8]) -> Option<u32> {
    match name.split(|b| *b == 0).next()? {
        b"lo" => Some(LO),
        b"eth0" if present(&interface().base) => Some(ETH),
        _ => None,
    }
}

fn sysfs(path: &str) -> Option<alloc::string::String> {
    let (name, field) = path.strip_prefix("/sys/class/net/")?.split_once('/')?;
    let info = interface().base;
    let lo = match name {
        "lo" => true,
        "eth0" if present(&info) => false,
        _ => return None,
    };
    if field == "operstate" {
        let up = lo || info.flags & yarixos_abi::net::FLAG_LINK_UP != 0;
        return Some(if up { "up\n" } else { "down\n" }.into());
    }
    let n = match field {
        "type" => {
            if lo {
                772
            } else {
                1
            }
        }
        "ifindex" => u64::from(if lo { LO } else { ETH }),
        "statistics/rx_bytes" | "statistics/tx_bytes" if lo => loopback_counts().1,
        "statistics/rx_packets" | "statistics/tx_packets" if lo => loopback_counts().0,
        "mtu" => {
            if lo {
                16384
            } else {
                info.mtu as u64
            }
        }
        "statistics/rx_bytes" if !lo => info.rx_bytes,
        "statistics/tx_bytes" if !lo => info.tx_bytes,
        "statistics/rx_packets" if !lo => info.rx_packets,
        "statistics/tx_packets" if !lo => info.tx_packets,
        _ => return None,
    };
    Some(alloc::format!("{n}\n"))
}

// Read-only NETLINK_ROUTE dumps. Store just the query between sendto and
// recvfrom so guests cannot queue unbounded datagrams in the kernel.
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
#[derive(Default)]
pub struct Route(AtomicU64);

fn attr(buf: &mut Vec<u8>, kind: u16, value: &[u8]) {
    buf.extend_from_slice(&((value.len() + 4) as u16).to_ne_bytes());
    buf.extend_from_slice(&kind.to_ne_bytes());
    buf.extend_from_slice(value);
    buf.resize(buf.len().next_multiple_of(4), 0);
}

fn dump(kind: u16, seq: u32) -> Vec<u8> {
    let snapshot = interface();
    let info = snapshot.base;
    let mut out = Vec::with_capacity(256);
    let up = info.flags & yarixos_abi::net::FLAG_LINK_UP != 0;
    let configured = info.flags & yarixos_abi::net::FLAG_CONFIGURED != 0;
    let mut message = |typ: u16, data: &[u8]| {
        out.extend_from_slice(&((16 + data.len()) as u32).to_ne_bytes());
        out.extend_from_slice(&typ.to_ne_bytes());
        out.extend_from_slice(&2u16.to_ne_bytes()); // NLM_F_MULTI
        out.extend_from_slice(&seq.to_ne_bytes());
        out.extend_from_slice(&0u32.to_ne_bytes());
        out.extend_from_slice(data);
    };
    for id in 1u32..=2 {
        let lo = id == LO;
        if !lo && !present(&info) {
            continue;
        }
        let mut body = Vec::with_capacity(80);
        if kind == 22 {
            let mut addr6 = |ip: [u8; 16], prefix, scope| {
                body.extend_from_slice(&[10, prefix, 128, scope]);
                body.extend_from_slice(&id.to_ne_bytes());
                attr(&mut body, 1, &ip);
                message(20, &body);
                body.clear();
            };
            if lo {
                addr6(core::net::Ipv6Addr::LOCALHOST.octets(), 128, 254);
            } else {
                addr6(yarixos_abi::net::link_local(info.mac[..6].try_into().unwrap()), 64, 253);
                if snapshot.addr6.family == 6 {
                    addr6(snapshot.addr6.addr, 64, 0);
                }
            }
        }
        match kind {
            18 => {
                // RTM_GETLINK
                body.extend_from_slice(&[0, 0]);
                body.extend_from_slice(&if lo { 772u16 } else { 1 }.to_ne_bytes());
                body.extend_from_slice(&id.to_ne_bytes());
                let flags: u32 = if lo {
                    0x10049
                } else if up {
                    0x11043
                } else {
                    0x1002
                };
                body.extend_from_slice(&flags.to_ne_bytes());
                body.extend_from_slice(&0u32.to_ne_bytes());
                attr(&mut body, 3, if lo { b"lo\0" } else { b"eth0\0" });
                attr(&mut body, 1, if lo { &[0; 6] } else { &info.mac[..6] });
                attr(
                    &mut body,
                    4,
                    &if lo { 16384 } else { info.mtu }.to_ne_bytes(),
                );
                attr(&mut body, 16, &[if lo || up { 6 } else { 2 }]);
                message(16, &body);
            }
            22 if lo || configured => {
                // RTM_GETADDR
                body.extend_from_slice(&[
                    2,
                    if lo { 8 } else { info.prefix as u8 },
                    128,
                    if lo { 254 } else { 0 },
                ]);
                body.extend_from_slice(&id.to_ne_bytes());
                let ip = if lo {
                    &[127, 0, 0, 1][..]
                } else {
                    &info.addr.addr[..4]
                };
                attr(&mut body, 1, ip);
                attr(&mut body, 2, ip);
                message(20, &body);
            }
            26 if !lo && configured && info.gateway.family == 4 => {
                body.extend_from_slice(&[2, 0, 0, 0, 254, 0, 0, 1, 0, 0, 0, 0]);
                attr(&mut body, 4, &id.to_ne_bytes());
                attr(&mut body, 5, &info.gateway.addr[..4]);
                message(24, &body);
            }
            _ => {}
        }
    }
    message(3, &[0; 4]); // NLMSG_DONE
    out
}

impl Route {
    pub fn signals(&self) -> u32 {
        use yarixos_abi::signals::*;
        WRITABLE
            | if self.0.load(Ordering::Acquire) != 0 {
                READABLE
            } else {
                0
            }
    }

    pub fn request(&self, header: [u8; 16], len: usize) -> bool {
        let size = u32::from_ne_bytes(header[..4].try_into().unwrap()) as usize;
        let kind = u16::from_ne_bytes([header[4], header[5]]);
        if !(16..=len).contains(&size) || !matches!(kind, 18 | 22 | 26 | 30) {
            return false;
        }
        let seq = u32::from_ne_bytes(header[8..12].try_into().unwrap());
        self.0
            .compare_exchange(
                0,
                (seq as u64) << 16 | kind as u64,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    pub fn receive(&self, peek: bool) -> Option<Vec<u8>> {
        let q = if peek {
            self.0.load(Ordering::Acquire)
        } else {
            self.0.swap(0, Ordering::AcqRel)
        };
        (q != 0).then(|| dump(q as u16, (q >> 16) as u32))
    }
}

pub fn sockaddr(port: u32) -> [u8; 12] {
    let mut addr = [0; 12];
    addr[0] = 16;
    addr[4..8].copy_from_slice(&port.to_ne_bytes());
    addr
}
