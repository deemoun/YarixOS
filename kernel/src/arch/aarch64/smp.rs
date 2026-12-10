//! Secondary CPU bring-up through PSCI CPU_ON or Pi firmware spin tables.
//!
//! Each secondary enters `secondary_entry` (boot.rs) with the MMU off, switches to the final
//! kernel page tables, then runs [`secondary_main`]: local interrupt interface, timer, idle thread.
//! Disable with the `nosmp` boot argument.

use alloc::boxed::Box;
use core::time::Duration;

use super::boot::SecondaryBoot;
#[cfg(not(feature = "pi-zero-2w"))]
use crate::arch::power;
use crate::arch::{cpu, mmu};
use crate::mm::kstack::KernelStack;
use crate::mm::{self, layout::DIRECT_MAP_BASE};
use crate::percpu::{self, MAX_CPUS};
use crate::sync::{Semaphore, SpinLock};
use crate::{bootargs, dtb, info, irq, sched, time, warn};

unsafe extern "C" {
    #[cfg(not(feature = "pi-zero-2w"))]
    fn secondary_entry();
}

/// Stack handed to each secondary (becomes its idle thread's stack).
static STACKS: SpinLock<[Option<KernelStack>; MAX_CPUS]> =
    SpinLock::new([const { None }; MAX_CPUS]);
static ONLINE_SIGNAL: Semaphore = Semaphore::new(0);

pub fn init() {
    if bootargs::has("nosmp") {
        return;
    }
    let fdt = dtb::get();
    let Some(cpus) = fdt.find_path("/cpus") else {
        return;
    };
    let me = cpu::mpidr_affinity(cpu::mpidr());
    let mut index = 1;
    for node in cpus
        .children()
        .filter(|n| n.prop_str("device_type") == Some("cpu"))
    {
        let Some((mpidr, _)) = node.reg().next() else {
            continue;
        };
        if mpidr == me {
            continue;
        }
        if index >= MAX_CPUS {
            warn!("smp: more than {} CPUs, ignoring the rest", MAX_CPUS);
            break;
        }
        #[cfg(feature = "pi-zero-2w")]
        if !(1..4).contains(&mpidr)
            || node.prop_str("enable-method") != Some("spin-table")
            || node.prop_str("status") == Some("disabled")
            || node.prop("cpu-release-addr") != Some(&(0xd8 + 8 * mpidr).to_be_bytes()[..])
            || !fdt
                .memory_regions()
                .any(|(base, size)| base == 0 && size >= 4096)
            || (0..index).any(|i| percpu::get(i).hardware_id() == mpidr)
        {
            continue;
        }
        #[cfg(not(feature = "pi-zero-2w"))]
        if node.prop_str("enable-method") != Some("psci") {
            warn!("smp: {} has no PSCI enable-method", node.name());
            continue;
        }
        if start_cpu(index, mpidr) {
            index += 1;
        } else {
            // A late secondary still owns its slot, stack and handoff.
            break;
        }
    }
    if percpu::online_count() > 1 {
        info!("smp: {} CPUs online", percpu::online_count());
    }
}

fn start_cpu(index: usize, mpidr: u64) -> bool {
    let Some(stack) = KernelStack::new() else {
        return false;
    };
    let c = percpu::init_slot(index, cpu::mpidr_affinity(mpidr));
    let boot = Box::new(SecondaryBoot {
        ttbr1: mm::kernel_space().root_token(),
        stack_top: stack.top() as u64,
        percpu: c as *const _ as u64,
        cpu_index: index as u64,
    });
    STACKS.lock()[index] = Some(stack);
    let boot_va = &*boot as *const SecondaryBoot as usize;
    // The secondary reads this with its MMU (and caches) off.
    cpu::dcache_clean_poc(boot_va, core::mem::size_of::<SecondaryBoot>());
    #[cfg(feature = "pi-zero-2w")]
    spin::release(mpidr as usize, boot_va - DIRECT_MAP_BASE);
    #[cfg(not(feature = "pi-zero-2w"))]
    {
        let entry = mm::kernel_virt_to_phys(secondary_entry as *const () as usize);
        if let Err(e) = power::cpu_on(mpidr, entry as u64, (boot_va - DIRECT_MAP_BASE) as u64) {
            warn!("smp: CPU_ON({:#x}) failed: {:?}", mpidr, e);
            STACKS.lock()[index] = None;
            return false;
        }
    }
    if !ONLINE_SIGNAL.acquire_timeout(Duration::from_secs(1)) {
        // The CPU may still come up and use `boot`; leak it rather than free it under its feet.
        core::mem::forget(boot);
        warn!("smp: cpu{} ({:#x}) did not come online", index, mpidr);
        return false;
    }
    true
}

#[unsafe(no_mangle)]
extern "C" fn secondary_main(index: usize) -> ! {
    let c = percpu::get(index);
    crate::arch::cpu::enable_dit(!crate::arch::cpu::dit_on());
    mmu::activate_user_root(mm::vm::kernel_only_root());
    irq::init_cpu();
    time::timer::init_cpu();
    let stack = STACKS.lock()[index].take();
    sched::init_cpu(c, stack);
    percpu::mark_online(c);
    ONLINE_SIGNAL.release();
    crate::debug!("smp: cpu{} online (mpidr {:#x})", index, c.hardware_id());
    sched::idle_loop()
}

// Firmware branches without a PSCI context. Bring CPUs up serially so
// the next context is published only after the previous CPU acknowledged.
#[cfg(feature = "pi-zero-2w")]
mod spin {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    static CONTEXT: AtomicUsize = AtomicUsize::new(0);
    core::arch::global_asm!(
        ".section .text, \"ax\"",
        ".global pi_spin_entry",
        "pi_spin_entry:",
        "adrp x0, {ctx}",
        "ldr x0, [x0, :lo12:{ctx}]",
        "b secondary_entry",
        ctx=sym CONTEXT,
    );
    unsafe extern "C" {
        fn pi_spin_entry();
    }
    pub(super) fn release(core: usize, context: usize) {
        CONTEXT.store(context, Ordering::Release);
        cpu::dcache_clean_poc(CONTEXT.as_ptr() as usize, 8);
        let slot = DIRECT_MAP_BASE + 0xd8 + 8 * core;
        let entry = mm::kernel_virt_to_phys(pi_spin_entry as *const () as usize);
        // SAFETY: validated firmware slot in reserved, direct-mapped RAM.
        // Publish the entry to the parked core before waking it with SEV.
        unsafe {
            (slot as *mut usize).write_volatile(entry);
            cpu::dcache_clean_poc(slot, 8);
            core::arch::asm!("dsb sy", "sev", options(nostack));
        }
    }
}
