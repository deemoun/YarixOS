use alloc::format;
use core::fmt::Write;
use yarixos_rt::{cli::Io, fs};
use yarix_update::Package;

pub const ROOT: &str = "/data/modules";
type Result<T> = core::result::Result<T, &'static str>;

fn state(name: &str) -> Result<(u32, u32)> {
    if !yarix_update::eligible(name) {
        return Err("module is not enabled in this base image");
    }
    let path = format!("{ROOT}/{name}/active");
    match fs::metadata(&path) {
        Err(yarixos_rt::Error::NOT_FOUND) => Ok((0, 0)),
        Err(_) => Err("cannot inspect activation record"),
        Ok(_) => yarix_update::state(&super::bounded(&path, 8)?).ok_or("damaged activation record"),
    }
}

fn publish(name: &str, active: u32, previous: u32) -> Result<()> {
    let mut record = [0; 8];
    record[..4].copy_from_slice(&active.to_le_bytes());
    record[4..].copy_from_slice(&previous.to_le_bytes());
    replace(&format!("{ROOT}/{name}/active"), &record)
}
fn replace(path: &str, bytes: &[u8]) -> Result<()> {
    let tmp = format!("{path}.{}.tmp", yarixos_rt::start::pid());
    fs::write(&tmp, bytes).map_err(|_| "cannot stage update")?;
    fs::rename(&tmp, path).map_err(|_| "cannot publish update")?;
    fs::sync().map_err(|_| "cannot commit update")
}
pub fn install(pkg: &Package<'_>, bytes: &[u8]) -> Result<()> {
    if !yarix_update::eligible(pkg.name) {
        return Err("module is not enabled in this base image");
    }
    let dir = format!("{ROOT}/{}", pkg.name);
    let (current, _) = state(pkg.name)?;
    if pkg.version <= current {
        return Err("version already active or older");
    }
    let path = format!("{dir}/{}.pkg", pkg.version);
    let stage = match fs::metadata(&path) {
        Ok(_)
            if super::bounded(&path, yarix_update::MAX_PAYLOAD + yarix_update::OVERHEAD)?
                != bytes =>
        {
            return Err("different package already uses this version");
        }
        Ok(_) => false,
        Err(yarixos_rt::Error::NOT_FOUND) => true,
        Err(_) => return Err("cannot inspect installed package"),
    };
    fs::raw::snapshot("auto").map_err(|_| "cannot save pre-update snapshot")?;
    fs::create_dir_all(&dir).map_err(|_| "cannot create module directory")?;
    if stage { replace(&path, bytes)?; }
    publish(pkg.name, pkg.version, current)
}
pub fn rollback(name: &str) -> Result<()> {
    let (current, previous) = state(name)?;
    if current == 0 && previous == 0 {
        return Err("no installed version");
    }
    if previous != 0 {
        let data = super::bounded(
            &format!("{ROOT}/{name}/{previous}.pkg"),
            yarix_update::MAX_PAYLOAD + yarix_update::OVERHEAD,
        )?;
        let p = super::verified(&data)?;
        if p.name != name || p.version != previous {
            return Err("rollback package mismatch");
        }
    }
    publish(name, previous, current)
}
pub fn status(io: &mut Io, name: &str) -> Result<()> {
    let (active, previous) = state(name)?;
    let _ = writeln!(
        io.out,
        "{name} active={active} previous={previous} (0 = base)"
    );
    Ok(())
}
pub fn list(io: &mut Io) -> Result<()> {
    for name in yarix_update::MODULES {
        status(io, name)?;
    }
    Ok(())
}
