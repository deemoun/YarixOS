use super::*;
impl Cpu {
    pub(super) fn copy_label(&mut self, p: (u16, u16), n: u16, s: &str) -> Result<u16> {
        if n == 0 || n > 32767 {
            return Ok(0);
        }
        let len = s.len().min(n as usize - 1);
        let out = self.buffer(p, len + 1)?;
        out[..len].copy_from_slice(&s.as_bytes()[..len]);
        out[len] = 0;
        Ok(len as u16)
    }
    pub(super) fn interaction(&mut self, api: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        match api {
            FatalExit | FatalAppExit => {
                if matches!(api, FatalAppExit) {
                    self.ptr()?;
                }
                let code = self.pop()?.max(1);
                let _ = host.message(
                    "Application stopped",
                    "The application requested a fatal exit.",
                );
                Err(Error::Exit(code))
            }
            CreateCaret => {
                let h = self.pop()?;
                let w = self.pop()?;
                let bitmap = self.pop()?;
                let owner = self.pop()?;
                if bitmap > 1
                    || owner == 0
                    || owner != 1
                        && self
                            .child_bounds(owner.wrapping_sub(0x400) as usize)
                            .is_none()
                {
                    return Ok(0);
                }
                self.messages.caret = Some(messages::Caret {
                    owner,
                    size: [w.clamp(1, 4096) as i16, h.clamp(1, 4096) as i16],
                    at: [0; 2],
                    hidden: 1,
                    since: host.millis(),
                });
                Ok(1)
            }
            DestroyCaret => Ok(self.messages.caret.take().is_some() as u16),
            SetCaretBlinkTime => {
                self.messages.interval = self.pop()?.max(10);
                Ok(1)
            }
            SetCaretPos => {
                let y = self.pop()? as i16;
                let x = self.pop()? as i16;
                let Some(c) = &mut self.messages.caret else {
                    return Ok(0);
                };
                c.at = [x, y];
                c.since = host.millis();
                Ok(1)
            }
            GetCaretPos => {
                let p = self.ptr()?;
                let Some(c) = &self.messages.caret else {
                    return Ok(0);
                };
                let [x, y] = c.at;
                let b = self.buffer(p, 4)?;
                b[..2].copy_from_slice(&x.to_le_bytes());
                b[2..].copy_from_slice(&y.to_le_bytes());
                Ok(1)
            }
            ShowCaret | HideCaret => {
                let id = self.pop()?;
                let Some(c) = &mut self.messages.caret else {
                    return Ok(0);
                };
                if id != 0 && c.owner != id {
                    return Ok(0);
                }
                if matches!(api, ShowCaret) {
                    c.hidden = c.hidden.saturating_sub(1);
                    c.since = host.millis()
                } else {
                    c.hidden = c.hidden.saturating_add(1)
                }
                Ok(1)
            }

            GetTextFace | GetClassName => {
                let (p, n) = if matches!(api, GetClassName) {
                    let n = self.pop()?;
                    (self.ptr()?, n)
                } else {
                    (self.ptr()?, self.pop()?)
                };
                let id = self.pop()?;
                let name = if matches!(api, GetTextFace) {
                    String::from("Courier")
                } else if id == 1 {
                    self.user.class.clone()
                } else if self.user.is_edit(id) {
                    String::from("EDIT")
                } else if let Some(c) = self.user.children.get(id.wrapping_sub(0x400) as usize) {
                    self.user
                        .classes
                        .iter()
                        .find(|v| v.0.eq_ignore_ascii_case(&c.class))
                        .map_or_else(|| c.class.clone(), |v| v.0.clone())
                } else {
                    return Ok(0);
                };
                self.copy_label(p, n, &name)
            }
            EnumChildWindows => {
                let (s, o) = self.ptr()?;
                let proc = self.ptr()?;
                let root = self.pop()?;
                for i in 0..self.user.children.len() {
                    let mut parent = self.user.children[i].parent;
                    for _ in 0..64 {
                        if parent == root {
                            break;
                        }
                        let Some(c) = self.user.children.get(parent.wrapping_sub(0x400) as usize)
                        else {
                            break;
                        };
                        parent = c.parent
                    }
                    if parent == root
                        && !self.user.children[i].destroyed
                        && self.invoke_words(proc, &[0x400 + i as u16, s, o], host)? == 0
                    {
                        return Ok(0);
                    }
                }
                Ok(1)
            }
            InSendMessage => Ok(0), // No cross-task synchronous messages
            GetCapture => Ok(self.user.capture),
            GetMessagePos => {
                self.reg[2] = self.user.pointer[1];
                Ok(self.user.pointer[0])
            }
            UnionRect | EqualRect => {
                let b = self.ptr()?;
                let a = self.ptr()?;
                let read = |p| -> Result<[i16; 4]> {
                    Ok([
                        self.read_at(p, 0)? as i16,
                        self.read_at(p, 2)? as i16,
                        self.read_at(p, 4)? as i16,
                        self.read_at(p, 6)? as i16,
                    ])
                };
                let (a, b) = (read(a)?, read(b)?);
                if matches!(api, EqualRect) {
                    return Ok((a == b) as u16);
                }
                let out = self.ptr()?;
                let valid = |r: [i16; 4]| r[0] < r[2] && r[1] < r[3];
                let rect = match (valid(a), valid(b)) {
                    (true, true) => [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ],
                    (true, false) => a,
                    (false, true) => b,
                    _ => [0; 4],
                };
                for (v, x) in self.buffer(out, 8)?.chunks_exact_mut(2).zip(rect) {
                    v.copy_from_slice(&x.to_le_bytes())
                }
                Ok(valid(rect) as u16)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
