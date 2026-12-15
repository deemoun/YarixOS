//! Retained controls and guest-painted child surfaces in parent coordinates.
use super::*;
type Ptr = (u16, u16);
pub(super) struct Child {
    pub title: String,
    pub list: Option<alloc::boxed::Box<list::List>>,
    pub proc: Ptr,
    pub id: u16,
    pub visible: bool,
    pub scrollbars: u16,
    pub parent: u16,
    pub rect: [i16; 4],
    pub class: String,
    pub style: u16,
    pub high_style: u16,
    pub tools: Vec<(i16, i16, u16)>,
    pub image: u16,
    pub font: u16,
    // Drawing through GetDC is preserved until an explicit erase or replacement.
    pub direct: bool,
    pub ops: Vec<Draw>,
    pub destroyed: bool,
    pub edit_range: Option<(usize, usize)>,
    pub destroying: bool,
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
            list: list::List::new(class, style.1),
            proc,
            id,
            parent,
            class: class.to_ascii_uppercase(),
            scrollbars: (style.0 >> 4) & 3,
            visible: style.0 & 0x1000 != 0,
            style: style.1,
            high_style: style.0,
            rect: [x as i16, y as i16, w.min(4096) as i16, h.min(4096) as i16],
            tools: Vec::new(),
            image: 0,
            font: 0,
            direct: false,
            ops: Vec::new(),
            destroyed: false,
            destroying: false,
            edit_range: class.eq_ignore_ascii_case("EDIT").then_some((0, 0)),
        }
    }
    // A maximized child extends its outer frame beyond the workspace.
    // Child positions and device contexts start inside that frame.
    pub(super) fn client_rect(&self) -> [i16; 4] {
        let [x, y, w, h] = self.rect;
        if self.class == "COMBOBOX" && self.style & 3 >= 2 {
            return [x, y, w, h.min(20)];
        }
        if self.high_style & 0x40c0 == 0x40c0 && w > 2 && h > 22 {
            [x.saturating_add(1), y.saturating_add(21), w - 2, h - 22]
        } else {
            self.rect
        }
    }
    fn arrow(ops: &mut Vec<Draw>, x: i16, y: i16, w: i16, h: i16, vertical: bool, forward: bool) {
        if w < 7 || h < 7 {
            return;
        }
        ops.push(Draw::Rect(x, y, x + w, y + h, 0, 0xc0c0c0));
        ops.push(Draw::Line(x + 1, y + 1, x + w - 2, y + 1, 0xffffff));
        ops.push(Draw::Line(x + 1, y + 1, x + 1, y + h - 2, 0xffffff));
        for i in 0..4 {
            let d = if forward { 2 - i } else { i - 2 };
            let (a, b) = (x + w / 2, y + h / 2);
            ops.push(if vertical {
                Draw::Line(a - i, b + d, a + i, b + d, 0)
            } else {
                Draw::Line(a + d, b - i, a + d, b + i, 0)
            });
        }
    }
    fn render(&self, ops: &mut Vec<Draw>, foreground: bool, painted: bool) {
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
            "TEDIT" | "TEDITBOX" | "TFILEEDIT" => {
                ops.push(Draw::Rect(0, 0, w, h, 0x808080, 0xffffff));
                if !self.title.is_empty() {
                    ops.push(Draw::Text(
                        3,
                        1,
                        self.title.clone(),
                        h.saturating_sub(2).clamp(8, 14) as u16,
                        0,
                    ));
                }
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
                let vertical = self.style & 1 != 0;
                let n = w.min(h);
                Self::arrow(ops, 0, 0, n, n, vertical, false);
                Self::arrow(ops, w - n, h - n, n, n, vertical, true);
                return;
            }
            "TPANEL" | "TPAGE" | "TNOTEBOOK" => ops.push(Draw::Rect(0, 0, w, h, 0x808080, gray)),
            _ if self.class == "EDIT" || self.list.is_some() => {
                ops.push(Draw::Rect(0, 0, w, h, 0, 0xffffff))
            }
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
        if self.class != "TPAGE" && !self.title.is_empty() && !(painted && self.list.is_some()) {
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
        let paint = c.visible && (c.proc != (0, 0) || c.list.is_some()) && c.parent != 0x300;
        self.user.children.push(c);
        if paint {
            self.paint_child(h);
        }
        Ok(h)
    }
    // Geometry queries also apply to hidden and fully clipped controls.
    // Painting and hit testing use child_bounds instead.
    pub(super) fn child_origin(&self, mut h: u16) -> Option<[i16; 2]> {
        let mut origin = [0i16; 2];
        for _ in 0..64 {
            if matches!(h, 0 | 1 | 0x300 | 0x201) {
                return Some(origin);
            }
            let c = self.user.children.get(h.checked_sub(0x400)? as usize)?;
            if c.destroyed {
                return None;
            }
            if c.class == "TAPPLICATION" {
                return Some(origin);
            }
            origin[0] = origin[0].saturating_add(c.client_rect()[0]);
            origin[1] = origin[1].saturating_add(c.client_rect()[1]);
            h = c.parent;
        }
        None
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
            let [mut a, mut b, mut w, mut h] = control.client_rect();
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
    // Captioned WS_POPUP forms have an owner, not a clipping parent.
    fn popup_form(&self) -> Option<u16> {
        self.user
            .children
            .iter()
            .enumerate()
            .rev()
            .find(|(i, c)| {
                c.high_style & 0x80c0 == 0x80c0 && c.parent == 1 && self.child_bounds(*i).is_some()
            })
            .map(|(i, _)| 0x400 + i as u16)
    }
    fn belongs_to(&self, mut h: u16, root: u16) -> bool {
        for _ in 0..64 {
            if h == root {
                return true;
            }
            let Some(c) = self.user.children.get(h.wrapping_sub(0x400) as usize) else {
                return false;
            };
            h = c.parent;
        }
        false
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
        let active = self.popup_form().unwrap_or(active);
        let front = move |i: usize| active != 0 && self.belongs_to(0x400 + i as u16, active);
        let all = self.user.children.iter().enumerate();
        all.clone()
            .filter(move |(i, _)| !front(*i))
            .chain(all.filter(move |(i, _)| front(*i)))
    }
    pub(super) fn compose_children(&self, out: &mut Vec<Draw>) {
        for (i, c) in self.child_order() {
            let Some(([x, y], r)) = self.child_bounds(i) else {
                continue;
            };
            if out.is_empty() {
                out.extend_from_slice(self.surface_ops(None))
            }
            if c.high_style & 0x80c0 == 0x80c0 && !c.title.is_empty() {
                let [l, t, right, bottom] = r;
                let top = t.saturating_sub(21);
                out.push(Draw::Rect(
                    l - 3,
                    top,
                    right.saturating_add(3),
                    bottom.saturating_add(3),
                    0,
                    0xc0c0c0,
                ));
                out.push(Draw::Rect(l, top + 2, right, t, 0xffffff, 0x000080));
                let offset = ((right - l) as i32 - c.title.len().min(256) as i32 * 7) / 2;
                out.push(Draw::Text(
                    l.saturating_add(offset.max(0) as i16),
                    top + 3,
                    c.title.clone(),
                    15,
                    0xffffff,
                ));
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
            if c.high_style & 0x80c0 == 0x80c0
                || self
                    .user
                    .children
                    .get(c.parent.wrapping_sub(0x400) as usize)
                    .is_some_and(|owner| owner.class == "TAPPLICATION")
            {
                out.push(Draw::Rect(0, 0, c.rect[2], c.rect[3], 0, 0xc0c0c0));
            }
            if let Some((a, b)) = c.edit_range {
                let h = c.rect[3];
                let selected = a != b
                    && self.user.focus == 0x400 + i as u16
                    && a.min(b) == 0
                    && a.max(b) == c.title.len();
                out.push(Draw::Rect(
                    0,
                    0,
                    c.rect[2],
                    h,
                    0,
                    if selected { 0x80 } else { 0xffffff },
                ));
                let text = if c.style & 32 != 0 {
                    "*".repeat(c.title.len())
                } else {
                    c.title.clone()
                };
                out.push(Draw::Text(
                    2,
                    1,
                    text,
                    h.saturating_sub(2).clamp(8, 14) as u16,
                    if selected { 0xffffff } else { 0 },
                ));
            } else {
                c.render(
                    out,
                    0x400 + i as u16 == self.user.workspace.active,
                    !self.surface_ops(Some(i)).is_empty(),
                );
            }
            out.extend_from_slice(self.surface_ops(Some(i)));
            if let Some(Some((width, pixels))) = self
                .graphics
                .bitmaps
                .get(c.image.wrapping_sub(600) as usize)
                && *width > 0
                && *width <= 4096
                && pixels.len() <= 65536
            {
                out.push(Draw::Bitmap(
                    (c.rect[2] - *width as i16) / 2,
                    (c.rect[3] - (pixels.len() / width).min(4096) as i16) / 2,
                    *width as u16,
                    pixels.clone(),
                ));
            }
            if c.class == "COMBOBOX" && c.style & 3 >= 2 && c.rect[2] >= 20 {
                let h = c.client_rect()[3].min(18);
                Child::arrow(out, c.rect[2] - 16, 0, 16, h, true, true);
            }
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
                    Draw::Text(a, b, ..)
                    | Draw::FixedText(a, b, ..)
                    | Draw::StyledText(a, b, ..)
                    | Draw::Bitmap(a, b, ..) => {
                        *a = a.saturating_add(x);
                        *b = b.saturating_add(y)
                    }
                    Draw::Clip(area) => {
                        // Child DC clips are local. Resetting one must still
                        // respect the ancestor clip for all subsequent ops.
                        *area = Some(match *area {
                            Some([l, t, right, b]) => [
                                l.saturating_add(x).max(r[0]),
                                t.saturating_add(y).max(r[1]),
                                right.saturating_add(x).min(r[2]),
                                b.saturating_add(y).min(r[3]),
                            ],
                            None => r,
                        });
                    }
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
            if c.scrollbars & 2 != 0 && c.class != "COMBOBOX" {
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
        for (i, c) in self.child_order() {
            if let Some(list) = &c.list
                && let Some((_, [x, _, r, y])) = self.child_bounds(i)
            {
                list.popup(out, x, y, r)
            }
        }
    }
    pub(super) fn child_event(&self, msg: u16, wp: u16, lo: u16, hi: u16) -> [u16; 5] {
        let popup = self.popup_form();
        if let Some(root) = popup
            && matches!(msg, 0x100..=0x109)
        {
            if msg == 0x100
                && wp == 27
                && let Some((i, c)) = self.user.children.iter().enumerate().find(|(_, c)| {
                    c.parent == root
                        && c.visible
                        && !c.destroyed
                        && c.high_style & 0x800 == 0
                        && matches!(c.class.as_str(), "BUTTON" | "TBUTTON")
                        && (c.id == 2
                            || c.title
                                .trim_start_matches('&')
                                .eq_ignore_ascii_case("Cancel"))
                })
            {
                return [root, 0x111, c.id, 0x400 + i as u16, 0];
            }
            if !self.belongs_to(self.user.focus, root) {
                return [root, msg, wp, lo, hi];
            }
        }
        if matches!(msg, 0x100..=0x109)
            && let Some(child) = self
                .user
                .children
                .get(self.user.focus.wrapping_sub(0x400) as usize)
            && !child.destroyed
            && (child.proc != (0, 0) || child.list.is_some() || child.edit_range.is_some())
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
            let capture = if popup.is_some_and(|root| !self.belongs_to(self.user.capture, root)) {
                0
            } else {
                self.user.capture
            };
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
            if msg == 0x201 {
                for (i, c) in self.child_order().rev() {
                    if let Some(list) = &c.list
                        && list.dropped()
                        && let Some((_, [x, _, r, y])) = self.child_bounds(i)
                    {
                        let row = list.hit(hi as i16, y);
                        let choice = if (x..r).contains(&(lo as i16)) {
                            row
                        } else {
                            None
                        };
                        return [
                            0x400 + i as u16,
                            0x201,
                            wp,
                            choice.unwrap_or(u16::MAX),
                            u16::MAX,
                        ];
                    }
                }
            }
            for (i, c) in self.child_order().rev() {
                let Some(([x, y], [l, t, r, b])) = self.child_bounds(i) else {
                    continue;
                };
                if !(l..r).contains(&(lo as i16)) || !(t..b).contains(&(hi as i16)) {
                    continue;
                }
                let h = 0x400 + i as u16;
                if popup.is_some_and(|root| !self.belongs_to(h, root)) {
                    return [0, 0, 0, 0, 0];
                }
                if msg == 0x202
                    && let Some(&(_, _, cmd)) = c
                        .tools
                        .iter()
                        .find(|&&(a, b, _)| (a..b).contains(&(lo as i16).wrapping_sub(x)))
                {
                    return [c.parent, 0x111, cmd, 0, 0];
                }
                if matches!(c.class.as_str(), "BUTTON" | "TBUTTON") && msg == 0x202 {
                    return [c.parent, 0x111, c.id, h, 0];
                }
                if c.proc != (0, 0) || c.list.is_some() || c.edit_range.is_some() {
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
        if popup.is_some() && matches!(msg, 0x200..=0x205) {
            return [0, 0, 0, 0, 0];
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
                |c| (c.client_rect()[2] as u16, c.client_rect()[3] as u16),
            )
    }
}
