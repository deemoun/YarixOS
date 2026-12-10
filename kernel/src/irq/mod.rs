//! Interrupt registration and dispatch.
//!
//! ```ignore
//! fn my_irq(intid: u32, ctx: usize) { let dev = unsafe { &*(ctx as *const MyDev) }; ... }
//! irq::register_spec(spec, my_irq, dev as *const _ as usize)?; // from dtb::Node::interrupts()
//! ```
//! Handlers run in IRQ context with IRQs masked on this CPU: no blocking, keep them short
//! (wake a thread / signal an `Event` for the heavy lifting). Acknowledge/EOI is done by the core.

use core::sync::atomic::{AtomicUsize, Ordering};

pub use crate::arch::interrupts::IrqSpec;
#[allow(unused_imports)]
pub use crate::arch::interrupts::{
    MAX_IRQS, disable, dispatch, enable, init_cpu, ready, send_ipi, set_affinity, set_trigger,
};
pub type Handler = fn(intid: u32, ctx: usize);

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

pub(crate) fn install_ipis() {
    register(
        Ipi::Reschedule as u32,
        |_, _| crate::sched::ipi_reschedule(),
        0,
    )
    .expect("IPI slot");
    register(Ipi::Stop as u32, |_, _| crate::arch::cpu::halt(), 0).expect("IPI slot");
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
    crate::arch::interrupts::validate(spec)?;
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

#[inline]
pub(crate) fn handle(intid: u32) {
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
