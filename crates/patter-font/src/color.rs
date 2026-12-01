//! Color glyphs (M7, `PLAN.md` 8.7): which text asks for emoji presentation,
//! and scaling a color image (Turbo Ferret's `Font::color_glyph`: an `sbix` or
//! `CBDT` bitmap at its strike's size, or `COLR` layers) to the cells.

use alloc::vec;
use alloc::vec::Vec;

use patter_unicode::GraphemeBreak;

/// Emoji modifiers (skin tones).
fn is_modifier(c: char) -> bool {
    matches!(c, '\u{1F3FB}'..='\u{1F3FF}')
}

/// True if a cluster (or a single code point) is drawn as a color emoji
/// when a color font has it (UTS #51): VS16 asks for it and VS15 for text;
/// otherwise a base that defaults to emoji presentation (Emoji_Presentation,
/// which includes the regional indicators of flags), or a pictographic base
/// with a skin tone or a ZWJ sequence after it. Keycaps (`1` U+FE0F U+20E3)
/// ask with VS16. Everything else is text, drawn from outline fonts.
pub fn wants_emoji(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(base) = chars.next() else { return false };
    let mut rest = chars.clone();
    if rest.any(|c| c == '\u{FE0E}') {
        return false;
    }
    if chars.clone().any(|c| c == '\u{FE0F}') {
        return true;
    }
    let p = patter_unicode::props(base);
    if p.is_emoji_presentation() || p.grapheme_break() == GraphemeBreak::RegionalIndicator {
        return true;
    }
    p.is_extended_pictographic() && chars.any(|c| is_modifier(c) || c == '\u{200D}')
}

/// Scales a premultiplied RGBA image from `sw × sh` to `dw × dh` with a box
/// filter (each destination pixel the area-weighted average of the source
/// pixels under it; upscaling repeats pixels, blended at the seams). Weights
/// are in 1/256 of a source pixel, so the result is exact integer arithmetic
/// on every platform.
pub fn resample(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw.max(1) as usize, dh.max(1) as usize);
    if src.len() < sw * sh * 4 || sw == 0 || sh == 0 {
        return vec![0; dw * dh * 4];
    }
    if (sw, sh) == (dw, dh) {
        return src[..sw * sh * 4].to_vec();
    }
    let xs = weights(sw, dw);
    let ys = weights(sh, dh);
    // Horizontal pass into u32 rows (× 256), then vertical.
    let mut mid = vec![0u32; dw * sh * 4];
    for y in 0..sh {
        let row = &src[y * sw * 4..(y + 1) * sw * 4];
        for (x, taps) in xs.iter().enumerate() {
            let mut acc = [0u32; 4];
            for &(i, w) in taps {
                for k in 0..4 {
                    acc[k] += row[i * 4 + k] as u32 * w;
                }
            }
            mid[(y * dw + x) * 4..][..4].copy_from_slice(&acc);
        }
    }
    let mut out = vec![0u8; dw * dh * 4];
    for (y, taps) in ys.iter().enumerate() {
        for x in 0..dw {
            let mut acc = [0u64; 4];
            for &(i, w) in taps {
                for k in 0..4 {
                    acc[k] += mid[(i * dw + x) * 4 + k] as u64 * w as u64;
                }
            }
            for k in 0..4 {
                // Each pass's weights sum to 256: divide by 65536, rounded.
                out[(y * dw + x) * 4 + k] = ((acc[k] + 32768) >> 16).min(255) as u8;
            }
        }
        // Premultiplied: no channel above alpha (rounding could make one).
        for x in 0..dw {
            let p = &mut out[(y * dw + x) * 4..][..4];
            let a = p[3];
            for c in &mut p[..3] {
                *c = (*c).min(a);
            }
        }
    }
    out
}

/// For each of `d` destination pixels, the source pixels it covers and their
/// weights, summing to 256.
fn weights(s: usize, d: usize) -> Vec<Vec<(usize, u32)>> {
    let mut out = Vec::with_capacity(d);
    for j in 0..d {
        // Destination pixel j covers source [j·s/d, (j+1)·s/d), in 1/d units.
        let (lo, hi) = (j * s, (j + 1) * s);
        let mut taps: Vec<(usize, u32)> = Vec::new();
        let mut i = lo / d;
        while i * d < hi {
            let a = (i * d).max(lo);
            let b = ((i + 1) * d).min(hi);
            if b > a {
                taps.push((i.min(s - 1), (b - a) as u32));
            }
            i += 1;
        }
        // Integer weights summing to exactly 256 (the remainder to the largest).
        let total = (hi - lo) as u64;
        let mut ws: Vec<u32> = taps.iter().map(|&(_, w)| (w as u64 * 256 / total) as u32).collect();
        let sum: u32 = ws.iter().sum();
        if let Some(m) = (0..ws.len()).max_by_key(|&k| taps[k].1) {
            ws[m] += 256 - sum;
        }
        out.push(taps.iter().zip(ws).map(|(&(i, _), w)| (i, w)).collect());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation() {
        for e in ["😀", "❤\u{FE0F}", "🇺🇸", "👍🏽", "👨\u{200D}👩\u{200D}👧", "1\u{FE0F}\u{20E3}", "🇺"]
        {
            assert!(wants_emoji(e), "{e:?}");
        }
        for t in ["A", "❤", "😀\u{FE0E}", "©", "1\u{20E3}", "中", "é", ""] {
            assert!(!wants_emoji(t), "{t:?}");
        }
    }

    #[test]
    fn resampling() {
        // 2×2 → 1×1: the average.
        let src = [255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 0, 255];
        assert_eq!(resample(&src, 2, 2, 1, 1), [64, 64, 0, 128]);
        // 1×1 → 3×2: repeated.
        assert_eq!(resample(&[10, 20, 30, 40], 1, 1, 3, 2), [10, 20, 30, 40].repeat(6));
        // An opaque image stays opaque at any scale, and premultiplied.
        let opaque: Vec<u8> = (0..7 * 5).flat_map(|i| [(i * 7) as u8, 100, 3, 255]).collect();
        for (w, h) in [(3, 2), (11, 9), (7, 5), (1, 1)] {
            let out = resample(&opaque, 7, 5, w, h);
            assert!(out.chunks(4).all(|p| p[3] == 255), "{w}×{h}");
        }
        assert_eq!(resample(&[1, 2], 3, 3, 2, 2), [0; 16], "short input");
    }
}
