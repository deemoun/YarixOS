//! Native application profiles. Every field is mandatory. Policy travels in SpawnArgs.
use yarixos_abi::sandbox::*;
pub const MANIFEST: &str = include_str!("../../../assets/etc/sandbox.conf");
pub fn parse(line: &str) -> Option<u32> {
    let mut parts = line.split_whitespace();
    let data = match parts.next()? {
        "none" => 0,
        "ro" => DATA,
        "rw" => DATA | WRITE,
        _ => return None,
    };
    let network = match parts.next()? {
        "on" => NETWORK,
        "off" => 0,
        _ => return None,
    };
    let gui = match parts.next()? {
        "on" => GUI,
        "off" => 0,
        _ => return None,
    };
    let mib = parts.next()?.parse::<u8>().ok()?;
    let seconds = parts.next()?.parse::<u16>().ok()?;
    let bits = ENABLE | data | network | gui | (mib as u32) << 8 | (seconds as u32) << 16;
    (valid(bits) && parts.next().is_none()).then_some(bits)
}
pub fn default_for(path: &str) -> Option<u32> {
    MANIFEST
        .lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .find(|(name, _)| *name == path)
        .map(|(_, fields)| parse(fields).unwrap_or(ENABLE))
}
pub fn info(field: u64) -> i64 {
    crate::sys::syscall(yarixos_abi::sys::SANDBOX, [field, 0, 0, 0, 0, 0])
}
