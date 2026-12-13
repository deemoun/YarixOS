use alloc::vec::Vec;

use yarixos_http::{
    http::{self, Options, Request},
    url::Url,
};
use yarixos_rt::{time::Duration, tls::HttpsConnector};

pub fn fetch(source: &str, limit: usize) -> Result<Vec<u8>, &'static str> {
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

