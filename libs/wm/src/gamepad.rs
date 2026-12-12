//! Digital desktop profile for evdev gamepads. Output codes use the keyboard
//! and pointer evdev namespaces, so normal focus and capture still apply.
/// Per-controller state for merged stick, hat and button presses.
#[derive(Default)]
pub struct Pad {
    axes: [i8; 4],
    buttons: u16,
}
const KEYS: [u16; 13] = [105, 106, 103, 108, 28, 1, 19, 3, 30, 32, 0x110, 25, 2];
impl Pad {
    fn held(&self) -> u16 {
        let mut mask = self.buttons;
        for (i, &axis) in self.axes.iter().enumerate() {
            if axis != 0 {
                mask |= 1 << ((i % 2) * 2 + usize::from(axis > 0));
            }
        }
        mask
    }
    /// Apply one evdev event. Stick coordinates use -1000..1000, hats -1..1.
    pub fn feed(&mut self, ty: u16, code: u16, value: i32, mut emit: impl FnMut(u16, bool)) {
        let old = self.held();
        match (ty, code) {
            (0, 3) => *self = Self::default(), // SYN_DROPPED
            (3, 0 | 1) => {
                let a = &mut self.axes[code as usize];
                *a = if value.unsigned_abs() >= 500 || (*a != 0 && value.unsigned_abs() > 300) {
                    value.signum() as i8
                } else {
                    0
                };
            }
            (3, 16 | 17) => self.axes[(code - 14) as usize] = value.signum() as i8,
            (1, _) => {
                let i = match code {
                    0x222 => 0,
                    0x223 => 1,
                    0x220 => 2,
                    0x221 => 3,
                    0x130 => 4,
                    0x131 => 5,
                    0x133 => 6,
                    0x134 => 7,
                    0x136 => 8,
                    0x137 => 9,
                    0x139 => 10,
                    0x13b => 11,
                    0x138 => 12,
                    _ => return,
                };
                if value == 0 {
                    self.buttons &= !(1 << i)
                } else {
                    self.buttons |= 1 << i
                }
            }
            _ => return,
        }
        let new = self.held();
        for down in [false, true] {
            for (i, key) in KEYS.iter().enumerate() {
                let bit = 1 << i;
                if (old ^ new) & bit != 0 && (new & bit != 0) == down {
                    emit(*key, down);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directions_and_buttons() {
        let mut pad = Pad::default();
        let mut events = alloc::vec::Vec::new();
        for (ty, code, value) in [
            (3, 0, 400),
            (3, 0, 800),
            (3, 0, 350),
            (3, 16, 1),
            (3, 0, 0),
            (3, 16, -1),
            (1, 0x130, 1),
            (1, 0x130, 2),
            (0, 3, 0),
        ] {
            pad.feed(ty, code, value, |k, d| events.push((k, d)));
        }
        assert_eq!(
            events,
            [
                (106, true),
                (106, false),
                (105, true),
                (28, true),
                (105, false),
                (28, false)
            ]
        );
    }
}
