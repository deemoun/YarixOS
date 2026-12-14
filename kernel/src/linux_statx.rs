//! Fixed-width Linux statx ABI, shared by AArch64 and x86-64.
pub fn valid(flags: u64, mask: u64) -> bool {
    flags & !0x7900 == 0 && flags & 0x6000 != 0x6000 && mask & 0x8000_0000 == 0
}

pub fn encode(st: &yarixos_abi::Stat) -> [u8; 256] {
    let mut data = [0; 256];
    // VFS tracks modification and creation times, but has no access/change times.
    let mut mask = 0x73fu32;
    let kind = match st.kind {
        yarixos_abi::fs::KIND_DIR => 0o040000,
        yarixos_abi::fs::KIND_DEVICE => 0o020000,
        _ => 0o100000,
    };
    data[4..8].copy_from_slice(&4096u32.to_le_bytes());
    data[16..20].copy_from_slice(&st.nlink.to_le_bytes());
    data[20..24].copy_from_slice(&st.uid.to_le_bytes());
    data[24..28].copy_from_slice(&st.gid.to_le_bytes());
    data[28..30].copy_from_slice(&((kind | st.mode) as u16).to_le_bytes());
    data[32..40].copy_from_slice(&st.ino.to_le_bytes());
    data[40..48].copy_from_slice(&st.size.to_le_bytes());
    data[48..56].copy_from_slice(&st.alloc_bytes.div_ceil(512).to_le_bytes());
    for (offset, ns, bit) in [(80, st.crtime, 0x800), (112, st.mtime, 0x40)] {
        if ns != 0 {
            data[offset..offset + 8].copy_from_slice(&(ns / 1_000_000_000).to_le_bytes());
            data[offset + 8..offset + 12]
                .copy_from_slice(&((ns % 1_000_000_000) as u32).to_le_bytes());
            mask |= bit;
        }
    }
    if let Some((major, minor)) = rdev(st) {
        data[128..132].copy_from_slice(&major.to_le_bytes());
        data[132..136].copy_from_slice(&minor.to_le_bytes());
    }
    data[140..144].copy_from_slice(&(st.fs_id as u32).to_le_bytes());
    data[..4].copy_from_slice(&mask.to_le_bytes());
    data
}

pub fn tty_stat() -> yarixos_abi::Stat {
    yarixos_abi::Stat {
        kind: yarixos_abi::fs::KIND_DEVICE,
        mode: 0o666,
        nlink: 1,
        ..Default::default()
    }
}

pub fn byte_device(random: bool) -> yarixos_abi::Stat {
    yarixos_abi::Stat { ino: if random { 9 } else { 3 }, ..tty_stat() }
}
pub fn rdev(st: &yarixos_abi::Stat) -> Option<(u32, u32)> {
    (st.kind == yarixos_abi::fs::KIND_DEVICE && matches!(st.ino, 3 | 9))
        .then_some((1, st.ino as u32))
}
