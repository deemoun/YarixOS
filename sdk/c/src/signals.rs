//! Native signal dispatch. The kernel retains the interrupted register set.
use core::sync::atomic::{AtomicU32, Ordering};
static DEFERRED: AtomicU32 = AtomicU32::new(0);

fn register() {
    STATES.lock().entry(local()).or_default();
    let notify = if HANDLERS.lock()[17].handler > 1 { 1 << 17 } else { 0 };
    let _ = yarixos_rt::fs::raw::identity(yarixos_abi::identity::SIGNAL_ENTRY,
        trampoline as *const () as u64, notify);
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

const MASK: u32 = (1 << 3) | (1 << 14) | (1 << 21) | (1 << 22) | (1 << 1) | (1 << 2) | (1 << 10) | (1 << 12) | (1 << 15) | (1 << 18) | (1 << 13) | (1 << 17) | (1 << 20) | (1 << 28);
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Action {
    handler: usize,
    mask: u32,
    flags: i32,
}
const DEFAULT: Action = Action { handler: 0, mask: 0, flags: 0 };
static HANDLERS: Mutex<[Action; 29]> = Mutex::new([DEFAULT; 29]);
#[derive(Default)]
struct State {
    blocked: u32,
    pending: u32,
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
    if !matches!(sig, 1 | 2 | 3 | 10 | 12 | 13 | 14 | 15 | 17 | 18 | 20 | 21 | 22 | 28)
        || new.is_some_and(|a| a.handler == usize::MAX || a.flags & !15 != 0)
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
            }
        }
    }
    drop(actions);
    if new.is_some() { register(); }
    drain();
    0
}

pub(super) fn deliver(sig: i32) {
    let mut actions = HANDLERS.lock();
    let Action { handler, mask, flags } = actions[sig as usize];
    if handler == 1 || (matches!(sig, 17 | 28) && handler == 0) {
        return;
    }
    let bit = 1 << sig;
    let saved;
    let mut top = 0;
    {
        let mut states = STATES.lock();
        let state = states.entry(local()).or_default();
        if state.blocked & bit != 0 {
            state.pending |= bit;
            return;
        }
        // SIGCONT resumes a stopped task even when delivery is blocked.
        // Only drop its default action once it is actually deliverable.
        if sig == 18 && handler == 0 { return; }
        if flags & 8 != 0 && state.alt.size != 0 && state.alt.flags == 0 {
            top = (state.alt.base + state.alt.size) & !15;
            state.alt.flags = 1;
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
    // SAFETY: signal() takes a C function pointer or the two sentinels handled above.
    let call: extern "C" fn(i32) = unsafe { core::mem::transmute(handler) };
    if top == 0 {
        call(sig);
    } else {
        // SAFETY: sigaltstack requires a live writable stack. Preserve the old
        // SP in a callee-saved register and restore it before leaving asm.
        unsafe {
            #[cfg(target_arch = "aarch64")]
            core::arch::asm!("mov x20, sp", "mov sp, {top}", "blr {func}", "mov sp, x20",
                top = in(reg) top, func = in(reg) call, in("w0") sig, out("x20") _, clobber_abi("C"));
            #[cfg(target_arch = "x86_64")]
            core::arch::asm!("mov r12, rsp", "mov rsp, {top}", "call {func}", "mov rsp, r12",
                top = in(reg) top, func = in(reg) call, in("edi") sig, out("r12") _, clobber_abi("C"));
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
    states.entry(local()).or_default().pending = 0;
    DEFERRED.store(0, Ordering::Release);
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
    if !(1..=28).contains(&sig) { return 0; }
    let mut states = STATES.lock();
    let Some(state) = states.get_mut(&owner) else { return 0 };
    let bit = 1 << sig;
    if state.blocked & bit == 0 && state.sleeper.is_none() { return 0; }
    let queued = state.pending & bit != 0;
    state.pending |= bit;
    if state.blocked & bit == 0 && let Some(word) = &state.sleeper {
        word.store(1,Ordering::Release);
        let _ = yarixos_rt::sys::futex_wake(word.as_ptr(),1);
    }
    if queued { 2 } else { 1 }
}

pub(super) fn sleep_until(deadline: u64) -> bool {
    let word = alloc::sync::Arc::new(AtomicU32::new(0));
    STATES.lock().entry(local()).or_default().sleeper = Some(word.clone());
    while word.load(Ordering::Acquire) == 0 && yarixos_rt::time::Instant::now().as_nanos() < deadline {
        match yarixos_rt::sys::futex_wait(word.as_ptr(),0,deadline) {
            // A stop/continue cycle can end a futex wait before its deadline.
            Ok(_) | Err(yarixos_rt::Error::SHOULD_WAIT | yarixos_rt::Error::TIMED_OUT) => (),
            Err(_) => break,
        }
    }
    STATES.lock().entry(local()).or_default().sleeper = None;
    let interrupted = word.load(Ordering::Acquire) != 0;
    if interrupted { update(0,0); }
    interrupted
}
