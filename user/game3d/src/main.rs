#![no_std]
#![no_main]
extern crate alloc;
use yarixos_app::{Connection, Event, WindowOptions};
use yarixos_gfx::{
    BlitMode, Color, Point, Region, Surface,
    game::{Renderer, Vertex},
};
use yarixos_proto::{Key, KeyState};
use yarixos_rt::{Error, Result, time::Instant};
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
    let mut conn = Connection::connect("Game 3D", None)?;
    let mut win = conn.create_window(
        &WindowOptions::new("Game 3D   Space pauses   Esc exits", 480, 360)
            .fixed()
            .centered(),
    )?;
    let mut gpu = Renderer::new(480, 360);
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
    let mut angle = 0.4;
    let mut paused = false;
    let mut dirty = true;
    let mut last = Instant::now();
    let mut start = last;
    let mut frames = 0;
    loop {
        while let Some(e) = conn.poll()? {
            win.handle(&e);
            match e {
                Event::CloseRequested { .. }
                | Event::Key {
                    key: Key::Escape, ..
                } => return Ok(()),
                Event::Key {
                    key: Key::Char(' '),
                    state: KeyState::Pressed,
                    ..
                } => {
                    paused = !paused;
                    last = Instant::now();
                    dirty = true
                }
                _ => (),
            }
        }
        if win.apply_configure(&mut conn)?.is_some() {
            dirty = true
        }
        if win.visible() && win.can_draw() && (dirty || !paused) {
            if !paused {
                angle += last.elapsed().as_secs_f32().min(0.1)
            }
            last = Instant::now();
            dirty = false;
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
            win.canvas()
                .ok_or(Error::INVALID)?
                .blit(&view, rect, Point::ZERO, BlitMode::Copy);
            win.commit(&mut conn, &Region::from_rect(rect))?;
            frames += 1;
            if start.elapsed().as_millis() >= 1000 {
                let fps = frames * 1000 / start.elapsed().as_millis();
                win.set_title(
                    &mut conn,
                    &alloc::format!("Game 3D   {fps} FPS   Space pauses   Esc exits"),
                )?;
                if yarixos_rt::process::args().nth(1) == Some("--bench") {
                    yarixos_rt::println!("game3d: {fps} FPS");
                    return Ok(());
                }
                frames = 0;
                start = Instant::now();
            }
        }
        conn.wait(None, &mut [])?;
    }
}
