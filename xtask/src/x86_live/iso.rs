//! Hybrid ISO 9660. The first 32 KiB (system area) retain the protective
//! MBR and primary GPT. El Torito uses a compact, explicitly sized FAT16 image.
const BLOCK: usize = 2048;
const ROOT: u32 = 21;
const CATALOG: u32 = 22;
fn both16(b: &mut [u8], n: u16) {
    b[..2].copy_from_slice(&n.to_le_bytes());
    b[2..4].copy_from_slice(&n.to_be_bytes())
}
fn both32(b: &mut [u8], n: u32) {
    b[..4].copy_from_slice(&n.to_le_bytes());
    b[4..8].copy_from_slice(&n.to_be_bytes())
}
fn record(b: &mut [u8], name: &[u8], block: u32, len: u32, dir: bool) -> usize {
    let size = (33 + name.len()).next_multiple_of(2);
    b[0] = size as u8;
    both32(&mut b[2..], block);
    both32(&mut b[10..], len);
    b[18..25].copy_from_slice(&[126, 1, 1, 0, 0, 0, 0]);
    b[25] = if dir { 2 } else { 0 };
    both16(&mut b[28..], 1);
    b[32] = name.len() as u8;
    b[33..33 + name.len()].copy_from_slice(name);
    size
}
pub(super) fn overlay(disk: &mut [u8], esp: usize, size: usize, app: &[u8]) -> Result<(), String> {
    let sectors = size / 512;
    let cluster_sectors = (sectors.div_ceil(65_524)).next_power_of_two();
    if cluster_sectors > 128 { return Err("optical FAT16 image is too large".into()); }
    let fat_sectors = sectors.div_ceil(cluster_sectors * 256);
    let app_sector = (2 + 2 * fat_sectors + 32 + 2 * cluster_sectors).next_multiple_of(4);
    optical_fat(&mut disk[esp..esp + size], app, fat_sectors, app_sector, cluster_sectors)?;
    assert!(
        esp >= 25 * BLOCK
            && esp.is_multiple_of(BLOCK)
            && disk[16 * BLOCK..25 * BLOCK].iter().all(|b| *b == 0)
    );
    let start = (esp / BLOCK) as u32;
    let blocks = (disk.len() / BLOCK) as u32;
    for (i, kind) in [1, 0, 255].into_iter().enumerate() {
        let b = &mut disk[(16 + i) * BLOCK..];
        b[0] = kind;
        b[1..6].copy_from_slice(b"CD001");
        b[6] = 1;
    }
    let p = &mut disk[16 * BLOCK..17 * BLOCK];
    p[8..72].fill(32);
    p[8..15].copy_from_slice(b"YARIXOS");
    p[40..49].copy_from_slice(b"YARIXLIVE");
    both32(&mut p[80..], blocks);
    both16(&mut p[120..], 1);
    both16(&mut p[124..], 1);
    both16(&mut p[128..], BLOCK as u16);
    both32(&mut p[132..], 34);
    p[140..144].copy_from_slice(&19u32.to_le_bytes());
    p[148..152].copy_from_slice(&20u32.to_be_bytes());
    record(&mut p[156..], &[0], ROOT, BLOCK as u32, true);
    p[190..813].fill(32);
    for i in [813, 830, 847, 864] {
        p[i..i + 16].copy_from_slice(if i < 847 {
            b"2026010100000000"
        } else {
            b"0000000000000000"
        })
    }
    p[881] = 1;
    let boot = &mut disk[17 * BLOCK..18 * BLOCK];
    boot[7..30].copy_from_slice(b"EL TORITO SPECIFICATION");
    boot[71..75].copy_from_slice(&CATALOG.to_le_bytes());
    for (i, big) in [(19, false), (20, true)] {
        let mut pos = i * BLOCK;
        for (name, block, parent) in [
            (b"\0".as_slice(), ROOT, 1u16),
            (b"EFI", 23, 1),
            (b"BOOT", 24, 2),
        ] {
            let b = &mut disk[pos..];
            b[0] = name.len() as u8;
            b[2..6].copy_from_slice(&if big {
                block.to_be_bytes()
            } else {
                block.to_le_bytes()
            });
            b[6..8].copy_from_slice(&if big {
                parent.to_be_bytes()
            } else {
                parent.to_le_bytes()
            });
            b[8..8 + name.len()].copy_from_slice(name);
            pos += 8 + name.len().next_multiple_of(2);
        }
    }
    for (block, parent) in [(23u32, ROOT), (24, 23)] {
        let dir = &mut disk[block as usize * BLOCK..];
        let n = record(dir, &[0], block, BLOCK as u32, true);
        let n = n + record(&mut dir[n..], &[1], parent, BLOCK as u32, true);
        if block == 23 {
            record(&mut dir[n..], b"BOOT", 24, BLOCK as u32, true);
        } else {
            record(
                &mut dir[n..],
                b"BOOTX64.EFI;1",
                start + app_sector as u32 / 4,
                app.len() as u32,
                false,
            );
        }
    }
    let root = &mut disk[ROOT as usize * BLOCK..];
    let mut pos = 0;
    for name in [0, 1] {
        pos += record(&mut root[pos..], &[name], ROOT, BLOCK as u32, true)
    }
    pos += record(
        &mut root[pos..],
        b"BOOT.CAT;1",
        CATALOG,
        BLOCK as u32,
        false,
    );
    pos += record(&mut root[pos..], b"EFI", 23, BLOCK as u32, true);
    record(&mut root[pos..], b"EFI.IMG;1", start, size as u32, false);
    let c = &mut disk[CATALOG as usize * BLOCK..];
    c[0] = 1;

    c[30] = 0x55;
    c[31] = 0xaa;
    let sum = c[..32].chunks_exact(2).fold(0u16, |v, w| {
        v.wrapping_add(u16::from_le_bytes([w[0], w[1]]))
    });
    c[28..30].copy_from_slice(&sum.wrapping_neg().to_le_bytes());
    // BIOS initial entry.
    c[32] = 0x88;
    c[34..36].copy_from_slice(&0x800u16.to_le_bytes());
    c[38] = 4;
    c[40] = 32;
    // Final section, one EFI entry.
    c[64..68].copy_from_slice(&[0x91, 0xef, 1, 0]);
    c[96] = 0x88;
    c[102..104].copy_from_slice(&u16::try_from(sectors).unwrap_or(0).to_le_bytes());
    c[104..108].copy_from_slice(&start.to_le_bytes());
    Ok(())
}

// Pad the reserved area so cluster 4 (BOOTX64.EFI) starts on an ISO block.

fn optical_fat(
    v: &mut [u8],
    app: &[u8],
    fat_sectors: usize,
    app_sector: usize,
    cluster_sectors: usize,
) -> Result<(), String> {
    if app.is_empty() || app.len() > v.len() - app_sector * 512 {
        return Err("EFI loader does not fit optical FAT16 image".into());
    }
    fn put(b: &mut [u8], i: usize, n: u16) {
        b[i..i + 2].copy_from_slice(&n.to_le_bytes())
    }
    v[..11].copy_from_slice(b"\xeb\x3c\x90YARIXOS ");
    put(v, 11, 512);
    let root = app_sector - 2 * cluster_sectors - 32;
    let reserved = root - 2 * fat_sectors;
    v[13] = cluster_sectors as u8;
    put(v, 14, reserved as u16);
    v[16] = 2;
    put(v, 17, 512);
    let sectors = v.len() / 512;
    if let Ok(small) = u16::try_from(sectors) { put(v, 19, small); }
    else { v[32..36].copy_from_slice(&(sectors as u32).to_le_bytes()); }
    v[21] = 0xf8;
    put(v, 22, fat_sectors as u16);
    put(v, 24, 32);
    put(v, 26, 8);
    v[36] = 0x80;
    v[38] = 0x29;
    v[39..62].copy_from_slice(b"YRX1NO NAME    FAT16   ");
    v[510..512].copy_from_slice(&[0x55, 0xaa]);
    for sector in [reserved, reserved + fat_sectors] {
        let f = &mut v[sector * 512..];
        put(f, 0, 0xfff8);
        for i in 1..=3 {
            put(f, i * 2, 0xffff)
        }
        let end = 4 + app.len().div_ceil(512 * cluster_sectors);
        for i in 4..end {
            put(f, i * 2, if i + 1 == end { 0xffff } else { i as u16 + 1 })
        }
    }
    let mut entry = |sector: usize, index: usize, name: &[u8; 11], cluster: u16| {
        let b = &mut v[sector * 512 + index * 32..];
        b[..11].copy_from_slice(name);
        b[11] = if cluster == 4 { 0x20 } else { 0x10 };
        put(b, 24, 0x5c21);
        put(b, 26, cluster);
        if cluster == 4 {
            b[28..32].copy_from_slice(&(app.len() as u32).to_le_bytes())
        }
    };
    entry(root, 0, b"EFI        ", 2);
    for (sector, c, parent) in [(app_sector - 2 * cluster_sectors, 2, 0), (app_sector - cluster_sectors, 3, 2)] {
        entry(sector, 0, b".          ", c);
        entry(sector, 1, b"..         ", parent);
    }
    entry(app_sector - 2 * cluster_sectors, 2, b"BOOT       ", 3);
    entry(app_sector - cluster_sectors, 2, b"BOOTX64 EFI", 4);
    v[app_sector * 512..][..app.len()].copy_from_slice(app);
    Ok(())
}
