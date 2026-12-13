//! One bounded request per connection to init. No persistent client process.
use crate::{
    service,
    time::{Duration, Instant},
};
use alloc::{string::String, vec::Vec};
pub const CONFIG: &str = include_str!("../../../assets/etc/services.conf");
pub fn names() -> impl Iterator<Item = &'static str> {
    CONFIG
        .lines()
        .filter_map(|line| line.split('#').next()?.split_whitespace().next())
}
pub fn request(command: &str) -> Result<String, String> {
    let call = || -> crate::Result<Vec<u8>> {
        let channel = service::connect("services")?;
        channel.write(command.as_bytes(), &mut Vec::new())?;
        let mut data = Vec::new();
        channel.recv(
            &mut data,
            &mut Vec::new(),
            Some(Instant::now() + Duration::from_secs(2)),
        )?;
        Ok(data)
    };
    let data = call().map_err(|e| alloc::format!("service manager unavailable ({e:?})"))?;
    let text = String::from_utf8(data).map_err(|_| String::from("invalid response"))?;
    match text.strip_prefix("! ") {
        Some(e) => Err(e.into()),
        None => Ok(text),
    }
}

pub fn crash_report() -> String {
    use core::fmt::Write;
    let mut data = [0u64; 14];
    if crate::fs::raw::identity(
        crate::abi::identity::CRASH_TRACE,
        data.as_mut_ptr() as u64,
        112,
    )
    .is_err()
    {
        return "No crash recorded for this account".into();
    }
    let mut out = alloc::format!(
        "PID {}  Signal {}  {}",
        data[0],
        data[1],
        core::env!("CARGO_PKG_VERSION")
    );
    for (i, pc) in data[2..].iter().enumerate() {
        if *pc == 0 {
            break;
        }
        let _ = write!(out, "\n#{i}  {pc:#x}");
    }
    out
}
