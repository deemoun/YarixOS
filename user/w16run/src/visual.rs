use super::*;
use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog};
use yarixos_gfx::{Color, Point, Rect, TextStyle, draw_text};
use yarixos_w16::Draw;
#[derive(Clone)]
enum FileMsg {
    Dialog(DialogMsg),
    Done(Option<String>),
}
impl From<DialogMsg> for FileMsg {
    fn from(v: DialogMsg) -> Self {
        Self::Dialog(v)
    }
}
struct Picker {
    cx: Context<FileMsg>,
    dialogs: Dialogs<FileMsg>,
    result: Rc<RefCell<Option<String>>>,
}
impl App for Picker {
    type Msg = FileMsg;
    fn update(&mut self, ui: &mut Ui<FileMsg>, m: FileMsg) {
        match m {
            FileMsg::Dialog(d) => self.dialogs.update(ui, d),
            FileMsg::Done(path) => {
                self.result.replace(path);
                self.cx.quit(0)
            }
        }
    }
}
pub fn pick(save: bool, classic: bool) -> Option<String> {
    let result = Rc::new(RefCell::new(None));
    let code = yarixos_app::run(
        WindowOptions::new(
            if save {
                "W16Run — Save file"
            } else {
                "W16Run — Open"
            },
            720,
            510,
        ),
        |ui, cx| {
            style(ui, classic, false);
            let mut dialogs = Dialogs::new();
            ui.build(|b| {
                b.column().fill().children(|b| {
                    b.label("W16Run");
                });
            });
            let file = if save {
                FileDialog::save("NOTE.TXT")
            } else {
                FileDialog::open()
            };
            dialogs.file(ui, file, FileMsg::Done);
            Picker {
                cx: cx.clone(),
                dialogs,
                result: result.clone(),
            }
        },
    );
    if code == 0 { result.take() } else { None }
}

pub fn draw(ui: &mut Ui<Action>, area: WidgetId, ops: &[Draw]) {
    let scale = ui.scale();
    ui.draw_canvas(area, |d| render(d, ops, scale))
}

/// Preserve the guest pixel grid and use the same transform for input and output.
pub struct Viewport {
    width: i32,
    height: i32,
    surface: Option<yarixos_gfx::Surface<'static>>,
}
impl Viewport {
    pub fn new(size: Option<(u16, u16)>) -> Self {
        let (w, h) = size.unwrap_or((640, 480));
        Self {
            width: i32::from(w.clamp(1, 1280)),
            height: i32::from(h.clamp(1, 960)),
            surface: None,
        }
    }
    pub fn resize(&mut self, size: Option<(u16, u16)>) -> bool {
        let next = Self::new(size);
        if (self.width, self.height) == (next.width, next.height) {
            return false;
        }
        *self = next;
        true
    }
    fn fit(&self, b: Rect) -> yarixos_w16::presentation::CanvasFit {
        yarixos_w16::presentation::CanvasFit::new([self.width, self.height], [b.w, b.h])
    }
    pub fn pointer(&self, b: Rect, x: u16, y: u16, down: bool) -> Option<(u16, u16)> {
        self.fit(b).pointer(x as i16, y as i16, down)
    }
    pub fn draw(&mut self, ui: &mut Ui<Action>, area: WidgetId, ops: &[Draw]) {
        ui.draw_canvas(area, |d| {
            let b = d.canvas.bounds();
            let [x, y, w, h] = self.fit(b).rect;
            let dst = Rect::new(x, y, w, h);
            if b.w == self.width && b.h == self.height {
                render(d, ops, Scale::ONE);
                return;
            }
            let surface = self
                .surface
                .get_or_insert_with(|| yarixos_gfx::Surface::new(self.width, self.height));
            render(
                &mut CanvasDraw {
                    canvas: surface.canvas(),
                    theme: d.theme,
                    glyphs: d.glyphs,
                    icons: d.icons,
                },
                ops,
                Scale::ONE,
            );
            d.canvas.clear(Color::hex(0xc0c0c0));
            d.canvas.blit_scaled(
                &surface.view(),
                surface.bounds(),
                dst,
                yarixos_gfx::Filter::Nearest,
            );
        });
    }
}
pub fn guest_style(fonts: Fonts, height: f32, fixed: bool, color: u32) -> TextStyle<'static> {
    TextStyle::new(
        if fixed { fonts.mono } else { fonts.ui },
        height * if fixed { 5. / 6. } else { 0.92 },
        Color::hex(color),
    )
}
pub fn paint_text(
    canvas: &mut yarixos_gfx::Canvas<'_>,
    cache: &mut yarixos_gfx::GlyphCache,
    font: &TextStyle<'_>,
    pos: Point,
    s: &str,
    effects: yarixos_w16::FontEffects,
) {
    if effects == Default::default() {
        draw_text(canvas, cache, font, pos, s);
        return;
    }
    let mut x = pos.x as f32;
    for ch in s.chars() {
        let Some(g) = font
            .font
            .glyph_index(ch)
            .or_else(|| font.font.glyph_index('?'))
        else {
            continue;
        };
        yarixos_gfx::draw_glyph(canvas, cache, font, g, x, pos.y, effects.italic);
        if effects.bold {
            yarixos_gfx::draw_glyph(canvas, cache, font, g, x + 1., pos.y, effects.italic);
        }
        x += font.font.advance(g) as f32 * font.font.scale(font.size);
    }
    for (on, y) in [
        (effects.underline, pos.y + 1),
        (effects.strike, pos.y - (font.size * 0.3) as i32),
    ] {
        if on {
            canvas.fill_rect(Rect::new(pos.x, y, (x + 0.5) as i32 - pos.x, 1), font.color);
        }
    }
}
fn render(d: &mut CanvasDraw<'_>, ops: &[Draw], scale: Scale) {
    let px = |v: i16| scale.px(v as i32);
    let bounds = d.canvas.bounds();
    d.canvas.clear(Color::hex(0xffffff));
    let original = d.canvas.clip();
    for (index, op) in ops.iter().enumerate() {
        match *op {
            Draw::Scroll(l, t, r, b, dx, dy) => d.canvas.copy_within(
                Rect::new(px(l), px(t), px(r) - px(l), px(b) - px(t)),
                Point::new(px(l) + px(dx), px(t) + px(dy)),
            ),
            Draw::Clip(clip) => {
                d.canvas.set_clip(original);
                if let Some([l, t, r, b]) = clip {
                    d.canvas
                        .intersect_clip(Rect::new(px(l), px(t), px(r) - px(l), px(b) - px(t)));
                }
            }
            Draw::Invert(x, y, r, b) | Draw::XorRect(x, y, r, b, ..) => {
                let (edge, fill) = match *op {
                    Draw::XorRect(_, _, _, _, e, f) => (e, f),
                    _ => (0xffffff, 0xffffff),
                };
                for yy in (px(y)).max(0)..(px(b)).min(bounds.h) {
                    for xx in (px(x)).max(0)..(px(r)).min(bounds.w) {
                        if let Some(v) = d.canvas.pixel(xx, yy) {
                            d.canvas.set_pixel(
                                xx,
                                yy,
                                Color::hex(
                                    (v ^ if xx == px(x)
                                        || xx + 1 == px(r)
                                        || yy == px(y)
                                        || yy + 1 == px(b)
                                    {
                                        edge
                                    } else {
                                        fill
                                    }) & 0xffffff,
                                ),
                            );
                        }
                    }
                }
            }
            Draw::Rect(l, t, r, b, pen, fill) => {
                let rect = Rect::new(px(l), px(t), (px(r) - px(l)).max(0), (px(b) - px(t)).max(0));
                d.canvas.fill_rect(rect, Color::hex(fill));
                d.canvas.stroke_rect(rect, 1, Color::hex(pen));
            }
            Draw::Bitmap(x, y, width, ref pixels) => {
                for (i, p) in pixels.iter().enumerate() {
                    let (u, v) = (
                        x as i32 + (i % width as usize) as i32,
                        y as i32 + (i / width as usize) as i32,
                    );
                    if scale.is_one() {
                        d.canvas.set_pixel(u, v, Color::hex(*p));
                    } else {
                        let (l, t) = (scale.px(u), scale.px(v));
                        d.canvas.fill_rect(
                            Rect::new(l, t, scale.px(u + 1) - l, scale.px(v + 1) - t),
                            Color::hex(*p),
                        );
                    }
                }
            }
            Draw::Text(x, y, ref s, size, color)
            | Draw::FixedText(x, y, ref s, size, color)
            | Draw::StyledText(x, y, ref s, size, color, ..) => {
                let (fixed, effects) = match op {
                    Draw::StyledText(_, _, _, _, _, fixed, effects) => (*fixed, *effects),
                    _ => (matches!(op, Draw::FixedText(..)), Default::default()),
                };
                let font = guest_style(d.theme.fonts, scale.px(size as i32) as f32, fixed, color);
                // Owner-drawn lists position fields individually. Fit the
                // measured run into its column, retaining a small gutter.
                let mut font = font;
                let previous = d.canvas.clip();
                if let Some(right) = ops[index + 1..]
                    .iter()
                    .take(8)
                    .take_while(|v| !matches!(v, Draw::Clip(None)))
                    .find_map(|v| match v {
                        Draw::Text(nx, ny, ..)
                        | Draw::FixedText(nx, ny, ..)
                        | Draw::StyledText(nx, ny, ..) => Some((*nx, *ny)),
                        _ => None,
                    })
                    .filter(|&(nx, ny)| ny == y && nx > x && nx as i32 - x as i32 >= 16)
                {
                    let available = px(right.0) - px(x) - scale.px(3);
                    let width = yarixos_gfx::measure(&font, s) as i32;
                    if width > available && available > 0 {
                        font = guest_style(
                            d.theme.fonts,
                            scale.px(size as i32) as f32
                                * (available as f32 / width as f32).max(0.80),
                            fixed,
                            color,
                        );
                        d.canvas
                            .intersect_clip(Rect::new(px(x), 0, available, bounds.h));
                    }
                }
                paint_text(
                    &mut d.canvas,
                    d.glyphs,
                    &font,
                    Point::new(px(x), px(y) + scale.px(size as i32) * 4 / 5),
                    s,
                    effects,
                );
                d.canvas.set_clip(previous);
            }
            Draw::Line(x, y, r, b, pen) => {
                let (x, y) = (px(x), px(y));
                let (dx, dy) = (px(r) - x, px(b) - y);
                let n = dx.abs().max(dy.abs());
                for i in 0..n {
                    let step = |v: i32| (v as i64 * i as i64 / n as i64) as i32;
                    d.canvas
                        .set_pixel(x + step(dx), y + step(dy), Color::hex(pen));
                }
            }
        }
    }
}

use yarixos_w16::{ControlKind, Template};
struct Form {
    grid: WidgetId,
    output: WidgetId,
    chosen: u32,
    mono: bool,
    radios: Vec<(WidgetId, u16)>,
    cx: Context<u32>,
    fields: alloc::vec::Vec<WidgetId>,
    result: Option<u16>,
}
impl App for Form {
    type Msg = u32;
    fn update(&mut self, ui: &mut Ui<u32>, msg: u32) {
        if self.grid != WidgetId::NONE {
            match msg {
                65537..=65539 => {
                    if msg != 65537 {
                        self.mono = msg == 65539;
                    }
                    self.paint_grid(ui);
                    return;
                }
                0x80000000..=u32::MAX => {
                    let r = ui.rect(self.grid);
                    let col = ((msg & 65535) as i32 * 24 / r.w.max(1)).min(23);
                    let row = (((msg >> 16) & 32767) as i32 * 8 / r.h.max(1)).min(7);
                    self.chosen = (row * 24 + col).min(190) as u32;
                    self.paint_grid(ui);
                    return;
                }
                103 => {
                    let mut text = String::from(ui.text(self.output));
                    if text.len() < 1024 {
                        text.push(grid_char(self.chosen));
                        ui.set_text(self.output, &text);
                    }
                    return;
                }
                102 => {
                    let text = String::from(ui.text(self.output));
                    if !text.is_empty() {
                        ui.request(Request::SetClipboard(text));
                    }
                    return;
                }
                _ => {}
            }
        }
        if msg == 65536 {
            if let Some(&(id, group)) = self.radios.iter().find(|(id, _)| Some(*id) == ui.focused())
            {
                for &(other, g) in &self.radios {
                    if g == group && other != id {
                        ui.set_selected(other, None);
                    }
                }
            }
            return;
        }
        self.result = Some(msg as u16);
        self.cx.quit(0);
    }
}
// The custom character-grid class has no equivalent built-in control.
// Offer the printable Latin-1 repertoire using the desktop's installed fonts.
fn grid_char(i: u32) -> char {
    char::from_u32(i + if i < 95 { 32 } else { 65 }).unwrap_or(' ')
}
impl Form {
    fn paint_grid(&self, ui: &mut Ui<u32>) {
        let bounds = ui.rect(self.grid);
        ui.draw_canvas(self.grid, |d| {
            let face = if self.mono {
                d.theme.fonts.mono
            } else {
                d.theme.fonts.ui
            };
            let black = Color::hex(0);
            let white = Color::hex(0xffffff);
            d.canvas.clear(white);
            for i in 0..191 {
                let x = i % 24;
                let y = i / 24;
                let cell = Rect::new(
                    x * bounds.w / 24,
                    y * bounds.h / 8,
                    (x + 1) * bounds.w / 24 - x * bounds.w / 24,
                    (y + 1) * bounds.h / 8 - y * bounds.h / 8,
                );
                let picked = i as u32 == self.chosen;
                if picked {
                    d.canvas.fill_rect(cell, Color::hex(0x000080));
                }
                d.canvas.stroke_rect(cell, 1, Color::hex(0xc0c0c0));
                let font = TextStyle::new(
                    face,
                    cell.h as f32 * 0.7,
                    if picked { white } else { black },
                );
                let mut buf = [0; 4];
                let s = grid_char(i as u32).encode_utf8(&mut buf);
                draw_text(
                    &mut d.canvas,
                    d.glyphs,
                    &font,
                    Point::new(
                        cell.x + (cell.w - yarixos_gfx::measure(&font, s) as i32) / 2,
                        cell.y + cell.h * 3 / 4,
                    ),
                    s,
                );
            }
        });
    }
}
pub fn modal(template: &mut Template, classic: bool) -> Result<u16, Error> {
    let dx = |v: u16| i32::from(v.min(2048)) * 2;
    let dy = |v: u16| i32::from(v.min(2048)) * 2;
    let opts = WindowOptions::new(
        &template.title,
        dx(template.size.0).clamp(220, 760) as u32,
        dy(template.size.1).clamp(100, 540) as u32,
    );
    let mut window = WindowSession::open(&opts, |ui, cx| {
        style(ui, classic, false);
        let mut fields = Vec::new();
        let mut grid = WidgetId::NONE;
        let mut output = WidgetId::NONE;
        let mut radios = Vec::new();
        let mut focus = WidgetId::NONE;
        let mut enter = None;
        let mut buttons = Vec::new();
        let initial = template.focus_index();
        ui.build(|b| {
            b.scroll().fill().children(|b| {
                b.stack()
                    .width(dx(template.size.0))
                    .height(dy(template.size.1))
                    .children(|b| {
                        for (i, c) in template.controls.iter().enumerate() {
                            if !c.visible {
                                fields.push(WidgetId::NONE);
                                continue;
                            }
                            let mut widget = WidgetId::NONE;
                            let label = c.text.replace('&', "");
                            let [x, y, w, h] = c.rect;
                            b.column()
                                .width(dx(x) + dx(w))
                                .height(dy(y) + dy(h))
                                .insets(Insets::new(dx(x), dy(y), 0, 0))
                                .children(|b| match c.kind {
                                    ControlKind::Directory => {
                                        let items = c.text.lines().map(ListItem::new).collect();
                                        b.list(VecModel { items })
                                            .fill()
                                            .enabled(c.enabled)
                                            .bind(&mut widget);
                                    }
                                    ControlKind::Radio => {
                                        b.radio(&[&label], c.checked.then_some(0))
                                            .enabled(c.enabled)
                                            .on_select(|_| 65536)
                                            .bind(&mut widget);
                                        radios.push((widget, c.group));
                                    }
                                    ControlKind::Label => {
                                        if template.character_grid && c.id == 105 {
                                            b.dropdown(&["System", "Monospace"], 0)
                                                .on_select(|i| 65538 + i as u32)
                                                .bind(&mut widget);
                                        } else if template.title == "Default Serial Port"
                                            && c.id == 61
                                        {
                                            b.label("No COM ports").bind(&mut widget);
                                        } else {
                                            b.label(&label).bind(&mut widget);
                                        }
                                    }
                                    ControlKind::Edit => {
                                        b.text_field(&c.text).enabled(c.enabled).bind(&mut widget);
                                    }
                                    ControlKind::Check => {
                                        b.checkbox(&label, c.checked)
                                            .enabled(c.enabled)
                                            .bind(&mut widget);
                                    }
                                    ControlKind::Button => {
                                        b.button(&label)
                                            .enabled(c.enabled)
                                            .on_click(c.id as u32)
                                            .bind(&mut widget);
                                        if c.enabled && (c.default || c.id == 1 && enter.is_none())
                                        {
                                            enter = Some(c.id as u32);
                                        }
                                    }
                                });
                            if template.character_grid && c.id == 104 {
                                output = widget;
                            }
                            if Some(i) == initial {
                                focus = widget
                            }
                            if c.enabled && c.kind == ControlKind::Button {
                                buttons.push((widget, c.id as u32))
                            }
                            fields.push(widget);
                        }
                        if template.character_grid {
                            let w = dx(296);
                            let h = dy(90);
                            b.column()
                                .width(w + 8)
                                .height(h + 44)
                                .insets(Insets::new(8, 44, 0, 0))
                                .children(|b| {
                                    b.canvas(Color::hex(0xffffff))
                                        .width(w)
                                        .height(h)
                                        .on_event(|event| match event {
                                            CanvasEvent::PointerDown { pos, .. } => {
                                                0x80000000
                                                    | ((pos.y.clamp(0, 32767) as u32) << 16)
                                                    | pos.x.clamp(0, 65535) as u32
                                            }
                                            CanvasEvent::Resized(_) => 65537,
                                            _ => 65536,
                                        })
                                        .bind(&mut grid);
                                });
                        }
                    });
            });
        });
        if focus != WidgetId::NONE {
            ui.focus(focus);
        }
        for (c, &field) in template.controls.iter().zip(&fields) {
            if field == WidgetId::NONE {
                continue;
            }
            if c.kind == ControlKind::Directory {
                ui.set_selected(field, c.selection.map(|s| s.0 as usize));
            } else if let Some((a, b)) = c.selection {
                let n = c.text.len();
                ui.select_text(field, (a as usize).min(n)..(b as usize).min(n));
            }
        }
        ui.on_close_requested(2);
        ui.on_key(move |key, _, focused| match key {
            Key::Escape => Some(2),
            Key::Enter => buttons
                .iter()
                .find(|(id, _)| Some(*id) == focused)
                .map(|(_, v)| *v)
                .or(enter),
            _ => None,
        });
        Form {
            grid,
            output,
            chosen: 33,
            mono: false,
            radios,
            cx: cx.clone(),
            fields,
            result: None,
        }
    })
    .map_err(|_| Error::UnsupportedDialog)?;
    if template.character_grid {
        let (ui, form) = window.parts();
        form.paint_grid(ui);
    }
    window
        .pump(None, |_| false)
        .map_err(|_| Error::UnsupportedDialog)?;
    let (ui, form) = window.parts();
    template.focused = form
        .fields
        .iter()
        .position(|&id| id != WidgetId::NONE && Some(id) == ui.focused());
    for (c, &id) in template.controls.iter_mut().zip(&form.fields) {
        if id == WidgetId::NONE {
            continue;
        }
        match c.kind {
            ControlKind::Edit => {
                let s = ui.text(id);
                let mut n = s.len().min(c.limit);
                while !s.is_char_boundary(n) {
                    n -= 1;
                }
                c.text = s[..n].into();
            }
            ControlKind::Directory => c.selection = ui.selected(id).map(|n| (n as u16, n as u16)),
            ControlKind::Radio => c.checked = ui.selected(id).is_some(),
            ControlKind::Check => c.checked = ui.checked(id),
            _ => {}
        }
    }
    Ok(form.result.unwrap_or(2))
}
