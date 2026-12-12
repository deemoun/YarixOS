//! FAT32 layout shared by the boot image builder and guest partitioner.
use alloc::{format, string::String};
const SECTOR: usize = 512;
const RESERVED_SECTORS: usize = 32;
const FATS: usize = 2;
const MIN_FAT32_CLUSTERS: usize = 65525;
/// Cluster allocation and FAT dimensions.
pub struct Geometry {
    /// Sectors per cluster.
    pub spc: usize,
    /// Sectors per copy of the FAT.
    pub fat_sectors: usize,
    /// Number of data clusters.
    pub clusters: usize,
}

/// Choose a valid FAT32 cluster size for this volume.
pub fn geometry(sectors: usize) -> Result<Geometry, String> {
    let mut spc = 64;
    while spc >= 1 {
        // FAT size and cluster count depend on each other: iterate to a fixed point.
        let mut fat = 1;
        loop {
            let data = sectors.saturating_sub(RESERVED_SECTORS + FATS * fat);
            let clusters = data / spc;
            let need = ((clusters + 2) * 4).div_ceil(SECTOR);
            if need <= fat {
                if clusters >= MIN_FAT32_CLUSTERS + 16 {
                    return Ok(Geometry {
                        spc,
                        fat_sectors: fat,
                        clusters,
                    });
                }
                break;
            }
            fat = need;
        }
        spc /= 2;
    }
    Err(format!(
        "a FAT32 volume needs at least {} clusters: {} KiB is too small",
        MIN_FAT32_CLUSTERS,
        sectors * SECTOR / 1024
    ))
}

/// Generate the boot and FSInfo sectors used for the primary and backup copies.
pub fn boot_records(
    g: &Geometry,
    sectors: usize,
    hidden_sectors: u32,
    label: [u8; 11],
    root: u32,
    used: usize,
    next: u32,
    serial: u32,
) -> ([u8; 512], [u8; 512]) {
    let mut bs = [0u8; SECTOR];
    bs[0..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
    bs[3..11].copy_from_slice(b"VIBEOS  ");
    bs[11..13].copy_from_slice(&(SECTOR as u16).to_le_bytes());
    bs[13] = g.spc as u8;
    bs[14..16].copy_from_slice(&(RESERVED_SECTORS as u16).to_le_bytes());
    bs[16] = FATS as u8;
    bs[21] = 0xf8;
    bs[24..26].copy_from_slice(&63u16.to_le_bytes());
    bs[26..28].copy_from_slice(&255u16.to_le_bytes());
    bs[28..32].copy_from_slice(&hidden_sectors.to_le_bytes());
    bs[32..36].copy_from_slice(&(sectors as u32).to_le_bytes());
    bs[36..40].copy_from_slice(&(g.fat_sectors as u32).to_le_bytes());
    bs[44..48].copy_from_slice(&root.to_le_bytes());
    bs[48..50].copy_from_slice(&1u16.to_le_bytes());
    bs[50..52].copy_from_slice(&6u16.to_le_bytes());
    bs[64] = 0x80;
    bs[66] = 0x29;
    bs[67..71].copy_from_slice(&serial.to_le_bytes());
    bs[71..82].copy_from_slice(&label);
    bs[82..90].copy_from_slice(b"FAT32   ");
    bs[510] = 0x55;
    bs[511] = 0xaa;
    let mut fsinfo = [0u8; SECTOR];
    fsinfo[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    fsinfo[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    fsinfo[488..492].copy_from_slice(&((g.clusters - used) as u32).to_le_bytes());
    fsinfo[492..496].copy_from_slice(&next.to_le_bytes());
    fsinfo[508..512].copy_from_slice(&0xaa55_0000u32.to_le_bytes());
    (bs, fsinfo)
}
