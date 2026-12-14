//! Shared Linux AF_INET encoding. The native ABI uses host-order ports.
use yarixos_abi::SockAddr;

pub fn kind(flags: u64, protocol: u64) -> Option<u64> {
    if flags & !(0x80000 | 2048 | 15) != 0 {
        return None;
    }
    match (flags & 15, protocol) {
        (1, 0 | 6) => Some(1),
        (2, 0 | 17) => Some(2),
        _ => None,
    }
}

pub fn decode(raw: [u8; 16]) -> Option<SockAddr> {
    (raw[..2] == 2u16.to_ne_bytes()).then(|| {
        SockAddr::v4(
            [raw[4], raw[5], raw[6], raw[7]],
            u16::from_be_bytes([raw[2], raw[3]]),
        )
    })
}

pub fn encode(addr: SockAddr) -> [u8; 16] {
    let mut out = [0; 16];
    out[..2].copy_from_slice(&2u16.to_ne_bytes());
    out[2..4].copy_from_slice(&addr.port.to_be_bytes());
    out[4..8].copy_from_slice(&addr.addr[..4]);
    out
}

// Give libc an immutable resolver snapshot. Single-request keeps A and AAAA
// on the connected UDP path instead of requiring batched message syscalls.
pub fn snapshot(path: &str) -> Option<crate::linux_timezone::SnapshotFile> {
    use crate::linux_timezone::SnapshotFile;
    use alloc::string::String;
    use core::fmt::Write;
    #[cfg(target_arch = "x86_64")]
    if path == "/proc/meminfo" {
        let total = crate::bootinfo::get().ram.as_slice().iter().map(|(lo, hi)| (hi - lo) as u64).sum::<u64>() / 1024;
        let free = crate::memory::memory_info().free_ram / 1024;
        let text = alloc::format!("MemTotal: {total} kB\nMemFree: {free} kB\nMemAvailable: {free} kB\nBuffers: 0 kB\nCached: 0 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n");
        return Some(SnapshotFile::new(text.into_bytes(), 1));
    }
    // Avoid external DNS queries for the guest's own host name.
    if path == "/etc/hosts" {
        return Some(SnapshotFile::new(
            b"127.0.0.1 localhost yarix\n".to_vec(),
            1,
        ));
    }
    if path != "/etc/resolv.conf" {
        return SnapshotFile::open(path);
    }
    #[cfg(target_arch = "aarch64")]
    let info = crate::syscall::net::info();
    #[cfg(target_arch = "x86_64")]
    let info = crate::ethernet::info(crate::tasks::uptime_ms() * 1_000_000).base;
    let mut text = String::new();
    for dns in info.dns.iter().filter(|s| s.family == 4) {
        let ip = &dns.addr;
        let _ = writeln!(text, "nameserver {}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]);
    }
    text.push_str("options single-request timeout:3 attempts:2\n");
    let stamp = text
        .bytes()
        .fold(0u32, |v, b| v.wrapping_mul(31).wrapping_add(b as u32));
    Some(SnapshotFile::new(text.into_bytes(), stamp as u64))
}
