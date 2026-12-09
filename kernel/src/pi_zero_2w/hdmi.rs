//! Single boot-time VideoCore property transaction. Mailbox 0 receives
//! replies via the legacy ARM basic IRQ, separate from local CPU mailboxes.
use crate::{
    arch::cpu,
    drivers::{
        display::{self, Framebuffer, ModeInfo, PixelFormat},
        lfb::LinearFb,
    },
    dtb,
    mm::{self, frame::PhysPages, mmio::MmioRegion},
    sync::{Event, Once},
};
use core::time::Duration;

const BASIC_MAILBOX: u32 = 1 << 1;
const EMPTY: u32 = 1 << 30;
const FULL: u32 = 1 << 31;
const CHANNEL: u32 = 8;
struct Mailbox {
    io: MmioRegion,
    irq: MmioRegion,
    request: u32,
    done: Event,
}
static MAIL: Once<Mailbox> = Once::new();

pub(crate) fn interrupt() {
    let Some(m) = MAIL.get() else { return };
    if m.irq.read32(0) & BASIC_MAILBOX == 0 || m.io.read32(0x18) & EMPTY != 0 {
        return;
    }
    let reply = m.io.read32(0);
    if reply == m.request {
        m.io.write32(0x1c, 0);
        m.done.set();
    }
}

fn property(words: &mut [u32]) -> Result<(), &'static str> {
    let soc = dtb::get().find_path("/soc").ok_or("missing soc")?;
    let io =
        super::registers(soc, "brcm,bcm2835-mbox", 0x40, None).ok_or("no VideoCore mailbox")?;
    let irq = super::arm_irq(soc).ok_or("no ARM IRQ controller")?;
    if io.read32(0x38) & FULL != 0 {
        return Err("mailbox busy");
    }
    let page = PhysPages::zeroed(1).ok_or("no DMA page")?;
    let bytes = core::mem::size_of_val(words);
    assert!(bytes <= mm::PAGE_SIZE);
    let addr = page.pa().as_usize();
    if addr >= 1 << 30 {
        return Err("DMA page outside VideoCore address space");
    }
    // BCM2837 VideoCore direct bus alias, channel in the low nibble.
    let request = addr as u32 | 0xc0000000 | CHANNEL;
    let ptr = page.as_mut_ptr().cast::<u32>();
    // SAFETY: the exclusive page is aligned and holds the entire request.
    unsafe { core::ptr::copy_nonoverlapping(words.as_ptr(), ptr, words.len()) };
    cpu::dcache_clean_poc(ptr as usize, bytes);
    let m = MAIL
        .set(Mailbox {
            io,
            irq,
            request,
            done: Event::new(),
        })
        .map_err(|_| "duplicate mailbox request")?;
    irq.write32(0x18, BASIC_MAILBOX);
    io.write32(0x1c, 1);
    io.write32(0x20, request);
    let signaled = m.done.wait_timeout(Duration::from_millis(750));
    io.write32(0x1c, 0);
    irq.write32(0x24, BASIC_MAILBOX);
    if !signaled {
        // Firmware may still own this page. Never recycle it on timeout.
        page.leak();
        return Err("mailbox timeout");
    }
    // SAFETY: the device returned the dedicated page, which has no dirty
    // CPU lines. Invalidate speculative fills before reading its response.
    unsafe {
        for offset in (0..bytes).step_by(cpu::dcache_line_size()) {
            core::arch::asm!("dc ivac, {}",in(reg) (ptr as usize + offset),options(nostack));
        }
        core::arch::asm!("dsb sy", options(nostack));
        core::ptr::copy_nonoverlapping(ptr, words.as_mut_ptr(), words.len());
    }
    Ok(())
}

pub fn setup() -> Result<(), &'static str> {
    // Physical and virtual size, depth, BGR, opaque alpha, origin, allocation and pitch.
    #[rustfmt::skip]
    let mut w=[
        0,0,
        0x48003,8,0,1024,768,
        0x48004,8,0,1024,768,
        0x48005,4,0,32,
        0x48006,4,0,0,
        0x48007,4,0,2,
        0x48009,8,0,0,0,
        0x40001,8,0,4096,0,
        0x40008,4,0,0,
        0x10006,8,0,0,0, // VideoCore memory bounds
        0
    ];
    w[0] = (w.len() * 4) as u32;
    property(&mut w)?;
    if w[1] != 0x80000000 {
        return Err("property request rejected");
    }
    for (i, n) in [
        (4, 8),
        (9, 8),
        (14, 4),
        (18, 4),
        (22, 4),
        (26, 8),
        (31, 8),
        (36, 4),
        (40, 8),
    ] {
        if w[i] != (0x80000000 | n) {
            return Err("incomplete property response");
        }
    }
    let (width, height, stride) = (w[5], w[6], w[37]);
    let base = (w[32] & 0x3fff_ffff) as u64;
    let size = w[33] as u64;
    // Refuse addresses outside the firmware-owned region before making
    // any page accessible to the userspace compositor.
    let vc_base = (w[41] & 0x3fff_ffff) as u64;
    let vc_end = vc_base + w[42] as u64;
    if base < vc_base
        || base + size > vc_end
        || vc_end > 1 << 30
        || w[15] != 32
        || w[19] != 0
        || w[23] != 2
        || w[27] != 0
        || w[28] != 0
        || w[10] != width
        || w[11] != height
        || !(320..=4096).contains(&width)
        || !(240..=2160).contains(&height)
        || stride < width * 4
        || !stride.is_multiple_of(4)
        || stride as u64 * height as u64 > size
        || base == 0
        || dtb::get()
            .memory_regions()
            .any(|(b, n)| base < b.saturating_add(n) && b < base + size)
    {
        return Err("invalid firmware display geometry or memory");
    }
    let mode = ModeInfo {
        width,
        height,
        stride,
        format: PixelFormat::Xrgb8888,
    };
    let fb = Framebuffer::firmware(base, mode, false).map_err(|_| "cannot map display")?;
    if !display::register(crate::drivers::virtio::leak(LinearFb::fixed(fb, false))) {
        return Err("display already registered");
    }
    crate::info!("pi-zero-2w: HDMI {width}x{height}, stride {stride}, framebuffer {base:#x}");
    Ok(())
}
