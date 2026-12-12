use super::*;
use lzma_rust2::{Read, XzReader};
use yarixos_archive::tar::{Event, Kind, Reader};

const LIMIT: usize = 64 << 20;
fn unpack(out: &mut Out, name: &str, data: &[u8]) -> Result<Vec<u8>> {
    match name.rsplit('.').next() {
        Some("tar") => Ok(data.to_vec()),
        Some("gz") => yarixos_flate::gzip::decompress(data, LIMIT).map_err(|_| BAD),
        Some("xz") => {
            let mut r = XzReader::new_mem_limit(data, false, 32768);
            let mut buf = [0; 8192];
            let mut out = Vec::new();
            loop {
                let n = r.read(&mut buf).map_err(|_| BAD)?;
                if n == 0 {
                    return Ok(out);
                }
                if out.len() + n > LIMIT {
                    return Err(Error::TOO_BIG);
                }
                out.extend_from_slice(&buf[..n]);
            }
        }
        _ => {
            say!(out, "Requires tar, gzip or xz compression");
            Err(BAD)
        }
    }
}
fn members(
    data: &[u8],
    mut consume: impl FnMut(&str, &[u8], Option<&str>) -> Result<()>,
) -> Result<()> {
    let mut reader = Reader::new();
    for (i, b) in data.chunks_exact(512).enumerate() {
        if let Event::Entry(e) = reader.block(b.try_into().unwrap()).map_err(|_| BAD)? {
            let path = core::str::from_utf8(&e.name)
                .map_err(|_| BAD)?
                .trim_start_matches("./")
                .trim_end_matches('/');
            if path.is_empty() {
                continue;
            }
            if path.split('/').any(|p| matches!(p, "" | "." | "..")) {
                return Err(BAD);
            }
            let body = data[(i + 1) * 512..].get(..e.size as usize).ok_or(BAD)?;
            match e.kind {
                Kind::File => consume(path, body, None)?,
                Kind::Link(_) => consume(
                    path,
                    body,
                    Some(core::str::from_utf8(&e.link).map_err(|_| BAD)?),
                )?,
                Kind::Dir => (),
                _ => return Err(BAD),
            }
        }
    }
    reader.finish().map_err(|_| BAD)
}
pub fn extract(
    out: &mut Out,
    bytes: &[u8],
    root: &str,
    choice: Option<&str>,
) -> Result<(String, Option<String>)> {
    let mut rest = bytes.strip_prefix(b"!<arch>\n").ok_or(BAD)?;
    let mut id = None;
    let mut payload = None;
    let mut version = false;
    while !rest.is_empty() {
        let h = rest.get(..60).ok_or(BAD)?;
        if &h[58..] != b"`\n" {
            return Err(BAD);
        }
        let name = core::str::from_utf8(&h[..16])
            .map_err(|_| BAD)?
            .trim()
            .trim_end_matches('/');
        let n = core::str::from_utf8(&h[48..58])
            .map_err(|_| BAD)?
            .trim()
            .parse::<usize>()
            .map_err(|_| BAD)?;
        rest = &rest[60..];
        let body = rest.get(..n).ok_or(BAD)?;
        rest = rest.get(n + n % 2..).ok_or(BAD)?;
        if name == "debian-binary" {
            version = body == b"2.0\n"
        }
        if name.starts_with("control.tar") {
            members(&unpack(out, name, body)?, |p, d, _| {
                if p == "control" {
                    let t = core::str::from_utf8(d).map_err(|_| BAD)?;
                    let field = |k: &str| {
                        t.lines()
                            .find_map(|l| l.strip_prefix(k))
                            .map(str::trim)
                            .ok_or(BAD)
                    };
                    let arch = field("Architecture:")?;
                    let package = field("Package:")?;
                    say!(out, "{} {} ({})", package, field("Version:")?, arch);
                    if arch != "all"
                        && arch
                            != if cfg!(target_arch = "aarch64") {
                                "arm64"
                            } else {
                                "amd64"
                            }
                    {
                        say!(out, "Wrong architecture");
                        return Err(BAD);
                    }
                    id = Some(format!("deb.{}", package.replace('+', "_")));
                } else if matches!(p, "preinst" | "postinst" | "prerm" | "postrm") {
                    say!(out, "Skipping maintainer script {p}")
                }
                Ok(())
            })?
        }
        if name.starts_with("data.tar") {
            payload = Some((name, body))
        }
    }
    let id = id.ok_or(BAD)?;
    if !version || !valid(&id) {
        return Err(BAD);
    }
    let (name, body) = payload.ok_or(BAD)?;
    let mut links = Vec::new();
    let mut programs = Vec::new();
    members(&unpack(out, name, body)?, |p, d, link| {
        let leaf = p.rsplit('/').next().unwrap();
        let library = (p.starts_with("usr/lib/") || p.starts_with("lib/")) && leaf.contains(".so");
        let binary = p.starts_with("usr/bin/") || p.starts_with("bin/");
        if library || binary {
            if !valid(leaf) {
                return Err(BAD);
            }
            let folder = if library { "lib" } else { "bin" };
            let dest = format!("{root}/{folder}/{leaf}");
            if let Some(target) = link {
                let source = target.rsplit('/').next().ok_or(BAD)?;
                if !valid(source) {
                    return Err(BAD);
                }
                links.push((format!("{root}/{folder}/{source}"), dest));
            } else if d.starts_with(b"\x7fELF") {
                needed(out, d, binary)?;
                fs::File::create_new(&dest)?.write_all(d)?;
                if binary {
                    fs::chmod(&dest, 0o755)?;
                    say!(out, "Program {leaf}");
                    programs.push(String::from(leaf))
                }
            }
        }
        Ok(())
    })?;
    for (src, dst) in links {
        if fs::exists(&src) && !fs::exists(&dst) {
            fs::copy(&src, &dst)?;
        }
    }
    let entry = match choice {
        Some(c) => Some(programs.into_iter().find(|s| s == c).ok_or(BAD)?),
        None => programs.into_iter().next(),
    };
    if entry.is_none() && fs::read_dir(&format!("{root}/lib"))?.next().is_none() {
        say!(out, "No supported ELF files");
        return Err(BAD);
    }
    Ok((id, entry))
}
