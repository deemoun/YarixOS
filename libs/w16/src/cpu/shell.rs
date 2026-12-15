use super::*;
impl Cpu {
    pub(super) fn stage_drop(&mut self, name: &str, bytes: Vec<u8>) -> Option<u16> {
        if !self.user.drops
            || self.user.drop_info.is_some()
            || bytes.len() > 65535
            || self.drive.files.len() >= 16
            || self.drive.files.values().map(Vec::len).sum::<usize>() + bytes.len()
                > 3 * 1024 * 1024
        {
            return None;
        }
        let ext = name
            .rsplit_once('.')
            .map(|v| v.1)
            .filter(|s| (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            .unwrap_or("DAT")
            .to_ascii_uppercase();
        for _ in 0..17 {
            self.user.drop_seq = self.user.drop_seq.wrapping_add(1) & 0xfff;
            let handle = 0x6000 + self.user.drop_seq;
            let key = alloc::format!("DROP{:04X}.{ext}", self.user.drop_seq);
            if self.drive.files.contains_key(&key) {
                continue;
            }
            self.user.drop_info = Some((handle, alloc::format!("C:\\{key}"), self.user.pointer));
            self.drive.files.insert(key, bytes);
            return Some(handle);
        }
        None
    }
    fn shell_string(&mut self, p: (u16, u16), cap: usize, s: &str) -> Result<u16> {
        if cap == 0 || p == (0, 0) {
            return Ok(s.len() as u16);
        }
        let n = s.len().min(cap - 1);
        let out = self.buffer(p, n + 1)?;
        out[..n].copy_from_slice(&s.as_bytes()[..n]);
        out[n] = 0;
        Ok(n as u16)
    }
    pub(super) fn shell_call(&mut self, api: Api, host: &impl Host) -> Result<u16> {
        use Api::*;
        self.reg[2] = 0;
        match api {
            DragFinish => {
                let h = self.pop()?;
                if self.user.drop_info.as_ref().is_some_and(|d| d.0 == h) {
                    self.user.drop_info = None
                }
                Ok(0)
            }
            DragQueryPoint => {
                let p = self.ptr()?;
                let h = self.pop()?;
                let Some((_, _, [x, y])) =
                    self.user.drop_info.as_ref().filter(|d| d.0 == h).cloned()
                else {
                    return Ok(0);
                };
                let b = self.buffer(p, 4)?;
                b[..2].copy_from_slice(&x.to_le_bytes());
                b[2..].copy_from_slice(&y.to_le_bytes());
                Ok(1)
            }
            DragQueryFile => {
                let cap = self.pop()?;
                let p = self.ptr()?;
                let i = self.pop()?;
                let h = self.pop()?;
                let Some((_, name, _)) = self.user.drop_info.as_ref().filter(|d| d.0 == h).cloned()
                else {
                    return Ok(0);
                };
                match i {
                    65535 => Ok(1),
                    0 => self.shell_string(p, cap as usize, &name),
                    _ => Ok(0),
                }
            }
            VerLanguageName => {
                let cap = self.pop()?;
                let p = self.ptr()?;
                let lang = self.pop()?;
                self.shell_string(
                    p,
                    cap as usize,
                    match lang {
                        0x409 => "English (United States)",
                        0x809 => "English (United Kingdom)",
                        0x407 => "German (Germany)",
                        0x40c => "French (France)",
                        0x419 => "Russian",
                        _ => "Language Neutral",
                    },
                )
            }
            VerQueryValue => {
                let size = self.ptr()?;
                let dest = self.ptr()?;
                let path = self.ptr()?;
                let block = self.ptr()?;
                let data = self
                    .seg(block.0)?
                    .bytes
                    .get(block.1 as usize..)
                    .ok_or(Error::Address)?;
                let Some(v) = version::query(data, self.string(path)?) else {
                    return Ok(0);
                };
                let len = v.len() as u16;
                let Some(off) = block
                    .1
                    .checked_add((v.as_ptr() as usize - data.as_ptr() as usize) as u16)
                else {
                    return Ok(0);
                };
                let buf = self.buffer(dest, 4)?;
                buf[..2].copy_from_slice(&off.to_le_bytes());
                buf[2..].copy_from_slice(&block.0.to_le_bytes());
                self.buffer(size, 2)?.copy_from_slice(&len.to_le_bytes());
                Ok(1)
            }
            GetFileVersionInfoSize | GetFileVersionInfo => {
                let size = matches!(api, GetFileVersionInfoSize);
                let dest = self.ptr()?;
                let cap = if size {
                    if dest != (0, 0) {
                        self.buffer(dest, 4)?.fill(0)
                    }
                    0
                } else {
                    let (hi, lo) = self.ptr()?;
                    self.ptr()?;
                    ((hi as usize) << 16) | lo as usize
                };
                let p = self.ptr()?;
                let path = self.string(p)?;
                let data = if path.eq_ignore_ascii_case(r"C:\APP.EXE")
                    || path.eq_ignore_ascii_case("APP.EXE")
                    || path.eq_ignore_ascii_case(host.image_name())
                {
                    self.image
                        .strings
                        .iter()
                        .find(|r| r.0 == 0x8010)
                        .map(|r| r.2.as_slice())
                } else {
                    self.drive
                        .path(path)
                        .and_then(|key| self.drive.files.get(&key))
                        .and_then(|f| version::resource(f))
                };
                let Some(data) = data else { return Ok(0) };
                if version::query(data, "\\").is_none() {
                    return Ok(0);
                }
                let n = word(data, 0)?;
                if size {
                    return Ok(n);
                }
                if cap < n as usize {
                    return Ok(0);
                }
                let bytes = data[..n as usize].to_vec();
                self.buffer(dest, bytes.len())?.copy_from_slice(&bytes);
                Ok(1)
            }
            _ => unreachable!(),
        }
    }
}
