//! Shared logical client layout for guest MDI children and File Manager views.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Cascade,
    Horizontal,
    Vertical,
}
impl Layout {
    pub fn rect(self, i: usize, n: usize, w: i16, h: i16) -> [i16; 4] {
        let (w, h) = (w.max(1), h.max(1));
        let n = n.clamp(1, 64) as i32;
        let i = (i as i32).clamp(0, n - 1);
        let split = |len: i16| {
            let edge = |j: i32| (len as i32 * j / n) as i16;
            (edge(i), (edge(i + 1) - edge(i)).max(1))
        };
        match self {
            Self::Horizontal => {
                let (y, b) = split(h);
                [0, y, w, b]
            }
            Self::Vertical => {
                let (x, a) = split(w);
                [x, 0, a, h]
            }
            Self::Cascade => {
                let step = 22.min(w.min(h) / (2 * n as i16));
                let inset = step * (n as i16 - 1);
                let p = step * i as i16;
                [p, p, w - inset, h - inset]
            }
        }
    }
}
