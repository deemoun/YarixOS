//! POSIX mappings supported by the native static runtime.
use super::{errno, finish, get};
use core::ffi::c_void;
use yarixos_abi::vm::PAGE_SIZE;
use yarixos_rt::{fs, sys, vmo::{READ, WRITE, Vmo}};

#[unsafe(no_mangle)]
extern "C" fn mmap(_hint: *mut c_void, length: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void {
    finish((|| {
        const SHARED: i32 = 1;
        const PRIVATE: i32 = 2;
        const ANONYMOUS: i32 = 32;
        let sharing = flags & 3;
        if !matches!(sharing, SHARED | PRIVATE) || length == 0 || offset < 0 || offset as usize % PAGE_SIZE != 0 {
            return Err(22);
        }
        if flags & !(3 | ANONYMOUS) != 0 || prot & !3 != 0 { return Err(95); }
        let capacity = length.checked_next_multiple_of(PAGE_SIZE).ok_or(75)?;
        let anonymous = flags & ANONYMOUS != 0;
        let object = Vmo::create(capacity).map_err(errno)?;
        let map = object.map(0, length, READ | WRITE).map_err(errno)?;
        if !anonymous {
            let file = get(fd)?;
            if !file.readable { return Err(13); }
            let stat = fs::raw::file_stat(file.raw).map_err(errno)?;
            if stat.kind != fs::KIND_FILE { return Err(19); }
            if sharing == SHARED && (prot & 2 != 0 || stat.flags & yarixos_abi::fs::FLAG_READ_ONLY == 0) {
                return Err(95);
            }
            // SAFETY: this anonymous mapping is exclusively owned until it is returned.
            let bytes = unsafe { map.as_mut_slice() };
            let mut done = 0;
            while done < length {
                let position = (offset as u64).checked_add(done as u64).ok_or(75)?;
                let count = fs::raw::file_read_at(file.raw, &mut bytes[done..length], position).map_err(errno)?;
                if count == 0 { break; }
                done += count;
            }
        }
        map.protect(prot as u32).map_err(errno)?;
        Ok(map.leak().0 as i64)
    })()) as *mut c_void
}

#[unsafe(no_mangle)]
extern "C" fn munmap(addr: *mut c_void, length: usize) -> i32 {
    finish((|| {
        let rounded = length.checked_next_multiple_of(PAGE_SIZE).ok_or(75)?;
        if rounded == 0 || addr as usize % PAGE_SIZE != 0 { return Err(22); }
        sys::vm_unmap(addr as usize, rounded).map_err(errno)?;
        Ok(0)
    })()) as i32
}
