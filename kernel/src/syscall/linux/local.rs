use super::*;
use crate::object::{
    HandleEntry,
    channel::{Channel, Local, Message},
};
use crate::sync::SpinLock;
use alloc::{sync::Arc, vec, vec::Vec};
#[path = "../../local_stream.rs"]
pub(super) mod names;
static NAMES: SpinLock<names::Registry<Arc<Channel>>> = SpinLock::new(names::Registry::new());
const RW: u32 = rights::BASIC | rights::READ | rights::WRITE;

pub(in crate::syscall) fn native_bind(name: Vec<u8>, pid: u64) -> KResult<Arc<Channel>> {
    if name.is_empty() { return Err(Error::INVALID); }
    let (listener, sender) = Channel::create();
    NAMES.lock().bind(&name, pid, sender, |e| !e.peer_closed())
        .map_err(|e| if e == -98 { Error::ADDR_IN_USE } else { Error::LIMIT })?;
    *listener.local.lock() = Some(Local::Bound(name));
    Ok(listener)
}

pub(in crate::syscall) fn native_listen(listener: &Channel) -> KResult<()> {
    let state = listener.local.lock();
    let Some(Local::Bound(name)) = state.as_ref() else { return Err(Error::INVALID) };
    NAMES.lock().listen(name).map_err(|_| Error::INVALID)
}

pub(in crate::syscall) fn native_connect(name: &[u8], pid: u64) -> KResult<Arc<Channel>> {
    let (server_pid, listener) = NAMES
        .lock()
        .get(name, |e| !e.peer_closed())
        .map_err(|_| Error::NOT_FOUND)?;
    let (client, peer) = Channel::create();
    *peer.local.lock() = Some(Local::Connected(pid));
    *client.local.lock() = Some(Local::Connected(server_pid));
    listener
        .write(Message::new(
            Vec::new(),
            vec![HandleEntry::new(peer, RW)],
            None,
        )?)
        .map_err(|(e, _)| e)?;
    Ok(client)
}

pub(super) fn is_socket(path: &str) -> bool {
    path.starts_with("/data/") && NAMES.lock().get(&names::path_key(path, proc::caller_uid()),
        |e| !e.peer_closed()).is_ok()
}

pub(super) fn call(n: u64, a: [u64; 6]) -> Result<u64, i64> {
    let p = proc::current();
    let state = p.linux.as_ref().ok_or(-22)?;
    let get = |fd: u64| {
        let h = state.descriptors.lock().get(&fd).copied().ok_or(-9)?;
        p.get::<Channel>(h, 0).map_err(convert)
    };
    let add = |c: Arc<Channel>, flags: u64| {
        let mut fds = state.descriptors.lock();
        let fd = (0..1000).find(|v| !fds.contains_key(v)).ok_or(-24)?;
        fds.insert(fd, p.add_handle(c, RW).map_err(convert)?);
        if flags & 2048 != 0 {
            state.nonblock.lock().insert(fd);
        }
        if flags & 0x80000 != 0 {
            state.cloexec.lock().insert(fd);
        }
        Ok(fd)
    };
    let addr = |ptr: u64, len: u64| -> Result<Vec<u8>, i64> {
        if !(4..=110).contains(&len) {
            return Err(-22);
        }
        let mut b = vec![0; len as usize];
        copy_from_user(&mut b, ptr as usize).map_err(convert)?;
        names::socket_name(&b, proc::caller_uid())
    };
    match n {
        198 => {
            if a[0] != 1 {
                return Err(-97);
            }
            if a[1] & !(2048 | 0x80000) != 1 || a[2] != 0 {
                return Err(-93);
            }
            let (client, peer) = Channel::create();
            *client.local.lock() = Some(Local::New(peer));
            add(client, a[1])
        }
        200 | 203 => {
            let name = addr(a[1], a[2])?;
            if let Some(path) = names::socket_path(&name) {
                p.sandbox.linux_open(path, 2).map_err(|_| -13)?;
                if n == 200 {
                    use yarixos_abi::fs as vf;
                    let channel = get(a[0])?;
                    if !matches!(*channel.local.lock(), Some(Local::New(_))) { return Err(-22); }
                    fs::ops::open_mode(path, vf::CREATE | vf::WRITE | vf::EXCL, 0o600)
                        .map_err(|e| if e == Error::ALREADY_EXISTS { -98 } else { convert(e) })?;
                } else if fs::ops::stat(path).is_err() { return Err(-2); }
            }
            let c = get(a[0])?;
            let mut local = c.local.lock();
            let Some(Local::New(peer)) = local.as_ref() else {
                return Err(-22);
            };
            if n == 200 {
                NAMES
                    .lock()
                    .bind(&name, p.pid(), peer.clone(), |e| !e.peer_closed())?;
                *local = Some(Local::Bound(name));
            } else {
                let (pid, listener) = NAMES.lock().get(&name, |e| !e.peer_closed())?;
                *peer.local.lock() = Some(Local::Connected(p.pid()));
                listener
                    .write(
                        Message::new(Vec::new(), vec![HandleEntry::new(peer.clone(), RW)], None)
                            .map_err(convert)?,
                    )
                    .map_err(|(e, _)| convert(e))?;
                *local = Some(Local::Connected(pid));
            }
            Ok(0)
        }
        201 => {
            let c = get(a[0])?;
            let lock = c.local.lock();
            let Some(Local::Bound(name)) = lock.as_ref() else {
                return Err(-22);
            };
            NAMES.lock().listen(name)?;
            Ok(0)
        }
        202 | 242 => {
            let listener = get(a[0])?;
            if !matches!(*listener.local.lock(), Some(Local::Bound(_))) {
                return Err(-22);
            }
            if a[1] != 0 {
                let mut len = [0; 4];
                copy_from_user(&mut len, a[2] as usize).map_err(convert)?;
                let n = u32::from_ne_bytes(len).min(2) as usize;
                copy_to_user(a[1] as usize, &1u16.to_ne_bytes()[..n]).map_err(convert)?;
                copy_to_user(a[2] as usize, &2u32.to_ne_bytes()).map_err(convert)?;
            }
            let flags = if n == 242 { a[3] } else { 0 };
            if flags & !(2048 | 0x80000) != 0 {
                return Err(-22);
            }
            let msg = loop {
                match listener.read_if(|_, _| Ok(())) {
                    Err(Error::SHOULD_WAIT) if !state.nonblock.lock().contains(&a[0]) => {
                        use crate::object::{
                            KernelObject,
                            signal::{WaitOutcome, wait},
                        };
                        if matches!(
                            wait(
                                &[(listener.signals().unwrap(), yarixos_abi::signals::READABLE)],
                                None,
                                proc::current_should_stop
                            ),
                            WaitOutcome::Canceled
                        ) {
                            return Err(-4);
                        }
                    }
                    other => break other.map_err(convert)?,
                }
            };
            let ep = msg
                .handles
                .first()
                .and_then(|e| crate::object::downcast::<Channel>(e.obj.clone()))
                .ok_or(-22)?;
            add(ep, flags)
        }
        209 => {
            let c = get(a[0])?;
            let lock = c.local.lock();
            let Some(Local::Connected(pid)) = *lock else {
                return Err(-107);
            };
            let value = match (a[1], a[2]) {
                (1, 17) => [pid as u32, 0, 0]
                    .iter()
                    .flat_map(|v| v.to_ne_bytes())
                    .collect::<Vec<_>>(),
                (1, 3) => 1u32.to_ne_bytes().to_vec(),
                (1, 4) => 0u32.to_ne_bytes().to_vec(),
                _ => return Err(-92),
            };
            let mut len = [0; 4];
            copy_from_user(&mut len, a[4] as usize).map_err(convert)?;
            let n = (u32::from_ne_bytes(len) as usize).min(value.len());
            copy_to_user(a[3] as usize, &value[..n]).map_err(convert)?;
            copy_to_user(a[4] as usize, &(n as u32).to_ne_bytes()).map_err(convert)?;
            Ok(0)
        }
        _ => Err(-38),
    }
}
