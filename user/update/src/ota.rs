use alloc::vec::Vec;
use core::fmt::Write;
use yarixos_http::{
    http::{self, Options, Request},
    url::Url,
};
use yarixos_rt::{cli::Io, time::Duration, tls::HttpsConnector};

fn fetch(source: &str, limit: usize) -> Result<Vec<u8>, &'static str> {
    if !source.starts_with("https://") {
        return Err("HTTPS package URL required");
    }
    let url = Url::parse(source).map_err(|_| "invalid URL")?;
    let mut net = HttpsConnector::new(None);
    net.connect_timeout = Duration::from_secs(30);
    net.read_timeout = Some(Duration::from_secs(30));
    let options = Options {
        follow_redirects: false,
        max_redirects: 0,
    };
    let mut response = http::fetch(
        &mut net,
        Request::get(url),
        &options,
        "YarixOS updater",
        &mut |_| {},
    )
    .map_err(|_| "HTTPS request failed")?;
    if response.head.status != 200 {
        return Err("package server did not return HTTP 200");
    }
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let n = response
            .read(&mut chunk)
            .map_err(|_| "incomplete package transfer")?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > limit {
            return Err("package too large");
        }
        bytes.try_reserve(n).map_err(|_| "out of memory")?;
        bytes.extend_from_slice(&chunk[..n]);
    }
    Ok(bytes)
}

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
