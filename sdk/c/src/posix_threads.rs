//! Joinable C workers. Keep the native handle until exactly one join or detach.
use alloc::collections::BTreeMap;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
static FINISHED: AtomicU32 = AtomicU32::new(0);
use yarixos_rt::{sync::Mutex, thread};

#[derive(Default)]
struct Cancellation {
    cleanup: alloc::vec::Vec<(extern "C" fn(usize), usize)>,
    condition: usize,
    semaphore: bool,
    tid: u64,
    asynchronous: bool,
    pending: bool,
    disabled: bool,
    exit: Option<thread::ThreadExit<usize>>,
}
static CANCEL: Mutex<BTreeMap<usize, Cancellation>> = Mutex::new(BTreeMap::new());

// Do not inherit runtime mutexes owned by a vanished sibling. Contention
// returns EAGAIN instead of introducing a new blocking lock order.
pub(super) fn snapshot() -> Result<u64, i32> {
    let local = super::__yarix_errno() as usize;
    let mut workers = WORKERS.try_lock().ok_or(11)?;
    let mut ids = IDENTITIES.try_lock().ok_or(11)?;
    let mut cancel = CANCEL.try_lock().ok_or(11)?;
    let _keys = KEYS.try_lock().ok_or(11)?;
    let h = super::signals::snapshot()?;
    if h == 0 {
        ids.retain(|&key, _| key == local);
        let id = ids.get(&local).copied().unwrap_or(local);
        cancel.retain(|&key, _| key == id);
        if let Some(c) = cancel.get_mut(&id) { c.tid = native_tid(); }
        workers.clear();
    }
    Ok(h)
}

static NEXT: AtomicUsize = AtomicUsize::new(1);
static WORKERS: Mutex<BTreeMap<usize, thread::JoinHandle<usize>>> = Mutex::new(BTreeMap::new());
static IDENTITIES: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_self() -> usize {
    let local = super::__yarix_errno() as usize;
    IDENTITIES.lock().get(&local).copied().unwrap_or(local)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_pthread_create(
    output: &mut usize,
    entry: extern "C" fn(*mut c_void) -> *mut c_void,
    argument: usize,
    stack: usize,
    detached: bool,
) -> i32 {
    yarix_create_scheduled(output,entry,argument,stack,detached,u64::MAX)
}

#[unsafe(no_mangle)]
extern "C" fn yarix_create_scheduled(
    output: &mut usize,
    entry: extern "C" fn(*mut c_void) -> *mut c_void,
    argument: usize,
    stack: usize,
    detached: bool,
    requested: u64,
) -> i32 {
    let schedule = if requested == u64::MAX {
        match yarixos_rt::fs::raw::identity(yarixos_abi::identity::SCHED_GET,0,0) {
            Ok(mode) => mode,
            Err(e) => return super::errno(e),
        }
    } else { requested };
    if !yarixos_abi::identity::valid_schedule(schedule) { return 22; }
    if schedule != 0 && super::paths::yarix_uid() != 0 { return 1; }
    let id = NEXT.fetch_add(4, Ordering::Relaxed) | (usize::from(detached) << 1);
    let mut builder = thread::Builder::new();
    if stack != 0 {
        if stack > isize::MAX as usize {
            return 22;
        }
        builder = builder.stack_size(stack);
    }
    // A worker may detach itself immediately upon entry.
    let mask = super::signals::mask();
    let caller = yarix_pthread_self();
    let tid = native_tid();
    let mut workers = WORKERS.lock();
    CANCEL.lock().entry(caller).or_default().tid = tid;
    CANCEL.lock().insert(id, Cancellation::default());
    // Publish thread identity and scheduling outcome before pthread_create
    // returns. The child never takes WORKERS during initialization.
    let ready = alloc::sync::Arc::new(AtomicU32::new(0));
    let started = ready.clone();
    match builder.spawn_with_exit(move |exit| {
        let tid = native_tid();
        {
            let mut map = CANCEL.lock();
            let state = map.get_mut(&id).unwrap();
            state.exit = Some(exit);
            state.tid = tid;
        }
        let local = super::__yarix_errno() as usize;
        IDENTITIES.lock().insert(local, id);
        super::signals::inherit(mask);
        let failed = schedule != 0 && yarix_sched_target(true,schedule,0) < 0;
        started.store(if failed { 2 } else { 1 }, Ordering::Release);
        let _ = yarixos_rt::sys::futex_wake(started.as_ptr(),1);
        drop(started);
        // Wait until the creator publishes the handle and releases WORKERS.
        // Otherwise a fork at worker entry can spuriously fail its snapshot.
        drop(WORKERS.lock());
        if failed { finish_worker(id,0); }
        let value = entry(argument as *mut c_void) as usize;
        finish_worker(id, value)
    }) {
        Ok(handle) => {
            while ready.load(Ordering::Acquire) == 0 {
                let _ = yarixos_rt::sys::futex_wait(ready.as_ptr(),0,yarixos_abi::DEADLINE_INFINITE);
            }
            if ready.load(Ordering::Acquire) != 1 { return 1; }
            if !detached {
                workers.insert(id, handle);
            }
            *output = id;
            0
        }
        Err(error) => {
            CANCEL.lock().remove(&id);
            super::errno(error)
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_cleanup_push(callback: extern "C" fn(usize), arg: usize) {
    let id = yarix_pthread_self();
    CANCEL.lock().entry(id).or_default().cleanup.push((callback, arg));
}

#[unsafe(no_mangle)]
extern "C" fn yarix_cleanup_pop(run: i32) {
    let id = yarix_pthread_self();
    let item = CANCEL.lock().get_mut(&id).and_then(|c| c.cleanup.pop());
    if let Some((callback, arg)) = item.filter(|_| run != 0) {
        callback(arg);
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_exit(value: usize) -> ! {
    let id = yarix_pthread_self();
    loop {
        let item = CANCEL.lock().get_mut(&id).and_then(|c| {
            c.disabled = true;
            c.cleanup.pop()
        });
        let Some((callback, arg)) = item else { break };
        callback(arg);
    }
    if id & 1 == 0 {
        destroy_thread_values(id);
        CANCEL.lock().remove(&id);
        #[cfg(target_arch = "aarch64")]
        yarixos_rt::sys::thread_exit(0, 0, 0);
        // The PC process leader owns the address space. Keep it parked
        // until every C worker (including detached ones) finishes cleanup.
        #[cfg(target_arch = "x86_64")]
        loop {
            let seq = FINISHED.load(Ordering::Acquire);
            if !CANCEL.lock().keys().any(|key| key & 1 != 0) {
                yarixos_rt::process::exit(0);
            }
            let _ = yarixos_rt::sys::futex_wait(FINISHED.as_ptr(), seq, yarixos_abi::DEADLINE_INFINITE);
        }
    }
    finish_worker(id, value)
}

fn finish_worker(id: usize, value: usize) -> ! {
    let exit = {
        let mut map = CANCEL.lock();
        let state = map.get_mut(&id).unwrap();
        state.disabled = true;
        state.exit.take().unwrap()
    };
    destroy_thread_values(id);
    super::dynamic::clear_error();
    super::signals::cleanup();
    IDENTITIES.lock().remove(&(super::__yarix_errno() as usize));
    CANCEL.lock().remove(&id);
    FINISHED.fetch_add(1, Ordering::Release);
    let _ = yarixos_rt::sys::futex_wake(FINISHED.as_ptr(), i32::MAX as u32);
    // SAFETY: this function is only reached with the current worker's own ID.
    unsafe { exit.finish(value) }
}

fn native_tid() -> u64 {
    yarixos_rt::fs::raw::identity(yarixos_abi::identity::CALLER_TID,0,0).unwrap_or(0)
}

#[unsafe(no_mangle)]
extern "C" fn pthread_kill(id: usize, signal: i32) -> i32 {
    if !matches!(signal,0..=15 | 17..=31) { return 22; }
    if id == yarix_pthread_self() {
        return if super::paths::kill(super::paths::getpid(),signal) == 0 { 0 } else { 22 };
    }
    let Some(tid) = CANCEL.lock().get(&id).map(|c| c.tid).filter(|t| *t != 0) else { return 3; };
    if matches!(signal,9|19) {
        return if super::paths::kill(super::paths::getpid(),signal) == 0 { 0 } else { 1 };
    }
    if signal != 0 { super::signals::register(); }
    match yarixos_rt::fs::raw::identity(yarixos_abi::identity::THREAD_SIGNAL,tid,signal as u64) {
        Ok(_) => 0,
        Err(yarixos_rt::Error::NOT_FOUND) => 3,
        Err(e) => super::errno(e),
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_cancel(id: usize) -> i32 {
    let mut map = CANCEL.lock();
    let Some(c) = map.get_mut(&id) else { return 3 };
    if c.pending { return 0; }
    c.pending = true;
    if c.asynchronous && !c.disabled && c.condition == 0 {
        let tid = c.tid;
        drop(map);
        if id == yarix_pthread_self() { cancel_now(); }
        return yarixos_rt::fs::raw::identity(yarixos_abi::identity::CANCEL_THREAD, tid,
            cancel_now as *const () as u64).map_or_else(super::errno, |_| 0);
    }
    if !c.disabled && c.condition != 0 {
        let word = c.condition as *const core::sync::atomic::AtomicU32;
        // SAFETY: registration holds the caller's live condition word until
        // unregister takes this same lock. A changed sequence prevents a
        // missed wake if the target has not entered futex_wait yet.
        unsafe {
            if c.semaphore {
                (*word).fetch_xor(1 << 31, Ordering::Release);
            } else {
                (*word).fetch_add(2, Ordering::Release);
            }
        }
        let _ = yarixos_rt::sys::futex_wake(word.cast(), i32::MAX as u32);
    }
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_cancel_condition(address: usize) -> bool {
    register_wait(address, false)
}

#[unsafe(no_mangle)]
extern "C" fn yarix_cancel_semaphore(address: usize) -> bool {
    register_wait(address, true)
}

fn register_wait(address: usize, semaphore: bool) -> bool {
    let id = yarix_pthread_self();
    let mut map = CANCEL.lock();
    let state = map.entry(id).or_default();
    state.condition = address;
    state.semaphore = semaphore;
    state.pending && !state.disabled
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_setcancelstate(state: i32, old: Option<&mut i32>) -> i32 {
    if !matches!(state, 0 | 1) { return 22; }
    let id = yarix_pthread_self();
    let mut map = CANCEL.lock();
    let c = map.entry(id).or_default();
    if let Some(previous) = old { *previous = c.disabled as i32; }
    c.disabled = state == 1;
    let ready = !c.disabled && c.asynchronous && c.pending;
    drop(map);
    if ready { cancel_now(); }
    0
}

extern "C" fn cancel_now() -> ! {
    yarix_pthread_exit(usize::MAX)
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_setcanceltype(kind: i32, old: Option<&mut i32>) -> i32 {
    if !matches!(kind, 0 | 1) { return 22; }
    let id = yarix_pthread_self();
    let mut map = CANCEL.lock();
    let c = map.entry(id).or_default();
    if kind == 1 {
        match yarixos_rt::fs::raw::identity(yarixos_abi::identity::CALLER_TID,0,0) {
            Ok(tid) => c.tid = tid,
            Err(e) => return super::errno(e),
        }
    }
    if let Some(out) = old { *out = c.asynchronous as i32; }
    c.asynchronous = kind == 1;
    let ready = c.asynchronous && !c.disabled && c.pending;
    drop(map);
    if ready { cancel_now(); }
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_testcancel() {
    let id = yarix_pthread_self();
    let canceled = CANCEL.lock().get(&id).is_some_and(|c| c.pending && !c.disabled);
    if canceled { yarix_pthread_exit(usize::MAX); }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_join(id: usize, value: Option<&mut usize>) -> i32 {
    if id == yarix_pthread_self() {
        return 35;
    }
    // Leave ownership in the table until completion. A canceled joiner
    // must allow another thread to collect the worker.
    loop {
        yarix_pthread_testcancel();
        let seq = FINISHED.load(Ordering::Acquire);
        if !WORKERS.lock().contains_key(&id) || !CANCEL.lock().contains_key(&id) { break; }
        if !register_wait(FINISHED.as_ptr() as usize, false) {
            let _ = yarixos_rt::sys::futex_wait(FINISHED.as_ptr(), seq, yarixos_abi::DEADLINE_INFINITE);
        }
        register_wait(0, false);
    }
    let Some(handle) = WORKERS.lock().remove(&id) else {
        return if (id & 3 == 3 && id < NEXT.load(Ordering::Relaxed)) || CANCEL.lock().contains_key(&id) { 22 } else { 3 };
    };
    match handle.join() {
        Ok(result) => {
            if let Some(out) = value {
                *out = result;
            }
            0
        }
        Err(error) => super::errno(error),
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_detach(id: usize) -> i32 {
    if WORKERS.lock().remove(&id).is_some() {
        0
    } else if (id & 3 == 3 && id < NEXT.load(Ordering::Relaxed)) || CANCEL.lock().contains_key(&id) {
        22
    } else {
        3
    }
}

type Destructor = extern "C" fn(*mut c_void);
struct KeyValues {
    destructor: Option<Destructor>,
    values: BTreeMap<usize, usize>,
}
static KEYS: Mutex<BTreeMap<u32, KeyValues>> = Mutex::new(BTreeMap::new());

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_key_create(out: &mut u32, destructor: Option<Destructor>) -> i32 {
    let mut keys = KEYS.lock();
    let Some(id) = (0..1024).find(|id| !keys.contains_key(id)) else {
        return 11;
    };
    keys.insert(
        id,
        KeyValues {
            destructor,
            values: BTreeMap::new(),
        },
    );
    *out = id;
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_key_delete(key: u32) -> i32 {
    if KEYS.lock().remove(&key).is_some() {
        0
    } else {
        22
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_setspecific(key: u32, value: usize) -> i32 {
    let id = yarix_pthread_self();
    let mut keys = KEYS.lock();
    let Some(slot) = keys.get_mut(&key) else {
        return 22;
    };
    if value == 0 {
        slot.values.remove(&id);
    } else {
        slot.values.insert(id, value);
    }
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_getspecific(key: u32) -> usize {
    let id = yarix_pthread_self();
    KEYS.lock()
        .get(&key)
        .and_then(|slot| slot.values.get(&id))
        .copied()
        .unwrap_or(0)
}

fn destroy_thread_values(id: usize) {
    // A destructor may set the key again. musl's PTHREAD_DESTRUCTOR_ITERATIONS is four.
    for _ in 0..4 {
        let mut cursor = 0;
        loop {
            let next = {
                let mut keys = KEYS.lock();
                keys.range_mut(cursor..).find_map(|(&key, slot)| {
                    let value = slot.values.remove(&id)?;
                    Some((key, slot.destructor, value))
                })
            };
            let Some((key, destructor, value)) = next else {
                break;
            };
            if let Some(call) = destructor {
                call(value as *mut c_void);
            }
            cursor = key + 1;
        }
        if cursor == 0 {
            return;
        }
    }
    for slot in KEYS.lock().values_mut() {
        slot.values.remove(&id);
    }
}

#[unsafe(no_mangle)]
extern "C" fn getpagesize() -> i32 {
    yarixos_rt::abi::vm::PAGE_SIZE as i32
}

#[unsafe(no_mangle)]
extern "C" fn sysconf(name: i32) -> i64 {
    match name {
        30 => i64::from(getpagesize()),
        75 => 16384,
        35 => 32,
        23 | 24 => 128,
        25 => 0,
        12 | 16 | 68 | 138 | 139 | 149 => 200809,
        // Recognized but incomplete POSIX options. Leave errno unchanged.
        31 | 67 | 82 | 137 => -1,
        84 => super::finish(yarixos_rt::sysinfo::system()
            .map(|info| i64::from(info.cpu_count))
            .map_err(super::errno)),
        _ => super::finish(Err(22)),
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_stack_guard() -> usize {
    let mut bytes = [0u8; size_of::<usize>()];
    if yarixos_rt::sys::random(&mut bytes) != Ok(bytes.len() as u64) {
        // Terminator canary for guests without a kernel entropy source.
        return usize::from_ne_bytes([0, 0, 0, 0, 0, 0xff, 0x0a, 0]);
    }
    usize::from_ne_bytes(bytes)
}


#[unsafe(no_mangle)]
extern "C" fn yarix_sched_policy(set: bool, value: u64) -> i32 {
    yarix_sched_target(set,value,0)
}

#[unsafe(no_mangle)]
extern "C" fn yarix_sched_target(set: bool, value: u64, target: u64) -> i32 {
    use yarixos_abi::identity::{SCHED_GET,SCHED_SET};
    match yarixos_rt::fs::raw::identity(if set { SCHED_SET } else { SCHED_GET },value,target) {
        Ok(mode) => mode as i32,
        Err(yarixos_rt::Error::NOT_FOUND) => super::finish(Err(3)) as i32,
        Err(yarixos_rt::Error::ACCESS) => super::finish(Err(1)) as i32,
        Err(e) => super::finish(Err(super::errno(e))) as i32,
    }
}


#[unsafe(no_mangle)]
extern "C" fn yarix_thread_policy(id: usize, set: bool, mode: &mut u64) -> i32 {
    let target = if id == yarix_pthread_self() { 0 } else {
        let Some(tid) = CANCEL.lock().get(&id).map(|c| c.tid).filter(|t| *t != 0) else { return 3; };
        !tid
    };
    let op = if set { yarixos_abi::identity::SCHED_SET } else { yarixos_abi::identity::SCHED_GET };
    match yarixos_rt::fs::raw::identity(op,*mode,target) {
        Ok(old) => { *mode = old; 0 }
        Err(yarixos_rt::Error::NOT_FOUND) => 3,
        Err(yarixos_rt::Error::ACCESS) => 1,
        Err(e) => super::errno(e),
    }
}
