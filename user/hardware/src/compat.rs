//! Match hardware families independently of the actual driver binding.
//! The PCI inventory packs the vendor in the upper half of ids.
pub fn pci(ids: u32, class: u32) -> Option<&'static str> {
    Some(match (ids >> 16, ids & 65535, class) {
        (0x8086, _, c) if c >> 16 == 3 => "Intel graphics · firmware display only",
        (0x10de, _, c) if c >> 16 == 3 => "NVIDIA graphics · firmware display only",
        (0x1002, _, c) if c >> 16 == 3 => "AMD graphics · firmware display only",
        (0x14e4, _, c) if c >> 8 == 0x0280 => "Broadcom wireless · no native PCI radio driver",
        (0x8086, _, c) if c >> 8 == 0x0280 => "Intel wireless · no native PCI radio driver",
        (0x8086, 0x1008 | 0x100e | 0x100f, 0x020000) => "Intel e1000",
        (0x8086, 0x10d3, 0x020000) => "Intel e1000e",
        (0x10ec, 0x8139, 0x020000) => "Realtek RTL8139",
        (0x10ec, 0x8169, 0x020000) => "Realtek RTL8169",
        (_, _, 0x0c0320) => "EHCI · no native driver",
        (_, _, 0x0c0330) => "xHCI · USB input, storage and playback",
        (_, _, 0x040300) => "HD Audio · codec routing required",
        (_, _, 0x010802) => "NVMe · namespace 1",
        _ => return None,
    })
}

/// Instantaneous estimate. Unknown units, idle, conflicting state and
/// missing ACPI data are never presented as zero minutes.
pub fn minutes(state: u32, remaining: u32, full: u32, rate: u32, unit: u32) -> Option<u64> {
    if unit > 1 || matches!(rate, 0 | u32::MAX) || matches!(full, 0 | u32::MAX) || remaining > full
    {
        return None;
    }
    let amount = match state & 3 {
        1 => remaining,
        2 => full - remaining,
        _ => return None,
    };
    Some((u64::from(amount) * 60).div_ceil(u64::from(rate)))
}

#[test]
fn battery_estimates() {
    assert_eq!(minutes(1, 3000, 4000, 1000, 1), Some(180));
    assert_eq!(minutes(2, 3000, 4000, 1000, 0), Some(60));
    for (s, r) in [(0, 30), (3, 60), (1, 0), (2, u32::MAX)] {
        assert_eq!(minutes(s, 3000, 4000, r, 1), None)
    }
    assert_eq!(minutes(1, u32::MAX, 4000, 200, 0), None);
}
#[test]
fn pci_class_and_vendor() {
    assert!(pci(0x808610d3, 0x020000).unwrap().contains("e1000e"));
    assert!(pci(0x808610d3, 0x060400).is_none());
    assert!(pci(0x14e40000, 0x028000).unwrap().contains("wireless"));
    assert!(pci(0x80860000, 0x030000).unwrap().contains("firmware"));
}
