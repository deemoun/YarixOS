//! Walk the HTML5 tree built by the isolated NetSurf DOM worker.
use alloc::{format, string::String, vec::Vec};
use yarixos_html::tokenizer::{Attr, MAX_ATTRS, MAX_NAME, MAX_VALUE, Sink, Tag};
use yarixos_rt::{
    process::Command,
    session,
    time::{Duration, Instant},
};

fn number(input: &mut &[u8]) -> Option<usize> {
    let (bytes, rest) = input.split_at_checked(4)?;
    *input = rest;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
}

fn field<'a>(input: &mut &'a [u8]) -> Option<&'a str> {
    let len = number(input)?;
    let (bytes, rest) = input.split_at_checked(len)?;
    *input = rest;
    core::str::from_utf8(bytes).ok()
}

fn walk(mut input: &[u8], sink: &mut impl Sink) -> Option<()> {
    while let Some((&kind, rest)) = input.split_first() {
        input = rest;
        match kind {
            b'Z' if input.is_empty() => return Some(()),
            b'T' => sink.text(field(&mut input)?),
            b'S' | b'E' => {
                let name = field(&mut input)?;
                let mut attrs = Vec::new();
                if kind == b'S' {
                    for _ in 0..number(&mut input)? {
                        let key = field(&mut input)?;
                        let value = field(&mut input)?;
                        if attrs.len() < MAX_ATTRS && key.len() <= MAX_NAME {
                            let mut end = value.len().min(MAX_VALUE);
                            while !value.is_char_boundary(end) {
                                end -= 1;
                            }
                            attrs.push(Attr {
                                name: key.to_ascii_lowercase(),
                                value: value[..end].into(),
                                truncated: end < value.len(),
                            });
                        }
                    }
                }
                if name.len() <= MAX_NAME {
                    sink.tag(&Tag {
                        name: name.to_ascii_lowercase(),
                        attrs,
                        end: kind == b'E',
                        self_closing: false,
                    });
                }
            }
            _ => return None,
        }
    }
    None
}

pub fn parse(html: &str, sink: &mut impl Sink) -> Result<(), String> {
    let capture = session::capture(
        Command::new("/bin/netsurf-dom"),
        html.as_bytes(),
        8 * yarixos_webclient::LIMIT,
        Some(Instant::after(Duration::from_secs(15))),
    )
    .map_err(|e| format!("Starting NetSurf HTML parser failed ({e:?})"))?;
    if capture.timed_out {
        return Err("NetSurf HTML parsing timed out".into());
    }
    if capture.truncated {
        return Err("Page exceeds the browser DOM size limit".into());
    }
    if capture.code != 0 {
        return Err(format!(
            "NetSurf HTML parser exited with status {}",
            capture.code
        ));
    }
    walk(&capture.output, sink).ok_or_else(|| "Incomplete NetSurf DOM".into())
}
