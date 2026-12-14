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
    heap: UnsafeCell<Heap>,
    locked: AtomicBool,
    buddy: UnsafeCell<Option<Buddy>>,
}
// SAFETY: locked serializes every access, including heap allocations.
unsafe impl Sync for Frames {}
#[global_allocator]
static FRAMES: Frames = Frames {
    heap: UnsafeCell::new(Heap::new()),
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
// Partial slabs have an intrusive list header in slot zero. One bitmap covers
// all remaining slots. Full slabs leave the list and empty ones return to buddy.
#[repr(C)]
struct Slab {
    prev: usize,
    next: usize,
    free: u64,
}
#[derive(Default)]
struct Heap {
    heads: [usize; 5],
    info: yarixos_abi::MemInfo,
}
impl Heap {
    const fn new() -> Self {
        // SAFETY: Heap contains only integer counters and null list heads.
        unsafe { core::mem::zeroed() }
    }
    fn mask(size: usize) -> u64 {
        (u64::MAX >> (64 - 4096 / size)) & !1
    }
    fn unlink(&mut self, class: usize, slab: &Slab) {
        // SAFETY: both neighbors belong to this class, exclusively under FRAMES.
        unsafe {
            if slab.prev == 0 {
                self.heads[class] = slab.next;
            } else {
                (*(slab.prev as *mut Slab)).next = slab.next;
            }
            if slab.next != 0 {
                (*(slab.next as *mut Slab)).prev = slab.prev;
            }
        }
    }
    fn link(&mut self, class: usize, addr: usize, slab: &mut Slab) {
        slab.prev = 0;
        slab.next = self.heads[class];
        if slab.next != 0 {
            // SAFETY: the old head is a distinct live partial slab under FRAMES.
            unsafe { (*(slab.next as *mut Slab)).prev = addr };
        }
        self.heads[class] = addr;
    }
    fn take(&mut self, b: &mut Buddy, size: usize) -> Option<usize> {
        let addr = if size > 1024 {
            let p = b.alloc(order_for(size.div_ceil(4096)))?;
            self.info.heap_footprint += size as u64;
            p << 12
        } else {
            let class = size.trailing_zeros() as usize - 6;
            let mut page = self.heads[class];
            if page == 0 {
                page = b.alloc(0)? << 12;
                // SAFETY: fresh aligned identity-mapped page, slot zero reserved.
                let slab = unsafe {
                    let header = page as *mut Slab;
                    header.write(Slab { prev: 0, next: 0, free: Self::mask(size) });
                    &mut *header
                };
                self.link(class, page, slab);
                self.info.slab_pages += 1;
                self.info.slabs_made += 1;
                self.info.heap_footprint += 4096;
            }
            // SAFETY: a nonempty partial list owns this page under FRAMES.
            let slab = unsafe { &mut *(page as *mut Slab) };
            let index = slab.free.trailing_zeros() as usize;
            slab.free &= slab.free - 1;
            if slab.free == 0 {
                self.unlink(class, slab);
            }
            page + index * size
        };
        self.info.heap_in_use += size as u64;
        Some(addr)
    }
    fn give(&mut self, b: &mut Buddy, addr: usize, size: usize) {
        self.info.heap_in_use -= size as u64;
        if size > 1024 {
            self.info.heap_footprint -= size as u64;
            b.free(addr >> 12, order_for(size.div_ceil(4096)));
            return;
        }
        let class = size.trailing_zeros() as usize - 6;
        let page = addr & !4095;
        // SAFETY: matching allocation layout identifies a live slab, slot zero
        // never overlaps any object handed to callers. FRAMES serializes writes.
        let slab = unsafe { &mut *(page as *mut Slab) };
        if slab.free == 0 {
            self.link(class, page, slab);
        }
        slab.free |= 1 << ((addr - page) / size);
        if slab.free == Self::mask(size) {
            self.unlink(class, slab);
            self.info.slab_pages -= 1;
            self.info.slabs_freed += 1;
            self.info.heap_footprint -= 4096;
            b.free(page >> 12, 0);
        }
    }
}
fn class_size(l: Layout) -> usize {
    let size = l.size().max(l.align()).max(64).next_power_of_two();
    if size == 2048 { 4096 } else { size }
}
// SAFETY: each slot is aligned to its power-of-two size. The allocator lock
// serializes buddy and slab access and the same layout identifies the class.
unsafe impl GlobalAlloc for Frames {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        self.access(|b| {
            // SAFETY: access holds the exclusive allocator lock.
            let heap = unsafe { &mut *self.heap.get() };
            b.as_mut()
                .and_then(|b| heap.take(b, class_size(l)))
                .map_or(core::ptr::null_mut(), |p| p as _)
        })
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        self.access(|b| {
            // SAFETY: access holds the exclusive allocator lock.
            let heap = unsafe { &mut *self.heap.get() };
            heap.give(b.as_mut().unwrap(), p as usize, class_size(l));
        })
    }
}
pub fn memory_info() -> yarixos_abi::MemInfo {
    FRAMES.access(|slot| {
        let b = slot.as_ref().unwrap();
        // SAFETY: heap accounting is copied under the exclusive allocator lock.
        let mut info = unsafe { (*FRAMES.heap.get()).info };
        info.free_ram = (b.free_count() * 4096) as u64;
        info.total_ram = (b.managed_count() * 4096) as u64;
        let hist = b.histogram();
        info.free_blocks[..hist.len()].copy_from_slice(&hist);
        info
    })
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
// A full, immutable system-image page. Never returned to the buddy allocator.
const IMAGE_PAGE: u64 = 1 << 10;
/// Software-only leaf bit. The cloned VMO mapping retains ownership across fork.
pub const SHARED: u64 = 1 << 52;
// Software PTE bit. A private, logically writable mapping of immutable storage.
pub(super) const COPY_ON_WRITE: u64 = 1 << 11;
#[repr(align(4096))]
struct ZeroPage([u8; 4096]);
static ZERO: ZeroPage = ZeroPage([0; 4096]);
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
// Only immutable system-image native segments can join a shared text group.
pub struct Text {
    pub image: &'static [u8],
    pub pages: alloc::vec::Vec<FramePage>,
}
pub struct Root(pub usize, core::cell::RefCell<alloc::vec::Vec<FramePage>>,
    core::cell::Cell<u64>, pub core::cell::OnceCell<alloc::rc::Rc<Text>>,
    pub core::cell::OnceCell<alloc::rc::Rc<Text>>,
    // Only forked roots allocate entries. Frame lifetime is independent of parent exit.
    core::cell::RefCell<alloc::collections::BTreeMap<usize, alloc::rc::Rc<FramePage>>>);
impl Root {
    /// Snapshot user leaves into a fresh root; supervisor identity mappings stay private to the kernel.
    pub fn fork(&self, image: usize, borrowed: impl Fn(usize, usize) -> bool) -> Result<Self,i64> {
        fn walk(table:usize,shift:usize,base:usize,out:&mut alloc::vec::Vec<(usize,usize,u64)>) {
            for i in 0..512 {
                // SAFETY: only present user table entries are followed; each table has 512 entries.
                let e=unsafe { *((table as *const u64).add(i)) };
                if e & 1 == 0 || (e & USER == 0 && !(shift == 12 && e & NO_ACCESS != 0)) {continue}
                let pa=(e & 0x000f_ffff_ffff_f000) as usize;
                let va=base | i<<shift;
                if shift==12 {out.push((va,pa,e & (WRITE|NX|USER|NO_ACCESS|IMAGE_PAGE|COPY_ON_WRITE|SHARED)));} else {walk(pa,shift-9,va,out);}
            }
        }
        let mut leaves=alloc::vec::Vec::new();
        walk(self.0,39,0,&mut leaves);
        // Writable user data can be shared until a store. Reserve only the
        // page tables and the executable frames we actually need to duplicate.
        let private = leaves.iter().filter(|(_,_,flags)| flags & (IMAGE_PAGE | NX) == 0).count();
        if available() < private + leaves.len().div_ceil(4) + 1536 {return Err(yarixos_abi::err::NO_MEMORY);}
        let root=Self::kernel(image);
        if let Some(text) = self.3.get() { let _ = root.3.set(text.clone()); }
        if let Some(text) = self.4.get() { let _ = root.4.set(text.clone()); }
        let mut owned = self.1.borrow_mut();
        let mut shared = self.5.borrow_mut();
        // Index owned pages once. Avoid scanning the entire working set per leaf.
        let mut index: alloc::collections::BTreeMap<_,_> = owned.iter().enumerate()
            .map(|(i, page)| (page.0, i)).collect();
        for (va,src,flags) in leaves {
            if let Some(page) = shared.get(&va) {
                root.5.borrow_mut().insert(va, page.clone());
            }
            if flags & (IMAGE_PAGE | SHARED) != 0 {
                root.map_borrowed(va, src, flags);
                continue;
            }
            if (flags & NX != 0 || flags & WRITE == 0) && (index.contains_key(&src) || borrowed(va, src)) {
                // A native VMO already has a shared owner in both mapping tables.
                if let Some(i) = index.remove(&src) {
                    let page = alloc::rc::Rc::new(owned.swap_remove(i));
                    if let Some(moved) = owned.get(i) { index.insert(moved.0, i); }
                    shared.insert(va, page.clone());
                    root.5.borrow_mut().insert(va, page);
                    self.2.set(self.2.get() - 1);
                }
                // Reuse the immutable-image write fault path for a shared private frame.
                let leaf = self.private_leaf(va).expect("present fork leaf");
                let mut bits = flags | IMAGE_PAGE;
                if bits & WRITE != 0 { bits = (bits & !WRITE) | COPY_ON_WRITE; }
                // SAFETY: boot CPU owns both tables. Revoke parent writes before publishing child.
                unsafe {
                    *leaf = src as u64 | bits | 1;
                    core::arch::asm!("invlpg [{}]", in(reg) va, options(nostack));
                }
                root.map_borrowed(va, src, bits);
                continue;
            }
            if available() <= 1536 { return Err(yarixos_abi::err::NO_MEMORY); }
            let dst=pages(0);
            // SAFETY: exclusively owned fresh frame and a live user frame on the single boot CPU.
            unsafe {core::ptr::copy_nonoverlapping(src as *const u8,dst as *mut u8,4096);}
            root.map(va,dst,flags);
        }
        Ok(root)
    }
    pub fn private_bytes(&self) -> u64 { self.2.get() * 4096 }
    pub fn new() -> Self {
        {
            let page = pages(0);
            Self(page, core::cell::RefCell::new(alloc::vec![FramePage(page)]), Default::default(), Default::default(), Default::default(), Default::default())
        }
    }
    pub fn map(&self, va: usize, pa: usize, flags: u64) {
        if flags & (USER | NO_ACCESS) != 0 {
            self.1.borrow_mut().push(FramePage(pa));
            self.2.set(self.2.get() + 1);
        }
        self.map_borrowed(va, pa, flags);
    }
    pub fn map_zero(&self, va: usize, flags: u64) {
        let flags = if flags & WRITE == 0 { flags } else { (flags & !WRITE) | COPY_ON_WRITE };
        self.map_image(va, &ZERO.0, flags);
    }

    pub fn map_image(&self, va: usize, bytes: &'static [u8], flags: u64) {
        assert_eq!(bytes.len(), 4096);
        assert_eq!(flags & WRITE, 0);
        self.map_borrowed(va, bytes.as_ptr() as usize, flags | IMAGE_PAGE);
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
            } else if flags & (USER | NO_ACCESS) != 0 && *e & USER == 0 {
                // The supervisor subtree belongs to the immutable boot template.
                // Copy just this level before adding the first user mapping here.
                let src = (*e & 0x000f_ffff_ffff_f000) as usize;
                let table = pages(0);
                // SAFETY: both aligned tables are identity mapped on the boot CPU.
                // The fresh destination is private. Existing supervisor leaves stay supervisor-only.
                unsafe { core::ptr::copy_nonoverlapping(src as *const u8, table as *mut u8, 4096); }
                self.1.borrow_mut().push(FramePage(table));
                *e = table as u64 | WRITE | 1;
            }
            if flags & (USER | NO_ACCESS) != 0 { *e |= USER; }
            page = (*e & 0x000f_ffff_ffff_f000) as usize;
        }
    }
    pub fn kernel(image: usize) -> Self {
        // All roots use the same boot image, physical window and device maps.
        // The boot CPU initializes these tables once and retains them for the boot.
        use core::sync::atomic::{AtomicUsize, Ordering};
        static TEMPLATE: AtomicUsize = AtomicUsize::new(0);
        let mut source = TEMPLATE.load(Ordering::Acquire);
        if source == 0 {
            let template = Self::supervisor(image);
            source = template.0;
            core::mem::forget(template);
            TEMPLATE.store(source, Ordering::Release);
        }
        let root = Self::new();
        // SAFETY: source is the permanent supervisor-only PML4. The destination
        // is a new, disjoint frame and has no user-visible aliases.
        unsafe { core::ptr::copy_nonoverlapping(source as *const u8, root.0 as *mut u8, 4096); }
        root
    }

    fn supervisor(image: usize) -> Self {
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
            if shift == 12 && writable && entry & COPY_ON_WRITE != 0 {
                if !self.resolve_write(va) { return Err(yarixos_abi::err::NO_MEMORY); }
                return self.user_byte(va, true);
            }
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
    pub(super) fn futex_key(&self, va: usize) -> usize {
        if let Some(ptr) = self.private_leaf(va) {
            // SAFETY: the boot CPU serializes page table operations.
            let entry = unsafe { *ptr };
            if entry & (USER | SHARED) == USER | SHARED {
                return (1 << 63) | (entry as usize & 0x000f_ffff_ffff_f000) | (va & 4095);
            }
        }
        va
    }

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

    /// Both a ring-3 store and copy_out must materialize the same private page.
    pub fn resolve_write(&self, va: usize) -> bool {
        if va >= 1 << 47 { return false; }
        let Some(ptr) = self.private_leaf(va) else { return false };
        // SAFETY: private_leaf checked this present leaf on the single boot CPU.
        let old = unsafe { *ptr };
        let needed = IMAGE_PAGE | COPY_ON_WRITE | USER | NX;
        if old & needed != needed { return false; }
        self.change_private(va, USER | WRITE | NX, true)
    }

    pub fn discard_zero(&self, va: usize) -> bool {
        let Some(leaf) = self.private_leaf(va) else { return false };
        // SAFETY: the caller verified a tracked lazy mapping on the serialized boot CPU.
        let old = unsafe { *leaf };
        let mut flags = old & (USER | NX | WRITE | NO_ACCESS);
        if old & COPY_ON_WRITE != 0 { flags |= WRITE; }
        self.release_private(va);
        self.map_zero(va, flags);
        true
    }

    pub fn protect_private(&self, va: usize, flags: u64) -> bool {
        self.change_private(va, flags, false)
    }

    fn change_private(&self, va: usize, mut flags: u64, materialize: bool) -> bool {
        let Some(ptr) = self.private_leaf(va) else { return false };
        // SAFETY: private_leaf validated a present user leaf on the boot CPU.
        let old = unsafe { *ptr };
        let mut backing = old & (0x000f_ffff_ffff_f000 | IMAGE_PAGE | SHARED);
        if !materialize && old & IMAGE_PAGE != 0 && flags & WRITE != 0 {
            flags = (flags & !WRITE) | COPY_ON_WRITE;
        }
        if old & IMAGE_PAGE != 0 && flags & WRITE != 0 {
            // mprotect must never grant write access to system-image storage.
            if available() <= 1536 { return false; }
            let dst = pages(0);
            let src = (old & 0x000f_ffff_ffff_f000) as *const u8;
            // SAFETY: IMAGE_PAGE denotes a complete immutable image page and
            // the new frame is exclusively owned and disjoint from the image.
            unsafe { core::ptr::copy_nonoverlapping(src, dst as *mut u8, 4096); }
            self.1.borrow_mut().push(FramePage(dst));
            self.2.set(self.2.get() + 1);
            self.5.borrow_mut().remove(&(va & !4095));
            backing = dst as u64;
        }
        // SAFETY: the boot CPU serializes page-table edits and invalidation.
        unsafe {
            *ptr = backing | 1 | flags;
            core::arch::asm!("invlpg [{}]", in(reg) va, options(nostack));
        }
        true
    }
    /// The VMO owns the original frame. A private write may have replaced it.
    pub fn unmap_vmo(&self, va: usize, original: usize) {
        let leaf = self.private_leaf(va).expect("tracked VMO leaf");
        // SAFETY: the validated leaf belongs to this address space on the boot CPU.
        let pa = (unsafe { *leaf } & 0x000f_ffff_ffff_f000) as usize;
        if pa == original { self.unmap_user(va); } else { self.release_private(va); }
    }

    /// Release a Linux mapping, dropping only privately owned frames.
    pub fn release_private(&self, va:usize) {
        let leaf = self.private_leaf(va).expect("owned mmap leaf");
        // SAFETY: this is a present leaf owned by the tracked private mapping.
        let entry = unsafe { *leaf };
        self.unmap_user(va);
        if entry & IMAGE_PAGE != 0 { return; }
        let pa = (entry & 0x000f_ffff_ffff_f000) as usize;
        let mut owned=self.1.borrow_mut();
        let idx=owned.iter().position(|f|f.0==pa).expect("private mmap backing");
        owned.swap_remove(idx);
        self.2.set(self.2.get() - 1);
    }
    pub fn unmap_user(&self, va: usize) {
        self.5.borrow_mut().remove(&(va & !4095));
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
