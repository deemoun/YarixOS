//! Readable HTTP/1 data from retained TCP segments. Raw pages cover other protocols.
use alloc::{format, string::String, vec::Vec};

struct Segment<'a> {
    source: &'a [u8],
    port: u16,
    seq: u32,
    data: &'a [u8],
}

fn tcp(frame: &[u8], local: bool) -> Option<Segment<'_>> {
    let ip = if local { frame } else { frame.get(14..)? };
    let (source, tcp) = match ip.first()? >> 4 {
        4 if ip.get(9) == Some(&6) => {
            let end = u16::from_be_bytes(ip.get(2..4)?.try_into().ok()?) as usize;
            (ip.get(12..16)?, ip.get((ip[0] as usize & 15) * 4..end)?)
        }
        6 if ip.get(6) == Some(&6) => {
            let len = u16::from_be_bytes(ip.get(4..6)?.try_into().ok()?) as usize;
            (ip.get(8..24)?, ip.get(40..40 + len)?)
        }
        _ => return None,
    };
    let offset = (tcp.get(12)? >> 4) as usize * 4;
    if offset < 20 {
        return None;
    }
    let data = tcp.get(offset..)?;
    if data.is_empty() {
        return None;
    }
    Some(Segment {
        source,
        port: u16::from_be_bytes(tcp.get(..2)?.try_into().ok()?),
        seq: u32::from_be_bytes(tcp.get(4..8)?.try_into().ok()?),
        data,
    })
}

pub fn http_pages(frames: &[(u64, &[u8])], local: bool) -> Vec<String> {
    let segments: Vec<_> = frames.iter().filter_map(|(_, f)| tcp(f, local)).collect();
    let mut pages = Vec::new();
    let Some(first) = segments.first() else {
        return pages;
    };
    for direction in [true, false] {
        let mut side: Vec<_> = segments
            .iter()
            .filter(|s| ((s.source, s.port) == (first.source, first.port)) == direction)
            .collect();
        let Some(start) = side.first().map(|s| s.seq) else {
            continue;
        };
        side.sort_by_key(|s| s.seq.wrapping_sub(start) as i32);
        let mut next = side[0].seq;
        let mut bytes = Vec::new();
        for s in side {
            let overlap = next.wrapping_sub(s.seq) as i32;
            if overlap < 0 {
                break;
            }
            if let Some(rest) = s.data.get(overlap as usize..) {
                bytes.extend_from_slice(rest);
                next = next.wrapping_add(rest.len() as u32);
            }
        }
        let line = bytes.split(|b| *b == b'\n').next().unwrap_or_default();
        let title = if line.starts_with(b"HTTP/1.") {
            "HTTP response"
        } else if line.windows(7).any(|w| w == b"HTTP/1.") {
            "HTTP request"
        } else {
            continue;
        };
        for part in bytes.chunks(1024) {
            let text = String::from_utf8_lossy(part);
            let readable: String = text
                .chars()
                .filter(|c| *c != '\r')
                .map(|c| {
                    if c.is_control() && !matches!(c, '\n' | '\t') {
                        '.'
                    } else {
                        c
                    }
                })
                .collect();
            pages.push(format!("{title} (captured text)\n{readable}"));
        }
    }
    pages
}
