//! A font file from arbitrary bytes: parsing, metrics, rasterizing a few
//! glyphs and a cluster, and its ligatures (seed with `fonts/` for those),
//! must never panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use patter_font::{FontConfig, FontData, Fonts, Style};

fuzz_target!(|data: &[u8]| {
    let Ok(font) = FontData::parse(data.to_vec()) else { return };
    let mut cfg = FontConfig::new(font.clone(), 13.0);
    cfg.fallback.push(font.into());
    let mut fonts = Fonts::new(cfg);
    let m = fonts.metrics();
    assert!(m.width >= 1 && m.height >= 1 && m.baseline < m.height);
    for c in ['A', 'g', '0', '中', '─', '\u{FFFD}', '\u{1F600}'] {
        let _ = fonts.glyph_char(c, Style::Regular, 1);
        let _ = fonts.glyph_char(c, Style::BoldItalic, 2);
    }
    let _ = fonts.glyph_cluster("e\u{301}", Style::Regular, 1);
    let mut out = Vec::new();
    for word in ["->", "!==", "<!--", "x->y!=z", "www"] {
        let chars: Vec<char> = word.chars().collect();
        if fonts.ligatures(&chars, Style::Regular, true, false, &mut out) {
            for s in out.clone() {
                if let patter_font::Shaped::Glyph(g) = s {
                    let _ = fonts.glyph_id(g, Style::Regular);
                }
            }
        }
    }
    let _ = fonts.take_atlas_updates();
});
