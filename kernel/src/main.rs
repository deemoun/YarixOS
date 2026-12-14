//! YarixOS kernel.
//!
//! Boot path (boot CPU): `arch/aarch64/boot` (asm) -> `kmain`: clock, per-CPU, device tree, console,
//! memory, interrupts, timer, PSCI, scheduler; then the `init` thread runs the ordered late-init
//! stages in [`init::LATE_INIT`] (SMP, drivers, processes...).

#![no_std]
#![no_main]
// Much of the kernel is API surface for subsystems that are not written yet (processes,
// drivers); unused items are expected until they land.
#![allow(dead_code)]

extern crate alloc;

mod arch;
mod modules;
mod bootlog;
mod linux_statx;
mod linux_tty;
mod accounts;
mod crash;
mod sandbox;
mod linux_timezone;
mod loadavg;
#[cfg(feature="pi-zero-2w")] mod usb_mass;
mod bootargs;
mod bootinfo;
mod console;
mod drivers;
mod dtb;
mod fs;
mod init;
mod irq;
mod mm;
mod net;
mod object;
mod panic;
mod percpu;
#[cfg(feature = "pi-zero-2w")]
mod pi_zero_2w;
mod proc;
mod random;
mod sched;
mod sync;
mod syscall;
mod test;
mod time;

use arch::smp;

fn kernel_main(info: bootinfo::BootInfo) -> ! {
    let info = bootinfo::publish(info);
    bootlog::append(concat!("YarixOS ARM64 ",env!("YARIX_BUILD_ID"),"\n").as_bytes());
    bootargs::init(info.command_line);
    if bootargs::has("debug") {
        console::set_max_level(console::Level::Debug);
    }
    mm::init(info);
    arch::finish_init();
    let boot_cpu = percpu::get(0);
    sched::init_cpu(boot_cpu, None);
    percpu::mark_online(boot_cpu);
    sched::start();
    #[cfg(feature = "pi-zero-2w")]
    sched::spawn("pi-check", pi_zero_2w::scheduler_check)
        .expect("Pi: cannot start scheduler check");
    #[cfg(not(feature = "pi-zero-2w"))]
    sched::spawn("init", init::init_thread_main).expect("cannot spawn init thread");
    info!(
        "sched: scheduler running ({} us after kernel entry)",
        time::now_ns() / 1000
    );
    sched::idle_loop()
}
