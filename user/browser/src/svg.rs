//! Static SVG subset. No scripting, external references, fonts or nested documents.
use crate::{css::color, image::Image};
use alloc::{vec, vec::Vec};
use yarixos_gfx::{Canvas, Color, Path, Rasterizer, Transform};
use yarixos_html::tokenizer::{Sink, Tag, Tokenizer};

fn value(s: &str) -> Option<f32> {
    let n = s.trim().trim_end_matches("px").parse::<f32>().ok()?;
    (n.abs() <= 65536.).then_some(n)
}
fn attr(t: &Tag, key: &str) -> Option<f32> {
    value(t.value(key)?)
}
fn ws(s: &str) -> &str {
    s.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace())
}
fn number(s: &mut &str) -> Option<f32> {
    let input = ws(s);
    let b = input.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1
    }
    if b.get(i) == Some(&b'.') {
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1
        }
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1
        }
    }
    let v = value(input.get(..i)?)?;
    *s = &input[i..];
    Some(v)
}
fn path(mut s: &str, mut cmd: u8, budget: &mut usize) -> Option<Path> {
    let mut p = Path::new();
    let (mut x, mut y, mut x0, mut y0) = (0., 0., 0., 0.);
    while !ws(s).is_empty() {
        *budget = budget.checked_sub(1)?;
        s = ws(s);
        if s.as_bytes()[0].is_ascii_alphabetic() {
            cmd = s.as_bytes()[0];
            s = &s[1..];
        }
        let (a, b) = if cmd.is_ascii_lowercase() {
            (x, y)
        } else {
            (0., 0.)
        };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                x = number(&mut s)? + a;
                y = number(&mut s)? + b;
                x0 = x;
                y0 = y;
                p.move_to(x, y);
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'H' => {
                x = number(&mut s)? + a;
                p.line_to(x, y);
            }
            b'V' => {
                y = number(&mut s)? + b;
                p.line_to(x, y);
            }
            b'L' => {
                x = number(&mut s)? + a;
                y = number(&mut s)? + b;
                p.line_to(x, y);
            }
            b'Q' => {
                let u = number(&mut s)? + a;
                let v = number(&mut s)? + b;
                x = number(&mut s)? + a;
                y = number(&mut s)? + b;
                p.quad_to(u, v, x, y);
            }
            b'C' => {
                let u = number(&mut s)? + a;
                let v = number(&mut s)? + b;
                let r = number(&mut s)? + a;
                let k = number(&mut s)? + b;
                x = number(&mut s)? + a;
                y = number(&mut s)? + b;
                p.cubic_to(u, v, r, k, x, y);
            }
            b'Z' => {
                p.close();
                x = x0;
                y = y0;
                cmd = 0;
            }
            _ => return None,
        }
    }
    Some(p)
}
#[derive(Clone, Copy)]
struct Paint {
    fill: Option<Color>,
    stroke: Option<Color>,
    width: f32,
}
impl Paint {
    fn apply(mut self, t: &Tag) -> Self {
        let mut set = |k: &str, v: &str| match k {
            "fill" => self.fill = color(v),
            "stroke" => self.stroke = color(v),
            "stroke-width" => self.width = value(v).unwrap_or(1.).clamp(0., 64.),
            _ => {}
        };
        for a in &t.attrs {
            set(&a.name, &a.value)
        }
        for decl in t.value("style").unwrap_or("").split(';') {
            if let Some((k, v)) = decl.split_once(':') {
                set(k.trim(), v.trim())
            }
        }
        self
    }
}
pub struct Svg {
    img: Image,
    xf: Transform,
    scale: f32,
    paint: Vec<Paint>,
    budget: usize,
    shapes: usize,
    ignore: usize,
}
impl Svg {
    pub fn new(t: &Tag, left: usize) -> Option<Self> {
        let mut v = t.value("viewbox").unwrap_or("");
        let (x, y, vw, vh) = if v.is_empty() {
            (
                0.,
                0.,
                attr(t, "width").unwrap_or(300.),
                attr(t, "height").unwrap_or(150.),
            )
        } else {
            (
                number(&mut v)?,
                number(&mut v)?,
                number(&mut v)?,
                number(&mut v)?,
            )
        };
        if vw <= 0. || vh <= 0. {
            return None;
        }
        let w = attr(t, "width").unwrap_or(vw) as i32;
        let h = attr(t, "height").unwrap_or(vh) as i32;
        if w < 1 || h < 1 || w > 2048 || h > 2048 || (w * h) as usize > left.min(1_048_576) {
            return None;
        }
        let scale = (w as f32 / vw).min(h as f32 / vh);
        let xf = Transform::translate(-x, -y)
            .then(&Transform::scale(scale, scale))
            .then(&Transform::translate(
                (w as f32 - vw * scale) / 2.,
                (h as f32 - vh * scale) / 2.,
            ));
        let paint = Paint {
            fill: Some(Color::hex(0)),
            stroke: None,
            width: 1.,
        }
        .apply(t);
        Some(Self {
            img: Image {
                w,
                h,
                pixels: vec![0; (w * h) as usize],
            },
            xf,
            scale,
            paint: vec![paint],
            budget: 2048,
            shapes: 0,
            ignore: 0,
        })
    }
    pub fn finish(self) -> Option<Image> {
        (self.shapes > 0).then_some(self.img)
    }
    pub fn push(&mut self, t: &Tag) {
        let n = t.name.as_str();
        if matches!(
            n,
            "defs" | "mask" | "clippath" | "symbol" | "pattern" | "foreignobject"
        ) {
            if t.end {
                self.ignore = self.ignore.saturating_sub(1)
            } else if !t.self_closing {
                self.ignore += 1
            }
            return;
        }
        if self.ignore > 0 || self.shapes >= 256 || self.budget == 0 {
            return;
        }
        if t.end {
            if n == "g" && self.paint.len() > 1 {
                self.paint.pop();
            }
            return;
        }
        let paint = self.paint.last().unwrap().apply(t);
        if n == "g" {
            if !t.self_closing && self.paint.len() < 32 {
                self.paint.push(paint)
            }
            return;
        }
        let a = |k| attr(t, k).unwrap_or(0.);
        let mut p = Path::new();
        match n {
            "rect" => {
                p.rounded_rect(
                    a("x"),
                    a("y"),
                    a("width"),
                    a("height"),
                    a("rx").max(a("ry")),
                );
            }
            "circle" => {
                p.circle(a("cx"), a("cy"), a("r"));
            }
            "ellipse" => {
                p.ellipse(a("cx"), a("cy"), a("rx"), a("ry"));
            }
            "line" => {
                p.move_to(a("x1"), a("y1")).line_to(a("x2"), a("y2"));
            }
            "path" | "polygon" | "polyline" => {
                let poly = n != "path";
                let Some(q) = t
                    .value(if poly { "points" } else { "d" })
                    .and_then(|s| path(s, if poly { b'M' } else { 0 }, &mut self.budget))
                else {
                    return;
                };
                p = q;
                if n == "polygon" {
                    p.close();
                }
            }
            _ => return,
        }
        let Some((min, max)) = p.bounds() else { return };
        for pt in [min, max] {
            let q = self.xf.apply(pt);
            if !(q.x.abs() <= 4096. && q.y.abs() <= 4096.) {
                return;
            }
        }
        let mut c = Canvas::new(
            &mut self.img.pixels,
            self.img.w,
            self.img.h,
            self.img.w as usize,
        )
        .unwrap();
        let mut raster = Rasterizer::new();
        if let Some(color) = paint.fill
            && n != "line"
        {
            raster.fill_path(&mut c, &p, &self.xf, color);
        }
        if let Some(color) = paint.stroke {
            raster.stroke_path(
                &mut c,
                &p,
                &self.xf,
                (paint.width * self.scale).min(128.),
                color,
            );
        }
        self.shapes += 1;
    }
}
pub fn decode(bytes: &[u8], left: usize) -> Option<Image> {
    struct Reader(Option<Svg>, usize, bool);
    impl Sink for Reader {
        fn text(&mut self, _: &str) {}
        fn tag(&mut self, t: &Tag) {
            if self.2 {
                return;
            }
            if t.name == "svg" {
                if t.end {
                    self.2 = true
                } else if self.0.is_none() {
                    self.0 = Svg::new(t, self.1)
                }
            } else if let Some(svg) = &mut self.0 {
                svg.push(t)
            }
        }
    }
    let mut r = Reader(None, left, false);
    let mut tok = Tokenizer::new();
    tok.feed(core::str::from_utf8(bytes).ok()?, &mut r);
    tok.finish(&mut r);
    r.0?.finish()
}
