//! Indexed triangles in camera space (+Z forward), with a 90 degree vertical field
//! of view. Reuse the renderer across frames. UVs are normalized and clamp to edges.
use crate::{Color, Surface, View, math};
use alloc::{vec, vec::Vec};
#[derive(Clone, Copy, Default)]
/// One camera-space mesh vertex.
pub struct Vertex {
    /// XYZ, with positive Y pointing up.
    pub position: [f32; 3],
    /// Normalized texture coordinates, origin at top left.
    pub uv: [f32; 2],
}
impl Vertex {
    /// Rotate around Y, then X, in radians.
    pub fn rotated(mut self, yaw: f32, pitch: f32) -> Self {
        let (s, c) = math::sin_cos(yaw);
        let [x, y, z] = self.position;
        let (x, z) = (x * c + z * s, z * c - x * s);
        let (s, c) = math::sin_cos(pitch);
        self.position = [x, y * c - z * s, y * s + z * c];
        self
    }
}
/// Reusable CPU rasterizer with a reciprocal-depth buffer.
pub struct Renderer {
    image: Surface<'static>,
    depth: Vec<f32>,
}
impl Renderer {
    /// Allocate a render target with the same dimension limits as Surface.
    pub fn new(w: i32, h: i32) -> Self {
        let image = Surface::new(w, h);
        let depth = vec![0.; image.pixels().len()];
        Self { image, depth }
    }
    /// Clear color and depth for a new frame.
    pub fn begin(&mut self, background: Color) {
        self.image.pixels_mut().fill(background.0);
        self.depth.fill(0.)
    }
    /// Borrow the current image for compositing or presentation.
    pub fn view(&self) -> View<'_> {
        self.image.view()
    }
    /// Color attachment for a post-processing pass or device transfer.
    pub fn color_target(&self) -> &Surface<'static> {
        &self.image
    }

    /// Returns false for invalid indices, before drawing any triangles.
    pub fn draw(
        &mut self,
        vertices: &[Vertex],
        indices: &[[u16; 3]],
        color: Color,
        texture: Option<&View<'_>>,
    ) -> bool {
        if indices
            .iter()
            .flatten()
            .any(|&i| i as usize >= vertices.len())
        {
            return false;
        }
        for face in indices {
            let t = face.map(|i| vertices[i as usize]);
            if t.iter()
                .any(|v| v.position.iter().chain(&v.uv).any(|x| !x.is_finite()))
            {
                continue;
            }
            // Clip before dividing by Z. A triangle may become a quad.
            let mut poly = [Vertex::default(); 4];
            let mut n = 0;
            let mut prev = t[2];
            for v in t {
                let a = prev.position[2] - 0.05;
                let b = v.position[2] - 0.05;
                if (a >= 0.) != (b >= 0.) {
                    let f = a / (a - b);
                    let lerp = |x: f32, y: f32| x + (y - x) * f;
                    poly[n] = Vertex {
                        position: core::array::from_fn(|i| lerp(prev.position[i], v.position[i])),
                        uv: core::array::from_fn(|i| lerp(prev.uv[i], v.uv[i])),
                    };
                    n += 1;
                }
                if b >= 0. {
                    poly[n] = v;
                    n += 1
                }
                prev = v;
            }
            for i in 2..n {
                self.raster([poly[0], poly[i - 1], poly[i]], color, texture)
            }
        }
        true
    }
    fn raster(&mut self, t: [Vertex; 3], color: Color, texture: Option<&View<'_>>) {
        let w = self.image.width();
        let h = self.image.height();
        let stride = self.image.stride();
        let half = h as f32 * 0.5;
        let p = t.map(|v| {
            let [x, y, z] = v.position;
            let q = 1. / z;
            [
                x * q * half + w as f32 * 0.5,
                half - y * q * half,
                q,
                v.uv[0] * q,
                v.uv[1] * q,
            ]
        });
        let bounds = |k: usize, max: i32| {
            let [a, b, c] = p.map(|v| v[k]);
            (
                (a.min(b).min(c) as i32).max(0),
                (math::ceil(a.max(b).max(c)) as i32).min(max),
            )
        };
        let (left, right) = bounds(0, w);
        let (top, bottom) = bounds(1, h);
        if left >= right || top >= bottom {
            return;
        }
        let edge = |i: usize, j: usize, x: f32, y: f32| {
            (p[j][0] - p[i][0]) * (y - p[i][1]) - (p[j][1] - p[i][1]) * (x - p[i][0])
        };
        let area = edge(0, 1, p[2][0], p[2][1]);
        if !area.is_finite() || area.abs() < 1e-6 {
            return;
        }
        let dx = (p[1][1] - p[2][1]) / area;
        let dy = (p[2][1] - p[0][1]) / area;
        let flat_depth = p[0][2] == p[1][2] && p[1][2] == p[2][2];
        let pixels = self.image.pixels_mut();
        for y in top..bottom {
            let start = y as usize * stride + left as usize;
            let x = left as f32 + 0.5;
            let y = y as f32 + 0.5;
            let mut a = edge(1, 2, x, y) / area;
            let mut b = edge(2, 0, x, y) / area;
            // Each barycentric coordinate is affine across a scanline.
            // Reject empty spans before touching depth or color. Keep one
            // guard pixel on both ends and perform the usual coverage test.
            let width = (right - left) as usize;
            let (mut lo, mut hi) = (0, width);
            for (base, step) in [(a, dx), (b, dy), (1. - a - b, -dx - dy)] {
                let crossing = (-1e-6 - base) / step;
                if step > 0. {
                    lo = lo.max((crossing as usize).saturating_sub(1));
                } else if step < 0. {
                    hi = hi.min((crossing as usize).saturating_add(2));
                } else if base < -1e-6 {
                    hi = 0;
                }
            }
            if hi <= lo {
                continue;
            }
            a += dx * lo as f32;
            b += dy * lo as f32;
            for index in start + lo..start + hi {
                let c = 1. - a - b;
                if a >= -1e-6 && b >= -1e-6 && c >= -1e-6 {
                    let interpolate = |i: usize| a * p[0][i] + b * p[1][i] + c * p[2][i];
                    let q = if flat_depth { p[0][2] } else { interpolate(2) };
                    if q > self.depth[index] {
                        let pixel = texture
                            .and_then(|tex| {
                                let coord = |k, n: i32| {
                                    let uv = if flat_depth {
                                        a * t[0].uv[k - 3] + b * t[1].uv[k - 3] + c * t[2].uv[k - 3]
                                    } else {
                                        interpolate(k) / q
                                    };
                                    (uv.clamp(0., 1.) * (n - 1) as f32 + 0.5)
                                        as i32
                                };
                                tex.pixel(coord(3, tex.width()), coord(4, tex.height()))
                            })
                            .unwrap_or(color.0);
                        if pixel >> 24 != 0 {
                            pixels[index] = pixel;
                            self.depth[index] = q
                        }
                    }
                }
                a += dx;
                b += dy;
            }
        }
    }
}

/// First occupied cell crossed by a grid ray.
#[derive(Debug, PartialEq)]
pub struct GridHit {
    /// Parameter t on origin + t * direction (world distance for a unit direction).
    pub distance: f32,
    /// True when crossing a horizontal cell boundary.
    pub side_y: bool,
    /// Caller-defined tile value.
    pub material: u8,
    /// Fractional coordinate along the face.
    pub u: f32,
}

/// Walk a unit grid without sampling empty space. The starting cell is skipped.
/// Return None from the callback for empty cells. Open maps stop at max_steps.
#[inline]
pub fn cast_grid(
    origin: [f32; 2],
    direction: [f32; 2],
    max_steps: usize,
    mut tile: impl FnMut(i32, i32) -> Option<u8>,
) -> Option<GridHit> {
    let [ox, oy] = origin;
    let [rx, ry] = direction;
    if ![ox, oy, rx, ry].iter().all(|n| n.is_finite()) || (rx == 0. && ry == 0.) {
        return None;
    }
    let axis = |o: f32, r: f32| {
        let cell = math::floor(o);
        let delta = 1. / r.abs();
        let step = if r < 0. { -1 } else { 1 };
        let t = if r == 0. {
            f32::INFINITY
        } else if r < 0. {
            (o - cell) * delta
        } else {
            (1. - (o - cell)) * delta
        };
        (cell as i32, step, delta, t)
    };
    let (mut x, sx, ax, mut tx) = axis(ox, rx);
    let (mut y, sy, ay, mut ty) = axis(oy, ry);
    for _ in 0..max_steps {
        let side_y = ty < tx;
        let distance = if side_y {
            y = y.checked_add(sy)?;
            let t = ty;
            ty += ay;
            t
        } else {
            x = x.checked_add(sx)?;
            let t = tx;
            tx += ax;
            t
        };
        if !distance.is_finite() {
            return None;
        }
        if let Some(material) = tile(x, y) {
            let u = if side_y {
                ox + distance * rx
            } else {
                oy + distance * ry
            };
            return Some(GridHit {
                distance,
                side_y,
                material,
                u: u - math::floor(u),
            });
        }
    }
    None
}

/// A palette sprite compiled once into horizontal runs. Transparent pixels
/// cost no draws. Use a regular Canvas blit for detailed raster textures.
pub struct Sprite {
    width: i32,
    height: i32,
    runs: Vec<(i32, i32, i32, Color)>,
}

impl Sprite {
    /// Rows must be rectangular. Map each palette index to premultiplied ARGB.
    pub fn new(rows: &[&[u8]], palette: impl Fn(u8) -> Color) -> Option<Self> {
        let width = i32::try_from(rows.first()?.len()).ok()?;
        let height = i32::try_from(rows.len()).ok()?;
        if width == 0 {
            return None;
        }
        let mut runs = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            if row.len() != width as usize {
                return None;
            }
            let mut x = 0;
            while x < row.len() {
                let start = x;
                let color = palette(row[x]);
                x += 1;
                while x < row.len() && row[x] == row[start] {
                    x += 1;
                }
                if color.0 >> 24 != 0 {
                    runs.push((start as i32, x as i32, y as i32, color));
                }
            }
        }
        Some(Self {
            width,
            height,
            runs,
        })
    }

    /// Scale and composite a 2D sprite without temporary allocations.
    pub fn draw(&self, canvas: &mut crate::Canvas, dst: crate::Rect) {
        self.paint(canvas, dst, |_| true, None);
    }

    /// Clip against a shooter wall-depth buffer, indexed by local screen x.
    /// Returns true if a visible sprite pixel covers the optional probe point.
    pub fn billboard(
        &self,
        canvas: &mut crate::Canvas,
        dst: crate::Rect,
        depth: &[f32],
        distance: f32,
        probe: Option<crate::Point>,
    ) -> bool {
        self.paint(
            canvas,
            dst,
            |x| depth.get(x as usize).is_some_and(|&z| z > distance),
            probe,
        )
    }

    fn paint(
        &self,
        canvas: &mut crate::Canvas,
        dst: crate::Rect,
        visible: impl Fn(i32) -> bool,
        probe: Option<crate::Point>,
    ) -> bool {
        let clip = canvas.clip().intersect(&dst);
        if clip.is_empty() {
            return false;
        }
        let scale = |p: i32, len: i32, n: i32| (p as i64 * len as i64 / n as i64) as i32;
        let mut hit = false;
        // Share the same visible column intervals across every source row.
        let mut x = clip.x;
        while x < clip.right() {
            if !visible(x) {
                x += 1;
                continue;
            }
            let start = x;
            while x < clip.right() && visible(x) {
                x += 1;
            }
            for &(a, b, y, color) in &self.runs {
                let left = start.max(dst.x.saturating_add(scale(a, dst.w, self.width)));
                let right = x.min(dst.x.saturating_add(scale(b, dst.w, self.width)));
                if left >= right {
                    continue;
                }
                let top = dst
                    .y
                    .saturating_add(scale(y, dst.h, self.height))
                    .max(clip.y);
                let bottom = dst
                    .y
                    .saturating_add(scale(y + 1, dst.h, self.height))
                    .min(clip.bottom());
                if bottom <= top {
                    continue;
                }
                let rect = crate::Rect::from_ltrb(left, top, right, bottom);
                canvas.fill_rect(rect, color);
                hit |= probe.is_some_and(|p| rect.contains(p));
            }
        }
        hit
    }
}

/// Reusable lower-resolution world buffer. Draw UI on the destination afterwards.
#[derive(Default)]
pub struct WorldBuffer(Option<Surface<'static>>);
impl WorldBuffer {
    /// Render at a percentage of each dimension, with a direct path at native size.
    pub fn draw(
        &mut self,
        dst: &mut crate::Canvas,
        percent: u8,
        paint: impl FnOnce(&mut crate::Canvas),
    ) {
        let bounds = dst.bounds();
        if percent >= 100 {
            self.0 = None;
            return paint(dst);
        }
        let size = |n: i32| (n * i32::from(percent) / 100).max(1);
        let (w, h) = (size(bounds.w), size(bounds.h));
        if self
            .0
            .as_ref()
            .is_none_or(|s| (s.width(), s.height()) != (w, h))
        {
            self.0 = Some(Surface::new(w, h));
        }
        let image = self.0.as_mut().unwrap();
        paint(&mut image.canvas());
        dst.blit_scaled(
            &image.view(),
            image.bounds(),
            bounds,
            crate::Filter::Nearest,
        );
    }
}

/// Ground-plane camera for grid worlds. Forward must be a unit vector.
pub struct GridCamera {
    /// World position.
    pub origin: [f32; 2],
    /// Facing direction.
    pub forward: [f32; 2],
}
impl GridCamera {
    /// Returns depth and signed horizontal displacement in camera space.
    pub fn project(&self, point: [f32; 2]) -> (f32, f32) {
        let [dx, dy] = self.forward;
        let x = point[0] - self.origin[0];
        let y = point[1] - self.origin[1];
        (x * dx + y * dy, y * dx - x * dy)
    }
}
