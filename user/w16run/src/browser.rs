//! Read-only MDI pane. Only the host sees the path backing drive C.
use super::*;
use alloc::format;
use yarixos_rt::{
    fs::{DirEntry, read_dir},
    time::Instant,
};

pub fn supported(id: u16) -> bool {
    matches!(id, 101 | 110 | 115 | 301 | 304 | 401 | 402 | 404..=407 | 1101..=1104 | 1106)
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
use yarixos_w16::mdi::Layout;
pub struct Browser {
    panes: Vec<Pane>,
    active: usize,
    layout: Layout,
    seq: u32,
    properties: Option<(u32, String)>,
}
struct Pane {
    id: u32,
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
    opening: bool,
    open_failed: bool,
    truncated: bool,
}
const LIMIT: usize = 2048;
impl Pane {
    fn new(cx: Context<Action>, root: String, id: u32, path: String) -> Self {
        let mut b = Self {
            id,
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
            opening: false,
            open_failed: false,
            truncated: false,
        };
        b.load(path);
        b
    }
    fn load(&mut self, path: String) {
        if self.loading.is_some() {
            return;
        }
        self.click = None;
        self.open_failed = false;
        let full = format!("{}/{}", self.root.trim_end_matches('/'), path);
        let id = self.id;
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
                    move |r| Action::Listed(id, r.ok().flatten()),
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
    fn relative(&self, name: &str) -> String {
        if self.path.is_empty() {
            name.into()
        } else {
            format!("{}/{name}", self.path)
        }
    }
    fn path_for(&self, name: &str) -> String {
        format!(
            "{}/{}",
            self.root.trim_end_matches('/'),
            self.relative(name)
        )
    }
    fn open(&mut self) {
        if self.loading.is_some() || self.opening {
            return;
        }
        let Some(e) = self.entries.get(self.selected) else {
            return;
        };
        self.open_failed = false;
        if e.is_dir() {
            self.load(self.relative(&e.name));
            return;
        }
        let path = self.path_for(&e.name);
        let id = self.id;
        self.opening = self
            .cx
            .background(
                move || {
                    // The native opener sends MZ programs to DOSBox. Recognize NE
                    // applications first and pass the selected path as one argument.
                    if path
                        .rsplit_once('.')
                        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("exe"))
                    {
                        let file = File::open(&path)?;
                        let mut head = [0; 64];
                        if file.read_at(&mut head, 0)? == 64 && head.starts_with(b"MZ") {
                            let at = u32::from_le_bytes(head[60..].try_into().unwrap());
                            let mut sig = [0; 2];
                            if file.read_at(&mut sig, at as u64)? == 2 && sig == *b"NE" {
                                return process::Command::new("/bin/w16run")
                                    .args(["--probe", "--from-group", &path])
                                    .spawn()
                                    .map(|_| ());
                            }
                        }
                    }
                    yarixos_rt::opener::recognize(&path)?.open().map(|_| ())
                },
                move |r| Action::Opened(id, matches!(r, Ok(Ok(())))),
            )
            .is_ok();
        self.open_failed = !self.opening;
    }
    fn up(&mut self) {
        if !self.path.is_empty() {
            self.load(self.path.rsplit_once('/').map_or("", |v| v.0).into())
        }
    }
    fn handle(&mut self, a: &Action, [left, top, w, h]: [i16; 4], scale: i32) -> bool {
        let px = |v: i32| (v * 100 / scale) as i16;
        let rows = ((h - 66) / 20).max(1) as usize;
        let last = self.entries.len().saturating_sub(1);
        match a {
            Action::Opened(_, ok) => {
                self.opening = false;
                self.open_failed = !*ok;
            }
            Action::Listed(_, list) => {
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
                let (x, y) = (px(pos.x) - left, px(pos.y) - top);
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
        true
    }
    fn paint(&mut self, out: &mut Vec<Draw>, [x, y0, w, h]: [i16; 4], active: bool, multi: bool) {
        let rows = ((h - 66) / 20).max(1) as usize;
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        self.top = self
            .top
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(rows));
        const WHITE: u32 = 0xffffff;
        const FACE: u32 = 0xc0c0c0;
        let blue = if active { 0x000080 } else { 0x808080 };
        let mut ops = alloc::vec![
            Draw::Rect(0, 0, w, h, 0, FACE),
            Draw::Rect(1, 44, w - 1, h - 21, 0, WHITE),
            Draw::Rect(1, 1, 51, 23, 0, FACE),
            Draw::Text(14, 4, "Up".into(), 14, 0),
            Draw::Rect(52, 1, 129, 23, 0, FACE),
            Draw::Text(62, 4, "Refresh".into(), 14, 0),
            Draw::Rect(130, 1, w - 1, 23, 0, blue),
            Draw::Text(
                136,
                4,
                format!("C:\\{}", self.path.replace('/', "\\")),
                14,
                WHITE
            ),
            Draw::Text(24, 26, "Name".into(), 14, 0)
        ];
        if self.details && w > 225 {
            ops.push(Draw::Text(w - 110, 26, "Size".into(), 14, 0))
        }
        for (row, e) in self.entries.iter().skip(self.top).take(rows).enumerate() {
            let y = 44 + row as i16 * 20;
            let sel = self.top + row == self.selected;
            let ink = if sel { WHITE } else { 0 };
            if sel {
                ops.push(Draw::Rect(2, y, w - 2, y + 20, blue, blue))
            }
            if e.is_dir() {
                ops.push(Draw::Rect(5, y + 4, 13, y + 9, 0, 0xffff00));
                ops.push(Draw::Rect(5, y + 6, 21, y + 17, 0, 0xffff00))
            } else {
                ops.push(Draw::Rect(8, y + 3, 18, y + 17, 0, WHITE))
            }
            let end = if self.details && w > 225 {
                w - 116
            } else {
                w - 3
            };
            ops.push(Draw::Clip(Some([24, y, end, y + 20])));
            ops.push(Draw::Text(25, y + 2, e.name.clone(), 14, ink));
            ops.push(Draw::Clip(None));
            if self.details && w > 225 {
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
        let status = if self.opening {
            "Opening file...".into()
        } else if self.open_failed {
            "Cannot open file".into()
        } else if self.error {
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
        if multi {
            ops.push(Draw::Rect(w - 22, 1, w - 1, 23, 0, FACE));
            ops.push(Draw::Text(w - 16, 4, "x".into(), 14, 0))
        }
        let bounds = [x, y0, x + w, y0 + h];
        out.push(Draw::Clip(Some(bounds)));
        for mut op in ops {
            match &mut op {
                Draw::Rect(l, t, r, b, ..) => {
                    *l += x;
                    *r += x;
                    *t += y0;
                    *b += y0
                }
                Draw::Text(l, t, ..) => {
                    *l += x;
                    *t += y0
                }
                Draw::Clip(clip) => {
                    *clip = Some(clip.map_or(bounds, |[l, t, r, b]| {
                        [x + l, y0 + t, x + r.max(l), y0 + b.min(h)]
                    }))
                }
                _ => {}
            }
            out.push(op)
        }
        out.push(Draw::Clip(None));
    }
}

impl Browser {
    pub fn new(cx: Context<Action>, root: String) -> Self {
        Self {
            panes: alloc::vec![Pane::new(cx, root, 1, String::new())],
            active: 0,
            layout: Layout::Cascade,
            seq: 1,
            properties: None,
        }
    }
    fn close(&mut self) {
        if self.panes.len() > 1 {
            self.panes.remove(self.active);
            self.active = self.active.min(self.panes.len() - 1);
        }
    }
    fn properties(&mut self) {
        let pane = &self.panes[self.active];
        let Some(e) = pane.entries.get(pane.selected) else {
            return;
        };
        let name = e.name.clone();
        let size = e.size;
        let kind = if e.is_dir() { "Directory" } else { "File" };
        self.seq = self.seq.wrapping_add(1);
        let id = self.seq;
        let path = pane.path_for(&name);
        let title = format!("{kind}   {name}   {size} bytes");
        if e.is_dir()
            || size > 4 * 1024 * 1024
            || !matches!(
                name.rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_uppercase()
                    .as_str(),
                "EXE" | "DLL"
            )
        {
            self.properties = Some((id, title));
            return;
        }
        self.properties = Some((id, "Reading properties...".into()));
        if pane
            .cx
            .background(
                move || {
                    let f = File::open(&path).ok()?;
                    let mut b = alloc::vec![0;size as usize];
                    f.read_exact(&mut b).ok()?;
                    yarixos_w16::version::file_version(&b)
                },
                move |r| {
                    Action::Properties(
                        id,
                        match r.ok().flatten() {
                            Some([a, b, c, d]) => format!("{title}    Version {a}.{b}.{c}.{d}"),
                            None => format!("{title}    Version unavailable"),
                        },
                    )
                },
            )
            .is_err()
        {
            self.properties = Some((id, "Cannot read properties".into()))
        }
    }
    pub fn handle(&mut self, ui: &mut Ui<Action>, area: WidgetId, a: &Action) -> bool {
        let scale = i32::from(ui.scale().percent());
        let r = ui.rect(area);
        let (w, h) = (
            (r.w * 100 / scale).clamp(1, 8192) as i16,
            (r.h * 100 / scale).clamp(1, 8192) as i16,
        );
        let n = self.panes.len();
        let shortcut;
        let a = match a {
            Action::Canvas(CanvasEvent::KeyDown {
                key: Key::Char('n' | 'N'),
                mods,
            }) if mods.ctrl => {
                shortcut = Action::Command(1106);
                &shortcut
            }
            Action::Canvas(CanvasEvent::KeyDown {
                key: Key::Enter,
                mods,
            }) if mods.alt => {
                shortcut = Action::Command(110);
                &shortcut
            }
            _ => a,
        };
        let mut target = self.active;
        let mut delegate = false;
        if self.properties.is_some()
            && matches!(
                a,
                Action::Canvas(CanvasEvent::KeyDown { .. } | CanvasEvent::PointerDown { .. })
                    | Action::Command(_)
            )
        {
            self.properties = None;
        } else {
            match a {
                Action::Listed(id, _) | Action::Opened(id, _) => {
                    let Some(i) = self.panes.iter().position(|p| p.id == *id) else {
                        return true;
                    };
                    target = i;
                    delegate = true;
                }
                Action::Properties(id, text) => {
                    if self.properties.as_ref().is_some_and(|p| p.0 == *id) {
                        self.properties = Some((*id, text.clone()))
                    }
                }
                Action::Command(110) => self.properties(),
                Action::Command(1106) => {
                    if n < 4 {
                        let p = &self.panes[self.active];
                        self.seq = self.seq.wrapping_add(1);
                        self.panes.push(Pane::new(
                            p.cx.clone(),
                            p.root.clone(),
                            self.seq,
                            p.path.clone(),
                        ));
                        self.active = n;
                    }
                }
                Action::Command(1101) => self.layout = Layout::Cascade,
                Action::Command(1102) => self.layout = Layout::Vertical,
                Action::Command(1103) => self.layout = Layout::Horizontal,
                Action::Command(1104) => {
                    let p = &mut self.panes[self.active];
                    p.load(p.path.clone())
                }
                Action::Canvas(CanvasEvent::KeyDown { key, mods })
                    if mods.ctrl && matches!(key, Key::F(6) | Key::Tab) =>
                {
                    self.active = (self.active + if mods.shift { n - 1 } else { 1 }) % n;
                }
                Action::Canvas(CanvasEvent::KeyDown {
                    key: Key::F(4),
                    mods,
                }) if mods.ctrl => self.close(),
                Action::Canvas(CanvasEvent::KeyDown {
                    key: Key::F(4 | 5),
                    mods,
                }) if mods.shift => {
                    self.layout = if matches!(
                        a,
                        Action::Canvas(CanvasEvent::KeyDown { key: Key::F(4), .. })
                    ) {
                        Layout::Vertical
                    } else {
                        Layout::Cascade
                    };
                }
                Action::Canvas(CanvasEvent::PointerDown { pos, .. }) => {
                    let (x, y) = ((pos.x * 100 / scale) as i16, (pos.y * 100 / scale) as i16);
                    let Some(i) = core::iter::once(self.active)
                        .chain((0..n).rev())
                        .find(|&i| {
                            let [l, t, a, b] = self.layout.rect(i, n, w, h);
                            (l..l + a).contains(&x) && (t..t + b).contains(&y)
                        })
                    else {
                        return true;
                    };
                    self.active = i;
                    let [l, t, a, _] = self.layout.rect(i, n, w, h);
                    if n > 1 && x >= l + a - 22 && y < t + 24 {
                        self.close()
                    } else {
                        target = i;
                        delegate = true
                    }
                }
                _ => delegate = true,
            }
        }
        if delegate && !self.panes[target].handle(a, self.layout.rect(target, n, w, h), scale) {
            return false;
        }
        let mut ops = Vec::new();
        let n = self.panes.len();
        for i in (0..n)
            .filter(|&i| i != self.active)
            .chain(core::iter::once(self.active))
        {
            self.panes[i].paint(
                &mut ops,
                self.layout.rect(i, n, w, h),
                i == self.active,
                n > 1,
            );
        }
        if let Some((_, s)) = &self.properties {
            let y = h / 2;
            ops.push(Draw::Rect(10, y - 40, w - 10, y + 40, 0, 0xc0c0c0));
            ops.push(Draw::Rect(12, y - 38, w - 12, y - 16, 0x80, 0x80));
            ops.push(Draw::Text(18, y - 36, "Properties".into(), 14, 0xffffff));
            ops.push(Draw::Text(18, y - 12, s.clone(), 14, 0));
            ops.push(Draw::Text(18, y + 12, "Press Enter to close".into(), 14, 0));
        }
        visual::draw(ui, area, &ops);
        true
    }
}
