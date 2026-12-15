//! Fixed, repeatable fallback workloads. Run in release mode.
use std::{hint::black_box, time::Instant};
use yarixos_gfx::{
    Color, Point, Rect, Surface,
    game::{Renderer, Vertex},
};
fn measure(name: &str, mut f: impl FnMut()) {
    let mut samples = Vec::new();
    for _ in 0..9 {
        let t = Instant::now();
        for _ in 0..60 {
            f();
        }
        samples.push(t.elapsed().as_nanos() / 60);
    }
    samples.sort();
    println!("{name} {} ns", samples[4]);
}
fn main() {
    let mut r = Renderer::new(800, 600);
    let mut tex = Surface::new(64, 64);
    tex.pixels_mut().fill(0xff334455);
    let mesh = [[-1., -1., 1.2], [1., -1., 1.2], [0., 1., 1.2]].map(|position| Vertex {
        position,
        uv: [position[0] * 0.5 + 0.5, position[1] * 0.5 + 0.5],
    });
    for (name, texture) in [("solid", None), ("textured", Some(tex.view()))] {
        measure(name, || {
            r.begin(Color::BLACK);
            black_box(r.draw(
                black_box(&mesh),
                &[[0, 1, 2]],
                Color::WHITE,
                texture.as_ref(),
            ));
            black_box(r.view());
        });
    }
    let mut frame = Surface::new(1280, 800);
    measure("scroll", || {
        frame
            .canvas()
            .copy_within(Rect::new(0, 16, 1280, 784), Point::ZERO);
        black_box(frame.pixels());
    });
}
