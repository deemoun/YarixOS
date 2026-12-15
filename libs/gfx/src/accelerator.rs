//! Optional synchronous offscreen operations. Only the host callback does I/O.
use crate::{BlitMode, Canvas, Color, Filter, Point, Rect, Size, Surface, View, mul_alpha};
use alloc::vec::Vec;

/// Packed BGRA source, destination and their dimensions. Op 3 uses straight
/// source alpha. Op 4 takes packed vertex data. The other operations use premultiplied pixels.
pub type Transfer = fn(u32, &[u32], Size, &mut [u32], Size) -> bool;

/// Reusable staging for the optional graphics device. A declined job leaves
/// the destination unchanged. Callers can then use normal canvas operations.
pub struct Accelerator {
    mask: u32,
    transfer: Transfer,
    input: Vec<u32>,
    output: Vec<u32>,
}

impl Accelerator {
    /// Mask bits 1, 2 and 3 select nearest, linear and alpha respectively. Bit 4 enables triangles.
    pub fn new(mask: u32, transfer: Transfer) -> Self {
        Self {
            mask,
            transfer,
            input: Vec::new(),
            output: Vec::new(),
        }
    }

    fn accepts(&self, op: u32, r: Rect) -> bool {
        self.mask & (1 << op) != 0
            && !r.is_empty()
            && r.w <= 2048
            && r.h <= 2048
            && r.w * r.h <= 1024 * 1024
    }

    /// Draw up to 85 triangles in submission order on black. Each vertex is
    /// [clip x, y, z, w, red, green, blue, alpha]. The first row is NDC y=-1.
    /// Colors are premultiplied. This pass has no depth buffer.
    pub fn triangles(&mut self, vertices: &[[f32; 8]], dst: &mut Surface<'_>) -> bool {
        if !self.accepts(4, dst.bounds())
            || dst.stride() != dst.width() as usize
            || vertices.is_empty()
            || vertices.len() > 255
            || !vertices.len().is_multiple_of(3)
            || vertices.iter().any(|v| {
                v[3] <= 0.0
                    || v.iter().any(|x| !x.is_finite())
                    || v[4..].iter().any(|x| !(0.0..=1.0).contains(x))
                    || v[4..7].iter().any(|x| *x > v[7])
            })
        {
            return false;
        }
        self.input.clear();
        self.input
            .extend(vertices.iter().flatten().map(|f| f.to_bits()));
        let size = dst.size();
        self.output.resize((size.w * size.h) as usize, 0);
        if !(self.transfer)(
            4,
            &self.input,
            Size::new(self.input.len() as i32, 1),
            &mut self.output,
            size,
        ) {
            return false;
        }
        dst.pixels_mut()[..self.output.len()].copy_from_slice(&self.output);
        true
    }

    /// Replace an entire tightly packed destination, including its alpha.
    pub fn scale(&mut self, src: &Surface<'_>, dst: &mut Surface<'_>, filter: Filter) -> bool {
        let op = if filter == Filter::Nearest { 1 } else { 2 };
        if !self.accepts(op, src.bounds())
            || !self.accepts(op, dst.bounds())
            || src.stride() != src.width() as usize
            || dst.stride() != dst.width() as usize
        {
            return false;
        }
        let size = dst.size();
        self.output.resize((size.w * size.h) as usize, 0);
        if !(self.transfer)(op, src.pixels(), src.size(), &mut self.output, size) {
            return false;
        }
        dst.pixels_mut()[..self.output.len()].copy_from_slice(&self.output);
        true
    }

    /// Composite only the visible part of a layer over an opaque canvas.
    pub fn over(&mut self, src: View<'_>, dst: &mut Canvas<'_>, at: Point, opacity: u8) -> bool {
        let r = src.bounds().translate(at.x, at.y).intersect(&dst.clip());
        if !self.accepts(3, r) {
            return false;
        }
        self.input.clear();
        self.output.clear();
        let x = r.x - at.x;
        for y in r.y..r.bottom() {
            let Some((left, row)) = dst.scanline_mut(y) else {
                return false;
            };
            let offset = (r.x - left) as usize;
            let background = &row[offset..offset + r.w as usize];
            if background.iter().any(|p| p >> 24 != 255) {
                return false;
            }
            self.output.extend_from_slice(background);
            self.input
                .extend(src.row(y - at.y, x, x + r.w).iter().map(|&p| {
                    let [r, g, b, a] = Color(mul_alpha(p, opacity as u32)).to_rgba();
                    u32::from_le_bytes([b, g, r, a])
                }));
        }
        if !(self.transfer)(3, &self.input, r.size(), &mut self.output, r.size()) {
            return false;
        }
        let image = View::new(&self.output, r.w, r.h, r.w as usize).unwrap();
        dst.blit(&image, image.bounds(), r.origin(), BlitMode::Copy);
        true
    }

    /// Copy the visible part through a separate texture so overlapping
    /// scrolls always read the old pixels. Returns false for clipped moves.
    pub fn scroll(&mut self, target: &mut Canvas<'_>, src: Rect, at: Point) -> bool {
        let bounds = target.clip();
        if !self.accepts(1, src)
            || !bounds.contains_rect(&src)
            || !bounds.contains_rect(&Rect::new(at.x, at.y, src.w, src.h))
        {
            return false;
        }
        self.input.clear();
        for y in src.y..src.bottom() {
            let Some((left, row)) = target.scanline_mut(y) else {
                return false;
            };
            let start = (src.x - left) as usize;
            self.input
                .extend_from_slice(&row[start..start + src.w as usize]);
        }
        self.output.resize(self.input.len(), 0);
        if !(self.transfer)(1, &self.input, src.size(), &mut self.output, src.size()) {
            return false;
        }
        let image = View::new(&self.output, src.w, src.h, src.w as usize).unwrap();
        target.blit(&image, image.bounds(), at, BlitMode::Copy);
        true
    }
}
