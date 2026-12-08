//! On-demand, metadata-only file activity. A full observer queue drops events.
use crate::{
    object::{
        Error, KResult,
        channel::{Channel, Message},
    },
    sync::Mutex,
};
use alloc::{format, sync::Arc, vec::Vec};
use core::{
    fmt::Write,
    sync::atomic::{AtomicBool, Ordering},
};

struct Session {
    sender: Arc<Channel>,
    observer: u64,
    dropped: u64,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn subscribe(observer: u64) -> KResult<Arc<Channel>> {
    let mut session = SESSION.lock();
    if session.as_ref().is_some_and(|s| !s.sender.peer_closed()) {
        return Err(Error::BUSY);
    }
    let (sender, receiver) = Channel::create();
    *session = Some(Session {
        sender,
        observer,
        dropped: 0,
    });
    ACTIVE.store(true, Ordering::Release);
    Ok(receiver)
}

pub fn note(op: &str, path: &str, bytes: Option<u64>, destination: Option<&str>) {
    if !ACTIVE.load(Ordering::Acquire) || path.is_empty() {
        return;
    }
    let mut slot = SESSION.lock();
    let Some(s) = slot.as_mut() else { return };
    if s.sender.peer_closed() {
        *slot = None;
        ACTIVE.store(false, Ordering::Release);
        return;
    }
    let p = crate::proc::current();
    if p.pid() == s.observer {
        return;
    }
    let mut line = format!(
        "{}\t{}\t{}\t{op}\t",
        s.dropped,
        crate::time::now_ns() / 1_000_000,
        p.pid()
    );
    if let Some(n) = bytes {
        let _ = write!(line, "{n}");
    } else {
        line.push('-');
    }
    let _ = write!(
        line,
        "\t{}\t{}",
        p.name().escape_debug(),
        path.escape_debug()
    );
    if let Some(to) = destination {
        let _ = write!(line, " -> {}", to.escape_debug());
    }
    let ok = Message::new(line.into_bytes(), Vec::new(), None)
        .is_ok_and(|msg| s.sender.write(msg).is_ok());
    s.dropped = if ok { 0 } else { s.dropped.saturating_add(1) };
}
