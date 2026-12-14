//! Guest-local Linux abstract socket names. Addresses are binary, including embedded NULs.
use alloc::{collections::BTreeMap, vec::Vec};
pub struct Registry<E>(BTreeMap<Vec<u8>, (u64, E, bool)>);
impl<E: Clone> Registry<E> {
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }
    pub fn bind(
        &mut self,
        name: &[u8],
        pid: u64,
        sender: E,
        alive: impl Fn(&E) -> bool,
    ) -> Result<(), i64> {
        self.0.retain(|_, (_, e, _)| alive(e));
        if self.0.contains_key(name) {
            return Err(-98);
        }
        if self.0.len() >= 256 {
            return Err(-105);
        }
        self.0.insert(name.to_vec(), (pid, sender, false));
        Ok(())
    }
    pub fn listen(&mut self, name: &[u8]) -> Result<(), i64> {
        let entry = self.0.get_mut(name).ok_or(-22)?;
        entry.2 = true;
        Ok(())
    }
    pub fn get(&self, name: &[u8], alive: impl Fn(&E) -> bool) -> Result<(u64, E), i64> {
        self.0
            .get(name)
            .filter(|(_, e, ready)| *ready && alive(e))
            .map(|(pid, e, _)| (*pid, e.clone()))
            .ok_or(-111)
    }
}
pub fn socket_path(key: &[u8]) -> Option<&str> {
    core::str::from_utf8(key.get(112..)?).ok()
}
pub fn path_key(path: &str, uid: u32) -> Vec<u8> {
    let mut key = alloc::vec![0; 108];
    key.extend_from_slice(&uid.to_ne_bytes());
    key.extend_from_slice(path.as_bytes());
    key
}

/// Filesystem-style stream addresses live in a per-user namespace. Keys
/// exceed the longest possible abstract name, even with embedded NUL bytes.
pub fn socket_name(addr: &[u8], uid: u32) -> Result<Vec<u8>, i64> {
    if addr.len() < 4 || addr.len() > 110 || addr[..2] != 1u16.to_ne_bytes() {
        return Err(-22);
    }
    if addr[2] == 0 { return Ok(addr[3..].to_vec()); }
    let path = addr[2..].split(|b| *b == 0).next().ok_or(-22)?;
    if !path.starts_with(b"/data/") || path[6..].split(|b| *b == b'/')
        .any(|part| part.is_empty() || part == b"." || part == b"..") {
        return Err(-13);
    }
    Ok(path_key(core::str::from_utf8(path).map_err(|_| -22)?, uid))
}

/// Both supported Linux ABIs use the 64-bit msghdr and iovec layouts. A stream
/// may transfer a prefix, so use the first nonempty span (including short writes).
pub fn message_span(
    header: usize,
    send: bool,
    mut read: impl FnMut(usize, &mut [u8]) -> Result<(), i64>,
    mut write: impl FnMut(usize, &[u8]) -> Result<(), i64>,
) -> Result<(usize, usize), i64> {
    let mut h = [0u8; 56];
    read(header, &mut h)?;
    let word = |i| usize::from_ne_bytes(h[i..i + 8].try_into().unwrap());
    if send && word(0) != 0 {
        return Err(-95);
    }
    if !send {
        write(header.checked_add(8).ok_or(-14)?, &0u32.to_ne_bytes())?;
        write(header.checked_add(40).ok_or(-14)?, &[0; 12])?;
    }
    if word(24) > 1024 {
        return Err(-90);
    }
    for i in 0..word(24) {
        let mut v = [0; 16];
        read(word(16).checked_add(i * 16).ok_or(-14)?, &mut v)?;
        let len = usize::from_ne_bytes(v[8..].try_into().unwrap());
        if len != 0 {
            return Ok((usize::from_ne_bytes(v[..8].try_into().unwrap()), len));
        }
    }
    Ok((0, 0))
}

/// Linux LP64 ancillary data. The guest session bus allows one file per message.
/// Keep the descriptor attached to the first byte even across short reads.
pub struct Control {
    header: usize,
    ptr: usize,
    space: usize,
    pub file: Option<u32>,
}

impl Control {
    pub fn parse(
        header: usize,
        send: bool,
        mut read: impl FnMut(usize, &mut [u8]) -> Result<(), i64>,
    ) -> Result<Self, i64> {
        let mut words = [0; 16];
        read(header.checked_add(32).ok_or(-14)?, &mut words)?;
        let ptr = usize::from_ne_bytes(words[..8].try_into().unwrap());
        let space = usize::from_ne_bytes(words[8..].try_into().unwrap());
        let mut file = None;
        if send && space != 0 {
            if !(20..=24).contains(&space) {
                return Err(-22);
            }
            let mut bytes = [0; 20];
            read(ptr, &mut bytes)?;
            if bytes[..8] != 20usize.to_ne_bytes()
                || bytes[8..12] != 1u32.to_ne_bytes()
                || bytes[12..16] != 1u32.to_ne_bytes()
            {
                return Err(-22);
            }
            file = Some(u32::from_ne_bytes(bytes[16..].try_into().unwrap()));
        }
        Ok(Self {
            header,
            ptr,
            space,
            file,
        })
    }
    pub fn fits(&self) -> bool {
        self.ptr != 0 && self.space >= 20
    }
    pub fn deliver(
        &self,
        file: Option<u32>,
        mut write: impl FnMut(usize, &[u8]) -> Result<(), i64>,
    ) -> Result<(), i64> {
        if let Some(fd) = file {
            let mut bytes = [0; 24];
            bytes[..8].copy_from_slice(&20usize.to_ne_bytes());
            bytes[8..12].copy_from_slice(&1u32.to_ne_bytes());
            bytes[12..16].copy_from_slice(&1u32.to_ne_bytes());
            bytes[16..20].copy_from_slice(&fd.to_ne_bytes());
            let n = self.space.min(24);
            write(self.ptr, &bytes[..n])?;
            write(self.header.checked_add(40).ok_or(-14)?, &n.to_ne_bytes())
        } else {
            write(self.header.checked_add(48).ok_or(-14)?, &8u32.to_ne_bytes())
        }
    }
}
