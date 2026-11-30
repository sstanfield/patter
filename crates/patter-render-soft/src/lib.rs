//! A CPU [`Renderer`]: draws frames into an RGBA buffer. Used for golden
//! images (`tests/golden`) and as the reference the GPU backends are compared
//! with (`--check`, M4). The drawing rules here are the specification of what
//! a frame looks like; GPU shaders reproduce them.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use patter_render::{AtlasFormat, AtlasUpdate, BgInstance, Frame, GlyphInstance, RectInstance, Renderer, Rgba, Size};

struct Page {
    format: AtlasFormat,
    size: u32,
    data: Vec<u8>,
}

/// The software renderer. After [`Renderer::end_frame`], [`pixels`](Self::pixels)
/// holds the image (RGBA, opaque, row-major).
pub struct SoftRenderer {
    size: Size,
    pixels: Vec<u8>,
    pages: Vec<Option<Page>>,
    gamma: [u8; 256],
    gamma_of: f32,
}

impl core::fmt::Debug for SoftRenderer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SoftRenderer").field("size", &self.size).finish_non_exhaustive()
    }
}

impl Default for SoftRenderer {
    fn default() -> Self {
        SoftRenderer { size: Size::default(), pixels: Vec::new(), pages: Vec::new(), gamma: [0; 256], gamma_of: 0.0 }
    }
}

impl SoftRenderer {
    /// A renderer with no image yet.
    pub fn new() -> SoftRenderer {
        SoftRenderer::default()
    }

    /// The image size.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The image: `w × h × 4` bytes, RGBA.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgba) {
        let (w, h) = (self.size.w as i32, self.size.h as i32);
        let (x0, x1, y0, y1) = (x0.clamp(0, w), x1.clamp(0, w), y0.clamp(0, h), y1.clamp(0, h));
        for y in y0..y1 {
            let row = (y * w) as usize * 4;
            for x in x0..x1 {
                let i = row + x as usize * 4;
                self.pixels[i..i + 4].copy_from_slice(&c);
            }
        }
    }

    fn set_gamma(&mut self, g: f32) {
        if g == self.gamma_of && self.gamma[255] == 255 {
            return;
        }
        self.gamma_of = g;
        let inv = if g.is_finite() && g > 0.0 { 1.0 / g } else { 1.0 };
        for (i, v) in self.gamma.iter_mut().enumerate() {
            *v = (powf(i as f32 / 255.0, inv) * 255.0 + 0.5) as u8;
        }
    }
}

/// `x^y` for `x` in [0, 1] (no libm in no_std): exp(y · ln x) by series.
fn powf(x: f32, y: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if y == 1.0 || x >= 1.0 {
        return x.min(1.0);
    }
    // x = m · 2^-e with m in [0.5, 1), so the series below converges fast
    // (|z| <= 1/3; near 0 it would need thousands of terms).
    let (mut m, mut e) = (x, 0);
    while m < 0.5 {
        m *= 2.0;
        e += 1;
    }
    // ln m via atanh series: ln m = 2 atanh((m - 1) / (m + 1)).
    let z = (m - 1.0) / (m + 1.0);
    let (z2, mut term, mut ln) = (z * z, z, 0.0f32);
    for k in 0..12 {
        ln += term / (2 * k + 1) as f32;
        term *= z2;
    }
    let ln = 2.0 * ln - e as f32 * core::f32::consts::LN_2;
    let t = ln * y;
    // exp(t) for t <= 0: exp(t) = exp(r) · 2^-n with r in (-ln 2, 0], so the
    // series neither cancels nor needs many terms.
    let mut n = 0;
    let mut r = t;
    while r <= -core::f32::consts::LN_2 && n < 150 {
        r += core::f32::consts::LN_2;
        n += 1;
    }
    let (mut sum, mut term) = (1.0f32, 1.0f32);
    for k in 1..12 {
        term *= r / k as f32;
        sum += term;
    }
    for _ in 0..n {
        sum *= 0.5;
    }
    sum.clamp(0.0, 1.0)
}

/// Blends `c` over a pixel with coverage `a` (0 to 255).
#[inline]
fn blend(dst: &mut [u8], c: Rgba, a: u8) {
    let a = a as u32;
    for k in 0..3 {
        dst[k] = ((c[k] as u32 * a + dst[k] as u32 * (255 - a) + 127) / 255) as u8;
    }
    dst[3] = 255;
}

/// Whether the decoration pattern covers pixel column `x` (absolute) and row
/// `dy` of a rectangle `h` high. The shaders implement the same rules.
pub fn rect_covers(style: u8, x: i32, dy: i32, h: i32) -> bool {
    match style {
        RectInstance::DOUBLE => {
            let t = (h / 3).max(1);
            dy < t || dy >= h - t
        }
        RectInstance::CURLY => {
            let t = (h / 3).max(1);
            let period = 4 * t;
            let amp = h - t;
            let p = x.rem_euclid(period);
            let half = period / 2;
            let tri = if p < half { p } else { period - p };
            let off = amp * tri / half;
            dy >= off && dy < off + t
        }
        RectInstance::DOTTED => x.div_euclid(h.max(1)).rem_euclid(2) == 0,
        RectInstance::DASHED => {
            let u = h.max(2);
            x.rem_euclid(5 * u) < 3 * u
        }
        _ => true,
    }
}

impl Renderer for SoftRenderer {
    fn begin_frame(&mut self, viewport: Size, clear: Rgba) {
        if self.size != viewport {
            self.size = viewport;
            self.pixels = vec![0; viewport.w as usize * viewport.h as usize * 4];
        }
        for p in self.pixels.as_chunks_mut::<4>().0 {
            p.copy_from_slice(&clear);
        }
    }

    fn create_atlas_page(&mut self, page: u8, format: AtlasFormat, size: u32) {
        let i = page as usize;
        if self.pages.len() <= i {
            self.pages.resize_with(i + 1, || None);
        }
        self.pages[i] = Some(Page { format, size, data: vec![0; (size * size) as usize * format.bytes()] });
    }

    fn update_atlas(&mut self, u: &AtlasUpdate) {
        let Some(Some(page)) = self.pages.get_mut(u.page as usize) else { return };
        let bpp = page.format.bytes();
        let size = page.size as usize;
        let row = u.w as usize * bpp;
        for r in 0..u.h as usize {
            let y = u.y as usize + r;
            if y >= size || u.x as usize + u.w as usize > size {
                break;
            }
            let dst = (y * size + u.x as usize) * bpp;
            page.data[dst..dst + row].copy_from_slice(&u.data[r * row..(r + 1) * row]);
        }
    }

    fn draw_grid(&mut self, f: &Frame<'_>) {
        self.set_gamma(f.font_gamma);
        let (cw, ch) = (f.cell.width as i32, f.cell.height as i32);
        let (px, py) = (f.padding.left as i32, f.padding.top as i32);
        let (vw, vh) = (f.viewport.w as i32, f.viewport.h as i32);
        for b in f.bg {
            let x0 = px + b.col as i32 * cw;
            let y0 = py + b.row as i32 * ch;
            let x1 = if b.flags & BgInstance::EXTEND_RIGHT != 0 { vw } else { x0 + b.span as i32 * cw };
            let y1 = if b.flags & BgInstance::EXTEND_DOWN != 0 { vh } else { y0 + ch };
            self.fill(x0, y0, x1, y1, b.color);
        }
        for g in f.glyphs {
            self.draw_glyph(g);
        }
        for d in f.decorations {
            let (x0, y0) = (d.pos[0] as i32, d.pos[1] as i32);
            let (w, h) = (d.size[0] as i32, d.size[1] as i32);
            for dy in 0..h {
                for dx in 0..w {
                    if rect_covers(d.style, x0 + dx, dy, h) {
                        self.fill(x0 + dx, y0 + dy, x0 + dx + 1, y0 + dy + 1, d.color);
                    }
                }
            }
        }
    }

    fn end_frame(&mut self) {}
}

impl SoftRenderer {
    fn draw_glyph(&mut self, g: &GlyphInstance) {
        let Some(Some(page)) = self.pages.get(g.page as usize) else { return };
        let size = page.size as i32;
        let (vw, vh) = (self.size.w as i32, self.size.h as i32);
        for dy in 0..g.size[1] as i32 {
            let (y, sy) = (g.pos[1] as i32 + dy, g.uv[1] as i32 + dy);
            if y < 0 || y >= vh || sy >= size {
                continue;
            }
            for dx in 0..g.size[0] as i32 {
                let (x, sx) = (g.pos[0] as i32 + dx, g.uv[0] as i32 + dx);
                if x < 0 || x >= vw || sx >= size {
                    continue;
                }
                let i = ((y * vw + x) * 4) as usize;
                match page.format {
                    AtlasFormat::R8 => {
                        let a = self.gamma[page.data[(sy * size + sx) as usize] as usize];
                        if a > 0 {
                            blend(&mut self.pixels[i..i + 4], g.color, a);
                        }
                    }
                    AtlasFormat::Rgba8 => {
                        // Premultiplied: dst = src + dst × (1 − a).
                        let s = ((sy * size + sx) * 4) as usize;
                        let src = &page.data[s..s + 4];
                        let a = src[3] as u32;
                        for k in 0..3 {
                            let d = self.pixels[i + k] as u32;
                            self.pixels[i + k] = (src[k] as u32 + (d * (255 - a) + 127) / 255).min(255) as u8;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamma_curve() {
        assert!((powf(0.25, 0.5) - 0.5).abs() < 1e-4);
        assert!((powf(0.5, 1.0 / 1.4) - 0.6095).abs() < 1e-3);
        // Every coverage value, against the platform's pow (the GPU's), for
        // the gammas people use. The series once diverged near 0.
        extern crate std;
        for g in [0.5f32, 1.0, 1.4, 1.8, 2.2, 3.0] {
            for i in 0..=255 {
                let x = i as f32 / 255.0;
                let (got, want) = (powf(x, 1.0 / g), std::primitive::f32::powf(x, 1.0 / g));
                assert!((got - want).abs() < 2e-6, "{x}^(1/{g}): {got} vs {want}");
            }
        }
        let mut r = SoftRenderer::new();
        r.set_gamma(1.0);
        assert!(r.gamma.iter().enumerate().all(|(i, v)| *v as usize == i));
    }

    #[test]
    fn patterns() {
        // Double: top and bottom thirds.
        assert!(rect_covers(RectInstance::DOUBLE, 0, 0, 3) && !rect_covers(RectInstance::DOUBLE, 0, 1, 3));
        // Dashed with h = 1: 6 on, 4 off.
        let on: Vec<bool> = (0..10).map(|x| rect_covers(RectInstance::DASHED, x, 0, 1)).collect();
        assert_eq!(on, [true, true, true, true, true, true, false, false, false, false]);
        // Dotted: alternating squares of side h, continuous across x = 0.
        let dots: Vec<bool> = (-4..4).map(|x| rect_covers(RectInstance::DOTTED, x, 0, 2)).collect();
        assert_eq!(dots, [true, true, false, false, true, true, false, false]);
        // Curly: one pixel per column in a 3-high wave of thickness 1.
        for x in 0..8 {
            assert_eq!((0..3).filter(|&dy| rect_covers(RectInstance::CURLY, x, dy, 3)).count(), 1);
        }
    }
}
