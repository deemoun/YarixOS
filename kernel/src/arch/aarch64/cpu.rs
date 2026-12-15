//! Thin wrappers around CPU registers and instructions.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

/// DAIF.I — IRQ mask bit.
const DAIF_I: u64 = 1 << 7;

/// PSTATE.DIT as it appears in SPSR (bit 24).
pub const PSTATE_DIT: u64 = 1 << 24;

/// FEAT_DIT (ARMv8.4 data-independent timing) implemented? (`ID_AA64PFR0_EL1.DIT`, bits
/// 51:48.) Apple Silicon has it (HVF passes it through); QEMU's cortex-a72 does not.
pub fn has_dit() -> bool {
    let v: u64;
    // SAFETY: read-only ID register.
    unsafe {
        asm!("mrs {0}, id_aa64pfr0_el1", out(reg) v, options(nomem, nostack, preserves_flags))
    };
    (v >> 48) & 0xf != 0
}

/// Sets PSTATE.DIT on this CPU if it has FEAT_DIT: the listed data-processing, multiply and
/// load/store instructions then take a time independent of their data (on Apple cores it
/// also stops the data memory-dependent prefetcher). Returns whether it did. The bit is
/// unchanged by exception entry and restored from SPSR on exception return, so each user
/// thread carries its own copy (set in its initial SPSR, see `TrapFrame::new_user`).
///
/// The boot CPU decides for all (`off`: the `nodit` boot argument, for measurements); later
/// CPUs and every new user thread follow.
pub fn enable_dit(off: bool) -> bool {
    if off || !has_dit() {
        return false;
    }
    DIT_ON.store(true, Ordering::Relaxed);
    // SAFETY: MSR to DIT (op0=3, op1=3, CRn=4, CRm=2, op2=5), present per the check above;
    // it changes only the timing contract of later instructions.
    unsafe {
        asm!("msr s3_3_c4_c2_5, {0}", in(reg) PSTATE_DIT, options(nomem, nostack, preserves_flags))
    };
    true
}

static DIT_ON: AtomicBool = AtomicBool::new(false);

/// Whether DIT was turned on at boot (new user threads get it in their SPSR).
pub fn dit_on() -> bool {
    DIT_ON.load(Ordering::Relaxed)
}

/// The current PSTATE.DIT (only meaningful with FEAT_DIT; reads 0 otherwise).
pub fn dit() -> bool {
    if !has_dit() {
        return false;
    }
    let v: u64;
    // SAFETY: MRS from DIT, present per the check above.
    unsafe { asm!("mrs {0}, s3_3_c4_c2_5", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v & PSTATE_DIT != 0
}

/// Masks IRQs and returns the previous DAIF value.
#[inline(always)]
/// Privileged Access Never (ARMv8.1) implemented? The boot code then runs the kernel with
/// `PSTATE.PAN` set (and `SCTLR_EL1.SPAN` clear, so every exception sets it again).
pub fn has_pan() -> bool {
    let v: u64;
    // SAFETY: read-only ID register.
    unsafe {
        asm!("mrs {0}, id_aa64mmfr1_el1", out(reg) v, options(nomem, nostack, preserves_flags))
    };
    (v >> 20) & 0xf != 0
}

pub fn irq_save() -> u64 {
    let daif: u64;
    // SAFETY: reading DAIF and masking IRQs has no memory effects; the compiler barrier
    // (no `nomem`) keeps memory accesses inside the critical section.
    unsafe {
        asm!("mrs {0}, daif", "msr daifset, #2", out(reg) daif, options(nostack, preserves_flags))
    };
    daif
}

/// Writes DAIF back (only use values obtained from [`irq_save`]).
#[inline(always)]
pub fn irq_restore(daif: u64) {
    // SAFETY: restores a mask state previously read from DAIF.
    unsafe { asm!("msr daif, {0}", in(reg) daif, options(nostack, preserves_flags)) };
}

#[inline(always)]
pub fn saved_irqs_masked(daif: u64) -> bool {
    daif & DAIF_I != 0
}

#[inline(always)]
pub fn irqs_enabled() -> bool {
    let daif: u64;
    // SAFETY: reading DAIF has no side effects.
    unsafe { asm!("mrs {0}, daif", out(reg) daif, options(nomem, nostack, preserves_flags)) };
    daif & DAIF_I == 0
}

#[inline(always)]
pub fn irq_enable() {
    // SAFETY: unmasking IRQs; callers only do this where interrupts may be taken.
    unsafe { asm!("msr daifclr, #2", options(nostack, preserves_flags)) };
}

#[inline(always)]
pub fn irq_disable() {
    // SAFETY: masking IRQs is always safe.
    unsafe { asm!("msr daifset, #2", options(nostack, preserves_flags)) };
}

/// Waits for an interrupt. With IRQs masked a pending IRQ still ends the wait.
#[inline(always)]
pub fn wfi() {
    // SAFETY: WFI only suspends execution until an interrupt/event.
    unsafe { asm!("dsb sy", "wfi", options(nostack, preserves_flags)) };
}

pub fn halt() -> ! {
    irq_disable();
    loop {
        wfi();
    }
}

#[inline(always)]
pub fn mpidr() -> u64 {
    let v: u64;
    // SAFETY: MPIDR_EL1 is a read-only ID register.
    unsafe { asm!("mrs {0}, mpidr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// MPIDR affinity fields only (Aff3..Aff0), as used by PSCI and the GIC.
#[inline]
pub fn mpidr_affinity(mpidr: u64) -> u64 {
    mpidr & 0xff_00ff_ffff
}

#[inline(always)]
pub fn percpu_base() -> usize {
    let v: usize;
    // SAFETY: TPIDR_EL1 holds the per-CPU pointer; reading it has no side effects.
    unsafe { asm!("mrs {0}, tpidr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// # Safety
/// `v` must point to this CPU's `PerCpu` block, which must outlive the CPU.
pub unsafe fn set_percpu_base(v: usize) {
    // SAFETY: guaranteed by the caller.
    unsafe { asm!("msr tpidr_el1, {0}", in(reg) v, options(nostack, preserves_flags)) };
}

#[inline(always)]
pub fn isb() {
    // SAFETY: barrier only.
    unsafe { asm!("isb", options(nostack, preserves_flags)) };
}

#[inline(always)]
pub fn dsb_ish() {
    // SAFETY: barrier only.
    unsafe { asm!("dsb ish", options(nostack, preserves_flags)) };
}

/// Smallest data cache line size in bytes (CTR_EL0.DminLine).
pub fn dcache_line_size() -> usize {
    let ctr: u64;
    // SAFETY: CTR_EL0 is a read-only ID register.
    unsafe { asm!("mrs {0}, ctr_el0", out(reg) ctr, options(nomem, nostack, preserves_flags)) };
    4 << ((ctr >> 16) & 0xf)
}

/// Cleans `[addr, addr+len)` to the point of coherency, so a CPU running with its MMU off (or a
/// non-coherent observer) sees the data.
pub fn dcache_clean_poc(addr: usize, len: usize) {
    let line = dcache_line_size();
    let mut p = addr & !(line - 1);
    while p < addr + len {
        // SAFETY: cache maintenance by VA on mapped kernel memory has no architectural effect
        // on memory contents.
        unsafe { asm!("dc cvac, {0}", in(reg) p, options(nostack, preserves_flags)) };
        p += line;
    }
    // SAFETY: barrier only.
    unsafe { asm!("dsb sy", options(nostack, preserves_flags)) };
}

/// Cleans `[addr, addr+len)` to the point of unification (before executing code written
/// through the data side).
pub fn dcache_clean_pou(addr: usize, len: usize) {
    let line = dcache_line_size();
    let mut p = addr & !(line - 1);
    while p < addr + len {
        // SAFETY: cache maintenance by VA on mapped memory does not change its contents.
        unsafe { asm!("dc cvau, {0}", in(reg) p, options(nostack, preserves_flags)) };
        p += line;
    }
    // SAFETY: barrier only.
    unsafe { asm!("dsb ish", options(nostack, preserves_flags)) };
}

/// Invalidates all instruction caches (inner shareable domain).
pub fn icache_invalidate_all() {
    // SAFETY: I-cache invalidation has no effect on memory contents.
    unsafe {
        asm!(
            "ic ialluis",
            "dsb ish",
            "isb",
            options(nostack, preserves_flags)
        )
    };
}

pub fn read_esr() -> u64 {
    let v: u64;
    // SAFETY: reading a syndrome register.
    unsafe { asm!("mrs {0}, esr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

pub fn current_el() -> u64 {
    let v: u64;
    // SAFETY: reading CurrentEL.
    unsafe { asm!("mrs {0}, CurrentEL", out(reg) v, options(nomem, nostack, preserves_flags)) };
    (v >> 2) & 3
}

pub fn midr() -> u64 {
    let v: u64;
    // SAFETY: read-only ID register.
    unsafe { asm!("mrs {0}, midr_el1", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

crate::ktest!(
    fn dit_set_for_kernel_and_new_user_threads() {
        let tf = crate::arch::TrapFrame::new_user(0x20_0000, 0x30_0000, 0);
        if !dit_on() {
            assert_eq!(tf.spsr & PSTATE_DIT, 0);
            crate::kprint!("  FEAT_DIT absent or nodit: not used\n");
            return;
        }
        assert!(has_dit() && dit(), "PSTATE.DIT clear on this CPU");
        assert_ne!(
            tf.spsr & PSTATE_DIT,
            0,
            "new user threads must start with DIT"
        );
        // It survives a context switch (another thread runs in between).
        crate::sched::yield_now();
        crate::sched::sleep(core::time::Duration::from_millis(1));
        assert!(dit(), "PSTATE.DIT lost across a context switch");
    }
);

#[inline]
pub fn device_barrier() {
    // SAFETY: full-system ordering of DMA accesses, no register or stack changes.
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) }
}

pub use wfi as wait_for_interrupt;

/// Discard speculative CPU fills after a device has finished writing.
///
/// # Safety
/// The range starts on a cache line boundary. The caller owns every
/// intersecting line, with no dirty CPU data and no DMA in progress.
pub unsafe fn invalidate_dma(base: usize, len: usize) {
    let line = dcache_line_size();
    debug_assert!(base.is_multiple_of(line));
    for offset in (0..len).step_by(line) {
        // SAFETY: caller guarantees exclusive ownership of the entire line.
        unsafe { asm!("dc ivac, {}",in(reg) base+offset,options(nostack)) };
    }
    device_barrier();
}

pub fn set_user_tls(address:u64) {
    // SAFETY: TPIDR_EL0 holds a user-controlled integer saved across context switches.
    unsafe { asm!("msr tpidr_el0, {}",in(reg)address,options(nostack,nomem,preserves_flags)); }
}

/// Walk only the mapped portion of the current kernel stack. Bootstrap
/// stacks outside the scheduler window get a register snapshot only.
pub fn panic_trace() {
    use crate::console::panic_write;
    use crate::mm::layout::{KSTACK_AREA_SIZE, KSTACK_BASE, KSTACK_SIZE, KSTACK_SLOT};
    let (sp, mut fp, lr): (usize, usize, usize);
    // SAFETY: read-only snapshots of this CPU's registers.
    unsafe {
        core::arch::asm!("mov {0}, sp", "mov {1}, x29", "mov {2}, x30",
            out(reg) sp, out(reg) fp, out(reg) lr, options(nostack, nomem, preserves_flags));
    }
    panic_write(format_args!("sp={sp:#x} fp={fp:#x} lr={lr:#x} esr={:#x}\n", read_esr()));
    if !(KSTACK_BASE..KSTACK_BASE + KSTACK_AREA_SIZE).contains(&sp) {
        return;
    }
    let top = (sp & !(KSTACK_SLOT - 1)) + KSTACK_SLOT;
    if sp < top - KSTACK_SIZE {
        return;
    }
    let mut low = sp;
    for depth in 0..24 {
        if fp < low || fp > top - 16 || fp % 16 != 0 {
            break;
        }
        let (next, pc): (usize, usize);
        // SAFETY: this aligned pair is entirely inside the mapped stack
        // above SP. IRQs are disabled and this CPU will never resume.
        unsafe {
            core::arch::asm!("ldp {0}, {1}, [{2}]", out(reg) next, out(reg) pc,
                in(reg) fp, options(nostack, readonly, preserves_flags));
        }
        if pc == 0 { break; }
        panic_write(format_args!("  #{depth:02} {pc:#018x}\n"));
        low = fp + 16;
        fp = next;
    }
}
