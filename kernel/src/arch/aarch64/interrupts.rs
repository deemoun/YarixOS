#[cfg(feature = "pi-zero-2w")]
use super::bcm2836;
#[cfg(not(feature = "pi-zero-2w"))]
use super::gic as controller;
pub use crate::dtb::IrqSpec;
use crate::dtb::{Fdt, Trigger};
use crate::irq::{Ipi, IrqError};
#[cfg(feature = "pi-zero-2w")]
use bcm2836 as controller;

#[cfg(not(feature = "pi-zero-2w"))]
pub const MAX_IRQS: usize = 1020;
#[cfg(feature = "pi-zero-2w")]
pub const MAX_IRQS: usize = controller::CNTV as usize + 1;

/// Brings up the interrupt controller from the device tree and installs the IPI handlers.
pub fn init(fdt: &Fdt) {
    #[cfg(feature = "pi-zero-2w")]
    controller::init(fdt);
    #[cfg(not(feature = "pi-zero-2w"))]
    {
        let g = controller::init(fdt).unwrap_or_else(|e| panic!("irq: {e}"));
        crate::info!(
            "irq: GICv{} with {} interrupt lines",
            g.version(),
            g.num_irqs()
        );
    }
    crate::irq::install_ipis();
}
/// Per-CPU interrupt controller setup for a secondary CPU.
pub fn init_cpu() {
    controller::get().init_cpu();
}

pub fn validate(spec: IrqSpec) -> Result<(), IrqError> {
    let _ = spec;
    #[cfg(feature = "pi-zero-2w")]
    if spec.intid != controller::CNTV || spec.trigger != Trigger::Level {
        return Err(IrqError::InvalidIrq);
    }
    Ok(())
}
/// Enables `intid` (for PPIs/SGIs: on the calling CPU only).
pub fn enable(intid: u32) {
    controller::get().enable(intid);
}

pub fn disable(intid: u32) {
    controller::get().disable(intid);
}

pub fn set_trigger(intid: u32, trigger: Trigger) {
    #[cfg(feature = "pi-zero-2w")]
    assert!(
        intid == controller::CNTV && trigger == Trigger::Level,
        "unsupported Pi IRQ"
    );
    #[cfg(not(feature = "pi-zero-2w"))]
    controller::get().set_trigger(intid, trigger == Trigger::Edge);
}

/// Routes SPI `intid` to `cpu`.
pub fn set_affinity(intid: u32, cpu: usize) {
    #[cfg(feature = "pi-zero-2w")]
    panic!("Pi local IRQ {intid} cannot be routed to CPU {cpu}");
    #[cfg(not(feature = "pi-zero-2w"))]
    controller::get().set_target(intid, cpu);
}

pub fn send_ipi(cpu: usize, ipi: Ipi) {
    controller::get().send_sgi(ipi as u32, cpu);
}

pub fn ready() -> bool {
    controller::try_get().is_some()
}

#[cfg(feature = "pi-zero-2w")]
pub use bcm2836::timer_spec;

pub fn dispatch() {
    let Some(g) = controller::try_get() else {
        return;
    };
    crate::sched::irq_enter();
    #[cfg(feature = "pi-zero-2w")]
    g.dispatch();
    #[cfg(not(feature = "pi-zero-2w"))]
    while let Some(ack) = g.ack() {
        crate::irq::handle(ack.intid);
        g.eoi(ack);
    }
    crate::sched::irq_exit();
}
