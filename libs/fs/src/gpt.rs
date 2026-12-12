//! GUID partition table: writer (protective MBR, primary and backup headers and entry arrays)
//! and an independent reader for tests. 512-byte sectors, 128 entries of 128 bytes.

use alloc::{format, string::String, vec, vec::Vec};

/// A GUID in its textual field order; [`Guid::bytes`] gives the on-disk mixed-endian form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

impl Guid {
    /// Encode in GPT mixed-endian byte order.
    pub fn bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&self.0.to_le_bytes());
        b[4..6].copy_from_slice(&self.1.to_le_bytes());
        b[6..8].copy_from_slice(&self.2.to_le_bytes());
        b[8..16].copy_from_slice(&self.3);
        b
    }

    /// Decode the first 16 bytes of a GPT identifier.
    pub fn from_bytes(b: &[u8]) -> Guid {
        Guid(
            u32::from_le_bytes(b[0..4].try_into().unwrap()),
            u16::from_le_bytes(b[4..6].try_into().unwrap()),
            u16::from_le_bytes(b[6..8].try_into().unwrap()),
            b[8..16].try_into().unwrap(),
        )
    }

    /// A stable GUID derived from a name (reproducible images), marked as random (version 4).
    pub fn derived(name: &str) -> Guid {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut b = [0u8; 16];
        for (i, slot) in b.iter_mut().enumerate() {
            for c in name.bytes().chain([i as u8]) {
                h ^= c as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            *slot = (h >> 24) as u8;
        }
        b[7] = (b[7] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        Guid::from_bytes(&b)
    }
}

/// EFI System Partition.
pub const ESP_TYPE: Guid = Guid(
    0xc12a_7328,
    0xf81f,
    0x11d2,
    [0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b],
);

/// vibeOS persistent data volume (yarix-fs). The kernel mounts a partition of this type at
/// `/data` when no other data disk is given (`kernel/src/drivers/partition.rs`).
pub const YARIX_DATA_TYPE: Guid = Guid(
    0x6f8c_3a52,
    0x9d4e,
    0x4b17,
    [0xa3, 0xf0, 0x76, 0x69, 0x62, 0x65, 0x66, 0x73],
);

/// Bytes per logical sector in these images.
pub const SECTOR: u64 = 512;
const ENTRIES: u64 = 128;
const ENTRY_SIZE: u64 = 128;
/// Sectors of one entry array.
const ARRAY_SECTORS: u64 = ENTRIES * ENTRY_SIZE / SECTOR;
/// First usable LBA: MBR, header, entry array.
pub const FIRST_USABLE: u64 = 2 + ARRAY_SECTORS;

/// A named GPT entry and its inclusive sector range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partition {
    /// Partition role identifier.
    pub type_guid: Guid,
    /// Unique partition identifier.
    pub guid: Guid,
    /// First sector of this partition.
    pub first_lba: u64,
    /// Inclusive.
    pub last_lba: u64,
    /// UTF-16 GPT name decoded as text.
    pub name: String,
}

/// CRC-32 (IEEE 802.3, reflected), as GPT uses it.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xedb8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// The sectors a GPT disk of `disk_sectors` holding `parts` needs, as `(lba, bytes)` writes:
/// protective MBR, primary header + array, backup array + header.
pub fn build(disk_sectors: u64, disk_guid: Guid, parts: &[Partition]) -> Vec<(u64, Vec<u8>)> {
    assert!(parts.len() as u64 <= ENTRIES);
    let last = disk_sectors - 1;
    let mut array = vec![0u8; (ENTRIES * ENTRY_SIZE) as usize];
    for (i, p) in parts.iter().enumerate() {
        assert!(p.first_lba >= FIRST_USABLE && p.last_lba <= last - 1 - ARRAY_SECTORS);
        let e = &mut array[i * ENTRY_SIZE as usize..(i + 1) * ENTRY_SIZE as usize];
        e[0..16].copy_from_slice(&p.type_guid.bytes());
        e[16..32].copy_from_slice(&p.guid.bytes());
        e[32..40].copy_from_slice(&p.first_lba.to_le_bytes());
        e[40..48].copy_from_slice(&p.last_lba.to_le_bytes());
        for (k, u) in p.name.encode_utf16().take(36).enumerate() {
            e[56 + 2 * k..58 + 2 * k].copy_from_slice(&u.to_le_bytes());
        }
    }
    let array_crc = crc32(&array);
    let header = |my: u64, alt: u64, entries: u64| {
        let mut h = vec![0u8; SECTOR as usize];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&my.to_le_bytes());
        h[32..40].copy_from_slice(&alt.to_le_bytes());
        h[40..48].copy_from_slice(&FIRST_USABLE.to_le_bytes());
        h[48..56].copy_from_slice(&(last - 1 - ARRAY_SECTORS).to_le_bytes());
        h[56..72].copy_from_slice(&disk_guid.bytes());
        h[72..80].copy_from_slice(&entries.to_le_bytes());
        h[80..84].copy_from_slice(&(ENTRIES as u32).to_le_bytes());
        h[84..88].copy_from_slice(&(ENTRY_SIZE as u32).to_le_bytes());
        h[88..92].copy_from_slice(&array_crc.to_le_bytes());
        let crc = crc32(&h[..92]);
        h[16..20].copy_from_slice(&crc.to_le_bytes());
        h
    };
    let mut mbr = vec![0u8; SECTOR as usize];
    let pe = &mut mbr[446..462];
    pe[1..4].copy_from_slice(&[0x00, 0x02, 0x00]);
    pe[4] = 0xee;
    pe[5..8].copy_from_slice(&[0xff, 0xff, 0xff]);
    pe[8..12].copy_from_slice(&1u32.to_le_bytes());
    pe[12..16].copy_from_slice(&((last).min(0xffff_ffff) as u32).to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xaa;
    vec![
        (0, mbr),
        (1, header(1, last, 2)),
        (2, array.clone()),
        (last - ARRAY_SECTORS, array),
        (last, header(last, 1, last - ARRAY_SECTORS)),
    ]
}

/// Reads a GPT (primary and backup headers) from a disk image: the
/// partitions, with every checksum verified. An independent reader for the tests.
pub fn read(disk: &[u8]) -> Result<Vec<Partition>, String> {
    read_at(disk.len() as u64 / SECTOR, |off, out| {
        let start = usize::try_from(off).map_err(|_| "invalid offset")?;
        let data = disk
            .get(start..)
            .and_then(|tail| tail.get(..out.len()))
            .ok_or("read outside disk")?;
        out.copy_from_slice(data);
        Ok(())
    })
}

/// Verify both GPT copies with bounded reads from a sector-aligned disk.
pub fn read_at(
    sectors: u64,
    read: impl Fn(u64, &mut [u8]) -> Result<(), String>,
) -> Result<Vec<Partition>, String> {
    Ok(read_indexed(sectors, read)?.into_iter().map(|(_, p)| p).collect())
}

/// Read partitions with their original one-based GPT slots.
pub fn read_indexed(
    sectors:u64,
    read:impl Fn(u64,&mut[u8])->Result<(),String>,
)->Result<Vec<(usize, Partition)>,String>{
    if sectors < 68 || sectors > u64::MAX / SECTOR {
        return Err("invalid disk size".into());
    }
    let sec = |lba: u64| -> Result<[u8; 512], String> {
        if lba >= sectors {
            return Err("sector beyond disk".into());
        }
        let mut buf = [0; 512];
        read(lba * SECTOR, &mut buf)?;
        Ok(buf)
    };
    let mbr = sec(0)?;
    if mbr[510..512] != [0x55, 0xaa] || mbr[450] != 0xee {
        return Err("no protective MBR".into());
    }
    let parse = |lba: u64| {
        let h = sec(lba)?;
        if &h[0..8] != b"EFI PART" {
            return Err(format!("no GPT header at LBA {lba}"));
        }
        let hsize = u32::from_le_bytes(h[12..16].try_into().unwrap()) as usize;
        if !(92..=512).contains(&hsize) {
            return Err("bad header size".into());
        }
        let mut hc = h[..hsize].to_vec();
        let want = u32::from_le_bytes(hc[16..20].try_into().unwrap());
        hc[16..20].fill(0);
        if crc32(&hc) != want {
            return Err(format!("header CRC mismatch at LBA {lba}"));
        }
        let u64_at = |o: usize| u64::from_le_bytes(h[o..o + 8].try_into().unwrap());
        if u64_at(24) != lba {
            return Err("header MyLBA wrong".into());
        }
        let alt = u64_at(32);
        if alt != (if lba == 1 { sectors - 1 } else { 1 }) {
            return Err("alternate header beyond the disk".into());
        }
        let entries = u64_at(72);
        let n = u32::from_le_bytes(h[80..84].try_into().unwrap()) as u64;
        let esz = u32::from_le_bytes(h[84..88].try_into().unwrap()) as u64;
        if esz < 128 || n > 1024 {
            return Err("bad entry array geometry".into());
        }
        let length = n * esz;
        if length == 0
            || length > 1024 * 1024
            || entries >= sectors
            || length.div_ceil(SECTOR) > sectors - entries
        {
            return Err("invalid entry array extent".into());
        }
        let mut bytes = vec![0; length as usize];
        read(entries * SECTOR, &mut bytes)?;
        if crc32(&bytes) != u32::from_le_bytes(h[88..92].try_into().unwrap()) {
            return Err("entry array CRC mismatch".into());
        }
        let (first, last_usable) = (u64_at(40), u64_at(48));
        if first < 2 || first > last_usable || last_usable >= sectors - 1 {
            return Err("invalid usable sector range".into());
        }
        let array_end = entries + length.div_ceil(SECTOR);
        if (lba == 1 && (entries < 2 || array_end > first))
            || (lba != 1 && (entries <= last_usable || array_end > lba))
        {
            return Err(String::from("GPT metadata overlaps the usable sectors"));
        }
        let mut v = Vec::new();
        for (slot,e) in bytes.chunks(esz as usize).enumerate() {
            let t = Guid::from_bytes(&e[0..16]);
            if t == Guid(0, 0, 0, [0; 8]) {
                continue;
            }
            let p = Partition {
                type_guid: t,
                guid: Guid::from_bytes(&e[16..32]),
                first_lba: u64::from_le_bytes(e[32..40].try_into().unwrap()),
                last_lba: u64::from_le_bytes(e[40..48].try_into().unwrap()),
                name: String::from_utf16_lossy(
                    &e[56..128]
                        .chunks(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect::<Vec<_>>(),
                ),
            };
            if p.first_lba < first || p.last_lba > last_usable || p.first_lba > p.last_lba {
                return Err(format!("partition {:?} outside the usable area", p.name));
            }
            if v.iter()
                .any(|(_,q): &(usize,Partition)| q.first_lba <= p.last_lba && p.first_lba <= q.last_lba)
            {
                return Err("overlapping GPT partitions".into());
            }
            v.push((slot+1,p));
        }
        Ok::<_, String>((
            v,
            Guid::from_bytes(&h[56..72]),
            first,
            last_usable,
            n,
            esz,
            crc32(&bytes),
        ))
    };
    let primary = parse(1)?;
    // The backup must agree.
    let backup = parse(sectors - 1)?;
    if backup != primary {
        return Err("backup GPT differs from the primary".into());
    }
    Ok(primary.0)
}
