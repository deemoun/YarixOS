//! Interrupt registration and dispatch.
//!
//! ```ignore
//! fn my_irq(intid: u32, ctx: usize) { let dev = unsafe { &*(ctx as *const MyDev) }; ... }
//! irq::register_spec(spec, my_irq, dev as *const _ as usize)?; // from dtb::Node::interrupts()
//! ```
//! Handlers run in IRQ context with IRQs masked on this CPU: no blocking, keep them short
//! (wake a thread / signal an `Event` for the heavy lifting). Acknowledge/EOI is done by the core.

use core::sync::atomic::{AtomicUsize, Ordering};

#[cfg(feature = "pi-zero-2w")]
mod bcm2836;
#[cfg(not(feature = "pi-zero-2w"))]
use crate::arch::gic as controller;
use crate::dtb::{Fdt, IrqSpec, Trigger};
#[cfg(feature = "pi-zero-2w")]
use bcm2836 as controller;

pub type Handler = fn(intid: u32, ctx: usize);

#[cfg(not(feature = "pi-zero-2w"))]
pub const MAX_IRQS: usize = 1020;
#[cfg(feature = "pi-zero-2w")]
pub const MAX_IRQS: usize = controller::CNTV as usize + 1;

/// Software-generated interrupts used by the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Ipi {
    /// Ask the target CPU to run its scheduler.
    Reschedule = 0,
    /// Stop the target CPU (panic).
    Stop = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqError {
    InvalidIrq,
    AlreadyRegistered,
}

struct Slot {
    handler: AtomicUsize,
    ctx: AtomicUsize,
}

static HANDLERS: [Slot; MAX_IRQS] = [const {
    Slot {
        handler: AtomicUsize::new(0),
        ctx: AtomicUsize::new(0),
    }
}; MAX_IRQS];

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
    register(
        Ipi::Reschedule as u32,
        |_, _| crate::sched::ipi_reschedule(),
        0,
    )
    .expect("IPI slot");
    register(Ipi::Stop as u32, |_, _| crate::arch::cpu::halt(), 0).expect("IPI slot");
}

/// Per-CPU interrupt controller setup for a secondary CPU.
pub fn init_cpu() {
    controller::get().init_cpu();
}

/// Installs `handler` for `intid` (does not enable it). `ctx` is passed back verbatim.
pub fn register(intid: u32, handler: Handler, ctx: usize) -> Result<(), IrqError> {
    let slot = HANDLERS.get(intid as usize).ok_or(IrqError::InvalidIrq)?;
    if slot.handler.load(Ordering::Acquire) != 0 {
        return Err(IrqError::AlreadyRegistered);
    }
    slot.ctx.store(ctx, Ordering::Relaxed);
    slot.handler
        .compare_exchange(0, handler as usize, Ordering::AcqRel, Ordering::Acquire)
        .map(|_| ())
        .map_err(|_| IrqError::AlreadyRegistered)
}

/// Device-tree flavoured registration: sets the trigger mode, installs the handler and enables
/// the interrupt (SPIs are routed to the boot CPU).
pub fn register_spec(spec: IrqSpec, handler: Handler, ctx: usize) -> Result<(), IrqError> {
    #[cfg(feature = "pi-zero-2w")]
    if spec.intid != controller::CNTV || spec.trigger != Trigger::Level {
        return Err(IrqError::InvalidIrq);
    }
    register(spec.intid, handler, ctx)?;
    set_trigger(spec.intid, spec.trigger);
    enable(spec.intid);
    Ok(())
}

/// Disables `intid` and removes its handler.
pub fn unregister(intid: u32) {
    if let Some(slot) = HANDLERS.get(intid as usize) {
        disable(intid);
        slot.handler.store(0, Ordering::Release);
    }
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

#[inline]
fn handle(intid: u32) {
    let slot = &HANDLERS[intid as usize];
    let h = slot.handler.load(Ordering::Acquire);
    if h != 0 {
        // SAFETY: non-zero slots only ever hold a `Handler` stored by `register`.
        let f: Handler = unsafe { core::mem::transmute::<usize, Handler>(h) };
        f(intid, slot.ctx.load(Ordering::Relaxed));
    } else {
        crate::warn!("irq: unhandled interrupt {}, disabling", intid);
        disable(intid);
    }
}

/// Called by the exception vectors.
pub fn dispatch() {
    let Some(g) = controller::try_get() else {
        return;
    };
    crate::sched::irq_enter();
    #[cfg(feature = "pi-zero-2w")]
    g.dispatch();
    #[cfg(not(feature = "pi-zero-2w"))]
    while let Some(ack) = g.ack() {
        handle(ack.intid);
        g.eoi(ack);
    }
    crate::sched::irq_exit();
}
