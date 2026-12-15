//! Win16 list and combo messages. Owner data remains opaque until a guest
//! procedure requests it or receives a packed USER notification.
use super::*;
use alloc::boxed::Box;
type Ptr = (u16, u16);
#[derive(Default)]
struct Item {
    text: String,
    data: Ptr,
    selected: bool,
    height: u16,
}
#[derive(Default)]
pub(super) struct List {
    items: Vec<Item>,
    combo: bool,
    owner: bool,
    strings: bool,
    sorted: bool,
    multi: bool,
    current: Option<usize>,
    top: usize,
    height: u16,
    redraw: bool,
    open: bool,
    extent: u16,
    anchor: u16,
}
impl List {
    pub fn new(class: &str, style: u16) -> Option<Box<Self>> {
        let class = class.to_ascii_uppercase();
        let combo = class.ends_with("COMBOBOX");
        if !combo && !class.ends_with("LISTBOX") {
            return None;
        }
        let owner = style & 0x30 != 0;
        Some(Box::new(Self {
            combo,
            owner,
            strings: !owner || style & (if combo { 512 } else { 64 }) != 0,
            sorted: style & (if combo { 256 } else { 2 }) != 0,
            multi: !combo && style & 0x808 != 0,
            redraw: true,
            height: 16,
            ..Self::default()
        }))
    }
    pub(super) fn dropped(&self) -> bool {
        self.combo && self.open
    }
    pub(super) fn hit(&self, y: i16, base: i16) -> Option<u16> {
        let k = (y as i32 - base as i32) / self.height as i32;
        (y >= base && k < 8 && self.top + (k as usize) < self.items.len())
            .then(|| self.top as u16 + k as u16)
    }
    pub(super) fn popup(&self, out: &mut Vec<Draw>, x: i16, y: i16, r: i16) {
        if !self.dropped() {
            return;
        }
        let mut top = y;
        for (k, item) in self.items.iter().enumerate().skip(self.top).take(8) {
            let bottom = top.saturating_add(self.height as i16);
            let selected = self.current == Some(k);
            let bg = if selected { 0x80 } else { 0xffffff };
            out.push(Draw::Clip(Some([x, top, r, bottom])));
            out.push(Draw::Rect(x, top, r, bottom, bg, bg));
            out.push(Draw::Text(
                x.saturating_add(2),
                top,
                item.text.clone(),
                self.height.clamp(6, 32),
                if selected { 0xffffff } else { 0 },
            ));
            out.push(Draw::Clip(None));
            top = bottom;
        }
    }
    fn row(&self, i: usize) -> u16 {
        self.items.get(i).map_or(0, |r| r.height).max(1)
    }
    fn y(&self, i: usize) -> i16 {
        let mut y = 0i16;
        for k in self.top.min(i)..self.top.max(i) {
            y = y.saturating_add(self.row(k) as i16)
        }
        if i < self.top { -y } else { y }
    }
    fn select(&mut self, i: usize, h: i16) {
        self.current = Some(i);
        if !self.multi {
            for (k, v) in self.items.iter_mut().enumerate() {
                v.selected = k == i
            }
        }
        if self.combo {
            return;
        }
        self.top = self.top.min(i);
        let mut bottom = self.y(i) as i32 + self.row(i) as i32;
        while self.top < i && bottom > h as i32 {
            bottom -= self.row(self.top) as i32;
            self.top += 1
        }
    }
}
impl Cpu {
    pub(super) fn notify_owner(
        &mut self,
        parent: u16,
        msg: u16,
        id: u16,
        words: &mut [u16],
        host: &mut impl Host,
    ) -> Result<u16> {
        let proc = if parent == 1 {
            self.user.proc
        } else {
            self.user
                .children
                .get(parent.wrapping_sub(0x400) as usize)
                .map_or((0, 0), |c| c.proc)
        };
        if proc == (0, 0) {
            return Ok(0);
        }
        let sp = self.reg[4];
        for &v in words.iter().rev() {
            self.push(v)?
        }
        let p = (self.image.ss, self.reg[4]);
        let result = self.invoke(proc, parent, msg, id, p, host)?;
        for (j, w) in words.iter_mut().enumerate() {
            *w = self.read_at(p, j * 2)?
        }
        self.reg[4] = sp;
        Ok(result)
    }
    pub(super) fn list_message(
        &mut self,
        h: u16,
        msg: u16,
        wp: u16,
        lp: Ptr,
        host: &mut impl Host,
    ) -> Result<Option<u16>> {
        let idx = h.wrapping_sub(0x400) as usize;
        let Some(c) = self.user.children.get(idx) else {
            return Ok(None);
        };
        let Some(list) = c.list.as_ref() else {
            return Ok(None);
        };
        if c.destroyed {
            return Ok(Some(0));
        }
        let (parent, id, style, [_, _, width, height]) = (c.parent, c.id, c.style, c.rect);
        let (combo, owner, strings, sorted) = (list.combo, list.owner, list.strings, list.sorted);
        let kind = if combo { 3 } else { 2 };
        let n = list.items.len();
        let i = wp as usize;
        // DLGC_WANTARROWS | DLGC_WANTCHARS keeps keyboard navigation in
        // the control when a dialog manager preprocesses the message.
        if msg == 0x87 {
            return Ok(Some(0x81));
        }
        let mut code = msg;
        if combo && (0x400..=0x41a).contains(&msg) {
            code = match msg - 0x400 {
                3 => 0x401,
                4 => 0x403,
                5 => 0x40e,
                6 => 0x40c,
                7 => 0x409,
                8 => 0x40a,
                9 => 0x40b,
                10 => 0x402,
                11 => 0x405,
                12 => 0x410,
                13 => 0x40d,
                14 => 0x407,
                15 => 0x450,
                16 => 0x41a,
                17 => 0x41b,
                19 => 0x421,
                20 => 0x422,
                23 => 0x451,
                24 => 0x423,
                _ => return Ok(Some(0)),
            };
        }
        self.reg[2] = 0;
        macro_rules! list {
            () => {
                self.user.children[idx].list.as_mut().unwrap()
            };
        }
        let mut change = false;
        let mut notify = None;
        let ans = match code {
            1 if owner => {
                let mut m = [kind, id, 0, width as u16, 16, 0, 0];
                self.notify_owner(parent, 0x2c, id, &mut m, host)?;
                list!().height = m[4].clamp(1, 512);
                0
            }
            11 => {
                list!().redraw = wp != 0;
                change = true;
                0
            }
            15 => {
                if !list.redraw {
                    return Ok(Some(0));
                }
                self.validate(h);
                let dc = self.begin_dc(h, true)?;
                if dc == 0 {
                    return Ok(Some(0));
                }
                // Empty combos use the current caption during composition.
                // Retaining a second copy here leaves stale text after WM_SETTEXT.
                let mut y = 1i16;
                let first = if combo {
                    list!().current.unwrap_or(0)
                } else {
                    list!().top
                };
                for j in first..n.min(first + 256) {
                    if y >= height || j >= list!().items.len() {
                        break;
                    }
                    let l = list!();
                    let row = &l.items[j];
                    let bottom = y.saturating_add(row.height as i16);
                    let sel = row.selected;
                    let data = row.data;
                    if owner {
                        let state = sel as u16
                            | if self.user.focus == h && list!().current == Some(j) {
                                16
                            } else {
                                0
                            };
                        let mut d = [
                            kind,
                            id,
                            j as u16,
                            1,
                            state,
                            h,
                            dc,
                            1,
                            y as u16,
                            width.saturating_sub(1) as u16,
                            bottom as u16,
                            data.1,
                            data.0,
                        ];
                        self.graphics.record(Draw::Clip(Some([
                            1,
                            y,
                            width.saturating_sub(1),
                            bottom,
                        ])))?;
                        self.notify_owner(parent, 0x2b, id, &mut d, host)?;
                        self.graphics.record(Draw::Clip(None))?;
                    } else {
                        let text = row.text.clone();
                        let size = row.height.clamp(6, 32);
                        if sel {
                            self.graphics.record(Draw::Rect(
                                1,
                                y,
                                width - 1,
                                bottom,
                                0x80,
                                0x80,
                            ))?;
                        }
                        self.graphics.record(Draw::Text(
                            3,
                            y,
                            text,
                            size,
                            if sel { 0xffffff } else { 0 },
                        ))?;
                    }
                    y = bottom;
                    if combo {
                        break;
                    }
                }
                // The list owns the keyboard caret independently of selection
                // in multi-select mode. Draw it after the owner fills the row.
                let l = list!();
                if !combo
                    && let Some(k) = l.current.or((n > 0).then_some(0))
                    && k >= l.top
                    && k < l.items.len()
                {
                    let top = 1i16.saturating_add(l.y(k));
                    let bottom = top.saturating_add(l.row(k) as i16).min(height - 1);
                    if top < bottom && width > 3 && self.user.focus == h {
                        self.graphics.record(Draw::XorRect(
                            1,
                            top,
                            width - 1,
                            bottom,
                            0xffffff,
                            0,
                        ))?;
                    }
                }
                self.end_dc(h);
                0
            }
            0x401 | 0x402 | 0x417 => {
                if n >= 4096 {
                    return Ok(Some(0xfffe));
                }
                let text = if strings && lp != (0, 0) {
                    let bytes = self.string_bytes(lp)?;
                    clipboard::decode(&bytes[..bytes.len().min(1024)])
                } else {
                    String::new()
                };
                let data = if strings { (0, 0) } else { lp };
                let mut at = if code == 0x402 { i.min(n) } else { n };
                if sorted && code == 0x401 {
                    if strings {
                        let key = text.to_ascii_uppercase();
                        at = list
                            .items
                            .partition_point(|r| r.text.to_ascii_uppercase() <= key)
                    } else {
                        let mut lo = 0;
                        while lo < at {
                            let mid = (lo + at) / 2;
                            let other = list!().items[mid].data;
                            let mut cmp = [
                                kind, id, h, mid as u16, other.1, other.0, 65535, data.1, data.0,
                            ];
                            let result =
                                self.notify_owner(parent, 0x39, id, &mut cmp, host)? as i16;
                            if list!().items.len() != n {
                                return Ok(Some(65535));
                            }
                            if result > 0 { at = mid } else { lo = mid + 1 }
                        }
                    }
                }
                let mut rh = list!().height;
                if owner && style & 32 != 0 {
                    let mut m = [kind, id, at as u16, width as u16, rh, data.1, data.0];
                    self.notify_owner(parent, 0x2c, id, &mut m, host)?;
                    rh = m[4].clamp(1, 512);
                }
                let l = list!();
                if l.items.len() != n {
                    return Ok(Some(65535));
                }
                l.items.insert(
                    at,
                    Item {
                        text,
                        data,
                        height: rh,
                        selected: false,
                    },
                );
                if let Some(k) = &mut l.current
                    && *k >= at
                {
                    *k += 1
                }
                change = true;
                at as u16
            }
            0x403 if i < n => {
                let l = list!();
                l.items.remove(i);
                l.current = l.current.and_then(|v| {
                    if v == i {
                        None
                    } else {
                        Some(v - usize::from(v > i))
                    }
                });
                l.top = l.top.min(n.saturating_sub(2));
                change = true;
                (n - 1) as u16
            }
            0x405 => {
                let l = list!();
                l.items.clear();
                l.current = None;
                l.top = 0;
                change = true;
                0
            }
            0x406 => {
                for (k, r) in list!().items.iter_mut().enumerate() {
                    if lp.1 == 65535 || k == lp.1 as usize {
                        r.selected = wp != 0
                    }
                }
                change = true;
                0
            }
            0x407 | 0x41f if i < n => {
                list!().select(i, height);
                change = true;
                wp
            }
            0x407 if wp == 65535 => {
                let l = list!();
                l.current = None;
                for r in &mut l.items {
                    r.selected = false
                }
                change = true;
                65535
            }
            0x408 if i < n => list.items[i].selected as u16,
            0x409 => list.current.map_or(65535, |v| v as u16),
            0x40a | 0x40b if i < n => {
                let item = &list.items[i];
                if !strings {
                    let (hi, lo) = item.data;
                    if code == 0x40a {
                        self.buffer(lp, 4)?
                            .copy_from_slice(&[lo.to_le_bytes(), hi.to_le_bytes()].concat())
                    }
                    4
                } else {
                    // LB_GETTEXTLEN and LB_GETTEXT count guest bytes.
                    let len = item.text.chars().count();
                    if code == 0x40a {
                        let mut bytes: Vec<u8> = item.text.chars().map(clipboard::encode).collect();
                        bytes.push(0);
                        self.buffer(lp, bytes.len())?.copy_from_slice(&bytes);
                    }
                    len as u16
                }
            }
            0x40c => n as u16,
            0x40d | 0x410 | 0x423 => {
                let s = clipboard::decode(self.string_bytes(lp)?).to_ascii_uppercase();
                let found = (0..n).map(|k| (i + 1 + k) % n).find(|&k| {
                    let t = list.items[k].text.to_ascii_uppercase();
                    if code == 0x423 {
                        t == s
                    } else {
                        t.starts_with(&s)
                    }
                });
                if let Some(k) = found {
                    if code == 0x40d {
                        list!().select(k, height);
                        change = true
                    }
                    k as u16
                } else {
                    65535
                }
            }
            0x40e if strings => {
                let mask = String::from(self.string(lp)?);
                let rows = self.drive.directory_entries(&mask, wp);
                let l = list!();
                let mut result = 65535;
                for text in rows.into_iter().take(4096usize.saturating_sub(n)) {
                    let at = if sorted {
                        l.items.partition_point(|v| {
                            v.text.to_ascii_uppercase() < text.to_ascii_uppercase()
                        })
                    } else {
                        l.items.len()
                    };
                    l.items.insert(
                        at,
                        Item {
                            text,
                            height: l.height,
                            ..Item::default()
                        },
                    );
                    if let Some(k) = &mut l.current
                        && *k >= at
                    {
                        *k += 1
                    }
                    result = at as u16;
                    change = true;
                }
                result
            }
            0x41c if list.multi && lp.1 <= lp.0 && (lp.0 as usize) < n => {
                for item in &mut list!().items[lp.1 as usize..=lp.0 as usize] {
                    item.selected = wp != 0
                }
                change = true;
                0
            }
            0x40f => list.top as u16,
            0x411 => list.items.iter().filter(|r| r.selected).count() as u16,
            0x412 => {
                let v: Vec<_> = list
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.selected)
                    .take(i)
                    .flat_map(|(k, _)| (k as u16).to_le_bytes())
                    .collect();
                self.buffer(lp, v.len())?.copy_from_slice(&v);
                (v.len() / 2) as u16
            }
            0x414 => list.extent,
            0x415 => {
                list!().extent = wp;
                0
            }
            0x418 if i < n => {
                list!().top = i;
                change = true;
                0
            }
            0x419 => {
                let y = list.y(i.min(n));
                let bottom =
                    y.saturating_add(list.items.get(i).map_or(list.height, |v| v.height) as i16);
                let rect = [0, y, width, bottom];
                for (dst, v) in self.buffer(lp, 8)?.chunks_exact_mut(2).zip(rect) {
                    dst.copy_from_slice(&v.to_le_bytes())
                }
                1
            }
            0x41a if i < n => {
                let p = list.items[i].data;
                self.reg[2] = p.0;
                p.1
            }
            0x41b if i < n => {
                list!().items[i].data = lp;
                change = true;
                0
            }
            0x41d => {
                list!().anchor = wp;
                0
            }
            0x41e => list.anchor,
            0x420 => list.current.unwrap_or(0) as u16,
            0x421 => {
                let l = list!();
                l.height = lp.1.clamp(1, 512);
                for r in &mut l.items {
                    r.height = l.height
                }
                change = true;
                0
            }
            0x422 => list.items.get(i).map_or(list.height, |v| v.height),
            0x450 => {
                list!().open = wp != 0;
                change = true;
                1
            }
            0x451 => list.open as u16,
            0x400..=0x425 => 65535,
            0x115 if n > 0 => {
                let l = list!();
                let page = (height.max(1) as usize / l.height as usize).max(1);
                l.top = match wp {
                    0 => l.top.saturating_sub(1),
                    1 => l.top + 1,
                    2 => l.top.saturating_sub(page),
                    3 => l.top + page,
                    4 | 5 => lp.1 as usize,
                    6 => 0,
                    7 => n,
                    _ => l.top,
                }
                .min(n.saturating_sub(page));
                change = true;
                0
            }
            0x202 if self.user.capture == h => {
                self.user.capture = 0;
                0
            }
            0x201 if combo && n > 0 && !list.open => {
                self.user.focus = h;
                let l = list!();
                l.open = true;
                l.top = l.current.unwrap_or(0).min(n.saturating_sub(8));
                change = true;
                notify = Some(7);
                0
            }
            0x201 | 0x100 if combo && list.open && (code == 0x201 || matches!(wp, 13 | 27)) => {
                let l = list!();
                l.open = false;
                change = true;
                if code == 0x201 && (lp.1 as usize) < n {
                    l.select(lp.1 as usize, height);
                    notify = Some(1)
                } else {
                    notify = Some(8)
                }
                0
            }
            0x100 if wp == 32 && list.multi && list.current.is_some() => {
                let k = list.current.unwrap();
                let row = &mut list!().items[k];
                row.selected = !row.selected;
                notify = Some(1);
                change = true;
                0
            }
            0x201 | 0x203 | 0x100 if n > 0 => {
                let cur = list.current.unwrap_or(0);
                let k = if code == 0x100 {
                    match wp {
                        38 => cur.saturating_sub(1),
                        40 => (cur + 1).min(n - 1),
                        36 => 0,
                        35 => n - 1,
                        33 => cur.saturating_sub(8),
                        34 => (cur + 8).min(n - 1),
                        _ => return Ok(None),
                    }
                } else {
                    self.user.capture = h;
                    let old = core::mem::replace(&mut self.user.focus, h);
                    if old != h {
                        self.notify(old, 8, h, 0);
                        self.paint_child(old);
                        self.notify(h, 7, old, 0);
                    }
                    {
                        let l = list!();
                        let mut y = 1i32;
                        (l.top..n)
                            .find(|&k| {
                                y += l.row(k) as i32;
                                y > lp.0 as i16 as i32
                            })
                            .unwrap_or(n)
                    }
                };
                if k >= n {
                    return Ok(Some(0));
                }
                if list!().multi && code != 0x100 {
                    let l = list!();
                    if style & 0x800 != 0 && wp & 8 == 0 {
                        for row in &mut l.items {
                            row.selected = false
                        }
                    }
                    l.items[k].selected = !l.items[k].selected;
                }
                list!().select(k, height);
                change = true;
                notify = Some(if msg == 0x203 { 2 } else { 1 });
                0
            }
            _ => return Ok(None),
        };
        if change && list!().redraw {
            self.paint_child(h);
        }
        if let Some(note) = notify
            && (combo || style & 1 != 0)
        {
            let proc = if parent == 1 {
                self.user.proc
            } else {
                self.user
                    .children
                    .get(parent.wrapping_sub(0x400) as usize)
                    .map_or((0, 0), |c| c.proc)
            };
            if proc != (0, 0) {
                self.invoke(proc, parent, 0x111, id, (note, h), host)?;
            }
        }
        Ok(Some(ans))
    }
}
