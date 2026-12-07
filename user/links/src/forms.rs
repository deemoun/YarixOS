//! Successful controls from the upstream Links formatter, in document order.
use super::{Page, Result, navigate};
use alloc::{format, string::String, vec::Vec};

pub(super) struct Control {
    form: i32,
    position: i32,
    kind: i32,
    method: i32,
    readonly: i32,
    state: i32,
    maximum: i32,
    action: String,
    name: String,
    value: String,
}

pub(super) fn decode<'a>(mut fields: impl Iterator<Item = &'a [u8]>) -> Result<Vec<Control>> {
    let mut out = Vec::new();
    while let Some(header) = fields.next().filter(|s| !s.is_empty()) {
        let header = core::str::from_utf8(header).map_err(|_| "invalid control header")?;
        let mut numbers = header.split_whitespace().map(str::parse::<i32>);
        let mut number = || {
            numbers
                .next()
                .and_then(|n| n.ok())
                .ok_or("invalid control number")
        };
        let mut field = || {
            fields
                .next()
                .and_then(|s| core::str::from_utf8(s).ok())
                .map(String::from)
                .ok_or("invalid control field")
        };
        out.push(Control {
            form: number()?,
            position: number()?,
            kind: number()?,
            method: number()?,
            readonly: number()?,
            state: number()?,
            maximum: number()?,
            action: field()?,
            name: field()?,
            value: field()?,
        })
    }
    out.sort_by_key(|c| c.position);
    Ok(out)
}

fn encode(value: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in value.bytes() {
        match byte {
            b' ' => out.push('+'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(byte as char)
            }
            b => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char)
            }
        }
    }
}

impl Page {
    pub fn fill(&mut self, name: &str, value: &str) -> Result<()> {
        let mut fields = self
            .controls
            .iter_mut()
            .filter(|c| matches!(c.kind, 1 | 2 | 4) && c.name == name);
        let field = fields
            .next()
            .ok_or_else(|| format!("{}: no text field named {name:?}", self.doc.url))?;
        if fields.next().is_some() {
            return Err(format!("multiple fields named {name:?}"));
        }
        if field.readonly != 0 {
            return Err(format!("field {name:?} is disabled or read-only"));
        }
        if field.maximum > 0 && value.chars().count() > field.maximum as usize {
            return Err(format!("field {name:?} exceeds maxlength"));
        }
        field.value = value.into();
        Ok(())
    }
    pub fn submit(&self, button: &str) -> Result<Page> {
        let mut buttons = self
            .controls
            .iter()
            .filter(|c| c.kind == 8 && c.value == button);
        let b = buttons
            .next()
            .ok_or_else(|| format!("{}: no submit button {button:?}", self.doc.url))?;
        if buttons.next().is_some() {
            return Err(format!("multiple submit buttons {button:?}"));
        }
        if b.readonly == 2 {
            return Err("submit button disabled".into());
        }
        if !(b.action.starts_with("http://") || b.action.starts_with("https://")) {
            return Err("form requires an HTTP(S) action".into());
        }
        let mut body = String::new();
        for c in self
            .controls
            .iter()
            .filter(|c| c.form == b.form && c.readonly != 2 && !c.name.is_empty())
        {
            match c.kind {
                1 | 2 | 4 | 7 | 11 => {}
                5 | 6 if c.state != 0 => {}
                8 if c.position == b.position => {}
                3 => return Err("file upload is unsupported".into()),
                _ => continue,
            }
            if !body.is_empty() {
                body.push('&')
            }
            encode(&c.name, &mut body);
            body.push('=');
            if c.kind == 4 {
                encode(
                    &c.value
                        .replace("\r\n", "\n")
                        .replace('\r', "\n")
                        .replace('\n', "\r\n"),
                    &mut body,
                )
            } else {
                encode(&c.value, &mut body)
            }
        }
        match b.method {
            0 => {
                let base = b.action.split(['?', '#']).next().unwrap_or(&b.action);
                navigate(&format!("{base}?{body}"), 80, None, true)
            }
            1 => navigate(&b.action, 80, Some(body.into_bytes()), true),
            _ => Err("multipart submission is unsupported".into()),
        }
    }
}
