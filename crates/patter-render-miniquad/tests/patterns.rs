//! The decoration shader's arithmetic (`RECT_FS`), restated in Rust with a
//! division one ulp low (what a GPU computing `a * (1 / b)` may return), must
//! agree with the soft renderer's `rect_covers` everywhere. A plain
//! `floor(a / b)` does not survive that division.

use patter_render::RectInstance;
use patter_render_soft::rect_covers;

/// `a / b` rounded one ulp towards zero... or not at all.
fn div(a: f32, b: f32, sloppy: bool) -> f32 {
    let q = a / b;
    if sloppy && q != 0.0 { if q > 0.0 { q.next_down() } else { q.next_up() } } else { q }
}

fn idiv(a: f32, b: f32, sloppy: bool) -> f32 {
    div(a + 0.5, b, sloppy).floor()
}

fn imod(a: f32, b: f32, sloppy: bool) -> f32 {
    a - b * idiv(a, b, sloppy)
}

/// `RECT_FS`, line for line.
fn shader(style: u8, x: f32, dy: f32, h: f32, sloppy: bool) -> bool {
    match style {
        RectInstance::DOUBLE => {
            let t = idiv(h, 3.0, sloppy).max(1.0);
            dy < t || dy >= h - t
        }
        RectInstance::CURLY => {
            let t = idiv(h, 3.0, sloppy).max(1.0);
            let (period, half) = (4.0 * t, 2.0 * t);
            let p = imod(x, period, sloppy);
            let tri = if p < half { p } else { period - p };
            let off = idiv((h - t) * tri, half, sloppy);
            dy >= off && dy < off + t
        }
        RectInstance::DOTTED => imod(idiv(x, h.max(1.0), sloppy), 2.0, sloppy) < 0.5,
        RectInstance::DASHED => {
            let u = h.max(2.0);
            imod(x, 5.0 * u, sloppy) < 3.0 * u
        }
        _ => true,
    }
}

#[test]
fn shader_patterns_match_the_soft_renderer_even_with_sloppy_division() {
    for style in
        [RectInstance::SOLID, RectInstance::DOUBLE, RectInstance::CURLY, RectInstance::DOTTED, RectInstance::DASHED]
    {
        for h in 1..=16 {
            for x in -3000..3000 {
                for dy in 0..h {
                    let want = rect_covers(style, x, dy, h);
                    for sloppy in [false, true] {
                        assert_eq!(
                            shader(style, x as f32, dy as f32, h as f32, sloppy),
                            want,
                            "style {style} x {x} dy {dy} h {h} sloppy {sloppy}"
                        );
                    }
                }
            }
        }
    }
}

/// The plain formula the shader used before fails with sloppy division.
#[test]
fn plain_floor_division_is_not_safe() {
    let plain_mod = |a: f32, b: f32| a - b * div(a, b, true).floor();
    // x = 15, period 15 (dashed, h = 3): the remainder should be 0.
    assert_ne!(plain_mod(15.0, 15.0), 0.0);
}
