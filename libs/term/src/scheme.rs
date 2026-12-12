//! Colour schemes: the 16 ANSI colours plus the terminal's own colours, with the YarixOS
//! circuit dark and light presets. Palette entries 16–255 are the standard xterm cube and
//! grey ramp.

use yarixos_gfx::Color;

use crate::cell::{PColor, unpack};

/// Colours of a terminal. All colours must be opaque.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scheme {
    /// Default text colour.
    pub fg: Color,
    /// Default background (also fills the padding).
    pub bg: Color,
    /// Cursor colour.
    pub cursor: Color,
    /// Text drawn on a block cursor.
    pub cursor_text: Color,
    /// Background of selected text.
    pub selection: Color,
    /// Scrollback position indicator.
    pub scrollbar: Color,
    /// ANSI colours 0–15 (black, red, green, yellow, blue, magenta, cyan, white, then the
    /// bright variants).
    pub ansi: [Color; 16],
}

impl Scheme {
    /// Dark graphite with a cyan cursor.
    pub const fn dark() -> Scheme {
        Scheme {
            fg: Color::hex(0xDBE9EF),
            bg: Color::hex(0x0C151E),
            cursor: Color::hex(0x52DDD4),
            cursor_text: Color::hex(0x091318),
            selection: Color::hex(0x254750),
            scrollbar: Color::hex(0x597480),
            ansi: [
                Color::hex(0x34413E), // black
                Color::hex(0xE8716C), // red
                Color::hex(0x8FCB7E), // green
                Color::hex(0xE3C46F), // yellow
                Color::hex(0x6FA9E8), // blue
                Color::hex(0xCC8EDC), // magenta
                Color::hex(0x52DDD4), // cyan (accent)
                Color::hex(0xC2CECA), // white
                Color::hex(0x687A75), // bright black
                Color::hex(0xFF8F89), // bright red
                Color::hex(0xAAE59A), // bright green
                Color::hex(0xF4DA8C), // bright yellow
                Color::hex(0x92C3F6), // bright blue
                Color::hex(0xE0AAEE), // bright magenta
                Color::hex(0x62DBCA), // bright cyan
                Color::hex(0xF0F5F3), // bright white
            ],
        }
    }

    /// Pale steel with a deep cyan cursor.
    pub const fn light() -> Scheme {
        Scheme {
            fg: Color::hex(0x192935),
            bg: Color::hex(0xF1F6F9),
            cursor: Color::hex(0x006F80),
            cursor_text: Color::hex(0xFFFFFF),
            selection: Color::hex(0xCCE5EC),
            scrollbar: Color::hex(0xA3B3AE),
            ansi: [
                Color::hex(0x192935), // black
                Color::hex(0xC0362F), // red
                Color::hex(0x2F8331), // green
                Color::hex(0x9A6700), // yellow (amber: legible on white)
                Color::hex(0x2860B5), // blue
                Color::hex(0x9338A8), // magenta
                Color::hex(0x006F80), // cyan (accent)
                Color::hex(0x6E7B77), // white (mid grey: visible on the light background)
                Color::hex(0x56635F), // bright black
                Color::hex(0xD9473F), // bright red
                Color::hex(0x3E9A3A), // bright green
                Color::hex(0xB07A00), // bright yellow
                Color::hex(0x3A76D0), // bright blue
                Color::hex(0xAD4FC2), // bright magenta
                Color::hex(0x129C8E), // bright cyan
                Color::hex(0x8F9C97), // bright white
            ],
        }
    }

    /// Palette entry `i` (0–255).
    pub fn palette(&self, i: u8) -> Color {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let v = i - 16;
                let lvl = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
                Color::rgb(lvl(v / 36), lvl((v / 6) % 6), lvl(v % 6))
            }
            _ => {
                let g = 8 + 10 * (i - 232);
                Color::rgb(g, g, g)
            }
        }
    }

    /// Resolves a packed cell colour; `default` is used for the default colour.
    #[inline]
    pub(crate) fn resolve(&self, c: u32, default: Color) -> Color {
        match unpack(c) {
            PColor::Default => default,
            PColor::Indexed(i) => self.palette(i),
            PColor::Rgb(v) => Color(0xFF00_0000 | v),
        }
    }
}

impl Default for Scheme {
    fn default() -> Self {
        Scheme::dark()
    }
}
