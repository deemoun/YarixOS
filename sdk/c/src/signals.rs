//! Native signal dispatch. The kernel retains the interrupted register set.
use core::sync::atomic::{AtomicU32, Ordering};
static DEFERRED: AtomicU32 = AtomicU32::new(0);

fn register() {
    STATES.lock().entry(local()).or_default();
    let _ = yarixos_rt::fs::raw::identity(yarixos_abi::identity::SIGNAL_ENTRY,
        trampoline as *const () as u64, 0);
}

extern "C" fn trampoline(sig: i32) -> ! {
    // Avoid reentering either signal-state mutex if interrupted inside libc.
    if HANDLERS.try_lock().is_some() && STATES.try_lock().is_some() {
        deliver(sig);
    } else {
        DEFERRED.fetch_or(1 << sig, Ordering::Release);
    }
    let _ = yarixos_rt::fs::raw::identity(yarixos_abi::identity::SIGNAL_RETURN, 0, 0);
    yarixos_rt::process::exit(127)
}

fn drain() {
    let mut bits = DEFERRED.swap(0, Ordering::Acquire);
    while bits != 0 {
        deliver(bits.trailing_zeros() as i32);
        bits &= bits - 1;
    }
}

use super::finish;
use alloc::collections::BTreeMap;
use yarixos_rt::sync::Mutex;

const MASK: u32 = (1 << 1) | (1 << 2) | (1 << 10) | (1 << 12) | (1 << 15) | (1 << 18);
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Action {
    handler: usize,
    mask: u32,
    flags: i32,
}
const DEFAULT: Action = Action { handler: 0, mask: 0, flags: 0 };
static HANDLERS: Mutex<[Action; 19]> = Mutex::new([DEFAULT; 19]);
#[derive(Default)]
struct State {
    blocked: u32,
    pending: u32,
}
static STATES: Mutex<BTreeMap<usize, State>> = Mutex::new(BTreeMap::new());
fn local() -> usize {
    super::__yarix_errno() as usize
}
pub(super) fn exec_state() -> usize {
    let mut state = mask() as usize;
    for (sig, action) in HANDLERS.lock().iter().enumerate() {
        if action.handler == 1 { state |= 1 << (sig + 32); }
    }
    state
}

pub(super) fn restore_exec(state: usize) {
    if state == 0 { return; }
    inherit(state as u32 & MASK);
    for (sig, action) in HANDLERS.lock().iter_mut().enumerate() {
        if state & (1 << (sig + 32)) != 0 && MASK & (1 << sig) != 0 {
            action.handler = 1;
        }
    }
    register();
}

pub(super) fn mask() -> u32 {
    STATES.lock().get(&local()).map_or(0, |s| s.blocked)
}
pub(super) fn inherit(bits: u32) {
    if bits != 0 {
        STATES.lock().entry(local()).or_default().blocked = bits;
    }
}
pub(super) fn cleanup() {
    STATES.lock().remove(&local());
}

#[unsafe(no_mangle)]
extern "C" fn signal(sig: i32, handler: usize) -> usize {
    let mut old = DEFAULT;
    if sigaction(sig, Some(&Action { handler, ..DEFAULT }), Some(&mut old)) == 0 {
        old.handler
    } else {
        usize::MAX
    }
}

#[unsafe(no_mangle)]
extern "C" fn sigpending(out: Option<&mut u32>) -> i32 {
    let Some(out) = out else { return finish(Err(14)) as i32 };
    *out = STATES.lock().get(&local()).map_or(0, |s| s.pending);
    0
}

#[unsafe(no_mangle)]
extern "C" fn sigaction(sig: i32, new: Option<&Action>, old: Option<&mut Action>) -> i32 {
    if !matches!(sig, 1 | 2 | 10 | 12 | 15 | 18)
        || new.is_some_and(|a| a.handler == usize::MAX || a.flags & !3 != 0)
    {
        return finish(Err(22)) as i32;
    }
    if new.is_some() { register(); }
    let mut actions = HANDLERS.lock();
    if let Some(out) = old { *out = actions[sig as usize]; }
    if let Some(a) = new {
        actions[sig as usize] = *a;
        if a.handler == 1 {
            for state in STATES.lock().values_mut() {
                state.pending &= !(1 << sig);
            }
        }
    }
    drop(actions);
    drain();
    0
}

pub(super) fn deliver(sig: i32) {
    let mut actions = HANDLERS.lock();
    let Action { handler, mask, flags } = actions[sig as usize];
    if handler == 1 || (sig == 18 && handler == 0) {
        return;
    }
    let bit = 1 << sig;
    let saved;
    {
        let mut states = STATES.lock();
        let state = states.entry(local()).or_default();
        if state.blocked & bit != 0 {
            state.pending |= bit;
            return;
        }
        saved = state.blocked;
        state.blocked |= (mask & MASK) | if flags & 1 == 0 { bit } else { 0 };
        if flags & 2 != 0 { actions[sig as usize] = DEFAULT; }
    }
    drop(actions);
    if handler == 0 {
        yarixos_rt::process::exit(-(sig as i64));
    }
    // SAFETY: signal() takes a C function pointer or the two sentinels handled above.
    let call: extern "C" fn(i32) = unsafe { core::mem::transmute(handler) };
    call(sig);
    update(2, saved);
}

fn update(how: i32, bits: u32) {
    let mut states = STATES.lock();
    let state = states.entry(local()).or_default();
    state.blocked = match how {
        0 => state.blocked | bits,
        1 => state.blocked & !bits,
        _ => bits,
    };
    let mut ready = state.pending & !state.blocked;
    state.pending &= !ready;
    drop(states);
    while ready != 0 {
        deliver(ready.trailing_zeros() as i32);
        ready &= ready - 1;
    }
}
#[unsafe(no_mangle)]
extern "C" fn yarix_sigmask(how: i32, set: Option<&u32>, old: Option<&mut u32>) -> i32 {
    if set.is_some() && !(0..=2).contains(&how) {
        return 22;
    }
    if let Some(out) = old {
        *out = mask();
    }
    if let Some(&bits) = set {
        register();
        update(how, bits & MASK);
        drain();
    }
    0
}
