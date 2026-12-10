//! Zero 2 W bring-up. Firmware routes PL011 to GPIO14/15 with disable-bt.
pub(crate) mod bluetooth;
pub(crate) mod hdmi;
mod radio;
pub(crate) mod sd;
pub(crate) mod sdhost;
pub(crate) mod usb;
use crate::{
    dtb::{Fdt, Node},
    fs::{FileSystem, initrd::InitrdFs},
    info, irq,
    mm::{self, mmio::MmioRegion},
    sched,
    time::Instant,
};

// Keep board wiring out of the SDHOST and radio transports. A new Pi
// needs an explicitly matched profile, even when it shares the SoC.
struct Wiring {
    compatible: &'static str,
    sdhost: (&'static [usize], u32),
    sdio: (&'static [usize], u32),
    bt_uart: (&'static [usize], u32),
    wifi_enable: usize,
    bt_enable: usize,
}
const BOARD: Wiring = Wiring {
    compatible: "raspberrypi,model-zero-2-w",
    sdhost: (&[48, 49, 50, 51, 52, 53], 4),
    sdio: (&[34, 35, 36, 37, 38, 39], 7),
    bt_uart: (&[32, 33], 2),
    wifi_enable: 41,
    bt_enable: 42,
};
fn select(io: MmioRegion, pin: usize, function: u32) {
    let offset = 4 * (pin / 10);
    let shift = (pin % 10) * 3;
    io.write32(
        offset,
        (io.read32(offset) & !(7 << shift)) | (function << shift),
    );
}
fn route(io: MmioRegion, (pins, function): (&[usize], u32)) {
    for &pin in pins {
        select(io, pin, function)
    }
}

pub fn matches_board(fdt: &Fdt) -> bool {
    fdt.root()
        .is_some_and(|n| n.is_compatible(BOARD.compatible))
}

pub fn uart(fdt: &Fdt) -> Option<(usize, usize)> {
    if !matches_board(fdt) {
        return None;
    }
    let soc = fdt.find_path("/soc")?;
    let uart = soc
        .children()
        .find(|n| n.is_compatible("arm,pl011") && n.prop_str("status") != Some("disabled"))?;
    let (addr, len) = uart.reg().next()?;
    let pa = soc.translate_range(addr, len)?;
    // Only the early console peripheral window has device attributes at entry.
    if len < 0x1000 || pa < 0x3f00_0000 || pa.checked_add(len)? > 0x4000_0000 {
        return None;
    }
    Some((pa as usize, len as usize))
}

pub fn check(fdt: &Fdt) {
    let (start, end) = fdt.initrd().expect("Pi: missing firmware initramfs");
    assert!(
        fdt.memory_regions()
            .any(|(base, size)| start >= base && end <= base.saturating_add(size)),
        "Pi: image outside RAM"
    );
    let image = InitrdFs::from_boot()
        .expect("Pi: bad system image")
        .expect("Pi: no image");
    let bin = image.root().lookup("bin").expect("Pi: missing /bin");
    for name in ["init", "sh", "compositor", "browser"] {
        bin.lookup(name).expect("Pi: missing system program");
    }
    info!(
        "pi-zero-2w: system image {} KiB at {:#x}",
        (end - start) / 1024,
        start
    );
    info!("pi-zero-2w: memory and initrd OK");
}

/// Exercise blocking, wakeup and thread exit before starting the desktop.
pub fn scheduler_check() {
    use crate::{
        sync::Event,
        time::timer::{self, TimerAction},
    };
    use core::time::Duration;
    static FIRED: Event = Event::new();
    let before = sched::cpu_stats(0);
    irq::send_ipi(0, irq::Ipi::Reschedule);
    // A callback wakes the parent independently of the child's sleep queue.
    let deadline = Instant::now() + Duration::from_millis(10);
    timer::add(deadline, TimerAction::Call(|_| FIRED.set(), 0));
    let worker = sched::spawn("pi-sleeper", || {
        for ms in [5, 15, 5] {
            let delay = Duration::from_millis(ms);
            let start = Instant::now();
            sched::sleep(delay);
            assert!(start.elapsed() >= delay);
        }
    })
    .expect("Pi: cannot spawn sleeper");
    FIRED.wait();
    assert!(Instant::now() >= deadline);
    assert_eq!(worker.join(), 0);
    let after = sched::cpu_stats(0);
    assert!(
        after.ipis > before.ipis && after.irqs > before.irqs && after.switches > before.switches
    );
    info!(
        "pi-zero-2w: {} IRQs, {} IPIs, {} switches",
        after.irqs - before.irqs,
        after.ipis - before.ipis,
        after.switches - before.switches
    );
    info!("pi-zero-2w: mailbox, timer and scheduler OK");
    crate::smp::init();
    if sd::probe().is_err() {
        crate::warn!("Pi: SD initialization failed");
    }
    if !crate::bootargs::has("nousb") {
        usb::start();
    }
    start_display();
}

fn start_display() {
    use crate::drivers::{display, lfb};
    if display::wanted("simplefb") {
        lfb::probe_simplefb();
        if display::get().is_none()
            && let Err(reason) = hdmi::setup()
        {
            crate::warn!("pi-zero-2w: HDMI unavailable: {reason}");
        }
    }
    if display::get().is_none()
        && crate::bootargs::has("pi-gadget")
        && !crate::bootargs::has("nousb")
        && let Some(fb) =
            display::Framebuffer::new_pieced(1024, 768, display::PixelFormat::Xrgb8888)
    {
        display::register(crate::drivers::virtio::leak(lfb::LinearFb::fixed(
            fb, false,
        )));
        info!("USB: virtual display ready");
    }
    if display::get().is_some() {
        crate::proc::init();
        radio::start();
        crate::net::init();
        crate::proc::start_init();
    } else {
        info!("pi-zero-2w: no framebuffer, serial diagnostic complete");
    }
}

fn registers(
    soc: Node<'_>,
    compat: &str,
    need: u64,
    line: Option<(u32, u32)>,
) -> Option<MmioRegion> {
    let n = soc
        .children()
        .find(|n| n.is_compatible(compat) && n.prop_str("status") != Some("disabled"))?;
    if let Some((bank, bit)) = line {
        let irq = n.prop("interrupts")?;
        if irq.get(..4)? != bank.to_be_bytes() || irq.get(4..8)? != bit.to_be_bytes() {
            return None;
        }
    }
    let (addr, len) = n.reg().next()?;
    let pa = soc.translate_range(addr, len)?;
    if len < need || !pa.is_multiple_of(4) {
        return None;
    }
    mm::ioremap(pa as usize, need as usize).ok()
}

fn arm_irq(soc: Node<'_>) -> Option<MmioRegion> {
    static IRQ: crate::sync::Once<MmioRegion> = crate::sync::Once::new();
    if let Some(io) = IRQ.get() {
        return Some(*io);
    }
    let io = registers(soc, "brcm,bcm2836-armctrl-ic", 0x28, None)
        .or_else(|| registers(soc, "brcm,bcm2835-armctrl-ic", 0x28, None))?;
    let _ = IRQ.set(io);
    IRQ.get().copied()
}
