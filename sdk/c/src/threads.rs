//! Guest primitives for native C/C++ workers. The caller owns its futex words.
use core::ffi::c_void;
use yarixos_rt::{sys, thread};

#[unsafe(no_mangle)]
extern "C" fn yarix_spawn_detached(
    entry: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
    stack: usize,
) -> i32 {
    let context = arg as usize;
    match thread::Builder::new().stack_size(stack).spawn(move || {
        entry(context as *mut c_void);
    }) {
        Ok(_) => 0,
        Err(error) => super::finish(Err(super::errno(error))) as i32,
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_wait_word(address: *const u32, expected: u32) {
    let _ = sys::futex_wait(address, expected, yarixos_abi::DEADLINE_INFINITE);
}

#[unsafe(no_mangle)]
extern "C" fn yarix_wake_word(address: *const u32, count: u32) {
    let _ = sys::futex_wake(address, count);
}

type Destructor = extern "C" fn(*mut c_void);
static DESTRUCTORS: yarixos_rt::sync::Mutex<alloc::vec::Vec<(Destructor, usize, usize)>> =
    yarixos_rt::sync::Mutex::new(alloc::vec::Vec::new());

#[unsafe(no_mangle)]
extern "C" fn __cxa_atexit(callback: Destructor, argument: *mut c_void, dso: *mut c_void) -> i32 {
    let mut list = DESTRUCTORS.lock();
    if list.try_reserve(1).is_err() {
        return -1;
    }
    list.push((callback, argument as usize, dso as usize));
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_run_destructors() {
    __cxa_finalize(core::ptr::null_mut())
}

#[unsafe(no_mangle)]
extern "C" fn __cxa_finalize(dso: *mut c_void) {
    loop {
        // Detach before invoking user code. A destructor can register more.
        let destructor = {
            let mut list = DESTRUCTORS.lock();
            list.iter().rposition(|item| dso.is_null() || item.2 == dso as usize)
                .map(|index| list.remove(index))
        };
        let Some((callback, arg, _)) = destructor else {
            return;
        };
        callback(arg as *mut c_void);
    }
}

#[unsafe(no_mangle)]
extern "C" fn yarix_timed_wait_word(address: *const u32, expected: u32, clock: i32, seconds: i64, nanos: i64) -> i32 {
    if !(0..1_000_000_000).contains(&nanos) { return 22; }
    let target = (seconds as i128 * 1_000_000_000 + nanos as i128).clamp(0, u64::MAX as i128) as u64;
    let deadline = match clock {
        1 => target,
        0 => {
            let Ok(now) = yarixos_rt::time::wall_clock_ns() else { return 5 };
            yarixos_rt::time::Instant::now().as_nanos().saturating_add(target.saturating_sub(now))
        }
        _ => return 22,
    };
    match sys::futex_wait(address, expected, deadline) {
        Ok(_) | Err(yarixos_rt::Error::SHOULD_WAIT) => 0,
        Err(yarixos_rt::Error::TIMED_OUT) => 110,
        Err(e) => super::errno(e),
    }
}

#[unsafe(no_mangle)]
extern "C" fn sched_yield() -> i32 {
    thread::yield_now();
    0
}
