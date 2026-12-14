//! Native signal dispatch. The kernel retains the interrupted register set.
use core::sync::atomic::{AtomicU32, Ordering};
static DEFERRED: AtomicU32 = AtomicU32::new(0);
// Never wait for a lock from the trampoline. A standard signal retains the
// first sender until the pending bit is consumed.
static DEFERRED_INFO: [Mutex<Option<Sender>>; 32] = [const { Mutex::new(None) }; 32];

pub(super) fn register() {
    STATES.lock().entry(local()).or_default();
    let notify = if HANDLERS.lock()[17].handler > 1 { 1 << 17 } else { 0 };
    let _ = yarixos_rt::fs::raw::identity(yarixos_abi::identity::SIGNAL_ENTRY,
        trampoline as *const () as u64, notify);
}

extern "C" fn trampoline(sig: i32, pid: i32, uid: u32, value: usize, queued: usize) -> ! {
    let sender = Sender { pid, uid, value, queued: queued == 1 };
    // Avoid reentering either signal-state mutex if interrupted inside libc.
    if HANDLERS.try_lock().is_some() && STATES.try_lock().is_some() {
        dispatch(sig, Some(sender));
    } else {
        if let Some(mut slot) = DEFERRED_INFO[sig as usize].try_lock() {
            slot.get_or_insert(sender);
        }
        DEFERRED.fetch_or(1 << sig, Ordering::Release);
    }
    let _ = yarixos_rt::fs::raw::identity(yarixos_abi::identity::SIGNAL_RETURN, 0, 0);
    yarixos_rt::process::exit(127)
}

fn drain() {
    let mut bits = DEFERRED.swap(0, Ordering::Acquire);
    while bits != 0 {
        let sig = bits.trailing_zeros() as usize;
        let sender = DEFERRED_INFO[sig].lock().take();
        dispatch(sig as i32, sender);
        bits &= bits - 1;
    }
}

use super::finish;
use alloc::collections::BTreeMap;
use yarixos_rt::sync::Mutex;

const MASK: u32 = 0xfffe_fffe & !(1 << 9 | 1 << 19);
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Action {
    handler: usize,
    mask: u32,
    flags: i32,
}
const DEFAULT: Action = Action { handler: 0, mask: 0, flags: 0 };
static HANDLERS: Mutex<[Action; 32]> = Mutex::new([DEFAULT; 32]);
#[derive(Default)]
struct State {
    blocked: u32,
    pending: u32,
    payload: [Option<Sender>; 32],
    waiting: u32,
    restart: bool,
    sleeper: Option<alloc::sync::Arc<AtomicU32>>,
    alt: AltStack,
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
    if !matches!(sig, 1..=8 | 10..=15 | 17..=18 | 20..=31)
        || new.is_some_and(|a| a.handler == usize::MAX || a.flags & !31 != 0)
    {
        return finish(Err(22)) as i32;
    }
    let mut actions = HANDLERS.lock();
    if let Some(out) = old { *out = actions[sig as usize]; }
    if let Some(a) = new {
        actions[sig as usize] = *a;
        if a.handler == 1 {
            for state in STATES.lock().values_mut() {
                state.pending &= !(1 << sig);
                state.payload[sig as usize] = None;
            }
        }
    }
    drop(actions);
    if new.is_some() { register(); }
    drain();
    0
}

#[derive(Clone, Copy, Default)]
struct Sender { pid: i32, uid: u32, value: usize, queued: bool }

#[repr(C)]
struct Info {
    signo: i32, error: i32, code: i32, pid: i32, uid: u32, status: i32,
    value: usize, addr: usize, band: i64,
}

#[unsafe(no_mangle)]
extern "C" fn sigqueue(pid: i32, sig: i32, value: usize) -> i32 {
    if pid <= 0 || !matches!(sig, 0..=15 | 17..=31) { return finish(Err(22)) as i32; }
    if sig == 0 || matches!(sig,9|19) { return super::paths::kill(pid,sig); }
    if pid != super::paths::getpid() {
        return finish(yarixos_rt::fs::raw::identity(yarixos_abi::identity::SIGNAL_QUEUE,
            (pid as u64) << 8 | sig as u64, value as u64)
            .map(|_| 0).map_err(|e| if e == yarixos_rt::Error::NOT_FOUND { 3 } else { super::errno(e) })) as i32;
    }
    dispatch(sig, Some(Sender { pid, uid: super::paths::yarix_uid(), value, queued: true }));
    0
}

pub(super) fn deliver(sig: i32) {
    dispatch(sig, Some(Sender { pid: super::paths::getpid(), uid: super::paths::yarix_uid(),
        ..Sender::default() }));
}

fn dispatch(sig: i32, value: Option<Sender>) {
    let mut actions = HANDLERS.lock();
    let Action { handler, mask, flags } = actions[sig as usize];
    if handler == 1 || (matches!(sig, 17 | 23 | 28) && handler == 0) {
        return;
    }
    let bit = 1 << sig;
    let saved;
    let payload;
    let mut top = 0;
    {
        let mut states = STATES.lock();
        let state = states.entry(local()).or_default();
        if (state.blocked | state.waiting) & bit != 0 {
            if state.pending & bit == 0 { state.payload[sig as usize] = value; }
            state.pending |= bit;
            if state.waiting & bit != 0 && let Some(word) = &state.sleeper {
                word.store(1, Ordering::Release);
                let _ = yarixos_rt::sys::futex_wake(word.as_ptr(),1);
            }
            return;
        }
        // SIGCONT resumes a stopped task even when delivery is blocked.
        // Only drop its default action once it is actually deliverable.
        if sig == 18 && handler == 0 { return; }
        if flags & 8 != 0 && state.alt.size != 0 && state.alt.flags == 0 {
            top = (state.alt.base + state.alt.size) & !15;
            state.alt.flags = 1;
        }
        payload = value.or(state.payload[sig as usize].take());
        if let Some(word) = &state.sleeper {
            word.store(1, Ordering::Release);
        }
        saved = state.blocked;
        state.blocked |= (mask & MASK) | if flags & 1 == 0 { bit } else { 0 };
        if flags & 2 != 0 { actions[sig as usize] = DEFAULT; }
    }
    drop(actions);
    if matches!(sig, 20..=22) && handler == 0 {
        let _ = super::paths::kill(super::paths::getpid(), 19);
        update(2, saved);
        return;
    }
    if handler == 0 {
        yarixos_rt::process::exit(-(sig as i64));
    }
    let sender = payload.unwrap_or_default();
    let mut info = Info { signo: sig, error: 0, code: if sender.queued { -1 } else { 0 },
        pid: sender.pid, uid: sender.uid, status: 0, value: sender.value, addr: 0, band: 0 };
    let call = handler;
    if top == 0 {
        if flags & 16 != 0 {
            // SAFETY: SA_SIGINFO selects the three-argument C union member.
            let f: extern "C" fn(i32, *mut Info, usize) = unsafe { core::mem::transmute(call) };
            f(sig, &mut info, 0);
        } else {
            // SAFETY: ordinary handlers use the single-argument C ABI.
            let f: extern "C" fn(i32) = unsafe { core::mem::transmute(call) };
            f(sig);
        }
    } else {
        // SAFETY: sigaltstack requires a live writable stack. Preserve the old
        // SP in a callee-saved register and restore it before leaving asm.
        unsafe {
            #[cfg(target_arch = "aarch64")]
            core::arch::asm!("mov x20, sp", "mov sp, {top}", "blr {func}", "mov sp, x20",
                top = in(reg) top, func = in(reg) call, in("w0") sig, in("x1") &mut info, in("x2") 0usize, out("x20") _, clobber_abi("C"));
            #[cfg(target_arch = "x86_64")]
            core::arch::asm!("mov r12, rsp", "mov rsp, {top}", "call {func}", "mov rsp, r12",
                top = in(reg) top, func = in(reg) call, in("edi") sig, in("rsi") &mut info, in("rdx") 0usize, out("r12") _, clobber_abi("C"));
        }
        STATES.lock().entry(local()).or_default().alt.flags = 0;
    }
    STATES.lock().entry(local()).or_default().restart = flags & 4 != 0;
    update(2, saved);
}

/// Retry only a zero-progress EINTR with a restartable handler on this thread.
pub(super) fn restartable<T>(mut operation: impl FnMut() -> Result<T, i32>) -> Result<T, i32> {
    loop {
        if let Some(state) = STATES.lock().get_mut(&local()) { state.restart = false; }
        let result = operation();
        if !matches!(result, Err(4)) || !STATES.lock().get(&local()).is_some_and(|s| s.restart) {
            return result;
        }
    }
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
        dispatch(ready.trailing_zeros() as i32, None);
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
        if how != 0 {
            let releasing = mask() & if how == 1 { bits } else { !bits };
            if releasing != 0 {
                unsafe extern "C" {
                    fn yarix_timer_before_unblock(owner: usize, bits: u32);
                }
                // SAFETY: only scalar values are passed. No state lock is held.
                unsafe { yarix_timer_before_unblock(local(), releasing) };
            }
        }
        update(how, bits & MASK);
        drain();
    }
    0
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct AltStack {
    base: usize,
    flags: i32,
    size: usize,
}

pub(super) fn snapshot() -> Result<u64, i32> {
    let _actions = HANDLERS.try_lock().ok_or(11)?;
    let _states = STATES.try_lock().ok_or(11)?;
    super::mapping::snapshot()
}

pub(super) fn after_fork() {
    let mut states = STATES.lock();
    states.retain(|key, _| *key == local());
    let state = states.entry(local()).or_default();
    state.pending = 0;
    state.waiting = 0;
    state.sleeper = None;
    state.payload.fill(None);
    let mut pending = DEFERRED.swap(0, Ordering::Acquire);
    while pending != 0 {
        if let Some(mut slot) = DEFERRED_INFO[pending.trailing_zeros() as usize].try_lock() {
            *slot = None;
        }
        pending &= pending - 1;
    }
}

#[unsafe(no_mangle)]
extern "C" fn sigaltstack(new: Option<&AltStack>, old: Option<&mut AltStack>) -> i32 {
    finish((|| {
        let mut states = STATES.lock();
        let alt = &mut states.entry(local()).or_default().alt;
        let previous = *alt;
        if let Some(stack) = new {
            if alt.flags == 1 { return Err(1); }
            *alt = match stack.flags {
                2 => AltStack::default(),
                0 if stack.size < 8192 => return Err(12),
                0 if stack.base != 0 && stack.base.checked_add(stack.size).is_some() => *stack,
                _ => return Err(22),
            };
        }
        if let Some(out) = old {
            *out = previous;
            if out.size == 0 { out.flags = 2; }
        }
        Ok(0)
    })()) as i32
}

// 0 dispatch now, 1 queued, 2 coalesced behind an undelivered signal.
#[unsafe(no_mangle)]
extern "C" fn yarix_timer_queue(owner: usize, sig: i32) -> i32 {
    if !(1..=31).contains(&sig) { return 0; }
    let mut states = STATES.lock();
    let Some(state) = states.get_mut(&owner) else { return 0 };
    let bit = 1 << sig;
    if state.blocked & bit == 0 && state.sleeper.is_none() { return 0; }
    let queued = state.pending & bit != 0;
    state.pending |= bit;
    if (state.blocked & bit == 0 || state.waiting & bit != 0) && let Some(word) = &state.sleeper {
        word.store(1,Ordering::Release);
        let _ = yarixos_rt::sys::futex_wake(word.as_ptr(),1);
    }
    if queued { 2 } else { 1 }
}

// Opt into interruption for signal waits only. Mutex futex waits must not
// return early just because a handler is about to run.
fn wait_signal(word: &AtomicU32, deadline: u64) -> i64 {
    yarixos_rt::sys::syscall(yarixos_abi::sys::FUTEX_WAIT,
        [word.as_ptr() as u64, 0, deadline, 1, 0, 0])
}

pub(super) fn sleep_until(deadline: u64) -> bool {
    sleep_masked(deadline, None)
}

fn sleep_masked(deadline: u64, temporary: Option<u32>) -> bool {
    let word = alloc::sync::Arc::new(AtomicU32::new(0));
    let saved = mask();
    STATES.lock().entry(local()).or_default().sleeper = Some(word.clone());
    if let Some(bits) = temporary { update(2,bits & MASK); }
    while word.load(Ordering::Acquire) == 0 && yarixos_rt::time::Instant::now().as_nanos() < deadline {
        drain();
        let rc = wait_signal(&word,deadline);
        drain();
        // A stopped PC task can be resumed before its original deadline.
        if rc < 0 && rc != -yarixos_abi::err::CANCELED && rc != -yarixos_abi::err::SHOULD_WAIT
            && rc != -yarixos_abi::err::TIMED_OUT {
            break;
        }
    }
    STATES.lock().entry(local()).or_default().sleeper = None;
    let interrupted = word.load(Ordering::Acquire) != 0;
    if interrupted { update(0,0); }
    if temporary.is_some() { update(2,saved); }
    interrupted
}

#[unsafe(no_mangle)]
extern "C" fn sigsuspend(set: &u32) -> i32 {
    register();
    sleep_masked(u64::MAX, Some(*set));
    finish(Err(4)) as i32
}

#[unsafe(no_mangle)]
extern "C" fn pause() -> i32 {
    sigsuspend(&mask())
}

fn wait_pending(bits: u32, deadline: u64, out: Option<&mut Info>) -> Result<i32,i32> {
    let bits = bits & MASK;
    if bits == 0 { return Err(22); }
    register();
    let word = alloc::sync::Arc::new(AtomicU32::new(0));
    let mut error = 0;
    loop {
        drain();
        let expired = yarixos_rt::time::Instant::now().as_nanos() >= deadline;
        {
            let mut states = STATES.lock();
            let state = states.entry(local()).or_default();
            let ready = state.pending & bits;
            if ready != 0 || error != 0 || expired {
                state.waiting = 0;
                state.sleeper = None;
                if ready == 0 { return Err(if error == 0 { 11 } else { error }); }
                let sig = ready.trailing_zeros() as i32;
                state.pending &= !(1 << sig);
                let sender = state.payload[sig as usize].take().unwrap_or_default();
                if let Some(info) = out {
                    *info = Info { signo: sig, error: 0, code: if sender.queued { -1 } else { 0 },
                        pid: sender.pid, uid: sender.uid, status: 0, value: sender.value, addr: 0, band: 0 };
                }
                return Ok(sig);
            }
            word.store(0,Ordering::Release);
            state.waiting = bits;
            state.sleeper = Some(word.clone());
        }
        drain();
        let rc = wait_signal(&word,deadline);
        drain();
        if rc == -yarixos_abi::err::TIMED_OUT { error = 11; }
        else if word.load(Ordering::Acquire) != 0 ||
            (rc < 0 && rc != -yarixos_abi::err::CANCELED && rc != -yarixos_abi::err::SHOULD_WAIT) {
            error = 4;
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn sigwait(set: &u32, out: &mut i32) -> i32 {
    match wait_pending(*set,u64::MAX,None) {
        Ok(sig) => { *out = sig; 0 }
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
extern "C" fn sigwaitinfo(set: &u32, info: Option<&mut Info>) -> i32 {
    sigtimedwait(set,info,None)
}

#[unsafe(no_mangle)]
extern "C" fn sigtimedwait(set: &u32, info: Option<&mut Info>, timeout: Option<&[i64;2]>) -> i32 {
    let deadline = match timeout {
        None => u64::MAX,
        Some(&[s,n]) if s >= 0 && (0..1_000_000_000).contains(&n) =>
            yarixos_rt::time::Instant::now().as_nanos().saturating_add(
                (s as u64).saturating_mul(1_000_000_000)).saturating_add(n as u64),
        _ => return finish(Err(22)) as i32,
    };
    finish(wait_pending(*set,deadline,info).map(i64::from)) as i32
}
