use core::fmt::Write;
use yarixos_rt::cli::Io;
use super::fetch::fetch;
pub fn download(io: &mut Io, source: &str, install: bool) -> Result<(), &'static str> {
    let index = fetch(source, yarix_update::OVERHEAD)?;
    let release = yarix_update::release(&index, super::target_arch(), &super::release_key()?)
        .map_err(|_| "invalid signed release index")?;
    if !yarix_update::eligible(release.name) {
        return Err("unsupported module");
    }
    if install {
        let (base, _) = source.rsplit_once('/').ok_or("invalid index URL")?;
        let url = alloc::format!("{base}/{}-{}.pkg", release.name, release.version);
        let bytes = fetch(&url, release.length + yarix_update::OVERHEAD)?;
        if !bytes.starts_with(&index) {
            return Err("package does not match release index");
        }
        let pkg = super::verified(&bytes)?;
        super::store::install(&pkg, &bytes)?;
    }
    let _ = writeln!(io.out, "{} {}", release.name, release.version);
    Ok(())
}
