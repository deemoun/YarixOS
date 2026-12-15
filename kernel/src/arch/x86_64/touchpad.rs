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
    width_mode: bool,
    scrolling: bool,
}
#[derive(Default, Debug, PartialEq)]
pub struct Motion {
    pub dx: i32,
    pub dy: i32,
    pub buttons: u8,
    pub tap: bool,
    pub wheel: i32,
    pub horizontal: i32,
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
            width_mode: false,
            scrolling: false,
        }
    }
    pub fn with_width_mode(enabled: bool) -> Self {
        Self {
            width_mode: enabled,
            ..Self::new()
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
        // In W mode, zero denotes two contacts. Skip guest/extended
        // packets instead of interpreting them as a change of position.
        let width = ((a & 0x30) >> 2) | ((a & 4) >> 1) | ((f >> 2) & 1);
        if self.width_mode && matches!(width, 2 | 3) {
            return None;
        }
        let scroll = self.width_mode && width == 0 && z >= 20;
        if z < 20 {
            self.scrolling = false;
            m.tap = self.last.take().is_some()
                && self.travel < 70
                && now.saturating_sub(self.start) < 230
                && !self.clicked
                && m.buttons == 0;
            self.rem = (0, 0);
        } else if let Some((px, py)) = self.last.replace((x, y)) {
            if scroll != self.scrolling {
                self.scrolling = scroll;
                self.rem = (0, 0);
                self.clicked = true;
                return Some(m);
            }
            self.clicked |= m.buttons != 0;
            self.travel = self.travel.saturating_add(x.abs_diff(px) + y.abs_diff(py));
            if x.abs_diff(px) < 800 && y.abs_diff(py) < 800 {
                let (dx, dy) = (x - px + self.rem.0, py - y + self.rem.1);
                if scroll {
                    m.horizontal = dx / 90;
                    m.wheel = -dy / 90;
                    self.rem = (dx % 90, dy % 90);
                    return Some(m);
                }
                m.dx = dx / 5;
                m.dy = dy / 5;
                self.rem = (dx % 5, dy % 5);
            }
        } else {
            self.start = now;
            self.travel = 0;
            self.scrolling = scroll;
            self.clicked = scroll || m.buttons != 0;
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
    fn two_contacts_scroll_without_tapping_or_jumping() {
        let mut p = Pad::with_width_mode(true);
        packet(&mut p, 0, 0, 50, 1);
        assert_eq!(packet(&mut p, 50, 60, 50, 2), Motion::default());
        let m = packet(&mut p, 110, 120, 50, 3);
        assert_eq!((m.horizontal, m.wheel, m.dx, m.dy), (1, 1, 0, 0));
        let one = [0x90, 0x45, 50, 0xc0, 9, 9]
            .into_iter()
            .find_map(|b| p.feed(b, 4))
            .unwrap();
        assert_eq!(one, Motion::default());
        assert!(!packet(&mut p, 0, 0, 0, 5).tap);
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
