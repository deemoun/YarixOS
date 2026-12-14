//! Signed userspace executable packages for the YarixOS base image.
#![no_std]
use yarixos_crypto::{
    ed25519::{Signature, SigningKey, VerifyingKey},
    hash::{Hash, Sha256},
};

const MAGIC: &[u8; 8] = b"YARIXPK1";
const HEADER: usize = 88;
const SIGNATURE: usize = 64;
pub const ABI: u16 = 1;
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;
pub const OVERHEAD: usize = HEADER + SIGNATURE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Arch {
    X86_64 = 62,
    Aarch64 = 183,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Name,
    Architecture,
    Abi,
    Signature,
    Digest,
}

pub struct Package<'a> {
    pub name: &'a str,
    pub version: u32,
    pub executable: &'a [u8],
}

fn valid_name(name: &[u8]) -> bool {
    (1..=32).contains(&name.len())
        && name[0].is_ascii_lowercase()
        && name
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

pub fn architecture(elf: &[u8]) -> Result<Arch, Error> {
    if elf.len() < 64
        || elf.len() > MAX_PAYLOAD
        || &elf[..7] != b"\x7fELF\x02\x01\x01"
        || elf[16..18] != 2u16.to_le_bytes()
    {
        return Err(Error::Format);
    }
    match u16::from_le_bytes([elf[18], elf[19]]) {
        62 => Ok(Arch::X86_64),
        183 => Ok(Arch::Aarch64),
        _ => Err(Error::Architecture),
    }
}

/// The host appends the unchanged ELF after this signed, fixed-size prefix.
pub fn sign(
    name: &str,
    version: u32,
    elf: &[u8],
    key: &SigningKey,
) -> Result<[u8; OVERHEAD], Error> {
    if !valid_name(name.as_bytes()) {
        return Err(Error::Name);
    }
    if version == 0 {
        return Err(Error::Format);
    }
    let arch = architecture(elf)?;
    let mut p = [0u8; OVERHEAD];
    p[..8].copy_from_slice(MAGIC);
    p[8..10].copy_from_slice(&(arch as u16).to_le_bytes());
    p[10..12].copy_from_slice(&ABI.to_le_bytes());
    p[12..16].copy_from_slice(&version.to_le_bytes());
    p[16..20].copy_from_slice(&(elf.len() as u32).to_le_bytes());
    p[20..20 + name.len()].copy_from_slice(name.as_bytes());
    p[56..HEADER].copy_from_slice(&Sha256::digest(elf));
    let sig = key.sign(&p[..HEADER]);
    p[HEADER..].copy_from_slice(&sig.to_bytes());
    Ok(p)
}

pub struct Release<'a> {
    pub name: &'a str,
    pub version: u32,
    pub length: usize,
    pub digest: [u8; 32],
}
/// A release index entry is the signed prefix of its corresponding package.
pub fn release<'a>(p: &'a [u8], arch: Arch, key: &VerifyingKey) -> Result<Release<'a>, Error> {
    if p.len() != OVERHEAD || &p[..8] != MAGIC || p[52..56] != [0; 4] {
        return Err(Error::Format);
    }
    let length = u32::from_le_bytes(p[16..20].try_into().unwrap()) as usize;
    if !(64..=MAX_PAYLOAD).contains(&length) {
        return Err(Error::Format);
    }
    let sig = Signature::from_bytes(p[HEADER..OVERHEAD].try_into().unwrap());
    key.verify_vartime(&p[..HEADER], &sig)
        .map_err(|_| Error::Signature)?;
    if p[10..12] != ABI.to_le_bytes() {
        return Err(Error::Abi);
    }
    if p[8..10] != (arch as u16).to_le_bytes() {
        return Err(Error::Architecture);
    }
    let field = &p[20..52];
    let len = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    if !valid_name(&field[..len]) || field[len..].iter().any(|b| *b != 0) {
        return Err(Error::Name);
    }

    let version = u32::from_le_bytes(p[12..16].try_into().unwrap());
    if version == 0 {
        return Err(Error::Format);
    }
    Ok(Release {
        length,
        digest: p[56..HEADER].try_into().unwrap(),
        name: core::str::from_utf8(&field[..len]).unwrap(),
        version,
    })
}

pub fn verify<'a>(p: &'a [u8], arch: Arch, key: &VerifyingKey) -> Result<Package<'a>, Error> {
    let prefix = p.get(..OVERHEAD).ok_or(Error::Format)?;
    let release = release(prefix, arch, key)?;
    let elf = &p[OVERHEAD..];
    if elf.len() != release.length {
        return Err(Error::Format);
    }
    if architecture(elf)? != arch {
        return Err(Error::Architecture);
    }
    if Sha256::digest(elf) != release.digest {
        return Err(Error::Digest);
    }
    Ok(Package {
        name: release.name,
        version: release.version,
        executable: elf,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_trust_and_target() {
        let key = SigningKey::from_seed(&[17; 32]);
        for (target, other) in [(Arch::X86_64, Arch::Aarch64), (Arch::Aarch64, Arch::X86_64)] {
            let mut elf = [0; 64];
            elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
            elf[16] = 2;
            elf[18] = target as u8;
            let mut package = [0; OVERHEAD + 64];
            package[..OVERHEAD].copy_from_slice(&sign("tool", 2, &elf, &key).unwrap());
            package[OVERHEAD..].copy_from_slice(&elf);
            assert_eq!(
                verify(&package, target, key.verifying_key())
                    .unwrap()
                    .version,
                2
            );
            assert_eq!(
                verify(&package, other, key.verifying_key()).err(),
                Some(Error::Architecture)
            );
            assert_eq!(
                verify(
                    &package,
                    target,
                    SigningKey::from_seed(&[18; 32]).verifying_key()
                )
                .err(),
                Some(Error::Signature)
            );
            package[OVERHEAD + 63] ^= 1;
            assert_eq!(
                verify(&package, target, key.verifying_key()).err(),
                Some(Error::Digest)
            );
        }
    }
}

/// Modules enabled in this base release. Keep recovery and privileged executables pinned.
pub const MODULES: &[&str] = &["module-version", "calendar"];
pub fn eligible(name: &str) -> bool {
    MODULES.contains(&name)
}
pub fn state(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() != 8 {
        return None;
    }
    Some((
        u32::from_le_bytes(bytes[..4].try_into().ok()?),
        u32::from_le_bytes(bytes[4..].try_into().ok()?),
    ))
}
pub mod ypkg;
pub mod imports;
