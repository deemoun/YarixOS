//! Single-interface router discovery and autonomous /64 prefix configuration.
use crate::{
    addr::MacAddr,
    wire::{be16, be32, icmpv6},
};
use core::net::Ipv6Addr;
const SECOND: u64 = 1_000_000_000;

#[derive(Clone, Copy)]
struct Prefix {
    addr: Ipv6Addr,
    valid: u64,
    preferred: u64,
    on_link: bool,
    tentative: Option<u64>,
}

#[derive(Default)]
pub struct Config6 {
    router: Option<(Ipv6Addr, u64)>,
    dns: Option<(Ipv6Addr, u64)>,
    prefix: Option<Prefix>,
    rs: Option<(u8, u64)>,
    dad: bool,
}

impl Config6 {
    pub fn start(&mut self, now: u64) {
        *self = Self {
            rs: Some((0, now)),
            ..Self::default()
        };
    }
    pub fn dns(&self) -> Option<Ipv6Addr> {
        self.dns.map(|(a, _)| a)
    }
    pub fn router(&self) -> Option<Ipv6Addr> {
        self.router.map(|r| r.0)
    }
    pub fn addr(&self) -> Option<Ipv6Addr> {
        self.prefix
            .filter(|p| p.tentative.is_none())
            .map(|p| p.addr)
    }
    pub fn preferred(&self) -> bool {
        self.prefix
            .is_some_and(|p| p.tentative.is_none() && p.preferred != 0)
    }
    pub fn next_hop(&self, dst: Ipv6Addr) -> Option<Ipv6Addr> {
        if dst.is_unicast_link_local()
            || self
                .prefix
                .is_some_and(|p| p.on_link && p.addr.octets()[..8] == dst.octets()[..8])
        {
            Some(dst)
        } else {
            self.router()
        }
    }
    pub fn deadline(&self) -> Option<u64> {
        let p = self.prefix;
        [
            self.dns.map(|r| r.1),
            self.rs.map(|r| r.1),
            self.router.map(|r| r.1),
            p.map(|p| p.valid),
            p.filter(|p| p.preferred != 0).map(|p| p.preferred),
            p.and_then(|p| p.tentative),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    pub fn conflict(&mut self, target: &[u8]) {
        if self
            .prefix
            .is_some_and(|p| p.tentative.is_some() && p.addr.octets() == target)
        {
            self.prefix = None;
            self.dad = false;
        }
    }
    pub fn poll(&mut self, now: u64, mac: MacAddr) -> Option<(MacAddr, alloc::vec::Vec<u8>)> {
        if self.dns.is_some_and(|(_, until)| until <= now) {
            self.dns = None;
        }
        if self.router.is_some_and(|r| r.1 <= now) {
            self.router = None;
            self.rs = Some((0, now));
        }
        if self.prefix.is_some_and(|p| p.valid <= now) {
            self.prefix = None;
            self.dad = false;
        }
        if let Some(p) = self.prefix.as_mut() {
            if self.dad {
                self.dad = false;
                let t = p.addr.octets();
                let group = Ipv6Addr::from([
                    0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0xff, t[13], t[14], t[15],
                ]);
                let mut msg = [0; 24];
                msg[0] = 135;
                msg[8..].copy_from_slice(&t);
                return Some((
                    MacAddr([0x33, 0x33, 0xff, t[13], t[14], t[15]]),
                    icmpv6::packet(Ipv6Addr::UNSPECIFIED, group, 255, &msg)?,
                ));
            }
            if p.tentative.is_some_and(|t| t <= now) {
                p.tentative = None;
            }
            if p.preferred <= now {
                p.preferred = 0;
            }
        }
        if let Some((count, at)) = self.rs
            && at <= now
        {
            self.rs = (count < 2).then_some((count + 1, now.saturating_add(4 * SECOND)));
            let group = Ipv6Addr::from([0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
            let mut msg = [0; 16];
            msg[0] = 133;
            msg[8..10].copy_from_slice(&[1, 1]);
            msg[10..].copy_from_slice(&mac.0);
            return Some((
                MacAddr([0x33, 0x33, 0, 0, 0, 2]),
                icmpv6::packet(icmpv6::link_local(mac), group, 255, &msg)?,
            ));
        }
        None
    }

    pub fn advertisement(&mut self, router: Ipv6Addr, msg: &[u8], mac: MacAddr, now: u64) {
        if msg.len() < 16 {
            return;
        }
        let expires = |seconds: u32| now.saturating_add(u64::from(seconds) * SECOND);
        let mut opts = &msg[16..];
        let mut prefix = None;
        let mut rdnss = None;
        while !opts.is_empty() {
            if opts.len() < 2 {
                return;
            }
            let len = usize::from(opts[1]) * 8;
            if len == 0 || len > opts.len() {
                return;
            }
            if opts[0] == 25 && len >= 24 && (len - 8) % 16 == 0 {
                for bytes in opts[8..len].chunks_exact(16) {
                    let a = Ipv6Addr::from(<[u8; 16]>::try_from(bytes).unwrap());
                    if !a.is_unspecified() && !a.is_multicast() && !a.is_loopback() {
                        rdnss = Some((a, be32(opts, 4)));
                        break;
                    }
                }
            }
            if opts[0] == 3 && len == 32 && opts[2] == 64 && opts[3] & 0x40 != 0 {
                let valid = be32(opts, 4);
                let preferred = be32(opts, 8);
                let mut addr = icmpv6::link_local(mac).octets();
                addr[..8].copy_from_slice(&opts[16..24]);
                let addr = Ipv6Addr::from(addr);
                if valid >= preferred
                    && !addr.is_unicast_link_local()
                    && !addr.is_multicast()
                    && addr.octets()[..8] != [0; 8]
                {
                    prefix = Some((addr, valid, preferred, opts[3] & 0x80 != 0));
                }
            }
            opts = &opts[len..];
        }
        if let Some((a, life)) = rdnss {
            if life > 0 {
                self.dns = Some((a, expires(life)));
            } else if self.dns() == Some(a) {
                self.dns = None;
            }
        }
        let life = be16(msg, 6);
        if life != 0 {
            self.router = Some((router, expires(life.into())));
            self.rs = None;
        } else if self.router() == Some(router) {
            self.router = None;
            self.rs = Some((0, now));
        }
        if let Some((addr, valid, preferred, on_link)) = prefix {
            let old = self.prefix.filter(|p| p.addr == addr);
            if valid == 0 && old.is_none() {
                return;
            }
            let mut until = expires(valid);
            if let Some(p) = old
                && valid <= 7200
                && until < p.valid
            {
                until = p.valid.min(expires(7200));
            }
            let tentative = old.map_or(Some(now.saturating_add(SECOND)), |p| p.tentative);
            self.prefix = Some(Prefix {
                addr,
                valid: until,
                preferred: expires(preferred),
                on_link,
                tentative,
            });
            if old.is_none() {
                self.dad = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn router_and_dns_expire_independently() {
        let mac = MacAddr([2, 0, 0, 0, 0, 1]);
        let router = "fe80::2".parse().unwrap();
        let dns: Ipv6Addr = "2001:db8::53".parse().unwrap();
        let mut ra = [0u8; 40];
        ra[0] = 134;
        ra[6..8].copy_from_slice(&5u16.to_be_bytes());
        ra[16..18].copy_from_slice(&[25, 3]);
        ra[20..24].copy_from_slice(&2u32.to_be_bytes());
        ra[24..].copy_from_slice(&dns.octets());

        let mut conf = Config6::default();
        conf.advertisement(router, &ra, mac, 0);
        assert_eq!(conf.dns(), Some(dns));
        assert_eq!(conf.deadline(), Some(2 * SECOND));
        conf.poll(2 * SECOND, mac);
        assert_eq!(conf.dns(), None);
        assert_eq!(conf.router(), Some(router));
        assert!(conf.poll(5 * SECOND, mac).is_some());
        assert_eq!(conf.router(), None);
    }
}
