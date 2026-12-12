//! YarixOS terminal port of Directory Navigator's list viewport and classic game.
#![no_std]
#![no_main]
extern crate alloc;
use core::time::Duration;
use directory_navigator::{
    panel_layout::{PanelGeometry, PanelLayout},
    presentation::layout::Rect,
    tetris as game,
};
use turbo_vision::{
    core::{draw::DrawBuffer, palette::Attr},
    list_viewer::ListViewerState,
};

use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;
use game::Game;
use yarixos_rt::{
    Error, Result, env, fs,
    posix::{STDERR, STDIN, STDOUT, Stdio, TerminalEvent},
    process::Command,
    time::Instant,
    tty::{Control, Notice},
};

yarixos_rt::entry!(main);

struct Pane {
    path: String,
    entries: Vec<fs::DirEntry>,
    list: ListViewerState,
    free_bytes: Option<u64>,
}
impl Pane {
    fn open(path: String) -> Result<Self> {
        let mut entries = fs::read_dir(&path)?.collect::<Result<Vec<_>>>()?;
        entries.sort_by(|a, b| {
            b.is_dir()
                .cmp(&a.is_dir())
                .then_with(|| a.name.cmp(&b.name))
        });
        let count = entries.len() + usize::from(path != "/");
        let free_bytes = fs::statfs(&path).ok().map(|stats| stats.avail_bytes());
        Ok(Self {
            free_bytes,
            path,
            entries,
            list: ListViewerState::with_range(count),
        })
    }
    fn draw(&mut self, f: &mut String, x: usize, width: usize, rows: usize, active: bool) {
        let (tl, tr, bl, br, h, v) = if active {
            ('╔', '╗', '╚', '╝', '═', '║')
        } else {
            ('┌', '┐', '└', '┘', '─', '│')
        };
        let frame_style = if active { DIRECTORY } else { PANEL };
        let rule: String = core::iter::repeat_n(h, width - 2).collect();
        at(f, x, 1, frame_style);
        write!(f, "{tl}{rule}{tr}").unwrap();
        at(f, x + 1, 1, if active { TITLE } else { frame_style });
        let title = format!(" {} ", self.path);
        field(f, &title, title.chars().count().min(width - 2));
        for y in 2..rows - 2 {
            at(f, x, y, frame_style);
            f.push(v);
            at(f, x + width - 1, y, frame_style);
            f.push(v);
        }
        at(f, x, rows - 2, frame_style);
        write!(f, "{bl}{rule}{br}").unwrap();
        let bounds = Rect::new((x + 1) as u16, 2, (width - 2) as u16, (rows - 4) as u16);
        let g = PanelGeometry::new(bounds, PanelLayout::Brief);
        if let Some(i) = self.list.focused {
            self.list.focus_item(i, g.capacity());
        }
        for col in &g.columns {
            at(f, col.x.into(), g.header.y.into(), HEADER);
            field(f, " Name", col.width.into());
        }
        for d in &g.dividers {
            for y in d.y..d.bottom() {
                at(f, d.x.into(), y.into(), frame_style);
                f.push('│');
            }
        }
        for slot in 0..g.capacity() {
            let idx = self.list.top_item + slot;
            let r = g.entry_rect(idx, self.list.top_item).unwrap();
            let entry = idx
                .checked_sub(self.parent_row())
                .and_then(|i| self.entries.get(i));
            let style = if active && Some(idx) == self.list.focused {
                CURSOR
            } else if idx < self.parent_row() || entry.is_some_and(|e| e.is_dir()) {
                DIRECTORY
            } else {
                PANEL
            };
            at(f, r.x.into(), r.y.into(), style);
            field(
                f,
                entry.map_or(if idx < self.parent_row() { ".." } else { "" }, |e| {
                    e.name.as_str()
                }),
                r.width.into(),
            );
        }
        let bar = g.scrollbar;
        let thumb = g.scroll_thumb(self.list.focused.unwrap_or(0), self.list.range);
        for y in bar.y..bar.bottom() {
            at(f, bar.x.into(), y.into(), BAR);
            f.push(if y == bar.y {
                '▲'
            } else if y + 1 == bar.bottom() {
                '▼'
            } else if thumb.is_some_and(|t| t.y == y) {
                '█'
            } else {
                '░'
            });
        }
        at(f, bounds.x.into(), g.separator.y.into(), frame_style);
        f.push_str(&rule);
        let detail = self
            .list
            .focused
            .map(|idx| {
                if idx < self.parent_row() {
                    return String::from(" ..  <DIR>");
                }
                let e = &self.entries[idx - self.parent_row()];
                if e.is_dir() {
                    format!(" {}  <DIR>", e.name)
                } else {
                    format!(" {}  {} bytes", e.name, e.size)
                }
            })
            .unwrap_or_default();
        at(f, bounds.x.into(), g.detail.y.into(), DETAIL);
        field(f, &detail, width - 2);
        at(f, bounds.x.into(), g.totals.y.into(), PANEL);
        field(f, &format!(" {} entries", self.entries.len()), width - 2);
        at(f, bounds.x.into(), g.space.y.into(), PANEL);
        let space = self
            .free_bytes
            .map(|b| format!(" {} KiB free", b / 1024))
            .unwrap_or_default();
        field(f, &space, width - 2);
    }
    fn parent_row(&self) -> usize {
        usize::from(self.path != "/")
    }
    fn enter(&mut self) -> Result<Option<String>> {
        let Some(cursor) = self.list.focused else {
            return Ok(None);
        };
        let dest = if self.parent_row() == 1 && cursor == 0 {
            fs::path::parent(&self.path).unwrap_or("/").into()
        } else {
            let entry = &self.entries[cursor - self.parent_row()];
            let path = fs::path::join(&self.path, &entry.name);
            if entry.is_dir() && entry.name.ends_with(".app") {
                yarixos_rt::bundle::Bundle::load(&path)?.launch()?;
                return Ok(Some(format!("Opened {}", entry.name)));
            }
            if !entry.is_dir() {
                let file = fs::File::open(&path)?;
                let mut magic = [0; 4];
                if entry.size < 4 || {
                    file.read_exact(&mut magic)?;
                    magic != *b"\x7fELF"
                } {
                    return Ok(Some(format!("{} is not an application", entry.name)));
                }
                // Desktop apps create their own windows. Other programs get a terminal
                // session of their own so DN keeps its input stream and pane selection.
                if path == "/bin/calc" {
                    yarixos_rt::bundle::Bundle::load("/Applications/Calculator.app")?.launch()?;
                    return Ok(Some(format!("Opened {}", entry.name)));
                }
                let apps = yarixos_wm::apps::parse(&fs::read_to_string("/etc/apps.conf")?);
                let desktop = apps
                    .entries
                    .iter()
                    .any(|app| app.command.split_whitespace().next() == Some(path.as_str()));
                let command = if desktop {
                    Command::new(&path)
                } else {
                    Command::new("/bin/terminal").arg(&path)
                };
                command.current_dir(&self.path).spawn()?;
                return Ok(Some(format!("Opened {}", entry.name)));
            }
            path
        };
        *self = Self::open(dest)?;
        Ok(None)
    }
}

struct Navigator {
    panes: [Pane; 2],
    active: usize,
    game: Option<Game>,
    cols: usize,
    rows: usize,
    notice: String,
}
fn field(frame: &mut String, value: &str, width: usize) {
    let mut row = DrawBuffer::new(width);
    let sanitized: String = value
        .chars()
        .map(|ch| if ch.is_control() { '?' } else { ch })
        .collect();
    row.move_str(0, &sanitized, Attr::from_u8(7));
    for cell in row.data {
        if cell.ch != '\0' {
            frame.push(cell.ch);
        }
    }
}
// DN 1.1.21 ClassicDn palette, using the upstream indexed VGA colors.
const PANEL: &str = "38;5;248;48;5;240";
const DIRECTORY: &str = "38;5;231;48;5;240";
const HEADER: &str = "38;5;227;48;5;240";
const DETAIL: &str = "38;5;87;48;5;240";
const CURSOR: &str = "38;5;16;48;5;37";
const TITLE: &str = "38;5;231;48;5;37";
const BAR: &str = "38;5;16;48;5;248";
const BAR_KEY: &str = "38;5;124;48;5;248";
fn at(frame: &mut String, x: usize, y: usize, style: &str) {
    write!(frame, "\x1b[{};{}H\x1b[{}m", y + 1, x + 1, style).unwrap();
}
impl Navigator {
    fn list_rows(&self) -> usize {
        self.rows.saturating_sub(9).max(1)
    }
    fn draw(&mut self, out: &mut Stdio) -> Result<()> {
        let mut f = String::from("\x1b[0m\x1b[2J\x1b[H");
        if self.cols < 48 || self.rows < game::HEIGHT + 3 {
            field(&mut f, "Enlarge terminal to 48 x 22", self.cols);
        } else if let Some(g) = &self.game {
            write!(
                f,
                "DN Tetris   Score {}   Lines {}   Level {}",
                g.score, g.lines, g.level
            )
            .unwrap();
            let mut board = g.board;
            if !g.over {
                for (x, y) in g.piece.positions() {
                    if y >= 0 {
                        board[y as usize][x as usize] = game::Figure::color(g.piece.kind);
                    }
                }
            }
            for (row, line) in board.iter().enumerate() {
                write!(f, "\x1b[{};1H|", row + 2).unwrap();
                for &color in line {
                    if color == 0 {
                        f.push_str("  ");
                    } else {
                        write!(f, "\x1b[{}m[]\x1b[0m", 31 + color % 7).unwrap();
                    }
                }
                f.push('|');
            }
            write!(f, "\x1b[{};1H", game::HEIGHT + 2).unwrap();
            field(
                &mut f,
                if g.over {
                    "Game over   N: new game   Q: panels"
                } else if g.paused {
                    "Paused   P: resume   Q: panels"
                } else {
                    "Arrows: move/rotate   Space: drop   P: pause   Q: panels"
                },
                self.cols,
            );
        } else {
            at(&mut f, 0, 0, BAR);
            field(&mut f, " Directory Navigator", self.cols);
            let half = self.cols / 2;
            for (n, pane) in self.panes.iter_mut().enumerate() {
                let x = n * half;
                let width = if n == 0 { half } else { self.cols - half };
                pane.draw(&mut f, x, width, self.rows, n == self.active);
            }
            at(&mut f, 0, self.rows - 1, CURSOR);
            if self.notice.is_empty() {
                for (i, (key, action)) in [
                    ("Tab", "Pane"),
                    ("Enter", "Open"),
                    ("T", "Tetris"),
                    ("Q", "Quit"),
                ]
                .iter()
                .enumerate()
                {
                    let width = (i + 1) * self.cols / 4 - i * self.cols / 4;
                    write!(f, "\x1b[{BAR_KEY}m").unwrap();
                    f.push_str(key);
                    write!(f, " \x1b[{BAR}m").unwrap();
                    field(&mut f, action, width - key.len() - 1);
                }
            } else {
                field(&mut f, &self.notice, self.cols);
            }
        }
        out.write(STDOUT, f.as_bytes()).map(|_| ())
    }
    fn key(&mut self, key: Key, now: Duration) -> bool {
        self.notice.clear();
        if let Some(g) = &mut self.game {
            match key {
                Key::Left => {
                    g.translate(-1, 0);
                }
                Key::Right => {
                    g.translate(1, 0);
                }
                Key::Up => g.rotate(),
                Key::Down => g.fall(now),
                Key::Byte(b' ') => g.drop(now),
                Key::Byte(b'p') => {
                    g.paused = !g.paused;
                    g.resume_clock(now);
                }
                Key::Byte(b'n') => g.restart(now),
                Key::Byte(b'q') => self.game = None,
                _ => {}
            }
        } else {
            let rows = self.list_rows();
            let p = &mut self.panes[self.active];
            match key {
                Key::Byte(b'\t') => self.active ^= 1,
                Key::Up => p.list.focus_prev(rows * 3),
                Key::Down => p.list.focus_next(rows * 3),
                Key::Left | Key::Right => {
                    if let Some(i) = p.list.focused {
                        let target = if matches!(key, Key::Left) {
                            i.saturating_sub(rows)
                        } else {
                            (i + rows).min(p.list.range - 1)
                        };
                        p.list.focus_item(target, rows * 3);
                    }
                }
                Key::Byte(b'\r' | b'\n') => {
                    self.notice = match p.enter() {
                        Ok(message) => message.unwrap_or_default(),
                        Err(e) => format!("Cannot open selection: {e:?}"),
                    };
                }
                Key::Byte(b'o') => {
                    if let Some(entry) = p.list.focused.and_then(|i| i.checked_sub(p.parent_row())).and_then(|i| p.entries.get(i))
                        && entry.is_dir() && entry.name.ends_with(".app") {
                        match Pane::open(fs::path::join(&p.path, &entry.name)) {
                            Ok(contents) => *p = contents,
                            Err(e) => self.notice = format!("Cannot browse package: {e:?}"),
                        }
                    }
                }
                Key::Byte(b't') => self.game = Some(Game::with_seed(now.as_nanos() as u64, now)),
                Key::Byte(b'q') => return false,
                _ => {}
            }
        }
        true
    }
}

#[derive(Clone, Copy)]
enum Key {
    Left,
    Right,
    Up,
    Down,
    Byte(u8),
}
#[derive(Default)]
enum Decoder {
    #[default]
    Plain,
    Escape,
    Csi,
}
impl Decoder {
    fn feed(&mut self, b: u8) -> Option<Key> {
        match self {
            Self::Plain if b == 27 => {
                *self = Self::Escape;
                None
            }
            Self::Plain => Some(Key::Byte(b.to_ascii_lowercase())),
            Self::Escape => {
                *self = if b == b'[' || b == b'O' {
                    Self::Csi
                } else {
                    Self::Plain
                };
                None
            }
            Self::Csi if (0x40..=0x7e).contains(&b) => {
                *self = Self::Plain;
                match b {
                    b'A' => Some(Key::Up),
                    b'B' => Some(Key::Down),
                    b'C' => Some(Key::Right),
                    b'D' => Some(Key::Left),
                    _ => None,
                }
            }
            Self::Csi => None,
        }
    }
}
fn now() -> Duration {
    Duration::from_nanos(Instant::now().as_nanos())
}
fn session(out: &mut Stdio, ctl: &mut Control) -> Result<()> {
    let mut app = Navigator {
        panes: [
            Pane::open(env::current_dir()).or_else(|_| Pane::open("/".into()))?,
            Pane::open("/bin".into())?,
        ],
        active: 0,
        game: None,
        cols: 80,
        rows: 24,
        notice: String::new(),
    };
    let mut decoder = Decoder::default();
    let mut dirty = true;
    loop {
        if let Some(g) = &mut app.game {
            dirty |= g.tick(now());
        }
        if dirty {
            app.draw(out)?;
            dirty = false;
        }
        let deadline = app
            .game
            .as_ref()
            .filter(|g| g.running())
            .map(|g| Instant::from_nanos(g.next_tick().as_nanos() as u64));
        let mut buf = [0; 256];
        match out.next_event(ctl, &mut buf, deadline)? {
            TerminalEvent::Closed | TerminalEvent::Interrupt => return Ok(()),
            TerminalEvent::Resize(s) => {
                app.cols = usize::from(s.cols);
                app.rows = usize::from(s.rows);
                dirty = true;
            }
            TerminalEvent::Input(n) => {
                for &b in &buf[..n] {
                    if let Some(k) = decoder.feed(b) {
                        if !app.key(k, now()) {
                            return Ok(());
                        }
                        dirty = true;
                    }
                }
            }
            TerminalEvent::Timeout => {}
        }
    }
}
fn run() -> Result<()> {
    let mut out = Stdio::from_startup()?;
    if !out.isatty(STDIN)? || !out.isatty(STDOUT)? {
        out.write(STDERR, b"dn requires terminal input and output\n")?;
        return Err(Error::INVALID);
    }
    let mut ctl = Control::from_startup().ok_or(Error::INVALID)?;
    ctl.send(Notice::CatchInterrupt(true))?;
    out.write(STDOUT, b"\x1b[?1049h\x1b[?25l")?;
    let result = session(&mut out, &mut ctl);
    let restore = out.write(STDOUT, b"\x1b[0m\x1b[?25h\x1b[?1049l");
    result.and(restore.map(|_| ()))
}
fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(e) => {
            yarixos_rt::println!("dn: {:?}", e);
            1
        }
    }
}
