//! Checked, allocation-free view of the native SDK's ET_DYN profile.
fn n(b: &[u8], i: usize) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(b.get(i..)?.get(..8)?.try_into().ok()?)).ok()
}
fn u(b: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize)
}
fn part(b: &[u8], i: usize, len: usize) -> Option<&[u8]> {
    b.get(i..)?.get(..len)
}
fn string(b: &[u8], i: usize) -> Option<&str> {
    let s = b.get(i..)?;
    core::str::from_utf8(&s[..s.iter().position(|&x| x == 0)?]).ok()
}
pub fn valid(name: &str) -> bool {
    name.len() <= 96
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
        && name.split_once(".so").is_some_and(|(_, v)| {
            v.is_empty()
                || v.strip_prefix('.')
                    .is_some_and(|s| s.parse::<u32>().is_ok())
        })
}
pub struct Image<'a> {
    pub soname: Option<&'a str>,
    pub rx: usize,
    pub rw: usize,
    pub mem: usize,
    pub init: &'a [u8],
    names: &'a [u8],
    syms: &'a [u8],
    tags: &'a [u8],
    rela: &'a [u8],
    plt: &'a [u8],
    arm: bool,
}
pub struct Reloc<'a> {
    pub offset: usize,
    pub name: Option<&'a str>,
    pub add: usize,
}
impl<'a> Image<'a> {
    pub fn parse(b: &'a [u8], machine: u8) -> Option<Self> {
        if b.len() > super::vm::LIBRARY_MAX
            || b.get(..7)? != b"\x7fELF\x02\x01\x01"
            || b.get(16..20)? != [3, 0, machine, 0]
            || n(b, 32)? != 64
            || !matches!(b.get(54..58)?, [56, 0, 2 | 3, 0])
            || n(b, 64)? != 0x500000001
            || n(b, 72)? != 0
            || n(b, 80)? != 0
            || n(b, 120)? != 0x400000002
            || n(b, 128)? != n(b, 136)?
        {
            return None;
        }
        let rx = n(b, 96)?;
        if rx != n(b, 104)? || rx < 64 + 56 * b[56] as usize {
            return None;
        }
        let image = b.get(..rx)?;
        let rw = rx.next_multiple_of(4096);
        let (mem, init) = if b[56] == 3 {
            if n(b, 176)? != 0x600000001 || n(b, 184)? != rw || n(b, 192)? != rw {
                return None;
            }
            let size = n(b, 216)?;
            if size == 0 || size > super::vm::LIBRARY_MAX || n(b, 208)? > size {
                return None;
            }
            (size, part(b, rw, n(b, 208)?)?)
        } else {
            (0, &b[..0])
        };
        let tags = part(image, n(b, 128)?, n(b, 152)?)?;
        if tags.len() > 4096 || tags.len() % 16 != 0 || tags.last_chunk::<16>()? != &[0; 16] {
            return None;
        }
        let mut t = [0; 31];
        let mut count = 0;
        for tag in tags.chunks_exact(16) {
            let v = n(tag, 8)?;
            match n(tag, 0)? {
                0 => {
                    if v != 0 {
                        return None;
                    }
                }
                1 => {
                    count += 1;
                    if count > 12 {
                        return None;
                    }
                }
                k @ (2..=11 | 14 | 20 | 23 | 30) => t[k] = v,
                0x6ffffff9 => (),
                _ => return None,
            }
        }
        if t[11] != 24
            || t[30] & !2 != 0
            || (t[8] != 0 && t[9] != 24)
            || (t[2] != 0 && t[20] != 7)
            || t[8] % 24 != 0
            || t[2] % 24 != 0
            || t[8].checked_add(t[2])? > 24 * 16384
        {
            return None;
        }
        let num = u(image.get(t[4]..)?.get(4..)?)?;
        if num > 16384 {
            return None;
        }
        let names = part(image, t[5], t[10])?;
        let soname = if t[14] == 0 {
            None
        } else {
            Some(string(names, t[14])?)
        };
        let s = Self {
            rx,
            rw,
            mem,
            init,
            soname,
            names,
            syms: part(image, t[6], num * 24)?,
            tags,
            rela: part(image, t[7], t[8])?,
            plt: part(image, t[23], t[2])?,
            arm: machine == 183,
        };
        if soname.is_some_and(|x| !valid(x))
            || s.needed().count() != count
            || !s.needed().all(valid)
        {
            return None;
        }
        for r in s.relocations() {
            r?;
        }
        Some(s)
    }
    pub fn needed(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.tags.chunks_exact(16).filter_map(|t| {
            if n(t, 0)? == 1 {
                string(self.names, n(t, 8)?)
            } else {
                None
            }
        })
    }
    pub fn exports(&self) -> impl Iterator<Item = (&'a str, usize)> + '_ {
        self.syms.chunks_exact(24).filter_map(|s| {
            let v = n(s, 8)?;
            let end = v.checked_add(n(s, 16)?)?;
            if s[6..8] == [0, 0] || !matches!(s[4], 0x11 | 0x12 | 0x21 | 0x22) || s[5] & 3 == 2 {
                return None;
            }
            if !(v >= 176 && v < self.rx && end <= self.rx
                || s[4] & 15 == 1
                    && v >= self.rw
                    && v < self.rw + self.mem
                    && end <= self.rw + self.mem)
            {
                return None;
            }
            Some((string(self.names, u(s)?)?, v))
        })
    }
    pub fn relocations(&self) -> impl Iterator<Item = Option<Reloc<'a>>> + '_ {
        self.rela
            .chunks_exact(24)
            .chain(self.plt.chunks_exact(24))
            .map(|r| {
                let offset = n(r, 0)?.checked_sub(self.rw)?;
                if offset % 8 != 0 || offset.checked_add(8)? > self.mem {
                    return None;
                }
                let kind = u(&r[8..])?;
                let sym = u(&r[12..])?;
                let add = n(r, 16)?;
                let name = match (self.arm, kind) {
                    (true, 1027) | (false, 8)
                        if sym == 0
                            && (add < self.rx || (self.rw..=self.rw + self.mem).contains(&add)) =>
                    {
                        None
                    }
                    (true, 257 | 1025 | 1026) | (false, 1 | 6 | 7) => {
                        let s = part(self.syms, sym.checked_mul(24)?, 24)?;
                        Some(string(self.names, u(s)?)?)
                    }
                    _ => return None,
                };
                Some(Reloc { offset, name, add })
            })
    }
}
