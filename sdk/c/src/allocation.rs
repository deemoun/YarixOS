//! C allocations carry their size so free and realloc can recover the Rust layout.
use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, realloc as resize};
use core::{ffi::c_void, ptr};

const HEADER: usize = 16;

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(HEADER.checked_add(size.max(1))?, HEADER).ok()
}

fn no_memory() -> *mut c_void {
    super::finish(Err(12)); // ENOMEM
    ptr::null_mut()
}

fn allocate(size: usize, zeroed: bool) -> *mut c_void {
    let Some(layout) = layout(size) else {
        return no_memory();
    };
    // SAFETY: the layout includes an aligned header plus the requested payload.
    unsafe {
        let p = if zeroed {
            alloc_zeroed(layout)
        } else {
            alloc(layout)
        };
        if p.is_null() {
            return no_memory();
        }
        p.cast::<usize>().write(size);
        p.add(HEADER).cast()
    }
}

#[unsafe(no_mangle)]
extern "C" fn malloc(size: usize) -> *mut c_void {
    allocate(size, false)
}

#[unsafe(no_mangle)]
extern "C" fn calloc(n: usize, size: usize) -> *mut c_void {
    n.checked_mul(size)
        .map_or_else(no_memory, |n| allocate(n, true))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn free(p: *mut u8) {
    if p.is_null() {
        return;
    }
    // SAFETY: the C caller owns this live malloc-family allocation.
    unsafe {
        let base = p.sub(HEADER);
        dealloc(base, layout(base.cast::<usize>().read()).unwrap());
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
        let Some(new) = layout(size) else {
            return no_memory();
        };
        let base = p.sub(HEADER);
        let old = layout(base.cast::<usize>().read()).unwrap();
        let out = resize(base, old, new.size());
        if out.is_null() {
            return no_memory();
        }
        out.cast::<usize>().write(size);
        out.add(HEADER).cast()
    }
}
