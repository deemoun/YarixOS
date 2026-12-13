//! Fixed verifier format shared with the offline provisioner.
use subtle::ConstantTimeEq;
use yarixos_rt::{abi::identity::*, fs::raw::identity, io::Stream, process, secret::SecretBuf};
pub type Result<T> = core::result::Result<T, &'static str>;
pub fn streams() -> Result<(Stream, Stream)> {
    let get = |i| {
        process::take_startup_handle(i)
            .and_then(|h| Stream::new(h).ok())
            .ok_or("missing input or output")
    };
    Ok((get(0)?, get(1)?))
}
pub fn prompt(input: &mut Stream, out: &mut Stream, msg: &str) -> Result<SecretBuf> {
    out.write(msg.as_bytes()).map_err(|_| "prompt failed")?;
    let mut buf = SecretBuf::with_capacity(128);
    loop {
        let mut b = [0];
        if input.read(&mut b).ok() != Some(1) {
            return Err("input closed");
        }
        match b[0] {
            3 | 4 => return Err("cancelled"),
            10 | 13 => break,
            8 | 127 => {
                buf.pop();
            }
            _ => {
                if buf.len() >= 128 || !buf.push(&b) {
                    return Err("password too long");
                }
            }
        }
    }
    input.erase_buffered();
    let _ = out.write(b"\n");
    Ok(buf)
}
pub fn get(uid: u32) -> Result<[u8; 48]> {
    let mut record = [0; 48];
    identity(GET, uid as _, record.as_mut_ptr() as _).map_err(|_| "account unavailable")?;
    Ok(record)
}
pub fn derive(buf: &SecretBuf, record: &mut [u8]) -> Result<()> {
    let (salt, key) = record.split_at_mut(16);
    let params = scrypt::Params::new(14, 8, 1).map_err(|_| "invalid parameters")?;
    scrypt::scrypt(buf.as_slice(), salt, &params, key).map_err(|_| "password hashing failed")
}
pub fn verify(input: &mut Stream, out: &mut Stream, record: &[u8; 48]) -> Result<()> {
    if *record == [0; 48] {
        return Err("account locked");
    }
    let mut candidate = *record;
    derive(&prompt(input, out, "Password: ")?, &mut candidate)?;
    if !bool::from(candidate.ct_eq(record)) {
        return Err("authentication failed");
    }
    Ok(())
}
pub fn uid() -> Result<u32> {
    identity(UID, 0, 0)
        .map(|v| v as u32)
        .map_err(|_| "identity unavailable")
}
