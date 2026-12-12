//! Shared local file, HTTP and HTTPS loading for Browser and YarixScript.
#![no_std]
extern crate alloc;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::time::Duration;
use yarixos_http::{
    http::{self, Options, Request},
    url::Url,
};
use yarixos_rt::{env, fs, time::Instant, tls::HttpsConnector};
pub const LIMIT: usize = 1 << 20;
type Result<T> = core::result::Result<T, String>;
pub struct Document {
    pub status: Option<u16>,
    pub requests: String,
    pub url: String,
    pub body: Vec<u8>,
}
/// Fetch a scripted navigation, retaining HTTP error pages and the redirect trace.
pub fn scripted(target: &str, post: Option<Vec<u8>>) -> Result<Document> {
    fetch(target, post, true, None)
}

/// Load a browser document.
pub fn document(target: &str) -> Result<Document> {
    fetch(target, None, false, None)
}

/// Browser subresources share a page deadline and cannot follow redirects.
pub fn resource(target: &str, deadline: Instant) -> Result<Vec<u8>> {
    fetch(target, None, false, Some(deadline)).map(|d| d.body)
}

fn fetch(
    target: &str,
    post: Option<Vec<u8>>,
    trace: bool,
    deadline: Option<Instant>,
) -> Result<Document> {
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
            follow_redirects: deadline.is_none(),
            ..Options::default()
        };
        let mut conn = HttpsConnector::new(Some(
            deadline.unwrap_or_else(|| Instant::after(Duration::from_secs(30))),
        ));
        let mut address = String::new();
        let mut method = String::new();
        let mut reply = http::fetch(
            &mut conn,
            req,
            &options,
            "YarixBrowser/0.2 (YarixOS)",
            &mut |event| {
                if trace {
                    match event {
                        http::Trace::Connecting(url) => address = url.to_string(),
                        http::Trace::RequestSent(bytes) => {
                            method = core::str::from_utf8(
                                bytes.split(|b| *b == b' ').next().unwrap_or_default(),
                            )
                            .unwrap_or("?")
                            .into();
                        }
                        http::Trace::Head(head) => {
                            if !requests.is_empty() {
                                requests.push('\n');
                            }
                            requests.push_str(&format!("{method} {address} -> {}", head.status));
                        }
                        http::Trace::Redirect(_) => {}
                    }
                }
            },
        )
        .map_err(|e| format!("fetch: {e:?}"))?;
        status = Some(reply.head.status);
        let error_status = if deadline.is_some() { 300 } else { 400 };
        if !trace && reply.head.status >= error_status {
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
    Ok(Document {
        url,
        body,
        status,
        requests,
    })
}
