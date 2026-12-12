//! Empty filesystems in newly allocated (zero-filled) partition slices.
use super::image::{Result, Slice};
use alloc::{vec, vec::Vec};
use yarix_fs::gpt::Guid;
fn u16le(b: &mut [u8], o: usize, n: u16) {
    b[o..o + 2].copy_from_slice(&n.to_le_bytes());
}
fn u32le(b: &mut [u8], o: usize, n: u32) {
    b[o..o + 4].copy_from_slice(&n.to_le_bytes());
}
fn u64le(b: &mut [u8], o: usize, n: u64) {
    b[o..o + 8].copy_from_slice(&n.to_le_bytes());
}
fn bitmap(count: usize, used: usize, bytes: usize) -> Vec<u8> {
    let mut b = vec![0xff; bytes];
    for n in used..count {
        b[n / 8] &= !(1 << (n % 8));
    }
    b
}
// One ext block group. Block 0 contains the superblock, blocks 1–3 the group
// descriptor and bitmaps, and blocks 4–7 the 128-entry inode table.
pub fn ext(v: &Slice, id: Guid, journal: bool) -> Result<()> {
    const BS: usize = 4096;
    let blocks = (v.len / BS as u64) as usize;
    let used = 9 + if journal { 1025 } else { 0 };
    let free = blocks.checked_sub(used).ok_or("Partition too small")?;
    let mut sb = [0u8; 1024];
    for (off, val) in [
        (0, 128),
        (4, blocks),
        (12, free),
        (16, 118),
        (24, 2),
        (28, 2),
        (32, 32768),
        (36, 32768),
        (40, 128),
        (76, 1),
        (84, 11),
        (92, if journal { 4 } else { 0 }),
        (96, 2),
    ] {
        u32le(&mut sb, off, val as u32);
    }
    for (off, val) in [(54, 0xffff), (56, 0xef53), (58, 1), (60, 1), (88, 128)] {
        u16le(&mut sb, off, val);
    }
    sb[104..120].copy_from_slice(&id.bytes());
    if journal {
        u32le(&mut sb, 224, 8);
    }
    v.put(1024, &sb)?;
    let mut desc = [0; 32];
    for (o, n) in [(0, 2), (4, 3), (8, 4)] {
        u32le(&mut desc, o, n);
    }
    u16le(&mut desc, 12, free as u16);
    u16le(&mut desc, 14, 118);
    u16le(&mut desc, 16, 1);
    v.put(4096, &desc)?;
    v.put(2 * 4096, &bitmap(blocks, used, BS))?;
    v.put(3 * 4096, &bitmap(128, 10, BS))?;
    let mut root = [0; 128];
    u16le(&mut root, 0, 0x41ed);
    u32le(&mut root, 4, 4096);
    u16le(&mut root, 26, 2);
    u32le(&mut root, 28, 8);
    u32le(&mut root, 40, 8);
    v.put(4 * 4096 + 128, &root)?;
    let mut dir = [0; 24];
    for (off, len, name) in [(0, 12, &b"."[..]), (12, 4084, &b".."[..])] {
        u32le(&mut dir, off, 2);
        u16le(&mut dir, off + 4, len);
        dir[off + 6] = name.len() as u8;
        dir[off + 7] = 2;
        dir[off + 8..off + 8 + name.len()].copy_from_slice(name);
    }
    v.put(8 * 4096, &dir)?;
    if journal {
        let mut ino = [0; 128];
        u16le(&mut ino, 0, 0x8180);
        u32le(&mut ino, 4, 1024 * 4096);
        u16le(&mut ino, 26, 1);
        u32le(&mut ino, 28, 1025 * 8);
        for i in 0..12 {
            u32le(&mut ino, 40 + i * 4, 9 + i as u32);
        }
        u32le(&mut ino, 88, 1033);
        let mut indirect = vec![0; BS];
        for i in 0..1012 {
            u32le(&mut indirect, i * 4, 21 + i as u32);
        }
        v.put(1033 * 4096, &indirect)?;
        v.put(4 * 4096 + 7 * 128, &ino)?;
        let mut js = [0; 256];
        for (off, n) in [
            (0, 0xc03b3998u32),
            (4, 4),
            (12, 4096),
            (16, 1024),
            (20, 1),
            (24, 1),
            (64, 1),
        ] {
            js[off..off + 4].copy_from_slice(&n.to_be_bytes());
        }
        js[48..64].copy_from_slice(&id.bytes());
        v.put(9 * 4096, &js)?;
    }
    Ok(())
}
fn checksum(b: &[u8]) -> u32 {
    b.iter()
        .fold(0u32, |c, b| c.rotate_right(1).wrapping_add(*b as u32))
}
pub fn exfat(v: &Slice, id: Guid) -> Result<()> {
    let sectors = (v.len / 512) as u32;
    let fat_len = ((sectors / 8 + 2) * 4).div_ceil(512);
    let heap = (24 + fat_len).next_multiple_of(8);
    let clusters = (sectors - heap) / 8;
    let bitmap_len = clusters.div_ceil(8);
    let bitmap_clusters = bitmap_len.div_ceil(4096);
    // exFAT permits volume-specific case mappings. Emit the full BMP mapping;
    // unpaired surrogates and multi-scalar uppercase expansions map to themselves.
    let mut table = Vec::new();
    for n in 0..=u16::MAX {
        let upper = char::from_u32(n.into())
            .and_then(|c| {
                let mut it = c.to_uppercase();
                let first = it.next()?;
                if it.next().is_none() {
                    u16::try_from(first as u32).ok()
                } else {
                    None
                }
            })
            .unwrap_or(n);
        table.extend_from_slice(&upper.to_le_bytes());
    }
    let table_clusters = (table.len() as u32).div_ceil(4096);
    let table_start = 2 + bitmap_clusters;
    let root = table_start + table_clusters;
    let used = root - 1;
    if used > clusters {
        return Err("exFAT metadata exceeds partition size".into());
    }
    let mut boot = vec![0; 12 * 512];
    boot[..3].copy_from_slice(&[0xeb, 0x76, 0x90]);
    boot[3..11].copy_from_slice(b"EXFAT   ");
    u64le(&mut boot, 64, v.start / 512);
    u64le(&mut boot, 72, sectors.into());
    for (off, n) in [
        (80, 24),
        (84, fat_len),
        (88, heap),
        (92, clusters),
        (96, root),
        (100, id.0),
    ] {
        u32le(&mut boot, off, n);
    }
    u16le(&mut boot, 104, 0x100);
    boot[108..113].copy_from_slice(&[9, 3, 1, 0x80, ((used * 100) / clusters) as u8]);
    for i in 0..9 {
        u16le(&mut boot, i * 512 + 510, 0xaa55);
    }
    let sum = boot[..11 * 512]
        .iter()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 106 | 107 | 112))
        .fold(0u32, |c, (_, b)| c.rotate_right(1).wrapping_add(*b as u32));
    for i in 0..128 {
        u32le(&mut boot, 11 * 512 + i * 4, sum);
    }
    v.put(0, &boot)?;
    v.put(12 * 512, &boot)?;
    let mut fat = vec![0; (root as usize + 1) * 4];
    u32le(&mut fat, 0, 0xfffffff8);
    u32le(&mut fat, 4, u32::MAX);
    for i in 2..=root {
        u32le(
            &mut fat,
            i as usize * 4,
            if i == table_start - 1 || i == root - 1 || i == root {
                u32::MAX
            } else {
                i + 1
            },
        );
    }
    v.put(24 * 512, &fat)?;
    let data = |cluster: u32| heap as u64 * 512 + (cluster - 2) as u64 * 4096;
    let mut map = vec![0; bitmap_len as usize];
    for i in 0..used {
        map[(i / 8) as usize] |= 1 << (i % 8);
    }
    v.put(data(2), &map)?;
    v.put(data(table_start), &table)?;
    let mut dir = [0; 96];
    dir[0] = 0x83;
    dir[32] = 0x81;
    u32le(&mut dir, 52, 2);
    u64le(&mut dir, 56, bitmap_len.into());
    dir[64] = 0x82;
    u32le(&mut dir, 68, checksum(&table));
    u32le(&mut dir, 84, table_start);
    u64le(&mut dir, 88, table.len() as u64);
    v.put(data(root), &dir)
}
