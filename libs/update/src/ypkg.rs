//! YPKG v1. A signed fixed header covers the manifest, target, payload size and SHA-256.
use super::{
    Arch, Error, Hash, Sha256, Signature, SigningKey, VerifyingKey, architecture, valid_name,
};
pub const HEADER: usize = 512;
const SIG: usize = HEADER - 64;
pub const MAGIC: &[u8; 8] = b"YARIXAP1";
pub const NET: u8 = 1;
pub const GUI: u8 = 2;
pub const READ: u8 = 4;
pub const WRITE: u8 = 8;
pub const WORKERS: u8 = 16;
pub fn name(s: &str) -> bool {
    valid_name(s.as_bytes())
}
#[derive(Debug, Clone, Copy)]
pub struct Manifest<'a> {
    pub linux: bool,
    pub library: bool,
    pub name: &'a str,
    pub version: u32,
    pub rights: u8,
    pub mib: u8,
    pub percent: u8,
    pub seconds: u16,
    pub dependencies: &'a str,
}
impl<'a> Manifest<'a> {
    pub fn parse(text: &'a str) -> Result<Self, Error> {
        let mut it = text.split(' ');
        let mut field = || it.next().ok_or(Error::Format);
        let id = field()?;
        let version = field()?.parse().map_err(|_| Error::Format)?;
        let mut rights = 0;
        let caps = field()?;
        if caps != "none" {
            for cap in caps.split(',') {
                let bit = match cap {
                    "net" => NET,
                    "gui" => GUI,
                    "read" => READ,
                    "write" => WRITE | READ,
                    "threads" => WORKERS,
                    _ => return Err(Error::Format),
                };
                if rights & bit != 0 {
                    return Err(Error::Format);
                }
                rights |= bit;
            }
        }
        let mib = field()?.parse().map_err(|_| Error::Format)?;
        let percent = field()?.parse().map_err(|_| Error::Format)?;
        let seconds = field()?.parse().map_err(|_| Error::Format)?;
        let dependencies = field()?;
        let kind = it.next();
        let library = kind == Some("library");
        let linux = match kind {
            Some("library") if rights == 0 => false,
            None => false,
            Some("linux") if rights & (NET | GUI | WRITE) == 0 => true,
            _ => return Err(Error::Format),
        };
        if !name(id)
            || version == 0
            || mib == 0
            || !(1..=100).contains(&percent)
            || it.next().is_some()
        {
            return Err(Error::Format);
        }
        if dependencies != "-" {
            for dep in dependencies.split(',') {
                let (n, v) = dep.split_once('@').ok_or(Error::Format)?;
                if !name(n) || n == id || v.parse::<u32>().unwrap_or(0) == 0 {
                    return Err(Error::Format);
                }
            }
        }
        Ok(Self {
            linux,
            library,
            name: id,
            version,
            rights,
            mib,
            percent,
            seconds,
            dependencies,
        })
    }
    pub fn deps(&self) -> impl Iterator<Item = (&'a str, u32)> {
        self.dependencies.split(',').filter_map(|x| {
            let (n, v) = x.split_once('@')?;
            Some((n, v.parse().ok()?))
        })
    }
}
// Linux PIE executables use ET_DYN. Keep the native OTA validator unchanged.
fn target(text: &str, elf: &[u8]) -> Result<Arch, Error> {
    let m = Manifest::parse(text)?;
    if m.library {
        let view = yarixos_abi::dso::Image::parse(elf, *elf.get(18).ok_or(Error::Format)?)
            .ok_or(Error::Format)?;
        let soname = view.soname.ok_or(Error::Format)?;
        if soname
            .strip_prefix("lib")
            .and_then(|s| s.split_once(".so."))
            .is_none_or(|(id, v)| id != m.name || v.parse::<u32>().unwrap_or(0) == 0)
        {
            return Err(Error::Format);
        }
        for dep in view.needed() {
            if !m.deps().any(|(id, _)| {
                dep.strip_prefix("lib")
                    .and_then(|s| s.split_once(".so."))
                    .is_some_and(|(name, _)| name == id)
            }) {
                return Err(Error::Format);
            }
        }
    }
    if (m.linux || m.library) && elf.get(16..18) == Some(&[3, 0]) {
        if elf.len() > super::MAX_PAYLOAD {
            return Err(Error::Format);
        }
        let mut header = [0; 64];
        header.copy_from_slice(elf.get(..64).ok_or(Error::Format)?);
        header[16] = 2;
        architecture(&header)
    } else {
        architecture(elf)
    }
}
pub fn sign(text: &str, elf: &[u8], key: &SigningKey) -> Result<[u8; HEADER], Error> {
    Manifest::parse(text)?;
    if text.len() > SIG - 48 {
        return Err(Error::Format);
    }
    let mut h = [0; HEADER];
    h[..8].copy_from_slice(MAGIC);
    h[8..10].copy_from_slice(&(target(text, elf)? as u16).to_le_bytes());
    h[10..12].copy_from_slice(&(text.len() as u16).to_le_bytes());
    h[12..16].copy_from_slice(&(elf.len() as u32).to_le_bytes());
    h[16..48].copy_from_slice(&Sha256::digest(elf));
    h[48..48 + text.len()].copy_from_slice(text.as_bytes());
    let signature = key.sign(&h[..SIG]);
    h[SIG..].copy_from_slice(&signature.to_bytes());
    Ok(h)
}
pub fn verify<'a>(
    data: &'a [u8],
    arch: Arch,
    key: &VerifyingKey,
) -> Result<(&'a str, [u8; 32]), Error> {
    let (h, elf) = data.split_at_checked(HEADER).ok_or(Error::Format)?;
    if &h[..8] != MAGIC || h[12..16] != (elf.len() as u32).to_le_bytes() {
        return Err(Error::Format);
    }
    if h[8..10] != (arch as u16).to_le_bytes() {
        return Err(Error::Architecture);
    }
    key.verify_vartime(
        &h[..SIG],
        &Signature::from_bytes(h[SIG..].try_into().unwrap()),
    )
    .map_err(|_| Error::Signature)?;
    let hash = Sha256::digest(elf);
    if h[16..48] != hash {
        return Err(Error::Digest);
    }
    let len = u16::from_le_bytes(h[10..12].try_into().unwrap()) as usize;
    let text = core::str::from_utf8(h[48..SIG].get(..len).ok_or(Error::Format)?)
        .map_err(|_| Error::Format)?;
    if target(text, elf)? != arch {
        return Err(Error::Architecture);
    }
    Ok((text, hash))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_permissions() {
        let mut elf = [0u8; 80];
        elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        elf[16] = 2;
        elf[18] = 62;
        let key = SigningKey::from_seed(&[7; 32]);
        let text = "demo 1 gui,write 64 50 30 base@1";
        let h = sign(text, &elf, &key).unwrap();
        let mut b = [0; HEADER + 80];
        b[..HEADER].copy_from_slice(&h);
        b[HEADER..].copy_from_slice(&elf);
        let check = |d: &[u8]| verify(d, Arch::X86_64, key.verifying_key()).map(|_| ());
        assert_eq!(check(&b), Ok(()));
        let mut pie = elf;
        pie[16] = 3;
        assert!(sign(text, &pie, &key).is_err());
        assert!(sign("tool 1 write 32 50 0 - linux", &pie, &key).is_err());
        let mut package = b;
        package[..HEADER]
            .copy_from_slice(&sign("tool 1 read,threads 32 50 0 - linux", &pie, &key).unwrap());
        package[HEADER..].copy_from_slice(&pie);
        assert_eq!(check(&package), Ok(()));
        b[58] ^= 1;
        assert_eq!(check(&b), Err(Error::Signature));
        b[58] ^= 1;
        b[HEADER + 70] ^= 1;
        assert_eq!(check(&b), Err(Error::Digest));
        assert!(Manifest::parse("demo 1 all 32 100 0 -").is_err());
        assert!(Manifest::parse("demo 1 net 32 101 0 -").is_err());
        assert!(Manifest::parse("demo 1 net 32 50 0 ../x@2").is_err());
    }
}
