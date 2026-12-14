use super::super::channel::Local;
use super::*;

pub(super) fn call(s: &mut Scheduler, f: &Frame) -> ResultL<i64> {
    let t = s.current.clone();
    let root = &t.root;
    // The boot CPU owns the process table for this syscall.
    let p = unsafe { &mut *t.process.get() };
    let (a, b, c, d, e) = (
        f.rdi as usize,
        f.rsi as usize,
        f.rdx as usize,
        f.r10 as usize,
        f.r8 as usize,
    );
    let ep = |fd: usize| match p.get(fd.checked_add(1).ok_or(-9)?).map_err(errno)? {
        Object::Channel(ep) => Ok(ep.clone()),
        _ => Err(-88i64),
    };
    let addr = || -> ResultL<Vec<u8>> {
        if !(4..=110).contains(&c) {
            return Err(-22);
        }
        let mut bytes = vec![0; c];
        root.copy_in(b, &mut bytes).map_err(errno)?;
        super::super::super::local_names::socket_name(&bytes, p.uid)
    };
    match f.rax {
        41 => {
            if a != 1 {
                return Err(-97);
            }
            if b & !(2048 | 0x80000) != 1 || c != 0 {
                return Err(-93);
            }
            let (client, peer) = Endpoint::pair();
            *client.local.borrow_mut() = Some(Local::New(peer));
            client.nonblocking.set(b & 2048 != 0);
            let fd = p.add(Object::Channel(client)).map_err(errno)? - 1;
            if b & 0x80000 != 0 {
                p.lx.cloexec.insert(fd as usize);
            }
            Ok(fd)
        }
        42 | 49 => {
            let name = addr()?;
            let endpoint = ep(a)?;
            let mut state = endpoint.local.borrow_mut();
            let Some(Local::New(peer)) = state.as_ref() else {
                return Err(-22);
            };
            if f.rax == 49 {
                if let Some(path) = super::super::super::local_names::socket_path(&name) {
                    p.sandbox.linux_open(path, 2).map_err(|_| -13)?;
                    let path = disk(path)?.ok_or(-30)?;
                    use abi::fs as vf;
                    crate::disk::open_mode(&path, vf::CREATE | vf::WRITE | vf::EXCL, 0o600)
                        .map_err(|e| if e == err::ALREADY_EXISTS { -98 } else { errno(e) })?;
                }
                s.local_names.bind(&name, t.pid as u64, peer.clone(), |e| {
                    e.signals() & signals::PEER_CLOSED == 0
                })?;
                *state = Some(Local::Bound(name));
            } else {
                if let Some(path) = super::super::super::local_names::socket_path(&name) {
                    p.sandbox.linux_open(path, 2).map_err(|_| -13)?;
                    crate::disk::lookup(&disk(path)?.ok_or(-2)?).map_err(errno)?;
                }
                let (pid, listener) = s
                    .local_names
                    .get(&name, |e| e.signals() & signals::PEER_CLOSED == 0)?;
                *peer.local.borrow_mut() = Some(Local::Connected(t.pid as u64));
                listener
                    .send(Vec::new(), vec![Object::Channel(peer.clone())])
                    .map_err(errno)?;
                *state = Some(Local::Connected(pid));
            }
            Ok(0)
        }
        50 => {
            let endpoint = ep(a)?;
            let state = endpoint.local.borrow();
            let Some(Local::Bound(name)) = state.as_ref() else {
                return Err(-22);
            };
            s.local_names.listen(name)?;
            Ok(0)
        }
        43 | 288 => {
            let listener = ep(a)?;
            if !matches!(*listener.local.borrow(), Some(Local::Bound(_))) {
                return Err(-22);
            }
            let flags = if f.rax == 288 { d } else { 0 };
            if flags & !(2048 | 0x80000) != 0 {
                return Err(-22);
            }
            if b != 0 {
                let len = get::<u32>(root, c).map_err(errno)?.min(2) as usize;
                root.copy_out(b, &1u16.to_ne_bytes()[..len])
                    .map_err(errno)?;
                put(root, c, &2u32).map_err(errno)?;
            }
            let accepted = listener
                .front(|_, hs| match hs {
                    [Object::Channel(ch)] => Ok(ch.clone()),
                    _ => Err(err::INVALID),
                })
                .map_err(errno)?;
            accepted.nonblocking.set(flags & 2048 != 0);
            let fd = p.add(Object::Channel(accepted)).map_err(errno)? - 1;
            if flags & 0x80000 != 0 {
                p.lx.cloexec.insert(fd as usize);
            }
            Ok(fd)
        }
        55 => {
            let endpoint = ep(a)?;
            let state = endpoint.local.borrow();
            let Some(Local::Connected(pid)) = *state else {
                return Err(-107);
            };
            let value = match (b, c) {
                (1, 17) => [pid as u32, 0, 0]
                    .iter()
                    .flat_map(|v| v.to_ne_bytes())
                    .collect::<Vec<_>>(),
                (1, 3) => 1u32.to_ne_bytes().to_vec(),
                (1, 4) => 0u32.to_ne_bytes().to_vec(),
                _ => return Err(-92),
            };
            let n = (get::<u32>(root, e).map_err(errno)? as usize).min(value.len());
            root.copy_out(d, &value[..n]).map_err(errno)?;
            put(root, e, &(n as u32)).map_err(errno)?;
            Ok(0)
        }
        _ => Err(-38),
    }
}
