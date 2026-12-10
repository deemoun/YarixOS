use alloc::sync::Arc;
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use browser::{
    css::{Align, BoxStyle, Justify, Sheet, Size, Slot, Style, Tracks, distribute},
    image::{self, Image},
};
use vibe_gfx::{Color, Filter};
use vibe_gfx::{Point, Rect, TextStyle, draw_text, measure};
use vibe_html::{
    encoding,
    tokenizer::{Sink, Tag, Tokenizer},
    url::{self, Url},
};
use vibe_rt::fs::path;
use vibe_rt::time::{Duration, Instant};
use yarix_sdk::ui::{CanvasDraw, Theme, textlayout};

#[derive(Clone, Copy)]
enum Child {
    Text(usize),
    Group(usize),
}
#[derive(Clone, Default)]
struct Group {
    style: Style,
    children: Vec<Child>,
    anchor: Option<usize>,
}
#[derive(Clone)]
struct Decoration {
    group: usize,
    rect: Rect,
    link: Option<usize>,
}
#[derive(Clone)]
struct Block {
    // Grid and flex settings belong to containers. Keep only the fields
    // needed by each text or image block after parsing.
    mono: bool,
    bold: bool,
    fg: Option<Color>,
    underline: bool,
    align: i32,
    line_height: Option<i32>,
    width: Option<Size>,
    max_width: Option<Size>,
    image: Option<usize>,
    start: usize,
    end: usize,
    size: i32,
}
#[derive(Clone)]
struct Anchor {
    color: Option<Color>,
    underline: bool,
    start: usize,
    end: usize,
    url: String,
}
#[derive(Clone)]
struct Run {
    block: usize,
    start: usize,
    end: usize,
    size: i32,
    rect: Rect,
    link: Option<usize>,
}
#[derive(Default, Clone)]
pub struct Page {
    pub url: String,
    pub text: String,
    blocks: Vec<Block>,
    groups: Vec<Group>,
    templates: Vec<Tracks>,
    decor: Vec<Decoration>,
    bottoms: Vec<i32>,
    images: Vec<(String, Arc<Image>)>,
    colors: Vec<(usize, usize, Color)>,
    flush_edges: bool,
    background: Option<Color>,
    links: Vec<Anchor>,
    runs: Vec<Run>,
    width: i32,
    height: i32,
    pub scroll: i32,
}
struct Parser {
    page: Page,
    base: Option<Url>,
    skip: String,
    svg_count: usize,
    svg: Option<(browser::svg::Svg, Tag, Style)>,
    style: Style,
    stack: Vec<(String, Style, usize)>,
    parent: usize,
    parents: Vec<(String, String)>,
    sheet: Sheet,
    css: String,
    origin: Option<String>,
    deadline: Instant,
    requests: usize,
    pixels_left: usize,
    start: usize,
    space: bool,
    active: Option<usize>,
}
impl Parser {
    fn flush(&mut self) {
        let end = self.page.text.len();
        if end > self.start {
            self.page.groups[self.parent]
                .children
                .push(Child::Text(self.page.blocks.len()));
            self.page.blocks.push(Block {
                start: self.start,
                end,
                size: self.style.size.unwrap_or(16),
                mono: self.style.mono.unwrap_or(false),
                bold: self.style.bold.unwrap_or(false),
                fg: self.style.fg,
                align: self.style.align.unwrap_or(0),
                underline: self.style.underline.unwrap_or(false),
                line_height: self.style.line_height.or_else(|| {
                    self.style
                        .ratio
                        .map(|r| (self.style.size.unwrap_or(16) * r + 50) / 100)
                }),
                width: None,
                max_width: None,
                image: None,
            });
            self.page.text.push('\n');
            self.start = end + 1;
        }
        self.space = false;
    }

    fn asset(&mut self, url: &str) -> Option<Vec<u8>> {
        if self.requests >= 10 || Instant::now() >= self.deadline {
            return None;
        }
        match &self.origin {
            Some(origin) if url::origin(&Url::parse(url).ok()?) == *origin => {}
            None if url.starts_with("file:///") => {}
            _ => return None,
        }
        self.requests += 1;
        vibe_webclient::resource(url, self.deadline).ok()
    }
    fn picture(&mut self, t: &Tag, style: Style) -> Option<()> {
        let src = t.attr("src").filter(|a| !a.truncated)?;
        let url = self.resolve(&src.value)?;
        let index = if let Some(i) = self.page.images.iter().position(|(u, _)| *u == url) {
            i
        } else {
            if self.pixels_left == 0 {
                return None;
            }
            let bytes = self.asset(&url)?;
            let img = image::decode(&bytes, self.pixels_left)?;
            self.pixels_left -= img.pixels.len();
            self.page.images.push((url, Arc::new(img)));
            self.page.images.len() - 1
        };
        self.place(t, style, index)
    }
    fn place(&mut self, t: &Tag, mut style: Style, index: usize) -> Option<()> {
        self.flush();
        let alt = t.value("alt").unwrap_or("").trim();
        self.text(if alt.is_empty() { "[Image]" } else { alt });
        let n = self.page.blocks.len();
        self.flush();
        let block = self.page.blocks.get_mut(n)?;
        block.image = Some(index);
        block.align = style.align.unwrap_or(block.align);
        block.max_width = style.max_width;

        block.width = style.width.or_else(|| {
            let raw = t.value("width")?;
            Size::parse(raw).or_else(|| raw.parse::<i16>().ok().filter(|n| *n > 0).map(Size::Px))
        });
        if (style.frame != BoxStyle::default()
            || style.bg.is_some()
            || self.page.groups[self.parent].style.frame.flex == Some(true))
            && self.page.groups.len() < 8192
        {
            style.width = block.width;
            block.width = style.width.map(|_| Size::Percent(10000));
            block.max_width = None;
            let id = self.page.groups.len();
            let child = self.page.groups[self.parent].children.last_mut()?;
            *child = Child::Group(id);
            self.page.groups.push(Group {
                style,
                children: alloc::vec![Child::Text(n)],
                anchor: None,
            });
        }
        Some(())
    }
    fn resolve(&self, href: &str) -> Option<String> {
        if let Some(u) = url::link(self.base.as_ref(), href) {
            return Some(u.to_string());
        }
        let file = self.page.url.strip_prefix("file://")?;
        let name = href.split('#').next()?.trim();
        if name.is_empty() || name.contains(':') || name.starts_with("//") {
            return None;
        }
        let dir = if name.starts_with('/') {
            "/"
        } else {
            path::parent(file)?
        };
        Some(alloc::format!("file://{}", path::join(dir, name)))
    }
}
impl Sink for Parser {
    fn text(&mut self, s: &str) {
        if self.skip == "style" && self.css.len() + s.len() <= 196608 {
            self.css.push_str(s);
        }
        if !self.skip.is_empty() || self.style.hidden || self.page.blocks.len() >= 8192 {
            return;
        }
        let begin = self.page.text.len();
        for c in s.chars() {
            if c.is_whitespace() {
                self.space = self.page.text.len() > self.start
            } else if !c.is_control() {
                if self.space {
                    self.page.text.push(' ');
                    self.space = false;
                }
                if let Some(i) = self.active {
                    let a = &mut self.page.links[i];
                    if a.start == a.end {
                        a.start = self.page.text.len()
                    }
                    a.end = self.page.text.len() + c.len_utf8();
                }
                self.page.text.push(if self.style.uppercase == Some(true) {
                    c.to_ascii_uppercase()
                } else {
                    c
                });
            }
        }
        if self.parents.last().is_some_and(|(tag, _)| tag == "span")
            && let Some(fg) = self.style.fg
            && begin < self.page.text.len()
            && self.page.colors.len() < 8192
        {
            self.page.colors.push((begin, self.page.text.len(), fg))
        }
    }
    fn tag(&mut self, t: &Tag) {
        let n = t.name.as_str();
        if !self.skip.is_empty() {
            if self.skip == "svg" {
                if t.end && n == "svg" {
                    self.skip.clear();
                    if let Some((renderer, tag, style)) = self.svg.take()
                        && let Some(img) = renderer.finish()
                    {
                        self.pixels_left -= img.pixels.len();
                        let i = self.page.images.len();
                        self.page.images.push((String::new(), Arc::new(img)));
                        self.place(&tag, style, i);
                    }
                } else if let Some((renderer, _, _)) = &mut self.svg {
                    renderer.push(t)
                }
            }
            if t.end && n == self.skip {
                if n == "style" {
                    self.sheet.add(&self.css);
                    self.css.clear();
                }
                self.skip.clear()
            }
            return;
        }
        let css = if t.end {
            Style::default()
        } else {
            self.sheet.get_in(t, &self.parents)
        };
        let container = self.page.groups[self.parent].style.frame;
        let item = container.flex == Some(true) || container.grid == Some(true);
        let framed = css.frame != BoxStyle::default()
            || css.bg.is_some()
            || css.width.is_some()
            || css.max_width.is_some()
            || css.max_ch.is_some();
        let block = (matches!(n, "span" | "a" | "button" | "strong" | "small" | "label")
            && (item || framed))
            || matches!(
                n,
                "body"
                    | "html"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "li"
                    | "p"
                    | "div"
                    | "section"
                    | "header"
                    | "footer"
                    | "nav"
                    | "article"
                    | "aside"
                    | "figure"
                    | "figcaption"
                    | "main"
                    | "tr"
                    | "pre"
                    | "blockquote"
                    | "ul"
                    | "ol"
            );
        if t.end {
            if let Some(i) = self.stack.iter().rposition(|(name, _, _)| name == n) {
                if block || self.parent != self.stack[i].2 {
                    self.flush();
                }
                self.style = self.stack[i].1;
                self.parent = self.stack[i].2;
                self.stack.truncate(i);
                self.parents.truncate(i);
            }
        } else if !t.self_closing
            && (block
                || n == "span"
                || css.hidden
                    && !matches!(
                        n,
                        "img" | "br" | "hr" | "input" | "link" | "meta" | "source"
                    ))
        {
            if block {
                self.flush()
            }
            if self.stack.len() < 128 {
                self.stack.push((n.into(), self.style, self.parent));
                self.parents
                    .push((n.into(), t.value("class").unwrap_or("").into()));
                if n == "body" && css.frame.margin == [Some(Size::Px(0)); 4] {
                    self.page.flush_edges = true
                }
                if matches!(n, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    self.style.bold = Some(true)
                }
                self.style.size = match n {
                    "h1" => Some(32),
                    "h2" => Some(25),
                    "h3" => Some(21),
                    "h4" | "h5" | "h6" => Some(18),
                    _ => self.style.size,
                };
                self.style.frame = BoxStyle::default();
                self.style.bg = None;
                self.style.width = None;
                self.style.max_width = None;
                self.style.shrink_wrap = None;
                self.style.max_ch = None;
                self.style.merge(css);
                if self.sheet.border_box {
                    self.style.frame.border_box.get_or_insert(true);
                }
                if !self.style.hidden
                    && (framed || item)
                    && self.page.groups.len() < 8192
                    && self.stack.len() <= 32
                {
                    let id = self.page.groups.len();
                    self.page.groups[self.parent]
                        .children
                        .push(Child::Group(id));
                    self.page.groups.push(Group {
                        style: self.style,
                        children: Vec::new(),
                        anchor: if n == "a" {
                            Some(self.page.text.len())
                        } else {
                            None
                        },
                    });
                    self.parent = id;
                }
                self.style.frame = BoxStyle::default();
                self.style.max_width = None;
                self.style.shrink_wrap = None;
                self.style.max_ch = None;
                self.style.width = None;
                if matches!(n, "body" | "html") {
                    self.page.background = self.style.bg.or(self.page.background);
                    self.style.bg = None;
                }
            }
        }
        if self.style.hidden || css.hidden {
            return;
        }
        match n {
            "script" | "style" | "title" | "svg" | "noscript" | "template" | "iframe" => {
                if !t.end && !t.self_closing {
                    if n == "svg" && self.svg_count < 64 && self.page.blocks.len() < 8192 {
                        self.svg_count += 1;
                        self.svg = browser::svg::Svg::new(t, self.pixels_left)
                            .map(|r| (r, t.clone(), css));
                    }
                    self.skip = n.into()
                }
            }
            "input" if !t.end && t.value("type") == Some("search") => {
                if let Some(label) = t.value("placeholder") {
                    self.flush();
                    let saved = self.style;
                    self.style.merge(css);
                    let parent = self.parent;
                    if self.page.groups.len() < 8192 {
                        let id = self.page.groups.len();
                        self.page.groups[parent].children.push(Child::Group(id));
                        let mut style = self.style;
                        style.frame.border_box.get_or_insert(true);
                        self.page.groups.push(Group {
                            style,
                            ..Group::default()
                        });
                        self.parent = id;
                    }
                    self.text(label);
                    self.flush();
                    self.parent = parent;
                    self.style = saved;
                }
            }
            "base" if !t.end => {
                if let Some(h) = t
                    .value("href")
                    .and_then(|h| url::link(self.base.as_ref(), h))
                {
                    self.base = Some(h)
                }
            }
            "a" => {
                self.active = None;
                if !t.end
                    && self.page.links.len() < 2048
                    && let Some(h) = t
                        .attr("href")
                        .filter(|h| !h.truncated && h.value.len() <= 2048)
                    && let Some(url) = self.resolve(&h.value)
                {
                    let start = self.page.text.len();
                    self.active = Some(self.page.links.len());
                    self.page.links.push(Anchor {
                        color: css.fg,
                        underline: css.underline.unwrap_or(true),
                        start,
                        end: start,
                        url,
                    });
                }
            }
            "link"
                if !t.end
                    && t.value("rel").is_some_and(|v| {
                        v.split_ascii_whitespace()
                            .any(|r| r.eq_ignore_ascii_case("stylesheet"))
                    }) =>
            {
                if let Some(url) = t.value("href").and_then(|v| self.resolve(v))
                    && let Some(bytes) = self.asset(&url)
                    && bytes.len() <= 196608
                    && let Ok(sheet) = core::str::from_utf8(&bytes)
                {
                    self.sheet.add(sheet)
                }
            }
            "li" => {
                self.flush();
                if !t.end {
                    self.text("• ")
                }
            }
            "p" | "div" | "section" | "br" | "hr" | "header" | "footer" | "nav" | "article"
            | "aside" | "figure" | "figcaption" | "main" | "tr" | "pre" | "blockquote" | "ul"
            | "ol" => self.flush(),
            "td" | "th" => self.space = self.page.text.len() > self.start,
            "img" if !t.end && self.page.blocks.len() < 8192 => {
                if self.picture(t, css).is_some() {
                    return;
                }
                if let Some(alt) = t.value("alt") {
                    self.text(alt)
                }
            }
            _ => {}
        }
    }
}
fn style(t: &Theme, size: i32, link: bool, mono: bool) -> TextStyle<'static> {
    TextStyle::new(
        if mono { t.fonts.mono } else { t.fonts.ui },
        t.pxf(size as f32),
        if link { t.colors.accent } else { t.colors.text },
    )
}
pub fn read(target: &str, t: Theme, width: i32) -> Result<Page, String> {
    let doc = vibe_webclient::document(target)?;
    render(doc,t,width)
}
pub fn render(doc: vibe_webclient::Document, t: Theme, width:i32) -> Result<Page,String> {
    let base = if doc.status.is_some() {
        Some(Url::parse(&doc.url).map_err(|_| "Invalid URL")?)
    } else {
        None
    };
    let mut p = Parser {
        origin: base.as_ref().map(url::origin),
        base,
        deadline: Instant::after(Duration::from_secs(4)),
        requests: 0,
        pixels_left: 3_000_000,
        css: String::new(),
        parents: Vec::new(),
        sheet: Sheet::new(width * 100 / t.scale.percent() as i32),
        stack: Vec::new(),
        parent: 0,
        page: Page {
            url: doc.url,
            groups: alloc::vec![Group::default()],
            ..Page::default()
        },
        skip: String::new(),
        svg_count: 0,
        svg: None,
        style: Style::default(),
        start: 0,
        space: false,
        active: None,
    };
    let mut decoder = encoding::Decoder::new(&encoding::choose(&doc.body, None, true));
    let mut html = String::new();
    decoder.push(&doc.body, &mut html);
    decoder.finish(&mut html);
    let mut tokens = Tokenizer::new();
    tokens.feed(&html, &mut p);
    tokens.finish(&mut p);
    p.flush();
    p.page.templates = p.sheet.templates;
    p.page.links.retain(|a| a.end > a.start);
    // Reorder visual children without changing text and link offsets.
    for i in 0..p.page.groups.len() {
        let frame = p.page.groups[i].style.frame;
        if frame.grid == Some(true) || frame.flex == Some(true) {
            let mut children = core::mem::take(&mut p.page.groups[i].children);
            if children.iter().any(|&c| p.page.frame(c).order.is_some()) {
                children.sort_by_key(|&c| p.page.frame(c).order.unwrap_or(0));
            }
            p.page.groups[i].children = children;
        }
    }
    p.page.layout(&t, width);
    Ok(p.page)
}
impl Page {
    pub fn count(&self) -> usize {
        self.links.len()
    }
    fn layout(&mut self, t: &Theme, width: i32) {
        self.width = width;
        if self.groups.is_empty() {
            return;
        }
        self.runs.clear();
        let pad = if self.flush_edges { 0 } else { t.px(24) };
        self.decor.clear();
        self.bottoms.clear();
        self.height = self.flow(t, 0, pad, pad, (width - 2 * pad).max(1), -1, false) + 2 * pad;
        // Flex siblings can have overlapping vertical intervals. Keep a monotone
        // prefix of their bottom edges for binary search when scrolling.
        self.runs.sort_unstable_by_key(|r| r.rect.y);
        let mut bottom = 0;
        for run in &self.runs {
            bottom = bottom.max(run.rect.bottom());
            self.bottoms.push(bottom);
        }
    }
    fn leaf(&mut self, t: &Theme, block: usize, x0: i32, mut y: i32, full: i32) -> i32 {
        let top = y;
        let b = &self.blocks[block];
        let mut lines = Vec::new();
        let mut i = self.links.partition_point(|a| a.end <= b.start);
        let avail = b
            .max_width
            .and_then(|w| w.resolve(full, |v| t.px(v)))
            .unwrap_or(full)
            .min(full)
            .max(1);
        let aligned = |w: i32| x0 + (full - w).max(0) * b.align / 2;
        if let Some(index) = b.image {
            let img = &self.images[index].1;
            let w = b
                .width
                .and_then(|w| w.resolve(full, |v| t.px(v)))
                .unwrap_or(t.px(img.w))
                .min(avail)
                .max(1);
            let h = ((w as i64 * img.h as i64 / img.w as i64).clamp(1, 16384)) as i32;
            while i < self.links.len() && self.links[i].end <= b.start {
                i += 1
            }
            let link = self.links.get(i).filter(|a| a.start <= b.start).map(|_| i);
            self.runs.push(Run {
                block,
                start: b.start,
                end: b.end,
                size: 0,
                rect: Rect::new(aligned(w), y, w, h),
                link,
            });
            return h;
        }

        let font = style(t, b.size, false, b.mono);
        let h = t.px(b.line_height.unwrap_or(b.size + 8).max(b.size * 9 / 10));
        if b.size > 16 && b.line_height.is_none() {
            y += t.px(8)
        }
        textlayout::wrap(&font, &self.text[b.start..b.end], avail as f32, &mut lines);
        for line in &lines {
            let mut start = b.start + line.start as usize;
            let end = b.start + line.end as usize;
            let mut x = aligned(line.width as i32);
            while start < end {
                while i < self.links.len() && self.links[i].end <= start {
                    i += 1
                }
                let (mut stop, link) = match self.links.get(i) {
                    Some(a) if a.start <= start => (end.min(a.end), Some(i)),
                    Some(a) => (end.min(a.start), None),
                    None => (end, None),
                };
                let k = self.colors.partition_point(|&(_, end, _)| end <= start);
                if let Some(&(lo, hi, _)) = self.colors.get(k) {
                    stop = stop.min(if lo <= start { hi } else { lo })
                }
                let w = (measure(&font, &self.text[start..stop]) + 0.5) as i32;
                self.runs.push(Run {
                    block,
                    start,
                    end: stop,
                    size: b.size,
                    rect: Rect::new(x, y, w, h),
                    link,
                });
                x += w;
                start = stop;
            }
            y += h;
        }
        y - top
    }
    fn preferred(&self, t: &Theme, c: Child, limit: i32) -> i32 {
        match c {
            Child::Text(i) => {
                let b = &self.blocks[i];
                if let Some(k) = b.image {
                    return b
                        .width
                        .and_then(|v| v.resolve(limit, |n| t.px(n)))
                        .unwrap_or(t.px(self.images[k].1.w))
                        .min(limit);
                }
                (measure(&style(t, b.size, false, b.mono), &self.text[b.start..b.end]) as i32 + 2)
                    .min(limit)
            }
            Child::Group(g) => {
                let node = &self.groups[g];
                let f = node.style.frame;
                let w = node
                    .style
                    .width
                    .and_then(|n| n.resolve(limit, |v| t.px(v)))
                    .unwrap_or_else(|| match node.children.as_slice() {
                        [c @ Child::Text(_)] => self.preferred(t, *c, limit),
                        children if f.flex == Some(true) && f.column != Some(true) => {
                            let gap = t.px(f.column_gap.unwrap_or(0) as i32);
                            let mut total = 0;
                            for &child in children {
                                if total > 0 {
                                    total += gap
                                }
                                total += self.preferred(t, child, limit);
                                if total >= limit {
                                    break;
                                }
                            }
                            total.min(limit)
                        }
                        _ => t.px(140),
                    });
                let edges = |a: [Option<Size>; 4]| {
                    [a[1], a[3]]
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.resolve(limit, |n| t.px(n)))
                        .sum::<i32>()
                };
                (w + edges(f.margin)
                    + if f.border_box == Some(true) && node.style.width.is_some() {
                        0
                    } else {
                        edges(f.padding) + 2 * border(t, f)
                    })
                .min(limit)
            }
        }
    }
    fn frame(&self, c: Child) -> BoxStyle {
        match c {
            Child::Group(k) => self.groups[k].style.frame,
            Child::Text(_) => BoxStyle::default(),
        }
    }
    fn child(
        &mut self,
        t: &Theme,
        c: Child,
        x: i32,
        y: i32,
        w: i32,
        parent_height: i32,
        assigned: bool,
    ) -> i32 {
        match c {
            Child::Text(i) => self.leaf(t, i, x, y, w),
            Child::Group(i) => self.flow(t, i, x, y, w, parent_height, assigned),
        }
    }
    // Only styled boxes and flex items form groups. Parser depth is capped at 32.
    // Reserve each parent rectangle before its children so backgrounds paint in order.
    fn flow(
        &mut self,
        t: &Theme,
        g: usize,
        x: i32,
        y: i32,
        w: i32,
        parent_height: i32,
        assigned: bool,
    ) -> i32 {
        let st = self.groups[g].style;
        let f = st.frame;
        let flex = f.flex == Some(true);
        let px = |n: Option<i16>| t.px(n.unwrap_or(0).max(0) as i32);
        let edge_px = |v: Option<Size>| v.and_then(|v| v.resolve(w, |n| t.px(n))).unwrap_or(0);
        let [mt, mr, mb, ml] = f.margin.map(edge_px);
        let [pt, pr, pb, pl] = f.padding.map(edge_px);
        let edge = border(t, f);
        let inset = pl + pr + 2 * edge;
        let room = (w - ml - mr - inset).clamp(1, 16384);
        let mut inner = room;
        if st.shrink_wrap == Some(true)
            && !assigned
            && st.width.is_none()
            && let [child @ Child::Text(_)] = self.groups[g].children.as_slice()
        {
            inner = self.preferred(t, *child, room).max(1)
        }
        if let Some(ch) = st.max_ch {
            let font = style(t, st.size.unwrap_or(16), false, st.mono.unwrap_or(false));
            inner = inner.min((measure(&font, "0") * ch as f32) as i32).max(1)
        }
        let border_box = f.border_box == Some(true);
        let definite = f
            .height
            .and_then(|v| v.resolve(parent_height, |n| t.px(n)))
            .map(|v| {
                if border_box {
                    (v - pt - pb - edge * 2).max(0)
                } else {
                    v
                }
            })
            .unwrap_or(-1);
        for n in [if assigned { None } else { st.width }, st.max_width]
            .into_iter()
            .flatten()
        {
            if let Some(value) = n.resolve(w, |v| t.px(v)) {
                inner = inner.min(value - if border_box { inset } else { 0 }).max(1)
            }
        }
        let auto = if f.margin[3] == Some(Size::Auto) {
            (room - inner)
                / if f.margin[1] == Some(Size::Auto) {
                    2
                } else {
                    1
                }
        } else {
            0
        };
        let left = x + ml + auto;
        let top = y + mt;
        let cx = left + edge + pl;
        let cy = top + edge + pt;
        let decoration = self.decor.len();
        let link = self.groups[g].anchor.and_then(|offset| {
            let k = self.links.partition_point(|a| a.start < offset);
            self.links.get(k).filter(|a| a.start == offset).map(|_| k)
        });
        self.decor.push(Decoration {
            group: g,
            rect: Rect::new(left, top, inner + inset, 0),
            link,
        });
        let mut h = 0;
        let count = self.groups[g].children.len();
        let gap = px(f.gap);
        let col_gap = px(f.column_gap);
        let grid = f.grid == Some(true);
        let reverse = f.reverse == Some(true) && flex;
        if grid {
            h = self.grid(t, g, cx, cy, inner, definite);
        } else if flex && f.column != Some(true) {
            let mut start = 0;
            let mut slots = Vec::new();
            let mut row = Vec::new();
            while start < count {
                slots.clear();
                row.clear();
                let mut used = 0;
                for &child in &self.groups[g].children[start..] {
                    let frame = self.frame(child);
                    let basis = {
                        let value = frame
                            .basis
                            .and_then(|v| v.resolve(inner, |n| t.px(n)))
                            .unwrap_or_else(|| self.preferred(t, child, inner))
                            .max(1);
                        if !slots.is_empty()
                            && (slots.len() >= inner as usize
                                || f.wrap == Some(true) && used + col_gap + value > inner)
                        {
                            break;
                        }
                        value
                    };
                    if !slots.is_empty() {
                        used += col_gap;
                    }
                    used += basis;
                    slots.push(Slot {
                        basis,
                        grow: frame.grow.unwrap_or(0) as i32,
                        shrink: frame.shrink.unwrap_or(1) as i32,
                        width: basis,
                    });
                }
                let n = slots.len() as i32;
                let mut spacing = col_gap.min((inner - n) / (n - 1).max(1));
                let free = distribute(&mut slots, inner - spacing * (n - 1));
                let (mut offset, extra) = f.justify.unwrap_or(Justify::Start).spacing(free, n);
                spacing += extra;
                let mut tallest = 0;
                for (k, slot) in slots.iter().enumerate() {
                    let child = self.groups[g].children[start + k];
                    let item = self.frame(child);
                    let width = slot.width;
                    let left = if reverse {
                        inner - offset - width
                    } else {
                        offset
                    };
                    let first = self.runs.len();
                    let box_start = self.decor.len();
                    let height = self.child(t, child, cx + left, cy + h, width, definite, true);
                    row.push((
                        first..self.runs.len(),
                        box_start..self.decor.len(),
                        height,
                        item.self_align.or(f.items).unwrap_or(Align::Stretch),
                    ));
                    tallest = tallest.max(height);
                    offset += width + spacing;
                }
                if start == 0 && slots.len() == count {
                    tallest = tallest.max(definite)
                }
                for (runs, boxes, height, align) in row.drain(..) {
                    self.align_vertical(runs, boxes, 0, tallest - height, align);
                }
                h += tallest;
                start += slots.len();
                if start < count {
                    h += gap;
                }
            }
        } else {
            let mut ranges = Vec::new();
            for k in 0..count {
                let child = self.groups[g].children[if reverse { count - 1 - k } else { k }];
                if k > 0 {
                    h += if flex {
                        gap
                    } else {
                        match self.groups[g].children[k - 1] {
                            Child::Group(j) if self.groups[j].style.frame.margin[2].is_some() => 0,
                            _ => t.px(9),
                        }
                    }
                }
                let mut width = inner;
                let mut dx = 0;
                let align = self.frame(child).self_align.or(f.items);
                if flex && align.is_some_and(|a| a != Align::Stretch) {
                    width = self.preferred(t, child, inner).max(1);
                    dx = match align {
                        Some(Align::Center) => (inner - width) / 2,
                        Some(Align::End) => inner - width,
                        _ => 0,
                    };
                }
                let first = self.runs.len();
                let box_start = self.decor.len();
                h += self.child(t, child, cx + dx, cy + h, width, definite, width != inner);
                if flex && definite > 0 {
                    let frame = self.frame(child);
                    let natural = self.decor.get(box_start).map_or(0, |b| b.rect.h);
                    let basis = frame
                        .basis
                        .and_then(|v| v.resolve(definite, |n| t.px(n)))
                        .unwrap_or(natural);
                    ranges.push((
                        first..self.runs.len(),
                        box_start..self.decor.len(),
                        frame.grow.unwrap_or(0) as i32,
                        (basis - natural).max(0),
                    ));
                }
            }
            if !ranges.is_empty() && definite > h {
                let mut free = definite - h;
                let mut weight = ranges.iter().map(|r| r.2).sum::<i32>();
                let mut requested = ranges.iter().map(|r| r.3).sum::<i32>();
                let mut justify = f.justify.unwrap_or(Justify::Start);
                if reverse {
                    justify = match justify {
                        Justify::Start => Justify::End,
                        Justify::End => Justify::Start,
                        other => other,
                    };
                }
                let (mut dy, extra) = justify.spacing(
                    if weight > 0 {
                        0
                    } else {
                        (free - requested).max(0)
                    },
                    count as i32,
                );
                let mut basis_room = free.min(requested);
                free -= basis_room;
                for (runs, boxes, grow, basis) in ranges {
                    let addition =
                        (basis_room as i64 * basis as i64 / requested.max(1) as i64) as i32;
                    requested -= basis;
                    basis_room -= addition;
                    let share = (free as i64 * grow as i64 / weight.max(1) as i64) as i32;
                    weight -= grow;
                    free -= share;
                    if !boxes.is_empty() {
                        self.decor[boxes.start].rect.h += addition + share;
                    }
                    for r in &mut self.runs[runs] {
                        r.rect.y += dy
                    }
                    for b in &mut self.decor[boxes] {
                        b.rect.y += dy
                    }
                    dy += extra + addition + share;
                }
            }
        }
        let height = h.max(definite) + pt + pb + edge * 2;
        self.decor[decoration].rect.h = height;
        mt + height + mb
    }
    fn align_vertical(
        &mut self,
        runs: core::ops::Range<usize>,
        boxes: core::ops::Range<usize>,
        dy: i32,
        diff: i32,
        align: Align,
    ) {
        let shift = dy
            + match align {
                Align::Stretch => {
                    if !boxes.is_empty()
                        && self.groups[self.decor[boxes.start].group]
                            .style
                            .frame
                            .height
                            .is_none()
                    {
                        self.decor[boxes.start].rect.h += diff;
                    }
                    0
                }
                Align::Start => 0,
                Align::Center => diff / 2,
                Align::End => diff,
            };
        if shift > 0 {
            for r in &mut self.runs[runs] {
                r.rect.y += shift
            }
            for b in &mut self.decor[boxes] {
                b.rect.y += shift
            }
        }
    }
    fn grid(&mut self, t: &Theme, g: usize, cx: i32, cy: i32, inner: i32, definite: i32) -> i32 {
        let f = self.groups[g].style.frame;
        let count = self.groups[g].children.len();
        let gap = t.px(f.gap.unwrap_or(0) as i32);
        let col_gap = t.px(f.column_gap.unwrap_or(0) as i32);
        let mut columns = f
            .columns
            .and_then(|i| self.templates.get(i as usize))
            .map(|tr| tr.sizes(inner, col_gap, count, |v| t.px(v)))
            .unwrap_or_default();
        let mut rows = f
            .rows
            .and_then(|i| self.templates.get(i as usize))
            .map(|tr| tr.sizes(definite.max(0), gap, count, |v| t.px(v)))
            .unwrap_or_default();

        if columns.is_empty() {
            columns.push(inner)
        }
        let cells = browser::css::grid::place(
            columns.len(),
            rows.len(),
            self.groups[g].children.iter().map(|&child| {
                let item = self.frame(child);
                (item.x, item.y)
            }),
        );
        let n = columns.len() as i32;
        let free = (inner - columns.iter().sum::<i32>() - col_gap * (n - 1)).max(0);
        let (dx, extra) = f.justify.unwrap_or(Justify::Start).spacing(free, n);
        let spacing = col_gap + extra;
        let needed = cells.iter().map(|c| c.row + c.rows).max().unwrap_or(0);
        let auto = f
            .auto_row
            .and_then(|a| a.resolve(definite, |n| t.px(n)))
            .unwrap_or(0);
        rows.resize(needed.max(rows.len()), auto);
        let mut items = Vec::with_capacity(count);
        // Measure each subtree once at its final width, then translate it to the resolved row.
        for (i, c) in cells.iter().enumerate() {
            let child = self.groups[g].children[i];
            let item = self.frame(child);
            let x = cx + dx + columns[..c.col].iter().sum::<i32>() + spacing * c.col as i32;
            let available =
                columns[c.col..c.col + c.cols].iter().sum::<i32>() + spacing * (c.cols - 1) as i32;
            let justify = item
                .justify_self
                .or(f.justify_items)
                .unwrap_or(Align::Stretch);
            let intrinsic = justify != Align::Stretch;
            let width = if intrinsic {
                self.preferred(t, child, available).max(1)
            } else {
                available
            };
            let left = match justify {
                Align::Center => (available - width) / 2,
                Align::End => available - width,
                _ => 0,
            };
            let tracks = &rows[c.row..c.row + c.rows];
            let height_ref = if tracks.contains(&0) {
                -1
            } else {
                tracks.iter().sum::<i32>() + gap * (c.rows - 1) as i32
            };
            let start = self.runs.len();
            let first = self.decor.len();
            let height = self.child(t, child, x + left, cy, width, height_ref, intrinsic);
            if c.rows == 1 {
                rows[c.row] = rows[c.row].max(height);
            }
            items.push((
                start..self.runs.len(),
                first..self.decor.len(),
                height,
                item.self_align.or(f.items).unwrap_or(Align::Stretch),
            ));
        }
        // Only distribute height not already provided by single-row siblings.
        for (c, (_, _, height, _)) in cells.iter().zip(&items) {
            if c.rows == 1 {
                continue;
            }
            let tracks = &mut rows[c.row..c.row + c.rows];
            let mut deficit = height - tracks.iter().sum::<i32>() - gap * (c.rows - 1) as i32;
            if deficit > 0 {
                for (i, r) in tracks.iter_mut().enumerate() {
                    let addition = deficit / (c.rows - i) as i32;
                    *r += addition;
                    deficit -= addition;
                }
            }
        }
        let mut total = 0;
        for r in &mut rows {
            let h = *r;
            *r = total;
            total += h + gap;
        }
        rows.push(total);
        for (c, (runs, boxes, height, align)) in cells.iter().zip(items) {
            let dy = rows[c.row];
            let slack = rows[c.row + c.rows] - dy - gap - height;
            self.align_vertical(runs, boxes, dy, slack, align);
        }
        (total - gap).max(0)
    }
    pub fn hit(&self, pos: Point) -> Option<usize> {
        let p = Point::new(pos.x, pos.y + self.scroll);
        let i = self.bottoms.partition_point(|&b| b <= p.y);
        self.runs[i..]
            .iter()
            .take_while(|r| r.rect.y <= p.y)
            .find_map(|r| r.link.filter(|_| r.rect.contains(p)))
            .or_else(|| {
                self.decor
                    .iter()
                    .rev()
                    .find_map(|d| d.link.filter(|_| d.rect.contains(p)))
            })
    }
    pub fn target(&self, i: usize) -> Option<&str> {
        self.links.get(i).map(|a| a.url.as_str())
    }
    pub fn draw(&mut self, d: &mut CanvasDraw<'_>) {
        let s = d.size();
        let t = d.theme;
        if s.w != self.width {
            self.layout(t, s.w)
        }
        let max = (self.height - s.h).max(0);
        self.scroll = self.scroll.clamp(0, max);
        d.canvas.clear(self.background.unwrap_or(t.colors.surface));
        for dbox in &self.decor {
            let r = dbox.rect.translate(0, -self.scroll);
            if r.bottom() <= 0 || r.y >= s.h {
                continue;
            }
            let st = self.groups[dbox.group].style;
            let f = st.frame;
            st.draw_box(
                &mut d.canvas,
                r,
                t.pxf(f.radius.unwrap_or(0) as f32),
                border(t, f),
                t.colors.text,
            );
        }
        let i = self.bottoms.partition_point(|&b| b <= self.scroll);
        for r in self.runs[i..]
            .iter()
            .take_while(|r| r.rect.y < self.scroll + s.h)
        {
            let b = &self.blocks[r.block];
            let rect = Rect::new(r.rect.x, r.rect.y - self.scroll, r.rect.w, r.rect.h);
            if let Some(index) = b.image {
                let img = &self.images[index].1;
                d.canvas.blit_scaled(
                    &img.view(),
                    Rect::new(0, 0, img.w, img.h),
                    rect,
                    Filter::Bilinear,
                );
                continue;
            }

            let mut font = style(t, r.size, r.link.is_some(), b.mono);
            if let Some(c) = r.link.map_or(b.fg, |i| self.links[i].color) {
                font.color = c;
            }

            let k = self.colors.partition_point(|&(_, end, _)| end <= r.start);
            if let Some(&(lo, _, fg)) = self.colors.get(k)
                && lo <= r.start
            {
                font.color = fg
            }
            let x = r.rect.x;
            let y = r.rect.y - self.scroll + t.px(r.size + 1);
            draw_text(
                &mut d.canvas,
                d.glyphs,
                &font,
                Point::new(x, y),
                &self.text[r.start..r.end],
            );
            if b.bold {
                draw_text(
                    &mut d.canvas,
                    d.glyphs,
                    &font,
                    Point::new(x + t.px(1), y),
                    &self.text[r.start..r.end],
                );
            }
            if r.link.map_or(b.underline, |i| self.links[i].underline) {
                d.canvas
                    .fill_rect(Rect::new(x, y + t.px(2), r.rect.w, t.px(1)), font.color);
            }
        }
        if max > 0 {
            let h = ((s.h as i64 * s.h as i64 / self.height as i64) as i32).max(t.px(16));
            let y = (self.scroll as i64 * (s.h - h) as i64 / max as i64) as i32;
            d.canvas
                .fill_rect(Rect::new(s.w - t.px(6), y, t.px(4), h), t.colors.border);
        }
    }
}
fn border(t: &Theme, f: BoxStyle) -> i32 {
    if f.solid == Some(false) {
        0
    } else {
        t.px(f
            .border
            .unwrap_or(if f.solid == Some(true) { 3 } else { 0 }) as i32)
    }
}
