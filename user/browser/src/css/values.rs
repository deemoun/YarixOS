use super::{Color, String, color, length};

pub(super) fn media(query: &str, width: i32) -> bool {
    let Some(test) = query
        .trim()
        .strip_prefix('(')
        .and_then(|q| q.strip_suffix(')'))
    else {
        return false;
    };
    let test = test.trim();
    if let Some(rest) = test.strip_prefix("width") {
        let rest = rest.trim_start();
        for op in [">=", "<=", ">", "<"] {
            if let Some(n) = rest.strip_prefix(op).and_then(|n| length(n.trim())) {
                let n = i32::from(n);
                return match op {
                    ">=" => width >= n,
                    "<=" => width <= n,
                    ">" => width > n,
                    _ => width < n,
                };
            }
        }
    }
    let Some((key, value)) = test.split_once(':') else {
        return false;
    };
    let Some(n) = length(value.trim()) else {
        return false;
    };
    match key.trim() {
        "min-width" => width >= n as i32,
        "max-width" => width <= n as i32,
        _ => false,
    }
}

// Bound expansion even for cyclic or exponentially nested custom properties.
pub(super) fn resolve(raw: &str, vars: &[(String, String)], width: i32) -> String {
    let mut s = String::from(raw);
    for _ in 0..16 {
        let Some(i) = s.rfind("var(") else { break };
        let Some((args, _)) = s[i + 4..].split_once(')') else {
            break;
        };
        let (key, fallback) = args.split_once(',').unwrap_or((args, ""));
        let value = vars
            .iter()
            .rev()
            .find(|(k, _)| k == key.trim())
            .map_or(fallback, |(_, v)| v.as_str());
        if s.len() + value.len() > 4096 {
            break;
        }
        s.replace_range(i..i + 5 + args.len(), &String::from(value));
    }
    for _ in 0..4 {
        let Some(i) = s.rfind("clamp(") else { break };
        let Some((args, _)) = s[i + 6..].split_once(')') else {
            break;
        };
        let mut parts = args.split(',').map(|arg| pixels(arg, width));
        let (Some(Some(lo)), Some(Some(mid)), Some(Some(hi)), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            break;
        };
        s.replace_range(
            i..i + 7 + args.len(),
            &alloc::format!("{}px", mid.min(hi).max(lo)),
        );
    }
    s
}

// Use a representative stop for gradients on the solid-fill renderer.
pub(super) fn background(v: &str, text: bool) -> Option<Color> {
    if !v.contains("gradient(") {
        return color(v);
    }
    let mut best = None;
    for (i, c) in v.char_indices() {
        let tail = &v[i..];
        let token = if c == '#' {
            &tail[..tail[1..].bytes().take_while(u8::is_ascii_hexdigit).count() + 1]
        } else if tail.starts_with("rgba(") || tail.starts_with("rgb(") {
            &tail[..=tail.find(')')?]
        } else {
            continue;
        };
        if let Some(col) = color(token) {
            if text && col != Color::hex(0xffffff) {
                return Some(col);
            }
            best = Some(col)
        }
    }
    best
}

pub(super) fn pixels(arg: &str, width: i32) -> Option<i16> {
    let v = arg.trim();
    if let Some(v) = v.strip_suffix("vw") {
        let n = v.parse::<f32>().ok()? * width as f32 / 100.;
        n.is_finite().then_some((n + 0.5).clamp(0., 4096.) as i16)
    } else {
        length(v)
    }
}
