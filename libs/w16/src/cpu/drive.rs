//! Session-private C: root. Guest names never become native paths.
//! NOTE.TXT is reserved for an explicit document grant.
use super::*;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
};
#[derive(Default)]
pub(super) struct Drive {
    pub(super) vectors: BTreeMap<u8, (u16, u16)>,
    dirs: BTreeSet<String>,
    pub(super) cwd: String,
    pub(super) files: BTreeMap<String, Vec<u8>>,
    active: Option<(String, usize, bool)>,
}
impl Drive {
    pub(super) fn is_open(&self, key: &str) -> bool {
        self.active.as_ref().is_some_and(|(name, _, _)| name == key)
    }
    pub fn open(&mut self, path: &str, create: bool, host: &mut impl Host) -> bool {
        if self.active.is_some() {
            return false;
        }
        let Some(path) = self.path(path) else {
            return false;
        };
        if path.is_empty() || self.directory(&path) || !self.parent_exists(&path) {
            return false;
        }
        let path = path.as_str();
        if path == "NOTE.TXT" {
            if !host.open_document(path, create) {
                return false;
            }
        } else if create {
            if self.files.len() >= 16 && !self.files.contains_key(path) {
                return false;
            }
            self.files.insert(path.into(), Vec::new());
        } else if !self.files.contains_key(path) {
            return false;
        }
        self.active = Some((path.into(), 0, create));
        true
    }
    pub fn close(&mut self, host: &mut impl Host) -> bool {
        self.active
            .take()
            .is_some_and(|(name, _, _)| name != "NOTE.TXT" || host.close_document())
    }
    pub fn seek(&mut self, delta: i32, origin: u16, host: &mut impl Host) -> Option<u32> {
        let (name, pos, _) = self.active.as_mut()?;
        if name == "NOTE.TXT" {
            return host.seek_document(delta, origin);
        }
        let base = match origin {
            0 => 0,
            1 => *pos,
            2 => self.files.get(name)?.len(),
            _ => return None,
        };
        let p = base as i64 + delta as i64;
        let max = if name.starts_with("TEMP\\") {
            2 * 1024 * 1024
        } else {
            65535
        };
        if !(0..=max).contains(&p) {
            return None;
        }
        *pos = p as usize;
        Some(p as u32)
    }
    pub fn write(&mut self, src: &[u8], host: &mut impl Host) -> Option<usize> {
        let (name, pos, write) = self.active.as_mut()?;
        if !*write {
            return None;
        }
        if name == "NOTE.TXT" {
            return host.write_document(src);
        }
        let end = *pos + src.len();
        let limit = if name.starts_with("TEMP\\") {
            2 * 1024 * 1024
        } else {
            65535
        };
        if end > limit
            || self
                .files
                .iter()
                .filter(|(k, _)| *k != name)
                .map(|(_, v)| v.len())
                .sum::<usize>()
                + end
                > 3 * 1024 * 1024
        {
            return None;
        }
        let file = self.files.get_mut(name)?;
        if src.is_empty() || file.len() < end {
            file.resize(end, 0)
        }
        file[*pos..end].copy_from_slice(src);
        *pos = end;
        Some(src.len())
    }
    pub fn read(&mut self, n: usize, host: &mut impl Host) -> Option<Vec<u8>> {
        let (name, pos, _) = self.active.as_mut()?;
        if name == "NOTE.TXT" {
            let mut out = vec![0; n];
            let size = host.read_document(&mut out)?;
            out.truncate(size);
            return Some(out);
        }
        let file = self.files.get(name)?;
        let src = file.get(*pos..).unwrap_or_default();
        let len = n.min(src.len());
        *pos += len;
        Some(src[..len].to_vec())
    }
}

impl Drive {
    // All names below are virtual DOS paths. Never join them onto host paths.
    pub(super) fn path(&self, input: &str) -> Option<String> {
        if input.is_empty() || input.len() > 127 {
            return None;
        }
        let s = input.to_ascii_uppercase().replace('/', "\\");
        let rest = s.strip_prefix("C:").unwrap_or(&s);
        if rest.starts_with(r"\\") {
            return None;
        }
        let mut path = if rest.starts_with('\\') {
            String::new()
        } else {
            self.cwd.clone()
        };
        for part in rest.split('\\') {
            match part {
                "" | "." => continue,
                ".." => {
                    if path.is_empty() {
                        return None;
                    }
                    path.truncate(path.rfind('\\').unwrap_or(0));
                    continue;
                }
                _ => {}
            }
            if part.len() > 64
                || part.starts_with('.')
                || part.ends_with([' ', '.'])
                || !part
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || b"._- ".contains(&x))
            {
                return None;
            }
            if !path.is_empty() {
                path.push('\\');
            }
            path.push_str(part);
        }
        (path.len() <= 123).then_some(path)
    }
    pub(super) fn directory(&self, path: &str) -> bool {
        matches!(path, "" | "SYSTEM" | "TEMP") || self.dirs.contains(path)
    }
    fn parent_exists(&self, path: &str) -> bool {
        path.rsplit_once('\\')
            .is_none_or(|(dir, _)| self.directory(dir))
    }
    pub(super) fn change(&mut self, path: &str, op: Api) -> bool {
        let Some(p) = self.path(path) else {
            return false;
        };
        if matches!(op, Api::SetCurrentDirectory) {
            if !self.directory(&p) {
                return false;
            }
            self.cwd = p;
            return true;
        }
        if matches!(op, Api::CreateDirectory) {
            return self.dirs.len() < 32
                && p != "NOTE.TXT"
                && !self.directory(&p)
                && !self.files.contains_key(&p)
                && self.parent_exists(&p)
                && self.dirs.insert(p);
        }
        let prefix = format!("{p}\\");
        if self.cwd == p
            || self
                .dirs
                .iter()
                .chain(self.files.keys())
                .any(|name| name.starts_with(&prefix))
        {
            return false;
        }
        self.dirs.remove(&p)
    }
    fn ini(&self, path: &str, section: &str, key: &str) -> Option<&str> {
        let mut active = false;
        for line in core::str::from_utf8(self.files.get(path)?)
            .ok()?
            .lines()
            .map(str::trim)
        {
            if let Some(s) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                active = s.trim().eq_ignore_ascii_case(section);
            } else if active
                && let Some((k, v)) = line.split_once('=')
                && k.trim().eq_ignore_ascii_case(key)
            {
                return Some(v.trim());
            }
        }
        None
    }
    fn update_ini(
        &mut self,
        path: String,
        section: &str,
        key: Option<&str>,
        value: Option<&str>,
    ) -> bool {
        if !self.parent_exists(&path)
            || self.directory(&path)
            || path == "NOTE.TXT"
            || self.active.as_ref().is_some_and(|a| a.0 == path)
            || (self.files.len() >= 16 && !self.files.contains_key(&path))
            || section.is_empty()
            || section.contains(['[', ']', '\n', '\r'])
            || key.is_some_and(|k| k.is_empty() || k.contains(['=', '\n', '\r', '[']))
            || value.is_some_and(|v| v.contains(['\n', '\r']))
        {
            return false;
        }
        let Ok(old) = core::str::from_utf8(self.files.get(&path).map_or(&[][..], Vec::as_slice))
        else {
            return false;
        };
        let mut new = String::new();
        let mut active = false;
        let mut inserted = false;
        for line in old.lines() {
            if let Some(s) = line
                .trim()
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
            {
                active = s.trim().eq_ignore_ascii_case(section);
                if active
                    && let (Some(k), Some(v)) = (key, value)
                    && !inserted
                {
                    new.push_str(&format!("{line}\r\n{k}={v}\r\n"));
                    inserted = true;
                    continue;
                }
            }
            if active
                && key.is_none_or(|k| {
                    line.split_once('=')
                        .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(k))
                })
            {
                continue;
            }
            new.push_str(line);
            new.push_str("\r\n");
        }
        if !inserted && let (Some(k), Some(v)) = (key, value) {
            new.push_str(&format!("[{section}]\r\n{k}={v}\r\n"));
        }
        if new.len() > 65535 {
            return false;
        }
        self.files.insert(path, new.into_bytes());
        true
    }
}
impl Cpu {
    pub(super) fn put_string(&mut self, p: (u16, u16), cap: usize, s: &str) -> Result<u16> {
        if cap == 0 {
            return Ok(0);
        }
        let n = s.len().min(cap - 1);
        let buf = self.buffer(p, n + 1)?;
        buf[..n].copy_from_slice(&s.as_bytes()[..n]);
        buf[n] = 0;
        Ok(n as u16)
    }
    pub(super) fn directory_call(&mut self, op: Api) -> Result<u16> {
        use Api::*;
        match op {
            GetDriveType => Ok(if self.pop()? == 2 { 3 } else { 0 }),
            CreateDirectory | RemoveDirectory | SetCurrentDirectory => {
                if matches!(op, CreateDirectory) {
                    self.ptr()?;
                }
                let p = self.ptr()?;
                let path = String::from(self.string(p)?);
                Ok(self.drive.change(&path, op) as u16)
            }
            _ => {
                let (out, cap, path) = if matches!(op, GetCurrentDirectory) {
                    let out = self.ptr()?;
                    let (hi, lo) = self.ptr()?;
                    self.reg[2] = 0;
                    (
                        out,
                        (hi as usize) << 16 | lo as usize,
                        format!("C:\\{}", self.drive.cwd),
                    )
                } else {
                    let size = self.pop()?;
                    let out = self.ptr()?;
                    (
                        out,
                        size as usize,
                        String::from(if matches!(op, GetSystemDirectory) {
                            r"C:\SYSTEM"
                        } else {
                            r"C:\"
                        }),
                    )
                };
                if cap <= path.len() {
                    return Ok(path.len() as u16 + 1);
                }
                self.put_string(out, cap, &path)
            }
        }
    }
    pub(super) fn profile(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        let private = matches!(
            op,
            GetPrivateProfileString | GetPrivateProfileInt | WritePrivateProfileString
        );
        let path = if private {
            let p = self.ptr()?;
            if p == (0, 0) {
                None
            } else {
                self.drive.path(self.string(p)?)
            }
        } else {
            Some("WIN.INI".into())
        };
        let write = matches!(op, WriteProfileString | WritePrivateProfileString);
        let number = matches!(op, GetProfileInt | GetPrivateProfileInt);
        let cap = if !write && !number {
            self.pop()? as usize
        } else {
            0
        };
        let out = if !write && !number {
            self.ptr()?
        } else {
            (0, 0)
        };
        let default = if number { self.pop()? } else { 0 };
        let val = if number { (0, 0) } else { self.ptr()? };
        let k = self.ptr()?;
        let sec = self.ptr()?;
        let section = if sec == (0, 0) {
            String::new()
        } else {
            String::from(self.string(sec)?)
        };
        let key = if k == (0, 0) {
            None
        } else {
            Some(String::from(self.string(k)?))
        };
        let value = if val == (0, 0) {
            None
        } else {
            Some(String::from(self.string(val)?))
        };
        if !write && !number && host.audio_available() {
            let device = match path.as_deref() {
                Some("SYSTEM.INI") if section.eq_ignore_ascii_case("MCI") => {
                    Some(("WaveAudio", "mciwave.drv"))
                }
                Some("WIN.INI") if section.eq_ignore_ascii_case("MCI Extensions") => {
                    Some(("wav", "WaveAudio"))
                }
                _ => None,
            };
            if let Some((name, driver)) = device {
                if let Some(k) = &key {
                    if k.eq_ignore_ascii_case(name) {
                        return self.put_string(out, cap, driver);
                    }
                } else {
                    if cap < 2 {
                        return self.put_string(out, cap, "");
                    }
                    let n = self.put_string(out, cap - 1, name)?;
                    self.buffer(out, n as usize + 2)?[n as usize + 1] = 0;
                    return Ok(if n as usize == name.len() { n + 1 } else { n });
                }
            }
        }
        if write {
            return Ok(path.is_some_and(|p| {
                self.drive
                    .update_ini(p, &section, key.as_deref(), value.as_deref())
            }) as u16);
        }
        let found = path
            .as_ref()
            .and_then(|p| self.drive.ini(p, &section, key.as_deref()?));
        if number {
            return Ok(found
                .and_then(|s| s.parse::<i32>().ok())
                .map_or(default, |n| n as u16));
        }
        let text = String::from(found.or(value.as_deref()).unwrap_or_default());
        self.put_string(out, cap, &text)
    }
    pub(super) fn legacy_open(&mut self, host: &mut impl Host) -> Result<u16> {
        let mode = self.pop()?;
        let of = self.ptr()?;
        let p = self.ptr()?;
        let path = if mode & 0x8000 != 0 {
            let buf = self.buffer(of, 136)?;
            let n = buf[8..].iter().position(|&c| c == 0).ok_or(Error::Format)?;
            String::from_utf8_lossy(&buf[8..8 + n]).into_owned()
        } else {
            String::from(self.string(p)?)
        };
        let Some(name) = self.drive.path(&path) else {
            return Ok(65535);
        };
        let full = format!("C:\\{name}");
        let buf = self.buffer(of, 136)?;
        buf.fill(0);
        buf[0] = 136;
        buf[1] = 1;
        buf[8..8 + full.len()].copy_from_slice(full.as_bytes());
        let ok = if mode & 0x100 != 0 {
            return Ok(0);
        } else if mode & 0x200 != 0 {
            name != "NOTE.TXT"
                && self.drive.active.as_ref().is_none_or(|a| a.0 != name)
                && self.drive.files.remove(&name).is_some()
        } else if mode & 0x1000 == 0 && mode & 3 != 0 {
            if name == "NOTE.TXT" || mode & 3 == 3 || !self.drive.open(&full, false, host) {
                false
            } else if let Some(active) = self.drive.active.as_mut() {
                active.2 = true;
                true
            } else {
                false
            }
        } else {
            self.drive.open(&full, mode & 0x1000 != 0, host)
        };
        if !ok {
            self.buffer(of, 136)?[2] = 2;
            return Ok(65535);
        }
        if mode & 0x4000 != 0 && mode & 0x200 == 0 {
            self.drive.close(host);
        }
        Ok(5)
    }
}
