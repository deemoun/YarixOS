//! Fixed software-rendering workload shared by the native YarixOS ports.
#![no_std]
#![no_main]

use core::{fmt::Write, hint::black_box};
use yarixos_gfx::{Canvas, Color, PointF, Rect, Surface};
use yarixos_rt::{cli::Io, time::Instant};

yarixos_rt::entry!(main);

fn fills(c: &mut Canvas<'_>) {
    c.clear(Color::hex(0x183044));
    for i in 0..32 {
        c.fill_rect(
            Rect::new(i * 7, i * 5, 80, 64),
            Color::hex(0x486780 + i as u32),
        );
    }
}

fn blends(c: &mut Canvas<'_>) {
    for i in 0..32 {
        c.fill_rect(
            Rect::new(i * 7, i * 5, 80, 64),
            Color::rgba(40, 160, 220, 128),
        );
    }
}

fn lines(c: &mut Canvas<'_>) {
    for i in 0..32 {
        let y = (7 * i) as f32;
        c.draw_line(
            PointF::new(4.0, y),
            PointF::new(315.0, 239.0 - y),
            2.0,
            Color::hex(0xfcb844),
        );
    }
}

// Time whole batches so the 10 ms native x86 clock can resolve each sample.
fn sample(surface: &mut Surface<'_>, draw: fn(&mut Canvas<'_>)) -> Option<u64> {
    let start = Instant::now();
    for batch in 1..=65536u64 {
        for _ in 0..4 {
            draw(&mut surface.canvas());
            black_box(surface.pixels());
        }
        let ns = start.elapsed().as_nanos() as u64;
        if ns >= 250_000_000 {
            return Some(ns / (batch * 4));
        }
    }
    None
}

fn main() -> i32 {
    let mut io = Io::take();
    let mut surface = Surface::new(320, 240);
    let _ = writeln!(
        io.out,
        "gfxbench v1 | {} | 320x240 software rendering",
        if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x86_64"
        }
    );
    let cases: [(&str, fn(&mut Canvas<'_>)); 3] = [
        ("Opaque fills", fills),
        ("Alpha blends", blends),
        ("Antialiased lines", lines),
    ];
    let mut scene_ns = 0;
    for (name, draw) in cases {
        draw(&mut surface.canvas());
        let mut times = [0; 3];
        for t in &mut times {
            let Some(ns) = sample(&mut surface, draw) else {
                let _ = writeln!(io.err(), "Insufficient clock progress");
                return 1;
            };
            *t = ns;
        }
        times.sort_unstable();
        scene_ns += times[1];
        let _ = writeln!(io.out, "{name}: {} ns/pass", times[1]);
    }
    let _ = writeln!(
        io.out,
        "Score: {} scenes/s (higher is faster)",
        1_000_000_000 / scene_ns
    );
    0
}
