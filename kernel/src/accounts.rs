//! Gate verifier access by the immutable image selected during native spawn.
//! Caller-controlled argv, process labels and inherited handles confer no role.
use yarix_fs::{BlockDevice, Error, Fs, Result};
use yarixos_abi::identity::*;
pub fn authorized(role: u32, caller: u32, target: u32, op: u64) -> bool {
    if account(target).is_none() && !(1002..65534).contains(&target) {
        return false;
    }
    match (role, op) {
        (4, GET) => !matches!(target, 100 | 65534),
        (4, SWITCH) => target == 1000 || (1002..65534).contains(&target),
        (3, SWITCH) => target == 0,
        (3, GET) => target == caller,
        (SU, SWITCH) => true,
        (SU, GET) => !matches!(target, 100 | 65534),
        (PASSWD, GET | REPLACE) => !matches!(target, 100 | 65534) && (caller == 0 || caller == target),
        _ => false,
    }
}
/// The dot in the record name excludes it from the ordinary SECRET_* namespace.
/// A change includes the previous verifier to detect concurrent password changes.
pub fn record<D: BlockDevice>(fs: &mut Fs<D>, target: u32, change: Option<&[u8]>) -> Result<[u8; 48]> {
    let name = alloc::format!("/.secrets/.password-{target}");
    let current = fs.as_user(0, |fs| match fs.resolve(&name) {
        Err(Error::NotFound) => Ok([0; 48]),
        Err(e) => Err(e),
        Ok(i) => {
            if fs.stat(i)?.size != 48 {
                return Err(Error::Corrupt);
            }
            let mut bytes = [0; 48];
            if fs.read_at(i, 0, &mut bytes)? != 48 {
                return Err(Error::Corrupt);
            }
            Ok(bytes)
        }
    })?;
    if let Some(pair) = change {
        if pair.len() != 96 || pair[..48] != current || pair[48..] == [0; 48] {
            return Err(Error::Access);
        }
        fs.as_user(1000, |fs| fs.mkdir_all("/.secrets"))?;
        fs.as_user(0, |fs| {
            let tmp = alloc::format!("{name}.new");
            if fs.resolve(&tmp).is_ok() {
                fs.remove(&tmp)?;
            }
            let i = fs.write_file(&tmp, &pair[48..])?;
            fs.set_mode(i, 0o600)?;
            fs.rename_path(&tmp, &name)?;
            fs.sync()
        })?;
    }
    Ok(current)
}

pub fn memberships(uid: u32, db: Option<alloc::vec::Vec<u8>>) -> alloc::vec::Vec<u32> {
    let Some(db) = db else {
        return yarix_fs::permissions::groups(uid).to_vec();
    };
    let key = alloc::format!("m {uid} ");
    core::str::from_utf8(&db)
        .unwrap_or("")
        .lines()
        .filter_map(|l| l.strip_prefix(&key)?.parse().ok())
        .collect()
}
