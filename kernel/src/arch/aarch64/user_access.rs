//! Faultable user memory access routines. Shared wrappers validate lengths.
use core::arch::global_asm;
global_asm!(
    r#"
.section .text
.balign 16
.global user_access_start
user_access_start:

// x0 = dst (kernel), x1 = src (user), x2 = len -> x0 = 0 (ok) / 1 (fault). Unaligned
// accesses are fine on Normal memory (SCTLR_EL1.A = 0).
.global user_copy_from_asm
user_copy_from_asm:
    cmp     x2, #8
    b.lo    2f
1:  ldtr    x3, [x1]
    add     x1, x1, #8
    str     x3, [x0], #8
    sub     x2, x2, #8
    cmp     x2, #8
    b.hs    1b
2:  cbz     x2, 4f
3:  ldtrb   w3, [x1]
    add     x1, x1, #1
    strb    w3, [x0], #1
    subs    x2, x2, #1
    b.ne    3b
4:  mov     x0, #0
    ret

// x0 = dst (user), x1 = src (kernel), x2 = len -> x0 = 0 (ok) / 1 (fault).
.global user_copy_to_asm
user_copy_to_asm:
    cmp     x2, #8
    b.lo    2f
1:  ldr     x3, [x1], #8
    sttr    x3, [x0]
    add     x0, x0, #8
    sub     x2, x2, #8
    cmp     x2, #8
    b.hs    1b
2:  cbz     x2, 4f
3:  ldrb    w3, [x1], #1
    sttrb   w3, [x0]
    add     x0, x0, #1
    subs    x2, x2, #1
    b.ne    3b
4:  mov     x0, #0
    ret

// x0 = address, w1 = value: a *privileged* store (self-test of PAN only).
.global pan_probe_store_asm
pan_probe_store_asm:
    str     w1, [x0]
    mov     x0, #0
    ret

// x0 = user address (4-byte aligned) -> x0 = value, x1 = 0 ok / 1 fault. An unprivileged load
// followed by a barrier: acquire ordering, like LDAR.
.global user_load_u32_asm
user_load_u32_asm:
    ldtr    w0, [x0]
    dmb     ish
    mov     x1, #0
    ret

.global user_access_end
user_access_end:

// Fault landing pads (outside the covered range).
.global user_copy_fault
user_copy_fault:
    mov     x0, #1
    ret
.global user_load_fault
user_load_fault:
    mov     x0, #0
    mov     x1, #1
    ret
"#
);

use core::sync::atomic::{AtomicBool, Ordering};
unsafe extern "C" {
    pub(crate) fn user_copy_from_asm(dst: *mut u8, src: *const u8, len: usize) -> u64;
    pub(crate) fn user_copy_to_asm(dst: *mut u8, src: *const u8, len: usize) -> u64;
    fn pan_probe_store_asm(addr: usize, v: u32) -> u64;
    pub(crate) fn user_load_u32_asm(addr: usize) -> U32Result;
    static user_access_start: u8;
    static user_access_end: u8;
}

#[repr(C)]
pub(crate) struct U32Result {
    pub value: u64,
    pub fault: u64,
}

fn addr_of(f: unsafe extern "C" fn()) -> usize {
    f as usize
}

unsafe extern "C" {
    fn user_copy_fault();
    fn user_load_fault();
}

/// If `pc` is inside a user-access routine, returns the address to resume at after an
/// unrecoverable fault.
pub fn fixup_target(pc: u64) -> Option<u64> {
    let start = &raw const user_access_start as u64;
    let end = &raw const user_access_end as u64;
    if !(start..end).contains(&pc) {
        return None;
    }
    let load = user_load_u32_asm as *const () as u64;
    if pc >= load {
        Some(addr_of(user_load_fault) as u64)
    } else {
        Some(addr_of(user_copy_fault) as u64)
    }
}

/// True if `pc` is inside a user-access routine (faults there may touch user memory).
pub fn in_user_access(pc: u64) -> bool {
    fixup_target(pc).is_some()
}

/// The kernel runs with PAN set (see the module docs); recorded once at boot by [`init`].
static PAN: AtomicBool = AtomicBool::new(false);

/// Records whether the boot code enabled PAN (it does whenever the CPU has it).
pub fn init() {
    PAN.store(crate::arch::cpu::has_pan(), Ordering::Relaxed);
}

/// Is PAN enforced (kernel accesses to user memory outside these routines fault)?
pub fn pan_enabled() -> bool {
    PAN.load(Ordering::Relaxed)
}

crate::ktest!(
    fn pan_blocks_kernel_access_to_user_memory() {
        use crate::mm::{AddressSpace, MapFlags, PAGE_SIZE, VirtAddr, frame::PhysPages, vm};
        if !PAN.load(Ordering::Relaxed) {
            crate::kprint!("  no PAN on this CPU, skipped\n");
            return;
        }
        let mut asp = AddressSpace::new().expect("address space");
        let page = PhysPages::zeroed(1).expect("frame");
        let va = 0x4000_0000usize;
        asp.map(
            VirtAddr::new(va),
            page.pa(),
            PAGE_SIZE,
            MapFlags::RW | MapFlags::USER,
        )
        .expect("map");
        let _irq = crate::sync::IrqGuard::new(); // keep our TTBR0 installed
        asp.activate();
        let src = 0x1234_5678u32.to_le_bytes();
        // A privileged store faults (PAN) and the fixup reports it.
        // SAFETY: the store is covered by the fault fixup.
        let raw = unsafe { pan_probe_store_asm(va, 0xdead) };
        // The unprivileged user-access routines are unaffected.
        let ok = crate::proc::usercopy::copy_to_user(va, &src);
        vm::activate_kernel_only();
        assert_eq!(raw, 1, "kernel wrote user memory with PAN set");
        assert_eq!(ok, Ok(()));
        // SAFETY: our own frame through the direct map.
        let seen = unsafe { (page.as_mut_ptr() as *const u32).read_volatile() };
        assert_eq!(seen, 0x1234_5678);
    }
);
