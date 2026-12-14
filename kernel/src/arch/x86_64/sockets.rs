//! Native socket handles share the Ethernet stack. Waiting syscalls return
//! through the same instruction when the scheduler observes readiness.
use super::*;
use crate::ethernet::{readiness, stack};
use abi::{SockAddr, SocketInfo, net as nabi};
use yarixos_net::{Error as NErr, IpAddr, Ipv4Addr, Kind, Shutdown, SocketAddr, SocketId, tcp};
pub(crate) struct Socket {
    pub(super) id: SocketId,
    pub(super) nonblocking: Cell<bool>,
}
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = stack(|s| s.close(self.id, crate::tasks::uptime_ms() * 1_000_000));
    }
}
impl Socket {
    pub(super) fn signals(&self) -> u32 {
        let r = readiness(self.id);
        (if r.readable { signals::READABLE } else { 0 })
            | (if r.writable { signals::WRITABLE } else { 0 })
            | (if r.hangup { signals::PEER_CLOSED } else { 0 })
    }
}
pub fn map_err(e: NErr) -> i64 {
    match e {
        NErr::WouldBlock => err::SHOULD_WAIT,
        NErr::Invalid => err::INVALID,
        NErr::BadState => err::BAD_STATE,
        NErr::AddrInUse => err::ADDR_IN_USE,
        NErr::NotConnected => err::NOT_CONNECTED,
        NErr::Refused => err::CONN_REFUSED,
        NErr::Reset => err::CONN_RESET,
        NErr::TimedOut => err::TIMED_OUT,
        NErr::Unreachable => err::UNREACHABLE,
        NErr::NetDown => err::NET_DOWN,
        NErr::NoBuffers => err::LIMIT,
        NErr::NoMemory => err::NO_MEMORY,
        NErr::TooBig => err::TOO_BIG,
        NErr::Closed => err::PEER_CLOSED,
        NErr::BadSocket => err::BAD_HANDLE,
    }
}

pub fn to_sockaddr(a: SocketAddr) -> SockAddr {
    match a.ip {
        IpAddr::V4(v) => SockAddr::v4(v.0, a.port),
        IpAddr::V6(v) => SockAddr::v6(v.octets(), a.port, u32::from(v.is_unicast_link_local())),
    }
}

pub fn from_sockaddr(s: &SockAddr) -> Result<SocketAddr, i64> {
    match s.family {
        nabi::FAMILY_IPV4 => {
            let a = s.ipv4().ok_or(err::INVALID)?;
            Ok(SocketAddr::v4(Ipv4Addr(a), s.port))
        }
        nabi::FAMILY_IPV6 => {
            let a = core::net::Ipv6Addr::from(s.addr);
            if s.flow != 0
                || s._reserved != 0
                || s.scope > 1
                || (s.scope != 0 && !a.is_unicast_link_local())
            {
                return Err(err::INVALID);
            }
            Ok(SocketAddr::new(IpAddr::V6(a), s.port))
        }
        _ => Err(err::INVALID),
    }
}

pub fn tcp_state(s: tcp::State) -> u32 {
    use tcp::State as T;
    match s {
        T::Closed => nabi::TCP_CLOSED,
        T::Listen => nabi::TCP_LISTEN,
        T::SynSent => nabi::TCP_SYN_SENT,
        T::SynReceived => nabi::TCP_SYN_RECEIVED,
        T::Established => nabi::TCP_ESTABLISHED,
        T::FinWait1 => nabi::TCP_FIN_WAIT1,
        T::FinWait2 => nabi::TCP_FIN_WAIT2,
        T::CloseWait => nabi::TCP_CLOSE_WAIT,
        T::Closing => nabi::TCP_CLOSING,
        T::LastAck => nabi::TCP_LAST_ACK,
        T::TimeWait => nabi::TCP_TIME_WAIT,
    }
}

pub(super) fn info(id: SocketId) -> Result<SocketInfo, i64> {
    let i = stack(|st| st.socket_info(id))?.map_err(map_err)?;
    let si = SocketInfo {
        kind: match i.kind {
            Some(Kind::Tcp) => nabi::KIND_STREAM,
            Some(Kind::Udp) => nabi::KIND_DGRAM,
            _ => nabi::KIND_PING,
        },
        state: i.tcp_state.map_or(0, tcp_state),
        local: if i.kind == Some(Kind::Ping6) {
            SockAddr::v6([0; 16], i.local.port, 0)
        } else {
            to_sockaddr(i.local)
        },
        peer: i.remote.map_or(SockAddr::default(), to_sockaddr),
        recv_queued: i.recv_queued as u32,
        send_queued: i.send_queued as u32,
        error: i.error.map_or(0, |e| map_err(e) as u32),
        flags: 0,
        mss: i.mss,
        cwnd: i.cwnd,
        srtt_ns: i.srtt_ns,
        rto_ns: i.rto_ns,
        retransmits: i.retransmits,
    };
    Ok(si)
}
pub(super) fn call(p: &mut ProcessState, root: &Root, f: &Frame, now: u64) -> Result<i64, i64> {
    let (a, b, c, d) = (
        f.rdi as usize,
        f.rsi as usize,
        f.rdx as usize,
        f.r10 as usize,
    );
    let address = |ptr| from_sockaddr(&get::<SockAddr>(root, ptr)?);
    if f.rax == sys::SOCKET_CREATE {
        if c != 0 || d != 0 || a > u16::MAX as usize || b > u32::MAX as usize {
            return Err(err::INVALID);
        }
        let v6 = match a as u16 {
            nabi::FAMILY_IPV4 => false,
            nabi::FAMILY_IPV6 => true,
            _ => return Err(err::INVALID),
        };
        let kind = match b as u32 {
            nabi::KIND_STREAM => Kind::Tcp,
            nabi::KIND_DGRAM => Kind::Udp,
            nabi::KIND_PING if v6 => Kind::Ping6,
            nabi::KIND_PING => Kind::Ping,
            _ => return Err(err::INVALID),
        };
        let id = stack(|st| st.socket_family(kind, v6))?.map_err(map_err)?;
        return p.add(Object::Socket(Rc::new(Socket {
            id,
            nonblocking: Cell::new(false),
        })));
    }
    let Object::Socket(sock) = p.get(a)? else {
        return Err(err::WRONG_TYPE);
    };
    let id = sock.id;
    match f.rax {
        sys::SOCKET_BIND => {
            let addr = address(b)?;
            stack(|st| st.bind(id, addr))?.map_err(map_err)?;
        }
        sys::SOCKET_CONNECT => {
            let addr = address(b)?;
            stack(|st| {
                let i = st.socket_info(id)?;
                if i.kind != Some(Kind::Tcp) || i.remote.is_none() {
                    st.connect(id, addr, now)?;
                } else if i.remote != Some(addr) {
                    return Err(NErr::BadState);
                }
                st.connect_status(id)
            })?
            .map_err(map_err)?;
        }
        sys::SOCKET_LISTEN => stack(|st| st.listen(id, b.clamp(1, 128)))?.map_err(map_err)?,
        sys::SOCKET_ACCEPT => {
            if p.handles.len() >= 64 && p.handles.iter().all(Option::is_some) {
                return Err(err::LIMIT);
            }
            let (client, peer) = stack(|st| st.accept(id))?.map_err(map_err)?;
            let child = Rc::new(Socket {
                id: client,
                nonblocking: Cell::new(false),
            });
            if b != 0 {
                put(root, b, &to_sockaddr(peer))?
            }
            return p.add(Object::Socket(child));
        }
        sys::SOCKET_SEND | sys::SOCKET_SENDTO | sys::SOCKET_RECV | sys::SOCKET_RECVFROM => {
            return transfer(id, root, f, now);
        }
        sys::SOCKET_SHUTDOWN => {
            let how = match b as u32 {
                nabi::SHUT_READ => Shutdown::Read,
                nabi::SHUT_WRITE => Shutdown::Write,
                nabi::SHUT_BOTH => Shutdown::Both,
                _ => return Err(err::INVALID),
            };
            stack(|st| st.shutdown(id, how))?.map_err(map_err)?;
        }
        sys::SOCKET_INFO => {
            if c < size_of::<SocketInfo>() {
                return Err(err::BUFFER_TOO_SMALL);
            }
            put(root, b, &info(id)?)?;
            return Ok(size_of::<SocketInfo>() as i64);
        }
        _ => return Err(err::UNSUPPORTED),
    }
    Ok(0)
}

pub(super) fn transfer(id: SocketId, root: &Root, f: &Frame, now: u64) -> Result<i64, i64> {
    let (b, c, d) = (f.rsi as usize, f.rdx as usize, f.r10 as usize);
    let address = |ptr| from_sockaddr(&get::<SockAddr>(root, ptr)?);
    let datagram = matches!(f.rax, sys::SOCKET_SENDTO | sys::SOCKET_RECVFROM);
    if (if datagram { f.r8 } else { f.r10 }) != 0 {
        return Err(err::INVALID);
    }
    let send = matches!(f.rax, sys::SOCKET_SENDTO | sys::SOCKET_SEND);
    let stream =
        !datagram && stack(|st| st.socket_info(id))?.map_err(map_err)?.kind == Some(Kind::Tcp);
    if send && !stream && c > 65535 {
        return Err(err::TOO_BIG);
    }
    let mut buf = vec![0u8; c.min(if stream { 4096 } else { 65535 })];
    if send {
        root.copy_in(b, &mut buf)?;
        let dest = if datagram { Some(address(d)?) } else { None };
        let n = stack(|st| {
            if let Some(to) = dest {
                st.send_to(id, &buf, to, now)
            } else {
                st.send(id, &buf, now)
            }
        })?
        .map_err(map_err)?;
        return Ok(n as i64);
    }
    let n = if datagram {
        let (n, m) = stack(|st| st.recv_from(id, &mut buf))?.map_err(map_err)?;
        if d != 0 {
            put(
                root,
                d,
                &abi::DatagramInfo {
                    from: to_sockaddr(m.from),
                    len: m.len as u32,
                    ttl: m.ttl,
                    flags: if m.truncated {
                        nabi::DGRAM_TRUNCATED
                    } else {
                        0
                    },
                    _pad: [0; 2],
                },
            )?
        }
        n
    } else {
        stack(|st| st.recv(id, &mut buf))?.map_err(map_err)?
    };
    root.copy_out(b, &buf[..n])?;
    Ok(n as i64)
}
