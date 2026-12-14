//! LP64 POSIX times used by C and C++ ports. Guest wall time is UTC.
use core::ffi::{c_int, c_long};
use yarixos_rt::time::{self, Duration, Instant};

#[repr(C)]
pub(super) struct TimeSpec {
    seconds: c_long,
    nanos: c_long,
}

#[repr(C)]
struct TimeVal {
    seconds: c_long,
    micros: c_long,
}

fn split(ns: u64) -> TimeSpec {
    TimeSpec {
        seconds: (ns / 1_000_000_000) as c_long,
        nanos: (ns % 1_000_000_000) as c_long,
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn clock_gettime(id: c_int, out: *mut TimeSpec) -> c_int {
    if out.is_null() {
        return super::finish(Err(14)) as c_int;
    }
    let ns = match id {
        0 => match time::wall_clock_ns() {
            Ok(ns) => ns,
            Err(e) => return super::finish(Err(super::errno(e))) as c_int,
        },
        1 => Instant::now().as_nanos(),
        2 => match process_ns() {
            Some(ns) => ns,
            None => return super::finish(Err(3)) as c_int,
        },
        3 => match yarixos_rt::fs::raw::identity(yarixos_abi::identity::THREAD_CPU_NS, 0, 0) {
            Ok(ns) => ns,
            Err(e) => return super::finish(Err(super::errno(e))) as c_int,
        },
        _ => return super::finish(Err(22)) as c_int,
    };
    // SAFETY: C supplies a writable timespec.
    unsafe { out.write(split(ns)) };
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gettimeofday(out: *mut TimeVal, _: *mut core::ffi::c_void) -> c_int {
    if out.is_null() {
        return super::finish(Err(14)) as c_int;
    }
    match time::wall_clock_ns() {
        Ok(ns) => {
            let t = split(ns);
            // SAFETY: C supplies a writable timeval.
            unsafe {
                out.write(TimeVal {
                    seconds: t.seconds,
                    micros: t.nanos / 1000,
                })
            };
            0
        }
        Err(e) => super::finish(Err(super::errno(e))) as c_int,
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn time(out: *mut c_long) -> c_long {
    match time::wall_clock_ns() {
        Ok(ns) => {
            let t = split(ns).seconds;
            if !out.is_null() {
                // SAFETY: C supplies either NULL or a writable time_t.
                unsafe { out.write(t) };
            }
            t
        }
        Err(e) => super::finish(Err(super::errno(e))) as c_long,
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn nanosleep(request: *const TimeSpec, remaining: *mut TimeSpec) -> c_int {
    // SAFETY: C supplies a readable timespec or NULL.
    let Some(request) = (unsafe { request.as_ref() }) else {
        return super::finish(Err(14)) as c_int;
    };
    if request.seconds < 0 || !(0..1_000_000_000).contains(&request.nanos) {
        return super::finish(Err(22)) as c_int;
    }
    let delay = Duration::new(request.seconds as u64, request.nanos as u32);
    let deadline = Instant::now().as_nanos().saturating_add(delay.as_nanos().min(u64::MAX as u128) as u64);
    if super::signals::sleep_until(deadline) {
        if !remaining.is_null() {
            // SAFETY: nanosleep accepts NULL or a writable timespec for the remainder.
            unsafe { remaining.write(split(deadline.saturating_sub(Instant::now().as_nanos()))) };
        }
        return super::finish(Err(4)) as c_int;
    }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dos_decimal(bytes: *const u8, len: usize, out: *mut f64) -> i32 {
    // SAFETY: the port passes a valid ASCII token and writable result.
    let token = unsafe { core::slice::from_raw_parts(bytes, len) };
    let Some(value) = core::str::from_utf8(token)
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
    else {
        return -1;
    };
    // SAFETY: out points to a live C double.
    unsafe { out.write(value) };
    0
}
#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dos_utc(seconds: i64, out: *mut i32) -> i32 {
    let Some(ns) = u64::try_from(seconds)
        .ok()
        .and_then(|s| s.checked_mul(1_000_000_000))
    else {
        return -1;
    };
    let d = time::DateTime::from_unix_ns(ns);
    let days = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = d.year % 4 == 0 && (d.year % 100 != 0 || d.year % 400 == 0);
    let doy = days[d.month as usize - 1] + d.day - 1 + u32::from(leap && d.month > 2);
    let fields = [
        d.year,
        d.month,
        d.day,
        d.hour,
        d.minute,
        d.second,
        (d.weekday + 1) % 7,
        doy,
    ];
    // SAFETY: the guest adapter supplies eight writable C ints.
    unsafe { core::ptr::copy_nonoverlapping(fields.as_ptr().cast::<i32>(), out, fields.len()) };
    0
}

#[unsafe(no_mangle)]
extern "C" fn yarix_timezone_seconds() -> i64 {
    let value = yarixos_rt::sys::syscall(yarixos_abi::sys::CLOCK_TIMEZONE, [0; 6]);
    if (0..=1560).contains(&value) { (value - 720) * 60 } else { 0 }
}

/// POSIX clock ticks are microseconds in the musl headers used by the SDK.
#[unsafe(no_mangle)]
extern "C" fn clock() -> c_long {
    process_ns().map_or(-1, |ns| (ns / 1000) as c_long)
}

fn process_ns() -> Option<u64> {
    let pid = yarixos_rt::process::pid();
    yarixos_rt::sysinfo::processes().ok()
        .and_then(|list| list.into_iter().find(|p| p.pid == pid))
        .map(|p| p.cpu_ns)
}
