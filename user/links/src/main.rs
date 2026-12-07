//! YarixOS terminal frontend for Links' upstream text formatter.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;
use links::{Document, LIMIT, Page, clean, load, render};
use vibe_rt::{
    posix::{Stdio, TerminalEvent},
    process,
    tty::{Control, Notice},
};
vibe_rt::entry!(main);
const USAGE: &str = "usage: links [-dump] [URL|FILE]\n";
type Result<T> = core::result::Result<T, String>;

fn interactive(io: &mut Stdio, ctl: &mut Control, mut page: Page) -> Result<()> {
    let (mut width, mut height) = (80usize, 24usize);
    let (mut selected, mut top) = (0usize, 0usize);
    let mut history: Vec<(Document, usize, usize)> = Vec::new();
    let mut message = String::new();
    let mut address: Option<Vec<u8>> = None;
    let mut escape = 0;
    let mut input = [0; 64];
    loop {
        let mut view = format!("\x1b[H\x1b[2J{}\r\n", page.doc.url);
        for line in page.text.lines().skip(top).take(height - 3) {
            let _ = write!(view, "{}\r\n", line);
        }
        let _ = write!(view, "\x1b[{};1H{}", height - 1, message);
        if let Some(input) = &address {
            let _ = write!(view, "Go to: {}", clean(&String::from_utf8_lossy(input)));
        } else if message.is_empty() {
            if let Some(link) = page.links.get(selected) {
                let _ = write!(view, "[{}] {}", link.number, link.url);
            }
        }
        let _ = write!(
            view,
            "\x1b[{height};1Hg: address  Tab: next  Enter: open  b: back  j/k: scroll  q: quit"
        );
        io.write(1, view.as_bytes())
            .map_err(|_| "terminal closed")?;
        match io
            .next_event(ctl, &mut input, None)
            .map_err(|_| "terminal input failed")?
        {
            TerminalEvent::Resize(s) => {
                let new_width = (s.cols as usize).clamp(10, 240);
                if new_width != width {
                    width = new_width;
                    page = render(page.doc, width)?;
                }
                height = (s.rows as usize).clamp(4, 200);
            }
            TerminalEvent::Closed | TerminalEvent::Interrupt => return Ok(()),
            TerminalEvent::Timeout => {}
            TerminalEvent::Input(n) => {
                for &byte in &input[..n] {
                    let mut destination = None;
                    let key = if let Some(input) = &mut address {
                        match byte {
                            27 | 3 => {
                                address = None;
                                continue;
                            }
                            8 | 127 => {
                                input.pop();
                                continue;
                            }
                            b'\r' | b'\n' => {
                                let Ok(url) = String::from_utf8(address.take().unwrap()) else {
                                    message = "invalid UTF-8 address".into();
                                    continue;
                                };
                                destination = Some(url);
                                b'\r'
                            }
                            32..=126 | 128..=255 => {
                                if input.len() < 2048 {
                                    input.push(byte);
                                }
                                continue;
                            }
                            _ => continue,
                        }
                    } else {
                        match (escape, byte) {
                            (_, 27) => {
                                escape = 1;
                                continue;
                            }
                            (1, b'[') => {
                                escape = 2;
                                continue;
                            }
                            (2, b'A') => b'p',
                            (2, b'B') => b'\t',
                            (2, b'D') => b'b',
                            (2, b'C') => b'\r',
                            (0, k) => k,
                            _ => 0,
                        }
                    };
                    escape = 0;
                    message.clear();
                    match key {
                        b'g' => address = Some(Vec::new()),
                        b'q' | 3 => return Ok(()),
                        b'\t' if !page.links.is_empty() => {
                            selected = (selected + 1) % page.links.len()
                        }
                        b'p' if !page.links.is_empty() => {
                            selected = (selected + page.links.len() - 1) % page.links.len()
                        }
                        b'j' | b' ' => {
                            top = (top + if key == b' ' { height - 3 } else { 1 })
                                .min(page.text.lines().count().saturating_sub(height - 3))
                        }
                        b'k' => top = top.saturating_sub(1),
                        b'b' => {
                            if let Some((doc, index, line)) = history.pop() {
                                match render(doc, width) {
                                    Ok(prev) => {
                                        page = prev;
                                        selected = index;
                                        top = line;
                                    }
                                    Err(e) => message = e,
                                }
                            }
                        }
                        b'\r' | b'\n' => {
                            if let Some(dst) = destination
                                .as_deref()
                                .or_else(|| page.links.get(selected).map(|link| link.url.as_str()))
                            {
                                match load(dst, width) {
                                    Ok(next) => {
                                        while history.len() >= 64
                                            || history
                                                .iter()
                                                .map(|(doc, _, _)| doc.body.len())
                                                .sum::<usize>()
                                                + page.doc.body.len()
                                                > 4 * LIMIT
                                        {
                                            history.remove(0);
                                        }
                                        history.push((page.doc, selected, top));
                                        page = next;
                                        selected = 0;
                                        top = 0
                                    }
                                    Err(e) => message = e,
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
fn run(io: &mut Stdio) -> Result<()> {
    let mut args = process::args().skip(1);
    let first = args.next().unwrap_or("/share/links/index.html");
    if first == "--help" {
        io.write(1, USAGE.as_bytes()).map_err(|_| "write failed")?;
        return Ok(());
    }
    let dump = first == "-dump";
    let target = if dump {
        args.next().unwrap_or("/share/links/index.html")
    } else {
        first
    };
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    let page = load(target, 80)?;
    if dump {
        io.write(1, page.text.as_bytes())
            .map_err(|_| "write failed")?;
        return Ok(());
    }
    let mut ctl =
        Control::from_startup().ok_or("interactive mode requires a terminal; use -dump")?;
    ctl.send(Notice::CatchInterrupt(true))
        .map_err(|_| "terminal closed")?;
    io.write(1, b"\x1b[?1049h\x1b[?25l")
        .map_err(|_| "terminal closed")?;
    let result = interactive(io, &mut ctl, page);
    let _ = io.write(1, b"\x1b[0m\x1b[?25h\x1b[?1049l");
    result
}
fn main() -> i32 {
    let Ok(mut io) = Stdio::from_startup() else {
        return 1;
    };
    if let Err(e) = run(&mut io) {
        let _ = io.write(2, format!("links: {e}\n").as_bytes());
        return 1;
    }
    0
}
