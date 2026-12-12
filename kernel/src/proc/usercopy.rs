//! Safe access to user memory from syscalls.
//!
//! The kernel dereferences user addresses only through the routines below. They validate that
//! the whole range lies in the user half, and their loads and stores are covered by an
//! exception fixup: a fault inside them is first offered to the process VM (lazily committed
//! pages get populated and the access retried); if that fails the routine returns `FAULT`
//! instead of the kernel panicking. Read-only user pages are read-only for the kernel too, so a
//! syscall cannot be tricked into writing into a process's text.
//!
//! User memory is accessed with the unprivileged `LDTR`/`STTR` instructions: they are checked
//! against EL0's permissions, so they work with PAN set and cannot touch kernel memory. On CPUs
//! with PAN (ARMv8.1+, e.g. the HVF host) the kernel runs with `PSTATE.PAN` set, so any *other*
//! access to user memory faults — at no cost on the syscall path (no PAN toggling).
//!
//! Never call these while holding the process VM lock (the fault path takes it).

use core::mem::{MaybeUninit, size_of};

use yarixos_abi::limits::{USER_END, USER_MIN};

use crate::object::{Error, KResult};

pub use crate::arch::user_access::{fixup_target, init};
use crate::arch::user_access::{user_copy_from_asm, user_copy_to_asm, user_load_u32_asm};

/// Validates that `[addr, addr+len)` lies in the user half. Zero-length ranges are always
/// valid (and never dereferenced).
pub fn check_range(addr: usize, len: usize) -> KResult<()> {
    if len == 0 {
        return Ok(());
    }
    match addr.checked_add(len) {
        Some(end) if addr >= USER_MIN && end <= USER_END => Ok(()),
        _ => Err(Error::FAULT),
    }
}

/// Copies `dst.len()` bytes from user address `src`.
pub fn copy_from_user(dst: &mut [u8], src: usize) -> KResult<()> {
    // SAFETY: `dst` is a valid, writable kernel buffer of `dst.len()` bytes.
    unsafe { copy_from_user_raw(dst.as_mut_ptr(), dst.len(), src) }
}

/// Copies `len` bytes from user address `src` to `dst` (which may be uninitialised).
///
/// # Safety
/// `dst` must be valid for writes of `len` bytes.
unsafe fn copy_from_user_raw(dst: *mut u8, len: usize, src: usize) -> KResult<()> {
    check_range(src, len)?;
    if len == 0 {
        return Ok(());
    }
    // SAFETY: `dst` is writable for `len` bytes (caller); the source range is in the user half
    // and every access to it is covered by the fault fixup.
    match unsafe { user_copy_from_asm(dst, src as *const u8, len) } {
        0 => Ok(()),
        _ => Err(Error::FAULT),
    }
}

/// Copies `src` to user address `dst`.
pub fn copy_to_user(dst: usize, src: &[u8]) -> KResult<()> {
    check_range(dst, src.len())?;
    if src.is_empty() {
        return Ok(());
    }
    // SAFETY: as in `copy_from_user`, with the roles swapped.
    match unsafe { user_copy_to_asm(dst as *mut u8, src.as_ptr(), src.len()) } {
        0 => Ok(()),
        _ => Err(Error::FAULT),
    }
}

/// Plain-old-data types that may be copied to/from userspace byte by byte.
///
/// # Safety
/// Every bit pattern must be a valid value and the type must contain no pointers the kernel
/// would trust.
pub unsafe trait Pod: Copy {}

// SAFETY: integers and the ABI's repr(C) integer-only structs accept any bit pattern.
unsafe impl Pod for u32 {}
// SAFETY: as above.
unsafe impl Pod for u64 {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::WaitItem {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::ReadResult {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::SpawnArgs {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::StartupInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::HandleInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::ProcInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::ThreadInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::SysInfo {}
// SAFETY: integer fields and byte array with no padding (88 bytes).
unsafe impl Pod for yarixos_abi::hardware::Device {}
// SAFETY: 176 bytes of integer fields, including a padding-free Device.
unsafe impl Pod for yarixos_abi::hardware::Node {}
// SAFETY: plain `repr(C)` integers and arrays of them, no padding.
unsafe impl Pod for yarixos_abi::MemInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::VmoInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::FileInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::DirEntry {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::DisplayRect {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::DisplayInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::InputEvent {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::InputDeviceInfo {}
// SAFETY: as above.
unsafe impl Pod for yarixos_abi::InputQueueInfo {}

/// Byte view of a POD value.
pub fn bytes_of<T: Pod>(v: &T) -> &[u8] {
    // SAFETY: `T: Pod` is plain data; the slice covers exactly the value.
    unsafe { core::slice::from_raw_parts(v as *const T as *const u8, size_of::<T>()) }
}

/// Byte view of a POD slice.
pub fn slice_bytes<T: Pod>(v: &[T]) -> &[u8] {
    // SAFETY: as in `bytes_of`, for `v.len()` contiguous values.
    unsafe { core::slice::from_raw_parts(v.as_ptr() as *const u8, size_of_val(v)) }
}

/// Mutable byte view of a POD slice.
pub fn slice_bytes_mut<T: Pod>(v: &mut [T]) -> &mut [u8] {
    // SAFETY: `T: Pod` accepts any bit pattern, so arbitrary bytes may be written.
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, size_of_val(v)) }
}

/// Reads a `T` from user memory (any alignment).
pub fn read_user<T: Pod>(addr: usize) -> KResult<T> {
    let mut v = MaybeUninit::<T>::uninit();
    // SAFETY: `v` is writable for `size_of::<T>()` bytes; no reference to its (uninitialised)
    // contents is created.
    unsafe { copy_from_user_raw(v.as_mut_ptr() as *mut u8, size_of::<T>(), addr)? };
    // SAFETY: fully initialised by the copy, and `T: Pod` accepts any bytes.
    Ok(unsafe { v.assume_init() })
}

/// Writes a `T` to user memory (any alignment).
pub fn write_user<T: Pod>(addr: usize, v: &T) -> KResult<()> {
    copy_to_user(addr, bytes_of(v))
}

/// Atomically loads an aligned user `u32` (futex word).
pub fn load_user_u32(addr: usize) -> KResult<u32> {
    if !addr.is_multiple_of(4) {
        return Err(Error::INVALID);
    }
    check_range(addr, 4)?;
    // SAFETY: aligned address in the user half; faults are fixed up.
    let r = unsafe { user_load_u32_asm(addr) };
    if r.fault != 0 {
        Err(Error::FAULT)
    } else {
        Ok(r.value as u32)
    }
}

/// Copies a user byte string of at most `max` bytes into a kernel vector.
pub fn copy_vec_from_user(addr: usize, len: usize, max: usize) -> KResult<alloc::vec::Vec<u8>> {
    if len > max {
        return Err(Error::INVALID);
    }
    check_range(addr, len)?;
    let mut v = alloc::vec::Vec::new();
    v.try_reserve_exact(len).map_err(|_| Error::NO_MEMORY)?;
    v.resize(len, 0);
    copy_from_user(&mut v, addr)?;
    Ok(v)
}
