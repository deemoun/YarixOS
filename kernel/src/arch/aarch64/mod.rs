//! aarch64 (ARMv8-A) support: boot, exceptions, MMU, GIC, generic timer, PSCI.

pub mod boot;
pub mod context;
pub mod cpu;
pub mod exceptions;
pub mod fpu;
pub mod gic;
pub mod mmu;
pub mod psci;
pub mod timer;

pub use exceptions::TrapFrame;

#[cfg(feature = "pi-zero-2w")]
mod bcm2836;
mod entry;
pub mod interrupts;
pub mod layout;
pub mod mmio;
pub mod smp;
pub mod user_access;
pub use entry::finish_init;

/// ELF e_machine for native user processes (EM_AARCH64).
pub const ELF_MACHINE: u16 = 183;
