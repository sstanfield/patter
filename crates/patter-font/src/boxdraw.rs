//! Box drawing (U+2500..U+257F), block elements (U+2580..U+259F), braille
//! (U+2800..U+28FF) and the Powerline symbols U+E0B0..U+E0B3, drawn to the
//! exact cell size instead of taken from the font (`PLAN.md` 8.5): font glyphs
//! never line up across cells.
//!
//! Straight strokes are whole-pixel rectangles at positions that depend only on
//! the cell size, so the same stroke continues seamlessly into the next cell
//! (tested for every pair of characters that meet, at many sizes). Curves,
//! diagonals and the Powerline triangles are anti-aliased with the rasterizer.

use alloc::vec;
use alloc::vec::Vec;

use turbo_ferret::math::{round, sqrt};
use turbo_ferret_ttf::Raster;

/// A drawn cell: `w × h` coverage bytes (`w == 0` for an empty glyph).
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

const N: u8 = 0; // none
const L: u8 = 1; // light
const H: u8 = 2; // heavy
const D: u8 = 3; // double

/// Arms (up, right, down, left) of U+2500..U+257F; 0xFF for the special
/// cases (dashes, arcs, diagonals). From the Unicode character names.
#[rustfmt::skip]
const ARMS: [[u8; 4]; 128] = {
    const X: [u8; 4] = [0xFF; 4];
    [
        [N,L,N,L], [N,H,N,H], [L,N,L,N], [H,N,H,N], X, X, X, X, X, X, X, X, // 2500..250B
        [N,L,L,N], [N,H,L,N], [N,L,H,N], [N,H,H,N], // 250C..250F
        [N,N,L,L], [N,N,L,H], [N,N,H,L], [N,N,H,H], // 2510..2513
        [L,L,N,N], [L,H,N,N], [H,L,N,N], [H,H,N,N], // 2514..2517
        [L,N,N,L], [L,N,N,H], [H,N,N,L], [H,N,N,H], // 2518..251B
        [L,L,L,N], [L,H,L,N], [H,L,L,N], [L,L,H,N], [H,L,H,N], [H,H,L,N], [L,H,H,N], [H,H,H,N], // 251C..2523
        [L,N,L,L], [L,N,L,H], [H,N,L,L], [L,N,H,L], [H,N,H,L], [H,N,L,H], [L,N,H,H], [H,N,H,H], // 2524..252B
        [N,L,L,L], [N,L,L,H], [N,H,L,L], [N,H,L,H], [N,L,H,L], [N,L,H,H], [N,H,H,L], [N,H,H,H], // 252C..2533
        [L,L,N,L], [L,L,N,H], [L,H,N,L], [L,H,N,H], [H,L,N,L], [H,L,N,H], [H,H,N,L], [H,H,N,H], // 2534..253B
        [L,L,L,L], [L,L,L,H], [L,H,L,L], [L,H,L,H], // 253C..253F
        [H,L,L,L], [L,L,H,L], [H,L,H,L], [H,L,L,H], [H,H,L,L], [L,L,H,H], [L,H,H,L], [H,H,L,H], // 2540..2547
        [L,H,H,H], [H,L,H,H], [H,H,H,L], [H,H,H,H], // 2548..254B
        X, X, X, X, // 254C..254F
        [N,D,N,D], [D,N,D,N], // 2550, 2551
        [N,D,L,N], [N,L,D,N], [N,D,D,N], // 2552..2554
        [N,N,L,D], [N,N,D,L], [N,N,D,D], // 2555..2557
        [L,D,N,N], [D,L,N,N], [D,D,N,N], // 2558..255A
        [L,N,N,D], [D,N,N,L], [D,N,N,D], // 255B..255D
        [L,D,L,N], [D,L,D,N], [D,D,D,N], // 255E..2560
        [L,N,L,D], [D,N,D,L], [D,N,D,D], // 2561..2563
        [N,D,L,D], [N,L,D,L], [N,D,D,D], // 2564..2566
        [L,D,N,D], [D,L,N,L], [D,D,N,D], // 2567..2569
        [L,D,L,D], [D,L,D,L], [D,D,D,D], // 256A..256C
        X, X, X, X, X, X, X, // 256D..2573: arcs and diagonals
        [N,N,N,L], [L,N,N,N], [N,L,N,N], [N,N,L,N], // 2574..2577
        [N,N,N,H], [H,N,N,N], [N,H,N,N], [N,N,H,N], // 2578..257B
        [N,H,N,L], [L,N,H,N], [N,L,N,H], [H,N,L,N], // 257C..257F
    ]
};

/// True if `c` is drawn here rather than taken from a font.
pub fn is_procedural(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x2800..=0x28FF | 0xE0B0..=0xE0B3)
}

struct Canvas {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Canvas {
        Canvas { w, h, data: vec![0; (w * h) as usize] }
    }

    /// Fills `[x0, x1) × [y0, y1)` (clipped) with `v` (the maximum is kept).
    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, v: u8) {
        let (x0, x1) = (x0.clamp(0, self.w as i32) as u32, x1.clamp(0, self.w as i32) as u32);
        let (y0, y1) = (y0.clamp(0, self.h as i32) as u32, y1.clamp(0, self.h as i32) as u32);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = &mut self.data[(y * self.w + x) as usize];
                *p = (*p).max(v);
            }
        }
    }

    /// Adds anti-aliased coverage from a rasterizer of the same size.
    fn add(&mut self, r: &Raster) {
        let cov = r.to_coverage();
        for (p, c) in self.data.iter_mut().zip(cov) {
            *p = (*p).max(c);
        }
    }

    fn done(self) -> Bitmap {
        Bitmap { w: self.w, h: self.h, data: self.data }
    }
}

/// Stroke thicknesses for a cell: light, heavy.
fn thickness(w: u32, light: u32) -> (i32, i32) {
    let light = light.clamp(1, (w / 3).max(1)) as i32;
    let heavy = (light * 2).min((w as i32 / 2).max(light + 1));
    (light, heavy)
}

/// Draws `c` (if it is one of ours) into a `w × h` cell; `light` is the
/// light stroke width (the underline thickness of the font).
pub fn draw(c: char, w: u32, h: u32, light: u32) -> Option<Bitmap> {
    if !is_procedural(c) || w == 0 || h == 0 {
        return None;
    }
    let cp = c as u32;
    let mut cv = Canvas::new(w, h);
    let (tl, th) = thickness(w, light);
    match cp {
        0x2500..=0x257F => {
            let arms = ARMS[(cp - 0x2500) as usize];
            if arms[0] != 0xFF {
                lines(&mut cv, arms, tl, th);
            } else {
                special(&mut cv, cp, tl, th);
            }
        }
        0x2580..=0x259F => blocks(&mut cv, cp),
        0x2800..=0x28FF => braille(&mut cv, (cp - 0x2800) as u8),
        _ => powerline(&mut cv, cp, tl),
    }
    Some(cv.done())
}

/// Position of a centred stroke of thickness `t` across a length `n`.
fn centre(n: u32, t: i32) -> i32 {
    (n as i32 - t) / 2
}

fn lines(cv: &mut Canvas, arms: [u8; 4], tl: i32, th: i32) {
    let (w, h) = (cv.w, cv.h);
    let [up, right, down, left] = arms;
    let t = |weight: u8| if weight == H { th } else { tl };
    // Double lines: two light strokes, one light stroke apart.
    let (dxa, dxb) = (centre(w, 3 * tl), centre(w, 3 * tl) + 2 * tl); // vertical doubles
    let (dya, dyb) = (centre(h, 3 * tl), centre(h, 3 * tl) + 2 * tl); // horizontal doubles

    // Extent of the vertical structure (for horizontal arms to reach) and of
    // the horizontal one (for vertical arms).
    let vert = up.max(down);
    let horz = left.max(right);
    let vt = t(if up == H || down == H { H } else { L });
    let ht = t(if left == H || right == H { H } else { L });
    let (vx0, vx1) = match vert {
        N => (centre(w, tl), centre(w, tl) + tl),
        D => (dxa, dxb + tl),
        _ => (centre(w, vt), centre(w, vt) + vt),
    };
    let (hy0, hy1) = match horz {
        N => (centre(h, tl), centre(h, tl) + tl),
        D => (dya, dyb + tl),
        _ => (centre(h, ht), centre(h, ht) + ht),
    };
    let (wi, hi) = (w as i32, h as i32);
    let both_double = vert == D && horz == D;

    // Horizontal arms.
    for (weight, rightward) in [(right, true), (left, false)] {
        match weight {
            N => {}
            D => {
                for (y, top) in [(dya, true), (dyb, false)] {
                    // Where each stroke of a double arm stops: against the
                    // inner stroke of a double vertical on its side, else at
                    // the outer one (a corner), else through a single one.
                    let (start, end) = if both_double {
                        let meets_inner = if top { up == D } else { down == D };
                        if rightward {
                            (if meets_inner { dxb } else { dxa }, wi)
                        } else {
                            (0, if meets_inner { dxa + tl } else { dxb + tl })
                        }
                    } else if rightward {
                        (vx0, wi)
                    } else {
                        (0, vx1)
                    };
                    cv.rect(start, y, end, y + tl, 255);
                }
            }
            _ => {
                let tt = t(weight);
                let y = centre(h, tt);
                let (start, end) = if rightward { (vx0, wi) } else { (0, vx1) };
                cv.rect(start, y, end, y + tt, 255);
            }
        }
    }
    // Vertical arms.
    for (weight, downward) in [(down, true), (up, false)] {
        match weight {
            N => {}
            D => {
                for (x, leftside) in [(dxa, true), (dxb, false)] {
                    let (start, end) = if both_double {
                        let meets_inner = if leftside { left == D } else { right == D };
                        if downward {
                            (if meets_inner { dyb } else { dya }, hi)
                        } else {
                            (0, if meets_inner { dya + tl } else { dyb + tl })
                        }
                    } else if downward {
                        (hy0, hi)
                    } else {
                        (0, hy1)
                    };
                    cv.rect(x, start, x + tl, end, 255);
                }
            }
            _ => {
                let tt = t(weight);
                let x = centre(w, tt);
                let (start, end) = if downward { (hy0, hi) } else { (0, hy1) };
                cv.rect(x, start, x + tt, end, 255);
            }
        }
    }
}

fn special(cv: &mut Canvas, cp: u32, tl: i32, th: i32) {
    let (w, h) = (cv.w as i32, cv.h as i32);
    match cp {
        // Dashed: (dashes, heavy, vertical).
        0x2504..=0x250B | 0x254C..=0x254F => {
            let (n, heavy, vertical) = match cp {
                0x2504 => (3, false, false),
                0x2505 => (3, true, false),
                0x2506 => (3, false, true),
                0x2507 => (3, true, true),
                0x2508 => (4, false, false),
                0x2509 => (4, true, false),
                0x250A => (4, false, true),
                0x250B => (4, true, true),
                0x254C => (2, false, false),
                0x254D => (2, true, false),
                0x254E => (2, false, true),
                _ => (2, true, true),
            };
            let t = if heavy { th } else { tl };
            let len = if vertical { h } else { w };
            let gap = (len / n / 4).max(1);
            for i in 0..n {
                let (a, b) = (i * len / n + gap / 2, (i + 1) * len / n - (gap - gap / 2));
                if vertical {
                    let x = centre(w as u32, t);
                    cv.rect(x, a, x + t, b, 255);
                } else {
                    let y = centre(h as u32, t);
                    cv.rect(a, y, b, y + t, 255);
                }
            }
        }
        // Arcs: a quarter circle joining the middles of two edges.
        0x256D..=0x2570 => arc(cv, cp, tl),
        // Diagonals.
        0x2571..=0x2573 => {
            let mut r = Raster::new(cv.w as usize, cv.h as usize);
            let half = tl as f32 / 2.0 * sqrt((w * w + h * h) as f32) / h as f32;
            let (wf, hf) = (w as f32, h as f32);
            if cp != 0x2572 {
                // Upper right to lower left.
                quad(&mut r, [(wf - half, 0.0), (wf + half, 0.0), (half, hf), (-half, hf)]);
            }
            if cp != 0x2571 {
                quad(&mut r, [(-half, 0.0), (half, 0.0), (wf + half, hf), (wf - half, hf)]);
            }
            cv.add(&r);
        }
        _ => {}
    }
}

fn quad(r: &mut Raster, p: [(f32, f32); 4]) {
    r.move_to(p[0].0, p[0].1);
    for q in &p[1..] {
        r.line_to(q.0, q.1);
    }
    r.close();
}

fn arc(cv: &mut Canvas, cp: u32, tl: i32) {
    let (w, h) = (cv.w as i32, cv.h as i32);
    // The straight strokes this arc continues: same positions as ─ and │.
    let (x0, y0) = (centre(cv.w, tl), centre(cv.h, tl));
    let (cx, cy) = (x0 as f32 + tl as f32 / 2.0, y0 as f32 + tl as f32 / 2.0);
    // Corner directions: which edges the arc joins.
    let (to_right, to_down) = match cp {
        0x256D => (true, true),   // ╭ down and right
        0x256E => (false, true),  // ╮ down and left
        0x256F => (false, false), // ╯ up and left
        _ => (true, false),       // ╰ up and right
    };
    // The radius leaves at least one pixel of straight stroke at both edges,
    // so the cell edge is drawn exactly like ─ and │ (seamless joins).
    let r = (cx.min(cy).min(w as f32 - cx).min(h as f32 - cy) - 1.0).max(1.0);
    // Circle centre, inside the quadrant the arc bends towards.
    let ox = if to_right { cx + r } else { cx - r };
    let oy = if to_down { cy + r } else { cy - r };
    let mut ras = Raster::new(cv.w as usize, cv.h as usize);
    let (ri, ro) = (r - tl as f32 / 2.0, r + tl as f32 / 2.0);
    // A quarter annulus as a polygon: outer arc one way, inner arc back.
    let steps = 16;
    let start = match (to_right, to_down) {
        (true, true) => core::f32::consts::PI,
        (false, true) => -core::f32::consts::FRAC_PI_2,
        (false, false) => 0.0,
        (true, false) => core::f32::consts::FRAC_PI_2,
    };
    let pt = |rad: f32, a: f32| (ox + rad * cos(a), oy + rad * sin(a));
    let p0 = pt(ro, start);
    ras.move_to(p0.0, p0.1);
    for i in 1..=steps {
        let p = pt(ro, start + core::f32::consts::FRAC_PI_2 * i as f32 / steps as f32);
        ras.line_to(p.0, p.1);
    }
    for i in (0..=steps).rev() {
        let p = pt(ri.max(0.0), start + core::f32::consts::FRAC_PI_2 * i as f32 / steps as f32);
        ras.line_to(p.0, p.1);
    }
    ras.close();
    cv.add(&ras);
    // Straight parts from the arc's ends to the cell edges.
    let (ex, ey) = (ox as i32, oy as i32);
    if to_right {
        cv.rect(ex, y0, w, y0 + tl, 255);
    } else {
        cv.rect(0, y0, ex, y0 + tl, 255);
    }
    if to_down {
        cv.rect(x0, ey, x0 + tl, h, 255);
    } else {
        cv.rect(x0, 0, x0 + tl, ey, 255);
    }
}

// Small sin/cos for the arc polygon (no libm in no_std).
fn sin(x: f32) -> f32 {
    // Reduce to [-pi, pi], then a 7th order Taylor series (enough for 16 steps).
    let pi = core::f32::consts::PI;
    let mut x = x % (2.0 * pi);
    if x > pi {
        x -= 2.0 * pi;
    } else if x < -pi {
        x += 2.0 * pi;
    }
    let (x2, mut term, mut sum) = (x * x, x, x);
    for k in 1..8 {
        term *= -x2 / ((2 * k) as f32 * (2 * k + 1) as f32);
        sum += term;
    }
    sum
}

fn cos(x: f32) -> f32 {
    sin(x + core::f32::consts::FRAC_PI_2)
}

fn blocks(cv: &mut Canvas, cp: u32) {
    let (w, h) = (cv.w as i32, cv.h as i32);
    let fy = |n: i32| round(h as f32 * n as f32 / 8.0) as i32;
    let fx = |n: i32| round(w as f32 * n as f32 / 8.0) as i32;
    let (mx, my) = (w / 2, h / 2);
    match cp {
        0x2580 => cv.rect(0, 0, w, my, 255),
        0x2581..=0x2588 => cv.rect(0, h - fy((cp - 0x2580) as i32), w, h, 255),
        // The left half uses the same split as the right half and the quadrants.
        0x258C => cv.rect(0, 0, mx, h, 255),
        0x2589..=0x258F => cv.rect(0, 0, fx(8 - (cp - 0x2588) as i32), h, 255),
        0x2590 => cv.rect(mx, 0, w, h, 255),
        0x2591 => cv.rect(0, 0, w, h, 64),
        0x2592 => cv.rect(0, 0, w, h, 128),
        0x2593 => cv.rect(0, 0, w, h, 191),
        0x2594 => cv.rect(0, 0, w, fy(1), 255),
        0x2595 => cv.rect(w - fx(1), 0, w, h, 255),
        _ => {
            // Quadrants: bits upper-left, upper-right, lower-left, lower-right.
            let q = match cp {
                0x2596 => 0b0010,
                0x2597 => 0b0001,
                0x2598 => 0b1000,
                0x2599 => 0b1011,
                0x259A => 0b1001,
                0x259B => 0b1110,
                0x259C => 0b1101,
                0x259D => 0b0100,
                0x259E => 0b0110,
                _ => 0b0111,
            };
            if q & 0b1000 != 0 {
                cv.rect(0, 0, mx, my, 255);
            }
            if q & 0b0100 != 0 {
                cv.rect(mx, 0, w, my, 255);
            }
            if q & 0b0010 != 0 {
                cv.rect(0, my, mx, h, 255);
            }
            if q & 0b0001 != 0 {
                cv.rect(mx, my, w, h, 255);
            }
        }
    }
}

fn braille(cv: &mut Canvas, bits: u8) {
    let (w, h) = (cv.w as i32, cv.h as i32);
    let d = (w / 4).max(1);
    // Dots 1-2-3-7 in the left column, 4-5-6-8 in the right, top to bottom.
    const POS: [(i32, i32); 8] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
    for (i, (col, row)) in POS.iter().enumerate() {
        if bits & (1 << i) != 0 {
            let cx = w * (1 + 2 * col) / 4;
            let cy = h * (1 + 2 * row) / 8;
            cv.rect(cx - d / 2, cy - d / 2, cx - d / 2 + d, cy - d / 2 + d, 255);
        }
    }
}

fn powerline(cv: &mut Canvas, cp: u32, tl: i32) {
    let (w, h) = (cv.w as f32, cv.h as f32);
    let mut r = Raster::new(cv.w as usize, cv.h as usize);
    match cp {
        0xE0B0 => {
            r.move_to(0.0, 0.0);
            r.line_to(w, h / 2.0);
            r.line_to(0.0, h);
            r.close();
        }
        0xE0B2 => {
            r.move_to(w, 0.0);
            r.line_to(w, h);
            r.line_to(0.0, h / 2.0);
            r.close();
        }
        _ => {
            // Thin arrows: a chevron of stroke width `tl`.
            let t = tl as f32 * sqrt(1.0 + (2.0 * w / h) * (2.0 * w / h));
            let (tip, back) = if cp == 0xE0B1 { (w, 0.0) } else { (0.0, w) };
            let s = if cp == 0xE0B1 { -1.0 } else { 1.0 };
            r.move_to(back, 0.0);
            r.line_to(tip, h / 2.0);
            r.line_to(back, h);
            r.line_to(back, h - t / 2.0);
            r.line_to(tip + s * t, h / 2.0);
            r.line_to(back, t / 2.0);
            r.close();
        }
    }
    cv.add(&r);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(c: char, w: u32, h: u32) -> Bitmap {
        draw(c, w, h, (w / 8).max(1)).unwrap()
    }

    fn col(b: &Bitmap, x: u32) -> Vec<u8> {
        (0..b.h).map(|y| b.data[(y * b.w + x) as usize]).collect()
    }

    fn row(b: &Bitmap, y: u32) -> Vec<u8> {
        (0..b.w).map(|x| b.data[(y * b.w + x) as usize]).collect()
    }

    /// Every character with a right arm meets every character with a left arm
    /// of the same weight in the same pixels, and likewise vertically: the
    /// joins are seamless. Checked at cell sizes of fonts from 10 to 24 px.
    #[test]
    fn strokes_join_seamlessly_across_cells() {
        let chars: Vec<char> = (0x2500..=0x257Fu32).filter_map(char::from_u32).collect();
        for (w, h) in [(6, 12), (7, 14), (8, 16), (9, 17), (10, 19), (11, 21), (12, 23), (13, 25), (14, 28), (15, 30)] {
            for &a in &chars {
                let ai = (a as u32 - 0x2500) as usize;
                for &b in &chars {
                    let bi = (b as u32 - 0x2500) as usize;
                    let (ba, bb) = (bitmap(a, w, h), bitmap(b, w, h));
                    // Horizontal: a's right arm and b's left arm, same weight.
                    let (ar, bl) = (arm(a, ai, 1), arm(b, bi, 3));
                    if ar != N && ar == bl {
                        assert_eq!(col(&ba, w - 1), col(&bb, 0), "{a} next to {b} at {w}x{h}");
                    }
                    let (ad, bu) = (arm(a, ai, 2), arm(b, bi, 0));
                    if ad != N && ad == bu {
                        assert_eq!(row(&ba, h - 1), row(&bb, 0), "{a} above {b} at {w}x{h}");
                    }
                }
            }
        }
    }

    /// The weight of arm `i` (up, right, down, left), with the special cases
    /// that continue straight strokes: arcs (light) and dashes (no full edge).
    fn arm(c: char, i: usize, side: usize) -> u8 {
        let a = ARMS[i];
        if a[0] != 0xFF {
            return a[side];
        }
        match (c as u32, side) {
            (0x256D, 1 | 2) | (0x256E, 2 | 3) | (0x256F, 0 | 3) | (0x2570, 0 | 1) => L,
            _ => N,
        }
    }

    #[test]
    fn blocks_tile_and_shades_are_uniform() {
        let (w, h) = (9, 17);
        let upper = bitmap('▀', w, h);
        let lower = bitmap('▄', w, h);
        for (u, l) in upper.data.iter().zip(&lower.data) {
            assert_eq!(*u as u32 + *l as u32, 255, "upper and lower halves tile the cell");
        }
        assert!(bitmap('█', w, h).data.iter().all(|&v| v == 255));
        assert!(bitmap('▒', w, h).data.iter().all(|&v| v == 128));
        let eighth = bitmap('▁', w, h);
        assert_eq!(eighth.data.iter().filter(|&&v| v == 255).count() as u32, w * 2);
    }

    #[test]
    fn halves_and_quadrants_tile_at_odd_widths() {
        for (w, h) in [(9, 17), (7, 15), (10, 19)] {
            let left = bitmap('▌', w, h);
            let right = bitmap('▐', w, h);
            for (l, r) in left.data.iter().zip(&right.data) {
                assert_eq!(*l as u32 + *r as u32, 255, "{w}x{h}");
            }
            // ▌ is ▘ plus ▖.
            let (ul, ll) = (bitmap('▘', w, h), bitmap('▖', w, h));
            let union: Vec<u8> = ul.data.iter().zip(&ll.data).map(|(a, b)| *a.max(b)).collect();
            assert_eq!(left.data, union, "{w}x{h}");
        }
    }

    #[test]
    fn braille_dots() {
        let b = bitmap('\u{28FF}', 10, 20);
        let dots = b.data.iter().filter(|&&v| v == 255).count();
        assert_eq!(dots, 8 * 2 * 2, "eight dots of 2x2");
        assert!(bitmap('\u{2800}', 10, 20).data.iter().all(|&v| v == 0));
    }

    #[test]
    fn not_ours() {
        assert!(draw('a', 10, 20, 1).is_none());
        assert!(draw('─', 0, 20, 1).is_none());
    }
}
