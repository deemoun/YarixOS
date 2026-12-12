use alloc::vec::Vec;
use yarixos_gfx::{Color, View};
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

#[derive(Clone)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub pixels: Vec<u32>,
}
impl Image {
    pub fn view(&self) -> View<'_> {
        View::new(&self.pixels, self.w, self.h, self.w as usize).unwrap()
    }
}
fn dimensions(w: usize, h: usize, left: usize) -> Option<()> {
    (w > 0 && h > 0 && w <= 4096 && h <= 4096 && w * h <= left.min(2_100_000)).then_some(())
}
pub fn decode(bytes: &[u8], left: usize) -> Option<Image> {
    if bytes.starts_with(b"RIFF") {
        let (w, h, rgba) = yarix_webp::decode(bytes, left.min(2_100_000))?;
        return Some(Image {
            w: w as i32,
            h: h as i32,
            pixels: rgba
                .chunks_exact(4)
                .map(|p| Color::rgba(p[0], p[1], p[2], p[3]).0)
                .collect(),
        });
    }
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<')
        || bytes.starts_with(&[239, 187, 191])
    {
        return crate::svg::decode(bytes, left);
    }
    if bytes.starts_with(&[255, 216]) {
        let opts = DecoderOptions::default()
            .set_max_width(4096)
            .set_max_height(4096)
            .jpeg_set_max_scans(32)
            .jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut d = JpegDecoder::new_with_options(ZCursor::new(bytes), opts);
        d.decode_headers().ok()?;
        let info = d.info()?;
        let (w, h) = (info.width as usize, info.height as usize);
        dimensions(w, h, left)?;
        let rgb = d.decode().ok()?;
        if rgb.len() != w * h * 3 {
            return None;
        }
        return Some(Image {
            w: w as i32,
            h: h as i32,
            pixels: rgb
                .chunks_exact(3)
                .map(|p| Color::rgb(p[0], p[1], p[2]).0)
                .collect(),
        });
    }
    png(bytes, left)
}
fn num(b: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize)
}
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let (x, y, z) = (
        (p - a as i32).abs(),
        (p - b as i32).abs(),
        (p - c as i32).abs(),
    );
    if x <= y && x <= z {
        a
    } else if y <= z {
        b
    } else {
        c
    }
}
// Non-interlaced eight-bit PNG. Reconstruct scanlines in place.
fn png(bytes: &[u8], left: usize) -> Option<Image> {
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let (mut data, mut palette, mut alpha) = (Vec::new(), &[][..], &[][..]);
    let mut header = None;
    loop {
        let n = num(rest)?;
        let chunk = rest.get(4..8 + n)?;
        if yarixos_flate::crc32::crc32(chunk) as usize != num(rest.get(8 + n..)?)? {
            return None;
        }
        let v = &chunk[4..];
        rest = rest.get(12 + n..)?;
        match &chunk[..4] {
            b"IHDR" if header.is_none() && n == 13 => {
                let (w, h) = (num(v)?, num(&v[4..])?);
                dimensions(w, h, left)?;
                if v[8] != 8 || v[10..] != [0, 0, 0] {
                    return None;
                }
                let channels = match v[9] {
                    0 | 3 => 1,
                    2 => 3,
                    4 => 2,
                    6 => 4,
                    _ => return None,
                };
                header = Some((w, h, channels, v[9]));
            }
            b"PLTE" => palette = v,
            b"tRNS" => alpha = v,
            b"IDAT" => data.extend_from_slice(v),
            b"IEND" => break,
            _ if chunk[0].is_ascii_uppercase() => return None,
            _ => {}
        }
    }
    let (w, h, c, kind) = header?;
    let stride = w * c + 1;
    let (mut buf, _) = yarixos_flate::zlib::decompress(&data, stride * h).ok()?;
    if buf.len() != stride * h {
        return None;
    }
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = y * stride;
        for i in row + 1..row + stride {
            let a = if i > row + c { buf[i - c] } else { 0 };
            let b = if y > 0 { buf[i - stride] } else { 0 };
            let d = if y > 0 && i > row + c {
                buf[i - stride - c]
            } else {
                0
            };
            buf[i] = buf[i].wrapping_add(match buf[row] {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => paeth(a, b, d),
                _ => return None,
            });
        }
        for p in buf[row + 1..row + stride].chunks_exact(c) {
            let k = p[0] as usize;
            pixels.push(
                match kind {
                    0 => Color::rgba(p[0], p[0], p[0], if alpha == [0, p[0]] { 0 } else { 255 }),
                    2 => Color::rgba(
                        p[0],
                        p[1],
                        p[2],
                        if alpha == [0, p[0], 0, p[1], 0, p[2]] {
                            0
                        } else {
                            255
                        },
                    ),
                    3 => {
                        let rgb = palette.get(k * 3..k * 3 + 3)?;
                        Color::rgba(rgb[0], rgb[1], rgb[2], *alpha.get(k).unwrap_or(&255))
                    }
                    4 => Color::rgba(p[0], p[0], p[0], p[1]),
                    _ => Color::rgba(p[0], p[1], p[2], p[3]),
                }
                .0,
            );
        }
    }
    Some(Image {
        w: w as i32,
        h: h as i32,
        pixels,
    })
}
