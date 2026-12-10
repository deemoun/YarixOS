//! BCM2836/7 local interrupts. Only the EL1 virtual timer and mailbox 0
//! are routed. The mailbox carries the scheduler's IPI bits, leaving the
//! firmware's mailbox 3 alone.
use crate::{
    arch::cpu,
    dtb::{Fdt, IrqSpec, Trigger},
    mm::{ioremap, mmio::MmioRegion},
    percpu,
    sync::Once,
};

const TIMER_ROUTE: usize = 0x40;
const MAILBOX_ROUTE: usize = 0x50;
const IRQ_SOURCE: usize = 0x60;
const MAILBOX_SET: usize = 0x80;
const MAILBOX_CLEAR: usize = 0xc0;
// Logical slots 0 and 1 are IPIs. The first supported local source is CNTV.
pub(super) const CNTV: u32 = 3;
const MAILBOX0: u32 = 4;
const TIMER_BIT: u32 = 1 << CNTV;
const IPI_MASK: u32 =
    (1 << crate::irq::Ipi::Reschedule as u32) | (1 << crate::irq::Ipi::Stop as u32);

static LOCAL: Once<Local> = Once::new();
pub struct Local {
    regs: MmioRegion,
    timer_parent: u32,
}

fn core_index(mpidr: u64) -> usize {
    let index = (mpidr & 0xff) as usize;
    assert!(index < 4);
    index
}

pub fn init(fdt: &Fdt) {
    let soc = fdt.find_path("/soc").expect("Pi: no SoC bus");
    let node = soc
        .children()
        .find(|n| {
            n.is_compatible("brcm,bcm2836-l1-intc") && n.prop_str("status") != Some("disabled")
        })
        .expect("Pi: no local interrupt controller");
    assert_eq!(node.prop_u32("#interrupt-cells"), Some(2));
    let (addr, len) = node.reg().next().expect("Pi: no local register range");
    let pa = soc
        .translate_range(addr, len)
        .expect("Pi: unmapped local controller");
    assert!(len >= 0x100 && pa.is_multiple_of(4));
    let local = Local {
        regs: ioremap(pa as usize, 0x100).expect("Pi: mapping local controller"),
        timer_parent: node.phandle().expect("Pi: missing controller phandle"),
    };
    LOCAL
        .set(local)
        .unwrap_or_else(|_| panic!("Pi: IRQ controller initialized twice"))
        .init_cpu();
    crate::info!("irq: BCM2836 local controller at {pa:#x}");
}

pub fn get() -> &'static Local {
    LOCAL.get().expect("Pi: IRQ controller offline")
}
pub fn try_get() -> Option<&'static Local> {
    LOCAL.get()
}

pub fn timer_spec(fdt: &Fdt) -> IrqSpec {
    let node = fdt
        .find_compatible("arm,armv8-timer")
        .next()
        .or_else(|| fdt.find_compatible("arm,armv7-timer").next())
        .expect("Pi: missing architectural timer");
    assert_eq!(node.prop_u32("interrupt-parent"), Some(get().timer_parent));
    // Standard ARM timer order: secure physical, nonsecure physical, virtual.
    let pair = node
        .prop("interrupts")
        .and_then(|v| v.get(16..24))
        .expect("Pi: missing virtual timer");
    let source = u32::from_be_bytes(pair[..4].try_into().unwrap());
    let flags = u32::from_be_bytes(pair[4..].try_into().unwrap());
    assert_eq!(
        (source, flags & 15),
        (CNTV, 4),
        "Pi: unexpected timer wiring"
    );
    IrqSpec {
        intid: source,
        trigger: Trigger::Level,
    }
}

impl Local {
    pub fn init_cpu(&self) {
        let core = core_index(cpu::mpidr());
        self.regs.write32(TIMER_ROUTE + 4 * core, 0);
        self.regs.write32(MAILBOX_CLEAR + 16 * core, u32::MAX);
        self.regs.write32(MAILBOX_ROUTE + 4 * core, 1);
    }

    pub fn enable(&self, id: u32) {
        assert_eq!(id, CNTV);
        self.regs
            .write32(TIMER_ROUTE + 4 * core_index(cpu::mpidr()), TIMER_BIT);
    }

    pub fn disable(&self, id: u32) {
        assert_eq!(id, CNTV);
        self.regs
            .write32(TIMER_ROUTE + 4 * core_index(cpu::mpidr()), 0);
    }

    pub fn send_sgi(&self, id: u32, target: usize) {
        assert!(id < 32 && (1 << id) & IPI_MASK != 0);
        let core = core_index(percpu::get(target).hardware_id());
        cpu::dsb_ish();
        self.regs.write32(MAILBOX_SET + 16 * core, 1 << id);
    }

    // One snapshot per exception. The timer handler deasserts the level
    // by moving its deadline or disarming it. New arrivals retrigger IRQ.
    pub fn dispatch(&self) {
        let core = core_index(cpu::mpidr());
        let pending = self.regs.read32(IRQ_SOURCE + 4 * core);
        if pending & (1 << MAILBOX0) != 0 {
            let clear = MAILBOX_CLEAR + 16 * core;
            let bits = self.regs.read32(clear);
            self.regs.write32(clear, bits);
            cpu::dsb_ish();
            let mut ipis = bits & IPI_MASK;
            while ipis != 0 {
                crate::irq::handle(ipis.trailing_zeros());
                ipis &= ipis - 1;
            }
        }
        if pending & (1 << 8) != 0 {
            crate::pi_zero_2w::hdmi::interrupt();
            crate::pi_zero_2w::bluetooth::interrupt();
            crate::pi_zero_2w::sd::interrupt();
            crate::pi_zero_2w::sdhost::interrupt();
            crate::pi_zero_2w::usb::interrupt();
        }
        if pending & TIMER_BIT != 0 {
            crate::irq::handle(CNTV)
        }
    }
}
