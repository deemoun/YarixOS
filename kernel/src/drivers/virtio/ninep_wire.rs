// Shared 9P2000.L little-endian wire encoding and checked reply decoding.
struct Msg(Vec<u8>);
impl Msg {
    fn new(op: u8) -> Self {
        let tag = if op == VERSION { u16::MAX } else { 0 };
        let mut m = Self(vec![0, 0, 0, 0, op]);
        m.u16(tag);
        m
    }
    fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend(v.to_le_bytes());
    }
    fn string(&mut self, s: &str) {
        self.u16(s.len() as u16);
        self.0.extend(s.as_bytes());
    }
    fn fid(op: u8, f: u32) -> Self {
        let mut m = Self::new(op);
        m.u32(f);
        m
    }
}
struct Reply<'a>(&'a [u8]);
impl<'a> Reply<'a> {
    fn take(&mut self, n: usize) -> KResult<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or(Error::IO)?;
        self.0 = b;
        Ok(a)
    }
    fn u16(&mut self) -> KResult<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> KResult<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> KResult<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> KResult<&'a [u8]> {
        let n = self.u16()?;
        self.take(n as usize)
    }
}

fn decode_attributes(bytes: &[u8]) -> KResult<Stat> {
    let mut r = Reply(&bytes);
    r.take(8 + 13)?;
    let mode = r.u32()?;
    let kind = match mode & 0o170000 {
        0o040000 => abi::KIND_DIR,
        0o100000 => abi::KIND_FILE,
        _ => return Err(Error::UNSUPPORTED),
    };
    r.take(8)?;
    let nlink = r.u64()? as u32;
    r.take(8)?;
    let size = r.u64()?;
    r.take(8)?;
    let alloc_bytes = r.u64()?.saturating_mul(512);
    r.take(16)?;
    let mtime = r
        .u64()?
        .saturating_mul(1_000_000_000)
        .saturating_add(r.u64()?);
    let ino = u64::from_le_bytes(bytes[13..21].try_into().unwrap());
    Ok(Stat {
        ino,
        size,
        mode: mode & 0o7777,
        kind,
        nlink,
        mtime,
        alloc_bytes,
        ..Default::default()
    })
}
