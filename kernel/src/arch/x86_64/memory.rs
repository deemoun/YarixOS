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
// Software PTE bit for a process-owned leaf protected with PROT_NONE.
pub const NO_ACCESS: u64 = 1 << 9;
pub const NX: u64 = 1 << 63;
pub fn available() -> usize {
    FRAMES.access(|b| b.as_ref().unwrap().free_count())
}
fn release(frame: usize) {
    FRAMES.access(|b| b.as_mut().unwrap().free(frame >> 12, 0));
}
pub struct FramePage(pub usize);
impl Drop for FramePage {
    fn drop(&mut self) {
        release(self.0);
    }
}
pub struct Root(pub usize, core::cell::RefCell<alloc::vec::Vec<FramePage>>);
impl Root {
    /// Snapshot user leaves into a fresh root; supervisor identity mappings stay private to the kernel.
    pub fn fork(&self, image: usize) -> Result<Self,i64> {
        fn walk(table:usize,shift:usize,base:usize,out:&mut alloc::vec::Vec<(usize,usize,u64)>) {
            for i in 0..512 {
                // SAFETY: only present user table entries are followed; each table has 512 entries.
                let e=unsafe { *((table as *const u64).add(i)) };
                if e & 1 == 0 || (e & USER == 0 && !(shift == 12 && e & NO_ACCESS != 0)) {continue}
                let pa=(e & 0x000f_ffff_ffff_f000) as usize;
                let va=base | i<<shift;
                if shift==12 {out.push((va,pa,e & (WRITE|NX|USER|NO_ACCESS)));} else {walk(pa,shift-9,va,out);}
            }
        }
        let mut leaves=alloc::vec::Vec::new();
        walk(self.0,39,0,&mut leaves);
        if available() < leaves.len()+1536 {return Err(yarixos_abi::err::NO_MEMORY);}
        let root=Self::kernel(image);
        for (va,src,flags) in leaves {
            let dst=pages(0);
            // SAFETY: exclusively owned fresh frame and a live user frame on the single boot CPU.
            unsafe {core::ptr::copy_nonoverlapping(src as *const u8,dst as *mut u8,4096);}
            root.map(va,dst,flags);
        }
        Ok(root)
    }
    pub fn private_bytes(&self) -> u64 { self.1.borrow().len() as u64 * 4096 }
    pub fn new() -> Self {
        {
            let page = pages(0);
            Self(page, core::cell::RefCell::new(alloc::vec![FramePage(page)]))
        }
    }
    pub fn map(&self, va: usize, pa: usize, flags: u64) {
        if flags & (USER | NO_ACCESS) != 0 {
            self.1.borrow_mut().push(FramePage(pa));
        }
        self.map_borrowed(va, pa, flags);
    }
    pub fn map_borrowed(&self, va: usize, pa: usize, flags: u64) {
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
                let table = pages(0);
                self.1.borrow_mut().push(FramePage(table));
                *e = table as u64 | WRITE | 1
            }
            if flags & (USER | NO_ACCESS) != 0 { *e |= USER; }
            page = (*e & 0x000f_ffff_ffff_f000) as usize;
        }
    }
    pub fn kernel(image: usize) -> Self {
        let root = Self::new();
        crate::ahci::map(&root);
        crate::nvme::map(&root);
        crate::xhci::map(&root);
        crate::ethernet::map(&root);
        crate::hda::map(&root);
        crate::screen::map(&root);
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
            for offset in (0..u32at(pe + 84)).step_by(4096) {
                root.map(image + offset, image + offset, NX);
            }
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

impl Root {
    /// Translate a userspace address through this process's four-level tables.
    pub fn mapped(&self, va: usize) -> bool {
        let mut table = self.0;
        for shift in [39, 30, 21, 12] {
            // SAFETY: present intermediate table frames belong to this root.
            let entry = unsafe { *((table as *const u64).add((va >> shift) & 511)) };
            if entry & 1 == 0 { return false; }
            table = (entry & 0x000f_ffff_ffff_f000) as usize;
        }
        true
    }

    fn user_byte(&self, va: usize, writable: bool) -> Result<usize, i64> {
        if va >= 1 << 47 {
            return Err(yarixos_abi::err::FAULT);
        }
        let mut table = self.0;
        for shift in [39, 30, 21, 12] {
            // SAFETY: all present intermediate tables are owned, identity-mapped frames.
            let entry = unsafe { *((table as *const u64).add((va >> shift) & 511)) };
            if entry & (USER | 1) != USER | 1 || writable && entry & WRITE == 0 {
                return Err(yarixos_abi::err::FAULT);
            }
            table = (entry & 0x000f_ffff_ffff_f000) as usize;
        }
        Ok(table + (va & 4095))
    }

    pub fn copy_in(&self, va: usize, out: &mut [u8]) -> Result<(), i64> {
        let mut n = 0;
        while n < out.len() {
            let pa = self.user_byte(va.checked_add(n).ok_or(yarixos_abi::err::FAULT)?, false)?;
            let count = (4096 - (pa & 4095)).min(out.len() - n);
            // SAFETY: translated readable frame and disjoint bounded kernel buffer.
            unsafe {
                core::ptr::copy_nonoverlapping(pa as *const u8, out.as_mut_ptr().add(n), count);
            }
            n += count;
        }
        Ok(())
    }

    pub fn copy_out(&self, va: usize, data: &[u8]) -> Result<(), i64> {
        let mut n = 0;
        while n < data.len() {
            let pa = self.user_byte(va.checked_add(n).ok_or(yarixos_abi::err::FAULT)?, true)?;
            let count = (4096 - (pa & 4095)).min(data.len() - n);
            // SAFETY: translated writable user frame and disjoint bounded kernel buffer.
            unsafe {
                core::ptr::copy_nonoverlapping(data.as_ptr().add(n), pa as *mut u8, count);
            }
            n += count;
        }
        Ok(())
    }
}

impl Root {
    fn private_leaf(&self, va: usize) -> Option<*mut u64> {
        if va >= 1 << 47 { return None; }
        let mut table = self.0;
        for shift in [39, 30, 21, 12] {
            // SAFETY: present user-owned page tables are identity mapped on the boot CPU.
            let ptr = unsafe { (table as *mut u64).add((va >> shift) & 511) };
            // SAFETY: the table entry is in bounds for this page.
            let entry = unsafe { *ptr };
            if entry & 1 == 0 { return None; }
            if shift == 12 { return (entry & (USER | NO_ACCESS) != 0).then_some(ptr); }
            if entry & USER == 0 { return None; }
            table = (entry & 0x000f_ffff_ffff_f000) as usize;
        }
        None
    }

    pub fn protect_private(&self, va: usize, flags: u64) -> bool {
        let Some(ptr) = self.private_leaf(va) else { return false };
        // SAFETY: an owned user leaf was found, and the single boot CPU serializes changes.
        unsafe {
            *ptr = (*ptr & 0x000f_ffff_ffff_f000) | 1 | flags;
            core::arch::asm!("invlpg [{}]", in(reg) va, options(nostack));
        }
        true
    }
    /// Release a leaf allocated by Linux anonymous mmap (never a borrowed VMO).
    pub fn release_private(&self, va:usize) {
        let leaf = self.private_leaf(va).expect("owned mmap leaf");
        // SAFETY: this is a present leaf owned by the tracked private mapping.
        let pa = (unsafe { *leaf } & 0x000f_ffff_ffff_f000) as usize;
        self.unmap_user(va);
        let mut owned=self.1.borrow_mut();
        let idx=owned.iter().position(|f|f.0==pa).expect("private mmap backing");
        owned.swap_remove(idx);
    }
    pub fn unmap_user(&self, va: usize) {
        let mut table = self.0;
        for shift in [39, 30, 21, 12] {
            // SAFETY: this exclusively owned address space has a present mapping here.
            let e = unsafe { &mut *((table as *mut u64).add((va >> shift) & 511)) };
            assert!(*e & USER != 0 || (shift == 12 && *e & NO_ACCESS != 0));
            if shift == 12 {
                *e = 0;
                // SAFETY: invalidates the removed user mapping on the only active CPU.
                unsafe {
                    core::arch::asm!("invlpg [{}]",in(reg)va,options(nostack));
                }
                return;
            }
            table = (*e & 0x000f_ffff_ffff_f000) as usize;
        }
    }
}

pub fn can_log()->bool{
    !FRAMES.locked.load(Ordering::Relaxed)&&available()>2048
}
