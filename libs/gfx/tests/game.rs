use yarixos_gfx::{
    Color, Point, Rect, Surface,
    game::{Sprite, cast_grid},
};

#[test]
fn grid_axes_negative_coordinates_and_open_maps() {
    let hit = cast_grid([-0.25, 0.5], [0., -2.], 4, |x, y| {
        ((x, y) == (-1, -2)).then_some(3)
    })
    .unwrap();
    assert!(hit.side_y);
    assert_eq!((hit.material, hit.distance, hit.u), (3, 0.75, 0.75));
    assert!(cast_grid([1., 1.], [0., 0.], 20, |_, _| Some(1)).is_none());
    let mut visits = 0;
    assert!(
        cast_grid([1., 1.], [1., 0.], 7, |_, _| {
            visits += 1;
            None
        })
        .is_none()
    );
    assert_eq!(visits, 7);
}

#[test]
fn sprite_transparency_clipping_and_depth_agree_with_probe() {
    let sprite = Sprite::new(&[b".##", b"###"], |p| {
        Color(if p == b'.' { 0 } else { 0xff123456 })
    })
    .unwrap();
    assert!(Sprite::new(&[b"a", b"ab"], |_| Color(0)).is_none());
    let mut image = Surface::new(5, 4);
    let dst = Rect::new(-1, 0, 6, 4);
    let depth = [4., 1., 3., 2., 4.];
    for y in 0..4 {
        for x in 0..5 {
            let visible = (x != 0 || y >= 2) && x % 2 == 0;
            assert_eq!(
                sprite.billboard(&mut image.canvas(), dst, &depth, 2., Some(Point::new(x, y))),
                visible
            );
            assert_eq!(image.pixels()[(y * 5 + x) as usize] != 0, visible);
        }
    }
    sprite.draw(&mut image.canvas(), dst);
    assert_eq!(image.pixels()[1], 0xff123456);
    assert_eq!(image.pixels()[0], 0);
}

#[test]
fn scanline_respects_subcanvas_origin_and_clip() {
    let mut surface = Surface::new(8, 5);
    let mut canvas = surface.canvas();
    canvas.set_clip(Rect::new(3, 2, 4, 2));
    let mut sub = canvas.sub(Rect::new(1, 1, 5, 3));
    assert!(sub.scanline_mut(0).is_none());
    let (x, row) = sub.scanline_mut(1).unwrap();
    assert_eq!((x, row.len()), (2, 3));
    row.fill(0xff00ff00);
    assert_eq!(
        &surface.pixels()[18..23],
        &[0, 0xff00ff00, 0xff00ff00, 0xff00ff00, 0]
    );
}

#[test]
fn camera_and_scaled_world_keep_the_destination_size() {
    use yarixos_gfx::game::{GridCamera, WorldBuffer};
    let camera = GridCamera {
        origin: [2., 3.],
        forward: [0., 1.],
    };
    assert_eq!(camera.project([5., 7.]), (4., -3.));
    let mut world = WorldBuffer::default();
    let mut dst = Surface::new(13, 9);
    for (scale, w, h) in [(50, 6, 4), (75, 9, 6), (100, 13, 9), (50, 6, 4)] {
        let color = Color(0xff000000 | u32::from(scale));
        world.draw(&mut dst.canvas(), scale, |c| {
            assert_eq!(c.bounds(), Rect::new(0, 0, w, h));
            c.fill_rect_copy(c.bounds(), color);
        });
        assert!(dst.pixels().iter().all(|&p| p == color.0));
    }
}
