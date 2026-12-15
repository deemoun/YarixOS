//! Session-local Win16 handles. Only text crosses the host boundary.
use super::*;
#[derive(Default)]
pub(super) struct Clipboard {
    open: Option<u16>,
    owner: u16,
    pub(super) text: u16,
    delayed: bool,
    dirty: bool,
    pub(super) bitmap: u16,
}
const HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
pub(super) fn encode(c: char) -> u8 {
    match c as u32 {
        0..=127 | 160..=255 => c as u8,
        _ => HIGH
            .chars()
            .position(|a| a == c)
            .map_or(b'?', |i| 128 + i as u8),
    }
}
pub(super) fn decode(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| {
            if (128..160).contains(&b) {
                HIGH.chars().nth((b - 128) as usize).unwrap_or('?')
            } else {
                char::from(b)
            }
        })
        .collect()
}
impl Cpu {
    fn clear_clip(&mut self) -> Result<bool> {
        // Preserve ownership while a guest still holds a pointer or has the
        // bitmap selected. Dropping the handle here would leak or alias it.
        let bitmap = self.user.clip.bitmap;
        if bitmap != 0 && self.graphics.memory.contains(&Some(bitmap)) {
            return Ok(false);
        }

        let h = core::mem::take(&mut self.user.clip.text);
        if h != 0 {
            self.push(h)?;
            if self.kernel_call(Api::GlobalFree)? != 0 {
                self.user.clip.text = h;
                return Ok(false);
            }
        }
        let b = core::mem::take(&mut self.user.clip.bitmap);
        if let Some(slot) = self.graphics.bitmaps.get_mut(b.wrapping_sub(600) as usize) {
            if let Some(v) = self.graphics.dimensions.get_mut((b - 600) as usize) {
                *v = (0, 0)
            }
            *slot = None
        }
        self.user.clip.delayed = false;
        self.clear_object_clip();
        self.user.clip.owner = 0;
        Ok(true)
    }
    pub(super) fn import_text(&mut self, text: &str) -> Result<()> {
        if self.user.clip.open.is_some() || self.user.clip.bitmap != 0 {
            return Ok(());
        }
        if !self.clear_clip()? {
            return Ok(());
        }
        if text.is_empty() {
            return Ok(());
        }
        let mut bytes = Vec::new();
        for c in text.chars().take_while(|&c| c != '\0') {
            if c == '\n' && bytes.last() != Some(&13) {
                bytes.push(13)
            }
            bytes.push(encode(c));
            if bytes.len() > 65534 {
                return Ok(());
            }
        }
        bytes.push(0);
        for v in [2, 0, bytes.len() as u16] {
            self.push(v)?
        }
        let h = self.kernel_call(Api::GlobalAlloc)?;
        if h == 0 {
            return Err(Error::Limit);
        }
        self.buffer((h, 0), bytes.len())?.copy_from_slice(&bytes);
        self.user.clip.text = h;
        Ok(())
    }
    pub(super) fn clipboard_call(&mut self, api: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        match api {
            OpenClipboard => {
                let id = self.pop()?;
                if self.user.clip.open.is_some() {
                    return Ok(0);
                }
                self.user.clip.open = Some(id);
                Ok(1)
            }
            EmptyClipboard => {
                let Some(owner) = self.user.clip.open else {
                    return Ok(0);
                };
                if !self.clear_clip()? {
                    return Ok(0);
                }
                self.user.clip.owner = owner;
                self.user.clip.dirty = true;
                Ok(1)
            }
            CloseClipboard => {
                // Materialize deferred CF_TEXT before publishing to another process.
                if core::mem::take(&mut self.user.clip.delayed)
                    && self.user.clip.open.is_some()
                    && self.user.clip.text == 0
                {
                    let id = self.user.clip.owner;
                    if id == 1 {
                        self.callback(0x305, 1, (0, 0), host)?;
                    } else if let Some(c) = self.user.children.get(id.wrapping_sub(0x400) as usize)
                        && !c.destroyed
                        && c.proc != (0, 0)
                    {
                        self.invoke(c.proc, id, 0x305, 1, (0, 0), host)?;
                    }
                }
                if self.user.clip.open.take().is_none() {
                    return Ok(0);
                }
                if core::mem::take(&mut self.user.clip.dirty) {
                    if let Some(&viewer) = self.user.viewers.last() {
                        self.notify(viewer, 0x308, 0, 0);
                    }
                    let h = self.user.clip.text;
                    if h != 0 {
                        let b = &self.seg(h)?.bytes;
                        let n = b.iter().position(|v| *v == 0).unwrap_or(b.len());
                        host.clipboard(Some(&decode(&b[..n])))
                    } else if self.user.clip.bitmap == 0 {
                        host.clipboard(Some(""))
                    }
                }
                Ok(1)
            }
            GetClipboardOwner => Ok(self.user.clip.owner),
            CountClipboardFormats => {
                Ok(u16::from(self.user.clip.text != 0) + u16::from(self.user.clip.bitmap != 0))
            }
            EnumClipboardFormats => {
                let prev = self.pop()?;
                let c = &self.user.clip;
                Ok(if c.open.is_none() {
                    0
                } else if prev == 0 && c.text != 0 {
                    1
                } else if prev <= 1 && c.bitmap != 0 {
                    2
                } else {
                    0
                })
            }
            GetClipboardData | IsClipboardFormatAvailable => {
                let fmt = self.pop()?;
                let c = &self.user.clip;
                let h = match fmt {
                    1 => c.text,
                    2 => c.bitmap,
                    _ => 0,
                };
                Ok(if matches!(api, IsClipboardFormatAvailable) {
                    (h != 0) as u16
                } else if c.open.is_some() {
                    h
                } else {
                    0
                })
            }
            SetClipboardData => {
                let h = self.pop()?;
                let fmt = self.pop()?;

                if h == 0 && fmt == 1 && self.user.clip.open.is_some() {
                    self.user.clip.delayed = true;
                }
                if h == 0 || self.user.clip.open.is_none() {
                    return Ok(0);
                }
                match fmt {
                    1 if self.user.clip.text == 0 => {
                        self.push(h)?;
                        if self.kernel_call(GlobalFlags)? != 0 {
                            return Ok(0);
                        }
                        if !self.seg(h)?.bytes.contains(&0) {
                            return Ok(0);
                        }
                        self.user.clip.text = h;
                    }
                    2 if self.user.clip.bitmap == 0
                        && self
                            .graphics
                            .bitmaps
                            .get(h.wrapping_sub(600) as usize)
                            .is_some_and(Option::is_some) =>
                    {
                        self.user.clip.bitmap = h
                    }
                    _ => return Ok(0),
                }
                self.user.clip.dirty = true;
                Ok(h)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
