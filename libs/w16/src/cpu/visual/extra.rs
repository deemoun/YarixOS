use super::*;
use Api::*;
type Rect = [i16; 4];
fn overlaps([a, b, c, d]: Rect, [l, t, r, u]: Rect) -> bool {
    a.max(l) < c.min(r) && b.max(t) < d.min(u)
}
fn bounds(rs: &[Rect]) -> Rect {
    let Some(&first) = rs.first() else {
        return [0; 4];
    };
    rs.iter().fold(first, |[l, t, r, b], &[x, y, u, v]| {
        [l.min(x), t.min(y), r.max(u), b.max(v)]
    })
}
// Join equal spans on successive scanlines. Bound expansion even for
// adversarial self-intersecting polygons.
fn span(out: &mut Vec<Rect>, r: Rect) -> bool {
    if r[0] >= r[2] || r[1] >= r[3] {
        return true;
    }
    if let Some(last) = out.last_mut()
        && last[0] == r[0]
        && last[2] == r[2]
        && last[3] == r[1]
    {
        last[3] = r[3];
        return true;
    }
    if out.len() >= 2048 {
        return false;
    }
    out.push(r);
    true
}
fn polygon(points: &[(i16, i16)], winding: bool) -> Option<Vec<Rect>> {
    let top = points.iter().map(|p| p.1).min()?;
    let bottom = points.iter().map(|p| p.1).max()?;
    if (bottom as i32 - top as i32) as usize * points.len() > 262144 {
        return None;
    }
    let mut out = Vec::new();
    let mut crossings = Vec::new();
    for y in top..bottom {
        crossings.clear();
        for (&(x1, y1), &(x2, y2)) in points.iter().zip(points.iter().cycle().skip(1)) {
            if !(y1.min(y2)..y1.max(y2)).contains(&y) {
                continue;
            }
            let x = x1 as i64
                + (x2 as i64 - x1 as i64) * (2 * y as i64 + 1 - 2 * y1 as i64)
                    / (2 * (y2 as i64 - y1 as i64));
            crossings.push((x as i16, if y1 < y2 { 1 } else { -1 }));
        }
        crossings.sort_unstable();
        let (mut depth, mut start) = (0, 0);
        for &(x, delta) in &crossings {
            if depth == 0 {
                start = x
            }
            depth = if winding { depth + delta } else { 1 - depth };
            if depth == 0 && !span(&mut out, [start, y, x, y + 1]) {
                return None;
            }
        }
    }
    Some(out)
}
fn combine(a: &[Rect], b: &[Rect], mode: u16) -> Option<Vec<Rect>> {
    if mode == 5 {
        return Some(a.to_vec());
    }
    if !(1..=4).contains(&mode) {
        return None;
    }
    let mut ys: Vec<_> = a.iter().chain(b).flat_map(|r| [r[1], r[3]]).collect();
    ys.sort_unstable();
    ys.dedup();
    if ys.len() * (a.len() + b.len()) > 2_000_000 {
        return None;
    }
    let mut out = Vec::new();
    let mut edges = Vec::new();
    for band in ys.windows(2) {
        edges.clear();
        for (rs, bit) in [(a, 1), (b, 2)] {
            for &[l, t, r, u] in rs {
                if t <= band[0] && u >= band[1] {
                    edges.extend([(l, bit), (r, bit)])
                }
            }
        }
        edges.sort_unstable();
        let (mut mask, mut start) = (0, 0);
        let mut i = 0;
        let inside = |m| match mode {
            1 => m == 3,
            2 => m != 0,
            3 => m == 1 || m == 2,
            _ => m == 1,
        };
        while i < edges.len() {
            let x = edges[i].0;
            let prev = inside(mask);
            while i < edges.len() && edges[i].0 == x {
                mask ^= edges[i].1;
                i += 1
            }
            if !prev && inside(mask) {
                start = x
            }
            if prev && !inside(mask) && !span(&mut out, [start, band[0], x, band[1]]) {
                return None;
            }
        }
    }
    Some(out)
}
impl Graphics {
    pub(super) fn shape(&self, h: u16) -> Option<Vec<Rect>> {
        let r = self
            .regions
            .get(h.wrapping_sub(800) as usize)?
            .as_ref()?
            .map(|v| v as i16);
        if let Some((_, parts)) = self.shapes.iter().find(|v| v.0 == h) {
            return Some(parts.clone());
        }
        Some(if overlaps(r, r) { vec![r] } else { Vec::new() })
    }
    fn store_shape(&mut self, h: u16, parts: Vec<Rect>) -> u16 {
        let Some(Some(r)) = self.regions.get_mut(h.wrapping_sub(800) as usize) else {
            return 0;
        };
        *r = bounds(&parts).map(|v| v as u16);
        self.shapes.retain(|v| v.0 != h);
        match parts.len() {
            0 => 1,
            1 => 2,
            _ => {
                self.shapes.push((h, parts));
                3
            }
        }
    }
}
impl Cpu {
    pub(super) fn extra_visual(&mut self, api: Api, host: &mut impl Host) -> Result<u16> {
        match api {
            GetTextAlign => {
                self.pop()?;
                Ok(self.graphics.align)
            }
            GetCharABCWidths => {
                let p = self.ptr()?;
                let last = self.pop()?;
                let first = self.pop()?;
                self.pop()?;
                if last < first || last > 255 {
                    return Ok(0);
                }
                let w = self.graphics.height() / 2;
                let out = self.buffer(p, (last - first + 1) as usize * 6)?;
                out.fill(0);
                for abc in out.chunks_exact_mut(6) {
                    abc[2..4].copy_from_slice(&w.to_le_bytes())
                }
                Ok(1)
            }
            Escape => {
                let out = self.ptr()?;
                let input = self.ptr()?;
                let n = self.pop()?;
                let code = self.pop()?;
                self.pop()?;
                self.reg[2] = 0;
                // QUERYESCSUPPORT and display dimensions, no printer spooler.
                match code {
                    8 if n >= 2 => Ok(matches!(self.read_at(input, 0)?, 8 | 12 | 13 | 14) as u16),
                    12..=14 if out != (0, 0) => {
                        let (w, h) = self.client_size();
                        let (x, y) = if code == 12 { (w, h) } else { (0, 0) };
                        let b = self.buffer(out, 4)?;
                        b[..2].copy_from_slice(&x.to_le_bytes());
                        b[2..].copy_from_slice(&y.to_le_bytes());
                        Ok(1)
                    }
                    _ => Ok(0),
                }
            }
            CreateBitmapIndirect => {
                let p = self.ptr()?;
                if self.read_at(p, 0)? != 0 {
                    return Ok(0);
                }
                let spec = self.read_at(p, 8)?;
                for v in [
                    self.read_at(p, 2)?,
                    self.read_at(p, 4)?,
                    spec & 255,
                    spec >> 8,
                    self.read_at(p, 12)?,
                    self.read_at(p, 10)?,
                ] {
                    self.push(v)?
                }
                self.visual(CreateBitmap, host)
            }
            LineDDA => {
                let data = self.ptr()?;
                let proc = self.ptr()?;
                let y1 = self.pop()? as i16 as i32;
                let x1 = self.pop()? as i16 as i32;
                let mut y = self.pop()? as i16 as i32;
                let mut x = self.pop()? as i16 as i32;
                let dx = (x1 - x).abs();
                let dy = -(y1 - y).abs();
                let sx = (x1 - x).signum();
                let sy = (y1 - y).signum();
                let mut err = dx + dy;
                if proc.0 == 0 || dx.max(-dy) > 8192 {
                    return Ok(0);
                }
                while (x, y) != (x1, y1) {
                    self.invoke_words(proc, &[x as u16, y as u16, data.0, data.1], host)?;
                    let e = 2 * err;
                    if e >= dy {
                        err += dy;
                        x += sx
                    }
                    if e <= dx {
                        err += dx;
                        y += sy
                    }
                }
                Ok(1)
            }
            RectVisible => {
                let p = self.ptr()?;
                self.pop()?;
                let mut r = [0; 4];
                for (i, v) in r.iter_mut().enumerate() {
                    *v = self.read_at(p, i * 2)? as i16
                }
                let (w, h) = self.client_size();
                let clip = self.graphics.clip.unwrap_or([0, 0, w, h]).map(|v| v as i16);
                Ok((overlaps(r, clip)
                    && self
                        .graphics
                        .clip_parts
                        .as_ref()
                        .is_none_or(|rs| rs.iter().any(|&q| overlaps(r, q))))
                    as u16)
            }
            CreatePolygonRgn => {
                let mode = self.pop()?;
                let n = self.pop()? as usize;
                let p = self.ptr()?;
                if !(3..=512).contains(&n) || !(1..=2).contains(&mode) {
                    return Ok(0);
                }
                let mut points = Vec::with_capacity(n);
                for i in 0..n {
                    points.push((
                        self.read_at(p, i * 4)? as i16,
                        self.read_at(p, i * 4 + 2)? as i16,
                    ))
                }
                let Some(parts) = polygon(&points, mode == 2) else {
                    return Ok(0);
                };
                for _ in 0..4 {
                    self.push(0)?
                }
                let h = self.visual(CreateRectRgn, host)?;
                self.graphics.store_shape(h, parts);
                Ok(h)
            }
            CombineRgn => {
                let mode = self.pop()?;
                let second = self.pop()?;
                let first = self.pop()?;
                let dst = self.pop()?;
                let Some(a) = self.graphics.shape(first) else {
                    return Ok(0);
                };
                let b = if mode == 5 {
                    Vec::new()
                } else if let Some(r) = self.graphics.shape(second) {
                    r
                } else {
                    return Ok(0);
                };
                Ok(combine(&a, &b, mode).map_or(0, |parts| self.graphics.store_shape(dst, parts)))
            }
            GetMenuString | HiliteMenuItem => {
                let flags = self.pop()?;
                let (cap, p) = if matches!(api, GetMenuString) {
                    (self.pop()?, self.ptr()?)
                } else {
                    (0, (0, 0))
                };
                let id = self.pop()?;
                let menu = self.pop()?;
                if matches!(api, HiliteMenuItem) {
                    self.pop()?;
                }
                let Some((i, j)) =
                    self.menu
                        .locate(menu.wrapping_sub(100) as usize, id, flags & 0x400 != 0)
                else {
                    return Ok(0);
                };
                let entry = &self.menu.lists[i][j];
                if matches!(api, GetMenuString) {
                    return self.copy_label(p, cap, &entry.label.clone());
                }
                let id = entry.id;
                if let Some((_, old)) = self.menu.flags.iter_mut().find(|f| f.0 == id) {
                    *old = (*old & !128) | (flags & 128)
                } else {
                    self.menu.flags.push((id, flags & 128))
                }
                Ok(1)
            }
            TrackPopupMenu => {
                self.ptr()?;
                let owner = self.pop()?;
                self.pop()?;
                self.pop()?;
                self.pop()?;
                let flags = self.pop()?;
                let h = self.pop()?;
                let Some(items) = self.menu.lists.get(h.wrapping_sub(100) as usize) else {
                    return Ok(0);
                };
                let options: Vec<_> = items
                    .iter()
                    .filter(|item| {
                        item.id != 0
                            && item.child == 0
                            && !self
                                .menu
                                .flags
                                .iter()
                                .any(|f| f.0 == item.id && f.1 & 3 != 0)
                    })
                    .take(16)
                    .map(|item| (item.id, item.label.clone()))
                    .collect();
                if options.is_empty() {
                    return Ok(0);
                }
                let mut menu = Template::popup(&options);
                let choice = host.modal(&mut menu)?;
                let Some((id, _)) = options.get(choice.wrapping_sub(100) as usize) else {
                    return Ok(0);
                };
                if flags & 256 != 0 {
                    return Ok(*id);
                }
                if flags & 128 == 0 {
                    self.notify(owner, 0x111, *id, 0)
                }
                Ok(1)
            }
            GrayString | TabbedTextOut => self.extended_text(api, host),
            _ => self.metafile(api, host),
        }
    }
    fn extended_text(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        let gray = matches!(op, GrayString);
        let (dc, x, y, p, count, stop, n, origin) = if gray {
            self.pop()?;
            self.pop()?;
            let y = self.pop()?;
            let x = self.pop()?;
            let count = self.pop()?;
            let data = self.ptr()?;
            let proc = self.ptr()?;
            self.pop()?;
            let dc = self.pop()?;
            if proc != (0, 0) {
                let old = self.graphics.text_color;
                self.graphics.text_color = 0x808080;
                let result = self.invoke_words(proc, &[dc, data.0, data.1, count], host);
                self.graphics.text_color = old;
                return result;
            }
            (dc, x, y, data, count, (0, 0), 0, 0)
        } else {
            let origin = self.pop()?;
            let stop = self.ptr()?;
            let n = self.pop()?;
            let count = self.pop()?;
            let p = self.ptr()?;
            let y = self.pop()?;
            let x = self.pop()?;
            (self.pop()?, x, y, p, count, stop, n, origin)
        };
        let len = if count == 65535 || gray && count == 0 {
            self.string(p)?.len()
        } else {
            count as usize
        };
        if len > 1024 || n > 256 {
            return Ok(0);
        }
        let data = self
            .seg(p.0)?
            .bytes
            .get(p.1 as usize..p.1 as usize + len)
            .ok_or(Error::Address)?
            .to_vec();
        let h = self.graphics.height();
        let unit = i32::from(h.div_ceil(2)).max(1);
        let mut at = x as i16 as i32;
        let start = at;
        let origin = origin as i16 as i32;
        let color = if gray {
            0x808080
        } else {
            self.graphics.text_color
        };
        let mut idx = 0;
        for (i, part) in data.split(|b| *b == 9).enumerate() {
            if i != 0 {
                let mut next = None;
                if n > 1 {
                    while idx < n {
                        let pos = origin + self.read_at(stop, 2 * idx as usize)? as i16 as i32;
                        idx += 1;
                        if pos > at {
                            next = Some(pos);
                            break;
                        }
                    }
                }
                let step = if n == 1 {
                    (self.read_at(stop, 0)? as i16 as i32).abs().max(1)
                } else {
                    8 * unit
                };
                at = next.unwrap_or(origin + ((at - origin).div_euclid(step) + 1) * step);
            }
            if !part.is_empty() {
                let draw = Draw::Text(
                    at.clamp(-32768, 32767) as i16,
                    y as i16,
                    clipboard::decode(part),
                    h,
                    color,
                );
                if self.active_dc(dc) {
                    self.graphics.record(draw)?;
                } else {
                    return Ok(0);
                }
                at += unit * part.len() as i32;
            }
        }
        if gray {
            Ok(1)
        } else {
            self.reg[2] = h;
            Ok((at - start).min(65535) as u16)
        }
    }
}
// WMF sizes are counts of WORDs, including the record header.
fn record_len(b: &[u8]) -> Option<usize> {
    let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    (3..=b.len() / 2).contains(&n).then_some(n * 2)
}
fn metafile_bytes(bytes: &[u8]) -> Option<&[u8]> {
    if !matches!(word(bytes, 0).ok()?, 1 | 2)
        || word(bytes, 2).ok()? != 9
        || word(bytes, 10).ok()? > 256
    {
        return None;
    }
    let len = u32::from_le_bytes(bytes.get(6..10)?.try_into().ok()?) as usize * 2;
    let data = bytes.get(..len)?;
    let mut b = data.get(18..)?;
    for _ in 0..2048 {
        let n = record_len(b)?;
        if word(b, 4).ok()? == 0 {
            return (n == 6 && n == b.len()).then_some(data);
        }
        b = &b[n..]
    }
    None
}
impl Cpu {
    fn play_record(&mut self, dc: u16, b: &[u8], host: &mut impl Host) -> Result<u16> {
        let Some(n) = record_len(b) else { return Ok(0) };
        let args = &b[6..n];
        let (api, count) = match word(b, 4)? {
            0 => return Ok(1),
            0x102 => (SetBkMode, 1),
            0x209 => (SetTextColor, 2),
            0x201 => (SetBkColor, 2),
            0x12e => (SetTextAlign, 1),
            0x214 => (MoveTo, 2),
            0x213 => (LineTo, 2),
            0x41b => (Rectangle, 4),
            0x521 if args.len() >= 6 => {
                let len = word(args, 0)? as usize;
                let pos = 2 + len.next_multiple_of(2);
                if len > 1024 || pos + 4 > args.len() || !self.active_dc(dc) {
                    return Ok(0);
                }
                return self.graphics.record(Draw::Text(
                    word(args, pos + 2)? as i16,
                    word(args, pos)? as i16,
                    clipboard::decode(&args[2..2 + len]),
                    self.graphics.height(),
                    self.graphics.text_color,
                ));
            }
            _ => return Ok(0),
        };
        if args.len() != 2 * count {
            return Ok(0);
        }
        self.push(dc)?;
        for i in (0..count).rev() {
            self.push(word(args, 2 * i)?)?
        }
        self.visual(api, host)?;
        Ok(1)
    }
    fn metafile(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        if matches!(op, PlayMetaFileRecord) {
            self.pop()?;
            let p = self.ptr()?;
            self.ptr()?;
            let dc = self.pop()?;
            let Some(raw) = self.seg(p.0)?.bytes.get(p.1 as usize..) else {
                return Ok(0);
            };
            let Some(n) = record_len(raw) else {
                return Ok(0);
            };
            return self.play_record(dc, &raw[..n].to_vec(), host);
        }
        let file = if matches!(op, CopyMetaFile) {
            self.ptr()?
        } else {
            (0, 0)
        };
        let (data, proc) = if matches!(op, EnumMetaFile) {
            (self.ptr()?, self.ptr()?)
        } else {
            ((0, 0), (0, 0))
        };
        let h = self.pop()?;
        let idx = h.wrapping_sub(0x6000) as usize;
        let dc = if matches!(op, EnumMetaFile | PlayMetaFile) {
            self.pop()?
        } else {
            0
        };
        if matches!(op, DeleteMetaFile) {
            return Ok(self
                .graphics
                .metafiles
                .get_mut(idx)
                .and_then(Option::take)
                .is_some() as u16);
        }
        let bytes = if matches!(op, SetMetaFileBits) {
            let Some(raw) = self.seg(h).ok().and_then(|s| metafile_bytes(&s.bytes)) else {
                return Ok(0);
            };
            raw.to_vec()
        } else {
            let Some(Some(b)) = self.graphics.metafiles.get(idx) else {
                return Ok(0);
            };
            b.clone()
        };
        if matches!(op, CopyMetaFile | SetMetaFileBits) {
            let i = self
                .graphics
                .metafiles
                .iter()
                .position(Option::is_none)
                .unwrap_or(self.graphics.metafiles.len());
            if i >= 16 {
                return Ok(0);
            }
            if file != (0, 0) {
                let Some(path) = self.drive.path(self.string(file)?) else {
                    return Ok(0);
                };
                if !self.drive.save_private_file(path, &bytes) {
                    return Ok(0);
                }
            }
            let pool = &mut self.graphics.metafiles;
            if i == pool.len() {
                pool.push(None)
            }
            pool[i] = Some(bytes);
            return Ok(0x6000 + i as u16);
        }
        let count = word(&bytes, 10)?;
        let mut scratch = 0;
        if matches!(op, EnumMetaFile) {
            let size = bytes.len() + count as usize * 2;
            if size > 65535 || proc.0 == 0 {
                return Ok(0);
            }
            self.push(0)?;
            self.push(0)?;
            self.push(size as u16)?;
            scratch = self.kernel_call(GlobalAlloc)?;
            if scratch == 0 {
                return Ok(0);
            }
            self.buffer((scratch, 0), bytes.len())?
                .copy_from_slice(&bytes);
        }
        let mut pos = 18;
        let mut result = 1;
        while pos < bytes.len() {
            let record = &bytes[pos..];
            let n = record_len(record).ok_or(Error::Format)?;
            let ok = if scratch == 0 {
                self.play_record(dc, &record[..n], host)?
            } else {
                self.invoke_words(
                    proc,
                    &[
                        dc,
                        scratch,
                        bytes.len() as u16,
                        scratch,
                        pos as u16,
                        count,
                        data.0,
                        data.1,
                    ],
                    host,
                )?
            };
            if ok == 0 {
                result = 0;
                break;
            }
            pos += n;
        }
        if scratch != 0 {
            self.push(scratch)?;
            self.kernel_call(GlobalFree)?;
        }
        Ok(result)
    }
}
