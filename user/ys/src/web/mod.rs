//! Headless web automation. The isolated formatter supplies link labels and form controls.
use alloc::{format, string::String, vec::Vec};
use core::time::Duration;
use yarixos_rt::{process::Command, session, time::Instant};
use yarixos_webclient::{Document, LIMIT};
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

pub fn open_web(target: &str) -> Result<Page> {
    navigate(target, None)
}
fn navigate(target: &str, post: Option<Vec<u8>>) -> Result<Page> {
    let doc = yarixos_webclient::scripted(target, post)?;
    let url = &doc.url;
    let cmd = Command::new("/bin/links-render")
        .arg(url)
        .arg("80")
        .arg("--controls");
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
