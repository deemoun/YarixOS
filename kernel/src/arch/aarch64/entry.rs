#[cfg(feature = "pi-zero-2w")]
use crate::pi_zero_2w;
use crate::{arch, bootargs, console, dtb, info, mm, percpu, proc, time, warn};
use arch::{cpu, power};
use mm::layout::DIRECT_MAP_BASE;

/// Rust entry point on the boot CPU, MMU on (boot page tables), IRQs masked.
#[unsafe(no_mangle)]
extern "C" fn kmain(dtb_pa: usize, kernel_pa: usize, entry_ticks: u64, entry_el: u64) -> ! {
    time::early_init(entry_ticks);
    percpu::init_slot(0, cpu::mpidr_affinity(cpu::mpidr()));

    // SAFETY: the boot page tables map the 1 GiB block holding the DTB through the direct map;
    // the blob is reserved from the frame allocator and never modified.
    let fdt = unsafe { dtb::init((DIRECT_MAP_BASE + dtb_pa) as *const u8) };
    // Never fall back to the virt UART address inside Pi RAM.
    #[cfg(feature = "pi-zero-2w")]
    if !fdt.as_ref().is_ok_and(|f| pi_zero_2w::uart(f).is_some()) {
        cpu::halt();
    }
    console::early_init(fdt.as_ref().ok().copied());
    let fdt = fdt.unwrap_or_else(|e| panic!("invalid device tree at {dtb_pa:#x}: {e:?}"));

    let mut info = crate::bootinfo::BootInfo::new(
        entry_ticks,
        kernel_pa,
        (kernel_pa & !((1 << 30) - 1)) + (1 << 30),
        fdt.bootargs(),
        fdt.initrd(),
    );
    for (base, size) in fdt.memory_regions() {
        info.add_ram(base, size);
    }
    #[cfg(feature = "pi-zero-2w")]
    info.reserve(0, mm::PAGE_SIZE as u64);
    info.reserve(dtb_pa as u64, fdt.total_size() as u64);
    let fbs = fdt
        .find_compatible("simple-framebuffer")
        .flat_map(|n| n.reg().take(1));
    for (base, size) in fdt
        .mem_reservations()
        .chain(fdt.reserved_memory())
        .chain(fbs)
    {
        info.reserve(base, size);
    }
    log_entry(entry_el, kernel_pa, dtb_pa, info.entry_ticks, fdt);
    crate::kernel_main(info)
}
fn log_entry(entry_el: u64, kernel_pa: usize, dtb_pa: usize, entry_ticks: u64, fdt: &dtb::Fdt) {
    info!(
        "YarixOS: entered at EL{}, kernel at {:#x}, DTB at {:#x}, bootargs \"{}\"",
        entry_el,
        kernel_pa,
        dtb_pa,
        fdt.bootargs()
    );
    // The virtual counter starts near 0 when QEMU starts the VM (TCG and HVF), so raw values
    // are times since power-on; the UEFI loader records when it started.
    if let Some(t) = fdt
        .chosen()
        .and_then(|c| c.prop_u64("vibeos,loader-ticks"))
        .filter(|&t| t <= entry_ticks)
    {
        let ms = |ticks: u64| ticks * 1000 / time::frequency().max(1);
        info!(
            "boot: UEFI firmware {} ms, loader {} ms (kernel entered {} ms after power-on)",
            ms(t),
            ms(entry_ticks - t),
            ms(entry_ticks)
        );
    }
}
pub fn finish_init() {
    let fdt = dtb::get();
    #[cfg(feature = "pi-zero-2w")]
    if pi_zero_2w::matches_board(fdt) {
        pi_zero_2w::check(fdt);
    }
    proc::usercopy::init();
    if cpu::enable_dit(bootargs::has("nodit")) {
        info!("cpu: data-independent timing (PSTATE.DIT) on for the kernel and user threads");
    }
    super::interrupts::init(fdt);
    time::timer::init(super::timer::interrupt(fdt));
    if !power::init(fdt) {
        warn!("no PSCI node: PSCI power off unavailable");
    }
    info!(
        "cpu0: MIDR {:#x}, timer {} Hz, PSCI via {}",
        cpu::midr(),
        time::frequency(),
        power::conduit_name()
    );
}
