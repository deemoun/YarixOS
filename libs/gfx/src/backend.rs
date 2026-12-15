//! Borrowed drawing batches. A backend must finish a command before the
//! next one can read its output. No handles or lifetimes cross a syscall.
use crate::{BlitMode, Canvas, Color, Filter, Point, Rect, View};

/// One operation in canvas coordinates.
#[derive(Clone, Copy)]
pub enum Draw<'a> {
    /// Fill a rectangle with a premultiplied color.
    Fill(Rect, Color),
    /// Copy pixels within the target, allowing overlap.
    CopyWithin(Rect, Point),
    /// Draw a source rectangle at a point using the specified blend mode.
    Blit(View<'a>, Rect, Point, BlitMode),
    /// Resample a source rectangle into a destination rectangle.
    Scale(View<'a>, Rect, Rect, Filter),
}

/// Return false only if the operation left the canvas and its state
/// untouched. The dispatcher then executes it on the CPU in order.
pub trait Backend {
    /// Execute one operation or decline it without side effects.
    fn try_draw(&mut self, canvas: &mut Canvas<'_>, command: Draw<'_>) -> bool;
}

/// Reuses scaling tables and scanlines between frames. Uses the target's
/// SIMD span kernels when enabled. One renderer can serve several surfaces.
#[derive(Default)]
pub struct Software {
    pub(crate) scratch: crate::blit::ScaleScratch,
}

impl Backend for Software {
    fn try_draw(&mut self, c: &mut Canvas<'_>, op: Draw<'_>) -> bool {
        match op {
            Draw::Fill(r, color) => c.fill_rect(r, color),
            Draw::CopyWithin(r, p) => c.copy_within(r, p),
            Draw::Blit(src, r, p, mode) => c.blit(&src, r, p, mode),
            Draw::Scale(src, r, d, f) => c.scale_with(&src, r, d, f, &mut self.scratch),
        }
        true
    }
}

/// Submit commands with ordered CPU fallback. Returns the number of
/// operations declined by the selected backend.
pub fn submit(backend: &mut dyn Backend, canvas: &mut Canvas<'_>, commands: &[Draw<'_>]) -> usize {
    let mut fallback = Software::default();
    let mut count = 0;
    for &op in commands {
        if !backend.try_draw(canvas, op) {
            fallback.try_draw(canvas, op);
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Surface;
    #[test]
    fn mixed_batch_respects_clip_and_order() {
        struct Fills;
        impl Backend for Fills {
            fn try_draw(&mut self, c: &mut Canvas<'_>, op: Draw<'_>) -> bool {
                if let Draw::Fill(r, v) = op {
                    c.fill_rect(r, v);
                    true
                } else {
                    false
                }
            }
        }
        let mut target = Surface::new(4, 1);
        let mut c = target.canvas();
        c.set_clip(Rect::new(1, 0, 3, 1));
        let r = Rect::new(0, 0, 2, 1);
        let ops = [
            Draw::Fill(r, Color::WHITE),
            Draw::CopyWithin(Rect::new(1, 0, 1, 1), Point::new(3, 0)),
            Draw::Fill(r, Color::BLACK),
        ];
        assert_eq!(submit(&mut Fills, &mut c, &ops), 1);
        assert_eq!(target.pixels(), &[0, Color::BLACK.0, 0, Color::WHITE.0]);
    }
}
