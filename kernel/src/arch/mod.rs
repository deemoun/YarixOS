//! Static kernel port. The architecture owns the machine entry ABI,
//! translates firmware data to BootInfo and calls kernel_main. The shared
//! scheduler and memory manager never interpret register layouts.
#[cfg(target_arch = "aarch64")]
mod aarch64;

#[cfg(target_arch = "aarch64")]
pub use aarch64::{
    ELF_MACHINE, TrapFrame, context, cpu, exceptions, finish_init, fpu, interrupts, layout, mmio,
    mmu, psci as power, smp, timer, user_access,
};

#[cfg(all(target_arch = "aarch64", feature = "selftest"))]
pub use aarch64::gic;

#[cfg(not(target_arch = "aarch64"))]
compile_error!(
    "No native kernel port for this architecture. Use cargo xtask x86-live for the standalone x64 desktop."
);
