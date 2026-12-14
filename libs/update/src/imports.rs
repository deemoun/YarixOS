//! The SDK records its startup function bindings in a bounded ELF PT_NOTE.
//! Consumers supply a slice or a file reader. Never run the inspected program.
use super::Error;

fn offset(b: &[u8], i: usize) -> Result<usize, Error> {
    let bytes = b.get(i..i + 8).ok_or(Error::Format)?;
    usize::try_from(u64::from_le_bytes(bytes.try_into().unwrap())).map_err(|_| Error::Format)
}
fn word(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().unwrap()) as usize
}

/// Returns the validated lines of "SONAME function ..." in the supplied scratch buffer.
pub fn startup<'a>(
    header: &[u8],
    mut read: impl FnMut(usize, &mut [u8]) -> bool,
    scratch: &'a mut [u8; 4096],
) -> Result<&'a str, Error> {
    if header.len() < 64 || header[16..18] != [2, 0] || header[54..56] != [56, 0] {
        return Err(Error::Format);
    }
    let count = u16::from_le_bytes([header[56], header[57]]) as usize;
    if count > 128 {
        return Err(Error::Format);
    }
    let start = offset(header, 32)?;
    let mut size = 0;
    for i in 0..count {
        let mut ph = [0; 56];
        if !read(start.checked_add(i * 56).ok_or(Error::Format)?, &mut ph) {
            return Err(Error::Format);
        }
        if word(&ph) != 4 {
            continue;
        }
        let mut pos = offset(&ph, 8)?;
        let len = offset(&ph, 32)?;
        if len > 65536 {
            return Err(Error::Format);
        }
        let end = pos.checked_add(len).ok_or(Error::Format)?;
        while pos < end {
            let mut note = [0; 12];
            if end - pos < 12 || !read(pos, &mut note) {
                return Err(Error::Format);
            }
            let namesz = word(&note);
            let descsz = word(&note[4..]);
            pos += 12;
            if namesz > end - pos || descsz > end - pos {
                return Err(Error::Format);
            }
            let next = pos
                .checked_add(namesz.next_multiple_of(4) + descsz.next_multiple_of(4))
                .ok_or(Error::Format)?;
            if next > end {
                return Err(Error::Format);
            }
            if word(&note[8..]) == 0x594c4942 {
                let mut owner = [0; 6];
                if size != 0
                    || namesz != 6
                    || !read(pos, &mut owner)
                    || &owner != b"YARIX\0"
                    || !(1..=4096).contains(&descsz)
                    || !read(pos + 8, &mut scratch[..descsz])
                {
                    return Err(Error::Format);
                }
                size = descsz;
            }
            pos = next;
        }
    }
    let text = core::str::from_utf8(&scratch[..size]).map_err(|_| Error::Format)?;
    if text.lines().count() > 12 {
        return Err(Error::Format);
    }
    for row in text.lines() {
        let (name, symbols) = row.split_once(' ').ok_or(Error::Format)?;
        if !yarixos_abi::dso::valid(name)
            || symbols
                .split(' ')
                .any(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        {
            return Err(Error::Format);
        }
    }
    Ok(text)
}
