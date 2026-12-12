//! Read the firmware RSDP and root table before replacing the firmware mapping.
#[derive(Default)]
pub struct Tables {
    pub batteries: crate::battery::Batteries,
    pub sleep: Option<Sleep>,
    pub madt: bool,
    pub cpus: usize,
    pub apic: u32,
}
/// Legacy ACPI fixed-hardware sleep registers and firmware-defined S5 values.
#[derive(Clone, Copy)]
pub struct Sleep {
    ports: [u16; 2],
    types: [u16; 2],
    smi: u16,
    enable: u8,
}
impl Sleep {
    pub fn off(self) {
        use core::arch::asm;
        // SAFETY: these I/O registers come from the validated firmware FADT.
        unsafe {
            let read = |port: u16| {
                let value: u16;
                asm!("in ax, dx", in("dx") port, out("ax") value, options(nomem, nostack));
                value
            };
            if read(self.ports[0]) & 1 == 0 {
                if self.smi == 0 || self.enable == 0 {
                    return;
                }
                asm!("out dx, al", in("dx") self.smi, in("al") self.enable, options(nomem, nostack));
                for _ in 0..100_000 {
                    if read(self.ports[0]) & 1 != 0 {
                        break;
                    }
                    core::hint::spin_loop();
                }
                if read(self.ports[0]) & 1 == 0 {
                    return;
                }
            }
            for (port, ty) in self.ports.into_iter().zip(self.types) {
                if port != 0 {
                    let value = (read(port) & !(7 << 10)) | (ty << 10) | (1 << 13);
                    asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack));
                }
            }
        }
    }
}

// Decode a static Name (_S5, Package (...)) with bounded AML package lengths.
fn sleep_types(aml: &[u8]) -> Option<[u16; 2]> {
    for (i, name) in aml.windows(5).enumerate() {
        if name != b"_S5_\x12" || !(aml[..i].ends_with(&[8]) || aml[..i].ends_with(&[8, 0x5c])) {
            continue;
        }
        let pkg = aml.get(i + 5..)?;
        let lead = *pkg.first()?;
        let extra = usize::from(lead >> 6);
        let mut len = usize::from(lead & if extra == 0 { 63 } else { 15 });
        for (j, b) in pkg.get(1..1 + extra)?.iter().enumerate() {
            len |= usize::from(*b) << (4 + j * 8);
        }
        let mut bytes = pkg.get(1 + extra..len)?.iter().copied();
        if bytes.next()? < 2 {
            continue;
        }
        let mut value = || match bytes.next()? {
            n @ 0..=1 => Some(n),
            0x0a => bytes.next(),
            _ => None,
        };
        let (a, b) = (value()?, value()?);
        if a < 8 && b < 8 {
            return Some([a.into(), b.into()]);
        }
    }
    None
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
            out.batteries.1.table(t);
            if &t[..4] == b"SSDT" {
                out.batteries.scan(&t[36..]);
            }
            if &t[..4] == b"FACP" && t.len() >= 116 && t[89] >= 2 {
                let dsdt = t
                    .get(140..148)
                    .and_then(|v| v.try_into().ok())
                    .map(u64::from_le_bytes)
                    .filter(|p| *p != 0)
                    .unwrap_or(word(t, 40).into());
                let dsdt = table(dsdt as usize);
                if let Some(d) = dsdt
                    && &d[..4] == b"DSDT"
                {
                    out.batteries.scan(&d[36..]);
                }
                if let Some(dsdt) = dsdt
                    && &dsdt[..4] == b"DSDT"
                    && let Some(types) = sleep_types(&dsdt[36..])
                    && let (Ok(a), Ok(b), Ok(smi)) = (
                        u16::try_from(word(t, 64)),
                        u16::try_from(word(t, 68)),
                        u16::try_from(word(t, 48)),
                    )
                    && a != 0
                {
                    out.sleep = Some(Sleep {
                        ports: [a, b],
                        types,
                        smi,
                        enable: t[52],
                    });
                }
            }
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
