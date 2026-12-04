//! The color palette: 256 indexed colors plus default foreground, background
//! and cursor, all modifiable by OSC 4/10/11/12.

use crate::cell::{Color, ColorKind};

/// An RGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

impl Rgb {
    /// A color from its components.
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }
}

/// The palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    /// The 256 indexed colors: 16 ANSI colors, a 6×6×6 cube, 24 grays.
    pub colors: [Rgb; 256],
    /// Default foreground.
    pub foreground: Rgb,
    /// Default background.
    pub background: Rgb,
    /// Cursor color; `None` means the foreground of the cell under the
    /// cursor (a bar or an underline: unless that is too close to the
    /// cell's background, then a default color that stands out).
    pub cursor: Option<Rgb>,
}

/// xterm's default 16 colors (also st's).
const ANSI: [Rgb; 16] = [
    Rgb::new(0x00, 0x00, 0x00),
    Rgb::new(0xcd, 0x00, 0x00),
    Rgb::new(0x00, 0xcd, 0x00),
    Rgb::new(0xcd, 0xcd, 0x00),
    Rgb::new(0x00, 0x00, 0xee),
    Rgb::new(0xcd, 0x00, 0xcd),
    Rgb::new(0x00, 0xcd, 0xcd),
    Rgb::new(0xe5, 0xe5, 0xe5),
    Rgb::new(0x7f, 0x7f, 0x7f),
    Rgb::new(0xff, 0x00, 0x00),
    Rgb::new(0x00, 0xff, 0x00),
    Rgb::new(0xff, 0xff, 0x00),
    Rgb::new(0x5c, 0x5c, 0xff),
    Rgb::new(0xff, 0x00, 0xff),
    Rgb::new(0x00, 0xff, 0xff),
    Rgb::new(0xff, 0xff, 0xff),
];

impl Default for Palette {
    fn default() -> Self {
        let mut colors = [Rgb::default(); 256];
        colors[..16].copy_from_slice(&ANSI);
        const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
        for i in 0..216 {
            colors[16 + i] = Rgb::new(LEVELS[i / 36], LEVELS[(i / 6) % 6], LEVELS[i % 6]);
        }
        for i in 0..24 {
            let v = 8 + 10 * i as u8;
            colors[232 + i] = Rgb::new(v, v, v);
        }
        Palette { colors, foreground: ANSI[7], background: ANSI[0], cursor: None }
    }
}

impl Palette {
    /// Resolves a cell color; `foreground` says which default applies.
    pub fn resolve(&self, c: Color, foreground: bool) -> Rgb {
        match c.kind() {
            ColorKind::Default => {
                if foreground {
                    self.foreground
                } else {
                    self.background
                }
            }
            ColorKind::Indexed(i) => self.colors[i as usize],
            ColorKind::Rgb(r, g, b) => Rgb::new(r, g, b),
        }
    }
}

/// Parses an X11 color specification as xterm accepts it in OSC 4/10/11/12:
/// `rgb:r/g/b` (1 to 4 hex digits per channel) or `#rgb`, `#rrggbb`,
/// `#rrrgggbbb`, `#rrrrggggbbbb`. Named colors are not supported.
pub fn parse_color_spec(spec: &[u8]) -> Option<Rgb> {
    fn hex(s: &[u8]) -> Option<u32> {
        if s.is_empty() || s.len() > 4 {
            return None;
        }
        let mut v = 0u32;
        for &b in s {
            v = v * 16 + (b as char).to_digit(16)?;
        }
        Some(v)
    }
    if let Some(rest) = spec.strip_prefix(b"rgb:") {
        let mut parts = rest.split(|&b| b == b'/');
        let mut ch = [0u8; 3];
        for c in &mut ch {
            let p = parts.next()?;
            let v = hex(p)?;
            let max = (1u32 << (4 * p.len())) - 1;
            *c = ((v * 255 + max / 2) / max) as u8;
        }
        if parts.next().is_some() {
            return None;
        }
        return Some(Rgb::new(ch[0], ch[1], ch[2]));
    }
    if let Some(rest) = spec.strip_prefix(b"#") {
        if rest.is_empty() || !rest.len().is_multiple_of(3) || rest.len() > 12 {
            return None;
        }
        let n = rest.len() / 3;
        let mut ch = [0u8; 3];
        for (i, c) in ch.iter_mut().enumerate() {
            let v = hex(&rest[i * n..(i + 1) * n])?;
            // X11: the digits are the high bits.
            *c = match n {
                1 => (v << 4) as u8,
                2 => v as u8,
                3 => (v >> 4) as u8,
                _ => (v >> 8) as u8,
            };
        }
        return Some(Rgb::new(ch[0], ch[1], ch[2]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_palette() {
        let p = Palette::default();
        assert_eq!(p.colors[1], Rgb::new(0xcd, 0, 0));
        assert_eq!(p.colors[16], Rgb::new(0, 0, 0));
        assert_eq!(p.colors[196], Rgb::new(255, 0, 0));
        assert_eq!(p.colors[231], Rgb::new(255, 255, 255));
        assert_eq!(p.colors[232], Rgb::new(8, 8, 8));
        assert_eq!(p.colors[255], Rgb::new(238, 238, 238));
    }

    #[test]
    fn color_specs() {
        assert_eq!(parse_color_spec(b"rgb:ff/80/00"), Some(Rgb::new(255, 128, 0)));
        assert_eq!(parse_color_spec(b"rgb:ffff/0000/8080"), Some(Rgb::new(255, 0, 128)));
        assert_eq!(parse_color_spec(b"rgb:f/0/8"), Some(Rgb::new(255, 0, 136)));
        assert_eq!(parse_color_spec(b"#ff8000"), Some(Rgb::new(255, 128, 0)));
        assert_eq!(parse_color_spec(b"#f80"), Some(Rgb::new(0xf0, 0x80, 0)));
        assert_eq!(parse_color_spec(b"#ffff80800000"), Some(Rgb::new(255, 128, 0)));
        assert_eq!(parse_color_spec(b"red"), None);
        assert_eq!(parse_color_spec(b"rgb:ff/80"), None);
        assert_eq!(parse_color_spec(b"#12345"), None);
    }
}
