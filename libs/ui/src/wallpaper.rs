//! Circuit-board desktop artwork shared by the compositor and Appearance previews.
use yarixos_gfx::{Canvas, Color, GradientStop, LinearGradient, PointF, Rect};

/// Draw the Yarix processor and its routed traces into the supplied desktop bounds.
pub fn draw(c: &mut Canvas<'_>, r: Rect, dark: bool) {
    if r.is_empty() {
        return;
    }
    let (sky, base, copper, mask, ink) = if dark {
        (0x16212c, 0x090f17, 0x40717d, 0x142c3c, 0x76e4cf)
    } else {
        (0xe8f1f6, 0xb4c7d4, 0x537d8e, 0xcadbe6, 0x205968)
    };
    let stops = [
        GradientStop::new(0.0, Color::hex(sky)),
        GradientStop::new(1.0, Color::hex(base)),
    ];
    c.fill_gradient(r, &LinearGradient::vertical(r, &stops));
    let unit = (r.w as f32 / 1800.0).min(r.h as f32 / 570.0);
    let cx = r.x as f32 + r.w as f32 * 0.90;
    let cy = r.y as f32 + r.h as f32 * 0.47;
    let point = |x: f32, y: f32| PointF::new(cx + unit * x, cy + unit * y);
    let trace = Color::hex(copper);
    // Route four fan-outs with 45-degree bends and staggered plated vias.
    for side in 0..4 {
        let rotate = |x, y| match side {
            0 => point(x, y),
            1 => point(-y, x),
            2 => point(-x, -y),
            _ => point(y, -x),
        };
        for i in 0..15 {
            let lane = (i as f32 - 7.0) * 6.5;
            let bend = 85.0 + (7.0 - (i as f32 - 7.0).abs()) * 6.0;
            let spread = lane * 1.6;
            let end = 188.0 + spread.abs() + ((i * 13 + side * 11) % 7) as f32 * 13.0;
            let nodes = [
                rotate(58.0, lane),
                rotate(bend, lane),
                rotate(bend + spread.abs(), lane + spread),
                rotate(end, lane + spread),
            ];
            for segment in nodes.windows(2) {
                c.draw_line(
                    segment[0],
                    segment[1],
                    (unit * 1.1).max(0.65),
                    trace.fade(130),
                );
            }
            let via = nodes[3];
            c.fill_circle(via.x, via.y, (2.4 * unit).max(0.8), trace);
            c.fill_circle(via.x, via.y, unit, Color::hex(base));
            c.draw_line(
                rotate(53.0, lane),
                rotate(60.0, lane),
                (unit * 3.0).max(0.8),
                trace,
            );
        }
    }
    let die = |radius: f32| {
        Rect::new(
            (cx - radius * unit) as i32,
            (cy - radius * unit) as i32,
            (2.0 * radius * unit) as i32,
            (2.0 * radius * unit) as i32,
        )
    };
    c.fill_rounded_rect(die(54.0), 6.0 * unit, Color::hex(mask));
    c.stroke_rounded_rect(die(54.0), 6.0 * unit, (unit * 1.5).max(0.8), trace);
    c.stroke_rounded_rect(die(46.0), 3.0 * unit, unit.max(0.6), trace.fade(130));
    // Index pads occupy the lower edge of the package like the launcher tiles.
    for x in [-32.0, -22.0, -12.0] {
        c.draw_line(point(x, 38.0), point(x + 4.0, 38.0), unit.max(1.0), trace);
    }
    let mark = Color::hex(ink);
    for (a, b) in [
        ((-23.0, -22.0), (0.0, 1.0)),
        ((23.0, -22.0), (0.0, 1.0)),
        ((0.0, 1.0), (0.0, 26.0)),
    ] {
        c.draw_line(
            point(a.0, a.1),
            point(b.0, b.1),
            (unit * 4.5).max(1.0),
            mark,
        );
    }
    let pin_one = point(-38.0, -38.0);
    c.fill_circle(pin_one.x, pin_one.y, 2.1 * unit, trace);
}

/// Scale the embedded top-down BGR24 artwork. The small settings thumbnail
/// uses the same crop as the desktop. Keep the mast and wordmark in view.
pub fn soviet(c: &mut Canvas<'_>, r: Rect, bmp: &[u8], w: i32, h: i32) {
    use yarixos_gfx::{Filter, Surface};
    if r.is_empty() || w <= 0 || h <= 0 || w % 4 != 0 { return; }
    let Some(data) = bmp.get(54..) else { return };
    if data.len() != w as usize * h as usize * 3 { return; }
    let mut src = Surface::new(w, h);
    for (pixel, bgr) in src.pixels_mut().iter_mut().zip(data.chunks_exact(3)) {
        *pixel = u32::from_le_bytes([bgr[0], bgr[1], bgr[2], 255]);
    }
    let sw = (h * r.w / r.h).clamp(1, w);
    let sh = (w * r.h / r.w).clamp(h * 9 / 10, h);
    let x = ((w - sw) * 7 / 10).min(w - sw);
    c.blit_scaled(&src.view(), Rect::new(x, 0, sw, sh), r, Filter::Bilinear);
}
