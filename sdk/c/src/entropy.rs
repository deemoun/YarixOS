#[unsafe(no_mangle)]
extern "C" fn yarix_entropy(ptr: *mut u8, n: i32) -> i32 {
    if n <= 0 || ptr.is_null() {
        return 0;
    }
    // SAFETY: SQLite supplies n writable bytes for its xRandomness callback.
    let buf = unsafe { core::slice::from_raw_parts_mut(ptr, n as usize) };
    yarixos_rt::sys::random(buf).map_or(0, |k| k as i32)
}
