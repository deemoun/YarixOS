//! Retained controls and guest-painted child surfaces in parent coordinates.
use super::*;
type Ptr = (u16, u16);
pub(super) struct Child {
    pub title: String,
    pub proc: Ptr,
    pub id: u16,
    pub visible: bool,
    pub scrollbars: u16,
    pub parent: u16,
    pub rect: [i16; 4],
    pub class: String,
    pub style: u16,
    pub ops: Vec<Draw>,
    pub destroyed: bool,
}
impl Child {
    pub fn new(
        title: String,
        proc: Ptr,
        id: u16,
        parent: u16,
        class: &str,
        style: Ptr,
        rect: [u16; 4],
    ) -> Self {
        let [x, y, w, h] = rect;
        Self {
            title,
            proc,
            id,
            parent,
            class: class.to_ascii_uppercase(),
            scrollbars: (style.0 >> 4) & 3,
            visible: style.0 & 0x1000 != 0,
            style: style.1,
            rect: [x as i16, y as i16, w.min(4096) as i16, h.min(4096) as i16],
            ops: Vec::new(),
            destroyed: false,
        }
    }
    fn render(&self, ops: &mut Vec<Draw>, foreground: bool) {
        let [_, _, w, h] = self.rect;
        let gray = 0xc0c0c0;
        let mut x = 3;
        let mut y = 2;
        match self.class.as_str() {
            "STATIC" if matches!(self.style & 31, 4..=9) => {
                let c = [0, 0x808080, 0xffffff][(self.style as usize & 31).saturating_sub(4) % 3];
                ops.push(Draw::Rect(
                    0,
                    0,
                    w,
                    h,
                    c,
                    if self.style & 31 <= 6 { c } else { 0xffffff },
                ));
                return;
            }
            "STATIC" => {
                if h < 16 {
                    let size = h.clamp(6, 12);
                    ops.push(Draw::Text(
                        x,
                        (h - size).max(0) / 2,
                        self.title.replace('&', ""),
                        size as u16,
                        0,
                    ));
                    return;
                }
            }
            "TCHECKBOX" => {
                ops.push(Draw::Rect(0, 1, 10, 11, 0, 0xffffff));
                ops.push(Draw::Text(14, 0, self.title.replace('&', ""), 11, 0));
                return;
            }
            "CARD" => {
                ops.push(Draw::Rect(0, 0, w, h, 0x808080, 0x808080));
                return;
            }
            "BUTTON" | "TBUTTON" => {
                ops.push(Draw::Rect(0, 0, w, h, 0, gray));
                if matches!(self.style & 15, 2..=6 | 9) {
                    ops.push(Draw::Rect(2, 3, 13, 14, 0, 0xffffff));
                    x = 16;
                } else {
                    ops.push(Draw::Line(1, 1, w - 1, 1, 0xffffff));
                    x = ((w as i32 - self.title.len() as i32 * 7) / 2).max(1) as i16;
                }
                y = (h - 14).max(0) / 2;
            }
            "SCROLLBAR" => {
                ops.push(Draw::Rect(0, 0, w, h, 0, gray));
                if self.style & 1 != 0 {
                    ops.push(Draw::Rect(0, 0, w, w.min(h), 0, gray));
                    ops.push(Draw::Rect(0, (h - w).max(0), w, h, 0, gray));
                } else {
                    ops.push(Draw::Rect(0, 0, h.min(w), h, 0, gray));
                    ops.push(Draw::Rect((w - h).max(0), 0, w, h, 0, gray));
                }
                return;
            }
            "TPANEL" | "TMYPANEL" | "TPAGE" | "TNOTEBOOK" => {
                ops.push(Draw::Rect(0, 0, w, h, 0x808080, gray))
            }
            "EDIT" | "TLISTBOX" | "LISTBOX" | "COMBOBOX" | "TMYLISTBOX" | "TMYCOMBOBOX"
            | "TCOMBOBOX" => ops.push(Draw::Rect(0, 0, w, h, 0, 0xffffff)),
            "STATUS" | "TOOLBAR" => ops.push(Draw::Rect(0, 0, w, h, 0x808080, gray)),
            _ if self.parent == 0x300 => {
                ops.push(Draw::Rect(0, 0, w, h, 0, 0xffffff));
                ops.push(Draw::Rect(
                    1,
                    1,
                    w - 1,
                    20,
                    0,
                    if foreground { 0x000080 } else { 0x808080 },
                ));
                ops.push(Draw::Text(5, 2, self.title.clone(), 16, 0xffffff));
                return;
            }
            _ => return,
        }
        if self.class != "TPAGE" && !self.title.is_empty() {
            ops.push(Draw::Text(x, y, self.title.replace('&', ""), 14, 0))
        }
    }
}
impl Cpu {
    pub(super) fn add_child(&mut self, c: Child) -> Result<u16> {
        if self.user.children.len() >= 256 {
            return Err(Error::Limit);
        }
        let h = 0x400 + self.user.children.len() as u16;
        let paint = c.visible && c.proc != (0, 0) && c.parent != 0x300;
        self.user.children.push(c);
        if paint {
            self.paint_child(h);
        }
        Ok(h)
    }
    pub(super) fn child_bounds(&self, i: usize) -> Option<([i16; 2], [i16; 4])> {
        let (w, h) = self.client_size();
        let mut r = [0, 0, w.min(32767) as i16, h.min(32767) as i16];
        let mut path = [0usize; 64];
        let mut n = 0;
        let mut j = i;
        loop {
            let c = self.user.children.get(j)?;
            if !c.visible || c.destroyed || n >= path.len() {
                return None;
            }
            path[n] = j;
            n += 1;
            if matches!(c.parent, 1 | 0x300)
                || c.parent == 0 && c.class != "TAPPLICATION"
                || self
                    .user
                    .children
                    .get(c.parent.wrapping_sub(0x400) as usize)
                    .is_some_and(|owner| owner.class == "TAPPLICATION")
            {
                break;
            }
            j = c.parent.checked_sub(0x400)? as usize;
        }
        let (mut x, mut y) = (0i16, 0i16);
        for &k in path[..n].iter().rev() {
            let control = &self.user.children[k];
            let [mut a, mut b, mut w, mut h] = control.rect;
            // A Delphi notebook may retain the default form width even though
            // buttons have already been laid out for the larger page.
            let id = 0x400 + k as u16;
            let children = || {
                self.user
                    .children
                    .iter()
                    .filter(|c| c.visible && !c.destroyed && c.parent == id)
            };
            if w == 320 && h == 240 && children().any(|c| c.class == "TNOTEBOOK") {
                // Form resources can position buttons beyond the notebook's
                // initial client width. Include the active page in the bounds.
                for c in self
                    .user
                    .children
                    .iter()
                    .filter(|c| c.visible && !c.destroyed && c.class == "TBUTTON")
                {
                    if let Some(page) = self
                        .user
                        .children
                        .get(c.parent.wrapping_sub(0x400) as usize)
                        && page.class == "TPAGE"
                        && page.visible
                        && self
                            .user
                            .children
                            .get(page.parent.wrapping_sub(0x400) as usize)
                            .is_some_and(|book| book.parent == id)
                    {
                        w = w.max(c.rect[0].saturating_add(c.rect[2]).saturating_add(10));
                    }
                }
                for c in children() {
                    w = w.max(c.rect[0].saturating_add(c.rect[2]).saturating_add(8));
                    h = h.max(c.rect[1].saturating_add(c.rect[3]).saturating_add(8));
                }
                if w > 320 || h > 240 {
                    a = ((r[2] - w) / 2).max(0);
                    b = ((r[3] - h) / 2).max(0);
                }
            }
            if control.class == "TNOTEBOOK" && a == 0 {
                for sibling in self
                    .user
                    .children
                    .iter()
                    .filter(|c| c.parent == control.parent && c.visible && !c.destroyed)
                {
                    if sibling.class == "TLISTBOX" {
                        a = sibling.rect[2].saturating_add(5)
                    }
                    if sibling.class == "TPANEL" && sibling.rect[1] == 0 {
                        b = sibling.rect[3];
                    }
                }
            }
            if w == 320 && matches!(control.class.as_str(), "TPAGE" | "TNOTEBOOK") {
                w = r[2].saturating_sub(x).saturating_sub(a);
            }
            if control.parent == 1 && control.class == "TMYPANEL" && h == 0 && w > 0 {
                h = r[3].saturating_sub(48);
            }
            // Some split views create both columns at the origin before the
            // first resize. Use the splitter for drawing and hit testing.
            if control.parent == 1
                && a == 0
                && (control.class == "TMYLISTBOX"
                    || control.class == "TMYPANEL" && control.rect[3] == 0)
            {
                let siblings = || {
                    self.user.children.iter().enumerate().filter(|(_, c)| {
                        c.visible
                            && !c.destroyed
                            && c.parent == 1
                            && c.class == control.class
                            && c.rect[0] == 0
                            && (control.class == "TMYLISTBOX" || c.rect[3] == 0)
                    })
                };
                if siblings().count() == 2
                    && let Some(split) = self.user.children.iter().find(|c| {
                        c.parent == 1
                            && c.class == "TPANEL"
                            && c.rect[0] > 0
                            && c.rect[2] <= 5
                            && !c.destroyed
                    })
                {
                    if siblings().next().is_some_and(|(i, _)| i != k) {
                        a = split.rect[0].saturating_add(split.rect[2]);
                    }
                    if control.rect[3] == 0 {
                        h = r[3].saturating_sub(48)
                    } else {
                        b = 42;
                        h = 305.min(r[3].saturating_sub(92));
                    }
                }
            }
            x = x.saturating_add(a);
            y = y.saturating_add(b);
            r = [
                x.max(r[0]),
                y.max(r[1]),
                x.saturating_add(w).min(r[2]),
                y.saturating_add(h).min(r[3]),
            ];
            if r[2] <= r[0] || r[3] <= r[1] {
                return None;
            }
        }
        Some(([x, y], r))
    }
    // Keep handles stable while bringing the entire active subtree to front.
    pub(super) fn child_order(&self) -> impl DoubleEndedIterator<Item = (usize, &Child)> {
        // A form owned by a hidden application window floats above the frame.
        let active = self
            .user
            .children
            .iter()
            .rposition(|c| {
                c.visible
                    && !c.destroyed
                    && self
                        .user
                        .children
                        .get(c.parent.wrapping_sub(0x400) as usize)
                        .is_some_and(|owner| owner.class == "TAPPLICATION")
            })
            .map_or(self.user.workspace.active, |i| 0x400 + i as u16);
        let front = move |mut i: usize| {
            if active == 0 {
                return false;
            }
            for _ in 0..64 {
                if i + 0x400 == active as usize {
                    return true;
                }
                let Some(c) = self.user.children.get(i) else {
                    break;
                };
                let Some(parent) = c.parent.checked_sub(0x400) else {
                    break;
                };
                i = parent as usize;
            }
            false
        };
        let all = self.user.children.iter().enumerate();
        all.clone()
            .filter(move |(i, _)| !front(*i))
            .chain(all.filter(move |(i, _)| front(*i)))
    }
    pub(super) fn compose_children(&self, out: &mut Vec<Draw>) {
        let active = self.graphics.active_child();
        for (i, c) in self.child_order() {
            let Some(([x, y], r)) = self.child_bounds(i) else {
                continue;
            };
            if out.is_empty() {
                out.extend_from_slice(
                    active.map_or(&self.graphics.ops, |k| &self.user.children[k].ops),
                )
            }
            out.push(Draw::Clip(Some(r)));
            let start = out.len();
            if c.rect[2..] == [320, 240]
                && self
                    .user
                    .children
                    .iter()
                    .any(|ch| ch.parent == 0x400 + i as u16 && ch.class == "TNOTEBOOK")
            {
                out.push(Draw::Rect(
                    0,
                    0,
                    r[2].saturating_sub(x),
                    r[3].saturating_sub(y),
                    0,
                    0xc0c0c0,
                ));
            }
            c.render(out, 0x400 + i as u16 == self.user.workspace.active);
            out.extend_from_slice(if active == Some(i) {
                &self.graphics.ops
            } else {
                &c.ops
            });
            // Delphi uses short recessed panels as labels. Preserve the caption
            // over background paint, including the shareware challenge number.
            if c.class == "TPANEL" && c.title.len() == 1 && c.rect[3] <= 16 {
                out.push(Draw::Rect(0, 0, c.rect[2], c.rect[3], 0x000080, 0x000080));
                out.push(Draw::Text(4, 0, c.title.clone(), 14, 0xffffff));
            } else if c.class == "TPANEL" && !c.title.is_empty() && (10..=20).contains(&c.rect[3]) {
                out.push(Draw::Rect(0, 0, c.rect[2], c.rect[3], 0x808080, 0xffffff));
                out.push(Draw::Text(3, 0, c.title.clone(), 11, 0));
            }
            for op in &mut out[start..] {
                match op {
                    Draw::Scroll(a, b, u, v, ..)
                    | Draw::Line(a, b, u, v, _)
                    | Draw::Rect(a, b, u, v, _, _)
                    | Draw::XorRect(a, b, u, v, ..)
                    | Draw::Invert(a, b, u, v) => {
                        *a = a.saturating_add(x);
                        *b = b.saturating_add(y);
                        *u = u.saturating_add(x);
                        *v = v.saturating_add(y)
                    }
                    Draw::Text(a, b, ..) | Draw::Bitmap(a, b, ..) => {
                        *a = a.saturating_add(x);
                        *b = b.saturating_add(y)
                    }
                    Draw::Clip(_) => {}
                }
            }
            if c.scrollbars & 1 != 0 {
                out.push(Draw::Rect(
                    r[0],
                    r[3].saturating_sub(12),
                    r[2],
                    r[3],
                    0x808080,
                    0xc0c0c0,
                ));
            }
            if c.scrollbars & 2 != 0 {
                out.push(Draw::Rect(
                    r[2].saturating_sub(12),
                    r[1],
                    r[2],
                    r[3],
                    0x808080,
                    0xc0c0c0,
                ));
            }
            out.push(Draw::Clip(None));
        }
    }
    pub(super) fn child_event(&self, msg: u16, wp: u16, lo: u16, hi: u16) -> [u16; 5] {
        if matches!(msg, 0x100..=0x109)
            && let Some(child) = self
                .user
                .children
                .get(self.user.focus.wrapping_sub(0x400) as usize)
            && !child.destroyed
            && child.proc != (0, 0)
        {
            return [self.user.focus, msg, wp, lo, hi];
        }
        let (lo, hi) = if let Some([l, t, r, b]) = self.user.cursor_clip
            && matches!(msg, 0x200..=0x205)
        {
            (
                (lo as i16).clamp(l, r - 1) as u16,
                (hi as i16).clamp(t, b - 1) as u16,
            )
        } else {
            (lo, hi)
        };
        if matches!(msg, 0x200..=0x205) {
            let capture = self.user.capture;
            if capture == 1 {
                return [1, msg, wp, lo, hi];
            }
            if let Some(([x, y], _)) = self.child_bounds(capture.wrapping_sub(0x400) as usize) {
                return [
                    capture,
                    msg,
                    wp,
                    lo.wrapping_sub(x as u16),
                    hi.wrapping_sub(y as u16),
                ];
            }
            for (i, c) in self.child_order().rev() {
                let Some(([x, y], [l, t, r, b])) = self.child_bounds(i) else {
                    continue;
                };
                if !(l..r).contains(&(lo as i16)) || !(t..b).contains(&(hi as i16)) {
                    continue;
                }
                let h = 0x400 + i as u16;
                if matches!(c.class.as_str(), "BUTTON" | "TBUTTON") && msg == 0x202 {
                    return [c.parent, 0x111, c.id, h, 0];
                }
                if c.proc != (0, 0) {
                    return [
                        h,
                        msg,
                        wp,
                        lo.wrapping_sub(x as u16),
                        hi.wrapping_sub(y as u16),
                    ];
                }
                break;
            }
        }
        [1, msg, wp, lo, hi]
    }
}
impl Cpu {
    pub(super) fn child_size(&self, id: u16) -> (u16, u16) {
        self.user
            .children
            .get(id.wrapping_sub(0x400) as usize)
            .map_or_else(
                || self.client_size(),
                |c| (c.rect[2] as u16, c.rect[3] as u16),
            )
    }
}
