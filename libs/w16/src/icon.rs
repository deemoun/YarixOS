//! Small bounded resource reader for shell icons. No executable linking required.
use alloc::vec::Vec;
fn word(b: &[u8], p: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(p..p + 2)?.try_into().ok()?) as usize)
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
