//! Bounded packet metadata for System Monitor. The packet path never allocates.
use crate::sync::SpinLock;
use alloc::string::String;
use core::{
    fmt::Write,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

#[derive(Clone, Copy)]
struct Packet {
    id: u64,
    transaction: Option<u32>,
    dir: &'static str,
    len: usize,
    protocol: u16,
    endpoints: Option<(IpAddr, IpAddr)>,
    ports: Option<(u16, u16)>,
    kind: Option<u8>,
}
const COUNT: usize = 32;
const MAX_PACKET: usize = 16384;
struct Capture {
    rows: [Option<Packet>; COUNT],
    bytes: [[u8; MAX_PACKET]; COUNT],
    count: u64,
}
static HISTORY: SpinLock<Capture> = SpinLock::new(Capture {
    rows: [None; COUNT],
    bytes: [[0; MAX_PACKET]; COUNT],
    count: 0,
});

pub fn record(dir: &'static str, ethernet: bool, data: &[u8]) {
    let mut p = Packet {
        id: 0,
        transaction: None,
        dir,
        len: data.len(),
        protocol: 0,
        endpoints: None,
        ports: None,
        kind: None,
    };
    let (family, ip) = if ethernet && data.len() >= 14 {
        (u16::from_be_bytes([data[12], data[13]]), &data[14..])
    } else if !ethernet && data.first().is_some_and(|v| v >> 4 == 6) {
        (0x86dd, data)
    } else {
        (0x0800, data)
    };
    let transport = match family {
        0x0800 if ip.len() >= 20 => {
            let addr = |i| IpAddr::V4(Ipv4Addr::new(ip[i], ip[i + 1], ip[i + 2], ip[i + 3]));
            p.endpoints = Some((addr(12), addr(16)));
            p.protocol = ip[9] as u16;
            let offset = (ip[0] as usize & 15) * 4;
            if offset >= 20 && ip[6] & 31 == 0 && ip[7] == 0 {
                ip.get(offset..).unwrap_or_default()
            } else {
                &[]
            }
        }
        0x86dd if ip.len() >= 40 => {
            let addr = |i: usize| {
                IpAddr::V6(Ipv6Addr::from(
                    <[u8; 16]>::try_from(&ip[i..i + 16]).unwrap(),
                ))
            };
            p.endpoints = Some((addr(8), addr(24)));
            p.protocol = ip[6] as u16;
            &ip[40..]
        }
        _ => {
            p.protocol = family;
            &[][..]
        }
    };
    if matches!(p.protocol, 6 | 17) && transport.len() >= 4 {
        p.ports = Some((
            u16::from_be_bytes([transport[0], transport[1]]),
            u16::from_be_bytes([transport[2], transport[3]]),
        ));
    }
    p.kind = transport.first().copied();
    let mut ring = HISTORY.lock();
    let pos = ring.count as usize % COUNT;
    ring.count += 1;
    p.id = ring.count;
    p.transaction = match (p.protocol, p.kind) {
        (1, Some(0 | 8)) | (58, Some(128 | 129)) if transport.len() >= 8 => {
            Some(u32::from_be_bytes(transport[4..8].try_into().unwrap()))
        }
        (17, _) if transport.len() >= 10 && p.ports.is_some_and(|(a, b)| a == 53 || b == 53) => {
            Some(u16::from_be_bytes([transport[8], transport[9]]) as u32)
        }
        _ => None,
    };
    let size = data.len().min(MAX_PACKET);
    ring.bytes[pos][..size].copy_from_slice(&data[..size]);
    ring.rows[pos] = Some(p);
}

pub fn history() -> String {
    let (rows, next) = {
        let ring = HISTORY.lock();
        (ring.rows, ring.count as usize % COUNT)
    };
    let mut out = String::new();
    for i in 0..COUNT {
        let Some(p) = rows[(next + COUNT - 1 - i) % COUNT] else {
            break;
        };
        let name = match (p.protocol, p.kind) {
            (1, Some(8)) | (58, Some(128)) => "ping request",
            (1, Some(0)) | (58, Some(129)) => "ping reply",
            (1, _) => "ICMP",
            (58, _) => "ICMPv6",
            (6, _) => "TCP",
            (17, _) if p.ports.is_some_and(|(a, b)| a == 53 || b == 53) => "UDP/DNS",
            (17, _) => "UDP",
            (0x0806, _) => "ARP",
            _ => "",
        };
        if i > 0 {
            out.push('\n');
        }
        let _ = write!(out, "#{}  {}  ", p.id, p.dir);
        if name.is_empty() {
            let _ = write!(out, "protocol {:#x}", p.protocol);
        } else {
            out.push_str(name);
        }
        if let Some((src, dst)) = p.endpoints {
            if let Some((a, b)) = p.ports {
                let _ = write!(
                    out,
                    "  {} to {}",
                    core::net::SocketAddr::new(src, a),
                    core::net::SocketAddr::new(dst, b)
                );
            } else {
                let _ = write!(out, "  {src} to {dst}");
            }
        }
        let _ = write!(out, "  {} B", p.len);
    }
    out
}

/// Return the selected bytes and retained packets on the same socket pair or echo transaction.
pub fn detail(id: u64, max: usize) -> crate::object::KResult<alloc::vec::Vec<u8>> {
    use crate::object::Error;
    let slot = |id: u64| id.wrapping_sub(1) as usize % COUNT;
    let (selected, rows) = {
        let ring = HISTORY.lock();
        (
            ring.rows[slot(id)]
                .filter(|p| p.id == id)
                .ok_or(Error::NOT_FOUND)?,
            ring.rows,
        )
    };
    let mut out = alloc::vec::Vec::new();
    for offset in 0..COUNT {
        let index = (slot(id) + offset + 1) % COUNT;
        let Some(p) = rows[index] else { continue };
        let flow = selected
            .endpoints
            .zip(p.endpoints)
            .is_some_and(|((a, b), (c, d))| {
                (a, b) == (c, d) && selected.ports == p.ports
                    || (a, b) == (d, c) && selected.ports == p.ports.map(|(x, y)| (y, x))
            });
        if p.id != id
            && !(flow
                && p.protocol == selected.protocol
                && p.transaction == selected.transaction
                && (p.transaction.is_some() || p.ports.is_some()))
        {
            continue;
        }
        let len = p.len.min(MAX_PACKET);
        if out.len() + 12 + len > max {
            return Err(Error::BUFFER_TOO_SMALL);
        }
        out.try_reserve(12 + len).map_err(|_| Error::NO_MEMORY)?;
        let ring = HISTORY.lock();
        if !ring.rows[index].is_some_and(|r| r.id == p.id) {
            if p.id == id {
                return Err(Error::NOT_FOUND);
            }
            continue;
        }
        out.extend_from_slice(&p.id.to_le_bytes());
        out.extend_from_slice(&(len as u32).to_le_bytes());
        out.extend_from_slice(&ring.bytes[index][..len]);
    }
    Ok(out)
}
