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
    if let Some(io) = GPU.get()
        && io.read32(0x30) & 1 != 0
    {
        io.write32(0x30, 1);
        FRAME.set();
    }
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
    let w=[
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
    let mut request = w.to_vec();
    // Never extend the display request on firmware-only or disabled GPU nodes.
    let gpu = crate::bootargs::has("pi-v3d")
        && dtb::get().find_path("/soc").is_some_and(|soc| {
            soc.children().any(|n| {
                n.is_compatible("brcm,bcm2835-v3d") && n.prop_str("status") != Some("disabled")
            })
        });
    if gpu {
        request.pop();
        request.extend([0x30012, 4, 4, 1, 0]);
    }
    request[0] = (request.len() * 4) as u32;
    let w = &mut request[..];
    property(w)?;
    // A rejected optional final tag must not discard a valid display.
    // Every mandatory response and framebuffer range is checked below.
    if w[1] != 0x80000000 && !(gpu && w[1] == 0x80000001) {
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
    let mut accelerated = false;
    if gpu && w[45] == 0x80000004 && w[46] == 0 {
        if let Err(reason) = clear(base, size, stride, height) {
            crate::warn!("V3D: {reason}")
        } else {
            accelerated = true;
        }
    }
    let mode = ModeInfo {
        width,
        height,
        stride,
        format: PixelFormat::Xrgb8888,
    };
    let fb = Framebuffer::firmware(base, mode, false).map_err(|_| "cannot map display")?;
    let backend = if accelerated
        && stride == width * 4
        && width / 64 * (height / 64) <= 370
        && let Some(shadow) = Framebuffer::new(width, height, PixelFormat::Xrgb8888)
        && let Some((shadow, blit)) = Blit::probe(shadow, &fb)
    {
        crate::info!("V3D: verified tile presentation");
        LinearFb::accelerated(shadow, blit, fb)
    } else {
        LinearFb::fixed(fb, false)
    };
    if !display::register(crate::drivers::virtio::leak(backend)) {
        return Err("display already registered");
    }
    crate::info!("pi-zero-2w: HDMI {width}x{height}, stride {stride}, framebuffer {base:#x}");
    Ok(())
}

static GPU: Once<MmioRegion> = Once::new();
static FRAME: Event = Event::new();
fn clear(base: u64, size: u64, pitch: u32, height: u32) -> Result<(), &'static str> {
    let list = yarix_brcm::v3d::clear(base, size, pitch, height, 0xff000000)
        .ok_or("unsupported tile geometry")?;
    let soc = dtb::get().find_path("/soc").ok_or("no soc")?;
    let io = super::registers(soc, "brcm,bcm2835-v3d", 0x1000, Some((1, 10))).ok_or("no VC4")?;
    let irq = super::arm_irq(soc).ok_or("no interrupt controller")?;
    if io.read32(0) & 0xffffff != 0x443356 || io.read32(0x104) & 0x38 != 0 {
        return Err("unknown or busy engine");
    }
    GPU.set(io).map_err(|_| "already initialized")?;
    submit(io, irq, &list)?;
    crate::info!("V3D: hardware framebuffer clear complete");
    Ok(())
}
fn submit(io: MmioRegion, irq: MmioRegion, list: &[u8]) -> Result<(), &'static str> {
    let page = PhysPages::zeroed(1).ok_or("no command page")?;
    let addr = page.pa().as_usize();
    if addr >= 1 << 30 {
        return Err("unreachable command page");
    }
    assert!(list.len() <= mm::PAGE_SIZE);
    // SAFETY: the bounds check limits the list to one page and the DMA engine is still idle.
    unsafe { core::ptr::copy_nonoverlapping(list.as_ptr(), page.as_mut_ptr(), list.len()) };
    cpu::dcache_clean_poc(page.as_mut_ptr() as usize, list.len());
    io.write32(0x30, 1);
    FRAME.reset();
    irq.write32(0x10, 1 << 10);
    io.write32(0x34, 1);
    let bus = addr as u32 | 0xc0000000;
    io.write32(0x114, bus);
    io.write32(0x10c, bus + list.len() as u32);
    let done = FRAME.wait_timeout(Duration::from_millis(200));
    irq.write32(0x1c, 1 << 10);
    io.write32(0x38, 1);
    if !done {
        page.leak();
        return Err("frame timeout");
    }

    Ok(())
}

pub(crate) struct Blit {
    io: MmioRegion,
    irq: MmioRegion,
    enabled: bool,
}
impl Blit {
    fn probe(src: Framebuffer, dst: &Framebuffer) -> Option<(Framebuffer, Self)> {
        let io = *GPU.get()?;
        let irq = MAIL.get()?.irq;
        let engine = Self {
            io,
            irq,
            enabled: true,
        };
        // Verify a non-origin tile before using the GPU for desktop presents.
        let i = 64 * src.mode().width as usize + 64;
        // SAFETY: validated mode is at least 320x240 and neither buffer is published.
        unsafe { src.as_ptr().add(i).write_volatile(0xff13579b) }
        cpu::dcache_clean_poc(src.as_ptr() as usize, src.size_bytes());
        let mut rows = [0; 64];
        rows[1] = 2;
        if let Err(e) = engine.copy(&src, dst, &rows) {
            // A stalled engine may still read the source. Keep its pages pinned.
            if e == "frame timeout" {
                core::mem::forget(src)
            }
            crate::warn!("V3D: copy probe failed ({e})");
            return None;
        }
        // SAFETY: retained mappings cover i. Read uncached firmware memory after IRQ.
        let valid = unsafe {
            let pixel = dst.as_ptr().add(i).read_volatile();
            src.as_ptr().add(i).write_volatile(0);
            dst.as_ptr().add(i).write_volatile(0);
            pixel & 0xffffff == 0x13579b
        };
        cpu::dcache_clean_poc(src.as_ptr() as usize, src.size_bytes());
        if !valid {
            crate::warn!("V3D: tile readback mismatch");
            return None;
        }
        Some((src, engine))
    }
    fn copy(
        &self,
        src: &Framebuffer,
        dst: &Framebuffer,
        rows: &[u64; 64],
    ) -> Result<(), &'static str> {
        let m = src.mode();
        let cmd = yarix_brcm::v3d::copy(
            src.phys_base().as_usize() as u64,
            dst.phys_base().as_usize() as u64,
            m.stride,
            m.height,
            rows,
        )
        .ok_or("bad tile list")?;
        submit(self.io, self.irq, &cmd)
    }
    pub(crate) fn present(
        &mut self,
        src: &Framebuffer,
        dst: &Framebuffer,
        damage: &[display::Rect],
    ) {
        let m = src.mode();
        if self.enabled {
            let mut rows = [0u64; 64];
            for r in damage.iter().filter_map(|r| r.clip(m.width, m.height)) {
                let mask = (!0u64 << (r.x / 64)) & (!0u64 >> (64 - r.right().div_ceil(64)));
                for y in r.y / 64..r.bottom().div_ceil(64) {
                    rows[y as usize] |= mask
                }
            }
            if self.copy(src, dst, &rows).is_ok() {
                return;
            }
            self.enabled = false;
            crate::warn!("V3D: switching to CPU presentation");
        }
        for r in damage.iter().filter_map(|r| r.clip(m.width, m.height)) {
            for y in r.y..r.bottom() {
                let pos = (y * m.width + r.x) as usize;
                // SAFETY: equal packed modes, distinct retained buffers and clipped span.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        src.as_ptr().add(pos),
                        dst.as_ptr().add(pos),
                        r.w as usize,
                    )
                }
            }
        }
    }
}
