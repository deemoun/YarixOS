//! Read-only MDI pane. Only the host sees the path backing drive C.
use super::*;
use alloc::format;
use yarixos_rt::{
    fs::{DirEntry, read_dir},
    time::Instant,
};

pub fn supported(id: u16) -> bool {
    matches!(id, 101 | 115 | 301 | 304 | 401 | 402 | 404..=407)
}
pub fn navigation(key: Key) -> bool {
    matches!(
        key,
        Key::Backspace
            | Key::Enter
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::F(5)
    )
}
pub struct Browser {
    cx: Context<Action>,
    root: String,
    path: String,
    loading: Option<String>,
    entries: Vec<DirEntry>,
    selected: usize,
    top: usize,
    click: Option<Instant>,
    sort: u16,
    details: bool,
    error: bool,
    truncated: bool,
}
const LIMIT: usize = 2048;
impl Browser {
    pub fn new(cx: Context<Action>, root: String) -> Self {
        let mut b = Self {
            cx,
            root,
            path: String::new(),
            loading: None,
            entries: Vec::new(),
            selected: 0,
            top: 0,
            click: None,
            sort: 404,
            details: true,
            error: false,
            truncated: false,
        };
        b.load(String::new());
        b
    }
    fn load(&mut self, path: String) {
        if self.loading.is_some() {
            return;
        }
        self.click = None;
        let full = format!("{}/{}", self.root.trim_end_matches('/'), path);
        self.error = full.len() > 1024
            || self
                .cx
                .background(
                    move || {
                        let mut list = Vec::new();
                        for item in read_dir(if full == "/" {
                            "/"
                        } else {
                            full.trim_end_matches('/')
                        })
                        .ok()?
                        .take(LIMIT + 1)
                        {
                            let e = item.ok()?;
                            if !e.name.is_empty()
                                && !matches!(e.name.as_str(), "." | "..")
                                && !e.name.contains(['/', char::from(92), ':'])
                                && !e.name.chars().any(char::is_control)
                                && (e.is_dir() || e.is_file())
                            {
                                list.push(e)
                            }
                        }
                        Some(list)
                    },
                    |r| Action::Listed(r.ok().flatten()),
                )
                .is_err();
        if !self.error {
            self.loading = Some(path)
        }
    }
    fn order(&mut self) {
        self.entries.sort_by(|a, b| {
            b.is_dir()
                .cmp(&a.is_dir())
                .then_with(|| match self.sort {
                    405 => a
                        .name
                        .rsplit_once('.')
                        .map(|v| v.1)
                        .cmp(&b.name.rsplit_once('.').map(|v| v.1)),
                    406 => b.size.cmp(&a.size),
                    407 => b.mtime.cmp(&a.mtime),
                    _ => core::cmp::Ordering::Equal,
                })
                .then_with(|| {
                    a.name
                        .bytes()
                        .map(|c| c.to_ascii_lowercase())
                        .cmp(b.name.bytes().map(|c| c.to_ascii_lowercase()))
                })
        });
        self.selected = 0;
        self.top = 0;
        self.click = None;
    }
    fn open(&mut self) {
        if let Some(e) = self.entries.get(self.selected)
            && e.is_dir()
        {
            self.load(if self.path.is_empty() {
                e.name.clone()
            } else {
                format!("{}/{}", self.path, e.name)
            })
        }
    }
    fn up(&mut self) {
        if !self.path.is_empty() {
            self.load(self.path.rsplit_once('/').map_or("", |v| v.0).into())
        }
    }
    pub fn handle(&mut self, ui: &mut Ui<Action>, area: WidgetId, a: &Action) -> bool {
        let scale = i32::from(ui.scale().percent());
        let px = |v: i32| (v * 100 / scale) as i16;
        let r = ui.rect(area);
        let (w, h) = (px(r.w), px(r.h));
        let rows = ((h - 66) / 20).max(1) as usize;
        let last = self.entries.len().saturating_sub(1);
        match a {
            Action::Listed(list) => {
                if let Some(path) = self.loading.take() {
                    if let Some(v) = list {
                        self.path = path;
                        self.truncated = v.len() > LIMIT;
                        self.entries = v.iter().take(LIMIT).cloned().collect();
                        self.order()
                    } else {
                        self.error = true
                    }
                }
            }
            Action::Command(115) => return false,
            Action::Command(id) => match id {
                101 | 301 => self.open(),
                304 => self.up(),
                401 | 402 => self.details = *id == 402,
                404..=407 => {
                    self.sort = *id;
                    self.order()
                }
                _ => {}
            },
            Action::Canvas(CanvasEvent::KeyDown { key, mods }) if !mods.alt => {
                self.click = None;
                match key {
                    Key::Enter => self.open(),
                    Key::Backspace => self.up(),
                    Key::F(5) => self.load(self.path.clone()),
                    Key::Home => self.selected = 0,
                    Key::End => self.selected = last,
                    Key::Up => self.selected = self.selected.saturating_sub(1),
                    Key::Down => self.selected += 1,
                    Key::PageUp => self.selected = self.selected.saturating_sub(rows),
                    Key::PageDown => self.selected += rows,
                    _ => return true,
                }
            }
            Action::Canvas(CanvasEvent::Scroll { dy, .. }) => {
                self.click = None;
                if *dy > 0 {
                    self.selected = self.selected.saturating_sub(3)
                } else {
                    self.selected += 3
                }
            }
            Action::Canvas(CanvasEvent::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            }) => {
                let (x, y) = (px(pos.x), px(pos.y));
                if y < 24 {
                    if x < 52 {
                        self.up()
                    } else if x < 130 {
                        self.load(self.path.clone())
                    }
                } else if y < 44 {
                    self.sort = if x < w - 112 { 404 } else { 406 };
                    self.order()
                } else if y < 44 + rows as i16 * 20 {
                    let i = self.top + ((y - 44) / 20) as usize;
                    if i < self.entries.len() {
                        if i == self.selected
                            && self.click.is_some_and(|t| t.elapsed().as_millis() < 550)
                        {
                            self.open();
                            self.click = None
                        } else {
                            self.selected = i;
                            self.click = Some(Instant::now())
                        }
                    }
                }
            }
            Action::Canvas(CanvasEvent::Resized(_)) => {}
            Action::Canvas(CanvasEvent::KeyDown { .. }) => return false,
            Action::Canvas(_) => return true,
            _ => return false,
        }
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        self.top = self
            .top
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(rows));
        const WHITE: u32 = 0xffffff;
        const FACE: u32 = 0xc0c0c0;
        const BLUE: u32 = 0x000080;
        let mut ops = alloc::vec![
            Draw::Rect(0, 0, w, h, 0, FACE),
            Draw::Rect(1, 44, w - 1, h - 21, 0, WHITE),
            Draw::Rect(1, 1, 51, 23, 0, FACE),
            Draw::Text(14, 4, "Up".into(), 14, 0),
            Draw::Rect(52, 1, 129, 23, 0, FACE),
            Draw::Text(62, 4, "Refresh".into(), 14, 0),
            Draw::Rect(130, 1, w - 1, 23, 0, BLUE),
            Draw::Text(
                136,
                4,
                format!("C:\\{}", self.path.replace('/', "\\")),
                14,
                WHITE
            ),
            Draw::Text(24, 26, "Name".into(), 14, 0)
        ];
        if self.details {
            ops.push(Draw::Text(w - 110, 26, "Size".into(), 14, 0))
        }
        for (row, e) in self.entries.iter().skip(self.top).take(rows).enumerate() {
            let y = 44 + row as i16 * 20;
            let sel = self.top + row == self.selected;
            let ink = if sel { WHITE } else { 0 };
            if sel {
                ops.push(Draw::Rect(2, y, w - 2, y + 20, BLUE, BLUE))
            }
            if e.is_dir() {
                ops.push(Draw::Rect(5, y + 4, 13, y + 9, 0, 0xffff00));
                ops.push(Draw::Rect(5, y + 6, 21, y + 17, 0, 0xffff00))
            } else {
                ops.push(Draw::Rect(8, y + 3, 18, y + 17, 0, WHITE))
            }
            let end = if self.details { w - 116 } else { w - 3 };
            ops.push(Draw::Clip(Some([24, y, end, y + 20])));
            ops.push(Draw::Text(25, y + 2, e.name.clone(), 14, ink));
            ops.push(Draw::Clip(None));
            if self.details {
                ops.push(Draw::Text(
                    w - 110,
                    y + 2,
                    if e.is_dir() {
                        "<DIR>".into()
                    } else {
                        format!("{}", e.size)
                    },
                    14,
                    ink,
                ))
            }
        }
        let status = if self.error {
            "Cannot read directory".into()
        } else if self.loading.is_some() {
            "Reading directory...".into()
        } else {
            format!(
                "{}{} items   Read only   {}",
                self.entries.len(),
                if self.truncated { "+" } else { "" },
                self.entries
                    .get(self.selected)
                    .map_or("", |e| e.name.as_str())
            )
        };
        ops.push(Draw::Text(6, h - 19, status, 14, 0));
        visual::draw(ui, area, &ops);
        true
    }
}
