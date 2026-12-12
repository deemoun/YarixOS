use super::{UNKNOWN, aml};
pub(super) fn package(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let lead = *b.first()?;
    let count = (lead >> 6) as usize;
    let mut size = (lead & if count == 0 { 63 } else { 15 }) as usize;
    for (i, n) in b.get(1..1 + count)?.iter().enumerate() {
        size |= (*n as usize) << (4 + 8 * i)
    }
    Some((b.get(1 + count..size)?, b.get(size..)?))
}
pub(super) fn integer(b: &[u8]) -> Option<(u32, &[u8])> {
    let n = match *b.first()? {
        v @ 0..=1 => return Some((v as u32, &b[1..])),
        0xff => return Some((UNKNOWN, &b[1..])),
        10 => 1,
        11 => 2,
        12 => 4,
        14 => 8,
        _ => return None,
    };
    let mut raw = [0u8; 8];
    raw[..n].copy_from_slice(b.get(1..1 + n)?);
    Some((u32::try_from(u64::from_le_bytes(raw)).ok()?, &b[1 + n..]))
}
// Skip complete nested devices, methods and packages so names cannot leak
// across namespaces or escape the containing object.
pub(super) fn value<'a>(mut b: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    while let Some(&op) = b.first() {
        b = &b[1..];
        match op {
            8 => {
                let id = b.get(..4)?;
                b = &b[4..];
                if id == name {
                    return Some(b);
                }
                if let Some((_, rest)) = integer(b) {
                    b = rest
                } else if b.first() == Some(&13) {
                    let end = b.iter().position(|&c| c == 0)?;
                    b = &b[end + 1..]
                } else if !matches!(b.first(), Some(0x11..=0x13)) {
                    return None;
                }
            }
            0x14 => {
                let (obj, rest) = package(b)?;
                b = rest;
                if obj.get(..4)? == name {
                    if obj.get(4)? & 7 != 0 {
                        return None;
                    }
                    return obj.get(5..)?.strip_prefix(&[0xa4]);
                }
            }
            0x10..=0x13 => b = package(b)?.1,
            0x5b if b.first() == Some(&0x80) => b = aml::region(&b[1..])?,
            0x5b if b.first() == Some(&0x81) => b = package(&b[1..])?.1,
            0x5b if b.first() == Some(&0x82) => b = package(&b[1..])?.1,
            0xa3 => {}
            _ => return None,
        }
    }
    None
}
pub(super) fn numbers<const N: usize>(body: &[u8], name: &[u8; 4]) -> Option<[u32; N]> {
    let mut b = value(body, name)?;
    if b.first() != Some(&0x12) {
        b = value(body, b.get(..4)?.try_into().ok()?)?
    }
    let (b, _) = package(b.strip_prefix(&[0x12])?)?;
    if (*b.first()? as usize) < N {
        return None;
    }
    let mut b = &b[1..];
    let mut result = [0; N];
    for item in &mut result {
        if let Some((v, rest)) = integer(b) {
            *item = v;
            b = rest
        } else {
            *item = integer(value(body, b.get(..4)?.try_into().ok()?)?)?.0;
            b = &b[4..]
        }
    }
    Some(result)
}
