//! The tables `turbo-ferret-ttf` does not read: `OS/2`, `post` and `name`,
//! parsed from the raw file (`Font::data`). Every read is bounds checked; a
//! missing or short table gives `None`, never a panic.

use alloc::string::String;
use alloc::vec::Vec;

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    let b = d.get(o..o.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn i16_at(d: &[u8], o: usize) -> Option<i16> {
    u16_at(d, o).map(|v| v as i16)
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    let b = d.get(o..o.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Offsets of the fonts in a file: one for a `.ttf`, several for a `.ttc`.
pub fn font_offsets(d: &[u8]) -> Vec<usize> {
    if u32_at(d, 0) == Some(u32::from_be_bytes(*b"ttcf")) {
        let n = u32_at(d, 8).unwrap_or(0).min(256) as usize;
        (0..n).filter_map(|i| u32_at(d, 12 + 4 * i).map(|o| o as usize)).collect()
    } else {
        alloc::vec![0]
    }
}

/// The table `tag` of the font starting at `base`: (offset, length), inside the file.
pub fn table(d: &[u8], base: usize, tag: &[u8; 4]) -> Option<(usize, usize)> {
    let n = u16_at(d, base.checked_add(4)?)? as usize;
    let want = u32::from_be_bytes(*tag);
    for i in 0..n {
        let rec = base + 12 + i * 16;
        if u32_at(d, rec)? == want {
            let off = u32_at(d, rec + 8)? as usize;
            let len = u32_at(d, rec + 12)? as usize;
            d.get(off..off.checked_add(len)?)?;
            return Some((off, len));
        }
    }
    None
}

/// What patter needs from `OS/2`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Os2 {
    /// usWeightClass (400 regular, 700 bold).
    pub weight: u16,
    /// fsSelection.
    pub fs_selection: u16,
    pub typo_ascender: i16,
    pub typo_descender: i16,
    pub typo_line_gap: i16,
    pub win_ascent: u16,
    pub win_descent: u16,
    pub strikeout_size: i16,
    pub strikeout_position: i16,
}

impl Os2 {
    /// fsSelection bit 0.
    #[cfg_attr(not(feature = "std"), allow(dead_code))]
    pub fn italic(&self) -> bool {
        self.fs_selection & 1 != 0
    }

    /// fsSelection bit 7: line metrics come from the typo fields.
    pub fn use_typo_metrics(&self) -> bool {
        self.fs_selection & (1 << 7) != 0
    }
}

pub fn os2(d: &[u8], base: usize) -> Option<Os2> {
    let (o, len) = table(d, base, b"OS/2")?;
    if len < 78 {
        return None;
    }
    Some(Os2 {
        weight: u16_at(d, o + 4)?,
        strikeout_size: i16_at(d, o + 26)?,
        strikeout_position: i16_at(d, o + 28)?,
        fs_selection: u16_at(d, o + 62)?,
        typo_ascender: i16_at(d, o + 68)?,
        typo_descender: i16_at(d, o + 70)?,
        typo_line_gap: i16_at(d, o + 72)?,
        win_ascent: u16_at(d, o + 74)?,
        win_descent: u16_at(d, o + 76)?,
    })
}

/// What patter needs from `post`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Post {
    /// Top of the underline, in font units above the baseline (usually negative).
    pub underline_position: i16,
    pub underline_thickness: i16,
    pub is_fixed_pitch: bool,
}

pub fn post(d: &[u8], base: usize) -> Option<Post> {
    let (o, len) = table(d, base, b"post")?;
    if len < 16 {
        return None;
    }
    Some(Post {
        underline_position: i16_at(d, o + 8)?,
        underline_thickness: i16_at(d, o + 10)?,
        is_fixed_pitch: u32_at(d, o + 12)? != 0,
    })
}

/// `macStyle` from `head` (bit 0 bold, bit 1 italic).
#[cfg_attr(not(feature = "std"), allow(dead_code))]
pub fn mac_style(d: &[u8], base: usize) -> Option<u16> {
    let (o, len) = table(d, base, b"head")?;
    if len < 54 {
        return None;
    }
    u16_at(d, o + 44)
}

/// Family and style names from `name`: the typographic ones (16, 17) if
/// present, else the legacy ones (1, 2). Windows Unicode records preferred,
/// then Mac Roman.
pub fn names(d: &[u8], base: usize) -> Option<(String, String)> {
    let (o, len) = table(d, base, b"name")?;
    let end = o + len;
    let count = u16_at(d, o + 2)? as usize;
    let strings = o + u16_at(d, o + 4)? as usize;
    // Best candidate per name id: (score, string).
    let mut best: [(u8, Option<String>); 4] = [(0, None), (0, None), (0, None), (0, None)];
    for i in 0..count.min(1024) {
        let rec = o + 6 + i * 12;
        let platform = u16_at(d, rec)?;
        let encoding = u16_at(d, rec + 2)?;
        let language = u16_at(d, rec + 4)?;
        let id = u16_at(d, rec + 6)?;
        let slot = match id {
            1 => 0,
            2 => 1,
            16 => 2,
            17 => 3,
            _ => continue,
        };
        let l = u16_at(d, rec + 8)? as usize;
        let so = strings.checked_add(u16_at(d, rec + 10)? as usize)?;
        let Some(bytes) = d.get(so..so.checked_add(l)?).filter(|_| so + l <= end) else { continue };
        let (score, s) = match (platform, encoding) {
            (3, 1) | (3, 10) | (0, _) => {
                let units = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c));
                let s: String = char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect();
                (if platform == 3 && language == 0x409 { 3 } else { 2 }, s)
            }
            (1, 0) => (1, bytes.iter().map(|&b| if b < 0x80 { b as char } else { '\u{FFFD}' }).collect()),
            _ => continue,
        };
        if score > best[slot].0 {
            best[slot] = (score, Some(s));
        }
    }
    let [family, style, typo_family, typo_style] = best;
    let family = typo_family.1.or(family.1)?;
    let style = typo_style.1.or(style.1).unwrap_or_else(|| String::from("Regular"));
    Some((family, style))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONO: &[u8] = include_bytes!("../../../tests/fonts/DejaVuSansMono.ttf");
    const BOLD: &[u8] = include_bytes!("../../../tests/fonts/DejaVuSansMono-Bold.ttf");

    #[test]
    fn reads_dejavu_tables() {
        let o = os2(MONO, 0).unwrap();
        assert_eq!(o.weight, 400);
        assert!(!o.italic());
        assert!(o.strikeout_size > 0);
        let p = post(MONO, 0).unwrap();
        assert!(p.is_fixed_pitch);
        assert!(p.underline_position < 0 && p.underline_thickness > 0);
        assert_eq!(names(MONO, 0).unwrap(), (String::from("DejaVu Sans Mono"), String::from("Book")));
        assert_eq!(names(BOLD, 0).unwrap().1, "Bold");
        assert_eq!(os2(BOLD, 0).unwrap().weight, 700);
        assert_eq!(font_offsets(MONO), [0]);
    }

    #[test]
    fn garbage_gives_none() {
        assert_eq!(os2(&[0; 10], 0), None);
        assert_eq!(names(b"ttcf\0\0\0\0\xff\xff\xff\xff", 0), None);
        assert!(font_offsets(b"ttcf\0\0\0\0\xff\xff\xff\xff").is_empty());
        assert_eq!(table(&MONO[..100], 0, b"glyf"), None);
    }
}
