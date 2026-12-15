//! Per-image NE libraries. All addresses refer to interpreted guest memory.
use super::*;
pub(super) struct Library {
    pub name: Vec<u8>,
    pub init: Option<(u16, u16)>,
    pub data: u16,
    pub heap: u16,
    pub dependencies: Vec<usize>,
    exports: Vec<Option<(u16, u16)>>,
    names: Vec<(Vec<u8>, u16)>,
}
impl Library {
    pub fn ordinal(&self, s: &[u8]) -> Option<u16> {
        self.names
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(s))
            .map(|e| e.1)
    }
    pub fn find(&self, ordinal: u16, sym: Option<&[u8]>) -> Option<(u16, u16)> {
        let n = if let Some(s) = sym {
            self.ordinal(s)?
        } else {
            ordinal
        };
        *self.exports.get(n as usize)?
    }
}
fn read_names(mut bytes: &[u8], names: &mut Vec<(Vec<u8>, u16)>) -> Result<()> {
    while !bytes.is_empty() {
        let s = name(bytes, 0)?;
        if s.is_empty() {
            break;
        }
        let ord = word(bytes, 1 + s.len())?;
        if ord != 0 {
            if names.len() >= 1024 {
                return Err(Error::Limit);
            }
            names.push((s.to_vec(), ord));
        }
        bytes = &bytes[3 + s.len()..];
    }
    Ok(())
}
pub(super) fn map(
    file: &[u8],
    module: &[u8],
    segments: &mut Vec<Segment>,
    total: &mut usize,
) -> Result<(Library, Fixups, Vec<Vec<u8>>)> {
    if file.len() > 1024 * 1024 {
        return Err(Error::Limit);
    }
    let (h, n, shift, tab, deps, _) = header(file)?;
    if word(h, 12)? & 0x8000 == 0 {
        return Err(Error::Format);
    }
    let base = segments.len();
    if base + n > 512 {
        return Err(Error::Limit);
    }
    let mut tables = Vec::new();
    let ds = word(h, 14)?;
    let heap = word(h, 16)?;
    let data = if ds == 0 {
        0
    } else {
        selector(base + index(ds, n)?)
    };
    for i in 0..n {
        let t = tab + i * 8;
        let start = (word(h, t)? as usize) << shift;
        let flags = word(h, t + 4)?;
        if flags & 14 != 0 {
            return Err(Error::UnsupportedSegment);
        }
        let size = |s: u16| if s == 0 { 65536 } else { s as usize };
        let len = if start == 0 { 0 } else { size(word(h, t + 2)?) };
        let mut alloc = size(word(h, t + 6)?).max(len);
        if ds as usize == i + 1 {
            if flags & 1 == 0 {
                return Err(Error::Format);
            }
            alloc += heap as usize;
        }
        *total += alloc;
        if alloc > 65536 || *total > 8 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        let mut bytes = vec![0; alloc];
        bytes[..len].copy_from_slice(file.get(start..start + len).ok_or(Error::Truncated)?);
        segments.push(Segment {
            bytes,
            data: flags & 1 != 0,
        });
        if flags & 0x100 != 0 {
            if len == 0 {
                return Err(Error::Fixup);
            }
            tables.push((i, start + len, len))
        }
    }
    let mut exports = entries(h, n)?;
    for (sel, off) in exports.iter_mut().flatten() {
        *sel += base as u16 * 8;
        let seg = &mut segments[(*sel >> 3) as usize - 1];
        let p = *off as usize;
        if p >= seg.bytes.len() {
            return Err(Error::Address);
        }
        // Single-data DLLs use the patchable PUSH DS / POP AX / NOP prologue.
        if data != 0
            && word(h, 12)? & 1 != 0
            && !seg.data
            && seg.bytes.get(p..p + 3) == Some(&[0x1e, 0x58, 0x90])
        {
            seg.bytes[p] = 0xb8;
            seg.bytes[p + 1..p + 3].copy_from_slice(&data.to_le_bytes());
        }
    }
    let mut names = Vec::new();
    let pos = word(h, 38)? as usize;
    if pos != 0 {
        read_names(h.get(pos..).ok_or(Error::Truncated)?, &mut names)?;
    }
    let len = word(h, 32)? as usize;
    if len != 0 {
        let start = word(h, 44)? as usize | ((word(h, 46)? as usize) << 16);
        read_names(
            file.get(start..start + len).ok_or(Error::Truncated)?,
            &mut names,
        )?;
    }
    let init = match word(h, 22)? {
        0 => None,
        s => {
            let i = base + index(s, n)?;
            let off = word(h, 20)?;
            if segments[i].data || off as usize >= segments[i].bytes.len() {
                return Err(Error::Address);
            }
            Some((selector(i), off))
        }
    };
    Ok((
        Library {
            name: module.to_vec(),
            exports,
            names,
            init,
            data,
            heap,
            dependencies: Vec::new(),
        },
        tables,
        deps,
    ))
}
