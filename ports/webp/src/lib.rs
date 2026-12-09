#![no_std]
#![forbid(unsafe_code)]
#[macro_use]
extern crate alloc;
use alloc::vec::Vec;
mod lossless;
mod lossy;
mod decoder {
    #[allow(dead_code)]
    #[derive(Debug)]
    pub enum DecodingError {
        BitStreamError,
        ChromaPredictionModeInvalid(i8),
        ColorSpaceInvalid(u8),
        HuffmanError,
        InconsistentImageSizes,
        IntraPredictionModeInvalid(i8),
        InvalidColorCacheBits(u8),
        LosslessSignatureInvalid(u8),
        LumaPredictionModeInvalid(i8),
        NotEnoughInitData,
        TransformError,
        UnsupportedFeature(alloc::string::String),
        VersionNumberInvalid(u8),
        Vp8MagicInvalid([u8; 3]),
    }
    #[allow(dead_code)]
    pub enum UpsamplingMethod {
        Bilinear,
        Simple,
    }
}
use decoder::DecodingError;
type Result<T> = core::result::Result<T, DecodingError>;
trait BufRead {
    fn fill_buf(&self) -> Result<&[u8]>;
    fn consume(&mut self, n: usize);
}
impl BufRead for &[u8] {
    fn fill_buf(&self) -> Result<&[u8]> {
        Ok(self)
    }
    fn consume(&mut self, n: usize) {
        *self = &self[n..]
    }
}
trait Read: BufRead {
    fn read_exact(&mut self, b: &mut [u8]) -> Result<()> {
        b.copy_from_slice(
            self.fill_buf()?
                .get(..b.len())
                .ok_or(DecodingError::BitStreamError)?,
        );
        self.consume(b.len());
        Ok(())
    }
    fn read_to_end(&mut self, b: &mut Vec<u8>) -> Result<()> {
        let v = self.fill_buf()?;
        let n = v.len();
        b.extend_from_slice(v);
        self.consume(n);
        Ok(())
    }
    fn read_u24(&mut self) -> Result<u32> {
        let mut b = [0; 4];
        self.read_exact(&mut b[..3])?;
        Ok(u32::from_le_bytes(b))
    }
    fn read_u16(&mut self) -> Result<u16> {
        let mut b = [0; 2];
        self.read_exact(&mut b)?;
        Ok(u16::from_le_bytes(b))
    }
}
impl Read for &[u8] {}
fn le(data: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize)
}
pub fn decode(bytes: &[u8], limit: usize) -> Option<(usize, usize, Vec<u8>)> {
    let file = bytes.strip_prefix(b"RIFF")?;
    let mut rest = file.get(4..4 + le(file)?)?.strip_prefix(b"WEBP")?;
    let mut alpha = None;
    loop {
        let tag = rest.get(..4)?;
        let len = le(rest.get(4..)?)?;
        let data = rest.get(8..8 + len)?;
        let (w, h) = match tag {
            b"VP8L" => {
                let bits = le(data.get(1..)?)?;
                ((bits & 16383) + 1, ((bits >> 14) & 16383) + 1)
            }
            b"VP8 " => {
                let bits = le(data.get(6..)?)?;
                (bits & 16383, (bits >> 16) & 16383)
            }
            b"ANIM" | b"ANMF" => return None,
            _ => {
                if tag == b"ALPH" {
                    alpha = Some(data)
                }
                rest = rest.get(8 + len + len % 2..)?;
                continue;
            }
        };
        if w == 0 || h == 0 || w > 4096 || h > 4096 || w * h > limit {
            return None;
        }
        let mut rgba = vec![255; w * h * 4];
        if tag == b"VP8L" {
            lossless::LosslessDecoder::new(data)
                .decode_frame(w as u32, h as u32, false, &mut rgba)
                .ok()?;
        } else {
            let f = lossy::Vp8Decoder::decode_frame(data).ok()?;
            f.fill_rgba(&mut rgba, decoder::UpsamplingMethod::Bilinear);
            if let Some(a) = alpha {
                let (&flags, raw) = a.split_first()?;
                let mut plane = match flags & 3 {
                    0 => raw.get(..w * h)?.to_vec(),
                    1 => {
                        let mut tmp = vec![0; w * h * 4];
                        lossless::LosslessDecoder::new(raw)
                            .decode_frame(w as u32, h as u32, true, &mut tmp)
                            .ok()?;
                        tmp.chunks_exact(4).map(|p| p[1]).collect()
                    }
                    _ => return None,
                };
                for i in 0..plane.len() {
                    let l = if i % w != 0 {
                        plane[i - 1]
                    } else if i >= w {
                        plane[i - w]
                    } else {
                        0
                    };
                    let u = if i >= w { plane[i - w] } else { l };
                    let ul = if i >= w && i % w != 0 {
                        plane[i - w - 1]
                    } else {
                        l
                    };
                    let pred = match flags >> 2 & 3 {
                        0 => 0,
                        1 => l,
                        2 => u,
                        _ => (l as i32 + u as i32 - ul as i32).clamp(0, 255) as u8,
                    };
                    plane[i] = plane[i].wrapping_add(pred);
                    rgba[4 * i + 3] = plane[i];
                }
            }
        }
        return Some((w, h, rgba));
    }
}
