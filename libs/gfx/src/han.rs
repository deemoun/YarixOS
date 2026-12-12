//! Compact Simplified Chinese bitmap fallback for fonts missing a Han glyph.
use crate::{Canvas, Color, Rect};

const RECORD: usize = 66;
use core::sync::atomic::{AtomicPtr, Ordering};

type GlyphData = [u8; 6763 * RECORD];
static DATA: AtomicPtr<GlyphData> = AtomicPtr::new(core::ptr::null_mut());

/// Installs the read-only, process-lifetime mapping of the GB2312 glyph table.
pub fn install(bytes: &'static [u8]) {
    if let Ok(table) = <&GlyphData>::try_from(bytes) {
        DATA.store(core::ptr::from_ref(table).cast_mut(), Ordering::Release);
    }
}

fn bitmap(ch: char) -> Option<&'static [u8]> {
    if !('\u{4e00}'..='\u{9fff}').contains(&ch) { return None; }
    // install publishes only immutable static references. Earlier mappings remain valid.
    let glyphs = unsafe { DATA.load(Ordering::Acquire).as_ref()? };
    let mut lo = 0;
    let mut hi = glyphs.len() / RECORD;
    while lo < hi {
        let mid = (lo + hi) / 2;
        let offset = mid * RECORD;
        let code = u16::from_be_bytes([glyphs[offset], glyphs[offset + 1]]);
        match code.cmp(&(ch as u16)) {
            core::cmp::Ordering::Less => lo = mid + 1,
            core::cmp::Ordering::Greater => hi = mid,
            core::cmp::Ordering::Equal => return Some(&glyphs[offset + 2..offset + RECORD]),
        }
    }
    None
}

/// Whether the bundled fallback covers this character.
pub fn has_glyph(ch: char) -> bool { bitmap(ch).is_some() }

/// Draw a missing Han character into its destination box. Return whether it was covered.
pub fn draw(canvas: &mut Canvas<'_>, ch: char, rect: Rect, color: Color) -> bool {
    let Some(bits) = bitmap(ch) else { return false };
    let visible = rect.intersect(&canvas.clip());
    for y in visible.y..visible.bottom() {
        let row = (y - rect.y) * 16 / rect.h;
        for x in visible.x..visible.right() {
            let i = (row * 16 + (x - rect.x) * 16 / rect.w) as usize;
            let coverage = (bits[i / 4] >> (6 - 2 * (i % 4))) & 3;
            if coverage != 0 {
                canvas.fill_rect(Rect::new(x, y, 1, 1), color.fade(coverage * 85));
            }
        }
    }
    true
}
