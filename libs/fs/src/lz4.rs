//! Raw LZ4 blocks bounded by the packed file size limit.
use crate::{Error, Result};
use alloc::{vec, vec::Vec};
fn extra(out: &mut Vec<u8>, n: usize) {
    if n >= 15 {
        let mut x = n - 15;
        while x >= 255 {
            out.push(255);
            x -= 255;
        }
        out.push(x as u8);
    }
}
pub(crate) fn encode(src: &[u8]) -> Vec<u8> {
    let mut table = vec![usize::MAX; 1024];
    let mut out = Vec::new();
    let mut anchor = 0;
    let mut p = 0;
    while p + 12 <= src.len() {
        let word = u32::from_le_bytes(src[p..p + 4].try_into().unwrap());
        let h = (word.wrapping_mul(2654435761) >> 22) as usize;
        let prev = core::mem::replace(&mut table[h], p);
        if prev == usize::MAX || src[prev..prev + 4] != src[p..p + 4] {
            p += 1;
            continue;
        }
        let mut len = 4;
        while p + len < src.len() - 5 && src[prev + len] == src[p + len] {
            len += 1;
        }
        let lit = p - anchor;
        out.push(((lit.min(15) << 4) | (len - 4).min(15)) as u8);
        extra(&mut out, lit);
        out.extend_from_slice(&src[anchor..p]);
        out.extend_from_slice(&((p - prev) as u16).to_le_bytes());
        extra(&mut out, len - 4);
        p += len;
        anchor = p;
    }
    let lit = src.len() - anchor;
    out.push((lit.min(15) << 4) as u8);
    extra(&mut out, lit);
    out.extend_from_slice(&src[anchor..]);
    out
}
fn length(input: &mut &[u8], base: u8) -> Result<usize> {
    let mut n = base as usize;
    if n == 15 {
        loop {
            let b = input.split_off_first().ok_or(Error::Corrupt)?;
            n += *b as usize;
            if *b != 255 {
                break;
            }
        }
    }
    Ok(n)
}
pub(crate) fn decode(mut input: &[u8], out: &mut [u8]) -> Result<()> {
    let mut pos = 0;
    loop {
        let token = *input.split_off_first().ok_or(Error::Corrupt)?;
        let lit = length(&mut input, token >> 4)?;
        let bytes = input.split_off(..lit).ok_or(Error::Corrupt)?;
        out.get_mut(pos..pos + lit)
            .ok_or(Error::Corrupt)?
            .copy_from_slice(bytes);
        pos += lit;
        if input.is_empty() {
            return if pos == out.len() { Ok(()) } else { Err(Error::Corrupt) };
        }
        let off = input.split_off(..2).ok_or(Error::Corrupt)?;
        let d = u16::from_le_bytes([off[0], off[1]]) as usize;
        let n = 4 + length(&mut input, token & 15)?;
        if d == 0 || d > pos || n > out.len() - pos {
            return Err(Error::Corrupt);
        }
        for _ in 0..n {
            out[pos] = out[pos - d];
            pos += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_blocks() {
        for n in [0, 1, 14, 15, 16, 255, 270, 1024, 4096, 65536] {
            for period in [1, 7, 203, 255] {
                let v: Vec<u8> = (0..n).map(|i| (i % period) as u8).collect();
                let mut dst = vec![0; n];
                let packed = encode(&v);
                decode(&packed, &mut dst).unwrap();
                assert_eq!(v, dst);
                assert!(decode(&packed[..packed.len() - 1], &mut dst).is_err());
            }
        }
        assert!(decode(&[0, 0, 0], &mut [0; 4]).is_err());
    }
}
