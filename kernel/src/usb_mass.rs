//! Bulk-only SCSI transparent transport. Controllers own DMA and endpoint toggles.
pub trait Bulk {
    type Error;
    fn transfer(&mut self, input: bool, buf: &mut [u8]) -> Result<usize, Self::Error>;
    fn invalid() -> Self::Error;
}
pub fn command<T: Bulk>(
    bus: &mut T,
    tag: u32,
    cdb: &[u8],
    data: &mut [u8],
) -> Result<bool, T::Error> {
    if !(1..=16).contains(&cdb.len()) || data.len() > u32::MAX as usize {
        return Err(T::invalid());
    }
    let mut wrapper = [0; 31];
    wrapper[..4].copy_from_slice(b"USBC");
    wrapper[4..8].copy_from_slice(&tag.to_le_bytes());
    wrapper[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let input = cdb[0] != 0x2a; // WRITE(10) has a data-out phase.
    wrapper[12] = if input {128} else {0};
    wrapper[14] = cdb.len() as u8;
    wrapper[15..15 + cdb.len()].copy_from_slice(cdb);
    if bus.transfer(false, &mut wrapper)? != 31 {
        return Err(T::invalid());
    }
    let got = if data.is_empty() {
        0
    } else {
        bus.transfer(input, data)?
    };
    let mut status = [0; 13];
    if bus.transfer(true, &mut status)? != 13
        || &status[..4] != b"USBS"
        || status[4..8] != tag.to_le_bytes()
        || status[12] > 1
    {
        return Err(T::invalid());
    }
    Ok(status[12] == 0 && got == data.len() && status[8..12] == [0; 4])
}
pub const READY: [u8; 6] = [0; 6];
pub const SENSE: [u8; 6] = [3, 0, 0, 0, 18, 0];
pub const CAPACITY: [u8; 10] = [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub fn read_block(lba: u32) -> [u8; 10] {
    let mut c = [0; 10];
    c[0] = 0x28;
    c[2..6].copy_from_slice(&lba.to_be_bytes());
    c[8] = 1;
    c
}

/// A successful probe distinguishes a present drive with no medium from an I/O failure.
pub fn capacity<E>(
    mut command: impl FnMut(&[u8], &mut [u8]) -> Result<bool, E>,
    invalid: impl Fn() -> E,
) -> Result<Option<(u64, usize)>, E> {
    for _ in 0..3 {
        if command(&READY, &mut [])? {
            let mut c = [0; 8];
            if command(&CAPACITY, &mut c)? {
                let last = u32::from_be_bytes(c[..4].try_into().unwrap());
                let size = u32::from_be_bytes(c[4..].try_into().unwrap());
                if last == u32::MAX || !matches!(size, 512 | 2048) {
                    return Err(invalid());
                }
                return Ok(Some((u64::from(last) + 1, size as usize)));
            }
        }
        let mut sense = [0; 18];
        if command(&SENSE, &mut sense)? && sense[2] & 15 == 2 && sense[12] == 0x3a {
            return Ok(None);
        }
    }
    Err(invalid())
}
