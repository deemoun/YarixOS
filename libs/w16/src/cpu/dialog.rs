//! Packed 16-bit RT_DIALOG resources. Control handles are local to the modal loop.
use super::*;
const DIALOG: u16 = 3;
const FIRST: u16 = 4;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ControlKind {
    Label,
    Edit,
    Button,
    Check,
    Radio,
    Directory,
}
#[derive(Clone, Debug)]
pub struct Control {
    pub rect: [u16; 4],
    pub group: u16,
    pub selection: Option<(u16, u16)>,
    pub limit: usize,
    pub id: u16,
    pub kind: ControlKind,
    pub text: String,
    pub checked: bool,
    pub visible: bool,
    pub tab_stop: bool,
    pub right: bool,
    pub enabled: bool,
    pub default: bool,
}
#[derive(Clone, Debug)]
pub struct Template {
    pub focused: Option<usize>,
    pub character_grid: bool,
    pub size: (u16, u16),
    pub title: String,
    pub controls: Vec<Control>,
    owner: u16,
    result: Option<u16>,
}
struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let (v, rest) = self.0.split_at_checked(n).ok_or(Error::Truncated)?;
        self.0 = rest;
        Ok(v)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn word(&mut self) -> Result<u16> {
        word(self.take(2)?, 0)
    }
    fn text(&mut self) -> Result<String> {
        let n = self
            .0
            .iter()
            .take(2048)
            .position(|&v| v == 0)
            .ok_or(Error::Format)?;
        Ok(String::from_utf8_lossy(&self.take(n + 1)?[..n]).into_owned())
    }
}
impl Template {
    pub(super) fn popup(options: &[(u16, String)]) -> Self {
        Self {
            owner: 1,
            result: None,
            title: "Menu".into(),
            size: (150, 12 + options.len() as u16 * 16),
            focused: None,
            character_grid: false,
            controls: options
                .iter()
                .enumerate()
                .map(|(i, (_, label))| Control {
                    rect: [4, 4 + i as u16 * 16, 142, 15],
                    group: 0,
                    selection: None,
                    limit: 0,
                    id: 100 + i as u16,
                    kind: ControlKind::Button,
                    text: label.clone(),
                    checked: false,
                    visible: true,
                    tab_stop: true,
                    right: false,
                    enabled: true,
                    default: i == 0,
                })
                .collect(),
        }
    }

    pub fn focus_index(&self) -> Option<usize> {
        let eligible = |c: &Control| c.visible && c.enabled && c.kind != ControlKind::Label;
        self.focused
            .filter(|&i| self.controls.get(i).is_some_and(eligible))
            .or_else(|| self.controls.iter().position(|c| eligible(c) && c.tab_stop))
            .or_else(|| self.controls.iter().position(eligible))
    }
    pub(super) fn parent(&self, id: u16) -> Option<u16> {
        if id == DIALOG {
            Some(self.owner)
        } else {
            self.controls
                .get(id.wrapping_sub(FIRST) as usize)
                .map(|_| DIALOG)
        }
    }
    pub(super) fn parse(data: &[u8], owner: u16) -> Result<Self> {
        let mut r = Reader(data);
        let style = r.word()?;
        r.word()?;
        let count = r.byte()?;
        if count > 64 {
            return Err(Error::Limit);
        }
        r.take(4)?;
        let size = (r.word()?, r.word()?);
        if r.0.first() == Some(&255) {
            r.take(3)?;
        } else {
            r.text()?;
        }
        r.text()?;
        let title = r.text()?;
        if style & 64 != 0 {
            r.word()?;
            r.text()?;
        }
        let mut controls = Vec::new();
        let mut group = 0;
        for _ in 0..count {
            let rect = [r.word()?, r.word()?, r.word()?, r.word()?];
            let id = r.word()?;
            let flags = r.word()?;
            let high = r.word()?;
            if high & 2 != 0 {
                group += 1;
            }
            let class = if r.0.first().is_some_and(|v| *v >= 128) {
                r.byte()?
            } else {
                match r.text()?.to_ascii_uppercase().as_str() {
                    "BUTTON" => 128,
                    "EDIT" => 129,
                    "STATIC" => 130,
                    _ => 0,
                }
            };
            let kind = match (class, flags & 15) {
                (128, 2 | 3 | 5 | 6) => ControlKind::Check,
                (128, 4 | 9) => ControlKind::Radio,
                (128, 0 | 1 | 11) => ControlKind::Button,
                (130, _) | (128, 7) => ControlKind::Label,
                (0 | 131..=133, _) | (128, _) => ControlKind::Label,
                (129, _) => ControlKind::Edit,
                _ => return Err(Error::UnsupportedDialog),
            };
            let text = if r.0.first() == Some(&255) {
                r.take(3)?;
                String::new()
            } else {
                r.text()?
            };
            // Custom media controls use a leading # for their fallback caption.
            let (kind, text) = if class == 0 && text.starts_with('#') && text.len() > 1 {
                (ControlKind::Button, String::from(&text[1..]))
            } else {
                (kind, text)
            };
            let skip = r.byte()?;
            r.take(skip as usize)?;
            controls.push(Control {
                rect,
                group,
                selection: None,
                limit: 32766,
                id,
                kind,
                text,
                checked: false,
                visible: high & 0x1000 != 0,
                tab_stop: high & 1 != 0,
                right: class == 130 && flags & 15 == 2,
                enabled: high & 0x800 == 0,
                default: class == 128 && flags & 15 == 1,
            });
        }
        Ok(Self {
            focused: None,
            character_grid: false,
            size,
            title,
            controls,
            owner,
            result: None,
        })
    }
}
impl Cpu {
    pub(super) fn dialog_call(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        if matches!(
            op,
            CreateDialog
                | CreateDialogParam
                | DialogBox
                | DialogBoxParam
                | DialogBoxIndirect
                | CreateDialogIndirect
        ) {
            let modeless = matches!(op, CreateDialog | CreateDialogParam | CreateDialogIndirect);
            let param = if matches!(op, DialogBoxParam | CreateDialogParam) {
                self.ptr()?
            } else {
                (0, 0)
            };
            let proc = self.ptr()?;
            let owner = self.pop()?;
            let name = if matches!(op, DialogBoxIndirect) {
                (self.pop()?, 0)
            } else {
                self.ptr()?
            };
            self.pop()?;
            if owner > 1
                && owner != DIALOG
                && self
                    .user
                    .children
                    .get(owner.wrapping_sub(0x400) as usize)
                    .is_none()
            {
                return Ok(if modeless { 0 } else { 65535 });
            }
            let data = if matches!(op, DialogBoxIndirect | CreateDialogIndirect) {
                let Some(bytes) = self
                    .seg(name.0)
                    .ok()
                    .and_then(|s| s.bytes.get(name.1 as usize..))
                else {
                    return Ok(if modeless { 0 } else { 65535 });
                };
                bytes
            } else {
                let name =
                    if name.0 == 0 {
                        name.1
                    } else {
                        let key = self.string(name)?;
                        let Some((_, _, id)) = self.image.named.iter().find(|(k, n, _)| {
                            *k == 0x8005 && n.eq_ignore_ascii_case(key.as_bytes())
                        }) else {
                            return Ok(if modeless { 0 } else { 65535 });
                        };
                        *id
                    };
                let Some((_, _, data)) = self
                    .image
                    .strings
                    .iter()
                    .find(|(k, id, _)| *k == 0x8005 && *id == name)
                else {
                    return Ok(if modeless { 0 } else { 65535 });
                };
                data.as_slice()
            };
            let template = match Template::parse(data, owner) {
                Ok(t) => t,
                Err(_) if matches!(op, DialogBoxIndirect | CreateDialogIndirect) => {
                    return Ok(if modeless { 0 } else { 65535 });
                }
                Err(e) => return Err(e),
            };
            if modeless && proc == (0, 0) && owner == 0 && !self.user.frame {
                let mut header = Reader(data);
                header.take(13)?;
                if header.0.first() == Some(&255) {
                    header.take(3)?;
                } else {
                    header.text()?;
                }
                let class = header.text()?;
                let Some((_, wndproc, _, brush)) = self
                    .user
                    .classes
                    .iter()
                    .find(|v| v.0.eq_ignore_ascii_case(&class))
                else {
                    return Ok(0);
                };
                self.user.proc = *wndproc;
                self.user.background = *brush;
                self.user.frame = true;
                self.user.title = template.title.clone();
                self.user.class = class;
                self.user.size = Some((
                    template.size.0.saturating_mul(2),
                    template.size.1.saturating_mul(2),
                ));
                self.user.frame_controls = Some(template);
                self.callback(1, 0, (0, 0), host)?;
                self.callback(0x110, 0, param, host)?;
                return Ok(1);
            }
            if modeless {
                if self.user.modeless.len() >= 16 {
                    return Ok(0);
                }
                let handle = 0x500 + self.user.modeless.len() as u16 * 0x80;
                let visible = word(data, 2)? & 0x1000 != 0;
                self.user.modeless.push((template, proc, visible));
                self.invoke(proc, handle, 0x110, 0, param, host)?;
                return Ok(handle);
            }
            // Modal templates are scoped to the callback. A nested DialogBox
            // temporarily owns the dialog handles and must unwind on errors too.
            let first = template.focus_index().map_or(0, |i| FIRST + i as u16);
            let outer = self.user.dialog.replace(template);
            let clicks = self.messages.click.take();
            let focus = core::mem::replace(&mut self.user.focus, DIALOG);
            let capture = core::mem::take(&mut self.user.capture);
            let result = (|| {
                if let Some(hook) = self.user.call_hook {
                    let sp = self.reg[4];
                    for word in [DIALOG, 0x81, 0, 0, 0] {
                        self.push(word)?
                    }
                    self.invoke_words(hook, &[0, 0, self.image.ss, self.reg[4]], host)?;
                    self.reg[4] = sp;
                }
                let init = self.invoke(proc, DIALOG, 0x110, first, param, host)?;
                if init != 0 && first != 0 {
                    self.user.focus = first;
                }
                loop {
                    let dialog = self.user.dialog.as_mut().ok_or(Error::UnsupportedDialog)?;
                    if let Some(result) = dialog.result {
                        self.user.dialog = None;
                        return Ok(result);
                    }
                    dialog.focused = self.user.focus.checked_sub(FIRST).map(usize::from);
                    let id = host.modal(dialog)?;
                    if let Some(i) = dialog.focus_index() {
                        self.user.focus = FIRST + i as u16;
                    }
                    let index = dialog.controls.iter().position(|c| c.id == id);
                    self.remaining = self.input_budget();
                    let handle = index.map_or(0, |i| FIRST + i as u16);
                    let handled = self.invoke(proc, DIALOG, 0x111, id, (0, handle), host)?;
                    if handled == 0 && matches!(id, 1 | 2) {
                        self.user
                            .dialog
                            .as_mut()
                            .ok_or(Error::UnsupportedDialog)?
                            .result
                            .get_or_insert(id);
                    }
                }
            })();
            self.user.dialog = outer;
            // A nested command may have destroyed or hidden its owner.
            let alive = |h: u16| {
                h < 0x400 || h >= 0x500 || self.child_bounds((h - 0x400) as usize).is_some()
            };
            let valid_focus = alive(focus);
            self.user.capture = if alive(capture) { capture } else { 0 };
            self.user.focus = if valid_focus { focus } else { 1 };
            self.messages.click = clicks.filter(|_| self.user.dialog.is_some());
            self.paint_child(self.user.focus);
            return result;
        }
        if matches!(op, EndDialog) {
            let code = self.pop()?;
            if self.pop()? != DIALOG {
                return Ok(0);
            }
            let Some(d) = self.user.dialog.as_mut() else {
                return Ok(0);
            };
            d.result = Some(code);
            return Ok(1);
        }
        if matches!(op, SendDlgItemMessage) {
            let (end, start) = self.ptr()?;
            let wp = self.pop()?;
            let msg = self.pop()?;
            let id = self.pop()?;
            let parent = self.pop()?;
            self.reg[2] = 0;
            if parent == DIALOG
                && let Some(c) = self.user.dialog.as_mut().and_then(|d| {
                    d.controls
                        .iter_mut()
                        .find(|c| c.id == id && c.kind == ControlKind::Edit)
                })
            {
                match msg {
                    0x401 => c.selection = Some((start, end)),
                    0x415 => {
                        c.limit = if wp == 0 {
                            32766
                        } else {
                            wp.min(32766) as usize
                        }
                    }
                    _ => return Ok(0),
                }
            }
            return Ok(0);
        }
        let arg = match op {
            GetDlgItemText | SetDlgItemInt | GetDlgItemInt | CheckDlgButton => self.pop()?,
            _ => 0,
        };
        let ptr = match op {
            GetDlgItemText | SetDlgItemText | GetDlgItemInt => self.ptr()?,
            _ => (0, 0),
        };
        let number = if matches!(op, SetDlgItemInt) {
            self.pop()?
        } else {
            0
        };
        let id = self.pop()?;
        let parent = self.pop()?;
        let value = if matches!(op, SetDlgItemText) {
            Some(String::from(self.string(ptr)?))
        } else {
            None
        };
        let d = if parent == 1 {
            self.user.frame_controls.as_mut()
        } else if parent == DIALOG {
            self.user.dialog.as_mut()
        } else {
            self.user.modeless_mut(parent).map(|entry| &mut entry.0)
        };
        let Some(d) = d else {
            return Ok(0);
        };
        let Some((i, item)) = d.controls.iter_mut().enumerate().find(|(_, c)| c.id == id) else {
            return Ok(0);
        };
        match op {
            GetDlgItem => Ok(if parent == 1 {
                0x100 + i as u16
            } else {
                parent + 1 + i as u16
            }),
            CheckDlgButton => {
                item.checked = arg != 0;
                Ok(1)
            }
            IsDlgButtonChecked => Ok(item.checked as u16),
            SetDlgItemText => {
                item.text = value.unwrap_or_default();
                Ok(1)
            }
            SetDlgItemInt => {
                item.text = if arg != 0 {
                    alloc::format!("{}", number as i16)
                } else {
                    alloc::format!("{}", number)
                };
                Ok(1)
            }
            GetDlgItemInt => {
                let s = item.text.trim();
                let n = if arg != 0 {
                    s.parse::<i16>().map(|v| v as u16)
                } else {
                    s.parse::<u16>()
                };
                if ptr != (0, 0) {
                    self.buffer(ptr, 2)?
                        .copy_from_slice(&(n.is_ok() as u16).to_le_bytes());
                }
                Ok(n.unwrap_or(0))
            }
            GetDlgItemText => {
                if arg == 0 {
                    return Ok(0);
                }
                let n = item.text.len().min(arg as usize - 1);
                let bytes = item.text.as_bytes()[..n].to_vec();
                let dst = self.buffer(ptr, n + 1)?;
                dst[..n].copy_from_slice(&bytes);
                dst[n] = 0;
                Ok(n as u16)
            }
            _ => Err(Error::UnsupportedDialog),
        }
    }
}

impl Cpu {
    pub(super) fn choose_font(&mut self, host: &mut impl Host) -> Result<u16> {
        let p = self.ptr()?;
        if self.read_at(p, 0)? < 18 || self.read_at(p, 2)? != 0 {
            return Ok(0);
        }
        let font = (self.read_at(p, 10)?, self.read_at(p, 8)?);
        if font == (0, 0) {
            return Ok(0);
        }
        let faces = ["System", "Courier", "MS Sans Serif", "Cancel"];
        let mut dialog = Template {
            title: "Font".into(),
            size: (140, 106),
            owner: self.read_at(p, 4)?,
            result: None,
            focused: None,
            character_grid: false,
            controls: faces
                .iter()
                .enumerate()
                .map(|(i, name)| Control {
                    rect: [8, 6 + 24 * i as u16, 124, 21],
                    group: 0,
                    selection: None,
                    limit: 0,
                    id: if i == 3 { 2 } else { 10 + i as u16 },
                    kind: ControlKind::Button,
                    text: String::from(*name),
                    checked: false,
                    visible: true,
                    tab_stop: true,
                    right: false,
                    enabled: true,
                    default: i == 0,
                })
                .collect(),
        };
        let id = host.modal(&mut dialog)?;
        if !(10..=12).contains(&id) {
            return Ok(0);
        }
        let face = faces[(id - 10) as usize].as_bytes();
        let out = self.buffer(font, 50)?;
        if out[..2] == [0, 0] {
            out[..2].copy_from_slice(&(-16i16).to_le_bytes())
        }
        let height = i16::from_le_bytes([out[0], out[1]])
            .unsigned_abs()
            .min(4096);
        out[17] = if id == 11 { 0x31 } else { 0x22 };
        out[18..].fill(0);
        out[18..18 + face.len()].copy_from_slice(face);
        self.buffer(p, 14)?[12..].copy_from_slice(&((height * 15) / 2).to_le_bytes());
        Ok(1)
    }
}
