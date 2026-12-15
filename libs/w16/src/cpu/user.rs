//! A single registered frame and one multiline edit child per guest.
//! The desktop yields on commands, frame input, timers and close requests.
use super::*;
mod accessory;
mod controls;
mod dde;
mod media;
mod ole;
type Ptr = (u16, u16);
const FRAME: u16 = 1;
const EDIT: u16 = 2;
const SECOND_EDIT: u16 = 512;
#[derive(Default)]
pub(super) struct State {
    props: alloc::collections::BTreeMap<(u16, String), u16>,
    media: media::Media,
    exchange: dde::Exchange,
    objects: ole::Objects,
    pub(super) tools: accessory::Tools,
    pub(super) mci: Option<audio::Mci>,
    pub(super) wave: audio::Wave,
    pub(super) wrap: bool,
    alternate: bool,
    replacing: bool,
    pub(super) frame_controls: Option<Template>,
    pub(super) dialog: Option<Template>,
    pub(super) modeless: Vec<(Template, Ptr, bool)>,
    pub(super) resource: Option<(usize, usize)>,
    pub(super) fp: Vec<f64>,
    pub(super) fpu_status: u16,
    pub(super) fpu_control: u16,
    brush_origin: Ptr,
    global_notify: Ptr,
    change_callback: Ptr,
    pub(super) call_hook: Option<Ptr>,
    ole_clients: Vec<Option<String>>,
    ole_docs: Vec<Option<(String, Ptr)>>,
    ole_blocked: bool,
    ole_server: Option<(String, Ptr)>,
    dde_error: u16,
    dde: Option<Ptr>,
    dde_strings: Vec<(String, u16)>,
    services: Vec<u16>,
    pub(super) children: Vec<Child>,
    class_info: Vec<[u8; 26]>,
    pub(super) classes: Vec<(String, Ptr, u16, u16)>,
    pub(super) background: u16,
    pub(super) class: String,
    registered: Vec<String>,
    pub(super) proc: Ptr,
    pub(super) size: Option<(u16, u16)>,
    pub(super) frame: bool,
    pub(super) title: String,
    pub(super) text: Option<String>,
    pub(super) clip: clipboard::Clipboard,
    pub(super) focus: u16,
    pub(super) capture: u16,
    pub(super) cursor_clip: Option<[i16; 4]>,
    cursor: u16,
    pub(super) pointer: [u16; 2],
    pub(super) last_time: u32,
    pub(super) keys: Option<alloc::boxed::Box<[u8; 256]>>,
    pub(super) viewers: Vec<u16>,
    pub(super) flashing: bool,
    filter: Option<Ptr>,
    pub(super) icons: Vec<Option<Vec<u8>>>,
    ports: Vec<controls::Port>,
    scroll: [(i16, i16, i16); 3],
    slots: Vec<((u16, u16, bool), (u16, u16))>,
    cursor_count: i16,
    modal_id: u16,
    error_mode: u16,
    active: u16,
    formats: Vec<String>,
    local_atoms: Vec<(String, u16)>,
    atoms: Vec<(String, u16)>,
    pub(super) mdi: bool,
    mdi_visible: bool,
    pub(super) drops: bool,
    pub(super) drop_info: Option<(u16, String, [u16; 2])>,
    pub(super) drop_seq: u16,
    pub(super) workspace: workspace::State,
    pub(super) visible: bool,
    pub(super) quit: Option<u16>,
}
impl State {
    pub(super) fn modeless_mut(&mut self, h: u16) -> Option<&mut (Template, Ptr, bool)> {
        if h < 0x500 || h & 127 != 0 {
            return None;
        }
        self.modeless.get_mut(((h - 0x500) / 128) as usize)
    }

    pub(super) fn is_edit(&self, id: u16) -> bool {
        matches!(id, EDIT | SECOND_EDIT)
            && self.text.is_some()
            && (self.replacing || self.alternate == (id == SECOND_EDIT))
    }
}
impl Cpu {
    fn sibling(&self, hwnd: u16, dir: u16) -> u16 {
        let index = hwnd.wrapping_sub(0x400) as usize;
        let Some(c) = self.user.children.get(index) else {
            return 0;
        };
        let mut siblings = self
            .user
            .children
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.destroyed && v.parent == c.parent);
        match dir {
            0 => siblings.next(),
            1 => siblings.next_back(),
            2 => siblings.find(|(i, _)| *i > index),
            3 => siblings.rfind(|(i, _)| *i < index),
            _ => None,
        }
        .map_or(0, |(i, _)| 0x400 + i as u16)
    }
    pub(super) fn client_size(&self) -> (u16, u16) {
        self.user.size.unwrap_or(if self.user.text.is_some() {
            (620, 410)
        } else {
            (640, 480)
        })
    }
    pub(super) fn read_at(&self, (sel, off): Ptr, delta: usize) -> Result<u16> {
        word(self.seg(sel)?.bytes, off as usize + delta)
    }
    pub(super) fn buffer(&mut self, (sel, off): Ptr, n: usize) -> Result<&mut [u8]> {
        let (target, base) = self.address(sel);
        if matches!(target, 0xf007 | 0xf00f)
            || !self.seg(target)?.data
                && !(target != sel && self.heap.globals.iter().any(|b| b.addr == target))
        {
            return Err(Error::Address);
        }
        let p = base + off as usize;
        let i = index(target >> 3, self.image.segments.len())?;
        self.image.segments[i]
            .bytes
            .get_mut(p..p + n)
            .ok_or(Error::Address)
    }
    fn optional_text(&self, p: Ptr) -> Result<String> {
        if p == (0, 0) {
            Ok(String::new())
        } else {
            Ok(self.string(p)?.into())
        }
    }
    pub(super) fn callback(
        &mut self,
        msg: u16,
        wp: u16,
        lp: Ptr,
        host: &mut impl Host,
    ) -> Result<u16> {
        self.invoke(self.user.proc, FRAME, msg, wp, lp, host)
    }
    pub(super) fn default_window(
        &mut self,
        hwnd: u16,
        msg: u16,
        wp: u16,
        lp: Ptr,
        host: &mut impl Host,
    ) -> Result<u16> {
        if let Some(c) = self
            .user
            .children
            .get_mut(hwnd.wrapping_sub(0x400) as usize)
            && wp == 0
        {
            match (c.class.as_str(), msg) {
                ("BUTTON", 0xf6) | ("STATIC", 0x173) => return Ok(c.image),
                ("BUTTON", 0xf7) | ("STATIC", 0x172) => {
                    let old = core::mem::replace(&mut c.image, lp.1);
                    self.paint_child(hwnd);
                    return Ok(old);
                }
                _ => {}
            }
        }
        if let Some(c) = self
            .user
            .children
            .get_mut(hwnd.wrapping_sub(0x400) as usize)
        {
            if let Some((mut a, mut b)) = c.edit_range {
                let len = c.title.len();
                a = a.min(len);
                b = b.min(len);
                self.reg[2] = 0;
                match msg {
                    0x87 => return Ok(0x89),
                    0x400 => {
                        self.reg[2] = b as u16;
                        return Ok(a as u16);
                    }
                    0x401 => {
                        c.edit_range = Some(if lp.1 == 65535 {
                            (b, b)
                        } else {
                            ((lp.1 as usize).min(len), (lp.0 as usize).min(len))
                        });
                        return Ok(1);
                    }
                    0x201 => {
                        self.user.focus = hwnd;
                        return Ok(0);
                    }
                    0x100 if matches!(wp, 35..=37 | 39) => {
                        let pos = match wp {
                            35 => len,
                            36 => 0,
                            37 => b.saturating_sub(1),
                            _ => (b + 1).min(len),
                        };
                        c.edit_range = Some((pos, pos));
                        return Ok(0);
                    }
                    0x102 if wp == 8 || (32..=126).contains(&wp) => {
                        if c.style & 0x800 != 0 {
                            return Ok(0);
                        }
                        let (mut l, r) = (a.min(b), a.max(b));
                        if wp == 8 && l == r {
                            l = l.saturating_sub(1);
                        }
                        if !c.title.is_char_boundary(l)
                            || !c.title.is_char_boundary(r)
                            || (len >= 1024 && l == r)
                        {
                            return Ok(0);
                        }
                        c.title.replace_range(l..r, "");
                        if wp != 8 {
                            c.title.insert(l, wp as u8 as char);
                            l += 1;
                        }
                        c.edit_range = Some((l, l));
                        let (id, parent) = (c.id, c.parent);
                        self.edit_changed(parent, id, hwnd);
                        return Ok(1);
                    }
                    0xc => c.edit_range = Some((0, 0)),
                    _ => {}
                }
            }
            // BS_OWNERDRAW also applies to subclassed buttons. The parent
            // supplies the complete face using the child DC (ODT_BUTTON).
            if msg == 15
                && c.style & 15 == 11
                && (c.class == "BUTTON" || c.class.starts_with("TBUTTON"))
            {
                let (parent, id, [_, _, w, h]) = (c.parent, c.id, c.rect);
                let dc = self.begin_dc(hwnd, true)?;
                if dc == 0 {
                    return Ok(0);
                }
                let mut d = [4, id, 0, 1, 0, hwnd, dc, 0, 0, w as u16, h as u16, 0, 0];
                let result = self.notify_owner(parent, 0x2b, id, &mut d, host);
                self.end_dc(hwnd);
                return result;
            }
            match msg {
                0x30 => {
                    c.font = wp;
                    if lp.1 != 0 {
                        self.paint_child(hwnd);
                    }
                    return Ok(0);
                }
                0x31 => return Ok(c.font),
                _ => {}
            }
        }
        if let Some(value) = self.list_message(hwnd, msg, wp, lp, host)? {
            return Ok(value);
        }
        self.reg[2] = 0;
        match msg {
            0xd if wp > 0 && self.text(hwnd).is_ok() => return self.copy_caption(hwnd, wp, lp),
            0xe => return Ok(self.text(hwnd).map_or(0, |s| s.len() as u16)),
            0xc if hwnd >= 0x400 => {
                let caption = self.optional_text(lp)?;
                if let Some(c) = self.user.children.get_mut((hwnd - 0x400) as usize) {
                    c.title = caption;
                    return Ok(1);
                }
            }
            _ => {}
        }
        if msg == 0x10 {
            self.user.quit = Some(0)
        }
        Ok(0)
    }
    fn copy_caption(&mut self, id: u16, n: u16, p: Ptr) -> Result<u16> {
        if n == 0 {
            return Ok(0);
        }
        let text = self.text(id)?.as_bytes();
        let len = text.len().min(n as usize - 1);
        let copy = text[..len].to_vec();
        let out = self.buffer(p, len + 1)?;
        out[..len].copy_from_slice(&copy);
        out[len] = 0;
        Ok(len as u16)
    }
    pub(super) fn invoke(
        &mut self,
        proc: Ptr,
        hwnd: u16,
        msg: u16,
        wp: u16,
        lp: Ptr,
        host: &mut impl Host,
    ) -> Result<u16> {
        if proc == (GATE, EDIT_PROC)
            && let Some(c) = self
                .user
                .children
                .get_mut(hwnd.wrapping_sub(0x400) as usize)
        {
            c.edit_range.get_or_insert((0, 0));
            return self.default_window(hwnd, msg, wp, lp, host);
        }
        // Classes can register the imported default procedure directly.
        if proc.0 == GATE
            && matches!(
                API.get(proc.1 as usize).map(|v| v.3),
                Some(Api::DefWindowProc)
            )
        {
            return self.default_window(hwnd, msg, wp, lp, host);
        }
        self.invoke_words(proc, &[hwnd, msg, wp, lp.0, lp.1], host)
    }
    pub(super) fn invoke_words(
        &mut self,
        proc: Ptr,
        args: &[u16],
        host: &mut impl Host,
    ) -> Result<u16> {
        if self.depth >= 8 {
            return Err(Error::Callback);
        }
        let saved = (
            self.image.cs,
            self.image.ip,
            self.image.ds,
            self.reg,
            self.flags,
            self.es,
        );
        for v in args.iter().copied().chain([0, 0]) {
            self.push(v)?;
        }
        (self.image.cs, self.image.ip) = proc;
        self.depth += 1;
        let result = self.execute(host)?;
        self.depth -= 1;
        if self.reg[4] != saved.3[4] {
            return Err(Error::Callback);
        }
        let dx = self.reg[2];
        (
            self.image.cs,
            self.image.ip,
            self.image.ds,
            self.reg,
            self.flags,
            self.es,
        ) = saved;
        self.reg[2] = dx;
        Ok(result)
    }
    // USER.420 is cdecl. Leave arguments on the guest stack for the caller.
    pub(super) fn wsprintf(&mut self) -> Result<u16> {
        let sp = (self.image.ss, self.reg[4]);
        let dest = (self.read_at(sp, 2)?, self.read_at(sp, 0)?);
        let fmt = (self.read_at(sp, 6)?, self.read_at(sp, 4)?);
        self.format_args(dest, fmt, sp, 8)
    }
    fn format_args(&mut self, dest: Ptr, format: Ptr, sp: Ptr, mut offset: usize) -> Result<u16> {
        use core::fmt::Write;
        let mut next = || {
            let x = self.read_at(sp, offset)?;
            offset += 2;
            Ok::<_, Error>(x)
        };
        let fmt = self.string(format)?;
        let mut buf = String::new();
        let mut chars = fmt.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '%' {
                buf.push(c)
            } else {
                let zero = chars.peek() == Some(&'0');
                let mut width = 0usize;
                while let Some(n) = chars.peek().and_then(|c| c.to_digit(10)) {
                    width = width * 10 + n as usize;
                    if width > 64 {
                        return Err(Error::Limit);
                    }
                    chars.next();
                }
                // A long string argument in the 16-bit ABI is a far byte pointer.
                if chars.peek() == Some(&'l') && matches!(chars.clone().nth(1), Some('s' | 'c')) {
                    chars.next();
                }
                match chars.next() {
                    Some('%') => buf.push('%'),
                    Some('l') => {
                        let v = next()? as u32 | ((next()? as u32) << 16);
                        match chars.next() {
                            Some('x') => write!(buf, "{v:0width$x}"),
                            Some('X') => write!(buf, "{v:0width$X}"),
                            Some('u') if !zero => write!(buf, "{v:width$}"),
                            Some('u') => write!(buf, "{v:0width$}"),
                            Some('d' | 'i') if !zero => write!(buf, "{:width$}", v as i32),
                            Some('d' | 'i') => write!(buf, "{:0width$}", v as i32),
                            _ => return Err(Error::Format),
                        }
                        .map_err(|_| Error::Format)?
                    }
                    Some('x') => write!(buf, "{:0width$x}", next()?).map_err(|_| Error::Format)?,
                    Some('X') => write!(buf, "{:0width$X}", next()?).map_err(|_| Error::Format)?,
                    Some('d' | 'i') if !zero => {
                        write!(buf, "{:width$}", next()? as i16).map_err(|_| Error::Format)?
                    }
                    Some('u') if !zero => {
                        write!(buf, "{:width$}", next()?).map_err(|_| Error::Format)?
                    }
                    Some('d' | 'i') => {
                        write!(buf, "{:0width$}", next()? as i16).map_err(|_| Error::Format)?
                    }
                    Some('u') => write!(buf, "{:0width$}", next()?).map_err(|_| Error::Format)?,
                    Some('c') => buf.push(next()? as u8 as char),
                    Some('s') => {
                        let p = next()?;
                        buf.push_str(self.string((next()?, p))?);
                    }
                    _ => return Err(Error::Format),
                }
            }
            if buf.len() >= 1024 {
                return Err(Error::Limit);
            }
        }
        let n = buf.len();
        let b = self.buffer(dest, n + 1)?;
        b[..n].copy_from_slice(buf.as_bytes());
        b[n] = 0;
        Ok(n as u16)
    }
    pub(super) fn create_callback(
        &mut self,
        hwnd: u16,
        wndproc: Ptr,
        words: [u16; 15],
        host: &mut impl Host,
    ) -> Result<u16> {
        let sp = self.reg[4];
        for v in words {
            self.push(v)?;
        }
        let create = self.reg[4];
        if let Some(proc) = self.user.call_hook {
            for word in [hwnd, 0x81, 0, self.image.ss, create] {
                self.push(word)?
            }
            self.invoke_words(proc, &[0, 0, self.image.ss, self.reg[4]], host)?;
            self.reg[4] = create;
        }
        let result = self.invoke(wndproc, hwnd, 1, 0, (self.image.ss, create), host)?;
        self.reg[4] = sp;
        Ok(result)
    }
    fn create(&mut self, extended: bool, host: &mut impl Host) -> Result<u16> {
        let _param = self.ptr()?;
        let _instance = self.pop()?;
        let _menu = self.pop()?;
        let parent = self.pop()?;
        let height = self.pop()?;
        let width = self.pop()?;
        let y = self.pop()?;
        let x = self.pop()?;
        let (hi, lo) = self.ptr()?;
        let title = self.ptr()?;
        let class_ptr = self.ptr()?;
        if extended {
            self.ptr()?;
        }
        let title_ptr = title;
        let words = [
            class_ptr.0,
            class_ptr.1,
            title_ptr.0,
            title_ptr.1,
            hi,
            lo,
            x,
            y,
            width,
            height,
            parent,
            _menu,
            _instance,
            _param.0,
            _param.1,
        ];
        let title = self.optional_text(title)?;

        let class = self.string(class_ptr)?;
        if class.eq_ignore_ascii_case("CharGridWClass")
            && let Some(d) = self.user.modeless_mut(parent)
        {
            d.0.character_grid = true;
        }
        let class = self.string(class_ptr)?;
        // Invisible tiny helper windows must not claim the desktop frame.
        if parent == 0
            && ((hi == 0 && lo == 0 && width <= 1 && height <= 1)
                || class.eq_ignore_ascii_case("TApplication"))
            && self.user.children.len() < 64
            && let Some((_, proc, _, _)) = self
                .user
                .classes
                .iter()
                .find(|c| c.0.eq_ignore_ascii_case(class))
        {
            return self.add_child(Child::new(
                title,
                *proc,
                _menu,
                parent,
                class,
                (hi, lo),
                [x, y, width, height],
            ));
        }
        if parent == FRAME && self.user.frame && class.eq_ignore_ascii_case("MDICLIENT") {
            self.user.mdi = true;
            self.user.mdi_visible = hi & 0x1000 != 0;
            return Ok(0x300);
        }
        if parent == 0
            && !self.user.frame
            && let Some((_, proc, menu, brush)) = self
                .user
                .classes
                .iter()
                .find(|e| e.0.eq_ignore_ascii_case(class))
        {
            let owned = String::from(class);
            self.user.background = *brush;
            let (proc, menu) = (*proc, *menu);
            self.user.proc = proc;
            self.user.class = owned;
            if menu != 0 {
                self.push(self.image.instance)?;
                self.push(0)?;
                self.push(menu)?;
                self.visual(Api::LoadMenu, host)?;
            }
        }
        let class = self.string(class_ptr)?;
        if parent == 0
            && (self.user.proc.0 != GATE
                || matches!(
                    API.get(self.user.proc.1 as usize).map(|v| v.3),
                    Some(Api::DefWindowProc)
                ))
            && !self.user.frame
            && class.eq_ignore_ascii_case(&self.user.class)
            && !class.is_empty()
        {
            self.user.frame = true;
            // Cardfile anchors its stack at the bottom of the initial client.
            // Convert the requested outer bounds to a client before WM_CREATE.
            if self.user.class.eq_ignore_ascii_case("Cardfile")
                && (200..=1024).contains(&width)
                && (200..=768).contains(&height)
            {
                self.user.size = Some((width - 8, height - 50));
            }
            self.user.title = title;
            self.user.visible = hi & 0x1000 != 0;
            let result = self.create_callback(FRAME, self.user.proc, words, host)?;
            if result == 0xffff {
                self.user.frame = false;
                return Ok(0);
            }
            Ok(FRAME)
        } else if parent == FRAME
            && self.user.frame
            && !self.user.replacing
            && class.eq_ignore_ascii_case("EDIT")
            && lo & 4 != 0
        {
            // Word wrap is changed by replacing the control around the same local buffer.
            if self.user.text.is_some() {
                self.user.replacing = true;
                self.user.alternate = !self.user.alternate;
            } else {
                self.user.text = Some(title);
            }
            self.user.wrap = hi & 0x20 == 0 && lo & 0x80 == 0;
            self.user.focus = if self.user.alternate {
                SECOND_EDIT
            } else {
                EDIT
            };
            Ok(self.user.focus)
        } else if (parent == FRAME
            || self
                .user
                .children
                .get(parent.wrapping_sub(0x400) as usize)
                .is_some())
            && [
                "EDIT",
                "COMBOBOX",
                "STATIC",
                "BUTTON",
                "LISTBOX",
                "SCROLLBAR",
            ]
            .iter()
            .any(|s| class.eq_ignore_ascii_case(s))
            && self.user.children.len() < 64
        {
            let handle = self.add_child(Child::new(
                title,
                (0, 0),
                _menu,
                parent,
                class,
                (hi, lo),
                [x, y, width, height],
            ))?;
            self.list_message(handle, 1, 0, (0, 0), host)?;
            Ok(handle)
        } else if (parent == FRAME || parent >= 0x400 || parent == 0 && self.user.frame)
            && let Some((_, proc, _, _)) = self
                .user
                .classes
                .iter()
                .find(|c| c.0.eq_ignore_ascii_case(class))
        {
            let proc = *proc;
            let id = self.add_child(Child::new(
                title,
                proc,
                _menu,
                parent,
                class,
                (hi, lo),
                [x, y, width, height],
            ))?;
            if self.create_callback(id, proc, words, host)? == 65535 {
                self.user.children[id as usize - 0x400].destroyed = true;
                return Ok(0);
            }
            Ok(id)
        } else {
            Err(Error::UnsupportedWindow)
        }
    }
    pub(super) fn text(&self, id: u16) -> Result<&str> {
        match id {
            0x100..=0x13f => self
                .user
                .frame_controls
                .as_ref()
                .and_then(|d| d.controls.get((id - 256) as usize))
                .map(|c| c.text.as_str())
                .ok_or(Error::UnsupportedWindow),
            0x500..=0xcff => {
                let d = &self
                    .user
                    .modeless
                    .get(((id - 0x500) / 128) as usize)
                    .ok_or(Error::UnsupportedWindow)?
                    .0;
                if id & 127 == 0 {
                    Ok(&d.title)
                } else {
                    d.controls
                        .get((id % 128 - 1) as usize)
                        .map(|c| c.text.as_str())
                        .ok_or(Error::UnsupportedWindow)
                }
            }
            0x300 if self.user.mdi => Ok(""),
            0x400..=0x4ff => self
                .user
                .children
                .get((id - 0x400) as usize)
                .filter(|c| !c.destroyed)
                .map(|c| c.title.as_str())
                .ok_or(Error::UnsupportedWindow),
            4..=67 if self.user.dialog.is_some() => self
                .user
                .dialog
                .as_ref()
                .and_then(|d| d.controls.get((id - 4) as usize))
                .map(|c| c.text.as_str())
                .ok_or(Error::UnsupportedWindow),
            3 if self.user.dialog.is_some() => Ok(&self.user.dialog.as_ref().unwrap().title),
            FRAME if self.user.frame => Ok(&self.user.title),
            id if self.user.is_edit(id) => {
                self.user.text.as_deref().ok_or(Error::UnsupportedWindow)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
    pub(super) fn user_call(&mut self, api: Api, host: &mut impl Host) -> Result<u16> {
        match api {
            Api::InterruptRegister => {
                self.ptr()?;
                self.pop()?;
                Ok(0)
            } // No native exception hooks
            Api::InterruptUnregister => {
                self.pop()?;
                Ok(0)
            }
            Api::Yield => Ok(0),
            Api::AllocCSToDSAlias => self.kernel_call(Api::AllocSelector),
            Api::GetExePtr => {
                let h = self.pop()?;
                Ok(if h == 0 || self.seg(h).is_ok() {
                    self.image.instance
                } else {
                    0
                })
            }
            Api::GetWindowTask => {
                self.pop()?;
                Ok(1)
            }
            Api::GetFreeSystemResources => {
                self.pop()?;
                Ok(85)
            }
            Api::GetCursor => Ok(0),
            Api::IsBadCodePtr => {
                let (s, o) = self.ptr()?;
                Ok(
                    (!(s == GATE && ((o as usize) < API.len() || o == EDIT_PROC))
                        && !self
                            .seg(s)
                            .is_ok_and(|seg| !seg.data && (o as usize) < seg.bytes.len()))
                        as u16,
                )
            }
            Api::IsBadHugeReadPtr | Api::IsBadReadPtr | Api::IsBadStringPtr => {
                let n = if matches!(api, Api::IsBadHugeReadPtr) {
                    self.dword_arg()? as usize
                } else {
                    self.pop()? as usize
                };
                let (s, o) = self.ptr()?;
                if n == 0 {
                    return Ok(0);
                }
                let Ok(seg) = self.seg(s) else { return Ok(1) };
                let Some(bytes) = seg.bytes.get(o as usize..) else {
                    return Ok(1);
                };
                Ok(
                    (bytes.len() < n && !(matches!(api, Api::IsBadStringPtr) && bytes.contains(&0)))
                        as u16,
                )
            }
            Api::IsBadHugeWritePtr | Api::IsBadWritePtr => {
                let n = if matches!(api, Api::IsBadHugeWritePtr) {
                    self.dword_arg()? as usize
                } else {
                    self.pop()? as usize
                };
                let p = self.ptr()?;
                Ok(self.buffer(p, n).is_err() as u16)
            }
            Api::Hmemcpy | Api::AnsiToOemBuff | Api::OemToAnsiBuff => {
                let raw = matches!(api, Api::Hmemcpy);
                let n = if raw {
                    self.dword_arg()? as usize
                } else {
                    self.pop()? as usize
                };
                let a = self.ptr()?;
                let b = self.ptr()?;
                let (src, dst) = if raw { (a, b) } else { (b, a) };
                if n != 0 {
                    let bytes = self.bytes_at(src, n)?.to_vec();
                    self.buffer(dst, n)?.copy_from_slice(&bytes);
                }
                Ok(1)
            }
            Api::PrestoChangoSelector => {
                let dst = self.pop()?;
                let src = self.pop()?;
                if src != dst || !self.heap.globals.iter().any(|b| b.addr == src) {
                    return Ok(0);
                }
                let seg = &mut self.image.segments[(src >> 3) as usize - 1];
                seg.data = !seg.data;
                Ok(dst)
            }
            Api::GlobalEntryHandle | Api::ModuleFindHandle => {
                let h = self.pop()?;
                let p = self.ptr()?;
                if p == (0, 0) {
                    return Ok(0);
                }
                if matches!(api, Api::GlobalEntryHandle) {
                    if self.read32(p, 0)? < 36 {
                        return Ok(0);
                    }
                    let Ok(seg) = self.seg(h) else { return Ok(0) };
                    let size = seg.bytes.len() as u32;
                    let owner = self.image.instance;
                    let b = self.buffer(p, 36)?;
                    b[4..].fill(0);
                    b[8..12].copy_from_slice(&size.to_le_bytes());
                    b[12..14].copy_from_slice(&h.to_le_bytes());
                    b[22..24].copy_from_slice(&owner.to_le_bytes());
                } else {
                    if h != self.image.instance || self.read32(p, 0)? < 276 {
                        return Ok(0);
                    }
                    let b = self.buffer(p, 276)?;
                    b[4..].fill(0);
                    b[13..15].copy_from_slice(&h.to_le_bytes());
                    let name = host.image_name().split('.').next().unwrap_or("").as_bytes();
                    let n = name.len().min(8);
                    b[4..4 + n].copy_from_slice(&name[..n]);
                    let path = alloc::format!("C:\\{}", host.image_name());
                    let n = path.len().min(255);
                    b[17..17 + n].copy_from_slice(&path.as_bytes()[..n]);
                }
                Ok(1)
            }
            Api::_Hread | Api::_Hwrite => {
                let n = self.dword_arg()? as usize;
                let p = self.ptr()?;
                let h = self.pop()?;
                if n > 65535 {
                    return self.ret32(u32::MAX);
                }
                let result = match (api, h) {
                    (Api::_Hread, 6) if self.user.resource.is_some() => {
                        Some(self.resource_read(p, n)? as usize)
                    }
                    (Api::_Hread, _) if self.drive.select(h) => {
                        if let Some(v) = self.drive.read(n, host) {
                            self.buffer(p, v.len())?.copy_from_slice(&v);
                            Some(v.len())
                        } else {
                            None
                        }
                    }
                    (Api::_Hwrite, _) if self.drive.select(h) => {
                        let v = self.bytes_at(p, n)?.to_vec();
                        self.drive.write(&v, host)
                    }
                    _ => None,
                };
                self.ret32(result.map_or(u32::MAX, |n| n as u32))
            }
            Api::SetProp | Api::GetProp | Api::RemoveProp => {
                let v = if matches!(api, Api::SetProp) {
                    self.pop()?
                } else {
                    0
                };
                let p = self.ptr()?;
                let h = self.pop()?;
                let key = if p.0 == 0 {
                    alloc::format!("#{}", p.1)
                } else {
                    let name = self.string(p)?;
                    if name.len() > 255 {
                        return Ok(0);
                    }
                    name.to_ascii_uppercase()
                };
                let k = (h, key);
                let props = &mut self.user.props;
                Ok(match api {
                    Api::SetProp => {
                        if props.len() >= 256 && !props.contains_key(&k) {
                            return Ok(0);
                        }
                        props.insert(k, v);
                        1
                    }
                    Api::RemoveProp => props.remove(&k).unwrap_or(0),
                    _ => props.get(&k).copied().unwrap_or(0),
                })
            }
            Api::ShowOwnedPopups => {
                self.ptr()?;
                Ok(0)
            }
            Api::LockWindowUpdate => {
                self.pop()?;
                Ok(0)
            }
            Api::GetDCEx => {
                self.ptr()?;
                self.pop()?;
                self.visual(Api::GetDC, host)
            }
            Api::AnsiLowerBuff => {
                let n = self.pop()?;
                let p = self.ptr()?;
                self.buffer(p, if n == 0 { 65536 } else { n as usize })?
                    .make_ascii_lowercase();
                Ok(n)
            }
            Api::GetTabbedTextExtent => {
                self.ptr()?;
                self.pop()?;
                self.visual(Api::GetTextExtent, host)
            }
            Api::MoveToEx
            | Api::GetCurrentPositionEx
            | Api::GetTextExtentPoint
            | Api::GetViewportOrgEx
            | Api::SetViewportExtEx
            | Api::SetViewportOrgEx
            | Api::SetWindowExtEx => {
                let out = self.ptr()?;
                let x = match api {
                    Api::MoveToEx => self.visual(Api::MoveTo, host)?,
                    Api::GetTextExtentPoint => self.visual(Api::GetTextExtent, host)?,
                    Api::GetCurrentPositionEx | Api::GetViewportOrgEx => {
                        self.pop()?;
                        let (x, y) = if matches!(api, Api::GetCurrentPositionEx) {
                            self.graphics.pos
                        } else {
                            self.graphics.origins[1]
                        };
                        self.reg[2] = y as u16;
                        x as u16
                    }
                    _ => self.user_call(
                        match api {
                            Api::SetViewportExtEx => Api::SetViewportExt,
                            Api::SetViewportOrgEx => Api::SetViewportOrg,
                            _ => Api::SetWindowExt,
                        },
                        host,
                    )?,
                };
                if out != (0, 0) {
                    self.store32(out, long((self.reg[2], x)))?;
                }
                Ok(1)
            }
            Api::CreateBrushIndirect | Api::CreatePenIndirect => {
                let p = self.ptr()?;
                let style = self.read_at(p, 0)?;
                let (kind, color) = if matches!(api, Api::CreatePenIndirect) {
                    self.push(style)?;
                    self.push(self.read_at(p, 2)?)?;
                    (Api::CreatePen, self.read32(p, 6)?)
                } else {
                    match style {
                        0 => (Api::CreateSolidBrush, self.read32(p, 2)?),
                        1 => return Ok(505),
                        2 => {
                            self.push(self.read_at(p, 6)?)?;
                            (Api::CreateHatchBrush, self.read32(p, 2)?)
                        }
                        _ => return Ok(0),
                    }
                };
                self.push((color >> 16) as u16)?;
                self.push(color as u16)?;
                self.visual(kind, host)
            }
            Api::DestroyCursor => {
                self.pop()?;
                Ok(0)
            }
            Api::UnhookWindowsHookEx => {
                self.ptr()?;
                Ok(0)
            }
            Api::CreateIcon => {
                let xor = self.ptr()?;
                let mask = self.ptr()?;
                let bits = self.pop()? & 255;
                let planes = self.pop()? & 255;
                let h = self.pop()?;
                let w = self.pop()?;
                self.pop()?;

                if (w, h, planes) != (32, 32, 1) || !matches!(bits, 1 | 4 | 32) {
                    return Ok(0);
                }
                let mut data = vec![0; 744];
                data[0] = 40;
                data[4] = 32;
                data[8] = 64;
                data[12] = 1;
                data[14] = 4;
                for i in 0..16 {
                    for j in 0..3 {
                        data[40 + 4 * i + j] = if i & (1 << j) != 0 {
                            if i < 8 { 128 } else { 255 }
                        } else if i == 8 {
                            128
                        } else {
                            0
                        }
                    }
                }
                let pixels = self.bytes_at(xor, 128 * bits as usize)?;
                let and = self.bytes_at(mask, 128)?;
                for y in 0..32 {
                    let dst = 104 + (31 - y) * 16;
                    for x in 0..32 {
                        let v = if bits == 32 {
                            let c = &pixels[4 * (y * 32 + x)..][..3];
                            ((c[0] > 64) as u8)
                                | (((c[1] > 64) as u8) << 1)
                                | (((c[2] > 64) as u8) << 2)
                                | (((c.iter().any(|v| *v > 192)) as u8) << 3)
                        } else if bits == 4 {
                            pixels[y * 16 + x / 2] >> (4 * (1 - x % 2)) & 15
                        } else {
                            (pixels[y * 4 + x / 8] >> (7 - x % 8) & 1) * 15
                        };
                        data[dst + x / 2] |= v << (4 * (1 - x % 2))
                    }
                    let a = 616 + (31 - y) * 4;
                    data[a..a + 4].copy_from_slice(&and[y * 4..y * 4 + 4]);
                }
                Ok(self.add_icon(data))
            }
            Api::GetDosEnvironment => {
                self.reg[2] = if self.heap.cmdline != 0 {
                    self.read_at((self.heap.cmdline, 44), 0)?
                } else {
                    0
                };
                Ok(0)
            }
            Api::GetInputState => self.message_call(api, host),
            Api::WaitMessage => self.message_call(api, host),
            Api::GetBrushOrgEx => {
                let out = self.ptr()?;
                if self.pop()? == 0 || out == (0, 0) {
                    return Ok(0);
                }
                self.store32(out, long(self.user.brush_origin))?;
                Ok(1)
            }
            Api::GetBrushOrg => {
                self.pop()?;
                self.reg[2] = self.user.brush_origin.0;
                Ok(self.user.brush_origin.1)
            }
            Api::GetBitmapDimension | Api::SetBitmapDimension | Api::UpdateColors => {
                self.raster(api)
            }
            Api::GetDIBits | Api::SetDIBits | Api::StretchDIBits => self.dib_transfer(api),
            Api::CreateMetaFile | Api::CloseMetaFile => {
                if matches!(api, Api::CreateMetaFile) {
                    self.ptr()?;
                    host.trace(self.last, b"GDI", b"UNAVAILABLE", 125);
                    // Optional delayed clipboard format, also requested during shutdown.
                    // Return a null DC so callers can use their text fallback.
                } else {
                    self.pop()?;
                }
                Ok(0)
            }
            Api::OleDelete
            | Api::OleSaveToStream
            | Api::OleLoadFromStream
            | Api::OleClone
            | Api::OleCopyToClipboard
            | Api::OleQueryType
            | Api::OleSetHostNames
            | Api::OleQueryBounds
            | Api::OleDraw
            | Api::OleQueryOpen
            | Api::OleActivate
            | Api::OleUpdate
            | Api::OleSetLinkUpdateOptions
            | Api::OleClose
            | Api::OleSetData
            | Api::OleObjectConvert
            | Api::OleQueryReleaseStatus
            | Api::OleQueryReleaseError
            | Api::OleQueryReleaseMethod
            | Api::OleCreateFromFile
            | Api::OleCreateLinkFromFile
            | Api::OleRelease
            | Api::OleReconnect
            | Api::OleCreate
            | Api::OleRename
            | Api::OleSetTargetDevice
            | Api::OleEnumFormats
            | Api::OleQuerySize => self.ole(api, host),
            Api::WaveInClose
            | Api::WaveInPrepareHeader
            | Api::WaveInUnprepareHeader
            | Api::WaveInAddBuffer
            | Api::WaveInStart
            | Api::WaveInReset
            | Api::WaveInGetPosition
            | Api::MmioOpen
            | Api::MmioClose
            | Api::MmioRead
            | Api::MmioWrite
            | Api::MmioGetInfo
            | Api::MmioDescend
            | Api::MmioAscend
            | Api::MmioCreateChunk
            | Api::OpenSound
            | Api::CloseSound
            | Api::SetVoiceNote
            | Api::SetVoiceAccent
            | Api::StartSound
            | Api::StopSound => self.media(api, host),
            Api::DdeConnect
            | Api::DdeDisconnect
            | Api::DdeClientTransaction
            | Api::DdeCreateDataHandle
            | Api::DdeGetData
            | Api::DdeQueryConvInfo
            | Api::DdeSetUserHandle
            | Api::DdeAccessData
            | Api::DdeUnaccessData
            | Api::DdeFreeDataHandle
            | Api::DdeKeepStringHandle
            | Api::NddeShareAdd
            | Api::NddeShareDel
            | Api::NddeShareGetInfo
            | Api::NddeShareSetInfo
            | Api::NddeIsValidShareName
            | Api::NddeIsValidPassword
            | Api::NddeIsValidTopic
            | Api::NddeGetWindow
            | Api::NddeIsSharingAllowed => self.dde_service(api, host),
            Api::RegCloseKey
            | Api::ExtractIcon
            | Api::ExtractAssociatedIcon
            | Api::RegCreateKey
            | Api::RegDeleteKey
            | Api::FindExecutable
            | Api::FindEnvironmentString
            | Api::InternalExtractIcon
            | Api::MenuHelp
            | Api::CreateMappedBitmap
            | Api::NotifyRegister
            | Api::NotifyUnregister
            | Api::GetKeyNameText
            | Api::ChooseColor => self.accessory(api, host),
            Api::OleCreateLinkFromClip
            | Api::OleCreateFromClip
            | Api::OleQueryLinkFromClip
            | Api::OleQueryCreateFromClip
            | Api::OleGetData
            | Api::OleGetLinkUpdateOptions => self.ole(api, host),
            Api::FatalExit | Api::FatalAppExit => self.interaction(api, host),
            Api::CreateCaret
            | Api::DestroyCaret
            | Api::SetCaretPos
            | Api::HideCaret
            | Api::ShowCaret
            | Api::GetCaretPos
            | Api::SetCaretBlinkTime => self.interaction(api, host),
            Api::SelectPalette | Api::RealizePalette | Api::DrawFocusRect | Api::DrawIcon => {
                self.raster(api)
            }
            Api::Ellipse
            | Api::Polyline
            | Api::ExtFloodFill
            | Api::FloodFill
            | Api::GetPaletteEntries
            | Api::GetNearestPaletteIndex => self.raster(api),
            Api::OpenClipboard
            | Api::CloseClipboard
            | Api::EmptyClipboard
            | Api::GetClipboardOwner
            | Api::IsClipboardFormatAvailable
            | Api::SetClipboardData
            | Api::GetClipboardData
            | Api::EnumClipboardFormats
            | Api::CountClipboardFormats => self.clipboard_call(api, host),
            Api::ScrollDC | Api::ScrollWindow => self.visual(api, host),
            Api::GetClassName
            | Api::EnumChildWindows
            | Api::InSendMessage
            | Api::GetCapture
            | Api::GetMessagePos
            | Api::UnionRect
            | Api::EqualRect => self.interaction(api, host),
            Api::GetTextFace => self.interaction(api, host),

            Api::SetTextJustification => {
                let breaks = self.pop()?;
                let extra = self.pop()?;
                let dc = self.pop()?;
                Ok((dc != 0 && (breaks == 0 || extra == 0)) as u16)
            }

            Api::ValidateRect => {
                let p = self.ptr()?;
                let id = self.pop()?;
                if p != (0, 0) {
                    self.read_at(p, 6)?;
                }
                self.validate(id);
                Ok((id != 0) as u16)
            }

            Api::GetUpdateRect => {
                self.pop()?;
                let p = self.ptr()?;
                let id = self.pop()?;
                let dirty = self.needs_paint(id);
                if p != (0, 0) {
                    let (w, h) = if dirty { self.child_size(id) } else { (0, 0) };
                    let out = self.buffer(p, 8)?;
                    out.fill(0);
                    out[4..6].copy_from_slice(&w.to_le_bytes());
                    out[6..].copy_from_slice(&h.to_le_bytes())
                }
                Ok(dirty as u16)
            }
            Api::SetCursorPos => {
                let y = self.pop()?;
                let x = self.pop()?;
                self.user.pointer = [x, y];
                Ok(1)
            }
            Api::LocalHandleDelta => {
                let n = self.pop()?;
                let old = self.heap.delta.unwrap_or(32);
                if n != 0 {
                    self.heap.delta = Some(n)
                }
                Ok(old)
            }
            Api::GetCursorPos => {
                let p = self.ptr()?;
                let [x, y] = self.user.pointer;
                let out = self.buffer(p, 4)?;
                out[..2].copy_from_slice(&x.to_le_bytes());
                out[2..].copy_from_slice(&y.to_le_bytes());
                Ok(1)
            }
            Api::ChooseFont => self.choose_font(host),
            Api::ChangeMenu => {
                let flags = self.pop()?;
                let id = self.pop()?;
                let (s, o) = self.ptr()?;
                let at = self.pop()?;
                let op = if flags & 0x1000 != 0 {
                    Api::RemoveMenu
                } else if flags & 0x200 != 0 {
                    Api::DeleteMenu
                } else if flags & 0x100 != 0 {
                    Api::AppendMenu
                } else if flags & 0x80 != 0 {
                    Api::ModifyMenu
                } else {
                    Api::InsertMenu
                };
                if matches!(op, Api::RemoveMenu | Api::DeleteMenu) {
                    self.push(at)?;
                    self.push(flags & 0x400)?
                } else {
                    if !matches!(op, Api::AppendMenu) {
                        self.push(at)?
                    }
                    for v in [flags & !0x1380, id, s, o] {
                        self.push(v)?
                    }
                }
                self.visual(op, host)
            }

            // No swapping. A residency hint leaves the handle unchanged.
            Api::GlobalLRUNewest | Api::GlobalLRUOldest => self.pop(),
            Api::LPtoDP | Api::DPtoLP => {
                let n = self.pop()? as usize;
                let p = self.ptr()?;
                let dc = self.pop()?;
                if dc == 0 || n > 16384 {
                    return Ok(0);
                }
                let g = &self.graphics;
                let (mut src, mut dst) = (g.origins[0], g.origins[1]);
                let (mut a, mut b) = (g.extents[0], g.extents[1]);
                if matches!(api, Api::DPtoLP) {
                    core::mem::swap(&mut src, &mut dst);
                    core::mem::swap(&mut a, &mut b)
                }
                let scaled = g.map_mode >= 7;
                for pt in self.buffer(p, 4 * n)?.chunks_exact_mut(4) {
                    for (pair, (from, to, w, v)) in pt
                        .chunks_exact_mut(2)
                        .zip([(src.0, dst.0, a.0, b.0), (src.1, dst.1, a.1, b.1)])
                    {
                        let delta = i16::from_le_bytes([pair[0], pair[1]]) as i64 - from as i64;
                        let val = to as i64
                            + if scaled && w != 0 {
                                delta * v as i64 / w as i64
                            } else {
                                delta
                            };
                        pair.copy_from_slice(&(val.clamp(-32768, 32767) as i16).to_le_bytes());
                    }
                }
                Ok(1)
            }
            Api::ShowScrollBar => {
                let show = self.pop()? != 0;
                let bar = self.pop()?;
                let id = self.pop()?;
                let Some(c) = self.user.children.get_mut(id.wrapping_sub(0x400) as usize) else {
                    return Ok(0);
                };
                if bar == 2 {
                    c.visible = show;
                    return Ok(1);
                }
                let mask = match bar {
                    0 => 1,
                    1 => 2,
                    3 => 3,
                    _ => return Ok(0),
                };
                if show {
                    c.scrollbars |= mask
                } else {
                    c.scrollbars &= !mask
                }
                Ok(1)
            }
            Api::GetTempDrive => {
                self.pop()?;
                self.reg[2] = 92;
                Ok(u16::from_le_bytes(*b"C:"))
            }
            Api::SetMapMode => {
                let m = self.pop()?;
                self.pop()?;
                if !(1..=8).contains(&m) {
                    return Ok(0);
                }
                self.graphics.extents = [(1, 1); 2];
                Ok(core::mem::replace(&mut self.graphics.map_mode, m).max(1))
            }
            Api::SetWindowExt | Api::SetViewportExt => {
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                self.pop()?;
                let i = matches!(api, Api::SetViewportExt) as usize;
                let (u, v) = self.graphics.extents[i];
                if self.graphics.map_mode >= 7 && x != 0 && y != 0 {
                    self.graphics.extents[i] = (x, y)
                }
                self.reg[2] = v as u16;
                Ok(u as u16)
            }
            Api::SetStretchBltMode | Api::SetPolyFillMode => {
                let mode = self.pop()?;
                self.pop()?;
                let i = matches!(api, Api::SetPolyFillMode) as usize;
                if mode == 0 || mode > 3 - i as u16 {
                    return Ok(0);
                }
                let old = core::mem::replace(&mut self.graphics.modes[i], mode);
                Ok(if old == 0 { [3, 1][i] } else { old })
            }
            Api::SetWindowOrg | Api::SetViewportOrg => {
                let y = self.pop()?;
                let x = self.pop()?;
                let dc = self.pop()?;
                let idx = dc.wrapping_sub(2) as usize;
                if idx < 16 {
                    let g = &mut self.graphics;
                    let org = if matches!(api, Api::SetWindowOrg) {
                        &mut g.memory_window[idx]
                    } else {
                        &mut g.memory_view[idx]
                    };
                    let (u, v) = core::mem::replace(org, (x as i16, y as i16));
                    g.memory_origin[idx] = (
                        g.memory_window[idx].0.wrapping_sub(g.memory_view[idx].0),
                        g.memory_window[idx].1.wrapping_sub(g.memory_view[idx].1),
                    );
                    self.reg[2] = v as u16;
                    return Ok(u as u16);
                }
                let (u, v) = core::mem::replace(
                    &mut self.graphics.origins[matches!(api, Api::SetViewportOrg) as usize],
                    (x as i16, y as i16),
                );
                self.reg[2] = v as u16;
                Ok(u as u16)
            }
            Api::MciSendCommand | Api::MciSendString | Api::MciGetErrorString => {
                self.audio_call(api, host)
            }
            Api::OleBlockServer | Api::OleUnblockServer => {
                let block = matches!(api, Api::OleBlockServer);
                let out = if block { None } else { Some(self.ptr()?) };
                if self.ptr()? != (0, 1)
                    || self.user.ole_server.is_none()
                    || self.user.ole_blocked == block
                {
                    return Ok(1);
                }
                if let Some(p) = out {
                    self.buffer(p, 2)?.fill(0)
                }
                self.user.ole_blocked = block;
                Ok(0)
            }
            Api::ClipCursor => {
                let p = self.ptr()?;
                self.user.cursor_clip = if p == (0, 0) {
                    None
                } else {
                    let mut rect = [0; 4];
                    for (i, v) in rect.iter_mut().enumerate() {
                        *v = self.read_at(p, i * 2)? as i16
                    }
                    if rect[0] >= rect[2] || rect[1] >= rect[3] {
                        return Ok(0);
                    }
                    Some(rect)
                };
                Ok(1)
            }
            Api::GetDoubleClickTime => Ok(500),
            Api::EnumObjects => {
                let lp = self.ptr()?;
                let proc = self.ptr()?;
                let kind = self.pop()?;
                let dc = self.pop()?;
                if dc == 0 || !matches!(kind, 1 | 2) || proc.0 == 0 {
                    return Ok(0);
                }
                let mut result = 0;
                for color in [
                    0u32, 0xffffff, 0xff, 0xff00, 0xff0000, 0xffff, 0xff00ff, 0xffff00,
                ] {
                    let sp = self.reg[4];
                    let mut obj = [0u8; 10];
                    let index = if kind == 1 {
                        obj[2] = 1;
                        6
                    } else {
                        2
                    };
                    obj[index..index + 4].copy_from_slice(&color.to_le_bytes());
                    for pair in obj.chunks_exact(2).rev() {
                        self.push(u16::from_le_bytes([pair[0], pair[1]]))?;
                    }
                    result =
                        self.invoke_words(proc, &[self.image.ss, self.reg[4], lp.0, lp.1], host)?;
                    self.reg[4] = sp;
                    if result == 0 {
                        break;
                    }
                }
                Ok(result)
            }
            Api::GlobalNotify => {
                self.user.global_notify = self.ptr()?;
                Ok(1)
            }
            Api::GlobalWire | Api::GlobalUnWire => {
                let h = self.pop()?;
                if h != 0 && self.image.libraries.iter().any(|l| l.data == h) {
                    self.reg[2] = if matches!(api, Api::GlobalWire) { h } else { 0 };
                    return Ok(0);
                }
                self.push(h)?;
                self.kernel_call(if matches!(api, Api::GlobalWire) {
                    Api::GlobalLock
                } else {
                    Api::GlobalUnlock
                })
            }
            Api::GetTempFileName => {
                let dst = self.ptr()?;
                let unique = self.pop()?;
                let prefix = self.ptr()?;
                let drive = self.pop()?;
                if drive & 0x80 != 0 && !matches!(drive & 0x7f, 0 | 67 | 99) {
                    return Ok(0);
                }
                let prefix: String = self.optional_text(prefix)?.chars().take(3).collect();
                if !prefix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                {
                    return Ok(0);
                }
                if unique == 0 && self.drive.files.len() >= 16 {
                    return Ok(0);
                }
                for n in 1..=17 {
                    let id = if unique == 0 { n } else { unique };
                    let path = alloc::format!(r"C:\TEMP\{prefix}{id:04X}.TMP");
                    let Some(key) = self.drive.path(&path) else {
                        return Ok(0);
                    };
                    if unique == 0
                        && (self.drive.files.contains_key(&key) || self.drive.directory(&key))
                    {
                        continue;
                    }
                    let out = self.buffer(dst, path.len() + 1)?;
                    out[..path.len()].copy_from_slice(path.as_bytes());
                    out[path.len()] = 0;
                    if unique == 0 {
                        self.drive.files.insert(key, Vec::new());
                    }
                    return Ok(id);
                }
                Ok(0)
            }
            Api::WaveInOpen => {
                self.ptr()?;
                self.ptr()?;
                self.ptr()?;
                self.ptr()?;
                let device = self.pop()?;
                self.ptr()?;
                self.reg[2] = 0;
                Ok(if device == 0xffff { 6 } else { 2 }) // MMSYSERR_NODRIVER or BADDEVICEID
            }
            Api::OleRegisterClientDoc => {
                let dst = self.ptr()?;
                let reserved = self.ptr()?;
                let name = self.ptr()?;
                let class = self.ptr()?;
                self.reg[2] = 0;
                if reserved != (0, 0)
                    || dst == (0, 0)
                    || class == (0, 0)
                    || self.user.ole_clients.len() >= 64
                {
                    return Ok(1);
                }
                let name = self.optional_text(name)?;
                let id = 0x100 + self.user.ole_clients.len() as u32;
                self.buffer(dst, 4)?.copy_from_slice(&id.to_le_bytes());
                self.user.ole_clients.push(Some(name));
                Ok(0)
            }
            Api::OleRevokeClientDoc
            | Api::OleRenameClientDoc
            | Api::OleRevertClientDoc
            | Api::OleSavedClientDoc
            | Api::OleEnumObjects => {
                let p = if matches!(api, Api::OleRenameClientDoc | Api::OleEnumObjects) {
                    self.ptr()?
                } else {
                    (0, 0)
                };
                let (hi, h) = self.ptr()?;
                self.reg[2] = 0;
                let i = h.wrapping_sub(0x100) as usize;
                if hi != 0 || !matches!(self.user.ole_clients.get(i), Some(Some(_))) {
                    return Ok(1);
                }
                match api {
                    Api::OleRevokeClientDoc => {
                        self.release_document(h);
                        self.user.ole_clients[i] = None
                    }
                    Api::OleRenameClientDoc => {
                        self.user.ole_clients[i] = Some(self.optional_text(p)?)
                    }
                    Api::OleEnumObjects => self.next_object(h, p)?,
                    _ => {}
                }
                Ok(0)
            }
            Api::OleRegisterServerDoc => {
                let dst = self.ptr()?;
                let doc = self.ptr()?;
                let p = self.ptr()?;
                let server = self.ptr()?;
                if server != (0, 1)
                    || self.user.ole_server.is_none()
                    || doc == (0, 0)
                    || dst == (0, 0)
                    || self.user.ole_docs.len() >= 64
                {
                    return Ok(1);
                }
                let name = self.optional_text(p)?;
                let id = 2 + self.user.ole_docs.len() as u32;
                self.buffer(dst, 4)?.copy_from_slice(&id.to_le_bytes());
                self.user.ole_docs.push(Some((name, doc)));
                Ok(0)
            }
            Api::OleRevokeServerDoc
            | Api::OleRenameServerDoc
            | Api::OleRevertServerDoc
            | Api::OleSavedServerDoc => {
                let name = if matches!(api, Api::OleRenameServerDoc) {
                    let p = self.ptr()?;
                    Some(self.optional_text(p)?)
                } else {
                    None
                };
                let (hi, h) = self.ptr()?;
                let Some(slot) = self.user.ole_docs.get_mut(h.wrapping_sub(2) as usize) else {
                    return Ok(1);
                };
                let Some(doc) = slot else { return Ok(1) };
                if hi != 0 {
                    return Ok(1);
                }
                if let Some(name) = name {
                    doc.0 = name
                }
                if matches!(api, Api::OleRevokeServerDoc) {
                    *slot = None
                }
                Ok(0)
            }
            Api::DdeGetLastError => {
                if self.ptr()? != (0, 1) || self.user.dde.is_none() {
                    return Ok(0x4006);
                }
                Ok(core::mem::take(&mut self.user.dde_error))
            }
            // Local server lifetime only. No external callbacks or object activation.
            Api::OleRegisterServer => {
                let usage = self.pop()?;
                self.pop()?;
                let dst = self.ptr()?;
                let server = self.ptr()?;
                let class = self.ptr()?;
                if usage > 1
                    || server == (0, 0)
                    || dst == (0, 0)
                    || class == (0, 0)
                    || self.user.ole_server.is_some()
                {
                    return Ok(1);
                }
                let name = self.optional_text(class)?;
                if name.is_empty() || name.len() > 255 {
                    return Ok(1);
                }
                self.buffer(dst, 4)?.copy_from_slice(&1u32.to_le_bytes());
                self.user.ole_server = Some((name, server));
                Ok(0)
            }
            Api::OleRevokeServer => {
                if self.ptr()? != (0, 1) {
                    return Ok(1);
                }
                let Some((_, server)) = self.user.ole_server.take() else {
                    return Ok(1);
                };
                self.user.ole_blocked = false;
                self.user.ole_docs.clear();
                // Release is slot five in OLESERVERVTBL. The guest may destroy
                // its frame here, so revoke handles before re-entering it.
                let table = (self.read_at(server, 2)?, self.read_at(server, 0)?);
                if table != (0, 0) {
                    let release = (self.read_at(table, 22)?, self.read_at(table, 20)?);
                    if release != (0, 0) {
                        self.invoke_words(release, &[server.0, server.1], host)?;
                    }
                }
                Ok(0)
            }
            Api::FileCDR => {
                let proc = self.ptr()?;
                let old = core::mem::replace(&mut self.user.change_callback, proc);
                self.reg[2] = old.0;
                Ok(old.1)
            }
            Api::GetEffectiveClientRect => {
                self.ptr()?;
                let p = self.ptr()?;
                self.pop()?;
                let (w, h) = self.client_size();
                let r = self.buffer(p, 8)?;
                r.fill(0);
                r[4..6].copy_from_slice(&w.to_le_bytes());
                r[6..8].copy_from_slice(&h.to_le_bytes());
                Ok(1)
            }
            Api::OpenDriver => {
                self.ptr()?;
                self.ptr()?;
                self.ptr()?;
                Ok(0)
            }
            Api::CloseDriver => {
                self.ptr()?;
                self.ptr()?;
                self.pop()?;
                self.reg[2] = 0;
                Ok(0)
            }
            Api::GetMessageExtraInfo => {
                self.reg[2] = 0;
                Ok(0)
            }
            Api::AuxGetNumDevs
            | Api::MidiOutGetNumDevs
            | Api::MidiInGetNumDevs
            | Api::WaveInGetNumDevs => {
                self.reg[2] = 0;
                Ok(0)
            }
            Api::WaveOutGetDevCaps
            | Api::WaveOutClose
            | Api::WaveOutPrepareHeader
            | Api::WaveOutUnprepareHeader
            | Api::WaveOutWrite
            | Api::WaveOutReset
            | Api::WaveOutGetPosition
            | Api::TimeGetTime
            | Api::SndPlaySound
            | Api::WaveOutOpen
            | Api::WaveOutGetNumDevs => self.audio_call(api, host),
            Api::GetCaretBlinkTime => Ok(self.messages.blink()),
            Api::DrawMenuBar => Ok((self.pop()? == 1) as u16),
            Api::IsChild => {
                let child = self.pop()?;
                let parent = self.pop()?;
                Ok((parent == 1 && child != 1 && self.text(child).is_ok()) as u16)
            }
            Api::GetClassInfo => {
                let out = self.ptr()?;
                let name = self.ptr()?;
                self.pop()?;
                if name.0 == 0 {
                    return Ok(0);
                }
                let class = self.string(name)?;
                let Some(i) = self
                    .user
                    .classes
                    .iter()
                    .position(|v| v.0.eq_ignore_ascii_case(class))
                else {
                    if [
                        "LISTBOX",
                        "COMBOBOX",
                        "BUTTON",
                        "STATIC",
                        "EDIT",
                        "SCROLLBAR",
                    ]
                    .iter()
                    .any(|v| class.eq_ignore_ascii_case(v))
                    {
                        let slot = API
                            .iter()
                            .position(|v| matches!(v.3, Api::DefWindowProc))
                            .ok_or(Error::Selector)? as u16;
                        let slot = if class.eq_ignore_ascii_case("EDIT") {
                            EDIT_PROC
                        } else {
                            slot
                        };
                        let data = self.buffer(out, 26)?;
                        data.fill(0);
                        data[0] = 8;
                        data[2..4].copy_from_slice(&slot.to_le_bytes());
                        data[4..6].copy_from_slice(&GATE.to_le_bytes());
                        data[22..24].copy_from_slice(&name.1.to_le_bytes());
                        data[24..26].copy_from_slice(&name.0.to_le_bytes());
                        return Ok(1);
                    }
                    return Ok(0);
                };
                let data = self.user.class_info[i];
                self.buffer(out, 26)?.copy_from_slice(&data);
                Ok(1)
            }
            Api::WSecGetAllItems => {
                self.ptr()?;
                Ok(0xa48)
            }
            Api::EnumTaskWindows | Api::EnumWindows => {
                let param = self.ptr()?;
                let proc = self.ptr()?;
                if matches!(api, Api::EnumTaskWindows) && self.pop()? != 1 {
                    return Ok(1);
                }
                // Hidden and owned top-level windows participate too. Callbacks
                // may destroy a later window or stop enumeration.
                let count = self.user.children.len();
                if self.user.frame
                    && self.invoke_words(proc, &[FRAME, param.0, param.1], host)? == 0
                {
                    return Ok(0);
                }
                for i in 0..count {
                    if self
                        .user
                        .children
                        .get(i)
                        .is_some_and(|c| !c.destroyed && c.high_style & 0x4000 == 0)
                        && self.invoke_words(proc, &[0x400 + i as u16, param.0, param.1], host)?
                            == 0
                    {
                        return Ok(0);
                    }
                }
                Ok(1)
            }
            Api::UnhookWindowsHook => {
                let proc = self.ptr()?;
                let kind = self.pop()?;
                if kind == 65535 && self.user.filter == Some(proc) {
                    self.user.filter = None;
                    Ok(1)
                } else if kind == 4 && self.user.call_hook == Some(proc) {
                    self.user.call_hook = None;
                    Ok(1)
                } else {
                    Ok(0)
                }
            }
            Api::DefHookProc => {
                self.ptr()?;
                self.ptr()?;
                self.pop()?;
                self.pop()?;
                self.reg[2] = 0;
                Ok(0)
            }
            Api::CallWindowProc => {
                let lp = self.ptr()?;
                let wp = self.pop()?;
                let msg = self.pop()?;
                let h = self.pop()?;
                let proc = self.ptr()?;
                self.invoke(proc, h, msg, wp, lp, host)
            }

            Api::CreateToolbar | Api::CreateStatusWindow => {
                let mut buttons = None;
                let (title, id, style, parent) = if matches!(api, Api::CreateToolbar) {
                    let count = self.pop()? as usize;
                    let ptr = self.ptr()?;
                    let resource = self.pop()?;
                    let _instance = self.pop()?;
                    let images = self.pop()? as usize;
                    buttons = Some((count, ptr, resource, images));
                    let id = self.pop()?;
                    let style = self.ptr()?;
                    let parent = self.pop()?;
                    (String::new(), id, style, parent)
                } else {
                    let id = self.pop()?;
                    let parent = self.pop()?;
                    let title = self.ptr()?;
                    let style = self.ptr()?;
                    (self.optional_text(title)?, id, style, parent)
                };
                if parent != 1 || self.user.children.len() >= 256 {
                    return Ok(0);
                }
                let (w, h) = self.client_size();
                let toolbar = matches!(api, Api::CreateToolbar);
                let mut child = Child::new(
                    title,
                    (0, 0),
                    id,
                    parent,
                    if toolbar { "toolbar" } else { "status" },
                    style,
                    [0, if toolbar { 0 } else { h.saturating_sub(20) }, w, 20],
                );
                if let Some((count, (seg, off), resource, images)) = buttons
                    && count > 0
                {
                    if count > 128 {
                        return Ok(0);
                    }
                    let start = off as usize;
                    let Some(rows) = self.seg(seg)?.bytes.get(start..start + count * 12) else {
                        return Ok(0);
                    };
                    let strip = self
                        .image
                        .strings
                        .iter()
                        .find(|(k, i, _)| *k == 0x8002 && *i == resource)
                        .and_then(|(_, _, data)| visual::resource_bitmap(data));
                    let mut x = 2i16;
                    for row in rows.chunks_exact(12) {
                        let index = u16::from_le_bytes([row[0], row[1]]) as usize;
                        if row[5] & 1 != 0 {
                            x += 8;
                            continue;
                        }
                        let command = u16::from_le_bytes([row[2], row[3]]);
                        if row[4] & 8 != 0 {
                            continue;
                        }
                        if row[4] & 4 != 0 {
                            child.tools.push((x, x + 22, command))
                        }
                        child
                            .ops
                            .push(Draw::Rect(x, 1, x + 22, 19, 0x808080, 0xc0c0c0));
                        if let Some((w, data)) = &strip
                            && index < images
                            && w / images > 0
                        {
                            let size = w / images;
                            let from = index * size;
                            let width = size.min(20);
                            let pixels = data
                                .chunks_exact(*w)
                                .take(16)
                                .flat_map(|r| r[from..from + width].iter().copied())
                                .collect();
                            child.ops.push(Draw::Bitmap(
                                x + (22 - width as i16) / 2,
                                2,
                                width as u16,
                                pixels,
                            ));
                        }
                        x += 22;
                    }
                }
                self.add_child(child)
            }
            Api::GetTopWindow => {
                let h = self.pop()?;
                Ok(match h {
                    0 if self.user.frame => 1,
                    1 if !self.user.children.is_empty() => 0x400,
                    1 if self.user.mdi => 0x300,
                    _ => 0,
                })
            }
            Api::GetNextWindow => {
                let dir = self.pop()?;
                let hwnd = self.pop()?;
                Ok(self.sibling(hwnd, dir))
            }
            Api::MapVirtualKey => {
                let kind = self.pop()?;
                let code = self.pop()?;
                let keys = b"  1234567890-=  QWERTYUIOP[]  ASDFGHJKL;'`  ZXCVBNM,./   ";
                Ok(match kind {
                    0 if code == 32 => 57,
                    0 if code < 128 => {
                        keys.iter().position(|v| *v == code as u8).unwrap_or(0) as u16
                    }
                    1 if code == 57 => 32,
                    1 => keys
                        .get(code as usize)
                        .copied()
                        .filter(|v| *v != 32)
                        .unwrap_or(0) as u16,
                    2 if code < 128 => code,
                    _ => 0,
                })
            }
            Api::VkKeyScan => {
                let ch = self.pop()? as u8;
                Ok(match ch {
                    b'a'..=b'z' => ch.to_ascii_uppercase() as u16,
                    b'A'..=b'Z' => 0x100 | ch as u16,
                    b'0'..=b'9' | 32 | 9 | 13 => ch as u16,
                    _ => 65535,
                })
            }
            Api::EnumFonts | Api::EnumFontFamilies => {
                let param = self.ptr()?;
                let proc = self.ptr()?;
                let filter = self.ptr()?;
                self.pop()?;
                let filter = self.optional_text(filter)?;
                let mut result = 1;
                for (face, pitch) in [("System", 0x22), ("Courier", 0x31), ("MS Sans Serif", 0x22)]
                {
                    if !filter.is_empty() && !face.eq_ignore_ascii_case(&filter) {
                        continue;
                    }
                    let sp = self.reg[4];
                    let off = sp.checked_sub(192).ok_or(Error::Stack)?;
                    let ss = self.image.ss;
                    let buf = self.buffer((ss, off), 192)?;
                    buf.fill(0);
                    buf[0] = 16;
                    buf[2] = 8;
                    buf[8..10].copy_from_slice(&400u16.to_le_bytes());
                    buf[17] = pitch;
                    buf[18..18 + face.len()].copy_from_slice(face.as_bytes());
                    let tm = &mut buf[128..];
                    tm[0] = 16;
                    tm[2] = 13;
                    tm[4] = 3;
                    tm[10] = 8;
                    tm[12] = 8;
                    tm[19..24].copy_from_slice(&[32, 255, 63, 32, pitch ^ 1]);
                    self.reg[4] = off;
                    result = self.invoke_words(
                        proc,
                        &[ss, off, ss, off + 128, 1, param.0, param.1],
                        host,
                    )?;
                    self.reg[4] = sp;
                    if result == 0 {
                        break;
                    }
                }
                Ok(result)
            }
            Api::GetScrollPos => {
                let bar = self.pop()? as usize;
                self.pop()?;
                Ok(self.user.scroll.get(bar).map_or(0, |s| s.2 as u16))
            }
            Api::MapDialogRect => {
                let p = self.ptr()?;
                self.pop()?;
                for v in self.buffer(p, 8)?.chunks_exact_mut(2) {
                    let a = i16::from_le_bytes([v[0], v[1]]);
                    v.copy_from_slice(&a.saturating_mul(2).to_le_bytes());
                }
                Ok(1)
            }
            Api::CheckRadioButton => {
                let on = self.pop()?;
                let last = self.pop()?;
                let first = self.pop()?;
                let hwnd = self.pop()?;
                let d = match hwnd {
                    1 => self.user.frame_controls.as_mut(),
                    3 => self.user.dialog.as_mut(),
                    _ => self.user.modeless_mut(hwnd).map(|d| &mut d.0),
                };
                let Some(d) = d else { return Ok(0) };
                for c in &mut d.controls {
                    if (first..=last).contains(&c.id) {
                        c.checked = c.id == on;
                    }
                }
                Ok(1)
            }

            Api::GlobalCompact => {
                self.ptr()?;
                self.reg[2] = 0;
                Ok(if self.heap.globals.len() < 64 {
                    65535
                } else {
                    0
                })
            }
            Api::SetBrushOrg => {
                let y = self.pop()?;
                let x = self.pop()?;
                self.pop()?;
                let old = core::mem::replace(&mut self.user.brush_origin, (y, x));
                self.reg[2] = old.0;
                Ok(old.1)
            }
            Api::UnrealizeObject => Ok((self.pop()? != 0) as u16),
            // DDE names are confined to the interpreted task. There are no remote subscribers.
            Api::DdeUninitialize => {
                if self.ptr()? != (0, 1) || self.user.dde.take().is_none() {
                    return Ok(0);
                }
                self.clear_exchange()?;
                self.user.dde_strings.clear();
                self.user.services.clear();
                Ok(1)
            }
            Api::DdeCreateStringHandle => {
                self.pop()?;
                let p = self.ptr()?;
                let id = self.ptr()?;
                self.reg[2] = 0;
                if id != (0, 1) || self.user.dde.is_none() {
                    return Ok(0);
                }
                let name = self.optional_text(p)?;
                let names = &mut self.user.dde_strings;
                if let Some((i, (_, refs))) = names
                    .iter_mut()
                    .enumerate()
                    .find(|(_, e)| e.0.eq_ignore_ascii_case(&name))
                {
                    *refs = refs.saturating_add(1);
                    return Ok(i as u16 + 1);
                }
                if names.len() >= 256 || name.is_empty() || name.len() > 255 {
                    self.user.dde_error = if names.len() >= 256 { 0x4008 } else { 0x4006 };
                    return Ok(0);
                }
                names.push((name, 1));
                Ok(names.len() as u16)
            }
            Api::DdeFreeStringHandle => {
                let h = self.ptr()?;
                let id = self.ptr()?;
                if id != (0, 1) || self.user.dde.is_none() {
                    return Ok(0);
                }
                if h.0 != 0 {
                    self.user.dde_error = 0x4006;
                    return Ok(0);
                }
                if let Some((_, n)) = self.user.dde_strings.get_mut(h.1.wrapping_sub(1) as usize)
                    && *n > 0
                {
                    *n -= 1;
                    Ok(1)
                } else {
                    self.user.dde_error = 0x4006;
                    Ok(0)
                }
            }
            Api::DdeCmpStringHandles => {
                let b = self.ptr()?;
                let a = self.ptr()?;
                Ok(a.cmp(&b) as i16 as u16)
            }
            Api::DdePostAdvise => {
                self.ptr()?;
                self.ptr()?;
                let id = self.ptr()?;
                Ok((self.user.dde.is_some() && id == (0, 1)) as u16)
            }
            Api::DdeNameService => {
                let flags = self.pop()?;
                self.ptr()?;
                let h = self.ptr()?;
                let id = self.ptr()?;
                self.reg[2] = 0;
                if self.user.dde.is_none() || id != (0, 1) || h.0 != 0 {
                    return Ok(0);
                }
                if flags & 2 != 0 {
                    self.user.services.retain(|s| h.1 != 0 && *s != h.1)
                }
                if flags & 1 != 0 {
                    if !self
                        .user
                        .dde_strings
                        .get(h.1.wrapping_sub(1) as usize)
                        .is_some_and(|n| n.1 > 0)
                    {
                        return Ok(0);
                    }
                    if !self.user.services.contains(&h.1) {
                        self.user.services.push(h.1)
                    }
                }
                Ok(1)
            }
            Api::FPmath => match self.reg[3] {
                0 | 1 | 2 | 9 => {
                    self.flags &= !1;
                    self.user.fpu_control = 0x37f;
                    Ok(0)
                }
                3 => Ok(self.reg[0]),
                4 => {
                    self.user.fpu_control = self.reg[0];
                    Ok(self.reg[0])
                }
                5 => Ok(self.user.fpu_control),
                11 => {
                    self.reg[2] = 0;
                    Ok(1)
                }
                _ => Err(Error::UnsupportedSegment),
            },
            Api::AdjustWindowRect => {
                let menu = self.pop()? != 0;
                let (style, _) = self.ptr()?;
                let p = self.ptr()?;
                let border = if style & 4 != 0 {
                    4
                } else if style & 0xc0 != 0 {
                    1
                } else {
                    0
                };
                let top =
                    border + if style & 0xc0 == 0xc0 { 20 } else { 0 } + if menu { 20 } else { 0 };
                for (b, d) in self
                    .buffer(p, 8)?
                    .chunks_exact_mut(2)
                    .zip([-border, -top, border, border])
                {
                    let v = i16::from_le_bytes([b[0], b[1]]).wrapping_add(d);
                    b.copy_from_slice(&v.to_le_bytes())
                }
                Ok(1)
            }
            Api::IntersectRect => {
                let b = self.ptr()?;
                let a = self.ptr()?;
                let dst = self.ptr()?;
                let mut r = [0i16; 4];
                for (i, value) in r.iter_mut().enumerate() {
                    let x = self.read_at(a, i * 2)? as i16;
                    let y = self.read_at(b, i * 2)? as i16;
                    *value = if i < 2 { x.max(y) } else { x.min(y) };
                }
                let valid = r[2] > r[0] && r[3] > r[1];
                if !valid {
                    r.fill(0)
                }
                for (out, v) in self.buffer(dst, 8)?.chunks_exact_mut(2).zip(r) {
                    out.copy_from_slice(&v.to_le_bytes())
                }
                Ok(valid as u16)
            }
            Api::Catch => {
                let p = self.ptr()?;
                let context = [
                    self.reg[4],
                    self.reg[5],
                    self.reg[6],
                    self.reg[7],
                    self.image.ds,
                    self.image.ss,
                    self.image.ip,
                    self.image.cs,
                    self.reg[3],
                ];
                for (out, v) in self.buffer(p, 18)?.chunks_exact_mut(2).zip(context) {
                    out.copy_from_slice(&v.to_le_bytes())
                }
                Ok(0)
            }
            Api::AccessResource => {
                let i = self.pop()?.wrapping_sub(1) as usize;
                self.pop()?;
                if self.image.strings.get(i).is_none() || self.user.resource.is_some() {
                    return Ok(65535);
                }
                self.user.resource = Some((i, 0));
                Ok(6)
            }

            Api::WNetGetCaps => {
                self.pop()?;
                Ok(0)
            }
            Api::WNetGetConnection => {
                self.ptr()?;
                self.ptr()?;
                self.ptr()?;
                // WN_NOT_CONNECTED: all session drives are local.
                Ok(0x30)
            }
            Api::FreeResource => self.kernel_call(Api::GlobalFree),
            Api::RegSetValue | Api::RegOpenKey | Api::RegQueryValue | Api::RegEnumKey => {
                self.accessory(api, host)
            }
            Api::SetHandleCount => Ok(self.pop()?.clamp(20, 255)),
            Api::RegisterClipboardFormat => {
                let ptr = self.ptr()?;
                let name = String::from(self.string(ptr)?);
                if name.is_empty() || name.len() > 255 {
                    return Ok(0);
                }
                let formats = &mut self.user.formats;
                if let Some(i) = formats.iter().position(|s| s.eq_ignore_ascii_case(&name)) {
                    return Ok(0xc000 + i as u16);
                }
                if formats.len() >= 256 {
                    return Ok(0);
                }
                formats.push(name);
                Ok(0xbfff + formats.len() as u16)
            }
            Api::DdeInitialize => {
                let reserved = self.ptr()?;
                self.ptr()?;
                let callback = self.ptr()?;
                let instance = self.ptr()?;
                if instance == (0, 0) || callback == (0, 0) || reserved != (0, 0) {
                    return Ok(0x4006);
                }
                if self.read_at(instance, 0)? != 0
                    || self.read_at(instance, 2)? != 0
                    || self.user.dde.is_some()
                {
                    return Ok(0x4006);
                }
                self.buffer(instance, 4)?
                    .copy_from_slice(&1u32.to_le_bytes());
                self.user.dde_error = 0;
                self.user.dde = Some(callback);
                Ok(0)
            }
            Api::CreateDC | Api::CreateIC => {
                self.ptr()?;
                self.ptr()?;
                self.ptr()?;
                let driver = self.ptr()?;
                if !self.optional_text(driver)?.eq_ignore_ascii_case("DISPLAY") {
                    return Ok(0);
                }
                let Some(i) = self.graphics.memory.iter().position(Option::is_none) else {
                    return Ok(0);
                };
                self.graphics.memory_origin[i] = (0, 0);
                self.graphics.memory_window[i] = (0, 0);
                self.graphics.memory_view[i] = (0, 0);
                self.graphics.memory[i] = Some(0);
                Ok(2 + i as u16)
            }

            Api::ShellExecute => {
                self.pop()?;
                self.ptr()?;
                let args = self.ptr()?;
                let file = self.ptr()?;
                let op = self.ptr()?;
                self.pop()?;
                let action = self.optional_text(op)?;
                if !action.is_empty() && !action.eq_ignore_ascii_case("open") {
                    return Ok(31);
                }
                Ok(host.launch(self.string(file)?, &self.optional_text(args)?))
            }
            Api::DoEnvironmentSubst => {
                let cap = self.pop()?;
                let p = self.ptr()?;
                let n = self.string(p)?.len() + 1;
                self.reg[2] = (n <= cap as usize) as u16;
                Ok(n as u16)
            }
            Api::SetSysModalWindow => {
                let id = self.pop()?;
                Ok(core::mem::replace(&mut self.user.modal_id, id))
            }
            Api::GetWindowPlacement | Api::SetWindowPlacement => {
                let p = self.ptr()?;
                let id = self.pop()?;
                if id != FRAME || self.read_at(p, 0)? < 22 {
                    return Ok(0);
                }
                if matches!(api, Api::GetWindowPlacement) {
                    let (w, h) = self.client_size();
                    let visible = self.user.visible;
                    let b = self.buffer(p, 22)?;
                    b.fill(0);
                    b[0] = 22;
                    b[4] = if visible { 1 } else { 0 };
                    b[18..20].copy_from_slice(&w.to_le_bytes());
                    b[20..].copy_from_slice(&h.to_le_bytes());
                } else {
                    let w = self.read_at(p, 18)?.wrapping_sub(self.read_at(p, 14)?);
                    let h = self.read_at(p, 20)?.wrapping_sub(self.read_at(p, 16)?);
                    if w > 0 && h > 0 {
                        self.user.size = Some((w, h));
                    }
                }
                Ok(1)
            }
            Api::RegisterShellHook => {
                self.pop()?;
                self.pop()?;
                Ok(0)
            }
            Api::AnsiToOem | Api::OemToAnsi => {
                let dst = self.ptr()?;
                let src = self.ptr()?;
                let s = String::from(self.string(src)?);
                if !s.is_ascii() {
                    return Ok(0);
                }
                let b = self.buffer(dst, s.len() + 1)?;
                b[..s.len()].copy_from_slice(s.as_bytes());
                b[s.len()] = 0;
                Ok(1)
            }
            Api::ShowCursor => {
                let show = self.pop()? != 0;
                self.user.cursor_count =
                    self.user
                        .cursor_count
                        .saturating_add(if show { 1 } else { -1 });
                Ok(self.user.cursor_count as u16)
            }
            Api::SetRectEmpty => {
                let p = self.ptr()?;
                self.buffer(p, 8)?.fill(0);
                Ok(1)
            }
            Api::CopyRect => {
                let s = self.ptr()?;
                let p = self.ptr()?;
                let mut r = [0; 8];
                r.copy_from_slice(self.buffer(s, 8)?);
                self.buffer(p, 8)?.copy_from_slice(&r);
                Ok(1)
            }
            Api::IsRectEmpty => {
                let p = self.ptr()?;
                Ok(((self.read_at(p, 0)? as i16) >= self.read_at(p, 4)? as i16
                    || (self.read_at(p, 2)? as i16) >= self.read_at(p, 6)? as i16)
                    as u16)
            }
            Api::GetClassLong | Api::SetClassLong => {
                let value = if matches!(api, Api::SetClassLong) {
                    Some(self.ptr()?)
                } else {
                    None
                };
                let index = self.pop()? as i16;
                let hwnd = self.pop()?;
                self.reg[2] = 0;
                let class = if hwnd == FRAME {
                    &self.user.class
                } else if let Some(c) = self.user.children.get(hwnd.wrapping_sub(0x400) as usize) {
                    &c.class
                } else {
                    return Ok(0);
                };
                let Some(i) = self
                    .user
                    .classes
                    .iter()
                    .position(|v| v.0.eq_ignore_ascii_case(class))
                else {
                    return Ok(0);
                };
                let at = match index {
                    -24 => 2,
                    -8 => 18,
                    _ => return Ok(0),
                };
                let info = &mut self.user.class_info[i];
                let old = word(info, at)?;
                self.reg[2] = word(info, at + 2)?;
                if let Some((hi, lo)) = value {
                    info[at..at + 2].copy_from_slice(&lo.to_le_bytes());
                    info[at + 2..at + 4].copy_from_slice(&hi.to_le_bytes());
                    if index == -24 {
                        self.user.classes[i].1 = (hi, lo)
                    }
                }
                Ok(old)
            }
            Api::GetWindowWord
            | Api::GetClassWord
            | Api::SetClassWord
            | Api::SetWindowWord
            | Api::GetWindowLong
            | Api::SetWindowLong => {
                let value = match api {
                    Api::SetWindowLong => Some(self.ptr()?),
                    Api::SetWindowWord | Api::SetClassWord => Some((0, self.pop()?)),
                    _ => None,
                };
                let idx = self.pop()?;
                let hwnd = self.pop()?;
                if matches!(idx, 0xfff4 | 0xfff0)
                    && let Some(c) = self
                        .user
                        .children
                        .get_mut(hwnd.wrapping_sub(0x400) as usize)
                {
                    if idx == 0xfff4 {
                        let old = c.id;
                        if let Some((_, lo)) = value {
                            c.id = lo
                        }
                        return Ok(old);
                    }
                    self.reg[2] = c.high_style;
                    let old = c.style;
                    if let Some((hi, lo)) = value {
                        c.high_style = hi;
                        c.style = lo
                    }
                    return Ok(old);
                }
                if idx == 0xfffc
                    && matches!(api, Api::GetWindowLong | Api::SetWindowLong)
                    && let Some(child) = self
                        .user
                        .children
                        .get_mut(hwnd.wrapping_sub(0x400) as usize)
                {
                    // Built-in controls have an implicit default procedure.
                    // Return a callable previous procedure when subclassed.
                    let old = if child.proc == (0, 0) {
                        let slot = API
                            .iter()
                            .position(|v| matches!(v.3, Api::DefWindowProc))
                            .ok_or(Error::Selector)?;
                        (GATE, slot as u16)
                    } else {
                        child.proc
                    };
                    if let Some(proc) = value {
                        child.proc = proc
                    }
                    self.reg[2] = old.0;
                    return Ok(old.1);
                }
                if hwnd == FRAME
                    && idx == 0xfffc
                    && matches!(api, Api::GetWindowLong | Api::SetWindowLong)
                {
                    let old = self.user.proc;
                    if let Some(proc) = value {
                        self.user.proc = proc;
                    }
                    self.reg[2] = old.0;
                    return Ok(old.1);
                }
                let key = (
                    hwnd,
                    idx,
                    matches!(api, Api::GetClassWord | Api::SetClassWord),
                );
                let mut old = (0, 0);
                if let Some((_, v)) = self.user.slots.iter_mut().find(|e| e.0 == key) {
                    old = *v;
                    if let Some(n) = value {
                        *v = n
                    }
                } else if let Some(n) = value
                    && self.user.slots.len() < 128
                {
                    self.user.slots.push((key, n));
                }
                self.reg[2] = old.0;
                Ok(old.1)
            }
            Api::SetWindowsHook => {
                let proc = self.ptr()?;
                let kind = self.pop()?;
                if kind == 65535 && proc.0 != 0 && proc.0 != GATE {
                    let old = self
                        .user
                        .filter
                        .replace(proc)
                        .unwrap_or((GATE, DEFAULT_HOOK));
                    self.reg[2] = old.0;
                    return Ok(old.1);
                }
                if kind == 4 && proc.0 != 0 && proc.0 != GATE {
                    let old = self.user.call_hook.replace(proc).unwrap_or_default();
                    self.reg[2] = old.0;
                    return Ok(old.1);
                }
                self.reg[2] = 0;
                Ok(0)
            }
            Api::ExitWindows => {
                self.pop()?;
                self.ptr()?;
                self.user.quit = Some(0);
                Ok(1)
            }
            Api::GetKeyState => {
                let k = self.pop()?;
                Ok(self
                    .user
                    .keys
                    .as_ref()
                    .and_then(|a| a.get(k as usize))
                    .map_or_else(
                        || host.key_state(k),
                        |b| ((*b as u16 & 128) << 8) | (*b as u16 & 1),
                    ))
            }
            Api::GetWindow => {
                let cmd = self.pop()?;
                let id = self.pop()?;
                if cmd <= 3 && id >= 0x400 {
                    return Ok(self.sibling(id, cmd));
                }
                if cmd == 5 && id >= 0x400 {
                    if let Some(i) = self
                        .user
                        .children
                        .iter()
                        .position(|c| c.parent == id && !c.destroyed)
                    {
                        return Ok(0x400 + i as u16);
                    }
                    if let Some(c) = self.user.children.get(id.wrapping_sub(0x400) as usize)
                        && !c.destroyed
                        && c.class == "COMBOBOX"
                        && c.style & 3 == 2
                    {
                        // The edit portion is painted and hit-tested by the composite control.
                        let w = c.rect[2].saturating_sub(21).max(1) as u16;
                        return self.add_child(Child::new(
                            c.title.clone(),
                            (0, 0),
                            1001,
                            id,
                            "EDIT",
                            (0x4000, 0),
                            [2, 2, w, 16],
                        ));
                    }
                }
                Ok(if self.user.mdi {
                    self.mdi_window(id, cmd)
                } else {
                    0
                })
            }
            Api::EnableWindow => {
                self.pop()?;
                self.pop()?;
                Ok(0)
            }
            Api::IsWindowEnabled => {
                let id = self.pop()?;
                Ok(self.text(id).is_ok() as u16)
            }
            Api::GetNumTasks => Ok(1),
            Api::IsRomModule => {
                self.pop()?;
                Ok(0)
            }
            Api::SetErrorMode => {
                let m = self.pop()?;
                Ok(core::mem::replace(&mut self.user.error_mode, m))
            }
            Api::GetFreeSpace => {
                self.pop()?;
                self.reg[2] = 64u16.saturating_sub(self.heap.globals.len() as u16);
                Ok(0)
            }
            Api::AnsiUpperBuff => {
                let n = self.pop()? as usize;
                let p = self.ptr()?;
                self.buffer(p, if n == 0 { 65536 } else { n })?
                    .make_ascii_uppercase();
                Ok(n as u16)
            }
            Api::IsCharAlpha | Api::IsCharAlphaNumeric | Api::IsCharUpper | Api::IsCharLower => {
                let byte = self.pop()? as u8;
                let c = if byte.is_ascii() {
                    byte as char
                } else {
                    clipboard::decode(&[byte])
                        .chars()
                        .next()
                        .unwrap_or_default()
                };
                Ok(match api {
                    Api::IsCharUpper => c.is_uppercase(),
                    Api::IsCharLower => c.is_lowercase(),
                    Api::IsCharAlphaNumeric => c.is_alphanumeric(),
                    _ => c.is_alphabetic(),
                } as u16)
            }
            Api::AnsiLower => {
                let p = self.ptr()?;
                self.reg[2] = p.0;
                if p.0 == 0 {
                    return Ok((p.1 as u8).to_ascii_lowercase() as u16);
                }
                let n = self.string(p)?.len();
                self.buffer(p, n)?.make_ascii_lowercase();
                Ok(p.1)
            }
            Api::InitAtomTable => {
                self.pop()?;
                Ok(1)
            }
            Api::GetAtomName => {
                let n = self.pop()?;
                let p = self.ptr()?;
                let id = self.pop()?;
                let name = if id > 0 && id < 0xc000 {
                    alloc::format!("#{id}")
                } else if let Some((s, r)) =
                    self.user.local_atoms.get(id.wrapping_sub(0xc000) as usize)
                    && *r != 0
                {
                    s.clone()
                } else {
                    return Ok(0);
                };
                self.copy_label(p, n, &name)
            }
            Api::AddAtom | Api::FindAtom | Api::GlobalAddAtom | Api::GlobalFindAtom => {
                let p = self.ptr()?;
                if p.0 == 0 {
                    return Ok(p.1);
                }
                let name = String::from(self.string(p)?);
                if name.is_empty() || name.len() > 255 {
                    return Ok(0);
                }
                if let Some(id) = name.strip_prefix('#').and_then(|v| v.parse::<u16>().ok()) {
                    return Ok(if id < 0xc000 { id } else { 0 });
                }
                let atoms = if matches!(api, Api::AddAtom | Api::FindAtom) {
                    &mut self.user.local_atoms
                } else {
                    &mut self.user.atoms
                };
                let add = matches!(api, Api::GlobalAddAtom | Api::AddAtom);
                if let Some((i, (_, refs))) = atoms
                    .iter_mut()
                    .enumerate()
                    .find(|(_, e)| e.1 > 0 && e.0.eq_ignore_ascii_case(&name))
                {
                    if add {
                        *refs = refs.saturating_add(1)
                    }
                    return Ok(0xc000 + i as u16);
                }
                if !add {
                    return Ok(0);
                }
                if let Some(i) = atoms.iter().position(|e| e.1 == 0) {
                    atoms[i] = (name, 1);
                    return Ok(0xc000 + i as u16);
                }
                if atoms.len() >= 256 {
                    return Ok(0);
                }
                atoms.push((name, 1));
                Ok(0xbfff + atoms.len() as u16)
            }
            Api::DeleteAtom | Api::GlobalDeleteAtom => {
                let id = self.pop()?;
                let atoms = if matches!(api, Api::DeleteAtom) {
                    &mut self.user.local_atoms
                } else {
                    &mut self.user.atoms
                };
                if let Some((_, r)) = atoms.get_mut(id.wrapping_sub(0xc000) as usize) {
                    *r = r.saturating_sub(1);
                    return Ok(0);
                }
                Ok(id)
            }
            Api::GetActiveWindow => Ok(self.user.active),
            Api::DestroyIcon => {
                let id = self.pop()?;
                if let Some(slot) = self.user.icons.get_mut(id.wrapping_sub(0x7000) as usize) {
                    Ok(slot.take().is_some() as u16)
                } else {
                    Ok((id != 0) as u16)
                }
            }
            Api::TranslateMDISysAccel => {
                let p = self.ptr()?;
                let id = self.pop()?;
                if id == 0x300
                    && self.user.mdi
                    && self.user.workspace.active != 0
                    && self.read_at(p, 2)? == 0x100
                    && host.key_state(17) & 0x8000 != 0
                {
                    let key = self.read_at(p, 4)?;
                    let active = self.user.workspace.active;
                    if matches!(key, 0x75 | 9) {
                        let reverse = host.key_state(16) >> 15;
                        return self.mdi_message(0x224, active, (0, reverse), host);
                    }
                    if key == 0x73 {
                        let proc = self.user.children[(active - 0x400) as usize].proc;
                        self.invoke(proc, active, 0x10, 0, (0, 0), host)?;
                        return Ok(1);
                    }
                }
                Ok(0)
            }
            Api::SetMessageQueue => Ok((self.pop()? <= 256) as u16),
            Api::GetModuleFileName => {
                let size = self.pop()? as usize;
                let p = self.ptr()?;
                let h = self.pop()?;
                if size == 0 || h != 0 && h != self.image.instance {
                    return Ok(0);
                }
                let file = if let Some(dir) = &self.drive.install_dir {
                    alloc::format!("C:\\{}\\{}", dir, host.image_name())
                } else {
                    String::from(r"C:\APP.EXE")
                };
                let name = file.as_bytes();
                let n = (size - 1).min(name.len());
                let buf = self.buffer(p, n + 1)?;
                buf[..n].copy_from_slice(&name[..n]);
                buf[n] = 0;
                Ok(n as u16)
            }
            Api::SetWindowPos => {
                let flags = self.pop()?;
                let h = self.pop()?;
                let w = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                self.pop()?;
                let id = self.pop()?;
                if let Some(c) = self.user.children.get_mut(id.wrapping_sub(0x400) as usize) {
                    let old = c.rect;
                    if flags & 1 == 0 {
                        c.rect[2] = w.min(4096) as i16;
                        c.rect[3] = h.min(4096) as i16;
                    }
                    if flags & 2 == 0 {
                        c.rect[0] = x as i16;
                        c.rect[1] = y as i16;
                    }
                    if flags & 0xc0 != 0 {
                        c.visible = flags & 0x40 != 0
                    }
                    let rect = c.rect;
                    let proc = c.proc;
                    if proc != (0, 0) && flags & 0x400 == 0 {
                        if rect[..2] != old[..2] {
                            self.invoke(proc, id, 3, 0, (y, x), host)?;
                        }
                        if rect[2..] != old[2..] {
                            self.invoke(proc, id, 5, 0, (h, w), host)?;
                        }
                    }
                    if flags & 8 == 0 {
                        self.paint_child(id);
                    }
                    return Ok(1);
                }
                if id != 1 {
                    return Ok(0);
                }
                if flags & 1 == 0 {
                    self.user.size = Some((w, h));
                }
                Ok(1)
            }
            Api::OffsetRect | Api::InflateRect => {
                let y = self.pop()?;
                let x = self.pop()?;
                let p = self.ptr()?;
                for (i, chunk) in self.buffer(p, 8)?.chunks_exact_mut(2).enumerate() {
                    let d = if i % 2 == 0 { x } else { y };
                    let n = u16::from_le_bytes([chunk[0], chunk[1]]);
                    chunk.copy_from_slice(
                        &if i < 2 && matches!(api, Api::InflateRect) {
                            n.wrapping_sub(d)
                        } else {
                            n.wrapping_add(d)
                        }
                        .to_le_bytes(),
                    );
                }
                Ok(1)
            }
            Api::CreateCompatibleDC => {
                self.pop()?;
                let Some(i) = self.graphics.memory.iter().position(Option::is_none) else {
                    return Ok(0);
                };
                self.graphics.memory_origin[i] = (0, 0);
                self.graphics.memory_window[i] = (0, 0);
                self.graphics.memory_view[i] = (0, 0);
                self.graphics.memory[i] = Some(0);
                Ok(2 + i as u16)
            }
            Api::DeleteDC => {
                let i = self.pop()?.wrapping_sub(2) as usize;
                Ok(self
                    .graphics
                    .memory
                    .get_mut(i)
                    .and_then(Option::take)
                    .is_some() as u16)
            }
            Api::SetROP2 => {
                let mode = self.pop()?;
                self.pop()?;
                let old = core::mem::replace(&mut self.graphics.rop, mode);
                Ok(if old == 0 { 13 } else { old })
            }
            Api::GetNearestColor => {
                let (hi, lo) = self.ptr()?;
                self.pop()?;
                self.reg[2] = hi;
                Ok(lo)
            }
            Api::GetDialogBaseUnits => {
                self.reg[2] = 16;
                Ok(8)
            }
            Api::SetCapture => {
                let id = self.pop()?;
                Ok(core::mem::replace(&mut self.user.capture, id))
            }
            Api::ReleaseCapture => {
                self.user.capture = 0;
                Ok(1)
            }
            Api::PtInRect => {
                let (y, x) = self.ptr()?;
                let p = self.ptr()?;
                let (x, y) = (x as i16, y as i16);
                Ok((x >= self.read_at(p, 0)? as i16
                    && y >= self.read_at(p, 2)? as i16
                    && x < (self.read_at(p, 4)? as i16)
                    && y < (self.read_at(p, 6)? as i16)) as u16)
            }
            Api::MapWindowPoints => {
                let count = self.pop()? as usize;
                let p = self.ptr()?;
                let to = self.pop()?;
                let from = self.pop()?;
                let (Some(a), Some(b)) = (self.child_origin(from), self.child_origin(to)) else {
                    return Ok(0);
                };
                let delta = [a[0].wrapping_sub(b[0]), a[1].wrapping_sub(b[1])];
                if count > 0 {
                    for (word, d) in self
                        .buffer(p, count * 4)?
                        .chunks_exact_mut(2)
                        .zip(delta.into_iter().cycle())
                    {
                        let n = i16::from_le_bytes([word[0], word[1]]);
                        word.copy_from_slice(&n.wrapping_add(d).to_le_bytes());
                    }
                }
                self.reg[2] = delta[1] as u16;
                Ok(delta[0] as u16)
            }
            Api::ScreenToClient | Api::ClientToScreen => {
                let p = self.ptr()?;
                let h = self.pop()?;
                if h == 1 {
                    return Ok(1);
                }
                let Some(origin) = self.child_origin(h) else {
                    return Ok(0);
                };
                for (b, delta) in self.buffer(p, 4)?.chunks_exact_mut(2).zip(origin) {
                    let v = i16::from_le_bytes([b[0], b[1]]);
                    let v = if matches!(api, Api::ScreenToClient) {
                        v.wrapping_sub(delta)
                    } else {
                        v.wrapping_add(delta)
                    };
                    b.copy_from_slice(&v.to_le_bytes())
                }
                Ok(1)
            }
            Api::BringWindowToTop => Ok((self.pop()? == 1) as u16),
            Api::SetMenu => {
                let menu = self.pop()?;
                Ok((self.pop()? == 1 && menu == 100) as u16)
            }
            Api::IsZoomed | Api::GetAsyncKeyState => {
                self.pop()?;
                Ok(0)
            }
            Api::GetDesktopWindow => Ok(0x201),
            Api::GetLastActivePopup => self.pop(),
            Api::FindWindow => {
                let title = self.ptr()?;
                let class = self.ptr()?;
                Ok((self.user.frame
                    && (title == (0, 0) || self.string(title)? == self.user.title)
                    && (class == (0, 0)
                        || self.string(class)?.eq_ignore_ascii_case(&self.user.class)))
                    as u16)
            }
            Api::GetSystemMenu => {
                let reset = self.pop()?;
                let id = self.pop()?;
                if self
                    .user
                    .children
                    .get(id.wrapping_sub(0x400) as usize)
                    .is_some_and(|c| !c.destroyed && c.high_style & 8 != 0)
                {
                    return Ok(self.menu.system(id, reset != 0));
                }
                Ok(if id == 1 && reset == 0 { 99 } else { 0 })
            }
            Api::DefDlgProc => {
                self.ptr()?;
                self.pop()?;
                self.pop()?;
                self.pop()?;
                self.reg[2] = 0;
                Ok(0)
            }
            Api::SystemParametersInfo => {
                self.pop()?;
                let ptr = self.ptr()?;
                self.pop()?;
                let what = self.pop()?;
                match what {
                    5 | 10 | 14 | 16 | 18 | 22 => {
                        self.buffer(ptr, 2)?
                            .copy_from_slice(&(if what == 5 { 1u16 } else { 0 }).to_le_bytes());
                        Ok(1)
                    }
                    _ => Ok(0),
                }
            }
            Api::SetRect => {
                let b = self.pop()?;
                let r = self.pop()?;
                let t = self.pop()?;
                let l = self.pop()?;
                let p = self.ptr()?;
                for (d, v) in self.buffer(p, 8)?.chunks_exact_mut(2).zip([l, t, r, b]) {
                    d.copy_from_slice(&v.to_le_bytes())
                }
                Ok(1)
            }
            Api::FindResource => {
                let ty = self.ptr()?;
                let id = self.ptr()?;
                self.pop()?;
                let key = |p: Ptr, k: u16| -> Result<Option<u16>> {
                    if p.0 == 0 {
                        return Ok(Some(p.1));
                    }
                    let s = self.string(p)?;
                    Ok(self
                        .image
                        .named
                        .iter()
                        .find(|(t, n, _)| *t == k && n.eq_ignore_ascii_case(s.as_bytes()))
                        .map(|v| v.2))
                };
                let Some(mut kind) = key(ty, 0)? else {
                    return Ok(0);
                };
                if ty.0 == 0 {
                    kind |= 0x8000;
                }
                let Some(name) = key(id, kind)? else {
                    return Ok(0);
                };
                Ok(self
                    .image
                    .strings
                    .iter()
                    .position(|(k, i, _)| *k == kind && *i == name)
                    .map_or(0, |i| i as u16 + 1))
            }
            Api::LoadResource => {
                let i = self.pop()?.wrapping_sub(1) as usize;
                self.pop()?;
                let Some((_, _, data)) = self.image.strings.get(i) else {
                    return Ok(0);
                };
                let n = data.len();
                if n > 65535 {
                    return Ok(0);
                }
                self.push(0)?;
                self.push(0)?;
                self.push(n as u16)?;
                let h = self.kernel_call(Api::GlobalAlloc)?;
                if h != 0 {
                    self.image.segments[(h >> 3) as usize - 1].bytes[..n]
                        .copy_from_slice(&self.image.strings[i].2);
                }
                Ok(h)
            }
            Api::LockResource => self.kernel_call(Api::GlobalLock),
            Api::SetScrollRange | Api::SetScrollPos => {
                self.pop()?;
                let max = if matches!(api, Api::SetScrollRange) {
                    Some(self.pop()? as i16)
                } else {
                    None
                };
                let value = self.pop()? as i16;
                let bar = self.pop()? as usize;
                self.pop()?;
                let Some((lo, hi, pos)) = self.user.scroll.get_mut(bar) else {
                    return Ok(0);
                };
                if let Some(max) = max {
                    *lo = value;
                    *hi = max;
                    Ok(1)
                } else {
                    Ok(core::mem::replace(pos, value.clamp(*lo, (*hi).max(*lo))) as u16)
                }
            }
            Api::GetSysColor => {
                // COLORREF packs red in the least significant byte.
                let color: u32 = match self.pop()? {
                    0 | 3 | 12 | 15 => 0xc0c0c0,
                    1 => 0x808000,
                    2 | 13 => 0x800000,
                    4 | 5 | 9 | 14 | 20 => 0xffffff,
                    16 | 17 => 0x808080,
                    _ => 0,
                };
                self.reg[2] = (color >> 16) as u16;
                Ok(color as u16)
            }
            Api::WsPrintf => self.wsprintf(),
            Api::WvsPrintf => {
                let args = self.ptr()?;
                let fmt = self.ptr()?;
                let dst = self.ptr()?;
                self.format_args(dst, fmt, args, 0)
            }
            Api::CommDlgExtendedError => {
                self.reg[2] = 0;
                Ok(0)
            }
            Api::PrintDlg => {
                let p = self.ptr()?; // PD_RETURNDEFAULT must never show UI.
                if self.read_at(p, 12)? & 0x400 == 0 {
                    host.message(
                        "Print",
                        "Printing is unavailable. No printer is configured.",
                    )?;
                }
                Ok(0)
            }
            Api::FindText => {
                self.ptr()?;
                host.find_text();
                Ok(0)
            }
            Api::ShellAbout => {
                self.pop()?;
                let msg = self.ptr()?;
                let name = self.ptr()?;
                self.pop()?;
                let name = self.optional_text(name)?;
                let msg = self.optional_text(msg)?;
                let mut body = String::from(msg.trim());
                if !body.is_empty() {
                    body.push('\n');
                }
                let [major, minor] = GUEST_VERSION.to_le_bytes();
                body.push_str(&alloc::format!(
                    "W16Run on YarixOS\nCompatibility version {major}.{minor}"
                ));
                host.message(&alloc::format!("About {name}"), &body)
            }
            Api::SendDlgItemMessage => self.dialog_call(api, host),
            Api::WinHelp => {
                self.ptr()?;
                let cmd = self.pop()?;
                let file = self.ptr()?;
                self.pop()?;
                if cmd == 2 {
                    return Ok(1);
                }
                let name = self.optional_text(file).unwrap_or_default();
                Ok(u16::from(host.help(&name)))
            }
            Api::DragQueryFile
            | Api::DragFinish
            | Api::DragQueryPoint
            | Api::GetFileVersionInfoSize
            | Api::GetFileVersionInfo
            | Api::VerLanguageName
            | Api::VerQueryValue => self.shell_call(api, host),
            Api::DragAcceptFiles => {
                let enabled = self.pop()?;
                if self.pop()? == FRAME {
                    self.user.drops = enabled != 0;
                }
                Ok(0)
            }
            Api::MessageBeep | Api::IsIconic => {
                self.pop()?;
                Ok(0)
            }
            Api::SetCursor => {
                let h = self.pop()?;
                Ok(core::mem::replace(&mut self.user.cursor, h))
            }
            Api::SetActiveWindow => {
                let h = self.pop()?;
                Ok(core::mem::replace(&mut self.user.active, h))
            }
            Api::MoveWindow => {
                self.pop()?;
                let h = self.pop()?;
                let w = self.pop()?;
                let (x, y) = self.ptr()?;
                let id = self.pop()?;
                if let Some(c) = self.user.children.get_mut(id.wrapping_sub(0x400) as usize) {
                    let old = c.rect;
                    c.rect = [x as i16, y as i16, w.min(4096) as i16, h.min(4096) as i16];
                    let proc = c.proc;
                    if proc != (0, 0) && old[2..] != c.rect[2..] {
                        self.invoke(proc, id, 5, 0, (h, w), host)?;
                    }
                    self.paint_child(id);
                    return Ok(1);
                }
                if id == FRAME {
                    self.user.size = Some((w, h));
                }
                Ok(self.text(id).is_ok() as u16)
            }
            Api::GetMenu => Ok(if self.pop()? == FRAME && !self.menu.commands.is_empty() {
                100
            } else {
                0
            }),
            Api::AnsiUpper | Api::AnsiNext | Api::AnsiPrev => {
                let (sel, off) = self.ptr()?;
                self.reg[2] = sel;
                if matches!(api, Api::AnsiPrev) {
                    let start = self.ptr()?;
                    return Ok(off.saturating_sub(1).max(start.1));
                }
                if sel == 0 {
                    return Ok((off as u8).to_ascii_uppercase() as u16);
                }
                let n = self.string((sel, off))?.len();
                if matches!(api, Api::AnsiNext) {
                    return Ok(off.wrapping_add((n > 0) as u16));
                }
                self.buffer((sel, off), n)?.make_ascii_uppercase();
                Ok(off)
            }
            Api::GetTickCount | Api::GetCurrentTime => {
                let ms = host.millis();
                self.reg[2] = (ms >> 16) as u16;
                Ok(ms as u16)
            }
            Api::GetParent | Api::IsWindow | Api::IsWindowVisible => {
                let id = self.pop()?;
                let i = id.wrapping_sub(0x400) as usize;
                if let Some(c) = self.user.children.get(i) {
                    if c.destroyed {
                        return Ok(0);
                    }
                    return Ok(match api {
                        Api::GetParent => c.parent,
                        Api::IsWindowVisible => {
                            (self.user.visible && self.child_bounds(i).is_some()) as u16
                        }
                        _ => 1,
                    });
                }
                if id == 0x300 && self.user.mdi {
                    return Ok(if matches!(api, Api::IsWindowVisible) {
                        (self.user.visible && self.user.mdi_visible) as u16
                    } else {
                        1
                    });
                }
                let parent = self.user.dialog.as_ref().and_then(|d| d.parent(id));
                if matches!(api, Api::GetParent) {
                    return Ok(parent.unwrap_or(if self.user.is_edit(id) { FRAME } else { 0 }));
                }
                Ok((parent.is_some()
                    || (self.text(id).is_ok()
                        && (self.user.visible || matches!(api, Api::IsWindow))))
                    as u16)
            }
            Api::InvalidateRect => {
                self.pop()?;
                let rect = self.ptr()?;
                if rect != (0, 0) {
                    self.read_at(rect, 6)?;
                }
                let id = self.pop()?;
                if id >= 0x400 {
                    return Ok(self.paint_child(id) as u16);
                }
                Ok((id == FRAME && self.user.frame && self.invalidate()) as u16)
            }
            Api::CreateDialog
            | Api::CreateDialogParam
            | Api::DialogBox
            | Api::EndDialog
            | Api::GetDlgItem
            | Api::SetDlgItemText
            | Api::GetDlgItemText
            | Api::SetDlgItemInt
            | Api::GetDlgItemInt
            | Api::CheckDlgButton
            | Api::IsDlgButtonChecked
            | Api::DialogBoxParam => self.dialog_call(api, host),
            Api::RegisterWindowMessage => {
                let p = self.ptr()?;
                let name = self.string(p)?;
                if name.is_empty() || name.len() > 255 {
                    return Ok(0);
                }
                if let Some(i) = self
                    .user
                    .registered
                    .iter()
                    .position(|s| s.eq_ignore_ascii_case(name))
                {
                    return Ok(0xc000 + i as u16);
                }
                if self.user.registered.len() >= 256 {
                    return Ok(0);
                }
                self.user.registered.push(String::from(name));
                Ok(0xbfff + self.user.registered.len() as u16)
            }
            Api::LoadCursor | Api::LoadIcon => {
                let p = self.ptr()?;
                self.pop()?;
                // Both numeric IDs and nonempty names can identify a cursor or icon.
                if p.0 != 0 {
                    let kind = if matches!(api, Api::LoadCursor) {
                        0x800c
                    } else {
                        0x800e
                    };
                    let name = self.string(p)?.as_bytes();
                    return Ok(self
                        .image
                        .named
                        .iter()
                        .find(|(k, n, _)| *k == kind && n.eq_ignore_ascii_case(name))
                        .map_or(0, |(_, _, id)| *id));
                }
                if p.1 == 0 {
                    return Ok(0);
                }
                Ok(if matches!(api, Api::LoadCursor) {
                    0x2001
                } else {
                    p.1
                })
            }
            Api::GetWindowRect | Api::GetClientRect => {
                let p = self.ptr()?;
                let hwnd = self.pop()?;
                if hwnd != 0x201 && self.text(hwnd).is_err() {
                    return Ok(0);
                }
                let (mut w, mut h) = self.child_size(hwnd);
                let [x, y] = if matches!(api, Api::GetWindowRect) {
                    let [x, y] = self.child_origin(hwnd).unwrap_or([0, 0]);
                    if let Some(c) = self.user.children.get(hwnd.wrapping_sub(0x400) as usize) {
                        let [a, b, ow, oh] = c.rect;
                        let [cx, cy, _, _] = c.client_rect();
                        if c.class != "COMBOBOX" {
                            (w, h) = (ow as u16, oh as u16);
                        }
                        [x.saturating_sub(cx - a), y.saturating_sub(cy - b)]
                    } else {
                        [x, y]
                    }
                } else {
                    [0, 0]
                };
                let r = self.buffer(p, 8)?;
                r[..2].copy_from_slice(&x.to_le_bytes());
                r[2..4].copy_from_slice(&y.to_le_bytes());
                let (w, h) = (w.wrapping_add(x as u16), h.wrapping_add(y as u16));
                r[4..6].copy_from_slice(&w.to_le_bytes());
                r[6..].copy_from_slice(&h.to_le_bytes());
                Ok(1)
            }
            Api::IsDialogMessage => {
                // All current modal dialogs are owned by the host, so the guest
                // has no modeless dialog that could consume this message.
                self.ptr()?;
                self.pop()?;
                Ok(0)
            }
            Api::DestroyWindow => {
                let id = self.pop()?;
                if let Some(c) = self.user.children.get_mut(id.wrapping_sub(0x400) as usize) {
                    if c.destroyed || c.destroying {
                        return Ok(0);
                    }
                    // WM_DESTROY handlers may still query the parent and subclass.
                    // Only recursive destruction is forbidden during the callback.
                    c.destroying = true;
                    let restore = self.user.focus == id && c.high_style & 0x80c0 == 0x80c0;
                    if self.user.focus == id {
                        self.user.focus = FRAME;
                    }
                    if self.user.capture == id {
                        self.user.capture = 0;
                    }
                    let proc = c.proc;

                    if restore {
                        self.notify(FRAME, 6, 1, id);
                        self.notify(FRAME, 7, id, 0);
                    }
                    if proc != (0, 0) {
                        self.invoke(proc, id, 2, 0, (0, 0), host)?;
                    }
                    let child = &mut self.user.children[id.wrapping_sub(0x400) as usize];
                    child.destroyed = true;
                    child.destroying = false;
                    self.discard_window_dcs(id);
                    self.mdi_closed(id);
                    return Ok(1);
                }
                if let Some(d) = self.user.modeless_mut(id) {
                    let proc = d.1;
                    d.2 = false;
                    self.invoke(proc, id, 2, 0, (0, 0), host)?;
                    return Ok(1);
                }
                if self.user.is_edit(id) {
                    if self.user.replacing && (id == SECOND_EDIT) != self.user.alternate {
                        self.user.replacing = false;
                        return Ok(1);
                    }
                    return Ok(self.user.text.take().is_some() as u16);
                }
                if id != FRAME || !self.user.frame {
                    return Ok(0);
                }
                self.user.frame = false;
                self.user.visible = false;
                self.callback(2, 0, (0, 0), host)?;
                self.user.text = None;
                Ok(1)
            }
            Api::LoadString => {
                let size = self.pop()? as i16;
                let p = self.ptr()?;
                let id = self.pop()?;
                self.pop()?;
                if size <= 0 {
                    return Ok(0);
                }
                let Some((_, _, bytes)) = self
                    .image
                    .strings
                    .iter()
                    .find(|(kind, key, _)| *kind == 0x8006 && *key == 1 + (id >> 4))
                else {
                    return Ok(0);
                };
                let mut pos = 0;
                for _ in 0..(id & 15) {
                    pos += 1 + name(bytes, pos)?.len();
                }
                let value = name(bytes, pos)?;
                let len = value.len().min(size as usize - 1);
                let copy = value[..len].to_vec();
                let out = self.buffer(p, len + 1)?;
                out[..len].copy_from_slice(&copy);
                out[len] = 0;
                Ok(len as u16)
            }
            Api::InitApp => {
                self.pop()?;
                Ok(1)
            }
            Api::UnregisterClass => {
                let instance = self.pop()?;
                let ptr = self.ptr()?;
                if ptr.0 == 0 {
                    return Ok(0);
                }
                let name = self.string(ptr)?;
                if (self.user.frame && self.user.class.eq_ignore_ascii_case(name))
                    || self
                        .user
                        .children
                        .iter()
                        .any(|c| !c.destroyed && c.class.eq_ignore_ascii_case(name))
                {
                    return Ok(0);
                }
                let Some(i) = self.user.classes.iter().enumerate().position(|(i, c)| {
                    c.0.eq_ignore_ascii_case(name)
                        && self.user.class_info[i][10..12] == instance.to_le_bytes()
                }) else {
                    return Ok(0);
                };
                self.user.classes.remove(i);
                self.user.class_info.remove(i);
                Ok(1)
            }
            Api::RegisterClass => {
                let p = self.ptr()?;
                let proc = (self.read_at(p, 4)?, self.read_at(p, 2)?);
                let class = (self.read_at(p, 24)?, self.read_at(p, 22)?);
                if proc.0 != GATE {
                    let code = self.seg(proc.0)?;
                    if code.data || proc.1 as usize >= code.bytes.len() {
                        return Err(Error::Callback);
                    }
                }
                if self.user.classes.len() >= 64 {
                    return Ok(0);
                }
                let start = p.1 as usize;
                let data = self
                    .seg(p.0)?
                    .bytes
                    .get(start..start + 26)
                    .ok_or(Error::Address)?;
                self.user
                    .class_info
                    .push(data.try_into().map_err(|_| Error::Format)?);
                let menu = if self.read_at(p, 20)? == 0 {
                    self.read_at(p, 18)?
                } else {
                    let name = self.string((self.read_at(p, 20)?, self.read_at(p, 18)?))?;
                    self.image
                        .named
                        .iter()
                        .find(|(k, n, _)| *k == 0x8004 && n.eq_ignore_ascii_case(name.as_bytes()))
                        .map_or(0, |v| v.2)
                };
                self.user.classes.push((
                    self.string(class)?.into(),
                    proc,
                    menu,
                    self.read_at(p, 16)?,
                ));
                Ok(1)
            }
            Api::CreateWindow | Api::CreateWindowEx => {
                self.create(matches!(api, Api::CreateWindowEx), host)
            }
            Api::ShowWindow => {
                let show = self.pop()?;
                let hwnd = self.pop()?;
                if let Some(d) = self.user.modeless_mut(hwnd) {
                    return Ok(core::mem::replace(&mut d.2, show != 0) as u16);
                }
                if let Some(c) = self
                    .user
                    .children
                    .get_mut(hwnd.wrapping_sub(0x400) as usize)
                {
                    if c.destroyed {
                        return Ok(0);
                    }
                    let was = core::mem::replace(&mut c.visible, show != 0);
                    let mdi = c.parent == 0x300;
                    if show != 0 && !was {
                        self.paint_child(hwnd);
                    }
                    if show == 0 && self.user.capture == hwnd {
                        self.user.capture = 0
                    }
                    if mdi {
                        if show == 0 {
                            self.mdi_closed(hwnd)
                        } else if matches!(show, 3 | 9) {
                            self.mdi_message(
                                if show == 3 { 0x225 } else { 0x223 },
                                hwnd,
                                (0, 0),
                                host,
                            )?;
                        } else if !matches!(show, 4 | 8) {
                            self.activate_mdi(hwnd)
                        }
                    }
                    return Ok(was as u16);
                }
                if hwnd == 0x300 && self.user.mdi {
                    return Ok(core::mem::replace(&mut self.user.mdi_visible, show != 0) as u16);
                }
                if hwnd != FRAME || !self.user.frame {
                    if hwnd == 0 {
                        return Ok(0);
                    }
                    if let Some(c) = self
                        .user
                        .frame_controls
                        .as_mut()
                        .and_then(|d| d.controls.get_mut(hwnd.wrapping_sub(256) as usize))
                    {
                        return Ok(core::mem::replace(&mut c.visible, show != 0) as u16);
                    }
                    if self.text(hwnd).is_ok() {
                        return Ok(1);
                    }
                    return Err(Error::UnsupportedWindow);
                }
                let was = core::mem::replace(&mut self.user.visible, show != 0);
                if show != 0 && self.user.text.is_none() && self.graphics.ops.is_empty() {
                    let (w, h) = self.client_size();
                    self.callback(5, 0, (h, w), host)?;
                    // A fixed toolbox may force an extra row just below the default
                    // client. Give it room before presenting the first canvas.
                    if self.user.size.is_none()
                        && let Some(bottom) = self
                            .user
                            .children
                            .iter()
                            .filter(|c| {
                                c.parent == FRAME
                                    && c.visible
                                    && !c.destroyed
                                    && c.rect[1] >= h as i16
                                    && c.rect[1] <= h as i16 + 8
                            })
                            .map(|c| c.rect[1].saturating_add(c.rect[3]) as u16)
                            .filter(|&b| b > h && b <= 640)
                            .max()
                    {
                        self.user.size = Some((w, bottom + 2));
                        self.callback(5, 0, (bottom + 2, w), host)?;
                    }
                    self.invalidate();
                }
                if show != 0
                    && self.user.focus == 0
                    && self
                        .user
                        .children
                        .iter()
                        .any(|c| c.visible && c.proc != (0, 0))
                {
                    self.user.active = FRAME;
                    self.user.focus = FRAME;
                    self.callback(0x1c, 1, (0, 0), host)?;
                    self.callback(6, 1, (0, 0), host)?;
                    self.callback(7, 0, (0, 0), host)?;
                }
                Ok(was as u16)
            }
            Api::RedrawWindow => {
                let flags = self.pop()?;
                let _region = self.pop()?;
                let rect = self.ptr()?;
                let h = self.pop()?;
                if rect != (0, 0) {
                    self.read_at(rect, 6)?;
                }
                if h == 0 || self.text(h).is_err() {
                    return Ok(0);
                }
                let mut targets = vec![h];
                if flags & 0x80 != 0 {
                    for (i, c) in self.user.children.iter().enumerate() {
                        if c.visible && !c.destroyed && targets.contains(&c.parent) {
                            targets.push(0x400 + i as u16)
                        }
                    }
                }
                for id in targets {
                    if flags & 8 != 0 {
                        self.validate(id)
                    }
                    if flags & 1 != 0 {
                        if id == FRAME {
                            self.invalidate();
                        } else {
                            self.paint_child(id);
                        }
                    }
                    if flags & 0x100 != 0 && self.needs_paint(id) {
                        self.validate(id);
                        if id == FRAME {
                            self.callback(15, 0, (0, 0), host)?;
                        } else if let Some(c) =
                            self.user.children.get(id.wrapping_sub(0x400) as usize)
                        {
                            let proc = c.proc;
                            if proc == (0, 0) {
                                self.default_window(id, 15, 0, (0, 0), host)?;
                            } else {
                                self.invoke(proc, id, 15, 0, (0, 0), host)?;
                            }
                        }
                    }
                }
                Ok(1)
            }
            Api::UpdateWindow => {
                let id = self.pop()?;
                if id == 0 {
                    return Ok(0);
                }
                if self.text(id).is_err() {
                    return Ok(0);
                }
                if id == FRAME
                    && (self.take_paint()
                        || (self.user.text.is_none() && self.graphics.ops.is_empty()))
                {
                    self.callback(15, 0, (0, 0), host)?;
                }
                Ok(1)
            }
            Api::SetFocus => {
                let id = self.pop()?;
                if id != 0 {
                    self.text(id)?;
                }
                let old = core::mem::replace(&mut self.user.focus, id);
                if old != id {
                    for (h, m, other) in [(old, 8, id), (id, 7, old)] {
                        if self
                            .user
                            .children
                            .get(h.wrapping_sub(0x400) as usize)
                            .is_some_and(|c| c.list.is_some() && !c.destroyed)
                        {
                            self.notify(h, m, other, 0);
                            self.paint_child(h);
                        }
                    }
                }
                Ok(old)
            }
            Api::GetFocus => Ok(self.user.focus),
            Api::GetWindowTextLength => {
                let id = self.pop()?;
                Ok(self.text(id)?.len() as u16)
            }
            Api::GetWindowText => {
                let n = self.pop()? as i16;
                let p = self.ptr()?;
                let id = self.pop()?;
                if n <= 0 {
                    return Ok(0);
                }
                self.copy_caption(id, n as u16, p)
            }
            Api::SetWindowText => {
                let p = self.ptr()?;
                let id = self.pop()?;
                if self.text(id).is_err() {
                    return Ok(0);
                }
                let s = self.optional_text(p)?;
                if let Some(d) = self.user.dialog.as_mut()
                    && id == 3
                {
                    d.title = s;
                } else if let Some(c) = self
                    .user
                    .dialog
                    .as_mut()
                    .and_then(|d| d.controls.get_mut(id.wrapping_sub(4) as usize))
                {
                    c.text = s;
                } else if let Some(c) = self.user.children.get_mut(id.wrapping_sub(0x400) as usize)
                {
                    c.title = s;
                } else if id == FRAME {
                    self.user.title = s
                } else {
                    self.messages.selection = (0, 0);
                    self.user.text = Some(s)
                }
                Ok(1)
            }
            Api::SendMessage
            | Api::PostMessage
            | Api::PeekMessage
            | Api::GetMessage
            | Api::SetTimer
            | Api::KillTimer
            | Api::GetSystemMetrics => self.message_call(api, host),
            Api::TranslateMessage => {
                // Printable characters arrive as host text events. Control keys
                // only have key events, so generate WM_CHAR when the guest asks.
                let p = self.ptr()?;
                if self.read_at(p, 2)? == 0x100 {
                    let vk = self.read_at(p, 4)?;
                    if matches!(vk, 8 | 9 | 13 | 27) {
                        self.notify(self.read_at(p, 0)?, 0x102, vk, self.read_at(p, 6)?);
                        return Ok(1);
                    }
                }
                Ok(0)
            }
            Api::DispatchMessage => {
                let p = self.ptr()?;
                if self.read_at(p, 0)? == FRAME && self.read_at(p, 2)? == 0x113 {
                    let proc = (self.read_at(p, 8)?, self.read_at(p, 6)?);
                    if proc != (0, 0) {
                        let now = host.millis();
                        self.invoke(
                            proc,
                            FRAME,
                            0x113,
                            self.read_at(p, 4)?,
                            ((now >> 16) as u16, now as u16),
                            host,
                        )?;
                        return Ok(0);
                    }
                }
                if self.user.is_edit(self.read_at(p, 0)?) {
                    return self.edit_message(
                        host,
                        self.read_at(p, 2)?,
                        self.read_at(p, 4)?,
                        (self.read_at(p, 8)?, self.read_at(p, 6)?),
                    );
                }
                let hwnd = self.read_at(p, 0)?;
                if hwnd != FRAME {
                    if let Some(d) = self.user.modeless_mut(hwnd) {
                        let proc = d.1;
                        return self.invoke(
                            proc,
                            hwnd,
                            self.read_at(p, 2)?,
                            self.read_at(p, 4)?,
                            (self.read_at(p, 8)?, self.read_at(p, 6)?),
                            host,
                        );
                    }
                    if hwnd == 0 {
                        return Ok(0);
                    }
                    if hwnd == 0x300 && self.user.mdi {
                        return self.mdi_message(
                            self.read_at(p, 2)?,
                            self.read_at(p, 4)?,
                            (self.read_at(p, 8)?, self.read_at(p, 6)?),
                            host,
                        );
                    }
                    let Some(child) = self.user.children.get(hwnd.wrapping_sub(0x400) as usize)
                    else {
                        return Err(Error::UnsupportedWindow);
                    };
                    let proc = child.proc;
                    if child.destroyed {
                        return Ok(0);
                    }
                    if proc == (0, 0) {
                        return self.default_window(
                            hwnd,
                            self.read_at(p, 2)?,
                            self.read_at(p, 4)?,
                            (self.read_at(p, 8)?, self.read_at(p, 6)?),
                            host,
                        );
                    }
                    return self.invoke(
                        proc,
                        hwnd,
                        self.read_at(p, 2)?,
                        self.read_at(p, 4)?,
                        (self.read_at(p, 8)?, self.read_at(p, 6)?),
                        host,
                    );
                }
                self.callback(
                    self.read_at(p, 2)?,
                    self.read_at(p, 4)?,
                    (self.read_at(p, 8)?, self.read_at(p, 6)?),
                    host,
                )
            }
            Api::PostQuitMessage => {
                self.user.quit = Some(self.pop()?);
                Ok(0)
            }
            Api::DefMDIChildProc => {
                self.ptr()?;
                self.pop()?;
                let msg = self.pop()?;
                let id = self.pop()?;
                if msg == 0x10 {
                    self.mdi_message(0x221, id, (0, 0), host)?;
                }
                if msg == 7 || msg == 0x201 {
                    self.activate_mdi(id)
                }
                self.reg[2] = 0;
                Ok(0)
            }
            Api::DefFrameProc | Api::DefWindowProc => {
                let lp = self.ptr()?;
                let wp = self.pop()?;
                let msg = self.pop()?;
                if matches!(api, Api::DefFrameProc) {
                    self.pop()?;
                }
                let hwnd = self.pop()?;
                self.default_window(hwnd, msg, wp, lp, host)
            }
            Api::GetScrollRange
            | Api::DlgDirList
            | Api::FlashWindow
            | Api::DlgDirSelect
            | Api::InvalidateRgn
            | Api::OpenComm
            | Api::SetCommState
            | Api::GetCommState
            | Api::GetCommError
            | Api::WriteComm
            | Api::CloseComm
            | Api::FlushComm
            | Api::GetKeyboardState
            | Api::SetKeyboardState
            | Api::GetDlgCtrlID
            | Api::DragObject
            | Api::ChildWindowFromPoint
            | Api::WindowFromPoint
            | Api::GetMessageTime
            | Api::CallMsgFilter
            | Api::GetClipboardFormatName
            | Api::SetClipboardViewer
            | Api::ChangeClipboardChain
            | Api::ReadComm
            | Api::SetCommEventMask
            | Api::SetCommBreak
            | Api::ClearCommBreak
            | Api::EscapeCommFunction
            | Api::GetNextDlgTabItem
            | Api::CopyIcon
            | Api::GetInternalIconHeader
            | Api::LoadIconHandler
            | Api::DumpIcon
            | Api::CalcChildScroll
            | Api::WNetErrorText
            | Api::WNetBrowseDialog
            | Api::WNetAddConnection
            | Api::WNetCancelConnection
            | Api::WNetRestoreConnection
            | Api::WNetConnectDialog
            | Api::WNetDisconnectDialog
            | Api::WNetConnectionDialog
            | Api::WNetPropertyDialog
            | Api::WNetGetDirectoryType
            | Api::WNetDirectoryNotify
            | Api::WNetGetPropertyText => self.controls(api, host),
            Api::DialogBoxIndirect | Api::CreateDialogIndirect => self.dialog_call(api, host),
            _ => self.visual(api, host),
        }
    }
}

// Pascal arguments are pushed left to right, high word first.
fn ptr32(v: u32) -> Ptr {
    ((v >> 16) as u16, v as u16)
}
fn long((s, o): Ptr) -> u32 {
    (s as u32) << 16 | o as u32
}
impl Cpu {
    fn dword_arg(&mut self) -> Result<u32> {
        self.ptr().map(long)
    }
    fn ret32(&mut self, v: u32) -> Result<u16> {
        self.reg[2] = (v >> 16) as u16;
        Ok(v as u16)
    }
    fn read32(&self, p: Ptr, at: usize) -> Result<u32> {
        Ok(long((self.read_at(p, at + 2)?, self.read_at(p, at)?)))
    }
    fn store32(&mut self, p: Ptr, v: u32) -> Result<()> {
        self.buffer(p, 4)?.copy_from_slice(&v.to_le_bytes());
        Ok(())
    }
    fn bytes_at(&self, p: Ptr, n: usize) -> Result<&[u8]> {
        self.seg(p.0)?
            .bytes
            .get(p.1 as usize..p.1 as usize + n)
            .ok_or(Error::Address)
    }
    fn guest_block(&mut self, n: usize) -> Result<u16> {
        if n > 65535 {
            return Ok(0);
        }
        self.push(0)?;
        self.push(0)?;
        self.push(n as u16)?;
        self.kernel_call(Api::GlobalAlloc)
    }
    fn free_block(&mut self, h: u16) -> Result<()> {
        self.push(h)?;
        self.kernel_call(Api::GlobalFree)?;
        Ok(())
    }
}
