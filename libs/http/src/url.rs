//! URLs (the subset HTTP clients need): `scheme://[user@]host[:port][/path][?query][#frag]`.

use alloc::format;
use alloc::string::{String, ToString};
use core::fmt;

/// Longest URL accepted.
pub const MAX_LEN: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    pub fn default_port(self) -> u16 {
        match self {
            Scheme::Http => 80,
            Scheme::Https => 443,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    TooLong,
    /// Not `http` or `https`.
    UnsupportedScheme,
    BadHost,
    BadPort,
    /// Invalid bracketed IPv6 address.
    Ipv6,
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UrlError::Empty => "empty URL",
            UrlError::TooLong => "URL too long",
            UrlError::UnsupportedScheme => "unsupported scheme (only http:// and https://)",
            UrlError::BadHost => "bad host name",
            UrlError::BadPort => "bad port",
            UrlError::Ipv6 => "invalid IPv6 address",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub scheme: Scheme,
    /// Lower-case host name or dotted IPv4 address.
    pub host: String,
    pub port: u16,
    /// Path and query, always starting with `/`.
    pub path: String,
}

fn valid_host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && l.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

impl Url {
    /// Parses an absolute URL. A missing scheme means `http://` (like curl).
    pub fn parse(s: &str) -> Result<Url, UrlError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(UrlError::Empty);
        }
        if s.len() > MAX_LEN {
            return Err(UrlError::TooLong);
        }
        let (scheme, rest) = match s.find("://") {
            Some(i) => {
                let sc = &s[..i];
                let scheme = if sc.eq_ignore_ascii_case("http") {
                    Scheme::Http
                } else if sc.eq_ignore_ascii_case("https") {
                    Scheme::Https
                } else {
                    return Err(UrlError::UnsupportedScheme);
                };
                (scheme, &s[i + 3..])
            }
            None => (Scheme::Http, s),
        };
        // Authority ends at the first '/', '?' or '#'.
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (auth, tail) = rest.split_at(end);
        let auth = match auth.rfind('@') {
            Some(i) => &auth[i + 1..],
            None => auth,
        };
        let (host, port_text) = if let Some(rest) = auth.strip_prefix('[') {
            let (literal, suffix) = rest.split_once(']').ok_or(UrlError::Ipv6)?;
            let address: core::net::Ipv6Addr = literal.parse().map_err(|_| UrlError::Ipv6)?;
            let port = if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').ok_or(UrlError::BadHost)?)
            };
            (address.to_string(), port)
        } else {
            let (raw, port) = auth
                .rsplit_once(':')
                .map_or((auth, None), |(h, p)| (h, Some(p)));
            let host = raw.trim_end_matches('.').to_ascii_lowercase();
            if !valid_host(&host) {
                return Err(UrlError::BadHost);
            }
            (host, port)
        };
        let port = match port_text {
            Some(p) if !p.is_empty() => {
                if p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(UrlError::BadPort);
                }
                p.parse::<u16>()
                    .ok()
                    .filter(|&port| port != 0)
                    .ok_or(UrlError::BadPort)?
            }
            _ => scheme.default_port(),
        };
        let tail = tail.split('#').next().unwrap_or("");
        let path = if tail.is_empty() {
            String::from("/")
        } else if tail.starts_with('?') {
            format!("/{tail}")
        } else {
            tail.to_string()
        };
        Ok(Url {
            scheme,
            host,
            port,
            path,
        })
    }

    /// The `Host:` header value (port only when not the default).
    pub fn host_header(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == self.scheme.default_port() {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// Resolves a `Location:` value against this URL (absolute, scheme-relative,
    /// absolute-path or relative-path references, RFC 3986 5.2 lite).
    pub fn join(&self, loc: &str) -> Result<Url, UrlError> {
        let loc = loc.trim();
        if loc.is_empty() {
            return Ok(self.clone());
        }
        if loc.len() > MAX_LEN {
            return Err(UrlError::TooLong);
        }
        if let Some(i) = loc.find("://")
            && !loc[..i].contains(['/', '?', '#'])
        {
            return Url::parse(loc);
        }
        if let Some(rest) = loc.strip_prefix("//") {
            return Url::parse(&format!("{}://{}", self.scheme.as_str(), rest));
        }
        let path = if loc.starts_with('/') {
            String::from(loc)
        } else if loc.starts_with('?') {
            let base = self.path.split('?').next().unwrap_or("/");
            format!("{base}{loc}")
        } else {
            let base = self.path.split('?').next().unwrap_or("/");
            let dir = &base[..base.rfind('/').map_or(0, |i| i + 1)];
            format!("{dir}{loc}")
        };
        let path = normalize(path.split('#').next().unwrap_or("/"));
        Ok(Url {
            scheme: self.scheme,
            host: self.host.clone(),
            port: self.port,
            path,
        })
    }

    /// Last path segment (without the query), for saving to a file; `None` for a
    /// directory-like path.
    pub fn file_name(&self) -> Option<&str> {
        let p = self.path.split('?').next().unwrap_or("");
        let name = p.rsplit('/').next().unwrap_or("");
        (!name.is_empty() && name != "." && name != "..").then_some(name)
    }
}

/// Removes `.` and `..` segments.
fn normalize(path: &str) -> String {
    let (p, q) = match path.find('?') {
        Some(i) => (&path[..i], &path[i..]),
        None => (path, ""),
    };
    let mut out: alloc::vec::Vec<&str> = alloc::vec::Vec::new();
    let trailing = p.ends_with('/') || p.ends_with("/.") || p.ends_with("/..");
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    let mut s = String::from("/");
    s.push_str(&out.join("/"));
    if trailing && !s.ends_with('/') {
        s.push('/');
    }
    s.push_str(q);
    s
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}://{}{}",
            self.scheme.as_str(),
            self.host_header(),
            self.path
        )
    }
}
