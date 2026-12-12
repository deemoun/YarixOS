//! Link-local IPv6 echo and neighbor solicitation on Ethernet.
use super::{be16, eth, fold, put16, sum};
use crate::addr::MacAddr;
use alloc::vec::Vec;
use core::net::Ipv6Addr;

pub const ETHERTYPE: u16 = 0x86dd;
const HEADER: usize = 40;

pub fn link_local(mac: MacAddr) -> Ipv6Addr {
    yarixos_abi::net::link_local(mac.0).into()
}

fn checksum(src: Ipv6Addr, dst: Ipv6Addr, data: &[u8]) -> u16 {
    fold(sum(
        sum(sum(58 + data.len() as u32, &src.octets()), &dst.octets()),
        data,
    ))
}

/// Returns a complete Ethernet frame addressed to the on-link sender.
pub fn response(
    frame: &eth::Frame<'_>,
    mac: MacAddr,
    mtu: usize,
    global: Option<Ipv6Addr>,
) -> Option<Vec<u8>> {
    let packet = frame.payload;
    if packet.len() < HEADER
        || packet[0] >> 4 != 6
        || packet[6] != 58
        || packet[7] == 0
        || !frame.src.is_unicast()
    {
        return None;
    }
    let length = usize::from(be16(packet, 4));
    let msg = packet.get(HEADER..HEADER + length)?;
    if msg.len() < 8 || msg[1] != 0 || HEADER + length > mtu {
        return None;
    }
    let ip = |b: &[u8]| Some(Ipv6Addr::from(<[u8; 16]>::try_from(b).ok()?));
    let src = ip(&packet[8..24])?;
    let dst = ip(&packet[24..40])?;
    let local = global
        .filter(|g| *g == dst || (msg[0] == 135 && msg.get(8..24) == Some(&g.octets())))
        .unwrap_or_else(|| link_local(mac));
    if src.is_multicast() || src.is_loopback() || checksum(src, dst, msg) != 0 {
        return None;
    }
    let solicited = Ipv6Addr::from([
        0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0xff, mac.0[3], mac.0[4], mac.0[5],
    ]);
    let unicast = dst == local && frame.dst == mac;
    let multicast =
        dst == solicited && frame.dst.0 == [0x33, 0x33, 0xff, mac.0[3], mac.0[4], mac.0[5]];
    let (target, target_mac, len) = match msg[0] {
        128 if unicast && !src.is_unspecified() => (src, frame.src, length),
        135 if (unicast || multicast) && packet[7] == 255 && msg.get(8..24)? == local.octets() => {
            let mut opts = &msg[24..];
            while !opts.is_empty() {
                let size = usize::from(*opts.get(1)?) * 8;
                if size == 0 || (opts[0] == 1 && (src.is_unspecified() || size != 8)) {
                    return None;
                }
                opts = opts.get(size..)?;
            }
            if src.is_unspecified() {
                if !multicast {
                    return None;
                }
                (
                    Ipv6Addr::from([0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
                    MacAddr([0x33, 0x33, 0, 0, 0, 1]),
                    32,
                )
            } else {
                (src, frame.src, 32)
            }
        }
        _ => return None,
    };
    let size = eth::HEADER_LEN + HEADER + len;
    let mut out = Vec::new();
    out.try_reserve_exact(size).ok()?;
    out.resize(size, 0);
    eth::emit(&mut out, target_mac, mac, ETHERTYPE);
    let ip = &mut out[eth::HEADER_LEN..];
    ip[0] = 0x60;
    put16(ip, 4, len as u16);
    ip[6] = 58;
    ip[7] = if msg[0] == 135 { 255 } else { 64 };
    ip[8..24].copy_from_slice(&local.octets());
    ip[24..40].copy_from_slice(&target.octets());
    let reply = &mut ip[HEADER..];
    if msg[0] == 128 {
        reply.copy_from_slice(msg);
        reply[0] = 129;
        put16(reply, 2, 0);
    } else {
        reply[0] = 136;
        reply[4] = if src.is_unspecified() { 0x20 } else { 0x60 };
        reply[8..24].copy_from_slice(&local.octets());
        reply[24..26].copy_from_slice(&[2, 1]);
        reply[26..32].copy_from_slice(&mac.0);
    }
    let check = checksum(local, target, reply);
    put16(reply, 2, check);
    Some(out)
}

/// Constructs an IPv6 ICMP message with a complete IPv6 header.
pub fn packet(src: Ipv6Addr, dst: Ipv6Addr, hop: u8, msg: &[u8]) -> Option<Vec<u8>> {
    if msg.len() < 8 || msg.len() > u16::MAX as usize {
        return None;
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(HEADER + msg.len()).ok()?;
    buf.resize(HEADER, 0);
    buf[0] = 0x60;
    put16(&mut buf, 4, msg.len() as u16);
    buf[6] = 58;
    buf[7] = hop;
    buf[8..24].copy_from_slice(&src.octets());
    buf[24..40].copy_from_slice(&dst.octets());
    buf.extend_from_slice(msg);
    put16(&mut buf, HEADER + 2, 0);
    let c = checksum(src, dst, &buf[HEADER..]);
    put16(&mut buf, HEADER + 2, c);
    Some(buf)
}

pub fn message(packet: &[u8]) -> Option<(Ipv6Addr, Ipv6Addr, u8, &[u8])> {
    if packet.len() < HEADER || packet[0] >> 4 != 6 || packet[6] != 58 || packet[7] == 0 {
        return None;
    }
    let src = Ipv6Addr::from(<[u8; 16]>::try_from(&packet[8..24]).ok()?);
    let dst = Ipv6Addr::from(<[u8; 16]>::try_from(&packet[24..40]).ok()?);
    let msg = packet.get(HEADER..HEADER + usize::from(be16(packet, 4)))?;
    (msg.len() >= 8 && msg[1] == 0 && checksum(src, dst, msg) == 0)
        .then_some((src, dst, packet[7], msg))
}

pub fn solicitation(src: Ipv6Addr, mac: MacAddr, target: Ipv6Addr) -> Option<(MacAddr, Vec<u8>)> {
    let t = target.octets();
    let dst = Ipv6Addr::from([
        0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0xff, t[13], t[14], t[15],
    ]);
    let mut msg = [0u8; 32];
    msg[0] = 135;
    msg[8..24].copy_from_slice(&t);
    msg[24..26].copy_from_slice(&[1, 1]);
    msg[26..].copy_from_slice(&mac.0);
    Some((
        MacAddr([0x33, 0x33, 0xff, t[13], t[14], t[15]]),
        packet(src, dst, 255, &msg)?,
    ))
}
