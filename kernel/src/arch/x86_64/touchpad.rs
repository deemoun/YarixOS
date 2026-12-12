//! Synaptics new-absolute packets. Convert sensor coordinates into relative
//! motion, keeping fractional movement and never jumping on finger landing.
#[derive(Default)]
pub struct Pad {
    bytes: [u8; 6],
    used: usize,
    last: Option<(i32, i32)>,
    rem: (i32, i32),
    start: u64,
    travel: u32,
    clicked: bool,
}
#[derive(Default, Debug, PartialEq)]
pub struct Motion {
    pub dx: i32,
    pub dy: i32,
    pub buttons: u8,
    pub tap: bool,
}
impl Pad {
    pub const fn new() -> Self {
        Self {
            bytes: [0; 6],
            used: 0,
            last: None,
            rem: (0, 0),
            start: 0,
            travel: 0,
            clicked: false,
        }
    }
    pub fn feed(&mut self, b: u8, now: u64) -> Option<Motion> {
        if self.used == 3 && b & 0xc8 != 0xc0 {
            self.used = 0;
        }
        if self.used == 0 && b & 0xc8 != 0x80 {
            return None;
        }
        self.bytes[self.used] = b;
        self.used += 1;
        if self.used < 6 {
            return None;
        }
        self.used = 0;
        let [a, h, z, f, x, y] = self.bytes;
        let x = i32::from(x) + (i32::from(h & 15) << 8) + (i32::from(f & 16) << 8);
        let y = i32::from(y) + (i32::from(h >> 4) << 8) + (i32::from(f & 32) << 7);
        let mut m = Motion {
            buttons: a & 3,
            ..Motion::default()
        };
        if z < 20 {
            m.tap = self.last.take().is_some()
                && self.travel < 70
                && now.saturating_sub(self.start) < 230
                && !self.clicked
                && m.buttons == 0;
            self.rem = (0, 0);
        } else if let Some((px, py)) = self.last.replace((x, y)) {
            self.clicked |= m.buttons != 0;
            self.travel = self.travel.saturating_add(x.abs_diff(px) + y.abs_diff(py));
            if x.abs_diff(px) < 800 && y.abs_diff(py) < 800 {
                let (dx, dy) = (x - px + self.rem.0, py - y + self.rem.1);
                m.dx = dx / 5;
                m.dy = dy / 5;
                self.rem = (dx % 5, dy % 5);
            }
        } else {
            self.start = now;
            self.travel = 0;
            self.clicked = m.buttons != 0;
        }
        Some(m)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn packet(p: &mut Pad, x: u8, y: u8, z: u8, now: u64) -> Motion {
        [0x80, 0x45, z, 0xc0, x, y]
            .into_iter()
            .find_map(|v| p.feed(v, now))
            .unwrap()
    }
    #[test]
    fn lift_and_tap() {
        let mut p = Pad::new();
        assert_eq!(packet(&mut p, 20, 20, 60, 0), Motion::default());
        assert_eq!(
            packet(&mut p, 120, 70, 60, 10),
            Motion {
                dx: 20,
                dy: -10,
                ..Motion::default()
            }
        );
        assert!(!packet(&mut p, 0, 0, 0, 30).tap);
        assert_eq!(packet(&mut p, 5, 5, 45, 80), Motion::default());
        assert!(packet(&mut p, 0, 0, 0, 180).tap);
        assert!(!packet(&mut p, 0, 0, 0, 200).tap);
    }
    #[test]
    fn recover_after_lost_byte() {
        let mut p = Pad::new();
        for v in [0x80, 1, 2] {
            assert!(p.feed(v, 0).is_none())
        }
        assert_eq!(packet(&mut p, 40, 40, 40, 2), Motion::default());
        assert!(!packet(&mut p, 0, 0, 0, 500).tap);
    }
}
