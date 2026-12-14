//! POSIX mappings supported by the native static runtime.
use super::{errno, finish, get};
use alloc::vec::Vec;
use core::ffi::c_void;
use yarixos_abi::vm::PAGE_SIZE;
use yarixos_rt::sync::Mutex;
use yarixos_rt::{
    fs, sys,
    vmo::{READ, Vmo, WRITE},
};

#[unsafe(no_mangle)]
extern "C" fn mmap(
    hint: *mut c_void,
    length: usize,
    prot: i32,
    flags: i32,
    fd: i32,
    offset: i64,
) -> *mut c_void {
    finish((|| {
        const SHARED: i32 = 1;
        const PRIVATE: i32 = 2;
        const ANONYMOUS: i32 = 32;
        let sharing = flags & 3;
        if !matches!(sharing, SHARED | PRIVATE)
            || length == 0
            || offset < 0
            || offset as usize % PAGE_SIZE != 0
        {
            return Err(22);
        }
        if flags & !(3 | 16 | ANONYMOUS) != 0 || prot & !3 != 0 {
            return Err(95);
        }
        let capacity = length.checked_next_multiple_of(PAGE_SIZE).ok_or(75)?;
        let file_end = (offset as u64).checked_add(length as u64).ok_or(75)?;
        let fixed = flags & 16 != 0;
        let target = hint as usize;
        if fixed && (target == 0 || target % PAGE_SIZE != 0 || target.checked_add(capacity).is_none()) {
            return Err(22);
        }
        let zero = flags & ANONYMOUS == 0 && get(fd)?.kind == yarixos_abi::obj::VMO;
        if zero {
            let d = get(fd)?;
            if !d.readable || sharing == SHARED && prot & 2 != 0 && !d.writable { return Err(13); }
        }
        let anonymous = flags & ANONYMOUS != 0 || zero;
        let commit = |object: &Vmo, staged: yarixos_rt::vmo::Mapping, allowed: u32| {
            if !fixed { return Ok(staged); }
            let end = target + capacity;
            let mut regions = REGIONS.lock();
            prepare_remove(&mut regions, target, end)?;
            // The temporary alias may itself occupy the requested address.
            // Release it before the kernel replaces the old range in one call.
            drop(staged);
            let mapped = object.map_fixed(target, 0, length, allowed | yarixos_abi::vm::REPLACE)
                .map_err(errno)?;
            finish_remove(&mut regions, target, end);
            Ok::<_,i32>(mapped)
        };
        #[cfg(target_arch = "x86_64")]
        if !fixed && anonymous && sharing == PRIVATE {
            // A zero-page mapping needs no preallocated VMO. Keep the normal
            // charged VMO path for sandbox policies.
            match sys::vm_map(0, 0, length, yarixos_abi::vm::LAZY as u32, 0) {
                Ok(base) => {
                    if prot != 3 && let Err(e) = sys::vm_protect(base, capacity, prot as u32) {
                        let _ = sys::vm_unmap(base, capacity);
                        return Err(errno(e));
                    }
                    ANON.lock().push((base, base + capacity));
                    return Ok(base as i64);
                }
                Err(yarixos_rt::Error::ACCESS) => (),
                Err(e) => return Err(errno(e)),
            }
        }
        let access = READ | WRITE | if sharing == SHARED { yarixos_abi::vm::SHARED } else { 0 };
        let create = || -> Result<_, i32> {
            let object = Vmo::create(capacity).map_err(errno)?;
            let map = object.map(0,length,access).map_err(errno)?;
            Ok((object, map))
        };
        let (object, map) = if !anonymous {
            let file = get(fd)?;
            if !file.readable {
                return Err(13);
            }
            // A private snapshot must see dirty shared pages, including
            // inherited aliases to an already unlinked shm object.
            if sharing == PRIVATE { sync_file(&file)?; }
            let stat = fs::raw::file_stat(file.raw).map_err(errno)?;
            if stat.kind != fs::KIND_FILE {
                return Err(19);
            }
            // Full pages of immutable system files use the image as a frozen
            // source. Other files retain the snapshot path below.
            if !fixed && sharing == PRIVATE && length == capacity && file_end <= stat.size {
                match sys::vm_map(file.raw, offset as usize, length, yarixos_abi::vm::LAZY as u32, 0) {
                    Ok(base) => {
                        if prot != 3 && let Err(e) = sys::vm_protect(base, capacity, prot as u32) {
                            let _ = sys::vm_unmap(base, capacity);
                            return Err(errno(e));
                        }
                        return Ok(base as i64);
                    }
                    Err(yarixos_rt::Error::UNSUPPORTED | yarixos_rt::Error::ACCESS) => (),
                    Err(e) => return Err(errno(e)),
                }
            }
            let mut list = REGIONS.lock();
            if sharing == SHARED {
                if prot & 2 != 0 && !file.writable {
                    return Err(13);
                }
                for entry in list.iter_mut().filter(|s| s.id == (stat.fs_id, stat.ino)) {
                    if entry.start <= offset as u64
                        && file_end <= entry.start + entry.length as u64
                        && (entry.file.writable || !file.writable)
                    {
                        let delta = (offset as u64 - entry.start) as usize;
                        let allowed = if entry.read_only_cache { access & !WRITE } else { access };
                        if fixed { break; }
                        let view = entry.vmo.map(delta, length, allowed).map_err(errno)?;
                        if prot != 3 {
                            view.protect(prot as u32).map_err(errno)?;
                        }
                        entry.views.push(View { base: view.addr(), size: capacity, writable: file.writable });
                        return Ok(view.leak().0 as i64);
                    }
                }
            }
            drop(list);
            let handle = if sharing == SHARED {
                match sys::shared_file_vmo(file.raw, offset as u64, length) {
                    Ok(h) => Some(h),
                    Err(yarixos_rt::Error::UNSUPPORTED) if !file.writable => None,
                    Err(e) => return Err(errno(e)),
                }
            } else { None };
            let cached = handle.is_some();
            let read_only_cache = cached && !file.writable;
            let mut baseline = Vec::new();
            let (object, map) = if let Some(h) = handle {
                // SAFETY: the kernel returned a fresh, owned handle to the cached file range.
                let vmo = Vmo::from_handle(unsafe { yarixos_rt::Handle::from_raw(h) });
                if !read_only_cache {
                    baseline.try_reserve_exact(length).map_err(|_| 12)?;
                    baseline.resize(length, 0);
                }
                let allowed = if read_only_cache { access & !WRITE } else { access };
                let view = vmo.map(0,length,allowed).map_err(errno)?;
                (vmo, view)
            } else { create()? };
            // Reading directly into a private mapping dirties every zero page.
            // Stage one page at a time so sparse ranges retain demand-zero backing.
            let mut scratch = [0u8; PAGE_SIZE];
            let mut done = 0;
            let available = length.min(stat.size.saturating_sub(offset as u64) as usize);
            while !read_only_cache && done < available {
                let end = (done + PAGE_SIZE - done % PAGE_SIZE).min(available);
                let bytes = if cached { &mut baseline[done..end] } else { &mut scratch[..end-done] };
                let count = fs::raw::file_read_at(file.raw, bytes, offset as u64 + done as u64)
                    .map_err(errno)?;
                if count == 0 { break; }
                if !cached && bytes[..count].iter().any(|&v| v != 0) {
                    // SAFETY: this private mapping is unpublished, writable and large enough.
                    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), map.as_mut_ptr().add(done), count); }
                }
                done += count;
            }
            if sharing == SHARED {
                let map = commit(&object,map,if read_only_cache { access & !WRITE } else { access })?;
                if prot != 3 {
                    map.protect(prot as u32).map_err(errno)?;
                }
                REGIONS.lock().push(Shared {
                    id: (stat.fs_id, stat.ino),
                    views: alloc::vec![View { base: map.addr(), size: capacity, writable: file.writable }],
                    file,
                    start: offset as u64,
                    vmo: object,
                    baseline,
                    read_only_cache,
                    length,
                });
                return Ok(map.leak().0 as i64);
            }
            (object, map)
        } else {
            create()?
        };
        let map = commit(&object,map,access)?;
        if prot != (READ | WRITE) as i32 {
            map.protect(prot as u32).map_err(errno)?;
        }
        if anonymous && sharing == PRIVATE {
            ANON.lock().push((map.addr(), map.addr() + capacity));
        }
        Ok(map.leak().0 as i64)
    })()) as *mut c_void
}

#[unsafe(no_mangle)]
extern "C" fn munmap(addr: *mut c_void, length: usize) -> i32 {
    finish((|| {
        let rounded = length.checked_next_multiple_of(PAGE_SIZE).ok_or(75)?;
        if rounded == 0 || addr as usize % PAGE_SIZE != 0 {
            return Err(22);
        }
        let base = addr as usize;
        let end = base.checked_add(rounded).ok_or(22)?;
        let mut list = REGIONS.lock();
        prepare_remove(&mut list, base, end)?;
        sys::vm_unmap(base, rounded).map_err(errno)?;
        finish_remove(&mut list, base, end);
        Ok(0)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn pread(fd: i32, buf: *mut u8, count: usize, offset: i64) -> isize {
    finish((|| {
        let file = get(fd)?;
        if !file.readable {
            return Err(9);
        }
        if file.kind != yarixos_abi::obj::FILE {
            return Err(29);
        }
        if offset < 0 || count > isize::MAX as usize {
            return Err(22);
        }
        if count == 0 {
            return Ok(0);
        }
        if buf.is_null() {
            return Err(14);
        }
        sync_file(&file)?;
        let mut scratch = [0; 4096];
        let n = fs::raw::file_read_at(file.raw, &mut scratch[..count.min(4096)], offset as u64)
            .map_err(errno)?;
        // SAFETY: the C caller provides count writable bytes. Only initialized bytes are copied.
        unsafe { core::ptr::copy_nonoverlapping(scratch.as_ptr(), buf, n) };
        Ok(n as i64)
    })()) as isize
}
#[unsafe(no_mangle)]
extern "C" fn pwrite(fd: i32, buf: *const u8, count: usize, offset: i64) -> isize {
    finish((|| {
        let file = get(fd)?;
        if !file.writable {
            return Err(9);
        }
        if file.kind != yarixos_abi::obj::FILE {
            return Err(29);
        }
        if offset < 0 || count > isize::MAX as usize {
            return Err(22);
        }
        if count == 0 {
            return Ok(0);
        }
        if buf.is_null() {
            return Err(14);
        }
        // SAFETY: the C caller provides count readable bytes for this call.
        let bytes = unsafe { core::slice::from_raw_parts(buf, count) };
        sync_file(&file)?;
        let n = fs::raw::file_write_at(file.raw, bytes, offset as u64).map_err(errno)?;
        sync_file(&file)?;
        Ok(n as i64)
    })()) as isize
}

// A descriptor can authorize less than the backing store. Keep its
// protection ceiling even when another descriptor created the shared VMO.
struct View {
    base: usize,
    size: usize,
    writable: bool,
}

struct Shared {
    id: (u64, u64),
    file: super::Fd,
    start: u64,
    vmo: Vmo,
    baseline: Vec<u8>,
    read_only_cache: bool,
    length: usize,
    views: Vec<View>,
}
static REGIONS: Mutex<Vec<Shared>> = Mutex::new(Vec::new());

fn prepare_remove(regions: &mut [Shared], target: usize, end: usize) -> Result<(), i32> {
    for entry in regions.iter_mut() {
        if entry.views.iter().any(|v| v.base < end && target < v.base + v.size) {
            entry.sync(false)?;
            entry.views.try_reserve(1).map_err(|_| 12)?;
        }
    }
    Ok(())
}

fn finish_remove(regions: &mut Vec<Shared>, target: usize, end: usize) {
    for entry in regions.iter_mut() {
        for i in (0..entry.views.len()).rev() {
            let v = &entry.views[i];
            let last = v.base + v.size;
            if last <= target || v.base >= end { continue; }
            let v = entry.views.swap_remove(i);
            if v.base < target {
                entry.views.push(View { size: target - v.base, ..v });
            }
            if end < last {
                entry.views.push(View { base: end, size: last-end, writable: v.writable });
            }
        }
    }
    regions.retain(|entry| !entry.views.is_empty());
    subtract(&mut ANON.lock(),target,end);
    subtract(&mut LOCKED.lock(),target,end);
}

impl Shared {
    fn sync(&mut self, durable: bool) -> Result<(), i32> {
        if self.read_only_cache { return Ok(()); }
        let stat = fs::raw::file_stat(self.file.raw).map_err(errno)?;
        let len = self
            .length
            .min(stat.size.saturating_sub(self.start) as usize);
        // A temporary alias works even if every user view has PROT_NONE.
        let alias = self.vmo.map(0, self.length, READ | WRITE | yarixos_abi::vm::SHARED).map_err(errno)?;
        let mut disk = [0u8; 4096];
        let mut pos = 0;
        while pos < len {
            let n = fs::raw::file_read_at(
                self.file.raw,
                &mut disk[..(len - pos).min(4096)],
                self.start + pos as u64,
            )
            .map_err(errno)?;
            if n == 0 {
                return Err(5);
            }
            let mut dirty = false;
            for (i, byte) in disk[..n].iter_mut().enumerate() {
                // SAFETY: the alias covers the file range. Callers synchronize access to mapped data.
                let ptr = unsafe { alias.as_mut_ptr().add(pos + i) };
                // SAFETY: this byte is within the live alias.
                let current = unsafe { ptr.read_volatile() };
                if self.file.writable && current != self.baseline[pos + i] {
                    *byte = current;
                    dirty = true;
                } else if current != *byte {
                    // SAFETY: this SDK alias is writable for the entire region.
                    unsafe { ptr.write_volatile(*byte) };
                }
            }
            if dirty {
                let mut done = 0;
                while done < n {
                    let written = fs::raw::file_write_at(
                        self.file.raw,
                        &disk[done..n],
                        self.start + (pos + done) as u64,
                    )
                    .map_err(errno)?;
                    if written == 0 {
                        return Err(5);
                    }
                    done += written;
                }
            }
            if self.file.writable {
                self.baseline[pos..pos + n].copy_from_slice(&disk[..n]);
            }
            pos += n;
        }
        if durable && self.file.writable {
            fs::raw::file_sync(self.file.raw).map_err(errno)?;
        }
        Ok(())
    }
}
pub(super) fn sync_file(file: &super::Fd) -> Result<(), i32> {
    if file.kind != yarixos_abi::obj::FILE {
        return Ok(());
    }
    let mut shared = REGIONS.lock();
    if shared.is_empty() {
        return Ok(());
    }
    let stat = fs::raw::file_stat(file.raw).map_err(errno)?;
    for entry in shared.iter_mut().filter(|s| s.id == (stat.fs_id, stat.ino)) {
        entry.sync(false)?;
    }
    Ok(())
}
pub(super) fn flush_all() {
    for entry in REGIONS.lock().iter_mut() {
        let _ = entry.sync(false);
    }
}
#[unsafe(no_mangle)]
extern "C" fn msync(addr: usize, len: usize, flags: i32) -> i32 {
    finish((|| {
        if len == 0 || addr % PAGE_SIZE != 0 || flags & !7 != 0 || !matches!(flags & 5, 1 | 4) {
            return Err(22);
        }
        let end = addr.checked_add(len).ok_or(22)?;
        let mut list = REGIONS.lock();
        let entry = list
            .iter_mut()
            .find(|s| {
                s.views
                    .iter()
                    .any(|v| v.base <= addr && end <= v.base + v.size)
            });
        if let Some(entry) = entry {
            entry.sync(flags & 4 != 0)?;
        } else {
            // MAP_PRIVATE and anonymous pages have no file to flush.
            // Reject holes and ranges straddling a shared view.
            if list.iter().any(|s| s.views.iter().any(|v| v.base < end && addr < v.base + v.size)) {
                return Err(12);
            }
            let (_, rounded) = bounds(addr,len)?;
            advise(addr,rounded,yarixos_abi::vm::CHECK_RANGE).map_err(|_| 12)?;
        }
        Ok(0)
    })()) as i32
}
#[unsafe(no_mangle)]
extern "C" fn mprotect(addr: usize, len: usize, prot: i32) -> i32 {
    finish((|| {
        if addr % PAGE_SIZE != 0 { return Err(22); }
        if prot & !3 != 0 {
            return Err(13);
        }
        let end = addr.checked_add(len).ok_or(22)?;
        let list = REGIONS.lock();
        if prot & 2 != 0
            && list.iter().any(|s| {
                s.views.iter().any(|v| !v.writable && v.base < end && addr < v.base + v.size)
            })
        {
            return Err(13);
        }
        sys::vm_protect(addr, len, prot as u32).map_err(|e|
            if e == yarixos_rt::Error::NOT_FOUND { 12 } else { errno(e) })?;
        Ok(0)
    })()) as i32
}

type Ranges = Vec<(usize, usize)>;
static LOCKED: Mutex<Ranges> = Mutex::new(Vec::new());
static ANON: Mutex<Ranges> = Mutex::new(Vec::new());

pub(super) fn snapshot() -> Result<u64, i32> {
    let _regions = REGIONS.try_lock().ok_or(11)?;
    let _anon = ANON.try_lock().ok_or(11)?;
    let _locked = LOCKED.try_lock().ok_or(11)?;
    yarixos_rt::heap::fork_snapshot().map_err(errno)
}

pub(super) fn after_fork() {
    LOCKED.lock().clear();
}

fn subtract(ranges: &mut Ranges, start: usize, end: usize) {
    for i in (0..ranges.len()).rev() {
        let (a, b) = ranges[i];
        if start >= b || end <= a { continue; }
        ranges.swap_remove(i);
        if a < start { ranges.push((a, start)); }
        if end < b { ranges.push((end, b)); }
    }
}

fn bounds(addr: usize, len: usize) -> Result<(usize, usize), i32> {
    if len == 0 { return Err(22); }
    let end = addr.checked_add(len).and_then(|v| v.checked_next_multiple_of(PAGE_SIZE)).ok_or(22)?;
    Ok((addr & !(PAGE_SIZE - 1), end))
}

fn advise(start: usize, end: usize, op: u32) -> Result<i64, i32> {
    sys::vm_protect(start, end - start, op).map(|_| 0).map_err(errno)
}

#[unsafe(no_mangle)]
extern "C" fn madvise(addr: usize, len: usize, advice: i32) -> i32 {
    use yarixos_abi::vm::*;
    finish((|| {
        let (start, end) = bounds(addr, len)?;
        if start != addr { return Err(22); }
        match advice {
            0..=2 => advise(start, end, CHECK_RANGE),
            3 => advise(start, end, POPULATE),
            4 => {
                let anon = ANON.lock();
                if !anon.iter().any(|&(a,b)| a <= start && end <= b) { return Err(95); }
                let locked = LOCKED.lock();
                if locked.iter().any(|&(a,b)| a < end && b > start) { return Err(22); }
                advise(start, end, DISCARD_PRIVATE)
            }
            _ => Err(22),
        }
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn mlock(addr: usize, len: usize) -> i32 {
    finish((|| {
        let (mut start, mut end) = bounds(addr, len)?;
        let mut ranges = LOCKED.lock();
        advise(start, end, yarixos_abi::vm::POPULATE)?;
        ranges.retain(|&(a,b)| {
            if b < start || end < a { return true; }
            start = start.min(a);
            end = end.max(b);
            false
        });
        ranges.push((start, end));
        Ok(0)
    })()) as i32
}

#[unsafe(no_mangle)]
extern "C" fn munlock(addr: usize, len: usize) -> i32 {
    finish((|| {
        let (start, end) = bounds(addr, len)?;
        let mut ranges = LOCKED.lock();
        advise(start, end, yarixos_abi::vm::CHECK_RANGE)?;
        subtract(&mut ranges, start, end);
        Ok(0)
    })()) as i32
}
