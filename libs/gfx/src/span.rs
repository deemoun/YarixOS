//! Row ("span") kernels: the integer hot loops every drawing operation ends up in.
//!
//! They work on plain slices, are branch-light, and are written so LLVM auto-vectorizes them
//! (NEON on aarch64). Callers have already clipped, so no bounds logic lives here.

use crate::color::{blend_over, mul_alpha};

/// Pixels checked together by the opacity fast paths.
const CHUNK: usize = 16;

/// Source-over of a solid premultiplied color across a span.
#[inline]
pub(crate) fn blend_solid(dst: &mut [u32], c: u32) {
    let ia = 255 - (c >> 24);
    for d in dst {
        *d = c + mul_alpha(*d, ia);
    }
}

/// Fills (opaque color) or blends (translucent) a solid color across a span.
#[inline]
pub(crate) fn paint_solid(dst: &mut [u32], c: u32) {
    if c >= 0xFF00_0000 {
        dst.fill(c);
    } else if c != 0 {
        blend_solid(dst, c);
    }
}

#[inline(always)]
fn blend_chunk(d: &mut [u32], s: &[u32]) {
    for (d, &s) in d.iter_mut().zip(s) {
        *d = blend_over(*d, s);
    }
}

/// Source-over of `src` onto `dst` (same length). Chunks that are fully opaque are copied and
/// chunks that are fully transparent are skipped, which makes typical window content (opaque
/// interior, transparent corners/shadows) close to memcpy speed.
pub(crate) fn blend_over_span(dst: &mut [u32], src: &[u32]) {
    let n = dst.len().min(src.len());
    let (dst, src) = (&mut dst[..n], &src[..n]);
    let (dc, drem) = dst.as_chunks_mut::<CHUNK>();
    let (sc, srem) = src.as_chunks::<CHUNK>();
    for (d, s) in dc.iter_mut().zip(sc) {
        let mut and = u32::MAX;
        let mut or = 0;
        for &p in s {
            and &= p;
            or |= p;
        }
        if and >= 0xFF00_0000 {
            d.copy_from_slice(s);
        } else if or != 0 {
            #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
            neon_over(d, s);
            #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
            sse_over(d, s);
            #[cfg(not(any(all(target_arch = "aarch64", target_feature = "neon"),
                          all(target_arch = "x86_64", target_feature = "sse2"))))]
            blend_chunk(d, s);
        }
    }
    blend_chunk(drem, srem);
}

/// Deinterleave sixteen premultiplied pixels and scale all four channels
/// by the same inverse alpha vector. Keep the scalar /255 rounding exactly.
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[inline(always)]
fn neon_over(dst: &mut [u32; 16], src: &[u32; 16]) {
    use core::arch::aarch64::*;
    // SAFETY: NEON is enabled for this target. Each load/store accesses
    // exactly 64 bytes in its own array. The arrays cannot alias.
    unsafe {
        let s = vld4q_u8(src.as_ptr().cast());
        let d = vld4q_u8(dst.as_ptr().cast());
        let a = vmvnq_u8(s.3);
        let scale = |x: uint8x8_t, y: uint8x8_t| {
            let t = vmlal_u8(vdupq_n_u16(128), x, y);
            vshrn_n_u16::<8>(vsraq_n_u16::<8>(t, t))
        };
        let channel = |x: uint8x16_t, y: uint8x16_t| {
            vaddq_u8(
                x,
                vcombine_u8(
                    scale(vget_low_u8(y), vget_low_u8(a)),
                    scale(vget_high_u8(y), vget_high_u8(a)),
                ),
            )
        };
        vst4q_u8(
            dst.as_mut_ptr().cast(),
            uint8x16x4_t(
                channel(s.0, d.0),
                channel(s.1, d.1),
                channel(s.2, d.2),
                channel(s.3, d.3),
            ),
        );
    }
}

/// Source-over of `src` scaled by a global `opacity` (0..=255).
pub(crate) fn blend_over_opacity_span(dst: &mut [u32], src: &[u32], opacity: u32) {
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = blend_over(*d, mul_alpha(s, opacity));
    }
}

/// Paints color `c` through an 8-bit coverage mask (`mask.len() == dst.len()`).
pub(crate) fn blend_mask_span(dst: &mut [u32], mask: &[u8], c: u32) {
    if c >= 0xFF00_0000 {
        // Opaque color: full coverage is a plain store, zero coverage leaves dst alone.
        for (d, &m) in dst.iter_mut().zip(mask) {
            let m = m as u32;
            let s = mul_alpha(c, m);
            *d = s + mul_alpha(*d, 255 - m);
        }
    } else {
        for (d, &m) in dst.iter_mut().zip(mask) {
            let s = mul_alpha(c, m as u32);
            *d = s + mul_alpha(*d, 255 - (s >> 24));
        }
    }
}

/// Like [`blend_mask_span`] but maps every coverage value through `lut` first (text gamma).
pub(crate) fn blend_mask_span_lut(dst: &mut [u32], mask: &[u8], lut: &[u8; 256], c: u32) {
    for (d, &m) in dst.iter_mut().zip(mask) {
        let s = mul_alpha(c, lut[m as usize] as u32);
        *d = s + mul_alpha(*d, 255 - (s >> 24));
    }
}

/// Paints color `c` at one pixel with coverage `cov` (0..=255).
#[inline(always)]
pub(crate) fn blend_px(d: &mut u32, c: u32, cov: u32) {
    let s = mul_alpha(c, cov);
    *d = s + mul_alpha(*d, 255 - (s >> 24));
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn rng(seed: &mut u32) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed
    }

    fn rand_px(seed: &mut u32) -> u32 {
        let a = match rng(seed) % 4 {
            0 => 0,
            1 => 255,
            _ => rng(seed) & 255,
        };
        crate::Color::rgba(rng(seed) as u8, rng(seed) as u8, rng(seed) as u8, a as u8).0
    }

    #[test]
    fn over_span_fast_paths_match_slow_path() {
        let mut seed = 99;
        for len in [0usize, 1, 15, 16, 17, 33, 64, 100] {
            for pattern in 0..4 {
                let src: Vec<u32> = (0..len)
                    .map(|i| match pattern {
                        0 => 0xFF00_0000 | rng(&mut seed) & 0xFF_FFFF,
                        1 => 0,
                        2 => {
                            if i < 20 {
                                0xFFFF_FFFF
                            } else {
                                rand_px(&mut seed)
                            }
                        }
                        _ => rand_px(&mut seed),
                    })
                    .collect();
                let base: Vec<u32> = (0..len).map(|_| rand_px(&mut seed)).collect();
                let mut fast = base.clone();
                blend_over_span(&mut fast, &src);
                let slow: Vec<u32> = base
                    .iter()
                    .zip(&src)
                    .map(|(&d, &s)| blend_over(d, s))
                    .collect();
                assert_eq!(fast, slow);
                let mut op = base.clone();
                blend_over_opacity_span(&mut op, &src, 255);
                assert_eq!(op, slow);
            }
        }
    }

    #[test]
    fn mask_span_matches_per_pixel() {
        let mut seed = 7;
        for c in [0xFF20_4080u32, 0x8040_2010, 0] {
            let mask: Vec<u8> = (0..50).map(|_| rng(&mut seed) as u8).collect();
            let base: Vec<u32> = (0..50).map(|_| rand_px(&mut seed)).collect();
            let mut a = base.clone();
            blend_mask_span(&mut a, &mask, c);
            for i in 0..50 {
                let mut d = base[i];
                blend_px(&mut d, c, mask[i] as u32);
                assert_eq!(a[i], d);
            }
        }
    }

    #[test]
    fn solid() {
        let mut v = [0xFF00_0000u32; 5];
        paint_solid(&mut v, 0x8080_8080);
        assert_eq!(v[0], 0xFF80_8080);
        paint_solid(&mut v, 0xFF11_2233);
        assert_eq!(v, [0xFF11_2233; 5]);
        paint_solid(&mut v, 0);
        assert_eq!(v, [0xFF11_2233; 5]);
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
#[inline(always)]
fn sse_over(dst: &mut [u32; 16], src: &[u32; 16]) {
    use core::arch::x86_64::*;
    for (d,s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        // SAFETY: SSE2 is enabled, and both unaligned accesses cover exactly four pixels.
        unsafe {
            let fg = _mm_loadu_si128(s.as_ptr().cast());
            let bg = _mm_loadu_si128(d.as_ptr().cast());
            let zero = _mm_setzero_si128();
            let scale = |x, y| {
                let a = _mm_shufflehi_epi16::<255>(_mm_shufflelo_epi16::<255>(x));
                let inv = _mm_sub_epi16(_mm_set1_epi16(255), a);
                let t = _mm_add_epi16(_mm_mullo_epi16(y, inv), _mm_set1_epi16(128));
                _mm_srli_epi16::<8>(_mm_add_epi16(t, _mm_srli_epi16::<8>(t)))
            };
            let lo = scale(_mm_unpacklo_epi8(fg, zero), _mm_unpacklo_epi8(bg, zero));
            let hi = scale(_mm_unpackhi_epi8(fg, zero), _mm_unpackhi_epi8(bg, zero));
            _mm_storeu_si128(d.as_mut_ptr().cast(), _mm_add_epi8(fg, _mm_packus_epi16(lo,hi)));
        }
    }
}
