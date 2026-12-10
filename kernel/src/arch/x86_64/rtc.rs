//! PC real-time clock, interpreted as UTC like the ARM wall clock.
use super::console::{read, write};

fn register(index: u8) -> u8 {
    write(0x70, index);
    read(0x71)
}

fn snapshot() -> Option<[u8; 7]> {
    if register(0x0a) & 0x80 != 0 || register(0x0d) & 0x80 == 0 {
        return None;
    }
    let fields = [0, 2, 4, 7, 8, 9, 0x0b].map(register);
    (register(0x0a) & 0x80 == 0).then_some(fields)
}

fn unix_ns() -> Option<i64> {
    let raw = snapshot()?;
    if snapshot()? != raw {
        return None;
    }
    let [s, m, h, d, mo, y, status] = raw;
    let decode = |v: u8| -> Option<i64> {
        if status & 4 != 0 {
            Some(v.into())
        } else if v & 15 <= 9 && v >> 4 <= 9 {
            Some(((v >> 4) * 10 + (v & 15)).into())
        } else {
            None
        }
    };
    let (s, m, mut hour, day, month, year) = (
        decode(s)?,
        decode(m)?,
        decode(h & 127)?,
        decode(d)?,
        decode(mo)?,
        decode(y)?,
    );
    if status & 2 == 0 {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + if h & 128 != 0 { 12 } else { 0 };
    }
    let year = year + if year >= 70 { 1900 } else { 2000 };
    let leap = |y: i64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let months = [
        31,
        28 + i64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&month)
        || !(1..=months[month as usize - 1]).contains(&day)
        || hour > 23
        || m > 59
        || s > 59
    {
        return None;
    }
    let days = (1970..year).map(|y| 365 + i64::from(leap(y))).sum::<i64>()
        + months[..month as usize - 1].iter().sum::<i64>()
        + day
        - 1;
    Some((((days * 24 + hour) * 60 + m) * 60 + s) * 1_000_000_000)
}

/// Anchor on the first consistent RTC sample. A transient update at boot is retried
/// on the next request. Subsequent reads use the same monotonic clock as CLOCK_GET.
pub fn wall_ns(ticks: u64) -> Option<i64> {
    use core::sync::atomic::{AtomicI64, Ordering};
    static OFFSET: AtomicI64 = AtomicI64::new(i64::MIN);
    let now = (ticks as i64).checked_mul(10_000_000)?;
    let mut offset = OFFSET.load(Ordering::Relaxed);
    if offset == i64::MIN {
        offset = unix_ns()?.checked_sub(now)?;
        OFFSET.store(offset, Ordering::Relaxed);
    }
    now.checked_add(offset)
}
