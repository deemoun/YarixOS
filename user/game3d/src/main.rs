#![no_std]
#![no_main]
extern crate alloc;
use yarixos_app::{
    Event,
    game::{GameWindow, Sprite},
};
use yarixos_gfx::{
    BlitMode, Canvas, Color, Point, Rect, Surface,
    game::{Renderer, Vertex},
};
use yarixos_proto::{Key, KeyState};
use yarixos_rt::{Result, time::Instant};
yarixos_rt::entry!(main);
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(e) => {
            yarixos_rt::println!("game3d: {e}");
            1
        }
    }
}
fn run() -> Result<()> {
    let flat = yarixos_rt::process::args().any(|arg| arg == "--2d");
    let bench = yarixos_rt::process::args().any(|arg| arg == "--bench");
    let name = if flat { "Sprite demo" } else { "Game 3D" };
    let mut window = GameWindow::open(name, name, 880, 660)?;
    if bench {
        window.set_fps(0);
    }
    let mut scene: alloc::boxed::Box<dyn FnMut(&mut Canvas, f32)> = if flat {
        let sprite = Sprite::new(
            &[
                b"...aa...",
                b"..abba..",
                b".abccba.",
                b"abccccba",
                b".abccba.",
                b"..abba..",
                b"...aa...",
            ],
            |p| {
                Color(match p {
                    b'a' => 0xff4d72da,
                    b'b' => 0xff38d4bd,
                    b'c' => 0xffe8fff5,
                    _ => 0,
                })
            },
        )
        .unwrap();
        alloc::boxed::Box::new(move |canvas, t| {
            let bounds = canvas.bounds();
            canvas.clear(Color(0xff101925));
            for i in 0..192 {
                let size = 12 + 8 * (i % 4);
                let x =
                    (i * 137 + (t * (50 + 35 * (i % 4)) as f32) as i32) % (bounds.w + size) - size;
                let y = (i * 89) % (bounds.h + size) - size;
                sprite.draw(canvas, Rect::new(x, y, size, size));
            }
        })
    } else {
        let mut gpu = Renderer::new(0, 0);
        let textures = [0x38d4bd, 0xffb244, 0x618dff, 0xfc6576, 0xb084fd, 0x5ee6ff].map(|c| {
            let mut tex = Surface::new(64, 64);
            for (i, p) in tex.pixels_mut().iter_mut().enumerate() {
                let (x, y) = (i % 64, i / 64);
                *p = 0xff000000
                    | if x < 2 || y < 2 || x > 61 || y > 61 {
                        0x101925
                    } else if (x / 8 + y / 8) % 2 == 0 {
                        c
                    } else {
                        (c & 0xfefefe) >> 1
                    };
            }
            tex
        });

        alloc::boxed::Box::new(move |canvas, angle| {
            let bounds = canvas.bounds();
            if gpu.view().bounds() != bounds {
                gpu = Renderer::new(bounds.w, bounds.h);
            }
            gpu.begin(Color(0xff101925));
            for (face, tex) in [
                [0, 1, 3, 2],
                [4, 5, 7, 6],
                [0, 2, 6, 4],
                [1, 3, 7, 5],
                [0, 1, 5, 4],
                [2, 3, 7, 6],
            ]
            .iter()
            .zip(&textures)
            {
                let verts = core::array::from_fn::<_, 4, _>(|i| {
                    let axis = |mask| if face[i] & mask == 0 { -1. } else { 1. };
                    let mut v = Vertex {
                        position: [axis(1), axis(2), axis(4)],
                        uv: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]][i],
                    }
                    .rotated(angle, angle * 0.57);
                    v.position[2] += 3.;
                    v
                });
                gpu.draw(
                    &verts,
                    &[[0, 1, 2], [0, 2, 3]],
                    Color(0xffffffff),
                    Some(&tex.view()),
                );
            }
            let view = gpu.view();
            let rect = view.bounds();

            canvas.blit(&view, rect, Point::ZERO, BlitMode::Copy);
        })
    };
    let mut elapsed = 0.4;
    let mut paused = false;
    let mut start = Instant::now();
    let mut frames = 0;
    loop {
        while let Some(e) = window.poll()? {
            match e {
                Event::CloseRequested { .. } => return Ok(()),
                Event::Key {
                    key: Key::Char(' '),
                    state: KeyState::Pressed,
                    ..
                } => {
                    paused = !paused;
                    window.redraw();
                    frames = 0;
                    start = Instant::now();
                }
                _ => (),
            }
        }
        if window.frame(!paused, |canvas, dt| {
            if !paused {
                elapsed += dt;
            }
            scene(canvas, elapsed);
        })? {
            frames += 1;
            if start.elapsed().as_millis() >= 1000 {
                let fps = frames * 1000 / start.elapsed().as_millis();
                if bench {
                    yarixos_rt::println!("game3d: {fps} FPS");
                    return Ok(());
                }
                window.title(&alloc::format!(
                    "{name}   {fps} FPS   Space pauses   F11 fullscreen   Esc exits"
                ))?;
                frames = 0;
                start = Instant::now();
            }
        }
    }
}
