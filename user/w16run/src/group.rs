//! Temporary, host-backed program group for MDI shells without GRP files.
use super::*;
use yarixos_gfx::{Color, Point, Rect, TextStyle, draw_text, measure};
use yarixos_rt::time::Instant;
use yarixos_w16::icon::{decode_icon, icon_offset};

fn icon(dir: &str, name: &str) -> Option<Vec<u32>> {
    let file = File::open(&alloc::format!("{}/{}", dir.trim_end_matches('/'), name)).ok()?;
    let mut prefix = alloc::vec![0;12288];
    let n = file.read_at(&mut prefix, 0).ok()?;
    let off = icon_offset(&prefix[..n])?;
    let mut data = [0; 744];
    if file.read_at(&mut data, off as u64).ok()? != data.len() {
        return None;
    }
    decode_icon(&data)
}

pub struct Group {
    run: u16,
    items: Vec<(String, Option<Vec<u32>>)>,
    selected: usize,
    click: Option<Instant>,
    columns: usize,
    rows: usize,
    first: usize,
}
impl Group {
    pub fn new(run: u16, dir: &str, names: &[String]) -> Self {
        let items = names.iter().map(|s| (s.clone(), icon(dir, s))).collect();
        Self {
            items,
            run,
            selected: 0,
            click: None,
            columns: 1,
            rows: 1,
            first: 0,
        }
    }
    pub fn event(
        &mut self,
        ui: &mut Ui<Action>,
        area: WidgetId,
        event: CanvasEvent,
    ) -> Option<Action> {
        let mut open = false;
        match event {
            CanvasEvent::Resized(_) => {}
            CanvasEvent::PointerDown {
                button: MouseButton::Left,
                pos,
                ..
            } => {
                let x = pos.x - 24;
                let y = pos.y - 50;
                if x < 0 || y < 0 {
                    return None;
                }
                let col = x as usize / 96;
                let row = y as usize / 72;
                let i = self.first + row * self.columns + col;
                if col >= self.columns || row >= self.rows || i >= self.items.len() {
                    return None;
                }
                open =
                    self.selected == i && self.click.is_some_and(|t| t.elapsed().as_millis() < 550);
                self.click = Some(Instant::now());
                self.selected = i;
            }
            CanvasEvent::KeyDown {
                key: Key::Char('r'),
                mods,
            } if mods.ctrl => return Some(Action::Command(self.run)),
            CanvasEvent::KeyDown { key, .. } => {
                self.click = None;
                match key {
                    Key::Enter => open = true,
                    Key::Right => self.selected += 1,
                    Key::Left => self.selected = self.selected.saturating_sub(1),
                    Key::Up => self.selected = self.selected.saturating_sub(self.columns),
                    Key::Down => self.selected += self.columns,
                    _ => return None,
                }
            }
            CanvasEvent::Scroll { dy, .. } => {
                if dy > 0 {
                    self.selected += self.columns
                } else {
                    self.selected = self.selected.saturating_sub(self.columns)
                }
            }
            _ => return None,
        }
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        self.paint(ui, area);
        if open {
            self.click = None;
            return Some(Action::Shortcut(
                self.run,
                self.items.get(self.selected)?.0.clone(),
            ));
        }
        None
    }
    pub fn paint(&mut self, ui: &mut Ui<Action>, area: WidgetId) {
        let rect = ui.rect(area);
        ui.draw_canvas(area, |d| {
            let c = &mut d.canvas;
            let w = rect.w;
            let h = rect.h;
            let black = Color::hex(0);
            let white = Color::hex(0xffffff);
            let blue = Color::hex(0x000080);
            let gray = Color::hex(0xc0c0c0);
            c.clear(Color::hex(0x808080));
            if w < 80 || h < 90 {
                return;
            }
            self.columns = ((w - 48) / 96).max(1) as usize;
            self.rows = ((h - 68) / 72).max(1) as usize;
            let row = self.selected / self.columns;
            self.first = (self.first / self.columns)
                .min(row)
                .max((row + 1).saturating_sub(self.rows))
                * self.columns;
            let height = (self
                .items
                .len()
                .div_ceil(self.columns)
                .max(1)
                .min(self.rows)
                * 72) as i32
                + 48;
            let frame = Rect::new(14, 14, w - 28, height);
            c.fill_rect(frame, gray);
            c.stroke_rect(frame, 1, black);
            let client = Rect::new(18, 18, w - 36, height - 8);
            c.fill_rect(client, white);
            c.stroke_rect(client, 1, black);
            c.fill_rect(Rect::new(19, 19, w - 38, 22), blue);
            c.fill_rect(Rect::new(19, 19, 22, 22), gray);
            c.fill_rect(Rect::new(23, 29, 14, 3), black);
            c.fill_rect(Rect::new(19, 41, w - 38, 1), black);
            let font = TextStyle::new(d.theme.fonts.ui, 15., white);
            draw_text(c, d.glyphs, &font, Point::new(w / 2 - 32, 35), "Programs");
            for (i, (name, pixels)) in self
                .items
                .iter()
                .enumerate()
                .skip(self.first)
                .take(self.rows * self.columns)
            {
                let x = 72 + ((i - self.first) % self.columns) as i32 * 96;
                let y = 54 + ((i - self.first) / self.columns) as i32 * 72;
                if let Some(p) = pixels {
                    for (j, v) in p.iter().enumerate() {
                        c.set_pixel(
                            x - 16 + (j % 32) as i32,
                            y + (j / 32) as i32,
                            Color::hex(*v),
                        );
                    }
                } else {
                    let r = Rect::new(x - 14, y + 2, 28, 26);
                    c.stroke_rect(r, 1, black);
                    c.fill_rect(Rect::new(x - 13, y + 3, 26, 5), blue);
                }
                let label = match name.to_ascii_uppercase().as_str() {
                    "NOTEPAD.EXE" => "Notepad",
                    "CLOCK.EXE" => "Clock",
                    "WINMINE.EXE" => "Minesweeper",
                    "WINFILE.EXE" => "File Manager",
                    "CALC.EXE" => "Calculator",
                    "PBRUSH.EXE" => "Paintbrush",
                    "SOUNDREC.EXE" => "Sound Recorder",
                    "MPLAYER.EXE" => "Media Player",
                    "CHARMAP.EXE" => "Character Map",
                    "CARDFILE.EXE" => "Cardfile",
                    "MSHEARTS.EXE" => "Hearts",
                    "SOL.EXE" => "Solitaire",
                    "WRITE.EXE" => "Write",
                    "TERMINAL.EXE" => "Terminal",
                    "CLIPBRD.EXE" => "Clipboard",
                    "PACKAGER.EXE" => "Packager",
                    "RECORDER.EXE" => "Recorder",
                    "WINHELP.EXE" => "Help",
                    "WINMETER.EXE" => "WinMeter",
                    _ => &name[..(name.len() - 4).min(10)],
                };
                let selected = i == self.selected;
                let mut style =
                    TextStyle::new(d.theme.fonts.ui, 14., if selected { white } else { black });
                if measure(&style, label) > 90. {
                    style =
                        TextStyle::new(d.theme.fonts.ui, 11., if selected { white } else { black });
                }
                let tw = measure(&style, label) as i32;
                if selected {
                    c.fill_rect(Rect::new(x - tw / 2 - 3, y + 35, tw + 6, 19), blue);
                }
                draw_text(c, d.glyphs, &style, Point::new(x - tw / 2, y + 49), label);
            }
        });
    }
}
