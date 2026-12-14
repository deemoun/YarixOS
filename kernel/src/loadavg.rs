//! Exponential moving averages of runnable threads. Sample on existing
//! scheduler events only. No periodic timer wakes an idle machine.
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
static PERIOD: AtomicU64 = AtomicU64::new(0);
static AVG: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
const ONE: u64 = 1 << 20;

pub fn sample(ns: u64, runnable: impl FnOnce() -> usize) {
    let now = ns / 5_000_000_000;
    let old = PERIOD.load(Relaxed);
    if now <= old || PERIOD.compare_exchange(old, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let active = runnable() as u64 * ONE;
    // exp(-5 / window_seconds), in Q20. Skipped intervals were idle.
    for (avg, factor) in AVG.iter().zip([964736, 1031245, 1042767]) {
        let mut decay = factor;
        let mut remaining = now - old - 1;
        let mut power = factor;
        while remaining > 0 {
            if remaining & 1 != 0 {
                decay = decay * power / ONE;
            }
            power = power * power / ONE;
            remaining >>= 1;
        }
        avg.store(
            (avg.load(Relaxed) * decay + active * (ONE - factor) + ONE / 2) / ONE,
            Relaxed,
        );
    }
}

pub fn snapshot(running: usize, total: usize, last: u64) -> alloc::string::String {
    use core::fmt::Write;
    let mut line = alloc::string::String::new();
    for avg in &AVG {
        let value = (avg.load(Relaxed) * 100 + ONE / 2) / ONE;
        let _ = write!(line, "{}.{:02} ", value / 100, value % 100);
    }
    let _ = writeln!(line, "{running}/{} {last}", total.max(running));
    line
}
