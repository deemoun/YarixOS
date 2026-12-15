use super::*;
mod extra;
mod raster;
mod scroll;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FontEffects {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    Scroll(i16, i16, i16, i16, i16, i16),
    Clip(Option<[i16; 4]>),
    XorRect(i16, i16, i16, i16, u32, u32),
    Invert(i16, i16, i16, i16),
    Line(i16, i16, i16, i16, u32),
    Rect(i16, i16, i16, i16, u32, u32),
    Text(i16, i16, String, u16, u32),
    StyledText(i16, i16, String, u16, u32, bool, FontEffects),
    FixedText(i16, i16, String, u16, u32),
    Bitmap(i16, i16, u16, Vec<u32>),
}
#[derive(Default)]
pub(super) struct Graphics {
    pub(super) map_mode: u16,
    pub(super) extents: [(i16, i16); 2],
    pub(super) modes: [u16; 2],
    pub(super) origins: [(i16, i16); 2],
    pub ops: Vec<Draw>,
    saved: Vec<(u16, DcState)>,
    prior_fonts: [u16; 32],
    nested: [u8; 32],
    released: [bool; 32],
    targets: Vec<(u16, usize, [(i16, i16); 2], [(i16, i16); 2], u16)>,
    mono: u128,
    pub(super) memory_window: [(i16, i16); 16],
    pub(super) memory_view: [(i16, i16); 16],
    pub(super) memory_origin: [(i16, i16); 16],
    pub(super) memory: [Option<u16>; 16],
    pub(super) rop: u16,
    cards: Vec<(u16, Vec<u8>)>,
    palette: u16,
    palettes: Vec<Option<Vec<u8>>>,
    shapes: Vec<(u16, Vec<[i16; 4]>)>,
    metafiles: Vec<Option<Vec<u8>>>,
    regions: Vec<Option<[u16; 4]>>,
    clip_parts: Option<Vec<[i16; 4]>>,
    clip: Option<[u16; 4]>,
    pub(super) dimensions: Vec<(u16, u16)>,
    pub(super) bitmaps: Vec<Option<(usize, Vec<u32>)>>,
    objects: Vec<Option<(bool, u32)>>,
    pen: u16,
    brush: u16,
    pub(super) pos: (i16, i16),
    fonts: Vec<u16>,
    logfonts: Vec<[u8; 50]>,
    fixed_fonts: u64,
    font: u16,
    background: Option<u32>,
    mode: Option<u16>,
    text_color: u32,
    pixels: usize,
    align: u16,
}
struct DcState {
    memory_origin: Option<[(i16, i16); 3]>,
    palette: u16,
    origins: [(i16, i16); 2],
    extents: [(i16, i16); 2],
    modes: [u16; 2],
    map_mode: u16,
    pen: u16,
    brush: u16,
    font: u16,
    pub(super) pos: (i16, i16),
    rop: u16,
    clip_parts: Option<Vec<[i16; 4]>>,
    clip: Option<[u16; 4]>,
    align: u16,
    background: Option<u32>,
    mode: Option<u16>,
    text_color: u32,
}
impl Graphics {
    // Off-screen drawing must stay on the selected bitmap until a blit.
    fn memory_rect(
        &mut self,
        dc: u16,
        [a, b, x, y]: [i16; 4],
        fill: Option<u32>,
        edge: Option<u32>,
    ) -> u16 {
        let Some(i) = self.memory_index(dc) else {
            return 0;
        };
        let (ox, oy) = self.memory_origin[(dc - 2) as usize];
        let Some(Some((w, pixels))) = self.bitmaps.get_mut(i) else {
            return 0;
        };
        let (l, t, r, d) = (
            a as i32 - ox as i32,
            b as i32 - oy as i32,
            x as i32 - ox as i32,
            y as i32 - oy as i32,
        );
        let start = l.max(0) as usize;
        let end = (r.max(0) as usize).min(*w);
        if start >= end {
            return 1;
        }
        for row in t.max(0)..d.min((pixels.len() / *w) as i32) {
            let base = row as usize * *w;
            let span = &mut pixels[base + start..base + end];
            if let Some(c) = fill {
                span.fill(c)
            }
            if let Some(c) = edge {
                if row == t || row == d - 1 {
                    span.fill(c)
                }
                if l >= 0 {
                    span[0] = c
                }
                if r <= *w as i32 {
                    span[span.len() - 1] = c
                }
            }
        }
        1
    }

    fn effects(&self) -> FontEffects {
        let Some(f) = self.logfonts.get(self.font.wrapping_sub(256) as usize) else {
            return FontEffects::default();
        };
        FontEffects {
            bold: u16::from_le_bytes([f[8], f[9]]) >= 600,
            italic: f[10] != 0,
            underline: f[11] != 0,
            strike: f[12] != 0,
        }
    }
    // Each suspended DC's selected font is saved by the DC above it.
    fn saved_font_index(&self, dc: u16) -> Option<usize> {
        let i = if dc == 1 {
            0
        } else {
            self.targets.iter().rposition(|t| t.0 == dc)? + 1
        };
        (i < self.targets.len()).then_some(i)
    }
    fn dc_font(&self, dc: u16) -> u16 {
        self.saved_font_index(dc)
            .map_or(self.font, |i| self.prior_fonts[i])
    }
    fn fixed(&self) -> bool {
        self.fixed_for(self.font)
    }
    fn height(&self) -> u16 {
        self.height_for(self.font)
    }
    fn fixed_for(&self, font: u16) -> bool {
        matches!(font, 510 | 511 | 514)
            || (256..320).contains(&font) && self.fixed_fonts & (1u64 << (font - 256)) != 0
    }
    fn height_for(&self, font: u16) -> u16 {
        self.fonts
            .get(font.wrapping_sub(256) as usize)
            .copied()
            .unwrap_or(15)
    }
    fn color(&self, h: u16, default: u32) -> u32 {
        match h {
            500 | 506 => return 0xffffff,
            501 => return 0xc0c0c0,
            502 => return 0x808080,
            503 => return 0x404040,
            504 | 507 => return 0,
            _ => {}
        }
        self.objects
            .get(h.wrapping_sub(32) as usize)
            .copied()
            .flatten()
            .map_or(default, |o| o.1)
    }
    fn map_point(&self, x: &mut i16, y: &mut i16) {
        let [(a, b), (c, d)] = self.origins;
        let [(wx, wy), (vx, vy)] = self.extents;
        let map = |v: i16, origin: i16, dest: i16, w: i16, s: i16| {
            let diff = v as i64 - origin as i64;
            let offset = if self.map_mode >= 7 && w != 0 {
                diff * s as i64 / w as i64
            } else {
                diff
            };
            (offset + dest as i64).clamp(-32768, 32767) as i16
        };
        *x = map(*x, a, c, wx, vx);
        *y = map(*y, b, d, wy, vy);
    }
    fn current_clip(&self) -> Option<[i16; 4]> {
        self.ops
            .iter()
            .rev()
            .find_map(|op| {
                if let Draw::Clip(area) = op {
                    Some(*area)
                } else {
                    None
                }
            })
            .flatten()
    }
    // Clips in the display list are in device coordinates, including the
    // enclosing list row. Map only the new logical rectangle.
    fn text_clip(&self, [mut l, mut t, mut r, mut b]: [i16; 4]) -> Option<[i16; 4]> {
        self.map_point(&mut l, &mut t);
        self.map_point(&mut r, &mut b);
        if let Some([x, y, u, v]) = self.current_clip() {
            l = l.max(x);
            t = t.max(y);
            r = r.min(u);
            b = b.min(v);
        }
        (r > l && b > t).then_some([l, t, r, b])
    }
    pub(super) fn record(&mut self, mut op: Draw) -> Result<u16> {
        if let Draw::Text(x, y, s, h, c) = op {
            let effects = self.effects();
            op = if effects != FontEffects::default() {
                Draw::StyledText(x, y, s, h, c, self.fixed(), effects)
            } else if self.fixed() {
                Draw::FixedText(x, y, s, h, c)
            } else {
                Draw::Text(x, y, s, h, c)
            };
        }
        let point = |x: &mut i16, y: &mut i16| self.map_point(x, y);
        match &mut op {
            Draw::Scroll(x, y, r, t, ..)
            | Draw::Line(x, y, r, t, _)
            | Draw::Rect(x, y, r, t, ..)
            | Draw::XorRect(x, y, r, t, ..)
            | Draw::Invert(x, y, r, t) => {
                point(x, y);
                point(r, t);
            }
            Draw::Text(x, y, ..)
            | Draw::FixedText(x, y, ..)
            | Draw::StyledText(x, y, ..)
            | Draw::Bitmap(x, y, ..) => point(x, y),
            Draw::Clip(_) => {}
        }
        // A ruler may reissue the same labels after every scroll without
        // erasing them. Only fold runs uninterrupted by other drawing.
        if matches!(
            op,
            Draw::Text(..) | Draw::FixedText(..) | Draw::StyledText(..)
        ) && self
            .ops
            .iter()
            .rev()
            .take(16)
            .take_while(|d| {
                matches!(
                    d,
                    Draw::Text(..) | Draw::FixedText(..) | Draw::StyledText(..)
                )
            })
            .any(|d| d == &op)
        {
            return Ok(1);
        }
        // Two adjacent inversions of the same area restore the original pixels.
        if matches!(op, Draw::Invert(..) | Draw::XorRect(..)) && self.ops.last() == Some(&op) {
            self.ops.pop();
            return Ok(1);
        }
        // Drop previous commands fully covered by an opaque repaint. Timer-driven
        // updates can otherwise accumulate indefinitely between WM_PAINT calls.
        if let Draw::Rect(l, t, r, b, pen, fill) = &op
            && pen == fill
            && !self
                .ops
                .iter()
                .rev()
                .find_map(|op| {
                    if let Draw::Clip(area) = op {
                        Some(area.is_some())
                    } else {
                        None
                    }
                })
                .unwrap_or(false)
        {
            let mut clip = None;
            // A later raster scroll can still read a repainted source.
            // Keep only commands intersecting the source envelope.
            let mut source: Option<[i16; 4]> = None;
            for item in &self.ops {
                if let Draw::Scroll(x, y, u, v, ..) = *item {
                    source = Some(match source {
                        None => [x, y, u, v],
                        Some([a, b, c, d]) => [a.min(x), b.min(y), c.max(u), d.max(v)],
                    });
                }
            }
            self.ops.retain(|prev| {
                if let Draw::Clip(area) = prev {
                    clip = *area;
                    return true;
                }
                let Some([x, y, u, v]) = scroll::bounds(prev) else {
                    return true;
                };
                let [a, c, d, e] = clip.unwrap_or([x, y, u, v]);
                let [left, top, right, bottom] = [x.max(a), y.max(c), u.min(d), v.min(e)];
                left < *l
                    || top < *t
                    || right > *r
                    || bottom > *b
                    || source.is_some_and(|[sx, sy, su, sv]| {
                        left < su && top < sv && right > sx && bottom > sy
                    })
            });
        }
        if scroll::translate(&mut self.ops, &op, 3072) {
            return Ok(1);
        }
        // Each drawing command can now have a scoped clip and restore.
        if self.ops.len() >= 3072 {
            return Err(Error::Limit);
        }
        self.ops.push(op);
        Ok(1)
    }
}
#[derive(Default)]
pub(super) struct Menu {
    pub commands: Vec<(u16, String)>,
    pub flags: Vec<(u16, u16)>,
    pub groups: Vec<(String, usize, usize)>,
    lists: Vec<Vec<MenuItem>>,
    systems: Vec<(u16, usize)>,
    pub(super) accelerators: Vec<u8>,
}

struct MenuItem {
    id: u16,
    child: u16,
    label: String,
}
impl Menu {
    pub(super) fn system(&mut self, hwnd: u16, reset: bool) -> u16 {
        let i = if let Some(&(_, i)) = self.systems.iter().find(|e| e.0 == hwnd) {
            if !reset {
                return 100 + i as u16;
            }
            i
        } else {
            if reset || self.lists.len() >= 128 {
                return 0;
            }
            if self.lists.is_empty() {
                self.lists.push(Vec::new());
            }
            let i = self.lists.len();
            self.systems.push((hwnd, i));
            self.lists.push(Vec::new());
            i
        };
        self.lists[i] = [
            (0xf120, "Restore"),
            (0xf010, "Move"),
            (0xf000, "Size"),
            (0xf020, "Minimize"),
            (0xf030, "Maximize"),
            (0, ""),
            (0xf060, "Close"),
            (0xf130, "Switch To"),
        ]
        .into_iter()
        .map(|(id, label)| MenuItem {
            id,
            child: 0,
            label: label.into(),
        })
        .collect();
        if reset { 0 } else { 100 + i as u16 }
    }

    // Popup handles always point forward. This keeps lookup and flattening acyclic.
    fn locate(&self, i: usize, item: u16, position: bool) -> Option<(usize, usize)> {
        let list = self.lists.get(i)?;
        if position {
            return list.get(item as usize).map(|_| (i, item as usize));
        }
        for (j, e) in list.iter().enumerate() {
            if e.child == 0 && e.id == item {
                return Some((i, j));
            }
            if e.child != 0
                && let Some(found) = self.locate(e.child as usize - 100, item, false)
            {
                return Some(found);
            }
        }
        None
    }
    pub(super) fn popup_at(&self, group: usize) -> Option<(u16, u16)> {
        let (index, item) = self
            .lists
            .first()?
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.child != 0
                    && self
                        .lists
                        .get(item.child.wrapping_sub(100) as usize)
                        .is_some_and(|l| !l.is_empty())
            })
            .nth(group)?;
        Some((item.child, index as u16))
    }
    fn flatten(&mut self, i: usize) {
        for j in 0..self.lists[i].len() {
            let item = &self.lists[i][j];
            let (id, child, label) = (item.id, item.child, item.label.clone());
            if child != 0 {
                let start = self.commands.len();
                self.flatten(child as usize - 100);
                if i == 0 && self.commands.len() > start {
                    self.groups.push((label, start, self.commands.len()))
                }
            } else if id != 0 || i != 0 {
                self.commands.push((
                    if id == 65535 && label.is_empty() {
                        0
                    } else {
                        id
                    },
                    label,
                ))
            }
        }
    }
    fn refresh(&mut self) {
        self.groups.clear();
        self.commands.clear();
        if !self.lists.is_empty() {
            self.flatten(0)
        }
    }
    fn destroy_branch(&mut self, i: usize) {
        for e in core::mem::take(&mut self.lists[i]) {
            if e.child != 0 {
                self.destroy_branch(e.child as usize - 100)
            }
        }
    }
    fn remove(&mut self, h: u16, item: u16, position: bool, destroy: bool) -> bool {
        let Some((i, j)) = self.locate(h.wrapping_sub(100) as usize, item, position) else {
            return false;
        };
        let e = self.lists[i].remove(j);
        if e.child != 0 && destroy {
            self.destroy_branch(e.child as usize - 100)
        }
        self.refresh();
        if !self.commands.iter().any(|v| v.0 == e.id) {
            self.flags.retain(|v| v.0 != e.id)
        }
        true
    }
    fn read(&mut self, b: &[u8], pos: &mut usize, depth: usize) -> Result<u16> {
        if depth > 8 || self.lists.len() >= 64 {
            return Err(Error::Limit);
        }
        let i = self.lists.len();
        self.lists.push(Vec::new());
        loop {
            if self.lists[i].len() >= 128 || self.lists.iter().map(Vec::len).sum::<usize>() >= 256 {
                return Err(Error::Limit);
            }
            let flags = word(b, *pos)?;
            *pos += 2;
            let popup = flags & 16 != 0;
            let id = if popup {
                65535
            } else {
                let n = word(b, *pos)?;
                *pos += 2;
                n
            };
            let tail = b.get(*pos..).ok_or(Error::Truncated)?;
            let len = tail
                .iter()
                .take(512)
                .position(|&x| x == 0)
                .ok_or(Error::Format)?;
            *pos += len + 1;
            let child = if popup {
                self.read(b, pos, depth + 1)?
            } else {
                0
            };
            if !popup && flags & 11 != 0 {
                self.flags.push((id, flags & 11))
            }
            self.lists[i].push(MenuItem {
                id,
                child,
                label: String::from_utf8_lossy(&tail[..len]).replace('&', ""),
            });
            if flags & 128 != 0 {
                break;
            }
        }
        Ok(100 + i as u16)
    }
}
pub(super) fn resource_bitmap(b: &[u8]) -> Option<(usize, Vec<u32>)> {
    let get = |i| word(b, i).ok().map(usize::from);
    let (header, w, h, bits, step) = match get(0)? {
        12 if get(8)? == 1 => (12, get(4)?, get(6)?, get(10)?, 3),
        40 if get(6)? == 0 && get(10)? == 0 && get(12)? == 1 && get(16)? == 0 && get(18)? == 0 => {
            (40, get(4)?, get(8)?, get(14)?, 4)
        }
        _ => return None,
    };
    if w == 0 || h == 0 || w * h > 65536 || !matches!(bits, 1 | 4 | 8 | 24 | 32) {
        return None;
    }
    let stride = (w * bits).div_ceil(32) * 4;
    let start = header + if bits <= 8 { step * (1 << bits) } else { 0 };
    let rows = b.get(start..start + stride * h)?;
    let mut pixels = Vec::with_capacity(w * h);
    for row in rows.chunks_exact(stride).rev() {
        for x in 0..w {
            if bits >= 24 {
                let i = x * (bits / 8);
                pixels.push(u32::from_le_bytes([row[i], row[i + 1], row[i + 2], 0]));
                continue;
            }
            let idx = (row[x * bits / 8] as usize >> (8 - bits - x * bits % 8)) & ((1 << bits) - 1);
            let i = header + step * idx;
            pixels.push(u32::from_le_bytes([b[i], b[i + 1], b[i + 2], 0]));
        }
    }
    Some((w, pixels))
}
impl Cpu {
    // Input is bottom-up. A scan block may cover only one image in a strip.
    fn dib(
        &self,
        info: (u16, u16),
        (s, o): (u16, u16),
        w: usize,
        h: usize,
        bits: usize,
    ) -> Result<Vec<u32>> {
        let core = bits != 24 && self.read_at(info, 0)? == 12;
        let stride = (w * bits).div_ceil(32) * 4;
        let data = self
            .seg(s)?
            .bytes
            .get(o as usize..o as usize + stride * h)
            .ok_or(Error::Address)?;
        let mut pixels = Vec::with_capacity(w * h);
        for row in data.chunks_exact(stride).rev() {
            if bits == 24 {
                for &[b, g, r] in &row.as_chunks::<3>().0[..w] {
                    pixels.push(u32::from_le_bytes([b, g, r, 0]))
                }
                continue;
            }
            for x in 0..w {
                let n =
                    (row[x * bits / 8] as usize >> (8 - bits - x * bits % 8)) & ((1 << bits) - 1);
                if core {
                    // BITMAPCOREHEADER has RGBTRIPLE palette entries.
                    let start = info.1 as usize + 12 + n * 3;
                    let rgb = self
                        .seg(info.0)?
                        .bytes
                        .get(start..start + 3)
                        .ok_or(Error::Address)?;
                    pixels.push(u32::from_le_bytes([rgb[0], rgb[1], rgb[2], 0]));
                    continue;
                }
                let a = 40 + n * 4;
                pixels.push(
                    self.read_at(info, a)? as u32
                        | ((self.read_at(info, a + 2)? as u32 & 255) << 16),
                );
            }
        }
        Ok(pixels)
    }

    fn bitmap_text(&mut self, host: &impl Host, dc: u16, x: i16, y: i16, text: &str) -> bool {
        let g = &mut self.graphics;
        let Some(i) = g.memory_index(dc) else {
            return false;
        };
        let (a, b) = g.memory_origin[(dc - 2) as usize];
        let (height, fixed, effects) = (g.height(), g.fixed(), g.effects());
        let Some(Some((w, p))) = g.bitmaps.get_mut(i) else {
            return false;
        };
        host.bitmap_text(
            p,
            *w,
            [x as i32 - a as i32, y as i32 - b as i32],
            text,
            height,
            fixed,
            effects,
            g.text_color,
        )
    }
    fn active_dc(&self, dc: u16) -> bool {
        self.graphics.targets.last().map_or(1, |t| t.0) == dc
    }
    // begin_dc swaps each child's drawing with the current surface. Follow
    // those swaps to find a suspended surface without disturbing the DC stack.
    pub(super) fn surface_ops(&self, mut slot: Option<usize>) -> &[Draw] {
        for target in &self.graphics.targets {
            let next = Some((target.0 - 0x400) as usize);
            if slot == next {
                slot = None;
            } else if slot.is_none() {
                slot = next;
            }
        }
        slot.map_or(&self.graphics.ops, |i| &self.user.children[i].ops)
    }
    pub(super) fn begin_dc(&mut self, h: u16, clear: bool) -> Result<u16> {
        if matches!(h, 0 | 1 | 0x201) {
            return Ok(1);
        }
        let Some(c) = self.user.children.get_mut(h.wrapping_sub(0x400) as usize) else {
            return Ok(0);
        };
        if c.destroyed || self.graphics.targets.len() >= self.graphics.nested.len() {
            return Ok(0);
        }
        // A nested GetDC for the same child must see its live drawing.
        if self.graphics.targets.last().is_some_and(|t| t.0 == h) {
            let refs = &mut self.graphics.nested[self.graphics.targets.len() - 1];
            *refs = refs.checked_add(1).ok_or(Error::Limit)?;
            return Ok(h);
        }
        if clear {
            c.ops.clear()
        }
        self.graphics.prior_fonts[self.graphics.targets.len()] =
            core::mem::replace(&mut self.graphics.font, c.font);
        core::mem::swap(&mut c.ops, &mut self.graphics.ops);
        let retained = self
            .graphics
            .ops
            .iter()
            .map(|op| match op {
                Draw::Bitmap(_, _, _, p) => p.len(),
                _ => 0,
            })
            .sum();
        let pixels = core::mem::replace(&mut self.graphics.pixels, retained);
        let g = &mut self.graphics;
        g.targets.push((
            h,
            pixels,
            core::mem::take(&mut g.origins),
            core::mem::take(&mut g.extents),
            core::mem::take(&mut g.map_mode),
        ));
        Ok(h)
    }
    pub(super) fn end_dc(&mut self, h: u16) {
        // A caller can release a cached DC while another child is active.
        let Some(i) = self.graphics.targets.iter().rposition(|t| t.0 == h) else {
            return;
        };
        if self.graphics.nested[i] > 0 {
            self.graphics.nested[i] -= 1;
            return;
        }
        self.graphics.released[i] = true;
        self.unwind_dc();
    }
    // A destroyed popup can still own cached or nested DCs above the
    // document. Invalidate all its references without popping live callers.
    pub(super) fn discard_window_dcs(&mut self, hwnd: u16) {
        let g = &mut self.graphics;
        for (i, target) in g.targets.iter().enumerate() {
            if target.0 == hwnd {
                g.released[i] = true;
                g.nested[i] = 0;
            }
        }
        // A live DC stores its predecessor in child.ops until unwind.
        if !g.targets.iter().any(|t| t.0 == hwnd)
            && let Some(child) = self
                .user
                .children
                .get_mut(hwnd.wrapping_sub(0x400) as usize)
        {
            child.ops.clear();
        }
        self.unwind_dc();
    }
    fn unwind_dc(&mut self) {
        while let Some(&(h, pixels, origins, extents, mode)) = self.graphics.targets.last() {
            let last = self.graphics.targets.len() - 1;
            if !core::mem::take(&mut self.graphics.released[last]) {
                break;
            }
            self.graphics.targets.pop();
            self.graphics.font = self.graphics.prior_fonts[last];
            self.graphics.origins = origins;
            self.graphics.extents = extents;
            self.graphics.map_mode = mode;
            let c = &mut self.user.children[(h - 0x400) as usize];
            core::mem::swap(&mut c.ops, &mut self.graphics.ops);
            if c.destroyed {
                c.ops.clear();
            }
            self.graphics.pixels = pixels;
        }
    }
    pub(super) fn visual(&mut self, api: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        match api {
            Escape | RectVisible | PlayMetaFile | CombineRgn | CreateBitmapIndirect | LineDDA
            | SetMetaFileBits | CreatePolygonRgn | DeleteMetaFile | CopyMetaFile | EnumMetaFile
            | PlayMetaFileRecord | GetCharABCWidths | GetTextAlign | GetMenuString
            | HiliteMenuItem | TrackPopupMenu | GrayString | TabbedTextOut => {
                self.extra_visual(api, host)
            }
            ScrollDC | ScrollWindow | ScrollWindowEx => {
                let flags = if matches!(api, ScrollWindowEx) {
                    self.pop()?
                } else {
                    2
                };
                let (update, region) = if matches!(api, ScrollDC | ScrollWindowEx) {
                    (self.ptr()?, self.pop()?)
                } else {
                    ((0, 0), 0)
                };
                let clip = self.ptr()?;
                let area = self.ptr()?;
                let dy = self.pop()? as i16;
                let dx = self.pop()? as i16;
                let id = self.pop()?;
                let (w, h) = self.child_size(id);
                let (mut l, mut t, mut r, mut b) =
                    (0i16, 0i16, w.min(32767) as i16, h.min(32767) as i16);
                for p in [area, clip] {
                    if p != (0, 0) {
                        l = l.max(self.read_at(p, 0)? as i16);
                        t = t.max(self.read_at(p, 2)? as i16);
                        r = r.min(self.read_at(p, 4)? as i16);
                        b = b.min(self.read_at(p, 6)? as i16)
                    }
                }
                let mut dirty = [0; 4];
                if l < r && t < b && (dx != 0 || dy != 0) {
                    let (x, y, u, v) = (
                        l.max(l.saturating_sub(dx)),
                        t.max(t.saturating_sub(dy)),
                        r.min(r.saturating_sub(dx)),
                        b.min(b.saturating_sub(dy)),
                    );
                    if x < u && y < v {
                        let op = Draw::Scroll(x, y, u, v, dx, dy);
                        if self.active_dc(id) {
                            self.graphics.record(op)?;
                        } else if let Some(c) =
                            self.user.children.get_mut(id.wrapping_sub(0x400) as usize)
                        {
                            if !scroll::translate(&mut c.ops, &op, 1024) {
                                if c.ops.len() >= 1024 {
                                    return Err(Error::Limit);
                                }
                                c.ops.push(op)
                            }
                        } else {
                            return Ok(0);
                        }
                    }
                    dirty = match (dx, dy) {
                        (0, d) if d > 0 => [l, t, r, t.saturating_add(d).min(b)],
                        (0, d) => [l, b.saturating_add(d).max(t), r, b],
                        (d, 0) if d > 0 => [l, t, l.saturating_add(d).min(r), b],
                        (d, 0) => [r.saturating_add(d).max(l), t, r, b],
                        _ => [l, t, r, b],
                    };
                    if flags & 1 != 0 {
                        for child in &mut self.user.children {
                            if child.parent == id
                                && !child.destroyed
                                && child.rect[0] < r
                                && child.rect[1] < b
                                && child.rect[0].saturating_add(child.rect[2]) > l
                                && child.rect[1].saturating_add(child.rect[3]) > t
                            {
                                child.rect[0] = child.rect[0].saturating_add(dx);
                                child.rect[1] = child.rect[1].saturating_add(dy);
                            }
                        }
                    }
                    if !matches!(api, ScrollDC) && flags & 2 != 0 {
                        if id == 1 {
                            self.invalidate();
                        } else {
                            self.paint_child(id);
                        }
                    }
                }
                if update != (0, 0) {
                    for (a, v) in self.buffer(update, 8)?.chunks_exact_mut(2).zip(dirty) {
                        a.copy_from_slice(&v.to_le_bytes())
                    }
                }
                if let Some(Some(rect)) = self
                    .graphics
                    .regions
                    .get_mut(region.wrapping_sub(800) as usize)
                {
                    *rect = dirty.map(|x| x as u16);
                    self.graphics.shapes.retain(|a| a.0 != region);
                }
                Ok(if matches!(api, ScrollWindowEx) && dirty != [0; 4] {
                    if dx != 0 && dy != 0 { 3 } else { 2 }
                } else {
                    1
                })
            }

            GetOpenFileName | GetSaveFileName => {
                let p = self.ptr()?;
                // Packed 16-bit OPENFILENAME: DWORD size, two handles, filter,
                // custom filter, capacity and index, then the file buffer.
                if self.read_at(p, 0)? < 32 {
                    return Ok(0);
                }
                let ptr = (self.read_at(p, 26)?, self.read_at(p, 24)?);
                if self.read_at(p, 28)? < 9 {
                    return Ok(0);
                }
                let out = self.buffer(ptr, 9)?;
                if !host.choose(matches!(api, GetSaveFileName)) {
                    return Ok(0);
                }
                out.copy_from_slice(b"NOTE.TXT\0");
                Ok(1)
            }
            LoadMenu | LoadAccelerators => {
                let (sel, id) = self.ptr()?;
                self.pop()?;

                let kind = if matches!(api, LoadMenu) {
                    0x8004
                } else {
                    0x8009
                };
                let id =
                    if sel == 0 {
                        id
                    } else {
                        let name = self.string((sel, id))?;
                        let Some((_, _, key)) = self.image.named.iter().find(|(k, n, _)| {
                            *k == kind && n.eq_ignore_ascii_case(name.as_bytes())
                        }) else {
                            return Ok(0);
                        };
                        *key
                    };
                let Some((_, _, b)) = self
                    .image
                    .strings
                    .iter()
                    .find(|(k, n, _)| *k == kind && *n == id)
                else {
                    return Ok(0);
                };
                if kind == 0x8009 {
                    self.menu.accelerators = b.clone();
                    return Ok(77);
                }
                if word(b, 0)? != 0 {
                    return Err(Error::Format);
                }
                let mut pos = 4 + word(b, 2)? as usize;
                self.menu.flags.clear();
                self.menu.commands.clear();
                self.menu.groups.clear();
                self.menu.lists.clear();
                self.menu.systems.clear();
                let h = self.menu.read(b, &mut pos, 0)?;
                self.menu.refresh();
                Ok(h)
            }
            SetMenuItemBitmaps => {
                let checked = self.pop()?;
                let unchecked = self.pop()?;
                let flags = self.pop()?;
                let item = self.pop()?;
                let menu = self.pop()?;
                // The toolkit provides a standard check glyph. Support restoring it,
                // but report custom glyphs as unsupported.
                let valid = self
                    .menu
                    .lists
                    .get(menu.wrapping_sub(100) as usize)
                    .is_some_and(|list| {
                        if flags & 0x400 != 0 {
                            (item as usize) < list.len()
                        } else {
                            list.iter().any(|v| v.id == item)
                        }
                    });
                Ok((valid && checked == 0 && unchecked == 0) as u16)
            }
            GetMenuCheckMarkDimensions => {
                self.reg[2] = 13;
                Ok(13)
            }
            GetSubMenu | GetMenuItemID | GetMenuItemCount => {
                let index = if matches!(api, GetMenuItemCount) {
                    0
                } else {
                    self.pop()? as usize
                };
                let i = self.pop()?.wrapping_sub(100) as usize;
                let Some(list) = self.menu.lists.get(i) else {
                    return Ok(65535);
                };
                if matches!(api, GetMenuItemCount) {
                    return Ok(list.len() as u16);
                }
                let (id, child) = list.get(index).map_or((65535, 0), |e| (e.id, e.child));
                Ok(if matches!(api, GetSubMenu) { child } else { id })
            }
            TranslateAccelerator => {
                let p = self.ptr()?;
                let table = self.pop()?;
                let id = self.pop()?;
                let msg = self.read_at(p, 2)?;
                let key = self.read_at(p, 4)?;
                if id != 1 || table != 77 {
                    return Ok(0);
                }
                for rec in self.menu.accelerators.as_chunks::<5>().0 {
                    if rec[0] & 0x1c == 0
                        && msg == if rec[0] & 1 != 0 { 0x100 } else { 0x102 }
                        && word(rec, 1)? == key
                    {
                        self.callback(0x111, word(rec, 3)?, (1, 0), host)?;
                        return Ok(1);
                    }
                    if rec[0] & 128 != 0 {
                        break;
                    }
                }
                Ok(0)
            }
            GetMenuState | CheckMenuItem | EnableMenuItem => {
                let flags = self.pop()?;
                let mut id = self.pop()?;
                let menu = self.pop()?;
                if flags & 0x400 != 0 {
                    let Some(v) = self
                        .menu
                        .lists
                        .get(menu.wrapping_sub(100) as usize)
                        .and_then(|l| l.get(id as usize))
                    else {
                        return Ok(65535);
                    };
                    id = v.id;
                }
                if !self.menu.commands.iter().any(|e| e.0 == id) {
                    return Ok(65535);
                }
                if matches!(api, GetMenuState) {
                    return Ok(self
                        .menu
                        .flags
                        .iter()
                        .find(|e| e.0 == id)
                        .map_or(0, |e| e.1));
                }
                let mask = if matches!(api, CheckMenuItem) { 8 } else { 3 };
                if let Some((_, f)) = self.menu.flags.iter_mut().find(|e| e.0 == id) {
                    let old = *f & mask;
                    *f = *f & !mask | flags & mask;
                    Ok(old)
                } else {
                    self.menu.flags.push((id, flags & mask));
                    Ok(0)
                }
            }
            DeleteMenu | RemoveMenu => {
                let flags = self.pop()?;
                let item = self.pop()?;
                let h = self.pop()?;
                Ok(self
                    .menu
                    .remove(h, item, flags & 0x400 != 0, matches!(api, DeleteMenu))
                    as u16)
            }
            AppendMenu | InsertMenu | ModifyMenu => {
                let p = self.ptr()?;
                let value = self.pop()?;
                let flags = self.pop()?;
                let target = if matches!(api, AppendMenu) {
                    65535
                } else {
                    self.pop()?
                };
                let root = self.pop()?.wrapping_sub(100) as usize;
                let Some(list) = self.menu.lists.get(root) else {
                    return Ok(0);
                };
                let modify = matches!(api, ModifyMenu);
                let (i, j) = if !modify
                    && (target == 65535 || (flags & 0x400 != 0 && target as usize == list.len()))
                {
                    (root, list.len())
                } else if let Some(loc) = self.menu.locate(root, target, flags & 0x400 != 0) {
                    loc
                } else {
                    return Ok(0);
                };
                if flags & 0x100 != 0
                    || (flags & 4 != 0
                        && !self
                            .graphics
                            .bitmaps
                            .get(p.1.wrapping_sub(600) as usize)
                            .is_some_and(Option::is_some))
                    || (!modify
                        && (self.menu.lists[i].len() >= 128
                            || self.menu.lists.iter().map(Vec::len).sum::<usize>() >= 1024))
                {
                    return Ok(0);
                }
                let child = if flags & 16 != 0 { value } else { 0 };
                if flags & 16 != 0 {
                    let sub = child.wrapping_sub(100) as usize;
                    if sub <= i
                        || sub >= self.menu.lists.len()
                        || self.menu.lists.iter().enumerate().any(|(a, list)| {
                            list.iter()
                                .enumerate()
                                .any(|(b, e)| e.child == child && !(modify && a == i && b == j))
                        })
                    {
                        return Ok(0);
                    }
                }
                let separator = flags & 0x800 != 0;
                let id = if child != 0 {
                    65535
                } else if separator && !modify {
                    0
                } else {
                    value
                };
                let label = if separator || flags & 4 != 0 || p == (0, 0) {
                    String::new()
                } else {
                    let t = self.string(p)?;
                    if t.len() > 511 {
                        return Ok(0);
                    }
                    t.replace('&', "").replace('\x08', "\t")
                };
                let entry = MenuItem { id, child, label };
                if modify {
                    let old = core::mem::replace(&mut self.menu.lists[i][j], entry);
                    if old.id != id {
                        self.menu.flags.retain(|v| v.0 != old.id)
                    }
                } else {
                    self.menu.lists[i].insert(j, entry)
                }
                if child == 0 && id != 0 {
                    self.menu.flags.retain(|v| v.0 != id);
                    if flags & 11 != 0 {
                        self.menu.flags.push((id, flags & 11))
                    }
                }
                self.menu.refresh();
                Ok(1)
            }
            CreatePalette => {
                let p = self.ptr()?;
                let n = self.read_at(p, 2)? as usize;
                if n == 0 || n > 256 || self.graphics.palettes.len() >= 32 {
                    return Ok(0);
                }
                let a = p.1 as usize + 4;
                let palette = self
                    .seg(p.0)?
                    .bytes
                    .get(a..a + n * 4)
                    .ok_or(Error::Address)?
                    .to_vec();
                self.graphics.palettes.push(Some(palette));
                Ok(899 + self.graphics.palettes.len() as u16)
            }
            GetSystemPaletteEntries => {
                self.ptr()?;
                self.pop()?;
                self.pop()?;
                self.pop()?;
                Ok(0)
            }
            GetUpdateRgn => {
                let _erase = self.pop()?;
                let id = self.pop()?;
                let hwnd = self.pop()?;
                if self.text(hwnd).is_err() {
                    return Ok(0);
                }
                let (w, h) = if self.needs_paint(hwnd) {
                    self.child_size(hwnd)
                } else {
                    (0, 0)
                };
                let Some(Some(region)) =
                    self.graphics.regions.get_mut(id.wrapping_sub(800) as usize)
                else {
                    return Ok(0);
                };
                *region = [0, 0, w, h];
                self.graphics.shapes.retain(|a| a.0 != id);
                Ok(if w == 0 || h == 0 { 1 } else { 2 })
            }
            CreateRectRgnIndirect | CreateRectRgn | SetRectRgn => {
                let r = if matches!(api, CreateRectRgnIndirect) {
                    let p = self.ptr()?;
                    [
                        self.read_at(p, 0)?,
                        self.read_at(p, 2)?,
                        self.read_at(p, 4)?,
                        self.read_at(p, 6)?,
                    ]
                } else {
                    let b = self.pop()?;
                    let r = self.pop()?;
                    let t = self.pop()?;
                    [self.pop()?, t, r, b]
                };
                if matches!(api, SetRectRgn) {
                    let id = self.pop()?;
                    let Some(Some(v)) =
                        self.graphics.regions.get_mut(id.wrapping_sub(800) as usize)
                    else {
                        return Ok(0);
                    };
                    *v = r;
                    self.graphics.shapes.retain(|a| a.0 != id);
                    return Ok(1);
                }
                let pool = &mut self.graphics.regions;
                let i = pool.iter().position(Option::is_none).unwrap_or(pool.len());
                if i >= 64 {
                    return Ok(0);
                }
                if i == pool.len() {
                    pool.push(None)
                }
                pool[i] = Some(r);
                self.graphics.shapes.retain(|a| a.0 != 800 + i as u16);
                Ok(800 + i as u16)
            }
            SelectClipRgn => {
                let h = self.pop()?;
                self.pop()?;
                self.graphics.clip = if h == 0 {
                    None
                } else {
                    let Some(Some(r)) = self.graphics.regions.get(h.wrapping_sub(800) as usize)
                    else {
                        return Ok(0);
                    };
                    Some(*r)
                };
                self.graphics.clip_parts = self.graphics.shape(h);
                Ok(match self.graphics.clip_parts.as_deref() {
                    Some([]) => 1,
                    Some(rs) if rs.len() > 1 => 3,
                    _ => 2,
                })
            }
            GetClipBox => {
                let p = self.ptr()?;
                self.pop()?;
                let (w, h) = self.client_size();
                let r = self.graphics.clip.unwrap_or([0, 0, w, h]);
                for (v, b) in r.into_iter().zip(self.buffer(p, 8)?.chunks_exact_mut(2)) {
                    b.copy_from_slice(&v.to_le_bytes())
                }
                Ok(2)
            }
            CdtInit => {
                let h = self.ptr()?;
                let w = self.ptr()?;
                if self.graphics.cards.is_empty() {
                    let Some(bytes) = host.card_library() else {
                        return Ok(0);
                    };
                    if bytes.len() > 512 * 1024 {
                        return Ok(0);
                    }
                    let (hdr, ..) = header(&bytes)?;
                    self.graphics.cards = strings(hdr, &bytes, &mut Vec::new())?
                        .into_iter()
                        .filter_map(|(k, i, data)| (k == 0x8002).then_some((i, data)))
                        .collect();
                }
                let Some((_, data)) = self.graphics.cards.first() else {
                    return Ok(0);
                };
                let Some((width, pixels)) = resource_bitmap(data) else {
                    return Ok(0);
                };
                self.buffer(w, 2)?
                    .copy_from_slice(&(width as u16).to_le_bytes());
                self.buffer(h, 2)?
                    .copy_from_slice(&((pixels.len() / width) as u16).to_le_bytes());
                Ok(1)
            }
            CdtTerm => {
                self.graphics.cards.clear();
                Ok(1)
            }
            CdtAnimate => {
                for _ in 0..5 {
                    self.pop()?;
                }
                Ok(0)
            }
            CdtDraw | CdtDrawExt => {
                self.ptr()?;
                let mode = self.pop()?;
                let card = self.pop()?;
                let (h, w) = if matches!(api, CdtDrawExt) {
                    (self.pop()? as usize, self.pop()? as usize)
                } else {
                    (96, 71)
                };
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                let dc = self.pop()?;
                if !self.active_dc(dc)
                    || w * h > 65536
                    || w * h == 0
                    || self.graphics.pixels + w * h > 262144
                {
                    return Ok(0);
                }
                let id = match mode {
                    0 | 2 if card < 52 => 1 + (card % 4) * 13 + card / 4,
                    1 => card,
                    _ => return Ok(0),
                };
                let Some((_, data)) = self.graphics.cards.iter().find(|v| v.0 == id) else {
                    return Ok(0);
                };
                let Some((width, src)) = resource_bitmap(data) else {
                    return Ok(0);
                };
                let height = src.len() / width;
                let pixels = (0..w * h)
                    .map(|i| {
                        src[(i / w * height / h) * width + i % w * width / w]
                            ^ if mode == 2 { 0xffffff } else { 0 }
                    })
                    .collect();
                self.graphics.pixels += w * h;
                self.graphics.record(Draw::Bitmap(x, y, w as u16, pixels))
            }
            GetDCOrg => {
                self.pop()?;
                self.reg[2] = 0;
                Ok(0)
            }
            PtVisible => {
                let y = self.pop()?;
                let x = self.pop()?;
                let dc = self.pop()?;
                let (w, h) = self.child_size(dc);
                Ok((x < w && y < h) as u16)
            }
            GetPixel => {
                let y = self.pop()? as usize;
                let x = self.pop()? as usize;
                let dc = self.pop()?;
                let color = self.surface_mut(dc).and_then(|(w, p)| {
                    if x < w {
                        p.get(y * w + x).copied()
                    } else {
                        None
                    }
                });
                if let Some(c) = color {
                    self.reg[2] = (c & 255) as u16;
                    Ok(((c & 0xff00) | (c >> 16)) as u16)
                } else {
                    self.reg[2] = 65535;
                    Ok(65535)
                }
            }
            GetROP2 => {
                self.pop()?;
                Ok(if self.graphics.rop == 0 {
                    13
                } else {
                    self.graphics.rop
                })
            }
            GetBitmapBits | SetBitmapBits => {
                let p = self.ptr()?;
                let (hi, lo) = self.ptr()?;
                let id = self.pop()?.wrapping_sub(600) as usize;
                self.reg[2] = 0;
                let Some(Some((_, pixels))) = self.graphics.bitmaps.get(id) else {
                    return Ok(0);
                };
                let n = ((hi as usize) << 16 | lo as usize)
                    .min(pixels.len() * 4)
                    .min(65536 - p.1 as usize);
                if matches!(api, GetBitmapBits) {
                    let bytes: Vec<_> = pixels
                        .iter()
                        .flat_map(|c| c.to_le_bytes())
                        .take(n)
                        .collect();
                    self.buffer(p, n)?.copy_from_slice(&bytes)
                } else {
                    let bytes = self.buffer(p, n)?.to_vec();
                    if let Some(Some((_, pixels))) = self.graphics.bitmaps.get_mut(id) {
                        for (c, chunk) in pixels.iter_mut().zip(bytes.chunks(4)) {
                            let mut b = c.to_le_bytes();
                            b[..chunk.len()].copy_from_slice(chunk);
                            *c = u32::from_le_bytes(b) & 0xffffff
                        }
                    }
                }
                self.reg[2] = (n >> 16) as u16;
                Ok(n as u16)
            }
            GetObject => {
                let p = self.ptr()?;
                let cap = self.pop()? as usize;
                let id = self.pop()?;
                let index = id.wrapping_sub(256) as usize;
                if matches!(id, 510..=514)
                    || self.graphics.fonts.get(index).is_some_and(|&s| s != 0)
                {
                    let font = if let Some(info) = self.graphics.logfonts.get(index) {
                        *info
                    } else {
                        let mut info = [0; 50];
                        info[0] = 15;
                        info[8..10].copy_from_slice(&400u16.to_le_bytes());
                        let fixed = matches!(id, 510 | 511 | 514);
                        info[17] = if fixed { 0x31 } else { 0x22 };
                        let face = if fixed { "Courier" } else { "System" };
                        info[18..18 + face.len()].copy_from_slice(face.as_bytes());
                        info
                    };
                    if p == (0, 0) {
                        return Ok(50);
                    }
                    let n = cap.min(50);
                    self.buffer(p, n)?.copy_from_slice(&font[..n]);
                    return Ok(n as u16);
                }
                let Some(Some((w, pixels))) =
                    self.graphics.bitmaps.get(id.wrapping_sub(600) as usize)
                else {
                    return Ok(0);
                };
                let mut info = [0; 14];
                for (i, v) in [0, *w, pixels.len() / w, *w * 4, 0x2001].iter().enumerate() {
                    info[2 * i..2 * i + 2].copy_from_slice(&(*v as u16).to_le_bytes());
                }
                if p == (0, 0) {
                    return Ok(14);
                }
                let n = cap.min(14);
                self.buffer(p, n)?.copy_from_slice(&info[..n]);
                Ok(n as u16)
            }
            LoadBitmap => {
                let id = self.ptr()?;
                let module = self.pop()?;
                let key =
                    if id.0 == 0 {
                        id.1
                    } else {
                        let name = self.string(id)?;
                        let Some((_, _, i)) = self.image.named.iter().find(|(k, n, _)| {
                            *k == 0x8002 && n.eq_ignore_ascii_case(name.as_bytes())
                        }) else {
                            return Ok(0);
                        };
                        *i
                    };
                let slot = self
                    .graphics
                    .bitmaps
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(self.graphics.bitmaps.len());
                if slot >= 128 {
                    return Ok(0);
                }
                let bitmap = if module == 0 && (key == 32754 || (32744..=32749).contains(&key)) {
                    // OEM caption glyphs, pressed and normal variants.
                    let mut pixels = vec![0xc0c0c0; 16 * 16];
                    let shift = usize::from(key <= 32746);
                    let mut triangle = |y: usize, up: bool| {
                        for i in 0..4 {
                            let row = (y + shift + if up { i } else { 3 - i }) * 16;
                            pixels[row + 7 + shift - i..=row + 7 + shift + i].fill(0);
                        }
                    };
                    if key == 32754 {
                        for row in 6..10 {
                            pixels[row * 16 + 3..row * 16 + 13].fill(0);
                        }
                        for row in 7..9 {
                            pixels[row * 16 + 4..row * 16 + 12].fill(0xffffff);
                        }
                    } else {
                        match (32749 - key) % 3 {
                            0 => triangle(6, false),
                            1 => triangle(6, true),
                            _ => {
                                triangle(3, true);
                                triangle(9, false)
                            }
                        }
                    }
                    (16, pixels)
                } else {
                    let Some((_, _, data)) = self
                        .image
                        .strings
                        .iter()
                        .find(|(k, i, _)| *k == 0x8002 && *i == key)
                    else {
                        return Ok(0);
                    };
                    let Some(bitmap) = resource_bitmap(data) else {
                        return Ok(0);
                    };
                    bitmap
                };
                if slot == self.graphics.bitmaps.len() {
                    self.graphics.bitmaps.push(None)
                }
                self.graphics.mono &= !(1u128 << slot);
                self.graphics.bitmaps[slot] = Some(bitmap);
                Ok(600 + slot as u16)
            }
            CreatePopupMenu | CreateMenu => {
                if self.menu.lists.len() >= 128 {
                    return Ok(0);
                }
                self.menu.lists.push(Vec::new());
                Ok(99 + self.menu.lists.len() as u16)
            }
            DestroyMenu => {
                let h = self.pop()?;
                if h != 100 || self.menu.lists.is_empty() {
                    return Ok(0);
                }
                self.menu.commands.clear();
                self.menu.groups.clear();
                self.menu.flags.clear();
                self.menu.lists.clear();
                self.menu.systems.clear();
                Ok(1)
            }
            CreateDiscardableBitmap | CreateCompatibleBitmap => {
                let h = self.pop()?;
                let w = self.pop()?;
                let dc = self.pop()?;
                if dc == 0 {
                    return Ok(0);
                }
                for v in [w, h, 1, 32, 0, 0] {
                    self.push(v)?;
                }
                self.visual(CreateBitmap, host)
            }
            CreateBitmap => {
                let data = self.ptr()?;
                let bits = self.pop()?;
                let planes = self.pop()?;
                let h = self.pop()? as usize;
                let w = self.pop()? as usize;
                if w == 0
                    || h == 0
                    || w * h > 1024 * 1024
                    || self
                        .graphics
                        .bitmaps
                        .iter()
                        .flatten()
                        .map(|(_, p)| p.len())
                        .sum::<usize>()
                        + w * h
                        > 2 * 1024 * 1024
                    || planes != 1
                    || !matches!(bits, 1 | 4 | 8 | 24 | 32)
                {
                    return Ok(0);
                }
                let slot = self
                    .graphics
                    .bitmaps
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(self.graphics.bitmaps.len());
                if slot >= 128 {
                    return Ok(0);
                }
                let mut pixels = vec![0; w * h];
                if data != (0, 0) {
                    if bits != 1 {
                        return Ok(0);
                    }
                    let stride = w.div_ceil(16) * 2;
                    let start = data.1 as usize;
                    let bytes = self
                        .seg(data.0)?
                        .bytes
                        .get(start..start + stride * h)
                        .ok_or(Error::Address)?;
                    for (y, row) in bytes.chunks_exact(stride).enumerate() {
                        for x in 0..w {
                            if row[x / 8] & (128 >> (x % 8)) != 0 {
                                pixels[y * w + x] = 0xffffff
                            }
                        }
                    }
                }
                if slot == self.graphics.bitmaps.len() {
                    self.graphics.bitmaps.push(None)
                }
                if bits == 1 {
                    self.graphics.mono |= 1u128 << slot;
                } else {
                    self.graphics.mono &= !(1u128 << slot);
                }
                self.graphics.bitmaps[slot] = Some((w, pixels));
                Ok(600 + slot as u16)
            }
            CreateDIBitmap => {
                let usage = self.pop()?;
                let info = self.ptr()?;
                let (s, o) = self.ptr()?;
                let flags = self.ptr()?;
                let header = self.ptr()?;
                self.pop()?;
                let core = match self.read_at(header, 0)? {
                    12 => true,
                    40 => false,
                    _ => return Ok(0),
                };
                if usage != 0 || (!core && self.read_at(header, 16)? != 0) {
                    return Ok(0);
                }
                let w = self.read_at(header, 4)? as usize;
                let h = self.read_at(header, if core { 6 } else { 8 })? as usize;
                let bits = self.read_at(header, if core { 10 } else { 14 })? as usize;
                if !matches!(bits, 1 | 4 | 8 | 24)
                    || w == 0
                    || h == 0
                    || w * h > 65536
                    || self.graphics.bitmaps.len() >= 32
                {
                    return Ok(0);
                }
                let pixels = if flags.1 & 4 != 0 {
                    self.dib(info, (s, o), w, h, bits)?
                } else {
                    vec![0; w * h]
                };
                let h = 600 + self.graphics.bitmaps.len() as u16;
                self.graphics.bitmaps.push(Some((w, pixels)));
                Ok(h)
            }
            BitBlt | StretchBlt => {
                let rop = self.ptr()?;
                let extent = if matches!(api, StretchBlt) {
                    let sh = self.pop()?;
                    Some((self.pop()? as usize, sh as usize))
                } else {
                    None
                };
                let sy = self.pop()? as usize;
                let sx = self.pop()? as usize;
                let src = self.pop()?;
                let h = self.pop()? as usize;
                let w = self.pop()? as usize;
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                let dst = self.pop()?;
                let (sw, sh) = extent.unwrap_or((w, h));
                if !matches!(rop.0, 0xcc | 0x22 | 0x66 | 0x88 | 0xee)
                    || w * h == 0
                    || w * h > 524288
                    || sw * sh == 0
                {
                    return Ok(0);
                }
                let (sx, sy) = (sx as i16 as i32, sy as i16 as i32);
                let (width, data, sx, sy) = if let Some(i) = self.graphics.memory_index(src) {
                    let Some(Some((stride, bytes))) = self.graphics.bitmaps.get(i) else {
                        return Ok(0);
                    };
                    let (ox, oy) = self.graphics.memory_origin[(src - 2) as usize];
                    (*stride, bytes, sx - ox as i32, sy - oy as i32)
                } else if self.active_dc(src) {
                    let (a, b) = self.child_size(src);
                    if !self.graphics.flatten(a as usize, b as usize) {
                        return Ok(0);
                    }
                    let Draw::Bitmap(_, _, _, ref bytes) = self.graphics.ops[0] else {
                        return Ok(0);
                    };
                    (a as usize, bytes, sx, sy)
                } else {
                    return Ok(0);
                };
                if sx < 0
                    || sy < 0
                    || sx as usize + sw > width
                    || sy as usize + sh > data.len() / width
                {
                    return Ok(0);
                }
                let mut pixels = Vec::with_capacity(w * h);
                for row in 0..h {
                    let p = (sy as usize + row * sh / h) * width + sx as usize;
                    if w == sw {
                        pixels.extend_from_slice(&data[p..p + w])
                    } else {
                        pixels.extend((0..w).map(|col| data[p + col * sw / w]))
                    }
                }
                // A color-to-monochrome copy builds a transparency mask before the ROP.
                let mono = |dc| {
                    self.graphics
                        .memory_index(dc)
                        .is_some_and(|i| i < 128 && self.graphics.mono & (1u128 << i) != 0)
                };
                if mono(dst) && !mono(src) {
                    let key = self.graphics.background.unwrap_or(0xffffff);
                    for pixel in &mut pixels {
                        *pixel = if *pixel == key { 0xffffff } else { 0 };
                    }
                }
                if rop.0 != 0xcc {
                    let (ox, oy) = self
                        .graphics
                        .memory_origin
                        .get(dst.wrapping_sub(2) as usize)
                        .copied()
                        .unwrap_or_default();
                    let Some((stride, d)) = self.surface_mut(dst) else {
                        return Ok(0);
                    };
                    blit_rop(
                        d,
                        stride,
                        x as i32 - ox as i32,
                        y as i32 - oy as i32,
                        &pixels,
                        w,
                        rop.0,
                    );
                    return Ok(1);
                }
                if let Some(i) = self.graphics.memory_index(dst) {
                    let (ox, oy) = self.graphics.memory_origin[(dst - 2) as usize];
                    let Some(Some((stride, data))) = self.graphics.bitmaps.get_mut(i) else {
                        return Ok(0);
                    };
                    blit(
                        data,
                        *stride,
                        x as i32 - ox as i32,
                        y as i32 - oy as i32,
                        &pixels,
                        w,
                    );
                    return Ok(1);
                }
                if !self.active_dc(dst) {
                    return Ok(0);
                }
                if self.graphics.pixels + w * h > 262144 {
                    let (a, b) = self.child_size(dst);
                    if self.graphics.flatten(a as usize, b as usize)
                        && let Draw::Bitmap(_, _, stride, ref mut data) = self.graphics.ops[0]
                    {
                        blit(data, stride as usize, x as i32, y as i32, &pixels, w);
                        return Ok(1);
                    }
                    return Ok(0);
                }
                self.graphics.pixels += w * h;
                self.graphics.record(Draw::Bitmap(x, y, w as u16, pixels))
            }
            SetTextAlign => {
                let a = self.pop()?;
                self.pop()?;
                Ok(core::mem::replace(&mut self.graphics.align, a))
            }
            FillRgn => {
                let brush = self.pop()?;
                let region = self.pop()?;
                let dc = self.pop()?;
                let Some(parts) = self.graphics.shape(region) else {
                    return Ok(0);
                };
                let memory = self.graphics.memory_index(dc).is_some();
                if !memory && !self.active_dc(dc) {
                    return Ok(0);
                }
                let color = self.graphics.color(brush, 0xffffff);
                for rect in parts {
                    if memory {
                        self.graphics.memory_rect(dc, rect, Some(color), None);
                    } else {
                        let [l, t, r, b] = rect;
                        self.graphics.record(Draw::Rect(l, t, r, b, color, color))?;
                    }
                }
                Ok(1)
            }
            InvertRgn => {
                let region = self.pop()?;
                let dc = self.pop()?;
                let Some(parts) = self.graphics.shape(region) else {
                    return Ok(0);
                };
                if !self.active_dc(dc) {
                    return Ok(0);
                }
                for [x, y, r, b] in parts {
                    self.graphics.record(Draw::Invert(x, y, r, b))?;
                }
                Ok(1)
            }
            InvertRect | FrameRect => {
                let brush = if matches!(api, FrameRect) {
                    self.pop()?
                } else {
                    0
                };
                let p = self.ptr()?;
                let dc = self.pop()?;
                if !self.active_dc(dc) {
                    return Ok(0);
                }
                let [x, y, r, b] = [
                    self.read_at(p, 0)? as i16,
                    self.read_at(p, 2)? as i16,
                    self.read_at(p, 4)? as i16,
                    self.read_at(p, 6)? as i16,
                ];
                if matches!(api, InvertRect) {
                    return self.graphics.record(Draw::Invert(x, y, r, b));
                }
                let c = self.graphics.color(brush, 0);
                for (a, b, x, y) in [(x, y, r, y), (r, y, r, b), (r, b, x, b), (x, b, x, y)] {
                    self.graphics.record(Draw::Line(a, b, x, y, c))?;
                }
                Ok(1)
            }
            FillRect => {
                let brush = self.pop()?;
                let p = self.ptr()?;
                let dc = self.pop()?;
                let color = self.graphics.color(brush, 0xffffff);
                let rect = [
                    self.read_at(p, 0)? as i16,
                    self.read_at(p, 2)? as i16,
                    self.read_at(p, 4)? as i16,
                    self.read_at(p, 6)? as i16,
                ];
                if self.graphics.memory_index(dc).is_some() {
                    return Ok(self.graphics.memory_rect(dc, rect, Some(color), None));
                }
                let [x, y, r, b] = rect;
                self.graphics.record(Draw::Rect(x, y, r, b, color, color))
            }
            PatBlt => {
                let rop = self.ptr()?;
                let h = self.pop()? as i16;
                let w = self.pop()? as i16;
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                let dc = self.pop()?;
                let c = match rop.0 {
                    0 => 0,
                    0xff => 0xffffff,
                    _ => self.graphics.color(self.graphics.brush, 0xffffff),
                };
                if let Some(i) = self.graphics.memory_index(dc) {
                    let (ox, oy) = self.graphics.memory_origin[(dc - 2) as usize];
                    let Some(Some((stride, data))) = self.graphics.bitmaps.get_mut(i) else {
                        return Ok(0);
                    };
                    let (x, y) = (x as i32 - ox as i32, y as i32 - oy as i32);
                    let l = x.max(0) as usize;
                    let r = (x + w as i32).max(0).min(*stride as i32) as usize;
                    if l < r {
                        for row in y.max(0)..(y + h as i32).min((data.len() / *stride) as i32) {
                            let base = row as usize * *stride;
                            data[base + l..base + r].fill(c)
                        }
                    }
                    return Ok(1);
                }
                self.graphics
                    .record(Draw::Rect(x, y, x.wrapping_add(w), y.wrapping_add(h), c, c))
            }
            ExcludeClipRect | IntersectClipRect => {
                let b = self.pop()? as i16;
                let r = self.pop()? as i16;
                let t = self.pop()? as i16;
                let l = self.pop()? as i16;
                let dc = self.pop()?;
                let (w, h) = self.child_size(dc);
                let [a, y, x, z] = self.graphics.clip.unwrap_or([0, 0, w, h]);
                if matches!(api, ExcludeClipRect) {
                    let (left, top, right, bottom) = (a as i16, y as i16, x as i16, z as i16);
                    if l >= right || r <= left || t >= bottom || b <= top {
                        return Ok(2);
                    }
                    let mut rect = [a, y, x, z];
                    if l <= left && r >= right && t <= top {
                        rect[1] = b.min(bottom) as u16
                    } else if l <= left && r >= right && b >= bottom {
                        rect[3] = t.max(top) as u16
                    } else if t <= top && b >= bottom && l <= left {
                        rect[0] = r.min(right) as u16
                    } else if t <= top && b >= bottom && r >= right {
                        rect[2] = l.max(left) as u16
                    } else {
                        return Ok(3);
                    }
                    self.graphics.clip_parts = None;
                    self.graphics.clip = Some(rect);
                    return Ok(if rect[0] >= rect[2] || rect[1] >= rect[3] {
                        1
                    } else {
                        2
                    });
                }
                let (l, t, r, b) = (
                    l.max(a as i16),
                    t.max(y as i16),
                    r.min(x as i16),
                    b.min(z as i16),
                );
                self.graphics.clip = Some([l as u16, t as u16, r.max(l) as u16, b.max(t) as u16]);
                Ok(if r <= l || b <= t { 1 } else { 2 })
            }
            SaveDC => {
                let h = self.pop()?;
                let g = &mut self.graphics;
                if h == 0 || g.saved.len() >= 32 {
                    return Ok(0);
                }
                g.saved.push((
                    h,
                    DcState {
                        memory_origin: g.memory_origin.get(h.wrapping_sub(2) as usize).map(|&v| {
                            [
                                v,
                                g.memory_window[(h - 2) as usize],
                                g.memory_view[(h - 2) as usize],
                            ]
                        }),
                        palette: g.palette,
                        origins: g.origins,
                        extents: g.extents,
                        modes: g.modes,
                        map_mode: g.map_mode,
                        pen: g.pen,
                        brush: g.brush,
                        font: g.font,
                        pos: g.pos,
                        rop: g.rop,
                        clip: g.clip,
                        clip_parts: g.clip_parts.clone(),
                        align: g.align,
                        background: g.background,
                        mode: g.mode,
                        text_color: g.text_color,
                    },
                ));
                Ok(g.saved.iter().filter(|(id, _)| *id == h).count() as u16)
            }
            RestoreDC => {
                let level = self.pop()? as i16;
                let h = self.pop()?;
                let g = &mut self.graphics;
                let mut levels = g.saved.iter().enumerate().filter(|(_, s)| s.0 == h);
                let Some((i, _)) = (if level < 0 {
                    levels.rev().nth(level.unsigned_abs() as usize - 1)
                } else {
                    levels.nth(level.wrapping_sub(1) as usize)
                }) else {
                    return Ok(0);
                };
                let (_, s) = g.saved.remove(i);
                for j in (i..g.saved.len()).rev() {
                    if g.saved[j].0 == h {
                        g.saved.remove(j);
                    }
                }
                if let Some(origin) = s.memory_origin {
                    let i = (h - 2) as usize;
                    [g.memory_origin[i], g.memory_window[i], g.memory_view[i]] = origin;
                }
                g.pen = s.pen;
                g.brush = s.brush;
                g.font = s.font;
                g.origins = s.origins;
                g.extents = s.extents;
                g.modes = s.modes;
                g.map_mode = s.map_mode;
                g.pos = s.pos;
                g.palette = s.palette;
                g.rop = s.rop;
                g.clip = s.clip;
                g.clip_parts = s.clip_parts;
                g.align = s.align;
                g.background = s.background;
                g.mode = s.mode;
                g.text_color = s.text_color;
                Ok(1)
            }
            GetWindowDC | GetDC => {
                let h = self.pop()?;
                if let Some(c) = self.user.children.get_mut(h.wrapping_sub(0x400) as usize) {
                    c.direct = true
                }
                self.begin_dc(h, false)
            }
            ReleaseDC | EndPaint => {
                if matches!(api, EndPaint) {
                    self.ptr()?;
                } else {
                    self.pop()?;
                }
                let hwnd = self.pop()?;
                self.end_dc(hwnd);
                Ok(1)
            }
            BeginPaint => {
                let p = self.ptr()?;
                let hwnd = self.pop()?;
                self.validate(hwnd);
                if hwnd == 1 {
                    self.take_paint();
                }
                let (w, h) = self.child_size(hwnd);
                // BeginPaint validates a region. It does not erase pixels drawn
                // by GetDC before WM_PAINT (for example, owner-painted labels).
                let preserve = self
                    .user
                    .children
                    .get_mut(hwnd.wrapping_sub(0x400) as usize)
                    .is_some_and(|c| core::mem::take(&mut c.direct) && c.ops.len() < 1536);
                let dc = self.begin_dc(hwnd, !preserve)?;
                if dc == 0 {
                    return Ok(0);
                }
                let buf = self.buffer(p, 32)?;
                buf.fill(0);
                buf[..2].copy_from_slice(&dc.to_le_bytes());
                buf[8..10].copy_from_slice(&w.to_le_bytes());
                buf[10..12].copy_from_slice(&h.to_le_bytes());
                if hwnd >= 0x400 {
                    return Ok(dc);
                }
                self.graphics.ops.clear();
                self.graphics.pixels = 0;
                if self.user.background >= 32 {
                    let c = self.graphics.color(self.user.background, 0xffffff);
                    self.graphics
                        .record(Draw::Rect(0, 0, w as i16, h as i16, c, c))?;
                }
                Ok(1)
            }
            SetDIBitsToDevice => {
                // RGB, uncompressed 24-bit bottom-up DIB, full scan range.
                let usage = self.pop()?;
                let info = self.ptr()?;
                let (seg, off) = self.ptr()?;
                let lines = self.pop()?;
                let start = self.pop()?;
                let sy = self.pop()?;
                let sx = self.pop()?;
                let h = self.pop()?;
                let w = self.pop()?;
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                self.pop()?;
                let bits = self.read_at(info, 14)? as usize;
                if usage | start | sy | sx != 0
                    || lines != h
                    || w == 0
                    || h == 0
                    || self.read_at(info, 0)? != 40
                    || self.read_at(info, 4)? != w
                    || self.read_at(info, 8)? < h
                    || self.read_at(info, 12)? != 1
                    || !matches!(bits, 1 | 4 | 8 | 24)
                    || self.read_at(info, 16)? != 0
                    || self.read_at(info, 18)? != 0
                {
                    return Ok(0);
                }
                let n = w as usize * h as usize;
                if self.graphics.pixels + n > 262144 {
                    return Err(Error::Limit);
                }
                let pixels = self.dib(info, (seg, off), w as usize, h as usize, bits)?;
                self.graphics.pixels += n;
                self.graphics.record(Draw::Bitmap(x, y, w, pixels))?;
                Ok(h)
            }
            MulDiv => {
                let d = self.pop()? as i16 as i64;
                let b = self.pop()? as i16 as i64;
                let a = self.pop()? as i16 as i64;
                if d == 0 {
                    return Ok(0xffff);
                }
                let value =
                    (a * b).signum() * d.signum() * (((a * b).abs() + d.abs() / 2) / d.abs());
                Ok(i16::try_from(value).unwrap_or(-1) as u16)
            }
            RoundRect => {
                self.pop()?;
                self.pop()?;
                self.visual(Rectangle, host)
            }
            GetCharWidth => {
                let p = self.ptr()?;
                let last = self.pop()?;
                let first = self.pop()?;
                let dc = self.pop()?;
                let font = self.graphics.dc_font(dc);
                if last < first || last > 255 {
                    return Ok(0);
                }
                let height = self.graphics.height_for(font);
                let fixed = self.graphics.fixed_for(font);
                for (v, cell) in (first..=last).zip(
                    self.buffer(p, 2 * (last - first + 1) as usize)?
                        .chunks_exact_mut(2),
                ) {
                    let advance = host.text_width(&clipboard::decode(&[v as u8]), height, fixed);
                    cell.copy_from_slice(&advance.to_le_bytes());
                }
                Ok(1)
            }
            GetTextMetrics => {
                let ptr = self.ptr()?;
                let dc = self.pop()?;
                let font = self.graphics.dc_font(dc);
                let h = self.graphics.height_for(font);
                let descent = h / 5;
                let fixed = self.graphics.fixed_for(font);
                let avg = host
                    .text_width("abcdefghijklmnopqrstuvwxyz", h, fixed)
                    .div_ceil(26);
                let max = host.text_width("W", h, fixed).max(avg);
                let log = self
                    .graphics
                    .logfonts
                    .get(font.wrapping_sub(256) as usize)
                    .copied()
                    .unwrap_or([0; 50]);
                let weight = u16::from_le_bytes([log[8], log[9]]);
                let buf = self.buffer(ptr, 31)?;
                buf.fill(0);
                for (i, v) in [
                    h,
                    h - descent,
                    descent,
                    0,
                    0,
                    avg,
                    max,
                    if weight == 0 { 400 } else { weight },
                ]
                .iter()
                .enumerate()
                {
                    buf[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
                }
                buf[16..19].copy_from_slice(&log[10..13]);
                buf[23] = u8::from(!fixed);
                buf[19..23].copy_from_slice(&[32, 255, 63, 32]);
                buf[27] = 96;
                buf[29] = 96;
                Ok(1)
            }
            GetDeviceCaps => {
                let index = self.pop()?;
                self.pop()?;
                Ok(match index {
                    0 => 0x300,
                    2 | 14 => 1,
                    4 => 169,
                    6 => 127,
                    8 => 640,
                    10 => 480,
                    12 => 32,
                    16 | 18 => 8,
                    24 => 65535,
                    88 | 90 => 96,
                    _ => 0,
                })
            }
            SetBkMode | GetBkMode => {
                let old = self.graphics.mode.unwrap_or(2);
                if matches!(api, SetBkMode) {
                    let mode = self.pop()?;
                    if matches!(mode, 1 | 2) {
                        self.graphics.mode = Some(mode);
                    }
                }
                self.pop()?;
                Ok(old)
            }
            GetBkColor | GetTextColor => {
                self.pop()?;
                let color = if matches!(api, GetBkColor) {
                    self.graphics.background.unwrap_or(0xffffff)
                } else {
                    self.graphics.text_color
                };
                self.reg[2] = color as u16 & 255;
                Ok((color >> 16) as u16 | (color as u16 & 0xff00))
            }
            SetPixel => {
                let (hi, lo) = self.ptr()?;
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                self.pop()?;
                let color = ((lo as u32 & 255) << 16) | (lo as u32 & 0xff00) | (hi as u32 & 255);
                self.graphics.record(Draw::Bitmap(x, y, 1, vec![color]))?;
                self.reg[2] = hi & 255;
                Ok(lo)
            }
            SetTextColor | SetBkColor => {
                let (hi, lo) = self.ptr()?;
                self.pop()?;
                let color = ((lo as u32 & 255) << 16) | (lo as u32 & 0xff00) | (hi as u32 & 255);
                let old = if matches!(api, SetBkColor) {
                    self.graphics.background.replace(color).unwrap_or(0xffffff)
                } else {
                    core::mem::replace(&mut self.graphics.text_color, color)
                };
                self.reg[2] = old as u16 & 255;
                Ok((old >> 16) as u16 | (old as u16 & 0xff00))
            }
            CreateFont | CreateFontIndirect => {
                let ptr = self.ptr()?;
                // Five signed words, eight byte attributes and a 32-byte face.
                let mut info = [0u8; 50];
                if matches!(api, CreateFont) {
                    for attr in info[10..18].iter_mut().rev() {
                        *attr = self.pop()? as u8
                    }
                    for word in info[..10].chunks_exact_mut(2).rev() {
                        word.copy_from_slice(&self.pop()?.to_le_bytes())
                    }
                    if ptr != (0, 0) {
                        let face = self.string(ptr)?.as_bytes();
                        let n = face.len().min(31);
                        info[18..18 + n].copy_from_slice(&face[..n])
                    }
                } else {
                    let start = ptr.1 as usize;
                    info.copy_from_slice(
                        self.seg(ptr.0)?
                            .bytes
                            .get(start..start + 50)
                            .ok_or(Error::Address)?,
                    );
                }
                let height = u16::from_le_bytes([info[0], info[1]]);
                let pitch = info[17];
                let size = if height == 0 {
                    15
                } else {
                    (height as i16).unsigned_abs().clamp(6, 96)
                };
                let fonts = &mut self.graphics.fonts;
                let i = fonts.iter().position(|s| *s == 0).unwrap_or(fonts.len());
                if i >= 64 {
                    return Ok(0);
                }
                if i == fonts.len() {
                    fonts.push(size);
                    self.graphics.logfonts.push(info)
                } else {
                    fonts[i] = size;
                    self.graphics.logfonts[i] = info
                }
                if pitch & 3 == 1 || pitch & 0xf0 == 0x30 {
                    self.graphics.fixed_fonts |= 1 << i
                } else {
                    self.graphics.fixed_fonts &= !(1 << i)
                }
                Ok(i as u16 + 256)
            }
            GetStockObject => {
                let i = self.pop()?;
                Ok(if (0..=8).contains(&i) || (10..=14).contains(&i) {
                    500 + i
                } else {
                    0
                })
            }
            GetTextExtent => {
                let n = self.pop()?;
                let (sel, off) = self.ptr()?;
                let dc = self.pop()?;
                let font = self.graphics.dc_font(dc);
                let h = self.graphics.height_for(font);
                self.reg[2] = h;
                if n == 0 {
                    return Ok(0);
                }
                let Some(bytes) = self
                    .seg(sel)?
                    .bytes
                    .get(off as usize..off as usize + n as usize)
                else {
                    return Ok(0);
                };
                Ok(host.text_width(&clipboard::decode(bytes), h, self.graphics.fixed_for(font)))
            }
            CreatePen | CreateSolidBrush | CreatePatternBrush | CreateHatchBrush => {
                let (h, l) = if matches!(api, CreatePatternBrush) {
                    let index = self.pop()?.wrapping_sub(600) as usize;
                    let Some(Some((_, pixels))) = self.graphics.bitmaps.get(index) else {
                        return Ok(0);
                    };
                    // Fall back to a solid approximation for the flat-color renderer.
                    let c = pixels[0];
                    ((c & 255) as u16, ((c & 0xff00) | (c >> 16)) as u16)
                } else {
                    self.ptr()?
                };
                if matches!(api, CreateHatchBrush) {
                    self.pop()?;
                }
                let pen = matches!(api, CreatePen);
                if pen {
                    self.pop()?;
                    // PS_INSIDEFRAME uses a solid stroke inset into the bounds.
                    if !matches!(self.pop()?, 0 | 6) {
                        return Ok(0);
                    }
                }
                let color = ((l as u32 & 255) << 16) | (l as u32 & 0xff00) | (h as u32 & 255);
                let pool = &mut self.graphics.objects;
                let i = pool.iter().position(Option::is_none).unwrap_or(pool.len());
                if i >= 128 {
                    return Ok(0);
                }
                if i == pool.len() {
                    pool.push(None)
                }
                pool[i] = Some((pen, color));
                Ok(32 + i as u16)
            }
            SelectObject | DeleteObject => {
                let h = self.pop()?;
                let dc = if matches!(api, SelectObject) {
                    self.pop()?
                } else {
                    0
                };
                if matches!(api, DeleteObject)
                    && let Some(v) = self.graphics.palettes.get_mut(h.wrapping_sub(900) as usize)
                {
                    return Ok(v.take().is_some() as u16);
                }
                if matches!(api, DeleteObject)
                    && let Some(v) = self.graphics.regions.get_mut(h.wrapping_sub(800) as usize)
                {
                    return Ok(v.take().is_some() as u16);
                }
                if h == 599
                    || self
                        .graphics
                        .bitmaps
                        .get(h.wrapping_sub(600) as usize)
                        .is_some_and(Option::is_some)
                {
                    if matches!(api, DeleteObject) {
                        if h == self.user.clip.bitmap
                            || h == 599
                            || self.graphics.memory.contains(&Some(h))
                        {
                            return Ok(0);
                        }
                        self.graphics.bitmaps[(h - 600) as usize] = None;
                        if let Some(v) = self.graphics.dimensions.get_mut((h - 600) as usize) {
                            *v = (0, 0)
                        }
                        return Ok(1);
                    }
                    let Some(Some(v)) = self.graphics.memory.get_mut(dc.wrapping_sub(2) as usize)
                    else {
                        return Ok(0);
                    };
                    let old = core::mem::replace(v, h);
                    return Ok(if old == 0 { 599 } else { old });
                }
                let g = &mut self.graphics;
                if (510..=514).contains(&h)
                    || g.fonts
                        .get(h.wrapping_sub(256) as usize)
                        .is_some_and(|s| *s != 0)
                {
                    if matches!(api, DeleteObject) {
                        if h >= 510 || g.font == h {
                            return Ok(0);
                        }
                        g.fonts[(h - 256) as usize] = 0;
                        return Ok(1);
                    }
                    // A frame or suspended window can be measured while a child
                    // keeps its document DC open. Preserve the active selection.
                    let slot = if let Some(i) = g.saved_font_index(dc) {
                        &mut g.prior_fonts[i]
                    } else {
                        &mut g.font
                    };
                    let old = core::mem::replace(slot, h);
                    return Ok(if old == 0 { 513 } else { old });
                }
                if (500..=508).contains(&h) {
                    if matches!(api, DeleteObject) {
                        return Ok(0);
                    }
                    let (slot, default) = if h <= 505 {
                        (&mut g.brush, 500)
                    } else {
                        (&mut g.pen, 507)
                    };
                    let old = core::mem::replace(slot, h);
                    return Ok(if old == 0 { default } else { old });
                }
                let Some(slot) = g.objects.get_mut(h.wrapping_sub(32) as usize) else {
                    return Ok(0);
                };
                let Some((pen, _)) = *slot else { return Ok(0) };
                let selected = if pen { &mut g.pen } else { &mut g.brush };
                if matches!(api, DeleteObject) {
                    if *selected == h {
                        return Ok(0);
                    }
                    *slot = None;
                    Ok(1)
                } else {
                    let old = core::mem::replace(selected, h);
                    Ok(if old != 0 {
                        old
                    } else if pen {
                        507
                    } else {
                        500
                    })
                }
            }
            Polygon => {
                let n = self.pop()? as usize;
                let src = self.ptr()?;
                let dc = self.pop()?;
                // Bound command growth during long freehand drags.
                if self.graphics.ops.len() > 500
                    && self.active_dc(dc)
                    && self.graphics.active_child().is_some()
                {
                    let (w, h) = self.child_size(dc);
                    self.graphics.flatten(w as usize, h as usize);
                }
                if !(3..=256).contains(&n) {
                    return Ok(0);
                }
                let mut points = Vec::with_capacity(n + 1);
                for i in 0..n {
                    points.push((
                        self.read_at(src, i * 4)? as i16,
                        self.read_at(src, i * 4 + 2)? as i16,
                    ));
                }
                let memory = self.graphics.memory_index(dc);
                if memory.is_some() {
                    let (ox, oy) = self.graphics.memory_origin[(dc - 2) as usize];
                    for (x, y) in &mut points {
                        *x = x.saturating_sub(ox);
                        *y = y.saturating_sub(oy)
                    }
                }
                points.push(points[0]);
                let g = &mut self.graphics;
                let pen = g.color(g.pen, 0);
                let fill = g.color(g.brush, 0xffffff);
                // Alternate fill. Count a shared vertex only on the lower-inclusive edge.
                let mut hits = Vec::with_capacity(n);
                let top = points.iter().map(|p| p.1).min().unwrap().max(0);
                let bottom = points.iter().map(|p| p.1).max().unwrap().min(2048);
                for y in top..bottom {
                    hits.clear();
                    for e in points.windows(2) {
                        let ((a, b), (x, z)) = (e[0], e[1]);
                        if (b <= y) != (z <= y) {
                            hits.push(
                                (a as i64
                                    + (y as i64 - b as i64) * (x as i64 - a as i64)
                                        / (z as i64 - b as i64))
                                    as i16,
                            );
                        }
                    }
                    hits.sort_unstable();
                    for pair in hits.chunks_exact(2) {
                        if g.brush == 505 {
                            continue;
                        }
                        if let Some(i) = memory {
                            let Some(Some((w, d))) = g.bitmaps.get_mut(i) else {
                                return Ok(0);
                            };
                            let a = (pair[0].max(0) as usize).min(*w);
                            let b = (pair[1].max(0) as usize).min(*w);
                            let offset = y as usize * *w;
                            if let Some(row) = d.get_mut(offset + a..offset + b) {
                                row.fill(fill)
                            }
                        } else {
                            g.record(Draw::Line(pair[0], y, pair[1], y, fill))?;
                        }
                    }
                }
                for e in points.windows(2) {
                    let ((a, b), (x, y)) = (e[0], e[1]);
                    if g.pen == 508 {
                        break;
                    }
                    if let Some(i) = memory {
                        let Some(Some((w, d))) = g.bitmaps.get_mut(i) else {
                            return Ok(0);
                        };
                        raster::line(d, *w, a, b, x, y, pen);
                    } else {
                        g.record(Draw::Line(a, b, x, y, pen))?;
                    }
                }
                Ok(1)
            }
            MoveTo | LineTo | Rectangle => {
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                let (a, b) = if matches!(api, Rectangle) {
                    let b = self.pop()? as i16;
                    (self.pop()? as i16, b)
                } else {
                    core::mem::replace(&mut self.graphics.pos, (x, y))
                };
                let dc = self.pop()?;
                let g = &mut self.graphics;
                let c = g.color(g.pen, 0);
                if !matches!(api, MoveTo) && g.memory_index(dc).is_some() {
                    let edge = (g.pen != 508).then_some(c);
                    if matches!(api, Rectangle) {
                        let fill = (g.brush != 505).then(|| g.color(g.brush, 0xffffff));
                        return Ok(g.memory_rect(dc, [a, b, x, y], fill, edge));
                    }
                    let (ox, oy) = g.memory_origin[(dc - 2) as usize];
                    if let Some(color) = edge
                        && let Some((w, pixels)) = self.surface_mut(dc)
                    {
                        raster::line(
                            pixels,
                            w,
                            a.saturating_sub(ox),
                            b.saturating_sub(oy),
                            x.saturating_sub(ox),
                            y.saturating_sub(oy),
                            color,
                        );
                    }
                    return Ok(1);
                }
                if matches!(api, MoveTo) {
                    self.reg[2] = b as u16;
                    Ok(a as u16)
                } else if matches!(api, Rectangle) {
                    if g.brush == 505 {
                        // A hollow brush leaves the interior unchanged, including
                        // when the guest erases a rubber-band preview with XOR.
                        if g.pen != 508 && matches!(g.rop, 6 | 7 | 10) {
                            let edge = match g.rop {
                                6 => 0xffffff,
                                7 => c,
                                _ => c ^ 0xffffff,
                            };
                            return g.record(Draw::XorRect(a, b, x, y, edge, 0));
                        }
                        if g.pen != 508 && g.rop != 11 {
                            for (l, t, r, d) in
                                [(a, b, x, b), (x, b, x, y), (x, y, a, y), (a, y, a, b)]
                            {
                                g.record(Draw::Line(l, t, r, d, c))?;
                            }
                        }
                        return Ok(1);
                    }
                    match g.rop {
                        6 => g.record(Draw::Invert(a, b, x, y)),
                        7 | 10 => {
                            let mask = if g.rop == 10 { 0xffffff } else { 0 };
                            g.record(Draw::XorRect(
                                a,
                                b,
                                x,
                                y,
                                c ^ mask,
                                g.color(g.brush, 0xffffff) ^ mask,
                            ))
                        }
                        11 => Ok(1),
                        _ => g.record(Draw::Rect(a, b, x, y, c, g.color(g.brush, 0xffffff))),
                    }
                } else {
                    g.record(Draw::Line(a, b, x, y, c))
                }
            }
            DrawText => {
                let flags = self.pop()?;
                let p = self.ptr()?;
                let n = self.pop()?;
                let src = self.ptr()?;
                let dc = self.pop()?;
                let text = if n == 65535 {
                    String::from(self.string(src)?)
                } else {
                    if n > 1024 {
                        return Err(Error::Limit);
                    }
                    let at = src.1 as usize;
                    String::from_utf8_lossy(
                        self.seg(src.0)?
                            .bytes
                            .get(at..at + n as usize)
                            .ok_or(Error::Address)?,
                    )
                    .into_owned()
                };
                let text = if flags & 0x800 == 0 {
                    text.replace('&', "")
                } else {
                    text
                };
                let height = self.graphics.height() as i16;
                let w = host
                    .text_width(&text, height as u16, self.graphics.fixed())
                    .min(32767) as i32;
                let l = self.read_at(p, 0)? as i16 as i32;
                let t = self.read_at(p, 2)? as i16 as i32;
                let r = self.read_at(p, 4)? as i16 as i32;
                let b = self.read_at(p, 6)? as i16 as i32;
                if flags & 0x30 == 0x10 && r > l {
                    let mut line = String::new();
                    let mut y = t;
                    let mut widest = 0;
                    for word in text.split_whitespace().chain(core::iter::once("")) {
                        let old = line.len();
                        if old > 0 {
                            line.push(' ');
                        }
                        line.push_str(word);
                        if word.is_empty()
                            || old > 0
                                && host.text_width(&line, height as u16, self.graphics.fixed())
                                    as i32
                                    > r - l
                        {
                            line.truncate(old);
                            let width =
                                host.text_width(&line, height as u16, self.graphics.fixed()) as i32;
                            widest = widest.max(width);
                            let x = match flags & 3 {
                                1 => (l + r - width) / 2,
                                2 => r - width,
                                _ => l,
                            } as i16;
                            if flags & 0x400 == 0
                                && (y < b || flags & 0x100 != 0)
                                && !self.bitmap_text(host, dc, x, y as i16, &line)
                            {
                                self.graphics.record(Draw::Text(
                                    x,
                                    y as i16,
                                    line.clone(),
                                    height as u16,
                                    self.graphics.text_color,
                                ))?;
                            }
                            y += height as i32;
                            line.clear();
                            line.push_str(word);
                        }
                    }
                    if flags & 0x400 != 0 {
                        let buf = self.buffer(p, 8)?;
                        buf[4..6].copy_from_slice(&((l + widest) as i16).to_le_bytes());
                        buf[6..].copy_from_slice(&(y as i16).to_le_bytes());
                    }
                    return Ok((y - t).min(65535) as u16);
                }
                if flags & 0x400 != 0 {
                    let buf = self.buffer(p, 8)?;
                    buf[4..6].copy_from_slice(&((l + w) as i16).to_le_bytes());
                    buf[6..].copy_from_slice(&((t + height as i32) as i16).to_le_bytes());
                } else {
                    let x = match flags & 3 {
                        1 => (l + r - w) / 2,
                        2 => r - w,
                        _ => l,
                    };
                    let y = match flags & 12 {
                        4 => (t + b - height as i32) / 2,
                        8 => b - height as i32,
                        _ => t,
                    };
                    // DT_NOCLIP is opt-in. Intersect each field with the
                    // surrounding owner-draw item, then restore its clip.
                    let clip = flags & 0x100 == 0;
                    let prior = self.graphics.current_clip();
                    if clip {
                        let Some(bounds) = self
                            .graphics
                            .text_clip([l as i16, t as i16, r as i16, b as i16])
                        else {
                            return Ok(height as u16);
                        };
                        self.graphics.record(Draw::Clip(Some(bounds)))?;
                    }
                    self.graphics.record(Draw::Text(
                        x as i16,
                        y as i16,
                        text,
                        height as u16,
                        self.graphics.text_color,
                    ))?;
                    if clip {
                        self.graphics.record(Draw::Clip(prior))?;
                    }
                }
                Ok(height as u16)
            }
            ExtTextOut | TextOut => {
                let ext = matches!(api, ExtTextOut);
                let mut bounds = None;
                let mut opaque = None;
                if ext {
                    self.ptr()?;
                }
                let n = self.pop()? as usize;
                let (s, o) = self.ptr()?;
                if ext {
                    let rect = self.ptr()?;
                    let flags = self.pop()?;
                    if flags & 4 != 0 && rect != (0, 0) {
                        bounds = Some([
                            self.read_at(rect, 0)? as i16,
                            self.read_at(rect, 2)? as i16,
                            self.read_at(rect, 4)? as i16,
                            self.read_at(rect, 6)? as i16,
                        ]);
                    }
                    if flags & 2 != 0 && rect != (0, 0) {
                        opaque = Some([
                            self.read_at(rect, 0)? as i16,
                            self.read_at(rect, 2)? as i16,
                            self.read_at(rect, 4)? as i16,
                            self.read_at(rect, 6)? as i16,
                        ]);
                    }
                }
                let mut y = self.pop()? as i16;
                let mut x = self.pop()? as i16;
                let h = self.graphics.height() as i16;
                let dc = self.pop()?;
                if let Some([l, t, r, b]) = opaque {
                    let color = self.graphics.background.unwrap_or(0xffffff);
                    if self.graphics.memory_index(dc).is_some() {
                        self.graphics
                            .memory_rect(dc, [l, t, r, b], Some(color), None);
                    } else {
                        self.graphics.record(Draw::Rect(l, t, r, b, color, color))?;
                    }
                }
                if n == 0 {
                    return Ok(1);
                }
                if n > 1024 {
                    return Err(Error::Limit);
                }
                let buf = self
                    .seg(s)?
                    .bytes
                    .get(o as usize..o as usize + n)
                    .ok_or(Error::Address)?;
                let text = clipboard::decode(buf);
                let w = host
                    .text_width(&text, h as u16, self.graphics.fixed())
                    .min(32767) as i16;
                x = x.saturating_sub(match self.graphics.align & 6 {
                    6 => w / 2,
                    2 => w,
                    _ => 0,
                });
                if self.graphics.align & 24 != 0 {
                    y = y.saturating_sub(h);
                }
                if self.graphics.memory_index(dc).is_some()
                    && self.bitmap_text(host, dc, x, y, &text)
                {
                    return Ok(1);
                }
                let prior = self.graphics.current_clip();
                if let Some(area) = bounds {
                    let Some(rect) = self.graphics.text_clip(area) else {
                        return Ok(1);
                    };
                    self.graphics.record(Draw::Clip(Some(rect)))?;
                }
                if self.graphics.mode != Some(1)
                    && let Some(bg) = self.graphics.background
                {
                    let height = self.graphics.height() as i16;
                    let width = w;
                    self.graphics.record(Draw::Rect(
                        x,
                        y,
                        x.saturating_add(width),
                        y.saturating_add(height),
                        bg,
                        bg,
                    ))?;
                }
                self.graphics.record(Draw::Text(
                    x,
                    y,
                    text,
                    self.graphics.height(),
                    self.graphics.text_color,
                ))?;
                if bounds.is_some() {
                    self.graphics.record(Draw::Clip(prior))?;
                }
                Ok(1)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
// Collapse banded window drawing into one bounded, readable surface. A guest
// may copy pixels back into a memory DC before releasing the window DC.
impl Graphics {
    fn flatten(&mut self, w: usize, h: usize) -> bool {
        if w == 0
            || h == 0
            || w * h > 524288
            || self.ops.iter().any(|o| {
                matches!(
                    o,
                    Draw::Text(..) | Draw::FixedText(..) | Draw::StyledText(..) | Draw::Clip(_)
                )
            })
        {
            return false;
        }
        if let [Draw::Bitmap(0, 0, stride, p)] = self.ops.as_slice()
            && *stride as usize == w
            && p.len() == w * h
        {
            return true;
        }
        let mut data = vec![0xffffff; w * h];
        let mut budget = 8_000_000usize;
        for op in &self.ops {
            match *op {
                Draw::Bitmap(x, y, width, ref src) => {
                    let stride = width as usize;
                    if stride == 0 {
                        return false;
                    }
                    for (j, row) in src.chunks_exact(stride).enumerate() {
                        let dy = y as i32 + j as i32;
                        if !(0..h as i32).contains(&dy) {
                            continue;
                        }
                        let (l, r) = ((x as i32).max(0), (x as i32 + stride as i32).min(w as i32));
                        if r <= l {
                            continue;
                        }
                        let start = dy as usize * w + l as usize;
                        let skip = (l - x as i32) as usize;
                        let count = (r - l) as usize;
                        data[start..start + count].copy_from_slice(&row[skip..skip + count]);
                    }
                }
                Draw::Line(x, y, r, b, c) => {
                    let (x, y) = (x as i64, y as i64);
                    let (dx, dy) = (r as i64 - x, b as i64 - y);
                    let n = dx.abs().max(dy.abs());
                    if n as usize > budget {
                        return false;
                    }
                    budget -= n as usize;
                    for i in 0..n {
                        let (u, v) = (x + dx * i / n, y + dy * i / n);
                        if (0..w as i64).contains(&u) && (0..h as i64).contains(&v) {
                            data[v as usize * w + u as usize] = c
                        }
                    }
                }
                Draw::Rect(x, y, r, b, ..)
                | Draw::Invert(x, y, r, b)
                | Draw::XorRect(x, y, r, b, ..) => {
                    let (edge, fill) = match *op {
                        Draw::Rect(_, _, _, _, e, f) | Draw::XorRect(_, _, _, _, e, f) => (e, f),
                        _ => (0xffffff, 0xffffff),
                    };
                    let l = x.max(0) as usize;
                    let t = y.max(0) as usize;
                    let right = (r.max(0) as usize).min(w);
                    let bottom = (b.max(0) as usize).min(h);
                    if right <= l || bottom <= t {
                        continue;
                    }
                    let area = (right - l) * (bottom - t);
                    if area > budget {
                        return false;
                    }
                    budget -= area;
                    for j in t..bottom {
                        for i in l..right {
                            let color = if i == l || j == t || i + 1 == right || j + 1 == bottom {
                                edge
                            } else {
                                fill
                            };
                            let p = &mut data[j * w + i];
                            if matches!(op, Draw::Rect(..)) {
                                *p = color
                            } else {
                                *p ^= color
                            }
                        }
                    }
                }
                _ => return false,
            }
        }
        self.ops.clear();
        self.ops.push(Draw::Bitmap(0, 0, w as u16, data));
        self.pixels = w * h;
        true
    }
    fn memory_index(&self, dc: u16) -> Option<usize> {
        let h = (*self.memory.get(dc.checked_sub(2)? as usize)?)?;
        Some(h.checked_sub(600)? as usize)
    }
    pub(super) fn active_child(&self) -> Option<usize> {
        self.targets.last().map(|t| (t.0 - 0x400) as usize)
    }
}
fn blit(dst: &mut [u32], stride: usize, x: i32, y: i32, src: &[u32], w: usize) {
    blit_rop(dst, stride, x, y, src, w, 0xcc)
}
fn blit_rop(dst: &mut [u32], stride: usize, x: i32, y: i32, src: &[u32], w: usize, rop: u16) {
    for (j, row) in src.chunks_exact(w).enumerate() {
        let v = y + j as i32;
        if v < 0 || v as usize >= dst.len() / stride {
            continue;
        }
        let left = x.max(0);
        let right = (x + w as i32).min(stride as i32);
        if right <= left {
            continue;
        }
        let start = v as usize * stride + left as usize;
        let target = &mut dst[start..start + (right - left) as usize];
        let source = &row[(left - x) as usize..(right - x) as usize];
        if rop == 0xcc {
            target.copy_from_slice(source);
            continue;
        }
        for (d, &s) in target.iter_mut().zip(source) {
            *d = match rop {
                0x22 => *d & !s,
                0x66 => *d ^ s,
                0x88 => *d & s,
                0xee => *d | s,
                _ => s,
            };
        }
    }
}
