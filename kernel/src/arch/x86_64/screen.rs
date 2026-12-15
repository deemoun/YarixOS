//! Monochrome 5x7 firmware framebuffer console; only the boot CPU writes it.
use super::{memory, once::Once};
use core::sync::atomic::{AtomicUsize, Ordering};
#[path="splash.rs"]
mod splash;
pub use splash::{begin_boot, boot_failure, console_fallback, milestone};
const BASE: usize = 0xffff_c100_0000_0000;
struct Mode {
    phys: usize,
    len: usize,
    width: usize,
    height: usize,
    stride: usize,
}
static MODE: Once<Mode> = Once::new();
static CURSOR: AtomicUsize = AtomicUsize::new(0);

pub fn configure(phys: usize, len: usize, width: usize, height: usize, stride: usize) {
    if phys == 0
        || phys % 4 != 0
        || width < 80
        || height < 64
        || width > stride
        || len > 64 << 20
        || stride
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .is_none_or(|n| n > len)
        || phys.checked_add(len).is_none()
    {
        return;
    }
    let _ = MODE.set(Mode {
        phys,
        len,
        width,
        height,
        stride,
    });
}
pub fn probe_vga(bar: u32) {
    if let Some(m) = MODE.get() {
        super::dispi::probe(m.phys, bar)
    }
}
pub fn map(root: &memory::Root) {
    if let Some(m) = MODE.get() {
        for off in (0..m.len.max(super::dispi::bytes()) + (m.phys & 4095)).step_by(4096) {
            root.map_borrowed(
                BASE + off,
                (m.phys & !4095) + off,
                memory::WRITE | memory::NX | 0x18,
            );
        }
    }
}
// Each byte encodes a vertical column, least significant bit at the top.
fn glyph(c: u8) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        b'A' => [126, 9, 9, 9, 126],
        b'B' => [127, 73, 73, 73, 54],
        b'C' => [62, 65, 65, 65, 34],
        b'D' => [127, 65, 65, 34, 28],
        b'E' => [127, 73, 73, 73, 65],
        b'F' => [127, 9, 9, 9, 1],
        b'G' => [62, 65, 73, 73, 122],
        b'H' => [127, 8, 8, 8, 127],
        b'I' => [0, 65, 127, 65, 0],
        b'J' => [32, 64, 65, 63, 1],
        b'K' => [127, 8, 20, 34, 65],
        b'L' => [127, 64, 64, 64, 64],
        b'M' => [127, 2, 12, 2, 127],
        b'N' => [127, 2, 4, 8, 127],
        b'O' => [62, 65, 65, 65, 62],
        b'P' => [127, 9, 9, 9, 6],
        b'Q' => [62, 65, 81, 33, 94],
        b'R' => [127, 9, 25, 41, 70],
        b'S' => [38, 73, 73, 73, 50],
        b'T' => [1, 1, 127, 1, 1],
        b'U' => [63, 64, 64, 64, 63],
        b'V' => [31, 32, 64, 32, 31],
        b'W' => [127, 32, 24, 32, 127],
        b'X' => [99, 20, 8, 20, 99],
        b'Y' => [3, 4, 120, 4, 3],
        b'Z' => [97, 81, 73, 69, 67],
        b'0' => [62, 81, 73, 69, 62],
        b'1' => [0, 66, 127, 64, 0],
        b'2' => [66, 97, 81, 73, 70],
        b'3' => [34, 65, 73, 73, 54],
        b'4' => [24, 20, 18, 127, 16],
        b'5' => [39, 69, 69, 69, 57],
        b'6' => [60, 74, 73, 73, 48],
        b'7' => [1, 113, 9, 5, 3],
        b'8' => [54, 73, 73, 73, 54],
        b'9' => [6, 73, 73, 41, 30],
        b' ' => [0; 5],
        b'$' => [36, 42, 127, 42, 18],
        b'/' => [32, 16, 8, 4, 2],
        b'.' => [0, 96, 96, 0, 0],
        b'-' => [8; 5],
        b'_' => [64; 5],
        b':' => [0, 54, 54, 0, 0],
        b'=' => [20; 5],
        b'>' => [0, 65, 34, 20, 8],
        b'!' => [0, 0, 95, 0, 0],
        _ => [2, 1, 81, 9, 6],
    }
}
static GRAPHICAL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub fn graphical() -> bool {
    GRAPHICAL.load(Ordering::Relaxed)
}
pub fn release() {
    if let Some(m) = MODE.get() {
        if PHYSICAL.swap(0, Ordering::Relaxed) != 0 {
            super::dispi::set(m.width, m.height);
        }
        LOGICAL.store(0, Ordering::Relaxed);
    }
    GRAPHICAL.store(false, Ordering::Relaxed);
}
pub fn output(bytes: &[u8]) {
    if graphical() || splash::active() {
        return;
    }
    let Some(m) = MODE.get() else { return };
    let cols = m.width / 12;
    let rows = m.height / 16;
    let fb = (BASE + (m.phys & 4095)) as *mut u32;
    let mut cursor = CURSOR.load(Ordering::Relaxed);
    for &b in bytes {
        match b {
            b'\n' => cursor = (cursor / cols + 1) * cols,
            b'\r' => cursor -= cursor % cols,
            8 => cursor = cursor.saturating_sub(1),
            32..=126 => {
                let g = glyph(b);
                for y in 0..16 {
                    for x in 0..12 {
                        let lit = g.get(x / 2).is_some_and(|v| v & (1 << (y / 2)) != 0);
                        let i = (cursor / cols * 16 + y) * m.stride + cursor % cols * 12 + x;
                        // SAFETY: configured geometry fits the supervisor framebuffer mapping.
                        unsafe { fb.add(i).write_volatile(if lit { 0xffffff } else { 0 }) }
                    }
                }
                cursor += 1;
            }
            _ => (),
        }
        if cursor >= rows * cols {
            // SAFETY: both ranges are within the mapped framebuffer; copy upward in address order.
            unsafe {
                for i in 0..(rows - 1) * 16 * m.stride {
                    fb.add(i)
                        .write_volatile(fb.add(i + 16 * m.stride).read_volatile());
                }
                for i in (rows - 1) * 16 * m.stride..rows * 16 * m.stride {
                    fb.add(i).write_volatile(0);
                }
            }
            cursor = (rows - 1) * cols;
        }
    }
    CURSOR.store(cursor, Ordering::Relaxed);
}

static LOGICAL: AtomicUsize = AtomicUsize::new(0);
static SERIAL: AtomicUsize = AtomicUsize::new(1);
static PHYSICAL: AtomicUsize = AtomicUsize::new(0);
pub fn resize(w: usize, h: usize) {
    let native = super::dispi::set(w, h);
    if native {
        PHYSICAL.store(w << 32 | h, Ordering::Relaxed)
    }
    crate::warn!(
        "display: {}x{} ({})",
        w,
        h,
        if native {
            "VGA scanout"
        } else {
            "scaled framebuffer"
        }
    );
    LOGICAL.store(w << 32 | h, Ordering::Relaxed);
    SERIAL.fetch_add(1, Ordering::Relaxed);
}
pub fn info() -> Option<yarixos_abi::DisplayInfo> {
    let m = MODE.get()?;
    let packed = LOGICAL.load(Ordering::Relaxed);
    let (w, h) = if packed == 0 {
        (m.width, m.height)
    } else {
        (packed >> 32, packed as u32 as usize)
    };
    Some(yarixos_abi::DisplayInfo {
        width: w as _,
        height: h as _,
        stride: (w * 4) as _,
        fb_size: (w * h * 4).next_multiple_of(4096) as _,
        format: yarixos_abi::display::FORMAT_XRGB8888,
        refresh_mhz: 60_000,
        flags: yarixos_abi::display::FLAG_NO_HW_CURSOR,
        mode_serial: SERIAL.load(Ordering::Relaxed) as _,
        ..Default::default()
    })
}
static GAIN:AtomicUsize=AtomicUsize::new(100);
pub fn adjust(delta:i64)->usize{
    let level=(GAIN.load(Ordering::Relaxed) as i64+delta.clamp(-8,8)*10).clamp(20,100) as usize;
    GAIN.store(level,Ordering::Relaxed);
    crate::warn!("Display brightness {level}%");
    level
}
pub fn present(frames: &[memory::FramePage], rect: yarixos_abi::DisplayRect) {
    let Some(m) = MODE.get() else { return };
    let logical = info().unwrap();
    let (w, h) = (logical.width as usize, logical.height as usize);
    let Some(rect) = rect.clip(logical.width, logical.height) else {
        return;
    };
    if !GRAPHICAL.swap(true, Ordering::Relaxed) {
        if splash::active() { milestone(7, b"Desktop first frame"); splash::finish(); }
        crate::warn!("native desktop: presented");
        crate::bootlog::append(b"Desktop presented its first frame\n");
    }
    let gain=GAIN.load(Ordering::Relaxed) as u32;
    let right = rect.right() as usize;
    let bottom = rect.bottom() as usize;
    let fb = (BASE + (m.phys & 4095)) as *mut u32;
    let active = PHYSICAL.load(Ordering::Relaxed);
    let (pw, ph, stride) = if active == 0 {
        (m.width, m.height, m.stride)
    } else {
        (active >> 32, active as u32 as usize, active >> 32)
    };
    let swap = RGB.load(Ordering::Relaxed) != 0;
    // Native BGR scanout needs no resampling. Resolve each shadow page once
    // per scanline span. Firmware mappings still require volatile stores.
    if (pw,ph)==(w,h) && !swap && gain==100 {
        for y in rect.y as usize..bottom {
            let mut x=rect.x as usize;
            while x<right {
                let pos=y*w+x;
                let n=(1024-pos%1024).min(right-x);
                // SAFETY: the span is clipped to one shadow page and the
                // visible scanline. The physical row may include padding.
                unsafe {
                    let src=(frames[pos/1024].0 as *const u32).add(pos%1024);
                    let dst=fb.add(y*stride+x);
                    for j in 0..n {dst.add(j).write_volatile(src.add(j).read());}
                }
                x+=n;
            }
        }
        return;
    }
    for y in (rect.y as usize * ph).div_ceil(h)..(bottom * ph).div_ceil(h) {
        for x in (rect.x as usize * pw).div_ceil(w)..(right * pw).div_ceil(w) {
            let pixel = if (pw, ph) == (w, h) {
                y * w + x
            } else {
                (y * h / ph) * w + x * w / pw
            };
            // SAFETY: the display owns one shadow page per 1024 pixels.
            // Both coordinates are clipped to the mapped firmware surface.
            unsafe {
                let mut color = ((frames[pixel / 1024].0 as *const u32).add(pixel % 1024)).read();
                if swap {
                    color = (color & 0xff00) | ((color >> 16) & 255) | ((color & 255) << 16);
                }
                if gain<100{
                    let scale=|shift:u32| (((color>>shift)&255)*gain/100)<<shift;
                    color=(color&0xff000000)|scale(0)|scale(8)|scale(16);
                }
                fb.add(y * stride + x).write_volatile(color);
            }
        }
    }
}
static RGB: AtomicUsize = AtomicUsize::new(0);
pub fn rgb_order(value: bool) {
    RGB.store(value as usize, Ordering::Relaxed);
}
