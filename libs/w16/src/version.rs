//! ANSI NE version blocks. Lengths are bytes, keys and child records are DWORD aligned.
use super::word;
fn u16_at(data: &[u8], i: usize) -> Option<usize> {
    word(data, i).ok().map(usize::from)
}
fn align(i: usize) -> usize {
    (i + 3) & !3
}
struct Node<'a> {
    key: &'a [u8],
    end: usize,
    value: usize,
    len: usize,
}
fn node(data: &[u8], i: usize) -> Option<Node<'_>> {
    let end = i + u16_at(data, i)?;
    let len = u16_at(data, i + 2)?;
    let bytes = data.get(i + 4..end)?;
    let key = bytes.split_at(bytes.iter().position(|c| *c == 0)?).0;
    let value = align(i + 5 + key.len());
    (value + len <= end).then_some(Node {
        key,
        end,
        value,
        len,
    })
}
pub fn query<'a>(data: &'a [u8], path: &str) -> Option<&'a [u8]> {
    let mut n = node(data, 0)?;
    if !n.key.eq_ignore_ascii_case(b"VS_VERSION_INFO") {
        return None;
    }
    for part in path.split('\\').filter(|p| !p.is_empty()) {
        let mut i = align(n.value + n.len);
        loop {
            let child = node(&data[..n.end], i)?;
            if child.key.eq_ignore_ascii_case(part.as_bytes()) {
                n = child;
                break;
            }
            i = align(child.end);
        }
    }
    data.get(n.value..n.value + n.len)
}
/// Read a version resource without resolving imports or starting the executable.
pub fn resource(file: &[u8]) -> Option<&[u8]> {
    if !file.starts_with(b"MZ") {
        return None;
    }
    let off = u32::from_le_bytes(file.get(60..64)?.try_into().ok()?) as usize;
    let h = file.get(off..)?;
    if !h.starts_with(b"NE") {
        return None;
    }
    let t = h.get(u16_at(h, 36)?..u16_at(h, 38)?)?;
    let shift = u16_at(t, 0)?;
    if shift > 16 {
        return None;
    }
    let mut i = 2;
    loop {
        let kind = u16_at(t, i)?;
        if kind == 0 {
            return None;
        }
        let count = u16_at(t, i + 2)?;
        i += 8;
        if kind == 0x8010 && count > 0 {
            let start = u16_at(t, i)? << shift;
            let len = u16_at(t, i + 2)? << shift;
            let data = file.get(start..start.checked_add(len)?)?;
            query(data, "\\")?;
            return data.get(..u16_at(data, 0)?);
        }
        i += count * 12;
    }
}
pub fn file_version(file: &[u8]) -> Option<[u16; 4]> {
    let fixed = query(resource(file)?, "\\")?;
    if !fixed.starts_with(&[0xbd, 4, 0xef, 0xfe]) {
        return None;
    }
    Some([
        word(fixed, 10).ok()?,
        word(fixed, 8).ok()?,
        word(fixed, 14).ok()?,
        word(fixed, 12).ok()?,
    ])
}
