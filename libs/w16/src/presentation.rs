//! Desktop policy and the logical-to-physical transform used by canvas hosts.

/// Services still unavailable in the English 3.11 accessories. Both popup
/// dispatch and keyboard shortcuts must honor the same restrictions.
pub fn unavailable_commands(file: &str) -> &'static [u16] {
    if file.eq_ignore_ascii_case("PACKAGER.EXE") {
        &[523, 545]
    } else if file.eq_ignore_ascii_case("TERMINAL.EXE") {
        &[1281, 1282]
    } else {
        &[]
    }
}

/// Center an aspect-preserving guest canvas inside a physical client area.
pub struct CanvasFit {
    pub rect: [i32; 4],
    guest: [i32; 2],
}
impl CanvasFit {
    pub fn new(guest: [i32; 2], physical: [i32; 2]) -> Self {
        let [w, h] = guest.map(|n| n.clamp(1, 32767));
        let [a, b] = physical.map(|n| n.clamp(1, 32767));
        let width = a.min(b * w / h).max(1);
        let height = b.min(a * h / w).max(1);
        Self {
            rect: [(a - width) / 2, (b - height) / 2, width, height],
            guest: [w, h],
        }
    }
    pub fn pointer(&self, x: i16, y: i16, down: bool) -> Option<(u16, u16)> {
        let [l, t, w, h] = self.rect;
        let (u, v) = (i32::from(x) - l, i32::from(y) - t);
        if down && (!(0..w).contains(&u) || !(0..h).contains(&v)) {
            return None;
        }
        let map = |v: i32, extent: i32, n: i32| {
            if v >= extent {
                (n - 1) as u16
            } else {
                (v.max(0) * n / extent) as u16
            }
        };
        Some((map(u, w, self.guest[0]), map(v, h, self.guest[1])))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letterboxed_drags() {
        for scale in [100, 150, 200] {
            let f = CanvasFit::new([640, 480], [8 * scale, 6 * scale + 40]);
            assert_eq!(
                f.pointer((4 * scale) as i16, (3 * scale + 20) as i16, true),
                Some((320, 240))
            );
            assert_eq!(f.pointer(5, 10, true), None);
            assert_eq!(f.pointer(-2, 10, false), Some((0, 0)));
            assert_eq!(f.pointer(1900, 1270, false), Some((639, 479)));
            let f = CanvasFit::new([640, 480], [8 * scale + 80, 6 * scale]);
            assert_eq!(f.pointer(39, 0, true), None);
            assert_eq!(f.pointer(40, 0, true), Some((0, 0)));
        }
    }
    #[test]
    fn unavailable_services() {
        for (name, id) in [
            ("terminal.exe", 1281),
            ("TERMINAL.EXE", 1282),
            ("PACKAGER.EXE", 523),
            ("packager.exe", 545),
        ] {
            assert!(unavailable_commands(name).contains(&id));
            assert!(!unavailable_commands("WRITE.EXE").contains(&id));
        }
    }
}
