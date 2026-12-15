//! Additional task-local USER services. Never use guest strings as host paths.
use super::*;
use alloc::collections::VecDeque;
pub(super) struct Port {
    dcb: [u8; 25],
    queue: VecDeque<u8>,
    capacity: usize,
    paused: bool,
    mask: u16,
    events: u16,
}
impl Cpu {
    fn control_table(&self, parent: u16) -> Option<(&Template, u16)> {
        let first = if parent == 1 {
            0x100
        } else {
            parent.checked_add(1)?
        };
        let t = match parent {
            1 => self.user.frame_controls.as_ref()?,
            3 => self.user.dialog.as_ref()?,
            h if h >= 0x500 && h & 127 == 0 => {
                &self.user.modeless.get(((h - 0x500) / 128) as usize)?.0
            }
            _ => return None,
        };
        Some((t, first))
    }
    fn handle_at(&self, x: i16, y: i16) -> u16 {
        for (i, _) in self.child_order().rev() {
            if let Some((_, [l, t, r, b])) = self.child_bounds(i)
                && (l..r).contains(&x)
                && (t..b).contains(&y)
            {
                return 0x400 + i as u16;
            }
        }
        let (w, h) = self.client_size();
        (self.user.frame && (x as u16) < w && (y as u16) < h) as u16
    }
    pub(super) fn controls(&mut self, api: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        match api {
            GetScrollRange => {
                let hi = self.ptr()?;
                let lo = self.ptr()?;
                let bar = self.pop()?;
                self.pop()?;
                let Some(&(a, b, _)) = self.user.scroll.get(bar as usize) else {
                    return Ok(0);
                };
                for (p, v) in [(lo, a), (hi, b)] {
                    if p != (0, 0) {
                        self.buffer(p, 2)?.copy_from_slice(&v.to_le_bytes())
                    }
                }
                Ok(1)
            }
            CalcChildScroll => {
                let bar = self.pop()?;
                let h = self.pop()?;
                let (w, t) = self.child_size(h);
                for axis in 0..2 {
                    if bar == 3 || bar == axis as u16 {
                        let end = self
                            .user
                            .children
                            .iter()
                            .filter(|c| c.parent == h && c.visible && !c.destroyed)
                            .map(|c| c.rect[axis].saturating_add(c.rect[axis + 2]))
                            .max()
                            .unwrap_or(0);
                        let max = end.saturating_sub([w, t][axis] as i16).max(0);
                        let scroll = &mut self.user.scroll[axis];
                        *scroll = (0, max, scroll.2.clamp(0, max));
                    }
                }
                Ok(1)
            }
            InvalidateRgn => {
                self.pop()?;
                self.pop()?;
                let h = self.pop()?;
                Ok(if h == 1 {
                    self.user.frame && self.invalidate()
                } else {
                    self.paint_child(h)
                } as u16)
            }
            FlashWindow => {
                let invert = self.pop()? != 0;
                let h = self.pop()?;
                if h != 1 || !self.user.frame {
                    return Ok(0);
                }
                let old = self.user.flashing;
                self.user.flashing = invert && !old;
                self.invalidate();
                Ok((!old) as u16)
            }
            GetKeyboardState | SetKeyboardState => {
                let p = self.ptr()?;
                if matches!(api, SetKeyboardState) {
                    let mut keys = alloc::boxed::Box::new([0; 256]);
                    keys.copy_from_slice(self.buffer(p, 256)?);
                    self.user.keys = Some(keys)
                } else {
                    let keys = self.user.keys.as_deref().copied().unwrap_or_else(|| {
                        core::array::from_fn(|i| {
                            let v = host.key_state(i as u16);
                            ((v >> 8) & 128 | v & 1) as u8
                        })
                    });
                    self.buffer(p, 256)?.copy_from_slice(&keys)
                }
                Ok(1)
            }
            GetMessageTime => {
                let t = self.user.last_time;
                self.reg[2] = (t >> 16) as u16;
                Ok(t as u16)
            }
            ChildWindowFromPoint => {
                let (y, x) = self.ptr()?;
                let parent = self.pop()?;
                if self.child_origin(parent).is_none() {
                    return Ok(0);
                }
                let (w, h) = self.child_size(parent);
                if x >= w || y >= h {
                    return Ok(0);
                }
                // POINT is relative to the parent client. Include hidden and
                // disabled immediate children, unlike screen hit testing.
                for (i, c) in self.child_order().rev() {
                    if c.parent != parent || c.destroyed {
                        continue;
                    }
                    let [l, t, width, height] = c.rect;
                    if (0..i32::from(width)).contains(&(i32::from(x) - i32::from(l)))
                        && (0..i32::from(height)).contains(&(i32::from(y) - i32::from(t)))
                    {
                        return Ok(0x400 + i as u16);
                    }
                }
                Ok(parent)
            }
            WindowFromPoint => {
                let (y, x) = self.ptr()?;
                Ok(self.handle_at(x as i16, y as i16))
            }
            GetDlgCtrlID => {
                let h = self.pop()?;
                if let Some(c) = self.user.children.get(h.wrapping_sub(0x400) as usize) {
                    return Ok(if c.destroyed { 0 } else { c.id });
                }
                let parent = match h {
                    0x500.. => h & !127,
                    0x100..=0x1ff => 1,
                    _ => 3,
                };
                Ok(self
                    .control_table(parent)
                    .and_then(|(t, base)| t.controls.get(h.wrapping_sub(base) as usize))
                    .map_or(0, |c| c.id))
            }
            GetNextDlgTabItem => {
                let prev = self.pop()? != 0;
                let h = self.pop()?;
                let parent = self.pop()?;
                let Some((t, base)) = self.control_table(parent) else {
                    return Ok(0);
                };
                let n = t.controls.len();
                let i = h.wrapping_sub(base) as usize;
                let start = if i < n {
                    i
                } else if prev {
                    0
                } else {
                    n.saturating_sub(1)
                };
                for j in 1..=n {
                    let idx = (start + if prev { n - j } else { j }) % n;
                    let c = &t.controls[idx];
                    if c.visible && c.enabled && c.tab_stop {
                        return Ok(base + idx as u16);
                    }
                }
                Ok(0)
            }
            CallMsgFilter => {
                let code = self.pop()?;
                let p = self.ptr()?;
                if let Some(proc) = self.user.filter {
                    return self.invoke_words(proc, &[code, 0, p.0, p.1], host);
                }
                Ok(0)
            }
            GetClipboardFormatName => {
                let n = self.pop()?;
                let p = self.ptr()?;
                let id = self.pop()?;
                let Some(name) = self
                    .user
                    .formats
                    .get(id.wrapping_sub(0xc000) as usize)
                    .cloned()
                else {
                    return Ok(0);
                };
                self.copy_label(p, n, &name)
            }
            SetClipboardViewer => {
                let h = self.pop()?;
                let v = &mut self.user.viewers;
                if h == 0 || v.len() >= 64 {
                    return Ok(0);
                }
                v.retain(|&k| k != h);
                let old = v.last().copied().unwrap_or(0);
                v.push(h);
                self.notify(h, 0x308, 0, 0);
                Ok(old)
            }
            ChangeClipboardChain => {
                let next = self.pop()?;
                let h = self.pop()?;
                let v = &mut self.user.viewers;
                let Some(i) = v.iter().position(|&k| k == h) else {
                    return Ok(0);
                };
                v.remove(i);
                if let Some(&head) = v.last() {
                    self.notify(head, 0x30d, h, next);
                }
                Ok(1)
            }
            DlgDirList | DlgDirSelect => self.directory_control(api),
            DragObject => {
                let cursor = self.pop()?;
                let data = self.pop()?;
                let format = self.pop()?;
                let source = self.pop()?;
                let parent = self.pop()?;
                self.pop()?;
                let [x, y] = self.user.pointer;
                let target = self.handle_at(x as i16, y as i16);
                self.reg[2] = 0;
                if target == 0 || target == source {
                    return Ok(0);
                }
                let proc = if target == 1 {
                    self.user.proc
                } else {
                    self.user.children[(target - 0x400) as usize].proc
                };
                if proc == (0, 0) {
                    return Ok(0);
                }
                let sp = self.reg[4];
                for v in [0, 0, 0, y, x, data, format, target, source].into_iter() {
                    self.push(v)?
                }
                let ptr = (self.image.ss, self.reg[4]);
                let old = self.user.cursor;
                self.user.cursor = cursor;
                let res = if self.invoke(proc, target, 0x131, 0, ptr, host)? != 0 {
                    self.invoke(proc, target, 0x130, parent, ptr, host)?
                } else {
                    0
                };
                self.user.cursor = old;
                self.reg[4] = sp;
                Ok(res)
            }
            CopyIcon | GetInternalIconHeader | DumpIcon | LoadIconHandler => self.icon_service(api),
            WNetErrorText => {
                let cap = self.pop()?;
                let p = self.ptr()?;
                let code = self.pop()?;
                let text = match code {
                    1 => "Network operation not supported",
                    5 => "Access denied",
                    0x32 => "No network provider",
                    _ => "Network error",
                };
                if cap as usize <= text.len() {
                    return Ok(3);
                }
                self.put_string(p, cap as usize, text)?;
                Ok(0)
            }
            WNetGetDirectoryType => {
                let out = self.ptr()?;
                let path = self.ptr()?;
                if self.string(path)?.starts_with(r"\\") {
                    return Ok(0x32);
                }
                self.buffer(out, 2)?.fill(0);
                Ok(0)
            }
            WNetBrowseDialog
            | WNetAddConnection
            | WNetCancelConnection
            | WNetRestoreConnection
            | WNetConnectDialog
            | WNetDisconnectDialog
            | WNetConnectionDialog
            | WNetPropertyDialog
            | WNetDirectoryNotify
            | WNetGetPropertyText => {
                // No redirector is installed. WN_NOT_SUPPORTED. Never read credentials.
                let words = match api {
                    WNetAddConnection | WNetPropertyDialog => 6,
                    WNetCancelConnection | WNetRestoreConnection => 3,
                    WNetBrowseDialog | WNetDirectoryNotify => 4,
                    WNetGetPropertyText => 8,
                    _ => 2,
                };
                for _ in 0..words {
                    self.pop()?;
                }
                Ok(1)
            }
            _ => self.comm(api),
        }
    }
    fn directory_control(&mut self, api: Api) -> Result<u16> {
        let list = matches!(api, Api::DlgDirList);
        let (attrs, label) = if list {
            (self.pop()?, self.pop()?)
        } else {
            (0, 0)
        };
        let id = self.pop()?;
        let p = self.ptr()?;
        let parent = self.pop()?;
        let entries = if list {
            let mask = if p == (0, 0) {
                "*.*".into()
            } else {
                String::from(self.string(p)?)
            };
            let mut names = self.drive.directory_entries(&mask, attrs);
            if attrs & 0x4000 != 0 {
                names.push("[-c-]".into())
            }
            names
        } else {
            Vec::new()
        };
        let cwd = alloc::format!("C:\\{}", self.drive.cwd);
        let t = match parent {
            1 => self.user.frame_controls.as_mut(),
            3 => self.user.dialog.as_mut(),
            _ => self.user.modeless_mut(parent).map(|m| &mut m.0),
        };
        let Some(t) = t else { return Ok(0) };
        if list
            && label != 0
            && let Some(c) = t.controls.iter_mut().find(|c| c.id == label)
        {
            c.text = cwd;
        }
        let Some(c) = t.controls.iter_mut().find(|c| c.id == id) else {
            return Ok((list && id == 0) as u16);
        };
        if list {
            c.kind = ControlKind::Directory;
            c.selection = Some((0, 0));
            c.text = entries.join("\n");
            return Ok(1);
        }
        let entry = c
            .text
            .lines()
            .nth(c.selection.map_or(0, |v| v.0 as usize))
            .unwrap_or("");
        let dir = entry.starts_with('[');
        let name = if entry == "[-c-]" {
            "C:".into()
        } else if dir {
            alloc::format!("{}\\", entry.trim_matches(&['[', ']'][..]))
        } else {
            String::from(entry)
        };
        self.put_string(p, 128, &name)?;
        Ok(dir as u16)
    }
}
impl Cpu {
    // LOOP: is an explicit, task-private diagnostic port. A physical COM name
    // must fail rather than acknowledge data that nobody will transmit.
    fn comm(&mut self, op: Api) -> Result<u16> {
        use Api::*;
        if matches!(op, OpenComm) {
            let output = self.pop()?;
            let input = self.pop()?;
            let p = self.ptr()?;
            let name = self.string(p)?.trim_end_matches(':');
            if !name.eq_ignore_ascii_case("LOOP") {
                return Ok(0xffff);
            }
            if !self.user.ports.is_empty() {
                return Ok(0xfffe);
            }
            let mut dcb = [0; 25];
            dcb[1..3].copy_from_slice(&9600u16.to_le_bytes());
            dcb[3] = 8;
            self.user.ports.push(Port {
                dcb,
                queue: VecDeque::new(),
                capacity: usize::from(input.max(output).clamp(1, 16384)),
                paused: false,
                mask: 0,
                events: 0,
            });
            return Ok(0);
        }
        let n = if matches!(
            op,
            ReadComm | WriteComm | FlushComm | SetCommEventMask | EscapeCommFunction
        ) {
            self.pop()?
        } else {
            0
        };
        let p = if matches!(
            op,
            ReadComm | WriteComm | GetCommState | SetCommState | GetCommError
        ) {
            self.ptr()?
        } else {
            (0, 0)
        };
        let id = if matches!(op, SetCommState) {
            self.read_at(p, 0)? & 255
        } else {
            self.pop()?
        };
        let long = matches!(op, SetCommEventMask | EscapeCommFunction);
        if long {
            self.reg[2] = 0
        }
        if id != 0 || self.user.ports.is_empty() {
            return Ok(if matches!(op, SetCommEventMask) {
                0
            } else {
                65535
            });
        }
        match op {
            CloseComm => {
                let port = self.user.ports.pop().unwrap();
                if port.events != 0 {
                    self.push(port.events)?;
                    self.kernel_call(GlobalFree)?;
                }
            }
            SetCommState => {
                let data = self.buffer(p, 25)?.to_vec();
                if !(4..=8).contains(&data[3]) {
                    return Ok(0xfff5);
                }
                self.user.ports[0].dcb.copy_from_slice(&data)
            }
            GetCommState => {
                let dcb = self.user.ports[0].dcb;
                self.buffer(p, 25)?.copy_from_slice(&dcb)
            }
            GetCommError => {
                if p != (0, 0) {
                    let n = self.user.ports[0].queue.len() as u16;
                    let stat = self.buffer(p, 5)?;
                    stat.fill(0);
                    stat[1..3].copy_from_slice(&n.to_le_bytes())
                }
            }
            FlushComm => {
                if n == 1 {
                    self.user.ports[0].queue.clear()
                } else if n != 0 {
                    return Ok(65535);
                }
            }
            SetCommBreak | ClearCommBreak => self.user.ports[0].paused = matches!(op, SetCommBreak),
            EscapeCommFunction => match n {
                1 | 2 => self.user.ports[0].paused = n == 1,
                3..=6 => {}
                7 => {
                    self.user.ports[0].paused = false;
                    self.user.ports[0].queue.clear()
                }
                _ => return Ok(65535),
            },
            SetCommEventMask => {
                if self.user.ports[0].events == 0 {
                    self.push(0)?;
                    self.push(0)?;
                    self.push(2)?;
                    let h = self.kernel_call(GlobalAlloc)?;
                    if h == 0 {
                        return Ok(0);
                    }
                    self.user.ports[0].events = h;
                }
                let port = &mut self.user.ports[0];
                port.mask = n;
                self.reg[2] = port.events;
            }
            ReadComm | WriteComm => {
                let port = &mut self.user.ports[0];
                if port.paused {
                    return Ok(0);
                }
                let read = matches!(op, ReadComm);
                let len = (n as usize).min(if read {
                    port.queue.len()
                } else {
                    port.capacity - port.queue.len()
                });
                if read {
                    self.buffer(p, len)?;
                    let bytes: Vec<_> = self.user.ports[0].queue.drain(..len).collect();
                    self.buffer(p, len)?.copy_from_slice(&bytes)
                } else {
                    let data = self
                        .seg(p.0)?
                        .bytes
                        .get(p.1 as usize..p.1 as usize + len)
                        .ok_or(Error::Address)?
                        .to_vec();
                    self.user.ports[0].queue.extend(data);
                }
                let port = &self.user.ports[0];
                if port.events != 0 {
                    let flags = port.mask & (4 | u16::from(!port.queue.is_empty()));
                    self.buffer((port.events, 0), 2)?
                        .copy_from_slice(&flags.to_le_bytes())
                }
                return Ok(len as u16);
            }
            _ => return Err(Error::UnsupportedWindow),
        }
        Ok(0)
    }
    pub(in crate::cpu) fn icon_bytes(&self, id: u16) -> Option<&[u8]> {
        if let Some(Some(b)) = self.user.icons.get(id.wrapping_sub(0x7000) as usize) {
            return Some(b);
        }
        let res = |k, i| {
            self.image
                .strings
                .iter()
                .find(|e| e.0 == k && e.1 == i)
                .map(|e| e.2.as_slice())
        };
        let icon = word(res(0x800e, id)?, 18).ok()?;
        res(0x8003, icon)
    }
    fn icon_service(&mut self, op: Api) -> Result<u16> {
        use Api::*;
        if matches!(op, DumpIcon) {
            let xor = self.ptr()?;
            let and = self.ptr()?;
            let header = self.ptr()?;
            let p = self.ptr()?;
            self.reg[2] = 0;
            let Some(data) = self
                .seg(p.0)
                .ok()
                .and_then(|s| s.bytes.get(p.1 as usize..))
                .filter(|d| crate::icon::decode_icon(d).is_some())
            else {
                return Ok(0);
            };
            let header_bytes = data[..40].to_vec();
            if header != (0, 0) {
                self.buffer(header, 40)?.copy_from_slice(&header_bytes)
            }
            for (out, off) in [(and, 616), (xor, 104)] {
                if out != (0, 0) {
                    let b = self.buffer(out, 4)?;
                    b[..2].copy_from_slice(&p.1.wrapping_add(off).to_le_bytes());
                    b[2..].copy_from_slice(&p.0.to_le_bytes())
                }
            }
            self.reg[2] = 128;
            return Ok(512);
        }
        if matches!(op, GetInternalIconHeader) {
            let out = self.ptr()?;
            let p = self.ptr()?;
            let Some(bytes) = self
                .seg(p.0)
                .ok()
                .and_then(|s| s.bytes.get(p.1 as usize..p.1 as usize + 12))
            else {
                return Ok(0);
            };
            let header = bytes.to_vec();
            self.buffer(out, 12)?.copy_from_slice(&header);
            return Ok(1);
        }
        let b = self.pop()?;
        let a = self.pop()?;
        let bytes = if matches!(op, CopyIcon) {
            self.icon_bytes(b)
        } else {
            self.seg(a).ok().map(|s| s.bytes)
        };
        let Some(bytes) = bytes.filter(|b| crate::icon::decode_icon(b).is_some()) else {
            return Ok(0);
        };
        let data = bytes[..744].to_vec();
        Ok(self.add_icon(data))
    }
    pub(super) fn add_icon(&mut self, data: Vec<u8>) -> u16 {
        let icons = &mut self.user.icons;
        let i = icons
            .iter()
            .position(Option::is_none)
            .unwrap_or(icons.len());
        if i >= 128 {
            return 0;
        }
        if i == icons.len() {
            icons.push(None)
        }
        icons[i] = Some(data);
        0x7000 + i as u16
    }
}
