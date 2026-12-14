//! C allocations carry their size so free and realloc can recover the Rust layout.
use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, realloc as resize};
use core::{ffi::c_void, ptr};

const HEADER: usize = 16;

fn layout(size: usize, alignment: usize) -> Option<Layout> {
    Layout::from_size_align(alignment.checked_add(size.max(1))?, alignment).ok()
}

fn no_memory() -> *mut c_void {
    super::finish(Err(12)); // ENOMEM
    ptr::null_mut()
}

fn allocate(size: usize, alignment: usize, zeroed: bool) -> *mut c_void {
    let p = try_allocate(size, alignment, zeroed);
    if p.is_null() { no_memory() } else { p }
}

fn try_allocate(size: usize, alignment: usize, zeroed: bool) -> *mut c_void {
    let Some(layout) = layout(size, alignment) else { return ptr::null_mut(); };
    // SAFETY: the layout includes an aligned header plus the requested payload.
    unsafe {
        let p = if zeroed {
            alloc_zeroed(layout)
        } else {
            alloc(layout)
        };
        if p.is_null() {
            return ptr::null_mut();
        }
        let payload = p.add(alignment);
        let header = payload.sub(HEADER).cast::<usize>();
        header.write(size);
        header.add(1).write(alignment);
        payload.cast()
    }
}

#[unsafe(no_mangle)]
extern "C" fn malloc(size: usize) -> *mut c_void {
    allocate(size, HEADER, false)
}

#[unsafe(no_mangle)]
extern "C" fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void {
    if !alignment.is_power_of_two() || size % alignment != 0 {
        super::finish(Err(22));
        return ptr::null_mut();
    }
    allocate(size, alignment.max(HEADER), false)
}

#[unsafe(no_mangle)]
extern "C" fn posix_memalign(out: Option<&mut *mut c_void>, align: usize, size: usize) -> i32 {
    let Some(out) = out else { return 22 };
    if !align.is_power_of_two() || align < size_of::<usize>() { return 22; }
    let p = try_allocate(size, align.max(HEADER), false);
    if p.is_null() { return 12; }
    *out = p;
    0
}

#[unsafe(no_mangle)]
extern "C" fn calloc(n: usize, size: usize) -> *mut c_void {
    n.checked_mul(size)
        .map_or_else(no_memory, |n| allocate(n, HEADER, true))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn free(p: *mut u8) {
    if p.is_null() {
        return;
    }
    // SAFETY: the C caller owns this live malloc-family allocation.
    unsafe {
        let header = p.sub(HEADER).cast::<usize>();
        let alignment = header.add(1).read();
        dealloc(p.sub(alignment), layout(header.read(), alignment).unwrap());
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn realloc(p: *mut u8, size: usize) -> *mut c_void {
    if p.is_null() {
        return malloc(size);
    }
    // SAFETY: the caller owns p, and resizing preserves the header and alignment.
    unsafe {
        if size == 0 {
            free(p);
            return ptr::null_mut();
        }
        let header = p.sub(HEADER).cast::<usize>();
        let alignment = header.add(1).read();
        let Some(new) = layout(size, alignment) else {
            return no_memory();
        };
        let base = p.sub(alignment);
        let old = layout(header.read(), alignment).unwrap();
        let out = resize(base, old, new.size());
        if out.is_null() {
            return no_memory();
        }
        let payload = out.add(alignment);
        payload.sub(HEADER).cast::<usize>().write(size);
        payload.cast()
    }
}
