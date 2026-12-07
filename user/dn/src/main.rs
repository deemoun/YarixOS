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
use vibe_rt::{
    Error, Result, env, fs,
    posix::{STDERR, STDIN, STDOUT, Stdio, TerminalEvent},
    time::Instant,
    tty::{Control, Notice},
};

vibe_rt::entry!(main);

struct Pane {
    path: String,
    entries: Vec<fs::DirEntry>,
    list: ListViewerState,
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
        Ok(Self {
            path,
            entries,
            list: ListViewerState::with_range(count),
        })
    }
    fn parent_row(&self) -> usize {
        usize::from(self.path != "/")
    }
    fn enter(&mut self) -> Result<()> {
        let Some(cursor) = self.list.focused else {
            return Ok(());
        };
        let dest = if self.parent_row() == 1 && cursor == 0 {
            fs::path::parent(&self.path).unwrap_or("/").into()
        } else if let Some(entry) = self
            .entries
            .get(cursor - self.parent_row())
            .filter(|e| e.is_dir())
        {
            fs::path::join(&self.path, &entry.name)
        } else {
            return Ok(());
        };
        *self = Self::open(dest)?;
        Ok(())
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
impl Navigator {
    fn list_rows(&self) -> usize {
        self.rows.saturating_sub(7).max(1)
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
            field(&mut f, "Directory Navigator", self.cols);
            let half = (self.cols / 2) as u16;
            for (n, p) in self.panes.iter_mut().enumerate() {
                let bounds = Rect::new(
                    n as u16 * half,
                    1,
                    half.saturating_sub(1),
                    self.rows.saturating_sub(2) as u16,
                );
                let geometry = PanelGeometry::new(bounds, PanelLayout::Details);
                if let Some(i) = p.list.focused {
                    p.list.focus_item(i, geometry.rows().max(1));
                }
                let at = |f: &mut String, r: Rect, selected: bool| {
                    write!(
                        f,
                        "\x1b[{};{}H\x1b[{}m",
                        r.y + 1,
                        r.x + 1,
                        if selected { "30;46" } else { "37;44" }
                    )
                    .unwrap();
                };
                at(&mut f, geometry.header, n == self.active);
                field(&mut f, &p.path, usize::from(geometry.header.width));
                for idx in p.list.top_item..p.list.top_item + geometry.capacity() {
                    let Some(r) = geometry.entry_rect(idx, p.list.top_item) else {
                        break;
                    };
                    at(&mut f, r, n == self.active && Some(idx) == p.list.focused);
                    if idx < p.parent_row() {
                        field(&mut f, "/..", r.width.into());
                    } else if let Some(e) = p.entries.get(idx - p.parent_row()) {
                        f.push(if e.is_dir() { '/' } else { ' ' });
                        field(&mut f, &e.name, usize::from(r.width.saturating_sub(1)));
                    } else {
                        field(&mut f, "", r.width.into());
                    }
                }
                at(&mut f, geometry.totals, false);
                field(
                    &mut f,
                    &format!("{} entries", p.entries.len()),
                    geometry.totals.width.into(),
                );
            }
            write!(f, "\x1b[0m\x1b[{};1H", self.rows).unwrap();
            field(
                &mut f,
                if self.notice.is_empty() {
                    "Tab: pane   Enter: open   T: Tetris   Q: quit"
                } else {
                    &self.notice
                },
                self.cols,
            );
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
                Key::Up => p.list.focus_prev(rows),
                Key::Down => p.list.focus_next(rows),
                Key::Byte(b'\r' | b'\n') => {
                    if let Err(e) = p.enter() {
                        self.notice = format!("Cannot open folder: {e:?}");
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
            vibe_rt::println!("dn: {:?}", e);
            1
        }
    }
}
