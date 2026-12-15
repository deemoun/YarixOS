//! Retain text as vectors when scrolling a document. A raw Scroll would
//! depend on the entire history of repaints preceding it.
use super::*;

type Area = [i16; 4];
fn intersect([l, t, r, b]: Area, a: Area) -> Option<Area> {
    let (l, t, r, b) = (l.max(a[0]), t.max(a[1]), r.min(a[2]), b.min(a[3]));
    (l < r && t < b).then_some([l, t, r, b])
}
pub(super) fn bounds(op: &Draw) -> Option<Area> {
    Some(match op {
        Draw::Rect(x, y, u, v, ..) | Draw::XorRect(x, y, u, v, ..) | Draw::Invert(x, y, u, v) => {
            [*x, *y, *u, *v]
        }
        Draw::Line(x, y, u, v, ..) => [
            (*x).min(*u),
            (*y).min(*v),
            x.max(u).saturating_add(1),
            y.max(v).saturating_add(1),
        ],
        Draw::Text(x, y, s, h, ..)
        | Draw::StyledText(x, y, s, h, ..)
        | Draw::FixedText(x, y, s, h, ..) => [
            *x,
            *y,
            x.saturating_add((s.len() * h.div_ceil(2) as usize).min(32767) as i16),
            y.saturating_add(*h as i16),
        ],
        Draw::Bitmap(x, y, w, p) if *w > 0 => [
            *x,
            *y,
            x.saturating_add(*w as i16),
            y.saturating_add((p.len() / *w as usize) as i16),
        ],
        _ => return None,
    })
}
pub(super) fn translate(ops: &mut Vec<Draw>, op: &Draw, limit: usize) -> bool {
    let &Draw::Scroll(l, t, r, b, 0, d) = op else {
        return false;
    };
    let shift = |y: i16| y.saturating_add(d);
    let dest = [l, shift(t), r, shift(b)];
    let mut clip = None;
    let mut copies = Vec::new();
    let mut text = false;
    for item in ops.iter() {
        if let Draw::Clip(area) = item {
            clip = *area;
            continue;
        }
        let Some(area) = bounds(item) else {
            return false;
        };
        let Some(vis) = intersect(area, clip.unwrap_or(area)) else {
            continue;
        };
        let Some([x, y, u, v]) = intersect(vis, [l, t, r, b]) else {
            continue;
        };
        let mut copy = item.clone();
        match &mut copy {
            Draw::Bitmap(_, a, ..) => *a = shift(*a),
            Draw::Line(_, a, _, b, ..)
            | Draw::Rect(_, a, _, b, ..)
            | Draw::XorRect(_, a, _, b, ..)
            | Draw::Invert(_, a, _, b) => {
                *a = shift(*a);
                *b = shift(*b);
            }
            Draw::Text(_, a, ..) | Draw::StyledText(_, a, ..) | Draw::FixedText(_, a, ..) => {
                text = true;
                *a = shift(*a);
            }
            _ => return false,
        }
        copies.push(([x, shift(y), u, shift(v)], copy));
    }
    if !text || clip.is_some() {
        return false;
    }
    // Discard hidden source layers. A row background can extend beyond
    // the scroll width and thus survive in the original display list.
    let mut covered: Vec<Area> = Vec::new();
    copies.reverse();
    copies.retain(|(area, item)| {
        if covered.iter().any(|a| intersect(*a, *area) == Some(*area)) {
            return false;
        }
        if matches!(item,Draw::Rect(..,pen,fill) if pen==fill) {
            let mut merged = *area;
            covered.retain(|a| {
                if a[0] == merged[0] && a[2] == merged[2] && a[1] <= merged[3] && merged[1] <= a[3]
                {
                    merged[1] = merged[1].min(a[1]);
                    merged[3] = merged[3].max(a[3]);
                    false
                } else {
                    true
                }
            });
            covered.push(merged);
        }
        true
    });
    // Only replace a raster copy when the source supplies its background.
    if !covered.contains(&dest) || ops.len() + copies.len() * 2 + 1 > limit {
        return false;
    }
    // Snapshot before removing overwritten output (the bands can overlap).
    clip = None;
    ops.retain(|item| {
        if let Draw::Clip(area) = item {
            clip = *area;
            return true;
        }
        let Some(area) = bounds(item) else {
            return true;
        };
        intersect(area, clip.unwrap_or(area)).is_some_and(|v| intersect(v, dest) != Some(v))
    });
    for (area, copy) in copies.into_iter().rev() {
        ops.push(Draw::Clip(Some(area)));
        ops.push(copy);
    }
    ops.push(Draw::Clip(None));
    ops.dedup_by(|next, prev| {
        if matches!((&*next, &*prev), (Draw::Clip(_), Draw::Clip(_))) {
            *prev = next.clone();
            true
        } else {
            false
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repaint_does_not_erase_scrolled_source() {
        let mut g = Graphics::default();
        let row = Draw::Rect(0, 12, 120, 24, 0xffffff, 0xffffff);
        g.record(row.clone()).unwrap();
        g.record(Draw::Clip(Some([4, 12, 90, 24]))).unwrap();
        let effects = FontEffects {
            bold: true,
            italic: true,
            ..Default::default()
        };
        g.record(Draw::StyledText(
            4,
            12,
            "hello".into(),
            12,
            0,
            true,
            effects,
        ))
        .unwrap();
        g.record(Draw::Clip(None)).unwrap();
        g.record(Draw::Scroll(0, 12, 120, 24, 0, -12)).unwrap();
        g.record(row).unwrap();
        assert!(g.ops.iter().any(
            |op| matches!(op,Draw::StyledText(4,0,s,12,0,true,e) if s=="hello" && *e==effects)
        ));
        assert!(!g.ops.iter().any(|op| matches!(op, Draw::Scroll(..))));
    }

    #[test]
    fn raster_fallback_keeps_source_until_replay() {
        let mut g = Graphics::default();
        let src = Draw::Rect(0, 0, 10, 10, 0, 0);
        g.record(src.clone()).unwrap();
        g.record(Draw::Scroll(0, 0, 10, 10, 10, 0)).unwrap();
        g.record(Draw::Rect(0, 0, 10, 10, 1, 1)).unwrap();
        assert_eq!(g.ops.first(), Some(&src));
    }
}
