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
    // The dev profile runs under TCG in our guest tests. Its emulated
    // widening multiplies cost more than the packed integer loop below.
    #[cfg(all(target_arch = "aarch64", target_feature = "neon", not(debug_assertions)))]
    let dst = {
        use core::arch::aarch64::*;
        let (blocks, tail) = dst.as_chunks_mut::<4>();
        // SAFETY: NEON is enabled and each block spans exactly 16 bytes.
        // Constant alpha applies to every byte, so no deinterleave is needed.
        unsafe {
            let k = vdup_n_u8(255 - (c >> 24) as u8);
            let fg = vreinterpretq_u8_u32(vdupq_n_u32(c));
            let scale = |v| {
                let x = vmull_u8(v, k);
                vraddhn_u16(x, vrshrq_n_u16::<8>(x))
            };
            for block in blocks {
                let bg = vld1q_u8(block.as_ptr().cast());
                let faded = vcombine_u8(scale(vget_low_u8(bg)), scale(vget_high_u8(bg)));
                vst1q_u8(block.as_mut_ptr().cast(), vaddq_u8(fg, faded));
            }
        }
        tail
    };
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let dst = {
        let (blocks, tail) = dst.as_chunks_mut::<16>();
        for block in blocks {
            over_block(block, &[c; 16], 255);
        }
        tail
    };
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
            over_block(d, s, 255);
        }
    }
    blend_chunk(drem, srem);
}

#[inline(always)]
fn over_block(dst: &mut [u32; 16], src: &[u32; 16], opacity: u32) {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    neon_over(dst, src, opacity);
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    x86_over(dst, src, opacity);
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2")
    )))]
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = blend_over(*d, mul_alpha(s, opacity));
    }
}

/// Deinterleave sixteen premultiplied pixels and scale all four channels
/// by the same inverse alpha vector. Keep the scalar /255 rounding exactly.
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[inline(always)]
fn neon_over(dst: &mut [u32; 16], src: &[u32; 16], opacity: u32) {
    use core::arch::aarch64::*;
    // SAFETY: NEON is enabled for this target. Each load/store accesses
    // exactly 64 bytes in its own array. The arrays cannot alias.
    unsafe {
        let s = vld4q_u8(src.as_ptr().cast());
        let d = vld4q_u8(dst.as_ptr().cast());

        let scale = |x: uint8x8_t, y: uint8x8_t| {
            let t = vmlal_u8(vdupq_n_u16(128), x, y);
            vshrn_n_u16::<8>(vsraq_n_u16::<8>(t, t))
        };
        let fade = |v: uint8x16_t| {
            if opacity == 255 {
                return v;
            }
            let k = vdup_n_u8(opacity as u8);
            vcombine_u8(scale(vget_low_u8(v), k), scale(vget_high_u8(v), k))
        };
        let alpha = fade(s.3);
        let a = vmvnq_u8(alpha);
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
                channel(fade(s.0), d.0),
                channel(fade(s.1), d.1),
                channel(fade(s.2), d.2),
                channel(alpha, d.3),
            ),
        );
    }
}

/// Source-over of `src` scaled by a global `opacity` (0..=255).
pub(crate) fn blend_over_opacity_span(dst: &mut [u32], src: &[u32], opacity: u32) {
    let n = dst.len().min(src.len());
    let (blocks, dst) = dst[..n].as_chunks_mut::<16>();
    let (source, src) = src[..n].as_chunks::<16>();
    for (d, s) in blocks.iter_mut().zip(source) {
        over_block(d, s, opacity);
    }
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
                for a in [0, 1, 63, 128, 200, 254] {
                    let mut got = base.clone();
                    blend_over_opacity_span(&mut got, &src, a);
                    let expected: Vec<_> = base
                        .iter()
                        .zip(&src)
                        .map(|(&d, &s)| blend_over(d, mul_alpha(s, a)))
                        .collect();
                    assert_eq!(got, expected);
                }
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
        let mut seed = 41;
        for a in 0..=255 {
            let c = mul_alpha(0xffab129e, a);
            let mut fast: Vec<_> = (0..35).map(|_| rand_px(&mut seed)).collect();
            let expected: Vec<_> = fast.iter().map(|&d| blend_over(d, c)).collect();
            blend_solid(&mut fast, c);
            assert_eq!(fast, expected);
        }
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
fn x86_over(dst: &mut [u32; 16], src: &[u32; 16], opacity: u32) {
    use core::arch::x86_64::*;
    // Unpack each BGRA pixel into four adjacent words. AVX2 keeps both
    // halves lane-local, including the final pack. Never assume AVX state
    // is saved on a baseline SSE2 target.
    macro_rules! kernel {
        ($width:literal,$load:ident,$store:ident,$splat:ident,$add:ident,$sub:ident,$mul:ident,$shr:ident,$low:ident,$high:ident,$lo:ident,$hi:ident,$pack:ident) => {
            for (d, s) in dst.chunks_exact_mut($width).zip(src.chunks_exact($width)) {
                // SAFETY: the compile-time target enables these instructions.
                // Each unaligned load/store covers one complete disjoint chunk.
                unsafe {
                    let fg = $load(s.as_ptr().cast());
                    let bg = $load(d.as_ptr().cast());
                    let zero = $splat(0);
                    let scale = |v, k| {
                        let t = $add($mul(v, k), $splat(128));
                        $shr::<8>($add(t, $shr::<8>(t)))
                    };
                    let over = |x, y| {
                        let x = if opacity == 255 {
                            x
                        } else {
                            scale(x, $splat(opacity as i16))
                        };
                        let a = $high::<255>($low::<255>(x));
                        $add(x, scale(y, $sub($splat(255), a)))
                    };
                    let low = over($lo(fg, zero), $lo(bg, zero));
                    let high = over($hi(fg, zero), $hi(bg, zero));
                    $store(d.as_mut_ptr().cast(), $pack(low, high));
                }
            }
        };
    }
    #[cfg(not(target_feature = "avx2"))]
    kernel!(
        4,
        _mm_loadu_si128,
        _mm_storeu_si128,
        _mm_set1_epi16,
        _mm_add_epi16,
        _mm_sub_epi16,
        _mm_mullo_epi16,
        _mm_srli_epi16,
        _mm_shufflelo_epi16,
        _mm_shufflehi_epi16,
        _mm_unpacklo_epi8,
        _mm_unpackhi_epi8,
        _mm_packus_epi16
    );
    #[cfg(target_feature = "avx2")]
    kernel!(
        8,
        _mm256_loadu_si256,
        _mm256_storeu_si256,
        _mm256_set1_epi16,
        _mm256_add_epi16,
        _mm256_sub_epi16,
        _mm256_mullo_epi16,
        _mm256_srli_epi16,
        _mm256_shufflelo_epi16,
        _mm256_shufflehi_epi16,
        _mm256_unpacklo_epi8,
        _mm256_unpackhi_epi8,
        _mm256_packus_epi16
    );
}
