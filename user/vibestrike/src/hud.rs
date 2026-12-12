//! Native-resolution overlay for both maps.
use super::{Game, rect};
use yarixos_gfx::{Canvas, Color, Rect};

const GOLD: u32 = 0xffc55b;
const DIGITS: [u16; 10] = [
    0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717,
];

fn number(c: &mut Canvas, mut x: i32, y: i32, mut n: i32, count: i32, color: u32) {
    for _ in 0..count {
        let bits = DIGITS[(n % 10) as usize];
        for row in 0..5 {
            for col in 0..3 {
                if bits & (1 << (14 - row * 3 - col)) != 0 {
                    rect(c, x + col * 4, y + row * 4, 4, 4, color);
                }
            }
        }
        n /= 10;
        x -= 16;
    }
}

fn radar(c: &mut Canvas, g: &Game) {
    let r = (c.bounds().h / 12).clamp(30, 72);
    let mid = r + 16;
    let scale = 5. / r as f32;
    for y in -r..=r {
        for x in -r..=r {
            let d = x * x + y * y;
            if d > r * r {
                continue;
            }
            let wx = g.x - (g.dx * y as f32 + g.dy * x as f32) * scale;
            let wy = g.y + (g.dx * x as f32 - g.dy * y as f32) * scale;
            let open = wx >= 0. && wy >= 0. && g.level().tile(wx as i32, wy as i32) == b'.';
            let color = if d >= (r - 2) * (r - 2) {
                0xff95bc93
            } else if y == 0 || x == 0 {
                0xff507958
            } else if open {
                0xff35573d
            } else {
                0xff162c26
            };
            c.set_pixel(mid + x, mid + y, Color(color));
        }
    }
    for y in 0..8 {
        rect(c, mid - y / 2, mid - 5 + y, 1 + 2 * (y / 2), 1, 0xffe3a0);
    }
}

pub fn draw(c: &mut Canvas, g: &Game) {
    let (w, h) = (c.bounds().w, c.bounds().h);
    radar(c, g);
    let y = h - 42;
    let panel = Color(0xb0121518);
    c.fill_rect(Rect::new(8, y - 7, 108, 45), panel);
    let hp = if g.pain > 0. { 0xff563b } else { GOLD };
    rect(c, 20, y + 7, 20, 6, hp);
    rect(c, 27, y, 6, 20, hp);
    number(c, 88, y, g.health, 3, hp);
    rect(c, 9, h - 15, 104, 9, 0x23262b);
    rect(c, 11, h - 13, g.health, 5, hp);

    let mid = w / 2;
    let secs = g.time as i32;
    c.fill_rect(Rect::new(mid - 48, y - 7, 96, 34), panel);
    number(c, mid - 20, y, secs / 60, 2, GOLD);
    number(c, mid + 24, y, secs % 60, 2, GOLD);
    for dy in [4, 13] {
        rect(c, mid - 2, y + dy, 4, 4, GOLD);
    }

    let gun = &g.gun;
    c.fill_rect(Rect::new(w - 126, y - 7, 118, 45), panel);
    let ink = if gun.reload > 0. { 0xe4e7dc } else { GOLD };
    number(c, w - 90, y, gun.ammo[gun.slot] as i32, 2, ink);
    rect(c, w - 70, y, 2, 20, GOLD);
    number(c, w - 42, y, gun.reserve[gun.slot] as i32, 2, ink);
    for i in 0..=gun.slot as i32 {
        rect(c, w - 24 + i * 6, y + 4, 4, 16, GOLD);
    }
    for i in 0..g.count() {
        rect(c, w - 20 - i as i32 * 12, h - 15, 8, 8, 0xffa34d);
    }
}

/// Two original 512×256 first-person poses, decoded only at startup.
pub struct Hands(yarixos_gfx::Surface<'static>);
impl Hands {
    pub fn new() -> Self {
        let mut sheet = yarixos_gfx::Surface::new(512, 512);
        let source = include_bytes!("hands.rgb565");
        for (out, bytes) in sheet.pixels_mut().iter_mut().zip(source.chunks_exact(2)) {
            let v = u16::from_le_bytes([bytes[0], bytes[1]]) as u32;
            let r = (v >> 11) * 255 / 31;
            let g = ((v >> 5) & 63) * 255 / 63;
            let b = (v & 31) * 255 / 31;
            if g <= r + 16 || g <= b + 16 {
                *out = 0xff000000 | r << 16 | g.min(r.max(b)) << 8 | b;
            }
        }
        Self(sheet)
    }

    pub fn draw(&self, c: &mut Canvas, g: &Game) {
        let (w, h) = (c.bounds().w, c.bounds().h);
        let slot = g.gun.slot;
        let width = if slot == 0 {
            (w * 37 / 100).min(h * 2 / 3)
        } else {
            (w / 2).min(h * 9 / 10)
        };
        let height = width / 2;
        let moving = g.keys[..4].iter().any(|key| *key);
        let bob = if moving {
            ((g.time * 4.) % 2. - 1.).abs()
        } else {
            0.
        };
        let dip = (g.gun.reload * 3.).min(1.).max(g.draw_in);
        let x = if slot == 0 {
            w * 55 / 100
        } else {
            w - width + 8
        };
        let y = h - height
            + (height as f32
                * (0.05 + (g.zoom - 1.) * 0.7 + bob * 0.034 + dip * 0.65 - g.flash * 0.32))
                as i32;
        let dst = Rect::new(x + (bob * 6.) as i32, y, width, height);
        c.blit_scaled(
            &self.0.view(),
            Rect::new(0, slot as i32 * 256 + 2, 512, 252),
            dst,
            yarixos_gfx::Filter::Nearest,
        );
        if g.flash > 0.085 {
            let (px, py) = if slot == 0 {
                (x + width / 12, y + height / 8)
            } else {
                (x + width / 19, y + height / 6)
            };
            for (len, col) in [(19i32, 0xff9135), (10, 0xffea90), (5, 0xfffce0)] {
                for dy in -len..=len {
                    let half = (len - dy.abs()) / 2;
                    rect(c, px - half, py + dy, half * 2 + 1, 1, col);
                }
            }
        }
    }
}
