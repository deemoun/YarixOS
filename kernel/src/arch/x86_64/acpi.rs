//! Read the firmware RSDP and root table before replacing the firmware mapping.
#[derive(Default)]
pub struct Tables {
    pub madt: bool,
    pub cpus: usize,
    pub apic: u32,
}
fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn sum(b: &[u8]) -> bool {
    b.iter().fold(0u8, |a, v| a.wrapping_add(*v)) == 0
}
/// # Safety
/// The addresses in the firmware root and child tables must be identity mapped.
pub unsafe fn parse(p: usize) -> Option<Tables> {
    if p == 0 {
        return None;
    }
    // SAFETY: the caller supplies firmware tables before the handoff.
    unsafe {
        let r = core::slice::from_raw_parts(p as *const u8, 20);
        if &r[..8] != b"RSD PTR " || !sum(r) {
            return None;
        }
        let mut root = word(r, 16) as usize;
        let mut width = 4;
        if r[15] >= 2 {
            let ext = core::slice::from_raw_parts(p as *const u8, 36);
            if word(ext, 20) != 36 || !sum(ext) {
                return None;
            }
            let x = u64::from_le_bytes(ext[24..32].try_into().ok()?) as usize;
            if x != 0 {
                root = x;
                width = 8
            }
        }
        let table = |address: usize| {
            if address == 0 {
                return None;
            }
            let header = core::slice::from_raw_parts(address as *const u8, 36);
            let size = word(header, 4) as usize;
            if !(36..=1048576).contains(&size) {
                return None;
            }
            let all = core::slice::from_raw_parts(address as *const u8, size);
            sum(all).then_some(all)
        };
        let root = table(root)?;
        if &root[..4] != if width == 4 { b"RSDT" } else { b"XSDT" } {
            return None;
        }
        let mut out = Tables::default();
        for e in root[36..].chunks_exact(width) {
            let mut a = [0; 8];
            a[..width].copy_from_slice(e);
            let Some(t) = table(u64::from_le_bytes(a) as usize) else {
                continue;
            };
            if &t[..4] != b"APIC" || t.len() < 44 {
                continue;
            }
            out.madt = true;
            out.apic = word(t, 36);
            let mut rest = &t[44..];
            while rest.len() >= 2 {
                let n = rest[1] as usize;
                if n < 2 || n > rest.len() {
                    return None;
                }
                if (rest[0] == 0 && n >= 8 && word(rest, 4) & 1 != 0)
                    || (rest[0] == 9 && n >= 16 && word(rest, 8) & 1 != 0)
                {
                    out.cpus += 1
                }
                rest = &rest[n..];
            }
        }
        Some(out)
    }
}
