//! Native single-CPU x64 kernel entry for the BIOS and EFI loaders.
#![no_std]
#![no_main]
#![allow(dead_code)]
extern crate alloc;
#[path = "../../mm/addr.rs"]
pub mod addr;
#[path = "../../mm/buddy.rs"]
mod buddy;
#[path = "../../sync/once.rs"]
mod once;
mod sync {
    pub use crate::once::Once;
}
mod mm {
    pub use crate::addr;
    pub const PAGE_SIZE: usize = 4096;
    pub mod layout {
        pub const DIRECT_MAP_BASE: usize = 0;
    }
}
#[path = "../../bootinfo.rs"]
mod bootinfo;
#[path = "../../sched/rq.rs"]
mod rq;
use tasks::Thread;
mod acpi;
mod battery;
mod ac97;
mod audio;
mod hda;
mod ahci;
mod nvme;
#[path = "../../modules.rs"]
mod modules;
mod screen;
mod dispi;
#[path="../../bootlog.rs"]
mod bootlog;
#[path="../../linux_statx.rs"]
mod linux_statx;
#[path = "../../linux_tty.rs"]
mod linux_tty;
#[path="../../accounts.rs"] mod accounts;
#[path="../../crash.rs"] mod crash;
#[path="../../sandbox.rs"] mod sandbox;
#[path="../../linux_timezone.rs"]
mod linux_timezone;
#[path="../../loadavg.rs"] mod loadavg;
#[path="../../usb_mass.rs"] mod usb_mass;
mod console;
#[cfg(not(feature = "bios"))]
#[path = "../../../../boot/efi/src/efi.rs"]
mod efi;
#[cfg(target_os = "windows")]
#[path = "../../../../boot/x86-live/src/freestanding.rs"]
mod freestanding;
mod image;
mod memory;
mod platform;
mod rtc;
mod pci;
mod ethernet;
mod ps2;
mod touchpad;
mod uhci;
mod pcio;
mod xhci;
mod hid_pair;
mod removable;
mod shared;
mod virtio;
#[path = "../../storage_inventory.rs"]
mod storage_inventory;
mod disk;
mod tasks;
use core::{
    arch::asm,
    fmt::{self, Write},
};

struct Log;
impl Write for Log {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        crate::bootlog::record(&[s.as_bytes()]);
        for b in s.bytes() {
            // SAFETY: port E9 is the boot diagnostic output on the PC test platform.
            unsafe { asm!("out 0xe9, al",in("al")b,options(nostack,nomem)) };
        }
        Ok(())
    }
}
fn log(args: fmt::Arguments) {
    let _ = Log.write_fmt(args);
    let _ = Log.write_str("\n");
}
#[macro_export]
macro_rules! warn {($($t:tt)*)=>{crate::log(format_args!($($t)*))}}
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    static PANICKING:core::sync::atomic::AtomicBool=core::sync::atomic::AtomicBool::new(false);
    if PANICKING.swap(true,core::sync::atomic::Ordering::Relaxed){platform::abort()}
    screen::boot_failure(info);
    warn!("PANIC {info}");
    disk::save_crash();
    platform::abort()
}

fn start(image: usize, arena: usize, bytes: usize, acpi: Option<acpi::Tables>) -> ! {
    // SAFETY: both loaders have transferred exclusive control to the boot CPU.
    unsafe { asm!("cli", "cld", options(nostack)) };
    let mut info = bootinfo::BootInfo::new(0, image, arena + bytes, "", None);
    info.add_ram(arena as u64, bytes as u64);
    let info = bootinfo::publish(info);
    warn!("YarixOS native x86-64 kernel base={image:#x}");
    if let Some(t) = acpi {
        for cell in t.batteries.iter(){
            match cell.percent() {
                Some(p) => warn!("ACPI battery {}: boot charge {p}%", cell.name()),
                None => warn!("ACPI battery {}: boot charge unknown", cell.name()),
            }
        }
        let _=battery::BATTERIES.set(t.batteries);
        if let Some(sleep) = t.sleep { platform::SLEEP.call_once(|| sleep); }
        warn!(
            "ACPI MADT={} CPUs={} local APIC={:#x}",
            t.madt, t.cpus, t.apic
        )
    }
    let mode=if platform::safe(){"Safe"}else if platform::diagnostics(){"Diagnostics"}else if platform::try_mode(){"Try"}else if platform::base_system(){"Base"}else{"Normal"};
    warn!("Boot mode: {mode}");
    screen::begin_boot();
    screen::milestone(1, b"Firmware handoff - framebuffer ready");
    memory::init(info);
    screen::milestone(2, b"Memory ready - scanning PCI");
    pci::discover();
    screen::milestone(3, b"PCI scan complete - loading system image");
    crate::image::mount();
    tasks::boot(image)
}
