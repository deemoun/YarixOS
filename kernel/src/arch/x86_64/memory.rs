//! Boot CPU owns the buddy until it hands frames to page tables or stacks.
//! Kernel code runs with interrupts masked. User code runs on private roots.
use crate::{
    bootinfo::BootInfo,
    buddy::{Buddy, order_for},
};
use core::{
    alloc::{GlobalAlloc, Layout},
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};
struct Frames {
    locked: AtomicBool,
    buddy: UnsafeCell<Option<Buddy>>,
}
// SAFETY: locked serializes every access, including heap allocations.
unsafe impl Sync for Frames {}
#[global_allocator]
static FRAMES: Frames = Frames {
    locked: AtomicBool::new(false),
    buddy: UnsafeCell::new(None),
};
impl Frames {
    fn access<T>(&self, f: impl FnOnce(&mut Option<Buddy>) -> T) -> T {
        assert!(
            !self.locked.swap(true, Ordering::Acquire),
            "reentrant boot allocator"
        );
        // SAFETY: exclusive access through the allocator lock.
        let r = f(unsafe { &mut *self.buddy.get() });
        self.locked.store(false, Ordering::Release);
        r
    }
}
// SAFETY: buddy frames are exclusively owned, aligned to their block size,
// and deallocated using the identical order derived from the caller's layout.
unsafe impl GlobalAlloc for Frames {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let order = order_for(l.size().max(l.align()).div_ceil(4096));
        self.access(|b| b.as_mut().and_then(|b| b.alloc(order)))
            .map_or(core::ptr::null_mut(), |p| (p << 12) as _)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let order = order_for(l.size().max(l.align()).div_ceil(4096));
        self.access(|b| b.as_mut().unwrap().free(p as usize >> 12, order))
    }
}
pub fn init(info: &BootInfo) {
    let &(start, end) = info.ram.as_slice().first().unwrap();
    let n = (end - start) / 4096;
    // SAFETY: the loader transferred this contiguous RAM region to the kernel.
    let mut b = unsafe { Buddy::new(start >> 12, end >> 12, start as *mut u8) };
    b.add_range((start >> 12) + n.div_ceil(4096), end >> 12);
    crate::warn!("buddy: {} available pages", b.free_count());
    FRAMES.access(|slot| *slot = Some(b));
}
pub fn pages(order: usize) -> usize {
    let p = FRAMES
        .access(|b| b.as_mut().unwrap().alloc(order))
        .expect("out of frames")
        << 12;
    // SAFETY: exclusively owned, identity-mapped fresh frames.
    unsafe { core::ptr::write_bytes(p as *mut u8, 0, 4096 << order) }
    p
}
pub const WRITE: u64 = 2;
pub const USER: u64 = 4;
pub const NX: u64 = 1 << 63;
pub struct Root(pub usize);
impl Root {
    pub fn new() -> Self {
        Self(pages(0))
    }
    pub fn map(&self, va: usize, pa: usize, flags: u64) {
        assert_eq!((va | pa) & 4095, 0);
        let mut page = self.0;
        for shift in [39, 30, 21, 12] {
            // SAFETY: all page tables are exclusive buddy frames, indices are nine bits.
            let e = unsafe { &mut *((page as *mut u64).add((va >> shift) & 511)) };
            if shift == 12 {
                assert_eq!(*e, 0);
                *e = pa as u64 | flags | 1;
                return;
            }
            if *e == 0 {
                *e = pages(0) as u64 | WRITE | 1
            }
            *e |= flags & USER;
            page = (*e & 0x000f_ffff_ffff_f000) as usize;
        }
    }
    pub fn kernel(image: usize) -> Self {
        let root = Self::new();
        let &(start, end) = crate::bootinfo::get().ram.as_slice().first().unwrap();
        for p in (start..end).step_by(4096) {
            root.map(p, p, WRITE | NX)
        }
        // SAFETY: both boot loaders validated and mapped this complete PE image.
        unsafe {
            let u16at = |p: usize| core::ptr::read_unaligned(p as *const u16) as usize;
            let u32at = |p: usize| core::ptr::read_unaligned(p as *const u32) as usize;
            let pe = image + u32at(image + 60);
            assert_eq!(u32at(pe), 0x4550);
            let sections = pe + 24 + u16at(pe + 20);
            for i in 0..u16at(pe + 6) {
                let h = sections + 40 * i;
                let attr = u32at(h + 36);
                let flags = if attr & 0x20000000 != 0 {
                    assert_eq!(attr & 0x80000000, 0);
                    0
                } else {
                    NX | if attr & 0x80000000 != 0 { WRITE } else { 0 }
                };
                let base = image + u32at(h + 12);
                for off in (0..u32at(h + 8)).step_by(4096) {
                    root.map(base + off, base + off, flags)
                }
            }
        }
        root
    }
}
