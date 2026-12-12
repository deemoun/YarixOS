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
        let pixels = self.image.pixels_mut();
        for y in top..bottom {
            let start = y as usize * stride + left as usize;
            let x = left as f32 + 0.5;
            let y = y as f32 + 0.5;
            let mut a = edge(1, 2, x, y) / area;
            let mut b = edge(2, 0, x, y) / area;
            for index in start..start + (right - left) as usize {
                let c = 1. - a - b;
                if a >= -1e-6 && b >= -1e-6 && c >= -1e-6 {
                    let interpolate = |i: usize| a * p[0][i] + b * p[1][i] + c * p[2][i];
                    let q = interpolate(2);
                    if q > self.depth[index] {
                        let pixel = texture
                            .and_then(|tex| {
                                let coord = |k, n: i32| {
                                    ((interpolate(k) / q).clamp(0., 1.) * (n - 1) as f32 + 0.5)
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
