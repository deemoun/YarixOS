use super::*;

fn rgb((hi, lo): (u16, u16)) -> u32 {
    u32::from_le_bytes([hi as u8, (lo >> 8) as u8, lo as u8, 0])
}
fn apply(dst: &mut u32, c: u32, rop: u16) {
    *dst = match rop {
        6 => *dst ^ 0xffffff,
        7 => *dst ^ c,
        10 => *dst ^ c ^ 0xffffff,
        11 => *dst,
        _ => c,
    }
}
impl Cpu {
    pub(super) fn surface_mut(&mut self, dc: u16) -> Option<(usize, &mut [u32])> {
        if let Some(i) = self.graphics.memory_index(dc) {
            let (w, data) = self.graphics.bitmaps.get_mut(i)?.as_mut()?;
            return Some((*w, data));
        }
        if !self.active_dc(dc) {
            return None;
        }
        let (w, h) = self.child_size(dc);
        if !self.graphics.flatten(w as usize, h as usize) {
            return None;
        }
        let Draw::Bitmap(_, _, stride, data) = self.graphics.ops.first_mut()? else {
            return None;
        };
        Some((*stride as usize, data))
    }
    pub(in crate::cpu) fn raster(&mut self, api: Api) -> Result<u16> {
        use Api::*;
        match api {
            UpdateColors => {
                let dc = self.pop()?;
                Ok((self.active_dc(dc) || self.graphics.memory_index(dc).is_some()) as u16)
            }
            GetBitmapDimension | SetBitmapDimension => {
                let new = if matches!(api, SetBitmapDimension) {
                    Some(self.ptr()?)
                } else {
                    None
                };
                let i = self.pop()?.wrapping_sub(600) as usize;
                self.reg[2] = 0;
                if !self.graphics.bitmaps.get(i).is_some_and(Option::is_some) {
                    return Ok(0);
                }
                let dims = &mut self.graphics.dimensions;
                if i >= dims.len() {
                    dims.resize(i + 1, (0, 0))
                }
                let (x, y) = dims[i];
                if let Some(v) = new {
                    dims[i] = v
                }
                self.reg[2] = y;
                Ok(x)
            }
            SelectPalette => {
                self.pop()?;
                let h = self.pop()?;
                self.pop()?;
                if h != 515
                    && !self
                        .graphics
                        .palettes
                        .get(h.wrapping_sub(900) as usize)
                        .is_some_and(Option::is_some)
                {
                    return Ok(0);
                }
                let old = core::mem::replace(&mut self.graphics.palette, h);
                Ok(if old == 0 { 515 } else { old })
            }
            RealizePalette => {
                self.pop()?;
                Ok(0)
            } // True-color backing stores require no remapping.
            GetPaletteEntries => {
                let p = self.ptr()?;
                let n = self.pop()? as usize;
                let start = self.pop()? as usize;
                let h = self.pop()?;
                let Some(Some(entries)) = self.graphics.palettes.get(h.wrapping_sub(900) as usize)
                else {
                    return Ok(0);
                };
                if p == (0, 0) {
                    return Ok((entries.len() / 4) as u16);
                }
                let n = n.min((entries.len() / 4).saturating_sub(start));
                if n == 0 {
                    return Ok(0);
                }
                let bytes = entries[4 * start..4 * (start + n)].to_vec();
                self.buffer(p, n * 4)?.copy_from_slice(&bytes);
                Ok(n as u16)
            }
            GetNearestPaletteIndex => {
                let c = rgb(self.ptr()?).to_be_bytes();
                let h = self.pop()?;
                let Some(Some(entries)) = self.graphics.palettes.get(h.wrapping_sub(900) as usize)
                else {
                    return Ok(0xffff);
                };
                Ok(entries
                    .chunks_exact(4)
                    .enumerate()
                    .min_by_key(|(_, a)| {
                        a.iter()
                            .zip(&c[1..])
                            .map(|(&v, &w)| (v as i32 - w as i32).pow(2))
                            .sum::<i32>()
                    })
                    .map_or(0xffff, |(i, _)| i as u16))
            }
            DrawIcon => {
                let id = self.pop()?;
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                let dc = self.pop()?;
                let Some(icon) = self.icon_bytes(id) else {
                    return Ok(0);
                };
                let Some(colors) = crate::icon::decode_icon(icon) else {
                    return Ok(0);
                };
                let mask = icon[616..744].to_vec();
                let Some((w, data)) = self.surface_mut(dc) else {
                    return Ok(0);
                };
                for (i, c) in colors.into_iter().enumerate() {
                    let a = (x as i32 + (i % 32) as i32) as usize;
                    let b = (y as i32 + (i / 32) as i32) as usize;
                    if a < w && b < data.len() / w {
                        let d = &mut data[b * w + a];
                        *d = if mask[(31 - i / 32) * 4 + i % 32 / 8] & (128 >> (i % 8)) != 0 {
                            *d ^ c ^ 0xffffff
                        } else {
                            c
                        }
                    }
                }
                Ok(1)
            }
            Polyline => {
                let n = self.pop()? as usize;
                let p = self.ptr()?;
                let dc = self.pop()?;
                if !(2..=4096).contains(&n) {
                    return Ok(0);
                }
                let mut last = None;
                let c = self.graphics.color(self.graphics.pen, 0);
                for i in 0..n {
                    let x = self.read_at(p, i * 4)? as i16;
                    let y = self.read_at(p, i * 4 + 2)? as i16;
                    if let Some((l, t)) = last.replace((x, y))
                        && self.graphics.pen != 508
                    {
                        if self.graphics.memory_index(dc).is_some() {
                            let Some((w, d)) = self.surface_mut(dc) else {
                                return Ok(0);
                            };
                            line(d, w, l, t, x, y, c)
                        } else {
                            self.graphics.record(Draw::Line(l, t, x, y, c))?;
                        }
                    }
                }
                Ok(1)
            }
            ExtFloodFill | FloodFill => {
                let mode = if matches!(api, ExtFloodFill) {
                    self.pop()?
                } else {
                    0
                };
                let c = rgb(self.ptr()?);
                let y = self.pop()? as usize;
                let x = self.pop()? as usize;
                let dc = self.pop()?;
                let fill = self.graphics.color(self.graphics.brush, 0xffffff);
                let Some((w, d)) = self.surface_mut(dc) else {
                    return Ok(0);
                };
                if x >= w || y >= d.len() / w || mode > 1 {
                    return Ok(0);
                }
                let valid = |v| (v == c) == (mode == 1) && v != fill;
                let start = x + y * w;
                if !valid(d[start]) {
                    return Ok(0);
                }
                d[start] = fill;
                let mut q = vec![start as u32];
                while let Some(i) = q.pop() {
                    let i = i as usize;
                    for j in [
                        if i % w > 0 { i - 1 } else { i },
                        if i % w + 1 < w { i + 1 } else { i },
                        i.wrapping_sub(w),
                        i + w,
                    ] {
                        if let Some(v) = d.get_mut(j)
                            && valid(*v)
                        {
                            *v = fill;
                            q.push(j as u32)
                        }
                    }
                }
                Ok(1)
            }
            DrawFocusRect | Ellipse => {
                let focus = matches!(api, DrawFocusRect);
                let [l, t, r, b] = if focus {
                    let p = self.ptr()?;
                    [
                        self.read_at(p, 0)?,
                        self.read_at(p, 2)?,
                        self.read_at(p, 4)?,
                        self.read_at(p, 6)?,
                    ]
                } else {
                    let b = self.pop()?;
                    let r = self.pop()?;
                    let t = self.pop()?;
                    [self.pop()?, t, r, b]
                }
                .map(|a| a as i16 as i64);
                let dc = self.pop()?;
                let (a, h) = (r - l, b - t);
                if !(1..=4096).contains(&a) || !(1..=4096).contains(&h) {
                    return Ok(0);
                }
                if focus && self.active_dc(dc) {
                    return self.graphics.record(Draw::XorRect(
                        l as i16, t as i16, r as i16, b as i16, 0xffffff, 0,
                    ));
                }
                let g = &self.graphics;
                let pen = (g.pen != 508).then(|| g.color(g.pen, 0));
                let fill = (g.brush != 505).then(|| g.color(g.brush, 0xffffff));
                let rop = g.rop;
                let Some((w, d)) = self.surface_mut(dc) else {
                    return Ok(0);
                };
                let inside = |x: i64, y: i64| {
                    (2 * x + 1 - l - r).pow(2) * h * h + (2 * y + 1 - t - b).pow(2) * a * a
                        <= a * a * h * h
                };
                for y in t.max(0)..b.min((d.len() / w) as i64) {
                    for x in l.max(0)..r.min(w as i64) {
                        let v = &mut d[y as usize * w + x as usize];
                        if focus {
                            if (x == l || x == r - 1 || y == t || y == b - 1) && (x + y) % 2 == 0 {
                                *v ^= 0xffffff
                            }
                        } else if inside(x, y) {
                            let edge = !inside(x - 1, y)
                                || !inside(x + 1, y)
                                || !inside(x, y - 1)
                                || !inside(x, y + 1);
                            if let Some(c) = if edge { pen.or(fill) } else { fill } {
                                apply(v, c, rop)
                            }
                        }
                    }
                }
                Ok(1)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
pub(super) fn line(d: &mut [u32], w: usize, x: i16, y: i16, r: i16, b: i16, c: u32) {
    let (x, y) = (x as i64, y as i64);
    let (dx, dy) = (r as i64 - x, b as i64 - y);
    let n = dx.abs().max(dy.abs());
    for i in 0..n {
        let (u, v) = ((x + dx * i / n) as usize, (y + dy * i / n) as usize);
        if u < w && v < d.len() / w {
            d[v * w + u] = c
        }
    }
}

// RGB color tables and uncompressed bottom-up scans. A scan transfer
// supplies only the requested rows, starting with the lowest one.
impl Cpu {
    pub(in crate::cpu) fn dib_transfer(&mut self, api: Api) -> Result<u16> {
        let stretch = matches!(api, Api::StretchDIBits);
        let get = matches!(api, Api::GetDIBits);
        let rop = if stretch { self.ptr()? } else { (0xcc, 0x20) };
        let usage = self.pop()?;
        let info = self.ptr()?;
        let data = self.ptr()?;
        let mut coords = [0usize; 8];
        let (n, start, bitmap) = if stretch {
            for v in coords.iter_mut().rev() {
                *v = self.pop()? as usize
            }
            (0, 0, 0)
        } else {
            (self.pop()? as usize, self.pop()? as usize, self.pop()?)
        };
        let dc = self.pop()?;
        if usage != 0
            || rop != (0xcc, 0x20)
            || self.read_at(info, 0)? != 40
            || self.read_at(info, 2)? != 0
        {
            return Ok(0);
        }
        let slot = bitmap.wrapping_sub(600) as usize;
        let bits = self.read_at(info, 14)? as usize;
        if get {
            let Some(Some((width, pixels))) = self.graphics.bitmaps.get(slot) else {
                return Ok(0);
            };
            let w = *width;
            let h = pixels.len() / w;
            let b = if bits == 0 { 24 } else { bits };
            if !matches!(b, 1 | 4 | 8 | 24) {
                return Ok(0);
            }
            let stride = (w * b).div_ceil(32) * 4;
            let count = if b == 24 { 0 } else { 1usize << b };
            let lines = n.min(h.saturating_sub(start));
            let output = if data == (0, 0) {
                None
            } else {
                if lines == 0 || lines * stride > 65536 {
                    return Ok(0);
                }
                let mut output = vec![0; lines * stride];
                for (i, row) in output.chunks_exact_mut(stride).enumerate() {
                    let offset = (h - 1 - start - i) * w;
                    for (x, &c) in pixels[offset..offset + w].iter().enumerate() {
                        let [blue, green, red, _] = c.to_le_bytes();
                        if b == 24 {
                            row[3 * x..3 * x + 3].copy_from_slice(&[blue, green, red])
                        } else {
                            let gray =
                                (red as usize * 77 + green as usize * 150 + blue as usize * 29)
                                    >> 8;
                            let index = gray * (count - 1) / 255;
                            row[x * b / 8] |= (index as u8) << (8 - b - x * b % 8)
                        }
                    }
                }
                Some(output)
            };
            if let Some(ref bytes) = output
                && self.buffer(data, bytes.len()).is_err()
            {
                return Ok(0);
            }
            let Ok(header) = self.buffer(info, 40 + if bits == 0 { 0 } else { count * 4 }) else {
                return Ok(0);
            };
            header[4..].fill(0);
            header[4..8].copy_from_slice(&(w as u32).to_le_bytes());
            header[8..12].copy_from_slice(&(h as u32).to_le_bytes());
            header[12] = 1;
            header[14] = b as u8;
            header[20..24].copy_from_slice(&((stride * h) as u32).to_le_bytes());
            for (i, v) in header[40..].chunks_exact_mut(4).enumerate() {
                v[..3].fill((i * 255 / (count - 1)) as u8)
            }
            if let Some(bytes) = output {
                self.buffer(data, bytes.len())?.copy_from_slice(&bytes);
                return Ok(lines as u16);
            }
            return Ok(h as u16);
        }
        let w = self.read_at(info, 4)? as usize;
        let h = self.read_at(info, 8)? as usize;
        if w == 0
            || h == 0
            || w * h > 524288
            || !matches!(bits, 1 | 4 | 8 | 24)
            || self.read_at(info, 12)? != 1
            || [6, 10, 16, 18]
                .into_iter()
                .any(|i| self.read_at(info, i) != Ok(0))
        {
            return Ok(0);
        }
        if !stretch {
            let Some(Some((width, pixels))) = self.graphics.bitmaps.get(slot) else {
                return Ok(0);
            };
            if *width != w || pixels.len() != w * h || start >= h || n == 0 {
                return Ok(0);
            }
            let lines = n.min(h - start);
            let src = self.dib(info, data, w, lines, bits)?;
            if let Some((_, d)) = &mut self.graphics.bitmaps[slot] {
                d[(h - start - lines) * w..(h - start) * w].copy_from_slice(&src)
            }
            return Ok(lines as u16);
        }
        let [x, y, dw, dh, sx, sy, sw, sh] = coords;
        if dw == 0
            || dh == 0
            || dw * dh > 524288
            || sw == 0
            || sh == 0
            || sx + sw > w
            || sy + sh > h
        {
            return Ok(0);
        }
        let src = self.dib(info, data, w, h, bits)?;
        let mut dest = Vec::with_capacity(dw * dh);
        for j in 0..dh {
            let row = (h - sy - sh + j * sh / dh) * w;
            for i in 0..dw {
                dest.push(src[row + sx + i * sw / dw])
            }
        }
        if self.graphics.memory_index(dc).is_some() {
            let Some((width, d)) = self.surface_mut(dc) else {
                return Ok(0);
            };
            blit(d, width, x as i16 as i32, y as i16 as i32, &dest, dw)
        } else if self.active_dc(dc) && self.graphics.pixels + dw * dh <= 524288 {
            self.graphics
                .record(Draw::Bitmap(x as i16, y as i16, dw as u16, dest))?;
            self.graphics.pixels += dw * dh;
        } else {
            return Ok(0);
        }
        Ok(sh as u16)
    }
}
