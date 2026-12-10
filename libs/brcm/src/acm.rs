//! Single CDC ACM function. Full speed only. Prototype VID/PID for local tests.
pub const DEVICE: [u8; 18] = [18, 1, 0, 2, 2, 0, 0, 64, 0x09, 0x12, 1, 0, 0, 1, 0, 0, 0, 1];
pub const CONFIG: [u8; 67] = [
    9, 2, 67, 0, 2, 1, 0, 0x80, 250, 9, 4, 0, 0, 1, 2, 2, 1, 0, 5, 36, 0, 16, 1, 5, 36, 1, 0, 1, 4,
    36, 2, 2, 5, 36, 6, 0, 1, 7, 5, 129, 3, 8, 0, 16, 9, 4, 1, 0, 2, 10, 0, 0, 0, 7, 5, 2, 2, 64,
    0, 0, 7, 5, 130, 2, 64, 0, 0,
];
pub enum Action<'a> {
    Reply(&'a [u8]),
    Address(u8),
    Configure(bool),
    Line,
    Open(bool),
    Stall,
}
pub struct Control {
    pub configured: bool,
    pub line: [u8; 7],
}
impl Control {
    pub const fn new() -> Self {
        Self {
            configured: false,
            line: [0, 194, 1, 0, 0, 0, 8],
        }
    }
    pub fn request(&self, s: [u8; 8]) -> Action<'_> {
        use Action::*;
        let n = u16::from_le_bytes([s[6], s[7]]) as usize;
        let data: &[u8] = match s {
            [128, 6, 0, 1, 0, 0, _, _] => &DEVICE,
            [128, 6, 0, 2, 0, 0, _, _] => &CONFIG,
            [0, 5, a, 0, 0, 0, 0, 0] if a < 128 => return Address(a),
            [0, 9, a, 0, 0, 0, 0, 0] if a <= 1 => return Configure(a == 1),
            [128, 8, 0, 0, 0, 0, 1, 0] => {
                if self.configured {
                    &[1]
                } else {
                    &[0]
                }
            }
            [128..=130, 0, 0, 0, _, 0, 2, 0] => &[0, 0],
            [129, 10, 0, 0, 0..=1, 0, 1, 0] => &[0],
            [33, 32, 0, 0, 0, 0, 7, 0] if self.configured => return Line,
            [161, 33, 0, 0, 0, 0, 7, 0] if self.configured => &self.line,
            [33, 34, b, 0, 0, 0, 0, 0] if self.configured => return Open(b & 1 != 0),
            _ => return Stall,
        };
        Reply(&data[..n.min(data.len())])
    }
}
#[test]
fn enumerate() {
    let mut c = Control::new();
    assert!(matches!(c.request([128,6,0,2,0,0,9,0]),Action::Reply(b) if b==&CONFIG[..9]));
    let mut tail = &CONFIG[..];
    let mut eps = 0;
    while !tail.is_empty() {
        assert!(tail[0] >= 2);
        eps += usize::from(tail[1] == 5);
        tail = &tail[tail[0] as usize..]
    }
    assert_eq!(eps, 3);
    assert!(matches!(
        c.request([33, 34, 1, 0, 0, 0, 0, 0]),
        Action::Stall
    ));
    c.configured = true;
    assert!(matches!(
        c.request([33, 34, 1, 0, 0, 0, 0, 0]),
        Action::Open(true)
    ));
    assert!(matches!(
        c.request([0, 5, 128, 0, 0, 0, 0, 0]),
        Action::Stall
    ));
}
