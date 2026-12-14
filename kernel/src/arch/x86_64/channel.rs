//! Single-CPU channel endpoints. Queue access happens with interrupts masked.
use super::userspace::Object;
use alloc::{
    collections::VecDeque,
    rc::{Rc, Weak},
    vec::Vec,
};
use core::{
    cell::RefCell,
    sync::atomic::{AtomicUsize, Ordering},
};
static CHARGED: AtomicUsize = AtomicUsize::new(0);
const STREAM_CHUNK: usize = 4096;
const ENDPOINT_BYTES: usize = 65536;
const QUEUE_BUDGET: usize = 1 << 20;
struct Message(Vec<u8>, Vec<Object>, usize);
impl Message {
    fn charge(&self) -> usize {
        64 + self.0.len() + self.1.len() * size_of::<Object>()
    }
}
impl Drop for Message {
    fn drop(&mut self) {
        CHARGED.fetch_sub(self.charge(), Ordering::Relaxed);
    }
}
use yarixos_abi::{limits, signals};

type Queue = RefCell<VecDeque<Message>>;
pub(super) enum Local { Pty(Option<Endpoint>, bool), New(Endpoint), Bound(Vec<u8>), Connected(u64) }
#[derive(Clone)]
pub(super) struct Endpoint {
    pub local: Rc<RefCell<Option<Local>>>,
    inbox: Rc<Queue>,
    peer: Weak<Queue>,
    pub rights: u32,
    pub terminal: bool,
    pub tty: Option<Rc<yarixos_abi::PtyState>>,
    pub nonblocking: Rc<core::cell::Cell<bool>>,
}
impl Endpoint {
    pub fn terminal_io(&self, output: &Self, access: u32) -> Self {
        Self { local: Default::default(), inbox: self.inbox.clone(), peer: output.peer.clone(), rights: access, nonblocking: Default::default(), terminal: true, tty: self.tty.clone() }
    }
    pub fn pair() -> (Self, Self) {
        use yarixos_abi::rights;
        let inbox = Rc::new(Queue::default());
        let other = Rc::new(Queue::default());
        let rights = rights::BASIC | rights::READ | rights::WRITE;
        (
            Self {
                local: Default::default(),
                peer: Rc::downgrade(&other),
                inbox: inbox.clone(),
                rights,
                nonblocking: Default::default(),
                terminal: false, tty: None,
            },
            Self {
                local: Default::default(),
                peer: Rc::downgrade(&inbox),
                inbox: other,
                rights,
                nonblocking: Default::default(),
                terminal: false, tty: None,
            },
        )
    }
    pub fn related(&self, b: &Self) -> bool {
        Rc::ptr_eq(&self.inbox, &b.inbox) || self.peer.ptr_eq(&Rc::downgrade(&b.inbox))
    }
    pub fn signals(&self) -> u32 {
        let mut s = if self.inbox.borrow().is_empty() {
            0
        } else {
            signals::READABLE
        };
        if let Some(p) = self.peer.upgrade() {
            let queued = p.borrow();
            if queued.len() < limits::CHANNEL_QUEUE_MAX
                && queued.iter().map(|m| m.0.len()).sum::<usize>() <= ENDPOINT_BYTES - STREAM_CHUNK {
                s |= signals::WRITABLE;
            }
        } else {
            s |= signals::PEER_CLOSED;
        }
        s
    }
    pub fn send(&self, data: Vec<u8>, objects: Vec<Object>) -> Result<(), i64> {
        use yarixos_abi::err;
        let other = self.peer.upgrade().ok_or(err::PEER_CLOSED)?;
        // A transferred endpoint owns its inbox. Refuse ownership cycles across
        // multiple channel pairs as well as direct self-transfers.
        let mut pending: Vec<_> = objects
            .iter()
            .filter_map(|obj| match obj {
                Object::Channel(ch) => Some(ch.inbox.clone()),
                _ => None,
            })
            .collect();
        let mut visited = alloc::collections::BTreeSet::new();
        while let Some(node) = pending.pop() {
            if Rc::ptr_eq(&node, &other) {
                return Err(err::INVALID);
            }
            if visited.insert(Rc::as_ptr(&node)) {
                for msg in node.borrow().iter() {
                    for handle in &msg.1 {
                        if let Object::Channel(ch) = handle {
                            pending.push(ch.inbox.clone());
                        }
                    }
                }
            }
        }
        let mut q = other.borrow_mut();
        if q.len() >= limits::CHANNEL_QUEUE_MAX {
            return Err(err::SHOULD_WAIT);
        }
        if q.iter().map(|m| m.0.len()).sum::<usize>() + data.len() > ENDPOINT_BYTES {
            return Err(if data.len() <= STREAM_CHUNK { err::SHOULD_WAIT } else { err::LIMIT });
        }
        let charge = 64 + data.len() + objects.len() * size_of::<Object>();
        if CHARGED.load(Ordering::Relaxed) + charge > QUEUE_BUDGET {
            return Err(err::LIMIT);
        }
        CHARGED.fetch_add(charge, Ordering::Relaxed);
        q.push_back(Message(data, objects, 0));
        Ok(())
    }
    pub fn read_bytes(&self, len:usize, copy: impl Fn(&[u8])->Result<(),i64>) -> Result<usize,i64> {
        use yarixos_abi::{err,rights};
        if self.rights & rights::READ == 0 {return Err(err::ACCESS)}
        if len==0 {return Ok(0)}
        let mut q=self.inbox.borrow_mut();
        while let Some(Message(bytes,handles,offset))=q.front_mut() {
            if !handles.is_empty() {return Err(err::WRONG_TYPE)}
            let n=len.min(bytes.len()-*offset);
            copy(&bytes[*offset..*offset+n])?;
            *offset+=n;
            if *offset==bytes.len(){q.pop_front();}
            if n>0{return Ok(n)}
        }
        if self.peer.strong_count()==0 {Ok(0)} else {Err(err::SHOULD_WAIT)}
    }
    pub fn has_file(&self) -> bool {
        self.inbox.borrow().front().is_some_and(|msg| !msg.1.is_empty())
    }
    pub fn front<T>(&self, f: impl FnOnce(&[u8], &[Object]) -> Result<T, i64>) -> Result<T, i64> {
        let mut q = self.inbox.borrow_mut();
        let Message(data, handles, consumed) = q.front().ok_or(if self.peer.strong_count() == 0 {
            yarixos_abi::err::PEER_CLOSED
        } else {
            yarixos_abi::err::SHOULD_WAIT
        })?;
        let r = f(&data[*consumed..], handles)?;
        q.pop_front();
        Ok(r)
    }
}

/// A namespace entry never keeps either terminal endpoint alive.
pub(super) struct Published {
    pub number: u32,
    pub uid: u32,
    pub unlocked: bool,
    initial: Weak<RefCell<Option<Local>>>,
    master: Weak<Queue>,
    slave: Weak<Queue>,
    tty: Weak<yarixos_abi::PtyState>,
}
impl Published {
    pub fn new(master: &Endpoint, slave: &Endpoint, uid: u32) -> Option<Self> {
        let tty = master.tty.as_ref()?;
        let access = yarixos_abi::rights::BASIC | yarixos_abi::rights::READ | yarixos_abi::rights::WRITE;
        if !Rc::ptr_eq(tty, slave.tty.as_ref()?) || !master.peer.ptr_eq(&Rc::downgrade(&slave.inbox))
            || master.rights & slave.rights & access != access { return None; }
        static NEXT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);
        *master.local.borrow_mut() = Some(Local::Pty(Some(slave.clone()), false));
        Some(Self { initial: Rc::downgrade(&master.local), number: NEXT.fetch_add(1, Ordering::Relaxed), uid, unlocked: false,
            master: Rc::downgrade(&master.inbox), slave: Rc::downgrade(&slave.inbox), tty: Rc::downgrade(tty) })
    }
    pub fn live(&self) -> bool { self.master.strong_count() != 0 && self.slave.strong_count() != 0 }
    pub fn matches(&self, ch: &Endpoint) -> bool { self.master.ptr_eq(&Rc::downgrade(&ch.inbox)) }
    pub fn open(&self) -> Option<Endpoint> {
        use yarixos_abi::rights;
        let inbox = self.slave.upgrade()?;
        if let Some(initial) = self.initial.upgrade()
            && let Some(Local::Pty(slave, _)) = initial.borrow_mut().as_mut() { slave.take(); }
        Some(Endpoint { local: Default::default(), inbox, peer: self.master.clone(),
            rights: rights::BASIC | rights::READ | rights::WRITE, terminal: true,
            tty: Some(self.tty.upgrade()?), nonblocking: Default::default() })
    }
}
