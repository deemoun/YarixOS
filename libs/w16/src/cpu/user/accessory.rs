//! Guest-local associations, shell, common controls and task notifications.
use super::*;
use Api::*;
use alloc::{collections::BTreeMap, format};
#[derive(Default)]
pub(in crate::cpu) struct Tools {
    pub(in crate::cpu) keys: BTreeMap<String, String>,
    handles: BTreeMap<u32, String>,
    environment: u16,
    listener: Option<(Ptr, u16)>,
}
impl Tools {
    /// Read only the legacy default string syntax. Never run commands,
    /// process deletes or write to any native registry.
    pub(in crate::cpu) fn import_classes(&mut self, bytes: &[u8]) {
        if bytes.len() > 65536 {
            return;
        }
        let text = clipboard::decode(bytes);
        let mut lines = text.lines();
        if lines.next() != Some("REGEDIT") {
            return;
        }
        for line in lines {
            let Some(item) = line.strip_prefix("HKEY_CLASSES_ROOT\\") else {
                continue;
            };
            let (name, value) = item.split_once('=').unwrap_or((item, ""));
            let name = name.trim();
            let value = value.trim();
            if !name.is_empty() && name.len() <= 255 && value.len() <= 1024 && self.keys.len() < 128
            {
                self.keys.insert(name.to_ascii_uppercase(), value.into());
            }
        }
    }

    fn key(&self, h: u32) -> Option<String> {
        if matches!(h, 1 | 0x80000000) {
            Some(String::new())
        } else {
            self.handles.get(&h).cloned()
        }
    }
    fn association(&self, path: &str) -> Option<String> {
        let (base, ext) = path.rsplit_once('.')?;
        if base.is_empty() {
            return None;
        }
        let ext = ext.to_ascii_uppercase();
        if ext == "EXE" {
            return Some(path.into());
        }
        if let Some(class) = self.keys.get(&format!(".{ext}"))
            && let Some(command) = self.keys.get(&format!(
                "{}\\SHELL\\OPEN\\COMMAND",
                class.to_ascii_uppercase()
            ))
        {
            return command.split_whitespace().next().map(String::from);
        }
        Some(
            match ext.as_str() {
                "TXT" => "NOTEPAD.EXE",
                "WRI" => "WRITE.EXE",
                "BMP" => "PBRUSH.EXE",
                "WAV" => "MPLAYER.EXE",
                "CRD" => "CARDFILE.EXE",
                "HLP" => "WINHELP.EXE",
                _ => return None,
            }
            .into(),
        )
    }
}
impl Cpu {
    fn registry(&mut self, op: Api) -> Result<u16> {
        let mut value = None;
        let (out, cap) = match op {
            RegOpenKey | RegCreateKey => (self.ptr()?, (0, 0)),
            RegQueryValue => {
                let n = self.ptr()?;
                (self.ptr()?, n)
            }
            RegSetValue => {
                self.ptr()?;
                let data = self.ptr()?;
                let kind = self.dword_arg()?;
                value = Some((data, kind));
                ((0, 0), (0, 0))
            }
            RegEnumKey => {
                let n = self.dword_arg()? as usize;
                let p = self.ptr()?;
                let i = self.dword_arg()? as usize;
                let h = self.dword_arg()?;
                let Some(mut base) = self.user.tools.key(h) else {
                    return Ok(2);
                };
                if !base.is_empty() {
                    base.push('\\')
                }
                let names: alloc::collections::BTreeSet<_> = self
                    .user
                    .tools
                    .keys
                    .keys()
                    .filter_map(|s| s.strip_prefix(&base)?.split('\\').next())
                    .filter(|s| !s.is_empty())
                    .collect();
                let Some(v) = names.iter().nth(i).map(|s| String::from(*s)) else {
                    return Ok(259);
                };
                if v.len() >= n {
                    return Ok(7);
                }
                self.put_string(p, n, &v)?;
                return Ok(0);
            }
            RegCloseKey => {
                let h = self.dword_arg()?;
                return Ok(
                    if matches!(h, 1 | 0x80000000) || self.user.tools.handles.remove(&h).is_some() {
                        0
                    } else {
                        2
                    },
                );
            }
            _ => ((0, 0), (0, 0)),
        };
        let sub = self.ptr()?;
        let h = self.dword_arg()?;
        let Some(mut key) = self.user.tools.key(h) else {
            return Ok(2);
        };
        let path = self.optional_text(sub)?.to_ascii_uppercase();
        let path = path.trim_matches('\\');
        if !path.is_empty() {
            if !key.is_empty() {
                key.push('\\')
            }
            key.push_str(path)
        }
        if key.len() > 255 {
            return Ok(2);
        }
        let tools = &mut self.user.tools;
        if matches!(op, RegDeleteKey) {
            if key.is_empty() {
                return Ok(5);
            }
            let prefix = format!("{key}\\");
            let n = tools.keys.len();
            tools
                .keys
                .retain(|k, _| k != &key && !k.starts_with(&prefix));
            tools
                .handles
                .retain(|_, k| k != &key && !k.starts_with(&prefix));
            return Ok(if n == tools.keys.len() { 2 } else { 0 });
        }
        if matches!(op, RegCreateKey | RegSetValue) {
            if tools.keys.len() >= 128 && !tools.keys.contains_key(&key) {
                return Ok(1);
            }
            if let Some((p, kind)) = value {
                if kind != 1 {
                    return Ok(7);
                }
                let text = self.optional_text(p)?;
                if text.len() > 1024 {
                    return Ok(7);
                }
                self.user.tools.keys.insert(key, text);
                return Ok(0);
            }
            tools.keys.entry(key.clone()).or_default();
        }
        if matches!(op, RegQueryValue) {
            let Some(v) = tools.keys.get(&key).cloned() else {
                return Ok(2);
            };
            let n = self.read32(cap, 0)? as usize;
            self.store32(cap, v.len() as u32 + 1)?;
            if out != (0, 0) {
                if n <= v.len() {
                    return Ok(7);
                }
                self.put_string(out, n, &v)?;
            }
            return Ok(0);
        }
        if !key.is_empty()
            && !tools.keys.contains_key(&key)
            && !tools
                .keys
                .keys()
                .any(|k| k.strip_prefix(&key).is_some_and(|s| s.starts_with('\\')))
        {
            return Ok(2);
        }
        let Some(id) = (0x1000..0x1080).find(|n| !tools.handles.contains_key(n)) else {
            return Ok(1);
        };
        self.store32(out, id)?;
        self.user.tools.handles.insert(id, key);
        Ok(0)
    }
    pub(in crate::cpu) fn debug_notice(&mut self, p: Ptr, host: &mut impl Host) -> Result<()> {
        if self.depth == 0
            && let Some((proc, flags)) = self.user.tools.listener
            && flags & 1 != 0
        {
            self.invoke_words(proc, &[12, p.0, p.1], host)?;
        }
        Ok(())
    }
    pub(super) fn accessory(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        self.reg[2] = 0;
        match op {
            RegCloseKey | RegCreateKey | RegDeleteKey | RegOpenKey | RegQueryValue
            | RegSetValue | RegEnumKey => self.registry(op),
            FindExecutable => {
                let out = self.ptr()?;
                self.ptr()?;
                let path = self.ptr()?;
                let Some(app) = self.user.tools.association(self.string(path)?) else {
                    return Ok(31);
                };
                if app.len() > 127 {
                    return Ok(2);
                }
                self.put_string(out, 128, &app)?;
                Ok(33)
            }
            FindEnvironmentString => {
                let p = self.ptr()?;
                let key = self.string(p)?.trim_end_matches('=').to_ascii_uppercase();
                let value = match key.as_str() {
                    "TEMP" | "TMP" => r"C:\TEMP",
                    "PATH" | "WINDIR" => "C:\\",
                    _ => return Ok(0),
                };
                if self.user.tools.environment == 0 {
                    self.user.tools.environment = self.guest_block(32)?;
                }
                let h = self.user.tools.environment;
                if h == 0 {
                    return Ok(0);
                }
                self.put_string((h, 0), 32, value)?;
                self.reg[2] = h;
                Ok(0)
            }
            ExtractIcon | ExtractAssociatedIcon | InternalExtractIcon => {
                let count = if matches!(op, InternalExtractIcon) {
                    self.pop()?.min(64)
                } else {
                    1
                };
                let index = if matches!(op, ExtractAssociatedIcon) {
                    let p = self.ptr()?;
                    if p == (0, 0) { 0 } else { self.read_at(p, 0)? }
                } else {
                    self.pop()?
                };
                let path = self.ptr()?;
                self.pop()?;
                let file = self.optional_text(path)?;
                let name = if matches!(op, ExtractAssociatedIcon) {
                    self.user.tools.association(&file).unwrap_or(file)
                } else {
                    file
                };
                let local = name
                    .rsplit(['\\', '/'])
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case(host.image_name()));
                let groups: Vec<_> = if local {
                    self.image
                        .strings
                        .iter()
                        .filter(|r| r.0 == 0x800e)
                        .map(|r| r.1)
                        .collect()
                } else {
                    Vec::new()
                };
                let other = self.drive.path(&name).filter(|_| !local).and_then(|k| {
                    self.drive
                        .files
                        .get(&k)
                        .or_else(|| self.drive.package.get(&k))
                });
                let offsets = other
                    .and_then(|b| {
                        crate::icon::groups(b)
                            .filter(|g| !g.is_empty())
                            .or_else(|| crate::icon::icon_offset(b).map(|p| vec![p]))
                    })
                    .unwrap_or_default();
                let n = groups.len() + offsets.len();
                let external: Vec<_> = offsets
                    .iter()
                    .skip(index as usize)
                    .take(count as usize)
                    .map(|&off| other?.get(off..off.checked_add(744)?).map(|s| s.to_vec()))
                    .collect();
                if index == 65535 && !matches!(op, InternalExtractIcon) {
                    return Ok(n as u16);
                }
                if n == 0 || count == 0 {
                    return Ok(0);
                }
                let mut icons = Vec::new();
                if index == 65535 {
                    icons.push(n as u16)
                } else {
                    for i in index as usize..n.min(index as usize + count as usize) {
                        let bytes = if let Some(id) = groups.get(i) {
                            self.icon_bytes(*id)
                        } else {
                            external.get(i - index as usize).and_then(Option::as_deref)
                        };
                        if let Some(b) = bytes.filter(|b| crate::icon::decode_icon(b).is_some()) {
                            let data = b[..744].to_vec();
                            icons.push(self.add_icon(data));
                        }
                    }
                }
                if !matches!(op, InternalExtractIcon) {
                    return Ok(icons.first().copied().unwrap_or(0));
                }
                if icons.is_empty() {
                    return Ok(0);
                }
                let h = self.guest_block(2 * count as usize)?;
                if h != 0 {
                    for (i, v) in icons.iter().enumerate() {
                        self.buffer((h, i as u16 * 2), 2)?
                            .copy_from_slice(&v.to_le_bytes())
                    }
                }
                Ok(h)
            }
            GetKeyNameText => {
                let n = self.pop()?;
                let out = self.ptr()?;
                let (scan, _) = self.ptr()?;
                let key = match scan & 255 {
                    1 => "Esc",
                    14 => "Backspace",
                    15 => "Tab",
                    28 => "Enter",
                    29 => "Ctrl",
                    42 | 54 => "Shift",
                    56 => "Alt",
                    57 => "Space",
                    58 => "Caps Lock",
                    69 => "Num Lock",
                    70 => "Scroll Lock",
                    71 => "Home",
                    72 => "Up",
                    73 => "Page Up",
                    75 => "Left",
                    77 => "Right",
                    79 => "End",
                    80 => "Down",
                    81 => "Page Down",
                    82 => "Insert",
                    83 => "Delete",
                    87 => "F11",
                    88 => "F12",
                    k @ 59..=68 => return self.copy_label(out, n, &format!("F{}", k - 58)),
                    k => {
                        for (base, row) in [
                            (2, "1234567890-="),
                            (16, "QWERTYUIOP[]"),
                            (30, "ASDFGHJKL;'\u{60}"),
                            (44, "ZXCVBNM,./"),
                        ] {
                            let i = k.wrapping_sub(base) as usize;
                            if let Some(s) = row.get(i..i + 1) {
                                return self.copy_label(out, n, s);
                            }
                        }
                        ""
                    }
                };
                self.copy_label(out, n, key)
            }
            ChooseColor => {
                let p = self.ptr()?;
                if self.read32(p, 0)? < 32 {
                    return Ok(0);
                }
                let colors = [
                    ("Black", 0),
                    ("White", 0xffffff),
                    ("Red", 255),
                    ("Green", 0xff00),
                    ("Blue", 0xff0000),
                    ("Yellow", 0xffff),
                    ("Cyan", 0xffff00),
                    ("Magenta", 0xff00ff),
                    ("Gray", 0x808080),
                ];
                let labels: Vec<_> = colors.iter().map(|&(s, _)| (0, String::from(s))).collect();
                let mut dialog = Template::popup(&labels);
                dialog.title = "Choose color".into();
                let id = host.modal(&mut dialog)?;
                let Some(&(_, rgb)) = colors.get(id.wrapping_sub(100) as usize) else {
                    return Ok(0);
                };
                self.buffer(p, 12)?[8..12].copy_from_slice(&u32::to_le_bytes(rgb));
                Ok(1)
            }
            NotifyRegister => {
                let flags = self.pop()?;
                let proc = self.ptr()?;
                let task = self.pop()?;
                if task > 1
                    || self.user.tools.listener.is_some()
                    || self.seg(proc.0).is_err()
                    || self.seg(proc.0)?.data
                    || proc.1 as usize >= self.seg(proc.0)?.bytes.len()
                {
                    return Ok(0);
                }
                self.user.tools.listener = Some((proc, flags));
                Ok(1)
            }
            NotifyUnregister => {
                let task = self.pop()?;
                Ok((task <= 1 && self.user.tools.listener.take().is_some()) as u16)
            }
            CreateMappedBitmap => {
                let count = self.pop()?;
                let colors = self.ptr()?;
                self.pop()?;
                let id = self.pop()?;
                let instance = self.pop()?;
                if count > 256 {
                    return Ok(0);
                }
                let mut map = Vec::new();
                if colors != (0, 0) {
                    for j in 0..count as usize {
                        let rgb = |v: u32| v.swap_bytes() >> 8;
                        map.push((
                            rgb(self.read32(colors, j * 8)?),
                            rgb(self.read32(colors, j * 8 + 4)?),
                        ))
                    }
                } else {
                    map.extend([(0x0000ff, 0x000080), (0xff00ff, 0xc0c0c0)])
                }
                self.push(instance)?;
                self.push(0)?;
                self.push(id)?;
                let h = self.visual(LoadBitmap, host)?;
                if let Some(Some((_, pixels))) =
                    self.graphics.bitmaps.get_mut(h.wrapping_sub(600) as usize)
                {
                    for pixel in pixels {
                        if let Some(pair) = map.iter().find(|p| p.0 == *pixel) {
                            *pixel = pair.1
                        }
                    }
                }
                Ok(h)
            }
            MenuHelp => {
                let ids = self.ptr()?;
                let status = self.pop()?;
                let instance = self.pop()?;
                self.pop()?;
                let (menu, flags) = self.ptr()?;
                let item = self.pop()?;
                let msg = self.pop()?;
                if msg != 0x11f {
                    return Ok(0);
                }
                let Some(child) = self.user.children.get(status.wrapping_sub(0x400) as usize)
                else {
                    return Ok(0);
                };
                if child.destroyed {
                    return Ok(0);
                }
                let mut text = String::new();
                if !(menu == 0 && flags == 65535) && ids != (0, 0) {
                    let id = self
                        .read_at(ids, if flags & 16 != 0 { 2 } else { 0 })?
                        .wrapping_add(item);
                    let h = self.guest_block(256)?;
                    if h != 0 {
                        for v in [instance, id, h, 0, 256] {
                            self.push(v)?
                        }
                        let n = self.user_call(LoadString, host)?;
                        text = clipboard::decode(self.bytes_at((h, 0), n as usize)?);
                        self.free_block(h)?;
                    }
                }
                self.user.children[(status - 0x400) as usize].title = text;
                self.paint_child(status);
                Ok(1)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
