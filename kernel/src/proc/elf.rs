//! Static ELF64 (native, `ET_EXEC`) loader.
//!
//! Every `PT_LOAD` segment is validated (inside the file, inside the user image window, page
//! congruent, no overlap, never writable *and* executable) before anything is mapped.
//! Read-only segments of files that live in physical memory (the system image) are mapped
//! **zero-copy** straight from the file's VMO, so program text is shared by every process
//! running it; writable segments get a private anonymous VMO initialised from the file, with
//! the `.bss` tail left to lazy zero-fill.

use alloc::sync::Arc;

use yarixos_abi::vm as prot;

use super::vm::{MMAP_BASE, Vm};
use crate::arch::mmu::PAGE_SIZE;
use crate::object::vmo::Vmo;
use crate::object::{Error, KResult};

/// The bytes of an executable plus, when available, a VMO over them for zero-copy mapping.
pub struct Image<'a> {
    pub data: &'a dyn Fn(usize, &mut [u8]) -> KResult<()>,
    pub size: usize,
    pub vmo: Option<Arc<Vmo>>,
}

#[path = "elf_header.rs"]
mod header;
pub use header::Parsed;
use header::{PF_R, PF_W, PF_X};
pub fn parse(read: &dyn Fn(usize, &mut [u8]) -> KResult<()>, size: usize) -> KResult<Parsed> {
    header::parse(
        read,
        size,
        crate::arch::ELF_MACHINE,
        MMAP_BASE,
        Error::BAD_ELF,
    )
}

fn seg_prot(flags: u32) -> u32 {
    let mut p = 0;
    if flags & (PF_R | PF_X | PF_W) != 0 {
        p |= prot::READ;
    }
    if flags & PF_W != 0 {
        p |= prot::WRITE;
    }
    if flags & PF_X != 0 {
        p |= prot::EXEC;
    }
    p
}

/// Loads `img` into `vm`; returns the entry point.
pub fn load(vm: &Vm, img: &Image) -> KResult<usize> {
    load_at(vm,img,0)
}

pub fn load_at(vm: &Vm, img: &Image, bias: usize) -> KResult<usize> {
    let parsed = header::parse_with_bias(img.data,img.size,crate::arch::ELF_MACHINE,MMAP_BASE,Error::BAD_ELF,bias)?;
    let mut need_icache_sync = false;
    for s in &parsed.segments {
        let p = seg_prot(s.flags);
        let page_off = s.vaddr % PAGE_SIZE;
        let va = s.vaddr - page_off;
        let len = (page_off + s.memsz).next_multiple_of(PAGE_SIZE);
        let file_pages_len = (page_off + s.filesz).next_multiple_of(PAGE_SIZE);
        // Segment protections are final: `vm_protect` may only remove rights from them.
        match &img.vmo {
            // Read-only segment fully backed by the file: share the file's pages.
            Some(file) if p & prot::WRITE == 0 && file_pages_len == len => {
                vm.map(
                    file.clone(),
                    s.offset - page_off,
                    len,
                    p,
                    p,
                    Some(va),
                    false,
                )?;
            }
            _ => {
                let vmo = Vmo::new_anon(len)?;
                let mut buf = alloc::vec![0u8; s.filesz.min(64 * 1024)];
                let mut done = 0;
                while done < s.filesz {
                    let n = buf.len().min(s.filesz - done);
                    (img.data)(s.offset + done, &mut buf[..n])?;
                    vmo.write(page_off + done, &buf[..n])?;
                    done += n;
                }
                if p & prot::EXEC != 0 {
                    // Code written through the data side must reach the point of
                    // unification before it is fetched.
                    for i in 0..len / PAGE_SIZE {
                        if let Some(pa) = vmo.page_if_committed(i) {
                            crate::arch::cpu::dcache_clean_pou(pa.to_virt().as_usize(), PAGE_SIZE);
                        }
                    }
                    need_icache_sync = true;
                }
                vm.map(vmo, 0, len, p, p, Some(va), false)?;
            }
        }
    }
    if need_icache_sync {
        crate::arch::cpu::icache_invalidate_all();
    }
    Ok(parsed.entry)
}
