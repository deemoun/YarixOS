//! Sparse, row-major placement. Each occupied row needs just one 16-bit mask.
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Axis {
    pub start: Option<u8>,
    pub end: Option<u8>,
    pub span: Option<u8>,
}
fn line(v: &str) -> Option<u8> {
    v.parse::<u8>().ok().filter(|n| (1..=64).contains(n))
}
impl Axis {
    pub fn merge(&mut self, s: Self) {
        self.start = s.start.or(self.start);
        if s.span.is_some() || s.end.is_some() {
            self.span = s.span;
            self.end = s.end;
        }
    }
    pub fn set(&mut self, prop: &str, v: &str) {
        let (a, b) = if prop.ends_with("-end") {
            ("", v)
        } else {
            v.split_once('/').unwrap_or((v, ""))
        };
        let a = a.trim();
        let b = b.trim();
        if let Some(n) = line(a) {
            self.start = Some(n)
        }
        if let Some(n) = b
            .strip_prefix("span ")
            .or_else(|| a.strip_prefix("span "))
            .and_then(|s| line(s.trim()))
        {
            self.span = Some(n.min(16));
            self.end = None;
        } else if let Some(n) = line(b).or_else(|| (b == "-1").then_some(u8::MAX)) {
            self.end = Some(n);
            self.span = None;
        }
    }
    fn resolve(self, tracks: usize) -> (Option<usize>, usize) {
        let mut pos = self.start.map(|n| usize::from(n - 1).min(tracks - 1));
        let mut span = usize::from(self.span.unwrap_or(1)).min(tracks);
        if let Some(end) = self.end {
            let end = usize::from(end - 1).min(tracks);
            if let Some(start) = pos {
                span = end.saturating_sub(start).max(1)
            } else {
                pos = Some(end.saturating_sub(span));
            }
        }
        if let Some(start) = pos {
            span = span.min(tracks - start)
        }
        (pos, span)
    }
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Cell {
    pub col: usize,
    pub row: usize,
    pub cols: usize,
    pub rows: usize,
}
pub fn place(
    columns: usize,
    explicit_rows: usize,
    inputs: impl Iterator<Item = (Axis, Axis)>,
) -> Vec<Cell> {
    let n = columns.clamp(1, 16);
    let mut cells: Vec<_> = inputs
        .map(|(x, y)| {
            let (col, cols) = x.resolve(n);
            let (row, rows) = y.resolve(if y.end == Some(u8::MAX) {
                explicit_rows.clamp(1, 16)
            } else {
                64
            });
            Cell {
                col: col.unwrap_or(usize::MAX),
                row: row.unwrap_or(usize::MAX),
                cols,
                rows,
            }
        })
        .collect();
    let mut used = Vec::<u16>::new();
    // Reserve explicitly positioned items before filling remaining cells.
    for phase in 0..3 {
        let (mut x, mut y) = (0, 0);
        for c in &mut cells {
            let fixed_x = c.col != usize::MAX;
            let fixed_y = c.row != usize::MAX;
            if (if !fixed_y {
                2
            } else if fixed_x {
                0
            } else {
                1
            }) != phase
            {
                continue;
            }
            if fixed_y {
                x = 0;
                y = c.row
            }
            if fixed_x {
                if !fixed_y && c.col < x {
                    y += 1
                }
                x = c.col;
            }
            loop {
                if x + c.cols > n {
                    // No implicit columns beyond the template. Defer a crowded
                    // row to the linear auto-placement pass instead of rescanning.
                    if phase == 1 {
                        c.row = usize::MAX;
                        break;
                    }
                    x = 0;
                    y += 1;
                }
                if y + c.rows > used.len() {
                    used.resize(y + c.rows, 0)
                }
                let mask = (((1u32 << c.cols) - 1) << x) as u16;
                let rows = &mut used[y..y + c.rows];
                if phase == 0 || rows.iter().all(|r| r & mask == 0) {
                    for r in rows {
                        *r |= mask
                    }
                    c.col = x;
                    c.row = y;
                    x += c.cols;
                    break;
                }
                if fixed_x { y += 1 } else { x += 1 }
            }
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn span_reserves_future_rows() {
        let a = Axis::default();
        let mut tall = a;
        tall.set("grid-row", "span 2");
        let mut right = a;
        right.set("grid-column", "2 / 4");
        let mut first = a;
        first.set("grid-row", "1");
        let cells = place(
            3,
            0,
            [(a, tall), (a, a), (right, first), (a, a), (a, a)].into_iter(),
        );
        assert_eq!(
            cells.iter().map(|c| (c.col, c.row)).collect::<Vec<_>>(),
            [(0, 0), (1, 1), (1, 0), (2, 1), (0, 2)]
        );
        assert_eq!(cells[2].cols, 2);
    }
    #[test]
    fn full_width_and_narrow_grid() {
        let mut x = Axis::default();
        x.set("grid-column", "1 / -1");
        for n in [1, 3, 16] {
            let cells = place(n, 0, [(x, Axis::default()); 2].into_iter());
            assert_eq!((cells[1].row, cells[1].cols), (1, n));
        }
    }

    #[test]
    fn explicit_last_line_and_crowded_rows() {
        let mut y = Axis::default();
        y.set("grid-row", "1 / -1");
        let a = Axis::default();
        let cells = place(1, 3, [(a, y); 3].into_iter());
        assert_eq!(
            cells.iter().map(|c| (c.row, c.rows)).collect::<Vec<_>>(),
            [(0, 3), (3, 3), (6, 3)]
        );
    }
}
