//! Early boot drawing uses the firmware mapping until the first native address space.
use super::{BASE, MODE, Mode, RGB, glyph};
use core::{
    arch::asm,
    fmt::{self, Write},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

static LOADER_ROOT: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
fn root() -> usize {
    let value: usize;
    // SAFETY: reading CR3 in the kernel does not change the address space.
    unsafe {
        asm!("mov {}, cr3", out(reg) value, options(nostack, nomem));
    }
    value
}

struct Canvas<'a> {
    m: &'a Mode,
    base: *mut u32,
    scale: usize,
    x: usize,
    y: usize,
}
impl Canvas<'_> {
    fn get() -> Option<Self> {
        let m = MODE.get()?;
        let base = if root() == LOADER_ROOT.load(Ordering::Relaxed) {
            m.phys
        } else {
            BASE + (m.phys & 4095)
        };
        let scale = (m.width / 320).min(m.height / 200).clamp(1, 4);
        Some(Self {
            m,
            base: base as _,
            scale,
            x: m.width.saturating_sub(320 * scale) / 2,
            y: m.height.saturating_sub(200 * scale) / 2,
        })
    }
    fn fill(&self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        let color = if RGB.load(Ordering::Relaxed) != 0 {
            color.swap_bytes() >> 8
        } else {
            color
        };
        for row in y..(y + h).min(self.m.height) {
            for col in x..(x + w).min(self.m.width) {
                // SAFETY: configured framebuffer bounds include the stride of every drawn row.
                unsafe {
                    self.base
                        .add(row * self.m.stride + col)
                        .write_volatile(color);
                }
            }
        }
    }
    fn rect(&self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        self.fill(
            self.x + x * self.scale,
            self.y + y * self.scale,
            w * self.scale,
            h * self.scale,
            c,
        );
    }
    fn text(&self, x: usize, y: usize, text: &[u8], size: usize, color: u32) {
        for (i, ch) in text.iter().enumerate() {
            for (col, bits) in glyph(*ch).iter().enumerate() {
                for row in 0..7 {
                    if bits & (1 << row) != 0 {
                        self.rect(x + (i * 6 + col) * size, y + row * size, size, size, color);
                    }
                }
            }
        }
    }
}
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}
pub fn finish() {
    ACTIVE.store(false, Ordering::Relaxed);
}
pub fn begin_boot() {
    LOADER_ROOT.store(root(), Ordering::Relaxed);
    let Some(c) = Canvas::get() else { return };
    ACTIVE.store(true, Ordering::Relaxed);
    c.fill(0, 0, c.m.width, c.m.height, 0xf3f2ed);
    // Offset printed squares surround the desktop's teal Y chip.
    c.rect(24, 16, 49, 47, 0x23395a);
    c.rect(21, 13, 49, 47, 0x269a99);
    c.rect(24, 16, 43, 41, 0x17354a);
    for i in 0..4 {
        c.rect(17, 19 + i * 10, 4, 3, 0x438981);
        c.rect(70, 19 + i * 10, 4, 3, 0x438981);
    }
    for i in 0..10 {
        c.rect(34 + i, 24 + i, 4, 4, 0x69e2ce);
        c.rect(54 - i, 24 + i, 4, 4, 0x69e2ce);
    }
    c.rect(44, 34, 4, 13, 0x69e2ce);
    c.text(87, 19, b"YarixOS", 3, 0x172c42);
    c.text(
        88,
        49,
        if crate::platform::safe(){b"Safe mode / RAM only"}else if crate::platform::diagnostics(){b"Diagnostics / RAM only"}else if crate::platform::try_mode() {
            b"Try YarixOS / RAM session"
        } else {
            b"Native x86-64"
        },
        1,
        0x315566,
    );
    c.rect(16, 68, 288, 1, 0x3b8c91);
    for (i, name) in [
        b"Firmware handoff".as_slice(),
        b"Memory",
        b"PCI devices",
        b"System image",
        b"Input",
        b"Data volume",
        b"Desktop",
    ]
    .iter()
    .enumerate()
    {
        c.text(28, 76 + i * 12, name, 1, 0x6e777b);
    }
}
pub fn milestone(step: usize, label: &[u8]) {
    crate::bootlog::record(&[b"Boot stage: ", label, b"\n"]);
    if !active() {
        return;
    }
    if let Some(c) = Canvas::get() {
        let y = 76 + (step.clamp(1, 7) - 1) * 12;
        c.rect(28, y, 292, 9, 0xf3f2ed);
        if step > 1 {
            c.rect(17, y - 12, 5, 5, 0x267c82);
        }
        c.rect(17, y, 5, 5, 0x163a54);
        c.text(28, y, label, 1, 0x172c42);
        c.rect(16, 162, 288, 12, 0x737878);
        c.rect(17, 163, 286, 10, 0xffffff);
        c.rect(18, 164, 284, 8, 0xd1d1cd);
        for i in 0..step.min(7) * 4 {
            c.rect(19 + i * 10, 165, 8, 6, 0x267c82);
        }
    }
}
pub fn boot_failure(info: &core::panic::PanicInfo) {
    if !active() {
        return;
    }
    struct Message {
        bytes: [u8; 46],
        len: usize,
    }
    impl Write for Message {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            let n = s.len().min(self.bytes.len() - self.len);
            self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
            self.len += n;
            Ok(())
        }
    }
    if let Some(c) = Canvas::get() {
        let mut msg = Message {
            bytes: [0; 46],
            len: 0,
        };
        let _ = write!(msg, "{}", info.message());
        c.text(16, 181, b"Boot stopped", 1, 0x932f27);
        c.text(16, 192, &msg.bytes[..msg.len], 1, 0x932f27);
    }
}
pub fn console_fallback() {
    if crate::platform::base_system() {
        milestone(6, b"Base system - recovery console active");
        finish();
    } else if !crate::ps2::active() && !crate::uhci::keyboard() && !crate::xhci::keyboard() {
        milestone(6, b"No supported keyboard - serial console active");
    } else {
        milestone(6, b"Display unavailable - console active");
        finish();
    }
}
