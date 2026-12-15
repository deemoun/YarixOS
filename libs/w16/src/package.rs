//! Declarative subset of INSTALL.INF. No commands or native paths from setup media.
use alloc::{string::String, vec::Vec};
use yarixos_archive::zip;
pub const ROOT: &str = "/data/w16run";
pub struct Plan {
    pub folder: String,
    pub program: String,
    pub archives: Vec<String>,
    pub ini: Option<(String, String, String)>,
}
pub fn leaf(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
impl Plan {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(bytes);
        let mut section = String::new();
        let mut folder = None;
        let mut program = None;
        let mut archives = Vec::new();
        let mut ini = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line.to_ascii_uppercase();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let val = v.trim().to_ascii_uppercase();
            match (section.as_str(), k.trim().to_ascii_uppercase().as_str()) {
                ("[DESTINATION]", "DIR") => {
                    let f = val.strip_prefix("C:\\")?;
                    if !leaf(f) || f.len() > 32 {
                        return None;
                    }
                    folder = Some(f.into())
                }
                ("[DESTINATION]", "INI") => {
                    let mut it = val.split(',');
                    let (a, b, c) = (it.next()?, it.next()?, it.next()?);
                    if !a.ends_with(".INI") || ![a, b, c].into_iter().all(leaf) {
                        return None;
                    }
                    ini = Some((a.into(), b.into(), c.into()))
                }
                ("[GROUP]", "1") => {
                    let f = val.split(',').next()?.trim_matches('"');
                    if !leaf(f) || !f.ends_with(".EXE") {
                        return None;
                    }
                    program = Some(f.into())
                }
                ("[INSTALL]", key) if key.parse::<u16>().is_ok() => {
                    let f = val.strip_suffix(",Z")?;
                    if !leaf(f) || archives.len() >= 8 {
                        return None;
                    }
                    archives.push(f.into())
                }
                _ => {}
            }
        }
        if archives.is_empty() {
            return None;
        }
        Some(Self {
            folder: folder?,
            program: program?,
            archives,
            ini,
        })
    }
}
pub fn unpack(
    data: &[u8],
    budget: &mut usize,
    mut write: impl FnMut(&str, &[u8]) -> bool,
) -> Option<usize> {
    let dir = zip::find_directory(data, data.len() as u64).ok()?;
    if dir.entries > 256 {
        return None;
    }
    let entries = zip::Entries::new(
        data.get(dir.offset as usize..(dir.offset + dir.size) as usize)?,
        dir.entries,
    );
    let mut count = 0;
    for e in entries {
        let e = e.ok()?;
        let name = e.name_text()?.replace('\\', "/").to_ascii_uppercase();
        let path = name.strip_suffix('/').unwrap_or(&name);
        if e.encrypted()
            || e.is_special()
            || path.len() > 120
            || path.split('/').count() > 6
            || !path.split('/').all(leaf)
        {
            return None;
        }
        if e.is_dir() {
            continue;
        }
        if e.size > 4194304 || e.size > *budget as u64 {
            return None;
        }
        let start = zip::local_data_start(data.get(e.offset as usize..)?, e.offset).ok()? as usize;
        let bytes = data.get(start..start.checked_add(e.compressed as usize)?)?;
        let decoded;
        let out = match e.method {
            0 => bytes,
            8 => {
                decoded = yarixos_flate::inflate::inflate_to_vec(bytes, e.size as usize)
                    .ok()?
                    .0;
                &decoded[..]
            }
            _ => return None,
        };
        if out.len() != e.size as usize
            || yarixos_flate::crc32::crc32(out) != e.crc
            || !write(path, out)
        {
            return None;
        }
        *budget -= out.len();
        count += 1;
    }
    Some(count)
}

/// Legacy INI settings and string registry values. Drive data is stored separately.
/// Guest keys never name host files.
#[derive(Default, Debug, PartialEq)]
pub struct Settings {
    pub ini: alloc::collections::BTreeMap<String, Vec<u8>>,
    pub registry: alloc::collections::BTreeMap<String, String>,
}
impl Settings {
    pub fn encode(&self) -> Option<Vec<u8>> {
        if self.ini.len() > 16
            || self.registry.len() > 128
            || self
                .ini
                .keys()
                .any(|k| !k.ends_with(".INI") || !k.split('\\').all(leaf))
            || self.registry.values().any(|v| v.len() > 1024)
        {
            return None;
        }
        let mut data = b"W16S1".to_vec();
        let mut put = |tag: u8, k: &str, v: &[u8]| -> Option<()> {
            if k.len() > 255 || v.len() > 65535 || data.len() + 4 + k.len() + v.len() > 524288 {
                return None;
            }
            data.extend([tag, k.len() as u8]);
            data.extend((v.len() as u16).to_le_bytes());
            data.extend_from_slice(k.as_bytes());
            data.extend_from_slice(v);
            Some(())
        };
        for (k, v) in &self.ini {
            put(1, k, v)?
        }
        for (k, v) in &self.registry {
            put(2, k, v.as_bytes())?
        }
        Some(data)
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 524288 {
            return None;
        }
        let mut data = bytes.strip_prefix(b"W16S1")?;
        let mut out = Self::default();
        while !data.is_empty() {
            let &[tag, k, a, b] = data.first_chunk::<4>()?;
            let n = u16::from_le_bytes([a, b]) as usize;
            let at = 4 + k as usize;
            let key = core::str::from_utf8(data.get(4..at)?).ok()?;
            let value = data.get(at..at + n)?;
            match tag {
                1 if out.ini.len() < 16 && key.ends_with(".INI") && key.split('\\').all(leaf) => {
                    out.ini.insert(key.into(), value.to_vec());
                }
                2 if out.registry.len() < 128 && n <= 1024 => {
                    out.registry
                        .insert(key.into(), core::str::from_utf8(value).ok()?.into());
                }
                _ => return None,
            }
            data = &data[at + n..];
        }
        Some(out)
    }
}
