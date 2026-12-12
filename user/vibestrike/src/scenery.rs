//! One ray per column, one texture sample per pixel. Scanlines write directly
//! into the compositor buffer. Coordinates inside each 256px tile wrap.
use super::Game;
use alloc::vec::Vec;
use yarixos_gfx::{Canvas, Point, Rect};

#[derive(Clone, Copy, Default)]
struct Column {
    top: i32,
    foot: i32,
    split: i32,
    u: usize,
    dv: i32,
    light: u32,
    wall: usize,
    lower: usize,
    sky: usize,
}
pub struct Scenery {
    tiles: Vec<u32>,
    columns: Vec<Column>,
    sky: Vec<u32>,
    blocks: bool,
}

fn shade(c: u32, k: u32) -> u32 {
    0xff000000 | ((((c & 0xff00ff) * k) >> 8) & 0xff00ff) | ((((c & 0xff00) * k) >> 8) & 0xff00)
}
fn mix(a: u32, b: u32, k: u32) -> u32 {
    let ch = |mask: u32| (((a & mask) * (256 - k) + (b & mask) * k) >> 8) & mask;
    0xff000000u32 | ch(0xff00ff) | ch(0xff00)
}

fn noise(x: i32, y: i32, span: i32) -> i32 {
    let hash = |i: i32, j: i32| {
        let a = (i.rem_euclid(512 / span) as u32).wrapping_mul(0x9e3779b9)
            ^ (j as u32).wrapping_mul(0x477117db);
        ((a ^ (a >> 13)).wrapping_mul(0x85ebca6b) >> 24) as i32
    };
    let (i, j) = (x / span, y / span);
    let row = |j| (hash(i, j) * (span - x % span) + hash(i + 1, j) * (x % span)) / span;
    (row(j) * (span - y % span) + row(j + 1) * (y % span)) / span
}
fn sky_pixel(x: i32, y: i32, blocks: bool) -> u32 {
    let air = if blocks { 0xffac9e96 } else { 0xff539ee4 };
    let haze = if blocks { 0xfff1ba87 } else { 0xffe7e6dc };
    let mut c = mix(air, haze, (y * 2) as u32);
    let cloud = (noise(x, y * 3, 32) * 4 + noise(x, y * 3, 16) * 2 + noise(x, y * 3, 4)) / 7;
    c = mix(c, 0xfffff9ec, ((cloud - 130) * 3).clamp(0, 165) as u32);
    if blocks {
        let roof = 82 + ((x / 23 * 13) % 23);
        if y > roof {
            c = if (y - roof) % 6 < 3 && x % 5 < 3 {
                0xff807777
            } else {
                0xff9b8b81
            };
        }
    } else {
        let ridge = 80 + noise(x, 3, 32) / 10 + noise(x, 8, 8) / 20 + noise(x, 7, 2) / 36;
        if y > ridge {
            c = mix(
                0xff9f7168,
                0xffdfc4ac,
                (noise(x, y / 4, 4) / 2 + y - 80) as u32,
            );
        }
    }
    c
}

impl Scenery {
    pub fn new() -> Self {
        let bytes = include_bytes!("atlas.rgb565");
        let mut tiles = Vec::with_capacity(9 * 65536);
        for t in 0..9 {
            for y in 0..256 {
                for x in 0..256 {
                    let i = ((t / 3 * 256 + y) * 768 + t % 3 * 256 + x) * 2;
                    let v = u16::from_le_bytes([bytes[i], bytes[i + 1]]) as u32;
                    let (r, g, b) = (
                        (v >> 11) * 255 / 31,
                        ((v >> 5) & 63) * 255 / 63,
                        (v & 31) * 255 / 31,
                    );
                    let mut c = 0xff000000 | r << 16 | g << 8 | b;
                    if t == 0 || t == 1 {
                        c = mix(c, 0xffe6d2c7, if t == 1 { 68 } else { 32 });
                    }
                    if t >= 6 && (g > r + 20 && g > b + 20 || x < 2 || x > 253 || y < 2 || y > 253)
                    {
                        c = 0;
                    }
                    tiles.push(c);
                }
            }
        }
        Self {
            tiles,
            columns: Vec::new(),
            sky: Vec::new(),
            blocks: false,
        }
    }

    pub fn landscape(
        &mut self,
        g: &Game,
        c: &mut Canvas,
        depth: &mut [f32],
        focal: f32,
        horizon: i32,
    ) {
        let (w, h) = (c.bounds().w, c.bounds().h);
        let blocks = g.level().blocks;
        if self.sky.is_empty() || blocks != self.blocks {
            self.blocks = blocks;
            self.sky.clear();
            for y in 0..128 {
                for x in 0..512 {
                    self.sky.push(sky_pixel(x, y, blocks));
                }
            }
        }
        self.columns.resize(w as usize, Column::default());
        for (x, (col, z)) in self.columns.iter_mut().zip(depth).enumerate() {
            let k = (x as f32 - w as f32 * 0.5) / focal;
            let (rx, ry) = (g.dx - g.dy * k, g.dy + g.dx * k);
            let hit = g.ray(rx, ry).expect("enclosed map");
            let d = hit.distance.max(0.045);
            *z = d;
            let unit = focal / d;
            let along = if hit.side_y {
                g.x + d * rx
            } else {
                g.y + d * ry
            };
            let low = hit.material == b'H';
            let u = (along * 128.) as usize;
            let height = if low {
                1.15
            } else if blocks {
                3.65
            } else {
                1.55 + noise((along * 64.) as i32, 13, 32) as f32 * 0.002
                    + noise((along * 64.) as i32, 7, 4) as f32 * 0.0005
            };
            let foot = horizon + (unit * g.eye()) as i32;
            let top = foot - (unit * height) as i32;
            let wall = match (blocks, low) {
                (false, false) => 0,
                (false, true) => 2,
                (true, false) => 3,
                (true, true) => 5,
            };
            let light = if hit.side_y {
                if ry < 0. { 245. } else { 175. }
            } else {
                220.
            };
            let split = if blocks && !low {
                foot - unit as i32
            } else {
                foot
            };
            // Continuous four-quadrant panorama indexed by the ray's direction.
            let q = ry / (rx.abs() + ry.abs());
            let a = if rx >= 0. { q } else { 2. - q };
            *col = Column {
                top,
                foot,
                split,
                u: u & 255,
                dv: 65536 / (split - top).max(1),
                light: (light / (1. + d * 0.019)) as u32,
                wall: wall * 65536,
                lower: 5 * 65536,
                sky: ((a * 128.) as i32 & 511) as usize,
            };
        }
        let floor = if blocks { 4 * 65536 } else { 65536 };
        // Roof over the eastern loading hall. Project the ceiling at wall height.
        let hall = g.map == 2;
        for y in 0..h {
            let Some((start, row)) = c.scanline_mut(y) else {
                continue;
            };
            let sy = (127 - ((horizon - y) as f32 * 156. / (h as f32 * g.zoom)) as i32)
                .clamp(0, 127) as usize
                * 512;
            let elevation = if hall && y < horizon {
                3.65 - g.eye()
            } else {
                g.eye()
            };
            let dist = elevation * focal / (y - horizon).abs().max(1) as f32;
            let step = dist / focal;
            let scale = 32768.;
            let dx = (-g.dy * step * scale) as i32;
            let dy = (g.dx * step * scale) as i32;
            let mut fx = ((g.x + g.dx * dist) * scale) as i32 + (start - w / 2) * dx;
            let mut fy = ((g.y + g.dy * dist) * scale) as i32 + (start - w / 2) * dy;
            let light = (251. / (1. + 0.038 * dist)) as u32;
            for (out, col) in row.iter_mut().zip(&self.columns[start as usize..]) {
                *out = if y >= col.foot {
                    let idx = ((fy as usize) & 0xff00) | ((fx as usize >> 8) & 255);
                    let k = if y - col.foot < 5 {
                        light * 3 / 4
                    } else {
                        light
                    };
                    shade(self.tiles[floor + idx], k)
                } else if y < col.top {
                    if hall
                        && y < horizon
                        && fx >= 12 * 32768
                        && fx < 23 * 32768
                        && (32768..12 * 32768).contains(&fy)
                    {
                        let (u, v) = ((fx >> 8) & 127, (fy >> 8) & 127);
                        if u < 3 || v < 3 {
                            0xff343d42
                        } else if (52..76).contains(&u) && (20..108).contains(&v) {
                            0xffffeac2
                        } else {
                            shade(0xff879299, light)
                        }
                    } else {
                        self.sky[sy + col.sky]
                    }
                } else {
                    let (tile, v) = if y >= col.split {
                        (col.lower, (y - col.split) * 256 / (col.foot - col.split))
                    } else {
                        (col.wall, ((y - col.top) * col.dv) >> 8)
                    };
                    shade(
                        self.tiles[tile + ((v as usize & 255) << 8) + col.u],
                        col.light,
                    )
                };
                fx += dx;
                fy += dy;
            }
        }
    }

    pub fn mutant(
        &self,
        c: &mut Canvas,
        dst: Rect,
        depth: &[f32],
        d: f32,
        pose: usize,
        probe: Point,
    ) -> bool {
        let clip = dst.intersect(&c.clip());
        if clip.is_empty() {
            return false;
        }
        // Soft contact shadow, clipped against the same walls as the silhouette.
        let radius = (dst.w / 3).max(1);
        let height = (dst.h / 21).max(1);
        let cx = dst.x + dst.w / 2;
        let cy = dst.bottom() - height / 2;
        for y in (cy - height).max(c.clip().y)..(cy + height).min(c.clip().bottom()) {
            let Some((start, row)) = c.scanline_mut(y) else {
                continue;
            };
            let v = (y - cy) * 128 / height;
            for x in (cx - radius).max(clip.x)..(cx + radius).min(clip.right()) {
                let u = (x - cx) * 128 / radius;
                let dark = 128 - (u * u + v * v) / 128;
                if dark > 0 && depth[x as usize] > d {
                    let dst = &mut row[(x - start) as usize];
                    *dst = shade(*dst, (256 - dark) as u32);
                }
            }
        }
        let mut hit = false;
        let step = 65536 / dst.w;
        for y in clip.y..clip.bottom() {
            let sy = ((y - dst.y) * step >> 8) as usize;
            let base = (6 + pose) * 65536 + sy * 256;
            let Some((start, row)) = c.scanline_mut(y) else {
                continue;
            };
            for x in clip.x..clip.right() {
                if depth[x as usize] <= d {
                    continue;
                }
                let sx = ((x - dst.x) * step >> 8) as usize;
                let px = self.tiles[base + sx];
                if px != 0 {
                    row[(x - start) as usize] = px;
                    hit |= probe.x == x && probe.y == y;
                }
            }
        }
        hit
    }
}
