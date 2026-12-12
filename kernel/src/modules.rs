//! Lookup shared by native process loaders. Only verified bytes reach the ELF loader.
use alloc::{format, vec::Vec};
use yarixos_crypto::ed25519::VerifyingKey;
use yarix_update::{Arch, MAX_PAYLOAD, OVERHEAD};

pub fn executable(
    path: &str,
    arch: Arch,
    mut read: impl FnMut(&str, usize) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let name = match path {
        "/Applications/Calendar.app/bin/calendar" => "calendar",
        _ => path.strip_prefix("/bin/")?,
    };
    if !yarix_update::eligible(name) {
        return None;
    }
    let record = read(&format!("/data/modules/{name}/active"), 8)?;
    let (version, _) = yarix_update::state(&record)?;
    if version == 0 {
        return None;
    }
    let key = read("/etc/update.pub", 32)?;
    let key = VerifyingKey::from_bytes(key.as_slice().try_into().ok()?).ok()?;
    let mut data = read(
        &format!("/data/modules/{name}/{version}.pkg"),
        MAX_PAYLOAD + OVERHEAD,
    )?;
    let pkg = yarix_update::verify(&data, arch, &key).ok()?;
    if pkg.name != name || pkg.version != version {
        return None;
    }
    data.copy_within(OVERHEAD.., 0);
    data.truncate(data.len() - OVERHEAD);
    crate::bootlog::append(format!("Loaded signed module {name} version {version}\n").as_bytes());
    Some(data)
}
