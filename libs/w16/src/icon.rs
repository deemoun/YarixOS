//! Small bounded resource reader for shell icons. No executable linking required.
use alloc::vec::Vec;
fn word(b: &[u8], p: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(p..p + 2)?.try_into().ok()?) as usize)
}

/// Resolve RT_GROUP_ICON indices in resource-table order. Groups may
/// contain several renditions and do not have consecutive resource IDs.
pub(crate) fn groups(b: &[u8]) -> Option<Vec<usize>> {
    let ne = b.get(word(b, 60)? + (word(b, 62)? << 16)..)?;
    if !ne.starts_with(b"NE") {
        return None;
    }
    let table = ne.get(word(ne, 36)?..word(ne, 38)?)?;
    let shift = word(table, 0)?;
    if shift > 16 {
        return None;
    }
    let mut pos = 2;
    let mut images = alloc::collections::BTreeMap::new();
    let mut groups = Vec::new();
    loop {
        let kind = word(table, pos)?;
        if kind == 0 {
            break;
        }
        let n = word(table, pos + 2)?;
        pos += 8;
        for e in table.get(pos..pos + n * 12)?.chunks_exact(12) {
            let start = word(e, 0)? << shift;
            let len = word(e, 2)? << shift;
            if kind == 0x8003 && len >= 744 {
                images.insert(word(e, 6)? & 32767, start);
            }
            if kind == 0x800e && groups.len() < 256 {
                groups.push(b.get(start..start + len)?)
            }
        }
        pos += n * 12;
    }
    Some(
        groups
            .iter()
            .map(|g| {
                (0..word(g, 4).unwrap_or(0).min(64))
                    .find_map(|i| {
                        let start = *images.get(&word(g, 18 + i * 14)?)?;
                        let d = b.get(start..start + 744)?;
                        (word(d, 4) == Some(32) && word(d, 14) == Some(4)).then_some(start)
                    })
                    .unwrap_or(usize::MAX)
            })
            .collect(),
    )
}
/// Offset of the first color RT_ICON candidate in an NE header prefix.
pub fn icon_offset(b: &[u8]) -> Option<usize> {
    if !b.starts_with(b"MZ") {
        return None;
    }
    let base = word(b, 60)? + (word(b, 62)? << 16);
    let ne = b.get(base..)?;
    if !ne.starts_with(b"NE") {
        return None;
    }
    let table = ne.get(word(ne, 36)?..word(ne, 38)?)?;
    let shift = word(table, 0)?;
    if shift > 16 {
        return None;
    }
    let mut p = 2;
    loop {
        let kind = word(table, p)?;
        if kind == 0 {
            return None;
        }
        let count = word(table, p + 2)?;
        p += 8;
        let entries = table.get(p..p + count * 12)?;
        if kind == 0x8003 {
            for e in entries.chunks_exact(12) {
                if word(e, 2)? << shift >= 744 {
                    return Some(word(e, 0)? << shift);
                }
            }
        }
        p += entries.len();
    }
}

/// Decode a bottom-up 32x32 four-bit DIB with its one-bit AND mask.
pub fn decode_icon(b: &[u8]) -> Option<Vec<u32>> {
    if b.len() < 744
        || b[..20]
            != [
                40, 0, 0, 0, 32, 0, 0, 0, 64, 0, 0, 0, 1, 0, 4, 0, 0, 0, 0, 0,
            ]
    {
        return None;
    }
    let mut out = Vec::with_capacity(1024);
    for y in (0..32).rev() {
        for x in 0..32 {
            let pair = b[104 + y * 16 + x / 2];
            let index = if x % 2 == 0 { pair >> 4 } else { pair & 15 };
            let i = 40 + index as usize * 4;
            let rgb = u32::from_le_bytes([b[i], b[i + 1], b[i + 2], 0]);
            let masked = b[616 + y * 4 + x / 8] & (128 >> (x % 8)) != 0;
            out.push(if masked { 0xffffff ^ rgb } else { rgb });
        }
    }
    Some(out)
}

#[test]
fn masked_icon() {
    let mut b = [0u8; 744];
    b[..20].copy_from_slice(&[
        40, 0, 0, 0, 32, 0, 0, 0, 64, 0, 0, 0, 1, 0, 4, 0, 0, 0, 0, 0,
    ]);
    b[46] = 255;
    b[104] = 0x10;
    b[616] = 0x40;
    let p = decode_icon(&b).unwrap();
    assert_eq!(&p[992..994], &[0xff0000, 0xffffff]);
    assert!(decode_icon(&b[..743]).is_none());
}

/// Decode an executable icon without flattening transparent pixels onto white.
/// Prefer a 32px color image, then fall back to another supported DIB.
pub fn application_icon(bytes: &[u8]) -> Option<alloc::boxed::Box<[u32; 1024]>> {
    if !bytes.starts_with(b"MZ") {
        return None;
    }
    let ne = bytes.get((word(bytes, 60)? + (word(bytes, 62)? << 16))..)?;
    if !ne.starts_with(b"NE") {
        return None;
    }
    let table = ne.get(word(ne, 36)?..word(ne, 38)?)?;
    let shift = word(table, 0)?;
    if shift > 16 {
        return None;
    }
    let mut p = 2;
    let mut best = None;
    let mut rank = 0;
    loop {
        let kind = word(table, p)?;
        if kind == 0 {
            break;
        }
        let n = word(table, p + 2)?;
        p += 8;
        let entries = table.get(p..p + 12 * n)?;
        if kind == 0x8003 {
            for e in entries.chunks_exact(12) {
                let off = word(e, 0)? << shift;
                let len = word(e, 2)? << shift;
                let Some(d) = bytes.get(off..off + len) else {
                    continue;
                };
                if d.len() < 40 || d[..4] != 40u32.to_le_bytes() || d[16..20] != [0; 4] {
                    continue;
                }
                let w = word(d, 4)?;
                let h = word(d, 8)? / 2;
                let bpp = word(d, 14)?;
                if w == 0 || w > 128 || h != w || !matches!(bpp, 1 | 4 | 8 | 24 | 32) {
                    continue;
                }
                let start = 40 + if bpp <= 8 { 4 << bpp } else { 0 };
                let stride = (w * bpp).div_ceil(32) * 4;
                let mask = start + stride * h;
                let row = w.div_ceil(32) * 4;
                let score = if w == 32 { 100 + bpp } else { bpp };
                if score <= rank || mask + row * h > d.len() {
                    continue;
                }
                let mut out = alloc::boxed::Box::new([0u32; 1024]);
                for (i, pixel) in out.iter_mut().enumerate() {
                    let x = i % 32 * w / 32;
                    let y = h - 1 - i / 32 * h / 32;
                    if d[mask + y * row + x / 8] & (128 >> (x % 8)) != 0 {
                        continue;
                    }
                    let pos = start + y * stride + x * bpp / 8;
                    let j = if bpp <= 8 {
                        let idx = (d[pos] as usize >> (8 - bpp - x * bpp % 8)) & ((1 << bpp) - 1);
                        40 + idx * 4
                    } else {
                        pos
                    };
                    *pixel = u32::from_le_bytes([d[j], d[j + 1], d[j + 2], 255]);
                }
                best = Some(out);
                rank = score;
                if w == 32 && bpp >= 4 {
                    break;
                }
            }
            break;
        }
        p += entries.len();
    }
    best
}
