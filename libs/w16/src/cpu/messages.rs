use super::*;
use alloc::collections::VecDeque;
const INPUT_STEPS: usize = 1_000_000;
type Msg = [u16; 5];
struct Timer {
    id: u16,
    period: u64,
    due: u64,
    proc: (u16, u16),
}
#[derive(Default)]
pub(super) struct Messages {
    painting: Vec<u16>,
    pub(super) caret: Option<Caret>,
    pub(super) interval: u16,
    idle_peek: u8,
    nested_peeks: u8,
    pub(super) click: Option<(u16, u16, u16, u64)>,
    queue: VecDeque<Msg>,
    timers: Vec<Timer>,
    pub(super) selection: (usize, usize),
    undo: Option<String>,
    modified: bool,
    font: u16,
    edit_handle: u16,
    limit: usize,
}
pub(super) struct Caret {
    pub owner: u16,
    pub at: [i16; 2],
    pub size: [i16; 2],
    pub hidden: u16,
    pub since: u64,
}
impl Messages {
    pub(super) fn blink(&self) -> u16 {
        if self.interval == 0 {
            530
        } else {
            self.interval
        }
    }
}
impl Cpu {
    pub(super) fn caret_overlay(&self, out: &mut Vec<Draw>, now: u64) -> Option<u64> {
        let c = self.messages.caret.as_ref()?;
        if c.hidden != 0 {
            return None;
        }
        let ([x, y], [l, t, r, b]) = if c.owner == 1 {
            ([0, 0], [0, 0, i16::MAX, i16::MAX])
        } else {
            self.child_bounds(c.owner.wrapping_sub(0x400) as usize)?
        };
        let interval = self.messages.blink() as u64;
        let elapsed = now.saturating_sub(c.since);
        if elapsed / interval % 2 == 0 {
            let a = x.saturating_add(c.at[0]);
            let d = y.saturating_add(c.at[1]);
            let right = r.min(a.saturating_add(c.size[0]));
            let bottom = b.min(d.saturating_add(c.size[1]));
            if a.max(l) < right && d.max(t) < bottom {
                if out.is_empty() {
                    out.extend_from_slice(&self.graphics.ops)
                }
                out.push(Draw::Invert(a.max(l), d.max(t), right, bottom))
            }
        }
        Some(now.saturating_add(interval - elapsed % interval))
    }

    pub(super) fn edit_changed(&mut self, parent: u16, id: u16, hwnd: u16) {
        if self.messages.queue.len() < 256 {
            self.messages
                .queue
                .push_back([parent, 0x111, id, hwnd, 0x300]);
        }
    }
    pub(super) fn notify(&mut self, h: u16, msg: u16, wp: u16, lo: u16) {
        if h != 0 && self.messages.queue.len() < 256 {
            self.messages.queue.push_back([h, msg, wp, lo, 0]);
        }
    }
    pub(super) fn wave_notify(&mut self, w: u16, msg: u16, p: (u16, u16)) {
        if w != 0 && self.messages.queue.len() < 256 {
            self.messages.queue.push_back([w, msg, 0x7100, p.1, p.0]);
        }
    }
    pub(super) fn mdi_resized(&mut self, id: u16, kind: u16) {
        let (w, h) = self.child_size(id);
        self.messages
            .queue
            .retain(|m| m[0] != id || !matches!(m[1], 5 | 15));
        if self.messages.queue.len() <= 254 {
            self.messages.queue.push_back([id, 5, kind, w, h]);
            self.paint_child(id);
        }
    }
    pub(super) fn paint_child(&mut self, id: u16) -> bool {
        let Some(c) = self.user.children.get(id.wrapping_sub(0x400) as usize) else {
            return false;
        };
        if c.destroyed {
            return false;
        }
        if (c.proc == (0, 0) && c.list.is_none())
            || !c.visible
            || self.messages.queue.iter().any(|m| m[..2] == [id, 15])
        {
            return true;
        }
        if self.messages.queue.len() >= 256 {
            return false;
        }
        self.messages.queue.push_back([id, 15, 0, 0, 0]);
        true
    }
    pub(super) fn validate(&mut self, id: u16) {
        self.messages.painting.retain(|h| *h != id);
        self.messages.queue.retain(|m| m[..2] != [id, 15]);
    }
    pub(super) fn needs_paint(&self, id: u16) -> bool {
        id != 0
            && (self.messages.painting.contains(&id)
                || self.messages.queue.iter().any(|m| m[..2] == [id, 15]))
    }
    pub(super) fn take_paint(&mut self) -> bool {
        if let Some(i) = self.messages.queue.iter().position(|m| m[..2] == [1, 15]) {
            self.messages.queue.remove(i);
            true
        } else {
            false
        }
    }
    pub(super) fn invalidate(&mut self) -> bool {
        if self.messages.queue.iter().any(|m| m[..2] == [1, 15]) {
            return true;
        }
        if self.messages.queue.len() >= 256 {
            return false;
        }
        self.messages.queue.push_back([1, 15, 0, 0, 0]);
        true
    }
    pub(super) fn edit_message(
        &mut self,
        host: &mut impl Host,
        msg: u16,
        wp: u16,
        lp: (u16, u16),
    ) -> Result<u16> {
        match msg {
            0x300 | 0x301 => {
                let (a, b) = self.messages.selection;
                if let Some(s) = self
                    .user
                    .text
                    .as_deref()
                    .and_then(|s| s.get(a..b))
                    .filter(|s| !s.is_empty())
                {
                    host.clipboard(Some(s));
                    if msg == 0x300 {
                        return self.send_edit(0x303, 0, (0, 0));
                    }
                }
                Ok(0)
            }
            0x302 => {
                host.clipboard(None);
                Ok(0)
            }
            _ => self.send_edit(msg, wp, lp),
        }
    }
    pub(super) fn send_edit(&mut self, msg: u16, wp: u16, lp: (u16, u16)) -> Result<u16> {
        let text = self.user.text.as_deref().ok_or(Error::UnsupportedWindow)?;
        self.reg[2] = 0;
        match msg {
            0x30 => {
                self.messages.font = wp;
                Ok(0)
            }
            0x31 => Ok(self.messages.font),
            0x41d => {
                self.messages.undo = None;
                Ok(0)
            }
            0xd => {
                let n = text.len().min(wp.saturating_sub(1) as usize);
                if wp != 0 {
                    let copy = text.as_bytes()[..n].to_vec();
                    let dest = self.buffer(lp, n + 1)?;
                    dest[..n].copy_from_slice(&copy);
                    dest[n] = 0
                }
                Ok(n as u16)
            }
            0xe => Ok(text.len() as u16),
            0x400 => {
                self.reg[2] = self.messages.selection.1 as u16;
                Ok(self.messages.selection.0 as u16)
            }
            0x401 => {
                let a = (lp.1 as usize).min(text.len());
                let b = (lp.0 as usize).min(text.len());
                self.messages.selection = if lp.1 == 65535 {
                    (text.len(), text.len())
                } else {
                    (a.min(b), a.max(b))
                };
                Ok(0)
            }
            0x408 => Ok(self.messages.modified as u16),
            0x409 => {
                self.messages.modified = wp != 0;
                Ok(0)
            }
            0x40a => Ok((text.bytes().filter(|&c| c == 10).count() + 1) as u16),
            0xb | 0x115 | 0x114 | 0x40e => Ok(0),
            0x418 => Ok(0),
            0x40d => {
                let mut bytes = text.as_bytes().to_vec();
                bytes.push(0);
                let old = self.messages.edit_handle;
                if old != 0 {
                    self.push(old)?;
                    self.push(bytes.len() as u16)?;
                    self.push(2)?;
                } else {
                    self.push(2)?;
                    self.push(bytes.len() as u16)?;
                }
                let handle = self.kernel_call(if old == 0 {
                    Api::LocalAlloc
                } else {
                    Api::LocalReAlloc
                })?;
                if handle != 0 {
                    self.buffer((self.image.instance, self.local_addr(handle)?), bytes.len())?
                        .copy_from_slice(&bytes);
                    self.messages.edit_handle = handle;
                }
                Ok(handle)
            }
            0x40c => {
                self.push(wp)?;
                let n = self.kernel_call(Api::LocalSize)? as usize;
                if n == 0 {
                    return Ok(0);
                }
                let s = self.string((self.image.instance, self.local_addr(wp)?))?;
                if s.len() >= n {
                    return Err(Error::Address);
                }
                self.user.text = Some(s.into());
                self.messages.edit_handle = wp;
                self.messages.selection = (0, 0);
                self.messages.modified = false;
                self.messages.undo = None;
                Ok(1)
            }
            0x415 => {
                self.messages.limit = if wp == 0 {
                    32766
                } else {
                    usize::from(wp).min(32766)
                };
                Ok(0)
            }
            0x416 => Ok(self.messages.undo.is_some() as u16),
            0x304 | 0x417 => {
                if let Some(old) = self.messages.undo.take() {
                    self.user.text = Some(old);
                    self.messages.selection = (0, 0);
                    self.messages.modified = true;
                    Ok(1)
                } else {
                    Ok(0)
                }
            }
            0xc | 0x412 | 0x303 => {
                let insert = if msg == 0x303 { "" } else { self.string(lp)? };
                let (a, b) = if msg == 0xc {
                    (0, text.len())
                } else {
                    self.messages.selection
                };
                if a > b || !text.is_char_boundary(a) || !text.is_char_boundary(b) {
                    return Err(Error::Address);
                }
                if text.len() - (b - a) + insert.len() > 32766 {
                    return Err(Error::Limit);
                }
                let mut new = String::from(text);
                new.replace_range(a..b, insert);
                let cursor = a + insert.len();
                self.messages.selection = (cursor, cursor);
                self.messages.undo = self.user.text.replace(new);
                self.messages.modified = msg != 0xc;
                Ok(1)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
    pub(super) fn input_budget(&self) -> usize {
        self.image.step_budget().max(INPUT_STEPS)
    }
    pub(super) fn message_call(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        match op {
            GetSystemMetrics => Ok(match self.pop()? {
                0 | 16 => 640,
                1 => 480,
                17 => 459, // maximized client height without caption
                2 | 3 | 9 | 10 => 12,
                4 | 15 => 21,
                5 | 6 => 1,
                11 | 12 => 32,
                _ => 0,
            }),
            SendMessage | PostMessage => {
                let lp = self.ptr()?;
                let wp = self.pop()?;
                let msg = self.pop()?;
                let id = self.pop()?;
                if id == 0x300 && self.user.mdi && msg == 0x220 && matches!(op, SendMessage) {
                    let class = self.string((self.read_at(lp, 2)?, self.read_at(lp, 0)?))?;
                    let title_ptr = (self.read_at(lp, 6)?, self.read_at(lp, 4)?);
                    let title = if title_ptr == (0, 0) {
                        ""
                    } else {
                        self.string(title_ptr)?
                    };

                    let Some((_, proc, _, _)) = self
                        .user
                        .classes
                        .iter()
                        .find(|e| e.0.eq_ignore_ascii_case(class))
                    else {
                        return Ok(0);
                    };
                    if self.user.children.len() >= 256 {
                        return Ok(0);
                    }
                    let proc = *proc;
                    let (w, height) = self.client_size();
                    // MDICREATESTRUCT uses little-endian far pointers. CREATESTRUCT
                    // is pushed in reverse word order and points back to it.
                    let mut words = [0; 15];
                    for i in 0..11 {
                        words[14 - i] = self.read_at(lp, 2 * i)?;
                    }
                    let (x, y, cx, cy) =
                        if words[9] == 0x8000 || words[7] == 0 || words[7] == 0x8000 {
                            let step = 6 + (self.user.children.len() as u16 % 6) * 18;
                            (
                                step,
                                step,
                                w.saturating_sub(step + 6),
                                height.saturating_sub(step + 6),
                            )
                        } else {
                            (words[9], words[8], words[7], words[6])
                        };
                    let create = [
                        words[13],
                        words[14],
                        words[11],
                        words[12],
                        words[4] | 0x5000,
                        words[5],
                        x,
                        y,
                        cx,
                        cy,
                        id,
                        0,
                        words[10],
                        lp.0,
                        lp.1,
                    ];
                    let h = self.add_child(Child::new(
                        title.into(),
                        proc,
                        0,
                        id,
                        class,
                        (create[4], create[5]),
                        [x, y, cx, cy],
                    ))?;
                    if self.create_callback(h, proc, create, host)? == 0xffff {
                        self.user.children[(h - 0x400) as usize].destroyed = true;
                        return Ok(0);
                    }
                    self.activate_mdi(h);
                    self.paint_child(h);
                    self.reg[2] = 0;
                    return Ok(h);
                }
                if id == 0x300 && self.user.mdi && matches!(op, SendMessage) {
                    return self.mdi_message(msg, wp, lp, host);
                }
                if matches!(op, PostMessage) {
                    if self.messages.queue.len() >= 256 {
                        return Ok(0);
                    }
                    self.messages.queue.push_back([id, msg, wp, lp.1, lp.0]);
                    Ok(1)
                } else if id == 1 {
                    self.callback(msg, wp, lp, host)
                } else if self.user.is_edit(id) {
                    self.edit_message(host, msg, wp, lp)
                } else if let Some(c) = self.user.children.get(id.wrapping_sub(0x400) as usize)
                    && !c.destroyed
                    && c.proc != (0, 0)
                {
                    self.invoke(c.proc, id, msg, wp, lp, host)
                } else {
                    self.default_window(id, msg, wp, lp, host)
                }
            }
            SetTimer | KillTimer => {
                let mut proc = (0, 0);
                let interval = if matches!(op, SetTimer) {
                    proc = self.ptr()?;
                    if proc != (0, 0) {
                        let code = self.seg(proc.0)?;
                        if code.data || proc.1 as usize >= code.bytes.len() {
                            return Err(Error::Callback);
                        }
                    }
                    self.pop()?.max(10) as u64
                } else {
                    0
                };
                let id = self.pop()?;
                let hwnd = self.pop()?;
                if hwnd != 1 || id == 0 {
                    return Ok(0);
                }
                let n = self.messages.timers.len();
                self.messages.timers.retain(|t| t.id != id);
                if interval == 0 {
                    return Ok((n != self.messages.timers.len()) as u16);
                }
                if self.messages.timers.len() >= 16 {
                    return Ok(0);
                }
                self.messages.timers.push(Timer {
                    id,
                    period: interval,
                    due: host.millis().saturating_add(interval),
                    proc,
                });
                Ok(id)
            }
            GetInputState => Ok(self
                .messages
                .queue
                .iter()
                .any(|e| matches!(e[1], 0x100..=0x109|0x201..=0x209))
                as u16),
            GetMessage | PeekMessage | WaitMessage => {
                let waiting = matches!(op, WaitMessage);
                let peek = matches!(op, PeekMessage);
                let remove = !waiting && (!peek || self.pop()? & 1 != 0);
                let (min, max, hwnd, p) = if waiting {
                    (0, 0, 0, (0, 0))
                } else {
                    let max = self.pop()?;
                    let min = self.pop()?;
                    let hwnd = self.pop()?;
                    let p = self.ptr()?;
                    self.buffer(p, 18)?;
                    (min, max, hwnd, p)
                };
                let accepts = |id, msg| {
                    (hwnd == 0 || hwnd == id)
                        && ((min == 0 && max == 0) || (min..=max).contains(&msg))
                };
                let mut polled = false;
                let event = loop {
                    if let Some(i) = self.messages.queue.iter().position(|m| accepts(m[0], m[1])) {
                        let value = self.messages.queue[i];
                        self.messages.idle_peek = 0;
                        if remove {
                            self.messages.queue.remove(i);
                            if value[1] == 15 {
                                if !self.messages.painting.contains(&value[0])
                                    && self.messages.painting.len() < 128
                                {
                                    self.messages.painting.push(value[0])
                                }
                            }
                        }
                        break value;
                    }
                    if let Some(code) = self.user.quit {
                        if remove {
                            self.user.quit = None;
                        }
                        break [0, 0x12, code, 0, 0];
                    }
                    let now = host.millis();
                    let timer = self
                        .messages
                        .timers
                        .iter_mut()
                        .filter(|_| accepts(1, 0x113))
                        .min_by_key(|t| t.due);
                    let deadline = if let Some(t) = timer {
                        if t.due <= now {
                            if remove {
                                t.due = now.saturating_add(t.period);
                            }
                            break [1, 0x113, t.id, t.proc.1, t.proc.0];
                        }
                        Some(t.due)
                    } else {
                        None
                    };
                    if !peek
                        && self.depth == 0
                        && !self.user.frame
                        && let Some((i, (dialog, proc, _))) =
                            self.user.modeless.iter_mut().enumerate().find(|(_, d)| d.2)
                    {
                        let id = host.modal(dialog)?;
                        let hwnd = 0x500 + i as u16 * 128;
                        let control = dialog
                            .controls
                            .iter()
                            .position(|c| c.id == id)
                            .map_or(0, |index| hwnd + index as u16 + 1);
                        let proc = *proc;
                        self.remaining = self.input_budget();
                        if id == 2 {
                            self.invoke(proc, hwnd, 16, 0, (0, 0), host)?;
                            if self.user.quit.is_none() {
                                self.user.quit = Some(0)
                            }
                        } else {
                            self.invoke(proc, hwnd, 0x111, id, (0, control), host)?;
                        }
                        continue;
                    }
                    // A one-off probe in a callback must not advance scripted
                    // input. Repeated nested peeks, however, are a modal loop
                    // (e.g. toolbar hover tracking) and need fresh mouse input.
                    let nested = peek && self.depth != 0 && self.user.capture == 0;
                    self.messages.nested_peeks = if nested {
                        self.messages.nested_peeks.saturating_add(1)
                    } else {
                        0
                    };
                    if !self.user.visible
                        || !self.user.frame
                        || (nested && self.messages.nested_peeks <= 3)
                    {
                        if peek {
                            return Ok(0);
                        }
                        if let Some(end) = deadline {
                            host.wait_ms(end - now)?;
                            if host.millis() < end {
                                return Err(Error::UnsupportedWindow);
                            }
                            continue;
                        }
                        return Err(Error::UnsupportedWindow);
                    }
                    if peek && polled {
                        return Ok(0);
                    }
                    polled = true;
                    // A top-level input boundary follows the guest's save command,
                    // including replace-by-rename. Never publish a nested dialog's
                    // partially written document from inside its callback.
                    if self.depth == 0 {
                        self.drive.checkpoint(host)?;
                    }
                    let mut overlay = Vec::new();
                    if let Some(template) = &self.user.frame_controls {
                        overlay = self.surface_ops(None).to_vec();
                        for c in &template.controls {
                            if c.kind == ControlKind::Label && c.visible && !c.text.is_empty() {
                                let [x, y, w, _] = c.rect;
                                let left = if c.right {
                                    x.saturating_add(w)
                                        .saturating_sub((c.text.len().min(128) * 4) as u16)
                                } else {
                                    x
                                };
                                overlay.push(Draw::Text(
                                    left.saturating_mul(2) as i16,
                                    y.saturating_mul(2) as i16,
                                    c.text.clone(),
                                    16,
                                    0,
                                ));
                            }
                        }
                    }
                    self.compose_children(&mut overlay);
                    let deadline = match (self.caret_overlay(&mut overlay, now), deadline) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                    // Yield on consecutive empty polls. Wake for input, a timer or a caret blink.
                    // Some guests split idle layout over several PeekMessage calls.
                    let wait = peek && self.messages.idle_peek >= 8;
                    // Give incremental layout a few short timed wakeups before
                    // backing off to the normal idle interval. Input wakes us early.
                    let shift = self.messages.idle_peek.saturating_sub(8).min(9);
                    let wake =
                        now.saturating_add((2u64 << shift).min(if nested { 16 } else { 530 }));
                    let attention;
                    let title = if self.user.flashing {
                        attention = alloc::format!("• {}", self.user.title);
                        attention.as_str()
                    } else {
                        self.user.title.as_str()
                    };
                    let input = host.input(
                        Frame {
                            mdi: self.user.mdi,
                            accepts_drop: self.user.drops && self.user.drop_info.is_none(),
                            local_bitmap: self.user.clip.bitmap != 0,
                            size: self.user.size,
                            wrap: self.user.wrap,
                            title,
                            text: self.user.text.as_deref(),
                            selection: self.messages.selection,
                            commands: &self.menu.commands,
                            menu_flags: &self.menu.flags,
                            groups: &self.menu.groups,
                            accels: &self.menu.accelerators,
                            drawing: if overlay.is_empty() {
                                self.surface_ops(None)
                            } else {
                                &overlay
                            },
                        },
                        if wait {
                            Some(deadline.unwrap_or(wake).min(wake))
                        } else if peek {
                            Some(now)
                        } else {
                            deadline
                        },
                    )?;
                    self.messages.idle_peek = if peek && input.event.is_none() {
                        self.messages.idle_peek.saturating_add(1)
                    } else {
                        0
                    };
                    if wait && host.millis() > now {
                        self.remaining = self.input_budget();
                    }
                    if let Some((edited, a, b)) = input.edit {
                        if edited.len() > 32766
                            || (self.messages.limit > 0
                                && edited.len() > self.messages.limit
                                && edited.len() > self.user.text.as_ref().map_or(0, String::len))
                        {
                            return Err(Error::Limit);
                        }
                        if a > b || !edited.is_char_boundary(a) || !edited.is_char_boundary(b) {
                            return Err(Error::Address);
                        }
                        if self.user.text.as_ref() != Some(&edited) {
                            self.messages.undo = self.user.text.replace(edited);
                            self.messages.modified = true;
                            if self.messages.edit_handle != 0
                                && self.send_edit(0x40d, 0, (0, 0))? == 0
                            {
                                return Err(Error::Limit);
                            }
                        }
                        self.messages.selection = (a, b);
                    }
                    if let Some([msg, wp, lo, hi]) = input.event {
                        // The frontend requests a group by index before creating its popup.
                        // Let the guest supply dynamic labels and enabled states first.
                        if matches!(msg, 0x116 | 0x117) {
                            self.remaining = self.input_budget();
                            self.callback(0x116, 100, (0, 0), host)?;
                            if msg == 0x117
                                && let Some((submenu, pos)) = self.menu.popup_at(wp as usize)
                            {
                                self.callback(0x117, submenu, (0, pos), host)?;
                            }
                            polled = false;
                            continue;
                        }
                        if msg == 0x111
                            && let Some(text) = host.take_paste(wp)
                        {
                            self.import_text(&text)?;
                        }
                        if self.messages.queue.len() >= 256 {
                            return Err(Error::Limit);
                        }
                        if msg == 5 {
                            self.user.size = Some((lo, hi));
                        }
                        if matches!(msg, 0x200..=0x205) {
                            self.user.pointer = [lo, hi];
                        }
                        let mut event = if msg == 0x20a {
                            let [x, y] = self.user.pointer;
                            let mut target = self.child_event(0x200, 0, x, y);
                            if !self
                                .user
                                .children
                                .get(target[0].wrapping_sub(0x400) as usize)
                                .is_some_and(|c| c.list.is_some())
                            {
                                target[0] = self.user.focus;
                            }
                            if !self
                                .user
                                .children
                                .get(target[0].wrapping_sub(0x400) as usize)
                                .is_some_and(|c| c.list.is_some())
                            {
                                // Old document views use a sibling SBS_VERT control.
                                // WM_VSCROLL carries its handle in HIWORD(lParam).
                                let Some(view) = self
                                    .user
                                    .children
                                    .get(target[0].wrapping_sub(0x400) as usize)
                                else {
                                    continue;
                                };
                                let Some(i) = self.user.children.iter().position(|c| {
                                    c.parent == view.parent
                                        && c.visible
                                        && !c.destroyed
                                        && c.class == "SCROLLBAR"
                                        && c.style & 1 != 0
                                }) else {
                                    continue;
                                };
                                [view.parent, 0x115, wp, 0, 0x400 + i as u16]
                            } else {
                                [target[0], 0x115, wp, 0, 0]
                            }
                        } else if msg == 0x233 {
                            self.remaining = self.input_budget();
                            let Some((name, bytes)) = host.take_drop() else {
                                continue;
                            };
                            let Some(handle) = self.stage_drop(&name, bytes) else {
                                continue;
                            };
                            [1, msg, handle, 0, 0]
                        } else {
                            self.child_event(msg, wp, lo, hi)
                        };
                        if msg == 0x201
                            && self
                                .user
                                .children
                                .get(event[0].wrapping_sub(0x400) as usize)
                                .is_some_and(|c| c.list.is_some())
                        {
                            let h = event[0];
                            let now = host.millis();
                            if self.messages.click.is_some_and(|(old, x, y, t)| {
                                old == h
                                    && lo.abs_diff(x) <= 4
                                    && hi.abs_diff(y) <= 4
                                    && now.saturating_sub(t) <= 500
                            }) {
                                event[1] = 0x203;
                                self.messages.click = None;
                            } else {
                                self.messages.click = Some((h, lo, hi, now))
                            }
                        }
                        if msg == 0x201 && self.user.mdi {
                            self.activate_mdi(event[0]);
                        }
                        if event == [0; 5] {
                            continue;
                        }
                        self.messages.queue.push_back(event);

                        // A real input event starts a fresh timeslice even when
                        // delivered through PeekMessage. Empty polls never do.
                        self.remaining = self.input_budget();
                    } else if !peek {
                        if deadline.is_none_or(|end| host.millis() < end) {
                            return Err(Error::UnsupportedWindow);
                        }
                        self.remaining = self.input_budget();
                    }
                };
                if waiting {
                    return Ok(1);
                }
                // MSG.pt is in desktop coordinates even when lParam is child-relative.
                let [x, y] = self.user.pointer;
                let time = host.millis() as u32;
                self.user.last_time = time;
                if remove && matches!(event[1], 0x201..=0x209) {
                    let button = match event[1] {
                        0x201..=0x203 => 1,
                        0x204..=0x206 => 2,
                        _ => 4,
                    };
                    let keys = self
                        .user
                        .keys
                        .get_or_insert_with(|| alloc::boxed::Box::new([0; 256]));
                    keys[button] = if matches!(event[1], 0x202 | 0x205 | 0x208) {
                        0
                    } else {
                        128
                    };
                }
                if remove && matches!(event[1], 0x100 | 0x101 | 0x104 | 0x105) && event[2] < 256 {
                    let keys = self
                        .user
                        .keys
                        .get_or_insert_with(|| alloc::boxed::Box::new([0; 256]));
                    for vk in 16..=18 {
                        keys[vk] = (host.key_state(vk as u16) >> 8) as u8 & 128;
                    }
                    let k = &mut keys[event[2] as usize];
                    if matches!(event[2], 20 | 144 | 145) && event[1] & 1 == 0 && *k & 128 == 0 {
                        *k ^= 1
                    }
                    *k = (*k & 1) | if event[1] & 1 == 0 { 128 } else { 0 };
                }
                let out = self.buffer(p, 18)?;
                out.fill(0);
                for (pair, v) in out.as_chunks_mut::<2>().0.iter_mut().zip(event) {
                    pair.copy_from_slice(&v.to_le_bytes())
                }
                out[10..14].copy_from_slice(&time.to_le_bytes());
                out[14..16].copy_from_slice(&x.to_le_bytes());
                out[16..18].copy_from_slice(&y.to_le_bytes());
                Ok((peek || event[1] != 0x12) as u16)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
