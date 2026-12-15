//! Select a complementary boot HID interface from the same configuration.
//! The primary input owns the first ring. A second boot device can use
//! the otherwise idle OUT ring on HID-only slots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Companion {
    pub interface: u8,
    pub endpoint: u8,
    pub packet: usize,
    pub interval: u32,
    pub kind: usize,
}

pub fn find(
    mut bytes: &[u8],
    primary: usize,
    interface: u8,
    endpoint: u8,
    speed: u32,
) -> Option<Companion> {
    if !matches!(primary, 1 | 2) {
        return None;
    }
    let kind = 3 - primary;
    let mut selected = None;
    while bytes.len() >= 2 {
        let n = usize::from(bytes[0]);
        if n < 2 || n > bytes.len() {
            return None;
        }
        let (d, rest) = bytes.split_at(n);
        bytes = rest;
        match d[1] {
            4 => {
                selected =
                    if n >= 9 && d[2] != interface && d[3] == 0 && d[5..8] == [3, 1, kind as u8] {
                        Some(d[2])
                    } else {
                        None
                    }
            }
            5 if n >= 7
                && selected.is_some()
                && d[2] & 0xf0 == 0x80
                && d[2] & 15 != 0
                && d[2] != endpoint
                && d[3] & 3 == 3
                && d[6] != 0 =>
            {
                let packet = u16::from_le_bytes([d[4], d[5]]) as usize;
                if !(if kind == 1 { 8 } else { 3 }..=64).contains(&packet) {
                    continue;
                }
                let interval = if speed <= 2 {
                    3 + d[6].ilog2()
                } else {
                    d[6].min(16) as u32 - 1
                };
                return Some(Companion {
                    interface: selected?,
                    endpoint: d[2],
                    packet,
                    interval,
                    kind,
                });
            }
            _ => {}
        }
    }
    None
}

#[test]
fn composite_and_malformed() {
    let mut config = [
        9, 4, 0, 0, 1, 3, 1, 1, 0, 7, 5, 129, 3, 8, 0, 10, 9, 4, 1, 0, 1, 3, 1, 2, 0, 7, 5, 130, 3,
        4, 0, 8,
    ];
    assert_eq!(find(&config, 1, 0, 129, 1).unwrap().endpoint, 130);
    assert_eq!(find(&config, 2, 1, 130, 3).unwrap().kind, 1);
    for n in 0..config.len() {
        assert!(find(&config[..n], 1, 0, 129, 1).is_none());
    }
    for (index, bad) in [
        (16, 0),
        (18, 0),
        (19, 1),
        (23, 1),
        (27, 129),
        (27, 2),
        (29, 2),
        (31, 0),
    ] {
        let old = config[index];
        config[index] = bad;
        assert!(find(&config, 1, 0, 129, 1).is_none());
        config[index] = old;
    }
}
