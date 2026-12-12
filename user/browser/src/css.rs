pub mod grid;
mod sizing;
mod values;
use alloc::{string::String, vec::Vec};
pub use sizing::{Size, Slot, Tracks, distribute};
use yarixos_gfx::Color;
use yarixos_html::tokenizer::Tag;

#[derive(Default, Clone, Copy)]
pub struct Style {
    pub mono: Option<bool>,
    pub max_ch: Option<u16>,
    pub shrink_wrap: Option<bool>,
    pub uppercase: Option<bool>,
    pub bold: Option<bool>,
    pub ratio: Option<i32>,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub size: Option<i32>,
    pub align: Option<i32>,
    pub hidden: bool,
    pub underline: Option<bool>,
    pub line_height: Option<i32>,
    pub frame: BoxStyle,
    pub max_width: Option<Size>,
    pub width: Option<Size>,
}
pub fn color(v: &str) -> Option<Color> {
    if let Some(args) = v.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        let (rgb, a) = args.rsplit_once(',')?;
        let a = a.trim().parse::<f32>().ok()?;
        let mut p = rgb.split(',').map(|n| n.trim().parse::<u8>().ok());
        let c = Color::rgba(
            p.next()??,
            p.next()??,
            p.next()??,
            (255. * a.clamp(0., 1.) + 0.5) as u8,
        );
        return (a.is_finite() && p.next().is_none()).then_some(c);
    }
    if let Some(args) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let mut parts = args.split(',').map(|s| s.trim().parse::<u8>().ok());
        let rgb = Color::rgb(parts.next()??, parts.next()??, parts.next()??);
        return parts.next().is_none().then_some(rgb);
    }
    let n = match v {
        "transparent" => return Some(Color::TRANSPARENT),
        "currentColor" | "currentcolor" => 0,
        "black" => 0,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 255,
        "gray" | "grey" => 0x808080,
        "orange" => 0xffa500,
        "purple" => 0x800080,
        "yellow" => 0xffff00,
        _ => {
            let h = v.strip_prefix('#')?;
            if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let n = u32::from_str_radix(h, 16).ok()?;
            match h.len() {
                8 => {
                    return Some(Color::rgba(
                        (n >> 24) as u8,
                        (n >> 16) as u8,
                        (n >> 8) as u8,
                        n as u8,
                    ));
                }
                6 => n,
                4 => {
                    return Some(Color::rgba(
                        (n >> 12) as u8 * 17,
                        ((n >> 8) & 15) as u8 * 17,
                        ((n >> 4) & 15) as u8 * 17,
                        (n & 15) as u8 * 17,
                    ));
                }
                3 => ((n & 0xf00) << 8 | (n & 0xf0) << 4 | n & 15) * 17,
                _ => return None,
            }
        }
    };
    Some(Color::hex(n))
}
impl Style {
    pub fn merge(&mut self, s: Self) {
        self.mono = s.mono.or(self.mono);
        self.shrink_wrap = s.shrink_wrap.or(self.shrink_wrap);
        if s.max_ch.is_some() || s.max_width.is_some() {
            self.max_ch = s.max_ch;
            self.max_width = s.max_width;
        }
        self.uppercase = s.uppercase.or(self.uppercase);
        self.bold = s.bold.or(self.bold);
        if s.ratio.is_some() || s.line_height.is_some() {
            self.ratio = s.ratio;
            self.line_height = s.line_height;
        }
        self.fg = s.fg.or(self.fg);
        self.bg = s.bg.or(self.bg);
        self.size = s.size.or(self.size);
        self.align = s.align.or(self.align);
        self.hidden |= s.hidden;
        self.width = s.width.or(self.width);
        self.underline = s.underline.or(self.underline);

        self.frame.merge(s.frame);
    }
    fn parse(s: &str, templates: &mut Vec<Tracks>, vars: &[(String, String)], width: i32) -> Self {
        let mut clip = false;
        let mut gradient = None;
        let mut out = Self::default();
        for d in s.split(';') {
            let Some((key, val)) = d.split_once(':') else {
                continue;
            };
            let val = val.trim().trim_end_matches("!important").trim();
            if val.len() > 4096 {
                continue;
            }
            let expanded;
            let val = if val.contains("var(") || val.contains("clamp(") {
                expanded = values::resolve(val, vars, width);
                expanded.as_str()
            } else {
                val
            };
            let px = val.strip_suffix("px").and_then(|v| v.parse::<i32>().ok());
            match key.trim() {
                "color" => out.fg = color(val),
                "background" | "background-color" => {
                    out.bg = values::background(val, false).or(out.bg);
                    if val.contains("gradient(") {
                        gradient = values::background(val, true)
                    }
                }
                "background-clip" | "-webkit-background-clip" => clip = val == "text",
                "clip"
                    if val.starts_with("rect(")
                        && val[5..].bytes().all(|b| b"0 ,)".contains(&b)) =>
                {
                    out.hidden = true
                }
                "text-transform" => out.uppercase = Some(val == "uppercase"),
                "font-weight" => {
                    out.bold = Some(val == "bold" || val.parse::<u16>().is_ok_and(|n| n >= 600))
                }
                "font-size" => {
                    out.size = px
                        .or_else(|| {
                            val.strip_suffix("rem")?
                                .parse::<f32>()
                                .ok()
                                .map(|n| (n * 16.0 + 0.5) as i32)
                        })
                        .map(|n| n.clamp(10, 112))
                }
                "line-height" => {
                    out.line_height = px.map(|n| n.clamp(10, 200));
                    out.ratio = val
                        .parse::<f32>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .map(|n| (n.clamp(0.75, 4.) * 100. + 0.5) as i32)
                }
                "font-family" => out.mono = Some(val.contains("monospace")),
                "max-width" => {
                    out.max_width = Size::parse(val);
                    out.max_ch = val
                        .strip_suffix("ch")
                        .and_then(|v| v.parse::<u16>().ok())
                        .map(|n| n.min(512))
                }
                "text-decoration" => {
                    out.underline = match val {
                        "none" => Some(false),
                        "underline" => Some(true),
                        _ => None,
                    }
                }
                "width" => {
                    out.width = Size::parse(val).or_else(|| {
                        let (a, b) = val
                            .strip_prefix("min(")?
                            .strip_suffix(')')?
                            .split_once(',')?;
                        Some(Size::Px(
                            values::pixels(a, width)?.min(values::pixels(b, width)?),
                        ))
                    })
                }
                "display" if val != "none" => {
                    out.shrink_wrap = Some(val.starts_with("inline-"));
                    out.frame.set("display", val, templates)
                }
                "display" if val == "none" => out.hidden = true,
                "text-align" => {
                    out.align = match val {
                        "left" => Some(0),
                        "center" => Some(1),
                        "right" => Some(2),
                        _ => None,
                    }
                }
                key => out.frame.set(key, val, templates),
            }
        }
        if clip {
            out.bg = None;
            out.fg = gradient;
            out.shrink_wrap = None;
            out.frame = BoxStyle::default()
        }
        out
    }
}
#[derive(Default)]
pub struct Sheet {
    width: i32,
    vars: Vec<(String, String)>,
    pub border_box: bool,
    pub templates: Vec<Tracks>,
    rules: Vec<(String, Style)>,
}
impl Sheet {
    pub fn new(width: i32) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }
    pub fn add(&mut self, s: &str) {
        let mut clean = String::new();
        let mut rest = s;
        while let Some((before, after)) = rest.split_once("/*") {
            clean.push_str(before);
            rest = after.split_once("*/").map_or("", |(_, r)| r);
        }
        clean.push_str(rest);
        self.collect(&clean, 0);
        self.rules.sort_by_key(|(n, _)| {
            (
                n.matches('#').count(),
                n.matches('.').count(),
                n.split_ascii_whitespace()
                    .filter(|p| p.as_bytes()[0].is_ascii_alphabetic())
                    .count(),
            )
        });
    }
    fn collect(&mut self, mut s: &str, depth: u8) {
        while let Some((head, rest)) = s.split_once('{') {
            if self.rules.len() >= 512 {
                return;
            }
            let names = head.rsplit(';').next().unwrap_or("").trim();
            let mut level = 1;
            let Some(end) = rest.bytes().position(|b| {
                match b {
                    b'{' => level += 1,
                    b'}' => level -= 1,
                    _ => {}
                }
                level == 0
            }) else {
                return;
            };
            let body = &rest[..end];
            s = &rest[end + 1..];
            if let Some(query) = names.strip_prefix("@media") {
                if depth < 4 && values::media(query, self.width) {
                    self.collect(body, depth + 1)
                }
                continue;
            }
            if names.starts_with('@') || body.contains('{') {
                continue;
            }
            if names == ":root" || names == "html" {
                for d in body.split(';') {
                    if let Some((k, v)) = d.split_once(':')
                        && k.trim().starts_with("--")
                        && k.len() < 96
                        && v.len() < 512
                        && self.vars.len() < 128
                    {
                        self.vars
                            .push((k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()))
                    }
                }
            }
            let style = Style::parse(
                &body.to_ascii_lowercase(),
                &mut self.templates,
                &self.vars,
                self.width,
            );
            for name in names.split(',').map(str::trim) {
                if name == "*" {
                    self.border_box = style.frame.border_box.unwrap_or(self.border_box)
                }
                if self.rules.len() < 512
                    && !name.is_empty()
                    && name.len() <= 96
                    && name.bytes().all(|c| {
                        c.is_ascii_alphanumeric()
                            || c.is_ascii_whitespace()
                            || b".#_->".contains(&c)
                    })
                {
                    self.rules.push((name.replace('>', " > "), style))
                }
            }
        }
    }
    pub fn get(&mut self, t: &Tag) -> Style {
        self.get_in(t, &[])
    }
    pub fn get_in(&mut self, t: &Tag, parents: &[(String, String)]) -> Style {
        let mut s = Style::default();
        'rule: for (name, style) in &self.rules {
            let mut parts = name.split_ascii_whitespace().rev();
            let Some(last) = parts.next() else { continue };
            if !matches_part(last, &t.name, t.value("class").unwrap_or(""), t.value("id")) {
                continue;
            }
            let mut ancestors = parents.iter().rev();
            let mut direct = false;
            for part in parts {
                if part == ">" {
                    direct = true;
                    continue;
                }
                loop {
                    let Some((tag, classes)) = ancestors.next() else {
                        continue 'rule;
                    };
                    if matches_part(part, tag, classes, None) {
                        break;
                    }
                    if direct {
                        continue 'rule;
                    }
                }
                direct = false;
            }
            s.merge(*style)
        }
        if let Some(raw) = t.value("style") {
            s.merge(Style::parse(
                &raw.to_ascii_lowercase(),
                &mut self.templates,
                &self.vars,
                self.width,
            ))
        }
        s.hidden |= t.attr("hidden").is_some();
        s
    }
}
fn matches_part(mut part: &str, tag: &str, classes: &str, id: Option<&str>) -> bool {
    let split = part.find(['.', '#']).unwrap_or(part.len());
    if split > 0 && &part[..split] != tag {
        return false;
    }
    part = &part[split..];
    while !part.is_empty() {
        let rest = &part[1..];
        let (key, next) = rest.split_at(rest.find(['.', '#']).unwrap_or(rest.len()));
        if part.starts_with('#') {
            if id != Some(key) {
                return false;
            }
        } else if !classes.split_ascii_whitespace().any(|c| c == key) {
            return false;
        }
        part = next;
    }
    true
}
// Box properties stay separate from inherited text formatting. Edges use CSS
// order (top, right, bottom, left); None preserves lower-specificity rules.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxStyle {
    pub margin: [Option<Size>; 4],
    pub padding: [Option<Size>; 4],
    pub border: Option<i16>,
    pub border_color: Option<Color>,
    pub solid: Option<bool>,
    pub radius: Option<i16>,
    pub flex: Option<bool>,
    pub column: Option<bool>,
    pub wrap: Option<bool>,
    pub gap: Option<i16>,
    pub grow: Option<i16>,
    pub justify: Option<Justify>,
    pub items: Option<Align>,
    pub height: Option<Size>,
    pub grid: Option<bool>,
    pub columns: Option<u16>,
    pub rows: Option<u16>,
    pub x: grid::Axis,
    pub y: grid::Axis,
    pub order: Option<i16>,
    pub justify_items: Option<Align>,
    pub justify_self: Option<Align>,
    pub auto_row: Option<Size>,
    pub column_gap: Option<i16>,
    pub reverse: Option<bool>,
    pub basis: Option<Size>,
    pub shrink: Option<i16>,
    pub self_align: Option<Align>,
    pub border_box: Option<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    Between,
    Around,
    Evenly,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}
fn length(v: &str) -> Option<i16> {
    if v == "0" {
        return Some(0);
    }
    let n = if let Some(rem) = v.strip_suffix("rem") {
        rem.parse::<f32>().ok()? * 16.
    } else {
        v.strip_suffix("px")?.parse::<f32>().ok()?
    };
    (n.is_finite() && n >= 0.).then_some((n + 0.5).min(4096.) as i16)
}
fn edges(v: &str, auto: bool) -> Option<[Option<Size>; 4]> {
    let mut a = [None; 4];
    let mut n = 0;
    for word in v.split_ascii_whitespace() {
        *a.get_mut(n)? = Some(match Size::parse(word)? {
            Size::Auto if !auto => return None,
            size => size,
        });
        n += 1;
    }
    let [t, r, b, l] = a;
    match n {
        1 => Some([t; 4]),
        2 => Some([t, r, t, r]),
        3 => Some([t, r, b, r]),
        4 => Some([t, r, b, l]),
        _ => None,
    }
}
impl BoxStyle {
    fn merge(&mut self, s: Self) {
        for i in 0..4 {
            self.margin[i] = s.margin[i].or(self.margin[i]);
            self.padding[i] = s.padding[i].or(self.padding[i]);
        }
        self.border = s.border.or(self.border);
        self.border_color = s.border_color.or(self.border_color);
        self.solid = s.solid.or(self.solid);
        self.radius = s.radius.or(self.radius);
        self.flex = s.flex.or(self.flex);
        self.column = s.column.or(self.column);
        self.wrap = s.wrap.or(self.wrap);
        self.gap = s.gap.or(self.gap);
        self.grow = s.grow.or(self.grow);
        self.justify = s.justify.or(self.justify);
        self.items = s.items.or(self.items);
        self.height = s.height.or(self.height);
        self.grid = s.grid.or(self.grid);
        self.columns = s.columns.or(self.columns);
        self.rows = s.rows.or(self.rows);
        self.x.merge(s.x);
        self.y.merge(s.y);
        self.order = s.order.or(self.order);
        self.justify_items = s.justify_items.or(self.justify_items);
        self.justify_self = s.justify_self.or(self.justify_self);
        self.auto_row = s.auto_row.or(self.auto_row);
        self.column_gap = s.column_gap.or(self.column_gap);
        self.reverse = s.reverse.or(self.reverse);
        self.basis = s.basis.or(self.basis);
        self.shrink = s.shrink.or(self.shrink);
        self.self_align = s.self_align.or(self.self_align);
        self.border_box = s.border_box.or(self.border_box);
    }
    fn set(&mut self, k: &str, v: &str, templates: &mut Vec<Tracks>) {
        match k {
            "padding" | "margin" => {
                if let Some(a) = edges(v, k == "margin") {
                    if k == "margin" {
                        self.margin = a
                    } else {
                        self.padding = a
                    }
                }
            }
            "border-radius" => self.radius = length(v),
            "border-width" => self.border = length(v),
            "border-color" => self.border_color = color(v),
            "border-style" => self.solid = Some(v == "solid"),
            "border" => {
                let mut words = v.split_ascii_whitespace();
                self.border = words.next().and_then(length);
                self.solid = Some(v.split_ascii_whitespace().any(|s| s == "solid"));
                self.border_color = v.split_once("solid").and_then(|(_, s)| color(s.trim()));
            }
            "height" => self.height = Size::parse(v),
            "box-sizing" => self.border_box = Some(v == "border-box"),
            "display" => {
                self.flex = Some(matches!(v, "flex" | "inline-flex"));
                self.grid = Some(matches!(v, "grid" | "inline-grid"));
            }
            "grid-template-columns" | "grid-template-rows" => {
                if templates.len() < 512
                    && let Some(tracks) = Tracks::parse(v)
                {
                    let id = templates
                        .iter()
                        .position(|a| *a == tracks)
                        .unwrap_or_else(|| {
                            templates.push(tracks);
                            templates.len() - 1
                        }) as u16;
                    if k == "grid-template-columns" {
                        self.columns = Some(id)
                    } else {
                        self.rows = Some(id)
                    }
                }
            }
            "grid-auto-rows" => self.auto_row = Size::parse(v),
            "grid-column" | "grid-column-start" | "grid-column-end" => self.x.set(k, v),
            "grid-row" | "grid-row-start" | "grid-row-end" => self.y.set(k, v),
            "order" => self.order = v.parse().ok(),
            "place-items" | "place-self" => {
                let mut words = v.split_ascii_whitespace();
                let cross = words.next().and_then(alignment);
                let main = words.next().and_then(alignment).or(cross);
                if k == "place-items" {
                    self.items = cross;
                    self.justify_items = main
                } else {
                    self.self_align = cross;
                    self.justify_self = main
                }
            }
            "justify-items" => self.justify_items = alignment(v),
            "justify-self" => self.justify_self = alignment(v),
            "flex-direction" => {
                self.column = Some(v.starts_with("column"));
                self.reverse = Some(v.ends_with("-reverse"));
            }
            "flex-wrap" => self.wrap = Some(v == "wrap"),
            "flex-basis" => self.basis = Size::parse(v),
            "flex-grow" => self.grow = factor(v),
            "flex-shrink" => self.shrink = factor(v),
            "flex" => {
                let mut words = v.split_ascii_whitespace();
                let first = words.next().unwrap_or("");
                self.grow = Some(if matches!(first, "none" | "initial") {
                    0
                } else {
                    factor(first).unwrap_or(1)
                });
                self.shrink = Some(if first == "none" { 0 } else { 1 });
                self.basis = Some(if matches!(first, "none" | "auto" | "initial") {
                    Size::Auto
                } else {
                    Size::parse(first).unwrap_or(Size::Px(0))
                });
                if let Some(second) = words.next() {
                    if let Some(n) = factor(second) {
                        self.shrink = Some(n);
                        if let Some(b) = words.next().and_then(Size::parse) {
                            self.basis = Some(b)
                        }
                    } else if let Some(b) = Size::parse(second) {
                        self.basis = Some(b)
                    }
                }
            }
            "gap" | "grid-gap" => {
                let mut parts = v.split_ascii_whitespace();
                self.gap = parts.next().and_then(length);
                self.column_gap = parts.next().and_then(length).or(self.gap);
            }
            "row-gap" | "grid-row-gap" => self.gap = length(v),
            "column-gap" | "grid-column-gap" => self.column_gap = length(v),
            "justify-content" => {
                self.justify = Some(match v {
                    "center" => Justify::Center,
                    "end" | "flex-end" => Justify::End,
                    "space-between" => Justify::Between,
                    "space-around" => Justify::Around,
                    "space-evenly" => Justify::Evenly,
                    _ => Justify::Start,
                })
            }
            "align-items" | "align-self" => {
                let align = alignment(v);
                if k == "align-self" {
                    self.self_align = align
                } else {
                    self.items = align
                }
            }
            _ => {
                if let Some((key, edge)) = k.split_once('-')
                    && let Some(i) = ["top", "right", "bottom", "left"]
                        .iter()
                        .position(|e| *e == edge)
                {
                    match key {
                        "padding" => self.padding[i] = Size::parse(v).filter(|s| *s != Size::Auto),
                        "margin" => self.margin[i] = Size::parse(v),
                        _ => {}
                    }
                }
            }
        }
    }
}

impl Justify {
    /// Extra leading space and extra space between adjacent items.
    pub fn spacing(self, free: i32, count: i32) -> (i32, i32) {
        if count < 1 {
            return (0, 0);
        }
        match self {
            Self::Center => (free / 2, 0),
            Self::End => (free, 0),
            Self::Between if count > 1 => (0, free / (count - 1)),
            Self::Around => (free / (2 * count), free / count),
            Self::Evenly => (free / (count + 1), free / (count + 1)),
            _ => (0, 0),
        }
    }
}
impl Style {
    pub fn draw_box(
        &self,
        canvas: &mut yarixos_gfx::Canvas<'_>,
        r: yarixos_gfx::Rect,
        radius: f32,
        stroke: i32,
        text: Color,
    ) {
        let radius = radius.min(r.w.min(r.h) as f32 * 0.5);
        if let Some(bg) = self.bg {
            canvas.fill_rounded_rect(r, radius, bg);
        }
        if stroke > 0 {
            canvas.stroke_rounded_rect(
                r,
                radius,
                stroke as f32,
                self.frame.border_color.or(self.fg).unwrap_or(text),
            );
        }
    }
}

fn factor(v: &str) -> Option<i16> {
    v.parse::<i16>().ok().map(|n| n.clamp(0, 100))
}

fn alignment(v: &str) -> Option<Align> {
    match v {
        "center" => Some(Align::Center),
        "end" | "flex-end" => Some(Align::End),
        "start" | "flex-start" => Some(Align::Start),
        "stretch" => Some(Align::Stretch),
        _ => None,
    }
}
