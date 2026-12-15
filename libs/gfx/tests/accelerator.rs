use yarixos_gfx::{
    Accelerator, Color, Filter, Point, Rect, Surface,
    game::{Renderer, Vertex},
};

#[test]
fn overlapping_scroll_and_clipped_layer() {
    let mut device = Accelerator::new(10, |op, src, from, out, to| {
        assert_eq!(from, to);
        if op == 3 {
            assert_eq!(src, &[0x80ff0000; 2]);
            assert_eq!(out, &[0xff000000; 2]);
            out.fill(0xff800000);
        } else {
            assert_eq!(op, 1);
            out.copy_from_slice(src);
        }
        true
    });
    let mut s = Surface::new(4, 4);
    for (i, p) in s.pixels_mut().iter_mut().enumerate() {
        *p = i as u32;
    }
    assert!(device.scroll(&mut s.canvas(), Rect::new(0, 0, 4, 3), Point::new(0, 1)));
    assert_eq!(&s.pixels()[4..], &(0..12).collect::<Vec<_>>());
    s.pixels_mut().fill(Color::BLACK.0);
    let mut layer = Surface::new(4, 4);
    layer.pixels_mut().fill(0xffff0000);
    let mut c = s.canvas();
    c.set_clip(Rect::new(1, 1, 2, 1));
    assert!(!device.scroll(&mut c, Rect::new(0, 0, 4, 3), Point::new(0, 1)));
    assert!(device.over(layer.view(), &mut c, Point::new(-1, 0), 128));
    assert_eq!(
        &s.pixels()[4..8],
        &[0xff000000, 0xff800000, 0xff800000, 0xff000000]
    );
}

#[test]
fn rejected_work_never_leaks_partial_readback() {
    let mut gpu = Accelerator::new(14, |_, _, _, out, _| {
        out.fill(0);
        false
    });
    let mut s = Surface::new(4, 4);
    s.pixels_mut().fill(Color::WHITE.0);
    let layer = Surface::new(4, 4);
    assert!(!gpu.scale(&layer, &mut s, Filter::Nearest));
    assert!(!gpu.over(layer.view(), &mut s.canvas(), Point::ZERO, 255));
    assert!(!gpu.scroll(&mut s.canvas(), Rect::new(0, 0, 4, 3), Point::new(0, 1)));
    assert_eq!(s.pixels(), &[Color::WHITE.0; 16]);
}

#[test]
fn scanline_coverage_depth_and_near_clip() {
    let mut r = Renderer::new(64, 64);
    r.begin(Color::BLACK);
    let tri = |z: f32| {
        [[-1., -1., z], [1., -1., z], [0., 1., z]].map(|position| Vertex {
            position,
            uv: [0., 0.],
        })
    };
    assert!(r.draw(&tri(1.), &[[0, 1, 2]], Color::WHITE, None));
    assert!(r.draw(&tri(2.), &[[2, 1, 0]], Color::BLACK, None));
    for y in 0..64 {
        for x in 0..64 {
            let inside = (2 * x + 1 - 64i32).abs() * 2 < 2 * y + 1;
            assert_eq!(
                r.view().pixel(x, y),
                Some(if inside {
                    Color::WHITE.0
                } else {
                    Color::BLACK.0
                })
            );
        }
    }
    r.begin(Color::BLACK);
    let mut clipped = tri(1.);
    clipped[2].position[2] = -0.1;
    r.draw(&clipped, &[[0, 1, 2]], Color::WHITE, None);
    assert_eq!(r.view().pixel(32, 32), Some(Color::WHITE.0));
}

#[test]
fn triangles_validate_vertices_and_commit_only_completed_frames() {
    let mut target = Surface::new(4, 4);
    let mut gpu = Accelerator::new(16, |op, src, from, out, to| {
        assert_eq!(op, 4);
        assert_eq!((from.w, from.h, to.w, to.h), (24, 1, 4, 4));
        assert_eq!(src[3], 1f32.to_bits());
        out.fill(0xff112233);
        src[0] == 0
    });
    let mut vertices = [[0., 0., 0., 1., 1., 0., 0., 1.]; 3];
    assert!(!gpu.triangles(&vertices[..2], &mut target));
    assert!(!gpu.triangles(&[vertices[0]; 258], &mut target));
    vertices[0][0] = f32::NAN;
    assert!(!gpu.triangles(&vertices, &mut target));
    vertices[0][0] = 1.;
    assert!(!gpu.triangles(&vertices, &mut target));
    assert_eq!(target.pixels(), &[0; 16]);
    vertices[0][0] = 0.;
    assert!(gpu.triangles(&vertices, &mut target));
    assert_eq!(target.pixels(), &[0xff112233; 16]);
}
