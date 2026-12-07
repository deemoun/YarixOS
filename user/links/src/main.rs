//! YarixOS terminal frontend for Links' upstream text formatter.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::{fmt::Write, time::Duration};
use vibe_http::{
    http::{self, Options, Request},
    url::Url,
};
use vibe_rt::tls::HttpsConnector;
use vibe_rt::{
    env, fs,
    posix::{Stdio, TerminalEvent},
    process::{self, Command},
    session,
    time::Instant,
    tty::{Control, Notice},
};
vibe_rt::entry!(main);

const LIMIT: usize = 1 << 20;
const USAGE: &str = "usage: links [-dump] [URL|FILE]\n";
type Result<T> = core::result::Result<T, String>;

struct Document {
    url: String,
    body: Vec<u8>,
}
struct Page {
    doc: Document,
    text: String,
    links: Vec<(u32, String)>,
}
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}
fn load(target: &str, width: usize) -> Result<Page> {
    if target.chars().any(char::is_control) {
        return Err("invalid address".into());
    }
    let mut body = Vec::new();
    // Existing files take precedence over bare hostnames such as example.org.
    let authority = target.split(['/', '?', '#']).next().unwrap_or("");
    let bare_host = !target.contains("://")
        && !authority.starts_with('.')
        && (authority == "localhost" || authority.contains(['.', ':']))
        && !authority.to_ascii_lowercase().ends_with(".html")
        && !authority.to_ascii_lowercase().ends_with(".htm")
        && !fs::exists(target);
    let web_scheme = target.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    });
    let url = if web_scheme || bare_host {
        let req = Request::get(Url::parse(target).map_err(|_| "invalid HTTP URL")?);
        let options = Options {
            follow_redirects: true,
            ..Options::default()
        };
        let mut conn = HttpsConnector::new(Some(Instant::after(Duration::from_secs(30))));
        let mut reply = http::fetch(
            &mut conn,
            req,
            &options,
            "Links/2.25 (YarixOS)",
            &mut |_| {},
        )
        .map_err(|e| format!("fetch: {e:?}"))?;
        if reply.head.status >= 400 {
            return Err(format!("HTTP {}", reply.head.status));
        }
        body = reply
            .read_to_end(LIMIT)
            .map_err(|e| format!("reading HTTP body: {e:?}"))?;
        reply.url.to_string()
    } else {
        let path = target.strip_prefix("file://").unwrap_or(target);
        if path.contains("://") || (target.starts_with("file://") && !path.starts_with('/')) {
            return Err("unsupported URL".into());
        }
        let f = fs::File::open(path).map_err(|e| format!("open: {e:?}"))?;
        let mut buf = [0; 4096];
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("read: {e:?}"))?;
            if n == 0 {
                break;
            }
            if body.len() + n > LIMIT {
                return Err("document exceeds 1 MiB".into());
            }
            body.extend_from_slice(&buf[..n]);
        }
        format!("file://{}", env::absolute(path))
    };
    render(Document { url, body }, width)
}

fn render(doc: Document, width: usize) -> Result<Page> {
    let url = &doc.url;
    let result = session::capture(
        Command::new("/bin/links-render")
            .arg(url)
            .arg(&width.to_string()),
        &doc.body,
        2 * LIMIT,
        Some(Instant::after(Duration::from_secs(15))),
    )
    .map_err(|e| format!("renderer: {e:?}"))?;
    if result.code != 0 || result.truncated || result.timed_out {
        return Err(format!("renderer failed (status {})", result.code));
    }
    let (text, tail) = result.output.split_at(
        result
            .output
            .iter()
            .position(|&b| b == 0)
            .ok_or("invalid formatter output")?,
    );
    let text = clean(core::str::from_utf8(text).map_err(|_| "invalid rendered text")?);
    let mut fields = tail[1..].split(|b| *b == 0);
    let mut links = Vec::new();
    while let Some(n) = fields.next().filter(|n| !n.is_empty()) {
        let number = core::str::from_utf8(n)
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or("invalid link number")?;
        let dst = core::str::from_utf8(fields.next().ok_or("missing destination")?)
            .map_err(|_| "invalid destination")?;
        if dst.chars().any(char::is_control) {
            continue;
        }
        if (dst.starts_with("file:///") && url.starts_with("file:///"))
            || dst.starts_with("http://")
            || dst.starts_with("https://")
        {
            links.push((number, dst.into()));
        }
    }
    links.sort_by_key(|l| l.0);
    Ok(Page { doc, text, links })
}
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
            if let Some((n, dst)) = page.links.get(selected) {
                let _ = write!(view, "[{n}] {dst}");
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
                                .or_else(|| page.links.get(selected).map(|(_, url)| url.as_str()))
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
