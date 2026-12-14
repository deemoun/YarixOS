//! Joinable C workers. Keep the native handle until exactly one join or detach.
use alloc::collections::BTreeMap;
use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};
use yarixos_rt::{sync::Mutex, thread};

#[derive(Default)]
struct Cancellation {
    pending: bool,
    disabled: bool,
    exit: Option<thread::ThreadExit<usize>>,
}
static CANCEL: Mutex<BTreeMap<usize, Cancellation>> = Mutex::new(BTreeMap::new());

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
    let id = NEXT.fetch_add(2, Ordering::Relaxed);
    let mut builder = thread::Builder::new();
    if stack != 0 {
        if stack > isize::MAX as usize {
            return 22;
        }
        builder = builder.stack_size(stack);
    }
    // A worker may detach itself immediately upon entry.
    let mask = super::signals::mask();
    let mut workers = WORKERS.lock();
    CANCEL.lock().insert(id, Cancellation::default());
    match builder.spawn_with_exit(move |exit| {
        CANCEL.lock().get_mut(&id).unwrap().exit = Some(exit);
        let local = super::__yarix_errno() as usize;
        IDENTITIES.lock().insert(local, id);
        super::signals::inherit(mask);
        let value = entry(argument as *mut c_void) as usize;
        finish_worker(id, value)
    }) {
        Ok(handle) => {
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

fn finish_worker(id: usize, value: usize) -> ! {
    let exit = CANCEL.lock().remove(&id).and_then(|c| c.exit).unwrap();
    destroy_thread_values(id);
    super::dynamic::clear_error();
    super::signals::cleanup();
    IDENTITIES.lock().remove(&(super::__yarix_errno() as usize));
    // SAFETY: this function is only reached with the current worker's own ID.
    unsafe { exit.finish(value) }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_cancel(id: usize) -> i32 {
    let mut map = CANCEL.lock();
    let Some(c) = map.get_mut(&id) else { return 3 };
    c.pending = true;
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_setcancelstate(state: i32, old: Option<&mut i32>) -> i32 {
    if !matches!(state, 0 | 1) { return 22; }
    let id = yarix_pthread_self();
    let mut map = CANCEL.lock();
    let Some(c) = map.get_mut(&id) else { return 95 };
    if let Some(previous) = old { *previous = c.disabled as i32; }
    c.disabled = state == 1;
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_testcancel() {
    let id = yarix_pthread_self();
    let canceled = CANCEL.lock().get(&id).is_some_and(|c| c.pending && !c.disabled);
    if canceled { finish_worker(id, usize::MAX); }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_pthread_join(id: usize, value: Option<&mut usize>) -> i32 {
    if id == yarix_pthread_self() {
        return 35;
    }
    let Some(handle) = WORKERS.lock().remove(&id) else {
        return 3;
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
