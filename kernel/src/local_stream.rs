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
pub fn abstract_name(addr: &[u8]) -> Result<&[u8], i64> {
    if addr.len() < 4 || addr.len() > 110 || addr[..2] != 1u16.to_ne_bytes() {
        return Err(-22);
    }
    if addr[2] != 0 {
        return Err(-97);
    }
    Ok(&addr[3..])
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
    if send && (word(40) != 0 || word(0) != 0) {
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
