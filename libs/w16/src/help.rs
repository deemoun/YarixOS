//! Read-only 3.1 HLP text extraction. Never execute topic macros.
use alloc::{string::String, vec::Vec};

fn number(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}
fn stream(b: &[u8], i: usize) -> Option<&[u8]> {
    b.get(i + 9..i + 9 + number(b, i + 4)?)
}
fn block(src: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let base = out.len();
    let mut it = src.iter().copied();
    while let Some(flags) = it.next() {
        for bit in 0..8 {
            let Some(a) = it.next() else { return Some(()) };
            if flags & (1 << bit) == 0 {
                out.push(a)
            } else {
                let pair = u16::from_le_bytes([a, it.next()?]) as usize;
                let delta = (pair & 4095) + 1;
                if delta > out.len() - base {
                    return None;
                }
                for _ in 0..3 + (pair >> 12) {
                    out.push(out[out.len() - delta]);
                }
            }
            if out.len() - base > 16384 {
                return None;
            }
        }
    }
    Some(())
}
/// Return searchable plain text for non-phrase-compressed topic records.
pub fn text(b: &[u8]) -> Option<String> {
    if !b.starts_with(&[0x3f, 0x5f, 3, 0]) || b.len() > 4 * 1024 * 1024 {
        return None;
    }
    let dir = stream(b, number(b, 4)?)?;
    let get = |name: &[u8]| {
        let i = dir.windows(name.len()).position(|s| s == name)?;
        stream(b, number(dir, i + name.len())?)
    };
    let system = get(b"|SYSTEM\0")?;
    if !system.starts_with(&[0x6c, 3]) || system.get(2)? < &17 {
        return None;
    }
    let flags = *system.get(10)?;
    let topics = get(b"|TOPIC\0")?;
    let mut data = Vec::new();
    let mut starts = Vec::new();
    for chunk in topics.chunks(if flags == 8 { 2048 } else { 4096 }) {
        starts.push(data.len());
        let body = chunk.get(12..)?;
        if flags & 12 != 0 {
            block(body, &mut data)?
        } else {
            data.extend_from_slice(body)
        }
        if data.len() > 8 * 1024 * 1024 {
            return None;
        }
    }
    let mut pos = number(topics, 4)?;
    let mut out = String::new();
    let mut last = 0;
    for _ in 0..32768 {
        if pos == u32::MAX as usize {
            break;
        }
        let at = starts.get(pos >> 14)? + (pos & 16383).checked_sub(12)?;
        if at < last {
            return None;
        }
        let size = number(&data, at)?;
        let rec = data.get(at..at + size)?;
        last = at + size;
        let offset = number(rec, 16)?;
        let kind = *rec.get(20)?;
        if offset < 21 {
            return None;
        }
        let part = rec.get(offset..)?;
        if number(rec, 4)? == part.len() && matches!(kind, 2 | 32 | 35) {
            let part = if kind == 2 {
                out.push_str("\n");
                part.split(|&v| v == 0).next()?
            } else {
                part
            };
            for &v in part {
                match v {
                    0..=31 | 127..=159 => {
                        if !out.ends_with([' ', '\n']) {
                            out.push(' ')
                        }
                    }
                    _ => out.push(v as char),
                }
            }
            if !out.ends_with('\n') {
                out.push('\n')
            }
        }
        if out.len() > 1024 * 1024 {
            break;
        }
        pos = number(rec, 12)?;
    }
    (out.len() > 24).then_some(out)
}

#[test]
fn bounds() {
    let mut bytes = Vec::new();
    assert_eq!(block(&[4, b'a', b'b', 1, 0], &mut bytes), Some(()));
    assert_eq!(bytes, b"ababa");
    assert!(block(&[1, 0, 0], &mut bytes).is_none());
    assert!(text(&[0x3f, 0x5f, 3, 0]).is_none());
}
