//! Shared document loading and rendering for Links and headless YarixScript pages.
#![no_std]
extern crate alloc;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::time::Duration;
use vibe_http::{
    http::{self, Options, Request},
    url::Url,
};
use vibe_rt::{env, fs, process::Command, session, time::Instant, tls::HttpsConnector};
pub const LIMIT: usize = 1 << 20;
type Result<T> = core::result::Result<T, String>;
pub struct Link {
    pub number: u32,
    pub url: String,
    pub label: String,
}
pub fn normalize(value: &str) -> String {
    let mut out = String::new();
    for word in value.split_whitespace() {
        if !out.is_empty() {
            out.push(' ')
        }
        out.push_str(word);
    }
    out
}
pub struct Document {
    pub status: Option<u16>,
    pub requests: String,
    pub url: String,
    pub body: Vec<u8>,
}
mod forms;
use forms::Control;
pub struct Page {
    controls: Vec<Control>,
    pub doc: Document,
    pub text: String,
    pub links: Vec<Link>,
}
pub fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}
pub fn load(target: &str, width: usize) -> Result<Page> {
    navigate(target, width, None, false)
}

pub fn open_web(target: &str) -> Result<Page> {
    navigate(target, 80, None, true)
}

fn navigate(target: &str, width: usize, post: Option<Vec<u8>>, controls: bool) -> Result<Page> {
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
    let mut status = None;
    let mut requests = String::new();
    let url = if web_scheme || bare_host {
        let url = Url::parse(target).map_err(|_| "invalid HTTP URL")?;
        let req = match post {
            Some(body) => Request::post(url, "application/x-www-form-urlencoded", body),
            None => Request::get(url),
        };
        let options = Options {
            follow_redirects: true,
            ..Options::default()
        };
        let mut conn = HttpsConnector::new(Some(Instant::after(Duration::from_secs(30))));
        let mut address = String::new();
        let mut method = String::new();
        let mut reply = http::fetch(
            &mut conn,
            req,
            &options,
            "Links/2.25 (YarixOS)",
            &mut |event| {
                if controls {
                    match event {
                        http::Trace::Connecting(url) => address = url.to_string(),
                        http::Trace::RequestSent(bytes) => {
                            method = core::str::from_utf8(bytes.split(|b| *b == b' ').next().unwrap_or_default())
                                .unwrap_or("?").into();
                        }
                        http::Trace::Head(head) => {
                            if !requests.is_empty() { requests.push('\n'); }
                            requests.push_str(&format!("{method} {address} -> {}", head.status));
                        }
                        http::Trace::Redirect(_) => {}
                    }
                }
            },
        )
        .map_err(|e| format!("fetch: {e:?}"))?;
        status = Some(reply.head.status);
        if !controls && reply.head.status >= 400 {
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
    render_with(Document { url, body, status, requests }, width, controls)
}

pub fn render(doc: Document, width: usize) -> Result<Page> {
    render_with(doc, width, false)
}
fn render_with(doc: Document, width: usize, controls: bool) -> Result<Page> {
    let url = &doc.url;
    let width = width.to_string();
    let mut cmd = Command::new("/bin/links-render").arg(url).arg(&width);
    if controls {
        cmd = cmd.arg("--controls")
    }
    let result = session::capture(
        cmd,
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
        let label = core::str::from_utf8(fields.next().ok_or("missing link label")?)
            .map_err(|_| "invalid link label")?;
        if dst.chars().any(char::is_control) {
            continue;
        }
        if (dst.starts_with("file:///") && url.starts_with("file:///"))
            || dst.starts_with("http://")
            || dst.starts_with("https://")
        {
            links.push(Link {
                number,
                url: dst.into(),
                label: normalize(label),
            });
        }
    }
    links.sort_by_key(|l| l.number);
    Ok(Page {
        doc,
        text,
        links,
        controls: forms::decode(fields)?,
    })
}
