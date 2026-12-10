//! VC4 render control list. Only complete tiles within the supplied allocation.
use alloc::vec::Vec;
pub fn clear(base: u64, size: u64, pitch: u32, height: u32, color: u32) -> Option<Vec<u8>> {
    if base == 0
        || base % 4096 != 0
        || pitch % 256 != 0
        || height % 64 != 0
        || !(256..=16384).contains(&pitch)
        || !(64..=4096).contains(&height)
    {
        return None;
    }
    let bytes = u64::from(pitch) * u64::from(height);
    if bytes > size || base.checked_add(bytes)? > 1 << 30 {
        return None;
    }
    let (cols, rows) = (pitch / 256, height / 64);
    let len = (34 + 4 * cols * rows) as usize;
    if len > 4096 {
        return None;
    }
    let mut list = Vec::with_capacity(len);
    list.push(114);
    list.extend(color.to_le_bytes());
    list.extend(color.to_le_bytes());
    list.extend([0, 0, 0, 0, 113]);
    list.extend((base as u32 | 0xc0000000).to_le_bytes());
    list.extend(((pitch / 4) as u16).to_le_bytes());
    list.extend((height as u16).to_le_bytes());
    // RGBA8888 raster, prime tile buffer by storing to NONE.
    list.extend([4, 0, 115, 0, 0, 28, 0, 0, 0, 0, 0, 0]);
    for y in 0..rows {
        for x in 0..cols {
            list.extend([
                115,
                x as u8,
                y as u8,
                if x + 1 == cols && y + 1 == rows {
                    25
                } else {
                    24
                },
            ]);
        }
    }
    Some(list)
}
#[test]
fn complete_tiles_only() {
    let c = clear(4096, 4096 * 768, 4096, 768, 0xff000000).unwrap();
    assert_eq!(c.len(), 34 + 192 * 4);
    assert_eq!(&c[34..38], &[115, 0, 0, 24]);
    assert_eq!(&c[c.len() - 4..], &[115, 15, 11, 25]);
    assert!(clear(4096, 4096 * 768 - 1, 4096, 768, 0).is_none());
    assert!(clear((1 << 30) - 4096, 16384, 256, 64, 0).is_none());
    assert!(clear(4096, 16384, 256, 63, 0).is_none());
}

/// VC4 raster load followed by resolved store. Caller owns equally sized,
/// page-aligned, contiguous buffers. Coordinates trigger each pending load.
pub fn copy(src: u64, dst: u64, pitch: u32, height: u32, rows: &[u64; 64]) -> Option<Vec<u8>> {
    let bytes = u64::from(pitch) * u64::from(height);
    if !(256..=16384).contains(&pitch)
        || pitch % 256 != 0
        || !(64..=4096).contains(&height)
        || height % 64 != 0
        || src.abs_diff(dst) < bytes
    {
        return None;
    }
    for addr in [src, dst] {
        if addr == 0 || addr % 4096 != 0 || addr.checked_add(bytes)? > 1 << 30 {
            return None;
        }
    }
    let mut list = Vec::with_capacity(256);
    list.push(113);
    list.extend((dst as u32 | 0xc0000000).to_le_bytes());
    list.extend(((pitch / 4) as u16).to_le_bytes());
    list.extend((height as u16).to_le_bytes());
    list.extend([4, 0]);
    for y in 0..height / 64 {
        let mut bits = rows[y as usize];
        while bits != 0 {
            let x = bits.trailing_zeros();
            if x >= pitch / 256 || list.len() + 11 > 4096 {
                return None;
            }
            bits &= bits - 1;
            list.extend([29, 1, 0]);
            list.extend((src as u32 | 0xc0000000).to_le_bytes());
            list.extend([115, x as u8, y as u8, 24]);
        }
    }
    if list.len() == 11 {
        return None;
    }
    *list.last_mut()? = 25;
    Some(list)
}
#[test]
fn damage_tiles() {
    let mut rows = [0; 64];
    rows[3] = 5;
    let cmd = copy(4096, 0x800000, 4096, 768, &rows).unwrap();
    assert_eq!(&cmd[18..22], &[115, 0, 3, 24]);
    assert_eq!(&cmd[29..33], &[115, 2, 3, 25]);
    assert!(copy(4096, 8192, 4096, 768, &rows).is_none());
    rows[3] = 1 << 16;
    assert!(copy(4096, 0x800000, 4096, 768, &rows).is_none());
}
