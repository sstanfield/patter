//! Colors for a terminal that has fewer of them: truecolor to the 256-color
//! palette, and either to the 16 ANSI colors.

use patter_vt::{Color, ColorKind};

/// How many colors the outer terminal shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// 24-bit RGB (`COLORTERM=truecolor`).
    True,
    /// The xterm 256-color palette.
    C256,
    /// The 16 ANSI colors (8 and their bright forms).
    C16,
}

/// The xterm palette's RGB for index `i` (16 to 255: the cube and the
/// grays; 0 to 15: xterm's defaults).
pub fn palette_rgb(i: u8) -> (u8, u8, u8) {
    const ANSI: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 0, 0),
        (0, 205, 0),
        (205, 205, 0),
        (0, 0, 238),
        (205, 0, 205),
        (0, 205, 205),
        (229, 229, 229),
        (127, 127, 127),
        (255, 0, 0),
        (0, 255, 0),
        (255, 255, 0),
        (92, 92, 255),
        (255, 0, 255),
        (0, 255, 255),
        (255, 255, 255),
    ];
    match i {
        0..=15 => ANSI[i as usize],
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            (level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        _ => {
            let g = 8 + 10 * (i - 232);
            (g, g, g)
        }
    }
}

fn dist(a: (u8, u8, u8), b: (u8, u8, u8)) -> u32 {
    let d = |x: u8, y: u8| (x as i32 - y as i32).pow(2) as u32;
    d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2)
}

/// The nearest index of the 256-color palette's cube and gray ramp (16 to
/// 255: the first 16 vary between terminals).
fn nearest_256(rgb: (u8, u8, u8)) -> u8 {
    let to_level = |v: u8| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            (v - 35) / 40
        }
    };
    let (r, g, b) = (to_level(rgb.0), to_level(rgb.1), to_level(rgb.2));
    let cube = 16 + 36 * r + 6 * g + b;
    let avg = ((rgb.0 as u32 + rgb.1 as u32 + rgb.2 as u32) / 3) as u8;
    let gray = if avg > 238 { 255 } else { 232 + avg.saturating_sub(3) / 10 };
    if dist(palette_rgb(gray), rgb) < dist(palette_rgb(cube), rgb) { gray } else { cube }
}

/// The nearest of the 16 ANSI colors.
fn nearest_16(rgb: (u8, u8, u8)) -> u8 {
    (0..16u8).min_by_key(|&i| dist(palette_rgb(i), rgb)).unwrap_or(7)
}

/// `c` as the outer terminal at `depth` can show it.
pub fn degrade(c: Color, depth: Depth) -> Color {
    match (c.kind(), depth) {
        (ColorKind::Default, _) | (_, Depth::True) => c,
        (ColorKind::Indexed(_), Depth::C256) => c,
        (ColorKind::Rgb(r, g, b), Depth::C256) => Color::indexed(nearest_256((r, g, b))),
        (ColorKind::Indexed(i), Depth::C16) if i < 16 => c,
        (ColorKind::Indexed(i), Depth::C16) => Color::indexed(nearest_16(palette_rgb(i))),
        (ColorKind::Rgb(r, g, b), Depth::C16) => Color::indexed(nearest_16((r, g, b))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_fall_to_the_nearest() {
        assert_eq!(degrade(Color::rgb(255, 0, 0), Depth::C256), Color::indexed(196));
        assert_eq!(degrade(Color::rgb(128, 128, 128), Depth::C256), Color::indexed(244));
        assert_eq!(degrade(Color::rgb(0, 0, 0), Depth::C256), Color::indexed(16));
        assert_eq!(degrade(Color::rgb(250, 10, 10), Depth::C16), Color::indexed(9));
        assert_eq!(degrade(Color::indexed(196), Depth::C16), Color::indexed(9));
        assert_eq!(degrade(Color::indexed(3), Depth::C16), Color::indexed(3));
        assert_eq!(degrade(Color::DEFAULT, Depth::C16), Color::DEFAULT);
        assert_eq!(degrade(Color::rgb(1, 2, 3), Depth::True), Color::rgb(1, 2, 3));
        // The cube's own colors map to themselves.
        for i in 16..=255u8 {
            let (r, g, b) = palette_rgb(i);
            assert_eq!(palette_rgb(nearest_256((r, g, b))), (r, g, b), "{i}");
        }
    }
}
