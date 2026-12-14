//! Validation shared by native ELF64 loaders.
use crate::mm::PAGE_SIZE;
use alloc::vec::Vec;
use yarixos_abi::limits;
const PT_LOAD: u32 = 1;
pub(super) const PF_X: u32 = 1;
pub(super) const PF_W: u32 = 2;
pub(super) const PF_R: u32 = 4;
const ET_EXEC: u16 = 2;
const MAX_PHDRS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub vaddr: usize,
    pub offset: usize,
    pub filesz: usize,
    pub memsz: usize,
    pub flags: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Parsed {
    pub entry: usize,
    pub segments: Vec<Segment>,
    pub link: Option<Link>,
}

// Native fixed-address ABI. A program can import one versioned library from
// the immutable image. Providers cannot themselves import other libraries.
const PROVIDES: u32 = 0x6f595201;
const NEEDS: u32 = 0x6f595202;

#[derive(Debug, PartialEq, Eq)]
pub struct Link {
    pub provider: bool,
    pub path: alloc::string::String,
    id: [u8; 32],
}

impl Parsed {
    pub fn accepts(&self, library: &Parsed) -> bool {
        let (Some(client), Some(export)) = (&self.link, &library.link) else {
            return false;
        };
        let before = |a: &Segment, b: &Segment| {
            (a.vaddr + a.memsz).next_multiple_of(PAGE_SIZE) <= (b.vaddr & !(PAGE_SIZE - 1))
        };
        !client.provider
            && export.provider
            && client.path == export.path
            && client.id == export.id
            && self.segments.iter().all(|a| {
                library.segments.iter().all(|b| before(a, b) || before(b, a))
            })
    }
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}
fn u64_at(b: &[u8], o: usize) -> usize {
    u64::from_le_bytes(b[o..o + 8].try_into().expect("8 bytes")) as usize
}

/// Parses and validates the headers. Pure function of the file contents (unit-tested).
pub fn parse<E: Copy>(
    read: &dyn Fn(usize, &mut [u8]) -> Result<(), E>,
    size: usize,
    machine: u16,
    limit: usize,
    bad: E,
) -> Result<Parsed, E> {
    parse_with_bias(read, size, machine, limit, bad, 0)
}

pub fn parse_with_bias<E: Copy>(read: &dyn Fn(usize, &mut [u8]) -> Result<(), E>, size: usize,
    machine: u16, limit: usize, bad: E, bias: usize) -> Result<Parsed,E> {
    if size < 64 {
        return Err(bad);
    }
    let mut eh = [0u8; 64];
    read(0, &mut eh)?;
    if &eh[0..4] != b"\x7fELF" || eh[4] != 2 || eh[5] != 1 || eh[6] != 1 {
        return Err(bad);
    }
    if u16_at(&eh, 0x10) != if bias == 0 { ET_EXEC } else { 3 } || u16_at(&eh, 0x12) != machine {
        return Err(bad);
    }
    let entry = u64_at(&eh, 0x18).checked_add(bias).ok_or(bad)?;
    let phoff = u64_at(&eh, 0x20);
    let phentsize = u16_at(&eh, 0x36) as usize;
    let phnum = u16_at(&eh, 0x38) as usize;
    if phentsize != 56 || phnum == 0 || phnum > MAX_PHDRS {
        return Err(bad);
    }
    let ph_end = phoff
        .checked_add(phnum * phentsize)
        .filter(|&e| e <= size)
        .ok_or(bad)?;
    let mut ph = alloc::vec![0u8; ph_end - phoff];
    read(phoff, &mut ph)?;

    let mut link = None;
    let mut segs: Vec<Segment> = Vec::new();
    for i in 0..phnum {
        let p = &ph[i * phentsize..(i + 1) * phentsize];
        let kind = u32_at(p, 0);
        if matches!(kind, PROVIDES | NEEDS) {
            let offset = u64_at(p, 8);
            if bias != 0 || link.is_some() || u64_at(p, 32) != 80
                || offset.checked_add(80).is_none_or(|end| end > size)
            {
                return Err(bad);
            }
            let mut bytes = [0; 64];
            read(offset + 16, &mut bytes)?;
            let end = bytes[..32].iter().position(|&c| c == 0).ok_or(bad)?;
            let name = core::str::from_utf8(&bytes[..end]).map_err(|_| bad)?;
            if !name.starts_with("lib") || !name.contains(".so.")
                || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                || bytes[end..32].iter().any(|&c| c != 0)
            {
                return Err(bad);
            }
            link = Some(Link {
                provider: kind == PROVIDES,
                path: alloc::format!("/lib/{name}"),
                id: bytes[32..].try_into().map_err(|_| bad)?,
            });
            continue;
        }
        if kind != PT_LOAD {
            continue;
        }
        let s = Segment {
            flags: u32_at(p, 4),
            offset: u64_at(p, 8),
            vaddr: u64_at(p, 16).checked_add(bias).ok_or(bad)?,
            filesz: u64_at(p, 32),
            memsz: u64_at(p, 40),
        };
        if s.memsz == 0 {
            continue;
        }
        let file_end = s.offset.checked_add(s.filesz).ok_or(bad)?;
        let mem_end = s.vaddr.checked_add(s.memsz).ok_or(bad)?;
        if s.filesz > s.memsz
            || file_end > size
            || s.vaddr < limits::USER_MIN
            || mem_end > limit
            || s.vaddr % PAGE_SIZE != s.offset % PAGE_SIZE
            || (s.flags & PF_W != 0 && s.flags & PF_X != 0)
        {
            return Err(bad);
        }
        segs.push(s);
    }
    if segs.is_empty() {
        return Err(bad);
    }
    segs.sort_unstable_by_key(|s| s.vaddr);
    for w in segs.windows(2) {
        let a_end = (w[0].vaddr + w[0].memsz).next_multiple_of(PAGE_SIZE);
        if a_end > w[1].vaddr & !(PAGE_SIZE - 1) {
            return Err(bad);
        }
    }
    let in_exec = segs
        .iter()
        .any(|s| s.flags & PF_X != 0 && (s.vaddr..s.vaddr + s.memsz).contains(&entry));
    if !in_exec {
        return Err(bad);
    }
    Ok(Parsed {
        entry,
        segments: segs,
        link,
    })
}
