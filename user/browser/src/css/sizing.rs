//! Bounded track sizing. Percentages are hundredths of a percent, so resizing
//! uses integer arithmetic and never rescales a resolved physical length.
use super::length;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Px(i16),
    Percent(u16),
    Auto,
}
impl Size {
    pub fn parse(v: &str) -> Option<Self> {
        if v == "auto" {
            return Some(Self::Auto);
        }
        if let Some(s) = v.strip_suffix('%') {
            let n = s.parse::<f32>().ok()?;
            return (n.is_finite() && n >= 0.)
                .then_some(Self::Percent((n.min(100.) * 100. + 0.5) as u16));
        }
        length(v).map(Self::Px)
    }
    pub fn resolve(self, base: i32, px: impl Fn(i32) -> i32) -> Option<i32> {
        match self {
            Self::Px(n) => Some(px(n as i32)),
            Self::Percent(p) if base >= 0 => Some(((base as i64 * p as i64 + 5000) / 10000) as i32),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Track {
    Length(Size),
    Fraction(u16, i16),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracks(Vec<Track>, Option<(i16, bool)>);
impl Tracks {
    pub fn parse(mut s: &str) -> Option<Self> {
        // The common responsive card pattern needs no general CSS expression evaluator.
        if let Some(args) = s.strip_prefix("repeat(").and_then(|v| v.strip_suffix(')'))
            && let Some((mode, pattern)) = args.split_once(',')
            && let Some(pair) = pattern
                .trim()
                .strip_prefix("minmax(")
                .and_then(|v| v.strip_suffix(')'))
        {
            let (min, max) = pair.rsplit_once(',')?;
            let min = if let Some(args) = min
                .trim()
                .strip_prefix("min(")
                .and_then(|v| v.strip_suffix(')'))
            {
                let (percent, n) = args.split_once(',')?;
                if percent.trim() != "100%" {
                    return None;
                }
                n
            } else {
                min
            };
            let min = length(min.trim())?;
            if max.trim() != "1fr" {
                return None;
            }
            match mode.trim() {
                "auto-fit" | "auto-fill" if min > 0 => {
                    return Some(Self(Vec::new(), Some((min, mode.trim() == "auto-fit"))));
                }
                n if min == 0 => {
                    let count = n.parse::<usize>().ok()?;
                    return (1..=16)
                        .contains(&count)
                        .then(|| Self(alloc::vec![Track::Fraction(100,0);count], None));
                }
                _ => return None,
            }
        }
        let mut out = Vec::new();
        while !s.trim().is_empty() {
            s = s.trim_start();
            let mut minimum = 0;
            let (times, token) = if let Some(r) = s.strip_prefix("minmax(") {
                let (pair, rest) = r.split_once(')')?;
                let (min, max) = pair.split_once(',')?;
                minimum = length(min.trim())?;
                s = rest;
                (1, max.trim())
            } else if let Some(r) = s.strip_prefix("repeat(") {
                let (args, rest) = r.split_once(')')?;
                s = rest;
                let (n, v) = args.split_once(',')?;
                (n.trim().parse::<usize>().ok()?, v.trim())
            } else {
                let end = s.find(char::is_whitespace).unwrap_or(s.len());
                let word = &s[..end];
                s = &s[end..];
                (1, word)
            };
            if times == 0 || times > 16 - out.len() {
                return None;
            }
            let track = if let Some(f) = token.strip_suffix("fr") {
                let n = f.parse::<f32>().ok()?;
                if !n.is_finite() || n <= 0. {
                    return None;
                }
                Track::Fraction((n * 100. + 0.5).clamp(1., 10000.) as u16, minimum)
            } else if token == "auto" {
                Track::Fraction(100, 0)
            } else {
                Track::Length(Size::parse(token)?)
            };
            out.extend(core::iter::repeat_n(track, times));
        }
        (!out.is_empty()).then_some(Self(out, None))
    }
    pub fn sizes(&self, extent: i32, gap: i32, items: usize, px: impl Fn(i32) -> i32) -> Vec<i32> {
        if let Some((minimum, fit)) = self.1 {
            let capacity =
                ((extent + gap) / (px(minimum as i32).max(1) + gap)).clamp(1, 16) as usize;
            let n = if fit {
                capacity.min(items.max(1))
            } else {
                capacity
            } as i32;
            let room = (extent - (n - 1) * gap).max(n);
            return (0..n).map(|k| room * (k + 1) / n - room * k / n).collect();
        }
        let mut room = (extent - gap * (self.0.len() as i32 - 1)).max(0);
        let mut weights = 0;
        let mut sizes = Vec::with_capacity(self.0.len());
        for &track in &self.0 {
            match track {
                Track::Length(n) => {
                    let v = n.resolve(extent, &px).unwrap_or(0);
                    room -= v;
                    sizes.push(v.max(1))
                }
                Track::Fraction(weight, _) => {
                    weights += weight as i32;
                    sizes.push(0)
                }
            }
        }
        // Freeze tracks whose proportional share would violate their minimum.
        while weights > 0 {
            let mut changed = false;
            for (track, size) in self.0.iter().zip(&mut sizes) {
                if let Track::Fraction(weight, min) = *track
                    && min > 0
                    && *size == 0
                {
                    let floor = px(min as i32).max(1);
                    if (room as i64 * weight as i64) < floor as i64 * weights as i64 {
                        *size = floor;
                        weights -= weight as i32;
                        room -= floor;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for (track, size) in self.0.iter().zip(&mut sizes) {
            if let Track::Fraction(weight, _) = *track
                && *size == 0
            {
                *size = ((room.max(0) as i64 * weight as i64 / weights as i64) as i32).max(1);
                weights -= weight as i32;
                room -= *size;
            }
        }
        sizes
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub basis: i32,
    pub grow: i32,
    pub shrink: i32,
    pub width: i32,
}
/// Share remaining space with cumulative rounding. On overflow, weight
/// shrink by the basis and freeze items that reach the one-pixel floor.
pub fn distribute(slots: &mut [Slot], capacity: i32) -> i32 {
    let mut free = capacity;
    for s in slots.iter_mut() {
        s.width = s.basis.max(1);
        free -= s.width;
    }
    if free >= 0 {
        let mut total = slots.iter().map(|s| s.grow).sum::<i32>();
        for s in slots.iter_mut() {
            if total == 0 {
                break;
            }
            let extra = (free as i64 * s.grow as i64 / total as i64) as i32;
            s.width += extra;
            free -= extra;
            total -= s.grow;
        }
        return free;
    }
    // Limit work for adversarial styles with many different shrink factors.
    for _ in 0..8 {
        let mut total = slots
            .iter()
            .filter(|s| s.width > 1)
            .map(|s| s.basis as i64 * s.shrink as i64)
            .sum::<i64>();
        if total == 0 || free >= 0 {
            break;
        }
        let mut deficit = -free;
        for s in slots.iter_mut() {
            if total == 0 {
                break;
            }
            if s.width <= 1 {
                continue;
            }
            let weight = s.basis as i64 * s.shrink as i64;
            let share = (deficit as i64 * weight / total) as i32;
            let take = share.min(s.width - 1);
            s.width -= take;
            free += take;
            deficit -= share;
            total -= weight;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracks_use_available_space_once() {
        let grid = Tracks::parse("25% 50px 1fr 2fr").unwrap();
        assert_eq!(grid.sizes(600, 10, 4, |n| 2 * n), [150, 100, 106, 214]);
        let thirds = Tracks::parse("repeat(3, minmax(0, 1fr))").unwrap();
        assert_eq!(thirds.sizes(100, 3, 3, |n| n), [31, 31, 32]);
        assert!(Tracks::parse("repeat(17, 1fr)").is_none());
        assert!(Tracks::parse("repeat(0, 1fr)").is_none());
    }
    #[test]
    fn responsive_columns() {
        let grid = Tracks::parse("repeat(auto-fit, minmax(120px, 1fr))").unwrap();
        assert_eq!(grid.sizes(480, 12, 5, |n| n), [152, 152, 152]);
        assert_eq!(grid.sizes(480, 12, 2, |n| n), [234, 234]);
        assert_eq!(grid.sizes(110, 12, 5, |n| n), [110]);
    }
    #[test]
    fn flex_rounding_and_shrink() {
        let mut slots = [
            Slot {
                basis: 100,
                grow: 1,
                shrink: 0,
                width: 0,
            },
            Slot {
                basis: 100,
                grow: 2,
                shrink: 1,
                width: 0,
            },
        ];
        distribute(&mut slots, 261);
        assert_eq!(slots.map(|s| s.width), [120, 141]);
        distribute(&mut slots, 130);
        assert_eq!(slots.map(|s| s.width), [100, 30]);
        slots[0].shrink = 2;
        distribute(&mut slots, 140);
        assert_eq!(slots.map(|s| s.width), [60, 80]);
    }
    #[test]
    fn percentage_needs_a_definite_reference() {
        let pct = Size::parse("37.5%").unwrap();
        assert_eq!(pct.resolve(400, |v| v * 2), Some(150));
        assert_eq!(pct.resolve(-1, |v| v), None);
        assert!(Size::parse("-10%").is_none());
    }
}
