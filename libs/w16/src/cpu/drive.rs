//! Application-private C: root. Guest names never become native paths.
//! NOTE.TXT is reserved for an explicit document grant.
use super::*;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
};
#[derive(Default)]
pub(super) struct Drive {
    pub(super) registered: bool,
    dirty: bool,
    pub(super) media_descriptor: Option<u16>,
    pub(super) last_error: u16,
    pub(super) dta: Option<(u16, u16)>,
    matches: Vec<(String, u8, u32)>,
    pub(super) vectors: BTreeMap<u8, (u16, u16)>,
    dirs: BTreeSet<String>,
    pub(super) install_dir: Option<String>,
    pub(super) cwd: String,
    pub(super) files: BTreeMap<String, Vec<u8>>,
    pub(super) package: BTreeMap<String, Vec<u8>>,
    hidden: BTreeSet<String>,
    aliases: BTreeMap<u16, u16>,
    parked: BTreeMap<u16, (String, usize, bool)>,
    pub(super) handle: u16,
    active: Option<(String, usize, bool)>,
}
impl Drive {
    pub(super) fn checkpoint(&mut self, host: &mut impl Host) -> Result<()> {
        if self.dirty && (self.registered || self.install_dir.is_some()) {
            host.save_drive(self.snapshot())?;
            self.dirty = false;
        }
        Ok(())
    }

    fn scratch(path: &str) -> bool {
        path == "TEMP" || path.starts_with("TEMP\\") || path == "NOTE.TXT"
    }

    pub(super) fn mount(
        &mut self,
        dir: String,
        files: BTreeMap<String, Vec<u8>>,
        entries: Vec<(String, Vec<u8>)>,
    ) {
        for (relative, bytes) in entries {
            if !relative.split('/').all(crate::package::leaf) {
                continue;
            }
            let key = format!(
                "{}\\{}",
                dir,
                relative.to_ascii_uppercase().replace('/', "\\")
            );
            if key.len() > 123 {
                continue;
            }
            for (i, _) in key.match_indices('\\') {
                self.dirs.insert(key[..i].into());
            }
            if files.contains_key(&key) {
                self.hidden.insert(key);
            } else {
                self.package.insert(key, bytes);
            }
        }
        self.dirs.insert(dir.clone());
        self.install_dir = Some(dir.clone());
        self.cwd = dir;
        self.files = files;
    }

    // DOS reserves 0..4 for devices and the resource stream uses 6.
    fn available_handle(&self) -> Option<u16> {
        (5..=21).find(|&h| {
            h != 6
                && (self.active.is_none() || h != self.handle)
                && !self.parked.contains_key(&h)
                && !self.aliases.contains_key(&h)
        })
    }
    pub(super) fn duplicate(&mut self, h: u16) -> Option<u16> {
        if !self.select(h) {
            return None;
        }
        let copy = self.available_handle()?;
        self.aliases.insert(copy, self.handle);
        Some(copy)
    }
    pub(super) fn select(&mut self, h: u16) -> bool {
        // Give the requested descriptor the live cursor. Other duplicates
        // point to it, so closing either descriptor preserves the stream.
        if let Some(old) = self.aliases.remove(&h) {
            if !self.select(old) {
                return false;
            }
            self.promote(old, h);
            self.aliases.insert(old, h);
            return true;
        }
        if h == self.handle {
            return self.active.is_some();
        }
        let Some(entry) = self.parked.remove(&h) else {
            return false;
        };
        if let Some(old) = self.active.replace(entry) {
            self.parked.insert(self.handle, old);
        }
        self.handle = h;
        true
    }
    pub(super) fn delete(&mut self, path: &str) -> bool {
        if path == "NOTE.TXT" || self.is_open(path) {
            return false;
        }
        if self.package.remove(path).is_some() {
            self.dirty = true;
            self.hidden.insert(path.into());
            return true;
        }
        let removed = self.files.remove(path).is_some();
        self.dirty |= removed && !Self::scratch(path);
        removed
    }
    pub(super) fn rename(&mut self, from: &str, to: String) -> bool {
        if from == "NOTE.TXT"
            || to == "NOTE.TXT"
            || self.is_open(from)
            || self.directory(&to)
            || !self.parent_exists(&to)
            || self.files.contains_key(&to)
            || self.package.contains_key(&to)
        {
            return false;
        }
        if let Some(bytes) = self.files.remove(from) {
            self.dirty |= !Self::scratch(&to) || !Self::scratch(from);
            self.files.insert(to, bytes);
            return true;
        }
        if let Some(bytes) = self.package.get(from)
            && self.files.len() < 256
            && self.files.values().map(Vec::len).sum::<usize>() + bytes.len() <= 8 * 1024 * 1024
        {
            self.dirty = true;
            self.files.insert(to, bytes.clone());
            return self.delete(from);
        }
        false
    }
    // Private overlay, never native paths. Include INI files so moves and deletions survive stale legacy settings.
    pub(super) fn snapshot(&self) -> Vec<u8> {
        let mut out = b"W16D1".to_vec();
        let mut put = |tag: u8, k: &str, v: &[u8]| {
            if Self::scratch(k) {
                return;
            }
            out.extend([tag, k.len() as u8]);
            out.extend((v.len() as u32).to_le_bytes());
            out.extend_from_slice(k.as_bytes());
            out.extend_from_slice(v);
        };
        for k in &self.hidden {
            put(0, k, &[])
        }
        for k in &self.dirs {
            put(1, k, &[])
        }
        for (k, v) in &self.files {
            put(2, k, v)
        }
        out
    }
    pub(super) fn restore(&mut self, raw: &[u8]) -> Option<()> {
        let mut data = raw.strip_prefix(b"W16D1")?;
        let mut entries = Vec::new();
        let mut total = 0;
        while !data.is_empty() {
            let tag = *data.first()?;
            let at = 6 + *data.get(1)? as usize;
            let size = u32::from_le_bytes(data.get(2..6)?.try_into().ok()?) as usize;
            let key = core::str::from_utf8(data.get(6..at)?).ok()?;
            if entries.len() >= 1024
                || key.is_empty()
                || key == "NOTE.TXT"
                || key.starts_with("TEMP\\")
                || self.path(&format!("C:\\{key}")).as_deref() != Some(key)
                || tag > 2
                || tag != 2 && size != 0
                || size > 4194304
            {
                return None;
            }
            total += size;
            if total > 8 * 1024 * 1024 {
                return None;
            }
            entries.push((tag, key, data.get(at..at + size)?));
            data = &data[at + size..];
        }
        self.dirs.clear();
        self.files.clear();
        for (tag, k, v) in entries {
            match tag {
                0 => {
                    self.package.remove(k);
                    self.hidden.insert(k.into());
                }
                1 => {
                    self.dirs.insert(k.into());
                }
                _ => {
                    self.package.remove(k);
                    self.files.insert(k.into(), v.to_vec());
                }
            }
        }
        Some(())
    }
    pub(super) fn is_open(&self, key: &str) -> bool {
        self.parked.values().any(|a| a.0 == key)
            || self.active.as_ref().is_some_and(|(name, _, _)| name == key)
    }
    pub(super) fn save_private_file(&mut self, path: String, data: &[u8]) -> bool {
        if path.is_empty()
            || path == "NOTE.TXT"
            || self.directory(&path)
            || !self.parent_exists(&path)
            || self.package.contains_key(&path)
            || self.is_open(&path)
            || data.len() > 65535
            || self.files.len() >= 16 && !self.files.contains_key(&path)
            || self
                .files
                .iter()
                .filter(|(k, _)| **k != path)
                .map(|(_, v)| v.len())
                .sum::<usize>()
                + data.len()
                > 8 * 1024 * 1024
        {
            return false;
        }
        self.dirty |= !Self::scratch(&path);
        self.files.insert(path, data.to_vec());
        true
    }
    pub fn open(&mut self, path: &str, create: bool, host: &mut impl Host) -> bool {
        let Some(h) = self.available_handle() else {
            return false;
        };
        let Some(path) = self.path(path) else {
            return false;
        };
        if path.is_empty() || self.directory(&path) || !self.parent_exists(&path) {
            return false;
        }
        let path = path.as_str();
        if self.is_open(path) {
            return false;
        }
        if path == "NOTE.TXT" {
            if !host.open_document(path, create) {
                return false;
            }
        } else if create {
            if self.files.len() >= 256 && !self.files.contains_key(path) {
                return false;
            }
            if self.package.contains_key(path) {
                return false;
            }
            self.dirty |= !Self::scratch(path);
            self.files.insert(path.into(), Vec::new());
        } else if !self.files.contains_key(path) && !self.package.contains_key(path) {
            return false;
        }
        if let Some(old) = self.active.take() {
            self.parked.insert(self.handle, old);
        }
        self.handle = h;
        self.active = Some((path.into(), 0, create));
        true
    }
    fn promote(&mut self, old: u16, new: u16) {
        for target in self.aliases.values_mut() {
            if *target == old {
                *target = new
            }
        }
        self.handle = new;
    }
    pub fn close(&mut self, host: &mut impl Host) -> bool {
        if let Some((&next, _)) = self.aliases.iter().find(|(_, v)| **v == self.handle) {
            self.aliases.remove(&next);
            self.promote(self.handle, next);
            return true;
        }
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
            2 => self
                .files
                .get(name)
                .or_else(|| self.package.get(name))?
                .len(),
            _ => return None,
        };
        let p = base as i64 + delta as i64;
        let max = if let Some(bytes) = self.package.get(name) {
            bytes.len() as i64
        } else if name.starts_with("TEMP\\") {
            2 * 1024 * 1024
        } else if self.registered || self.install_dir.is_some() {
            4194304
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
        } else if self.registered || self.install_dir.is_some() {
            4194304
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
                > 8 * 1024 * 1024
        {
            return None;
        }
        let file = self.files.get_mut(name)?;
        if src.is_empty() || file.len() < end {
            file.resize(end, 0)
        }
        file[*pos..end].copy_from_slice(src);
        self.dirty |= !Self::scratch(name);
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
        let file = self.files.get(name).or_else(|| self.package.get(name))?;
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
                    .all(|x| x.is_ascii_alphanumeric() || b"._- ~".contains(&x))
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
                && !self.package.contains_key(&p)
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
                .chain(self.package.keys())
                .any(|name| name.starts_with(&prefix))
        {
            return false;
        }
        self.dirs.remove(&p)
    }
    fn ini(&self, path: &str, section: &str, key: &str) -> Option<&str> {
        let mut active = false;
        for line in core::str::from_utf8(self.files.get(path).or_else(|| self.package.get(path))?)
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
            || self.is_open(&path)
            || (self.files.keys().filter(|k| k.ends_with(".INI")).count() >= 16
                && !self.files.contains_key(&path))
            || section.is_empty()
            || section.contains(['[', ']', '\n', '\r'])
            || key.is_some_and(|k| k.is_empty() || k.contains(['=', '\n', '\r', '[']))
            || value.is_some_and(|v| v.contains(['\n', '\r']))
        {
            return false;
        }
        let Ok(old) = core::str::from_utf8(
            self.files
                .get(&path)
                .or_else(|| self.package.get(&path))
                .map_or(&[][..], Vec::as_slice),
        ) else {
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
        if self.package.remove(&path).is_some() {
            self.hidden.insert(path.clone());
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
                let raw = self.string(p)?;
                let path = self.drive.path(raw);
                // Keep the installed profile stable when a file manager changes CWD.
                if let Some(dir) = &self.drive.install_dir
                    && crate::package::leaf(raw)
                    && raw.to_ascii_uppercase().ends_with(".INI")
                {
                    let key = format!("{}\\{}", dir, raw.to_ascii_uppercase());
                    if self.drive.files.contains_key(&key) {
                        Some(key)
                    } else {
                        path
                    }
                } else {
                    path
                }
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
        // Profile API parameters are ANSI, including arbitrary high bytes
        // in the fallback string used to detect an absent setting.
        let ansi = |p| -> Result<String> { Ok(clipboard::decode(self.string_bytes(p)?)) };
        let section = if sec == (0, 0) {
            String::new()
        } else {
            ansi(sec)?
        };
        let key = if k == (0, 0) { None } else { Some(ansi(k)?) };
        let value = if val == (0, 0) {
            None
        } else {
            Some(ansi(val)?)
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
        if cap == 0 {
            return Ok(0);
        }
        let text = String::from(found.or(value.as_deref()).unwrap_or_default());
        let n = text.chars().take(cap - 1).count();
        let buf = self.buffer(out, n + 1)?;
        for (dst, c) in buf[..n].iter_mut().zip(text.chars()) {
            *dst = clipboard::encode(c)
        }
        buf[n] = 0;
        Ok(n as u16)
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
            name != "NOTE.TXT" && self.drive.delete(&name)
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
        Ok(if mode & 0x200 != 0 {
            5
        } else {
            self.drive.handle
        })
    }
}

// Match the two fields independently. A '*' fills the rest of its DOS field.
fn matches83(pattern: &str, name: &str) -> bool {
    fn field(p: &str, s: &str) -> bool {
        let mut bytes = s.bytes();
        for b in p.bytes() {
            if b == b'*' {
                return true;
            }
            let next = bytes.next();
            if b != b'?' && next != Some(b) {
                return false;
            }
        }
        bytes.next().is_none()
    }
    let (stem, ext) = name.split_once('.').unwrap_or((name, ""));
    let (a, b) = pattern
        .split_once('.')
        .unwrap_or((pattern, if pattern == "*" { "*" } else { "" }));
    stem.len() <= 8 && ext.len() <= 3 && !ext.contains('.') && field(a, stem) && field(b, ext)
}
impl Drive {
    pub(super) fn directory_entries(&mut self, mask: &str, attrs: u16) -> Vec<String> {
        let saved = core::mem::take(&mut self.matches);
        self.search(if mask.is_empty() { "*.*" } else { mask }, attrs & 0x17);
        let found = core::mem::replace(&mut self.matches, saved);
        found
            .into_iter()
            .rev()
            .filter(|(_, a, _)| attrs & 0x8000 == 0 || attrs & (*a as u16) != 0)
            .map(|(s, a, _)| if a == 16 { format!("[{s}]") } else { s })
            .collect()
    }
    fn search(&mut self, pattern: &str, attrs: u16) {
        self.matches.clear();
        let pattern = pattern.to_ascii_uppercase().replace('/', "\\");
        let (path, mask) = pattern.rsplit_once('\\').map_or_else(
            || {
                if let Some(rest) = pattern.strip_prefix("C:") {
                    ("", rest)
                } else {
                    ("", pattern.as_str())
                }
            },
            |(dir, m)| (&pattern[..dir.len() + 1], m),
        );
        let Some(dir) = (if path.is_empty() {
            Some(self.cwd.clone())
        } else {
            self.path(path)
        }) else {
            return;
        };
        if attrs & 8 != 0 {
            return;
        }
        let mut add = |key: &str, attr: u8, size: u32| {
            let (parent, name) = key.rsplit_once('\\').unwrap_or(("", key));
            if parent == dir && matches83(mask, name) && self.matches.len() < 64 {
                self.matches.push((name.into(), attr, size))
            }
        };
        if attrs & 16 != 0 {
            for name in self.dirs.iter() {
                add(name, 16, 0)
            }
        }
        for (name, file) in &self.files {
            add(name, 32, file.len() as u32)
        }
        for (name, file) in &self.package {
            add(name, 32, file.len() as u32)
        }
        self.matches.reverse();
    }
}
impl Cpu {
    pub(super) fn find_dos(&mut self, first: bool) -> Result<()> {
        if first {
            let pattern = String::from(self.string((self.image.ds, self.reg[2]))?);
            self.drive.search(&pattern, self.reg[1]);
        }
        if let Some((name, attr, size)) = self.drive.matches.pop() {
            let ptr = self.drive.dta.unwrap_or((self.image.instance, 0x80));
            let data = self.buffer(ptr, 43)?;
            data.fill(0);
            data[21] = attr;
            data[24..26].copy_from_slice(&0x21u16.to_le_bytes());
            data[26..30].copy_from_slice(&size.to_le_bytes());
            data[30..30 + name.len()].copy_from_slice(name.as_bytes());
            self.reg[0] = 0;
        } else {
            self.reg[0] = 18;
            self.flags |= 1
        }
        Ok(())
    }
}
