//! Circuit-board desktop artwork shared by the compositor and Appearance previews.
use vibe_gfx::{Canvas, Color, GradientStop, LinearGradient, PointF, Rect};

/// Draw the Yarix processor and its routed traces into the supplied desktop bounds.
pub fn draw(c: &mut Canvas<'_>, r: Rect, dark: bool) {
    if r.is_empty() {
        return;
    }
    let (sky, base, copper, mask, ink) = if dark {
        (0x101e35, 0x060d19, 0x378e98, 0x142c3c, 0x76e4cf)
    } else {
        (0xe4edf1, 0xadcad0, 0x588c96, 0xc9dde0, 0x235966)
    };
    let stops = [
        GradientStop::new(0.0, Color::hex(sky)),
        GradientStop::new(1.0, Color::hex(base)),
    ];
    c.fill_gradient(r, &LinearGradient::vertical(r, &stops));
    let unit = (r.w as f32 / 930.0).min(r.h as f32 / 570.0);
    let cx = r.x as f32 + r.w as f32 * 0.68;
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
