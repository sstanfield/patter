//! Hostile ligature tables (review 2026-12-04): `GSUB` and `GDEF` tables
//! built to be as expensive as their format allows, put into Fira Code in
//! place of its own. `shape.rs` says "every loop bounded, ... a run takes a
//! bounded amount of work": these check that the work is bounded by
//! something a frame can afford, not only by the sizes of the format.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use patter_font::{FontConfig, FontData, Fonts, Style};

fn fira() -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fonts/FiraCode/FiraCode-Regular.ttf");
    std::fs::read(p).unwrap()
}

fn be16(d: &mut Vec<u8>, v: u16) {
    d.extend_from_slice(&v.to_be_bytes());
}

fn set16(d: &mut [u8], at: usize, v: usize) {
    d[at..at + 2].copy_from_slice(&u16::try_from(v).unwrap().to_be_bytes());
}

/// `font` with table `tag`'s record pointing at `table`, appended.
fn with_table(mut font: Vec<u8>, tag: &[u8; 4], table: &[u8]) -> Vec<u8> {
    let n = u16::from_be_bytes([font[4], font[5]]) as usize;
    let rec = (0..n).map(|i| 12 + 16 * i).find(|&r| &font[r..r + 4] == tag).expect("the font has the table");
    while !font.len().is_multiple_of(4) {
        font.push(0);
    }
    let off = font.len() as u32;
    font.extend_from_slice(table);
    font[rec + 8..rec + 12].copy_from_slice(&off.to_be_bytes());
    font[rec + 12..rec + 16].copy_from_slice(&(table.len() as u32).to_be_bytes());
    font
}

/// A `GSUB` table: script `DFLT`, its default language with one feature
/// `calt` listing `lookups` lookups (0, 1, 2, ...), every one of them the
/// same lookup (`lookup`, its bytes, offsets from its own start).
fn gsub(lookups: usize, lookup: &[u8]) -> Vec<u8> {
    let mut d = Vec::new();
    // Header: version 1.0, then the script, feature and lookup lists.
    be16(&mut d, 1);
    be16(&mut d, 0);
    be16(&mut d, 10);
    be16(&mut d, 0); // feature list, set below
    be16(&mut d, 0); // lookup list, set below
    // Script list (at 10): one record, DFLT, its script table at 8.
    be16(&mut d, 1);
    d.extend_from_slice(b"DFLT");
    be16(&mut d, 8);
    // Script table (at 18): default language at 4, no other.
    be16(&mut d, 4);
    be16(&mut d, 0);
    // Language (at 22): no reordering, no required feature, feature 0.
    be16(&mut d, 0);
    be16(&mut d, 0xFFFF);
    be16(&mut d, 1);
    be16(&mut d, 0);
    // Feature list: one record, calt, its table at 8.
    let features = d.len();
    set16(&mut d, 6, features);
    be16(&mut d, 1);
    d.extend_from_slice(b"calt");
    be16(&mut d, 8);
    be16(&mut d, 0); // feature parameters
    be16(&mut d, lookups as u16);
    for i in 0..lookups {
        be16(&mut d, i as u16);
    }
    // Lookup list: every offset to the one lookup.
    let list = d.len();
    set16(&mut d, 8, list);
    be16(&mut d, lookups as u16);
    let at = 2 + 2 * lookups;
    for _ in 0..lookups {
        be16(&mut d, at as u16);
    }
    d.extend_from_slice(lookup);
    d
}

/// Shapes `word` with `font` on another thread: how long it took, or
/// `None` if it had not finished after `limit`.
fn time_shaping(font: Vec<u8>, word: Vec<char>, limit: Duration) -> Option<Duration> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let data = FontData::parse(font).expect("the font still parses");
        let mut fonts = Fonts::new(FontConfig::new(data, 16.0));
        let mut out = Vec::new();
        let start = Instant::now();
        let _ = fonts.ligatures(&word, Style::Regular, false, false, &mut out);
        let _ = tx.send(start.elapsed());
    });
    rx.recv_timeout(limit).ok()
}

/// Reading a font's ligature lookups (`Shaper::new`, once per face, on the
/// thread that draws) has no bound but the format's: it builds a digest of
/// every subtable's coverage of every lookup, up to 65,536 lookups × 256
/// subtables × 65,535 glyphs, with no budget. Here 1,024 lookups, each of
/// 256 single substitutions whose coverage lists 65,535 glyphs (all of
/// them the same few kilobytes, shared through offsets): some 1.7 × 10¹⁰
/// steps before the first ligature is drawn, so the window hangs for
/// minutes when `font_ligatures` is on. It should give up (as shaping a
/// word does after its budget) long before that.
#[test]
fn a_hostile_gsub_does_not_hang_reading_its_lookups() {
    // One lookup: type 1, no flags, 256 subtables, all the same: format 1,
    // a coverage of 65,535 glyphs, delta 0.
    let mut lookup = Vec::new();
    be16(&mut lookup, 1);
    be16(&mut lookup, 0);
    be16(&mut lookup, 256);
    let sub = 6 + 2 * 256;
    for _ in 0..256 {
        be16(&mut lookup, sub as u16);
    }
    be16(&mut lookup, 1); // format 1
    be16(&mut lookup, 6); // its coverage, just after
    be16(&mut lookup, 0); // delta
    be16(&mut lookup, 1); // coverage format 1
    be16(&mut lookup, 65535);
    for g in 0..65535u16 {
        be16(&mut lookup, g);
    }
    let font = with_table(fira(), b"GSUB", &gsub(1024, &lookup));
    // About 10 s in a release build, minutes in a debug one.
    let took = time_shaping(font, vec!['-', '>'], Duration::from_secs(10));
    assert!(took.is_some_and(|t| t < Duration::from_secs(2)), "the first word took {took:?} (None: over 10 s)");
}

/// Shaping one word is budgeted (400,000 steps), but the budget counts
/// rules tried, not the glyphs `next` passes over: with a lookup that
/// ignores marks and a `GDEF` calling almost every glyph a mark, each step
/// walks the rest of the word (up to 512 glyphs), each glyph looked up in
/// a class table of 65,535 ranges. Here the word `a` and 511 hyphens, and
/// 1,024 lookups of 256 chaining rules each starting at `a` and wanting a
/// second `a` after it: some 10⁸ class lookups for one word, where Fira
/// Code's own worst word takes about a millisecond. Every word on screen
/// not yet cached costs that again, on the thread that draws.
#[test]
fn a_hostile_gdef_does_not_make_one_word_take_seconds() {
    let font = fira();
    let a = FontData::parse(font.clone()).unwrap().ttf().glyph_index('a').unwrap();
    // GDEF 1.0: glyph classes at 12, format 2, a range per glyph: `a` a
    // base, every other glyph a mark.
    let mut gdef = Vec::new();
    be16(&mut gdef, 1);
    be16(&mut gdef, 0);
    be16(&mut gdef, 12);
    for _ in 0..3 {
        be16(&mut gdef, 0);
    }
    be16(&mut gdef, 2);
    be16(&mut gdef, 65535);
    for g in 0..65535u16 {
        be16(&mut gdef, g);
        be16(&mut gdef, g);
        be16(&mut gdef, if g == a { 1 } else { 3 });
    }
    // One lookup: chaining context, ignoring marks, 256 subtables, all the
    // same: format 3, two input glyphs, each covered by {a}; no records.
    let mut lookup = Vec::new();
    be16(&mut lookup, 6);
    be16(&mut lookup, 0x0008);
    be16(&mut lookup, 256);
    let sub = 6 + 2 * 256;
    for _ in 0..256 {
        be16(&mut lookup, sub as u16);
    }
    // format, backtrack 0, input 2 (both coverages at 14), lookahead 0,
    // records 0, then the coverage.
    for v in [3, 0, 2, 14, 14, 0, 0, 1, 1, a] {
        be16(&mut lookup, v);
    }
    let font = with_table(with_table(font, b"GSUB", &gsub(1024, &lookup)), b"GDEF", &gdef);
    let word: Vec<char> = std::iter::once('a').chain(std::iter::repeat_n('-', 511)).collect();
    let took = time_shaping(font, word, Duration::from_secs(10));
    // Bounded, it takes some 10 ms in a release build and 400 ms in a
    // debug one here, 720 ms on CI's runners (which failed at a limit of
    // 500 ms); unbounded it was seconds in release.
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 3000 } else { 200 });
    assert!(took.is_some_and(|t| t < limit), "one word took {took:?} (None: over 10 s)");
}

/// A `GSUB` of one script, `tag`, its default language with feature 0
/// (`calt`) when `on`, else none; and the lookups as [`gsub`] has them.
fn gsub_scripts(scripts: &[(&[u8; 4], bool)], lookups: usize, lookup: &[u8]) -> Vec<u8> {
    let mut d = Vec::new();
    be16(&mut d, 1);
    be16(&mut d, 0);
    be16(&mut d, 10);
    be16(&mut d, 0); // feature list, set below
    be16(&mut d, 0); // lookup list, set below
    // Script list at 10: the records, then each script's table and its
    // default language (8 bytes each: a script table of 4, a language of
    // 4 or 6).
    be16(&mut d, scripts.len() as u16);
    let tables = 2 + 6 * scripts.len();
    let mut at = tables;
    let mut bodies = Vec::new();
    for (tag, on) in scripts {
        d.extend_from_slice(*tag);
        be16(&mut d, at as u16);
        // Script table: its default language just after (at 4), no others.
        let mut t = Vec::new();
        be16(&mut t, 4);
        be16(&mut t, 0);
        // Language: no reordering, no required feature, then its features.
        be16(&mut t, 0);
        be16(&mut t, 0xFFFF);
        if *on {
            be16(&mut t, 1);
            be16(&mut t, 0);
        } else {
            be16(&mut t, 0);
        }
        at += t.len();
        bodies.extend(t);
    }
    d.extend(bodies);
    let features = d.len();
    set16(&mut d, 6, features);
    be16(&mut d, 1);
    d.extend_from_slice(b"calt");
    be16(&mut d, 8);
    be16(&mut d, 0);
    be16(&mut d, lookups as u16);
    for i in 0..lookups {
        be16(&mut d, i as u16);
    }
    let list = d.len();
    set16(&mut d, 8, list);
    be16(&mut d, lookups as u16);
    let at = 2 + 2 * lookups;
    for _ in 0..lookups {
        be16(&mut d, at as u16);
    }
    d.extend_from_slice(lookup);
    d
}

/// One lookup of `subtables` single substitutions (format 1): every one
/// covers glyph `cover` with delta 1 but the last, which covers `last`.
fn singles(subtables: usize, cover: u16, last: u16) -> Vec<u8> {
    let mut l = Vec::new();
    be16(&mut l, 1);
    be16(&mut l, 0);
    be16(&mut l, subtables as u16);
    let body = 6 + 2 * subtables;
    // Two subtables' bodies: the common one, then the last's.
    for i in 0..subtables {
        be16(&mut l, (body + if i + 1 == subtables { 12 } else { 0 }) as u16);
    }
    for g in [cover, last] {
        be16(&mut l, 1); // format 1
        be16(&mut l, 6); // coverage just after
        be16(&mut l, 1); // delta
        be16(&mut l, 1); // coverage format 1, one glyph
        be16(&mut l, 1);
        be16(&mut l, g);
    }
    l
}

/// What `word` shapes to with `font`: whether a glyph changed.
fn changes(font: Vec<u8>, word: &[char]) -> bool {
    let data = FontData::parse(font).expect("the font still parses");
    let mut fonts = Fonts::new(FontConfig::new(data, 16.0));
    let mut out = Vec::new();
    fonts.ligatures(word, Style::Regular, false, false, &mut out)
}

/// The review of 2026-12-04: a lookup's subtables were read up to 256 (a
/// large font's past that were never tried), and the mark filtering set
/// was read after the 256th. Here the only subtable that applies to `a`
/// is the 300th.
#[test]
fn a_lookup_past_256_subtables_is_read_whole() {
    let font = fira();
    let ttf = FontData::parse(font.clone()).unwrap();
    let (a, z) = (ttf.ttf().glyph_index('a').unwrap(), ttf.ttf().glyph_index('z').unwrap());
    let font = with_table(font, b"GSUB", &gsub(1, &singles(300, z, a)));
    assert!(changes(font, &['a', 'b']), "the 300th subtable applies");
}

/// The review of 2026-12-04: `DFLT` was chosen before `latn`, so a font
/// whose `latn` script has the ligatures and whose `DFLT` has none drew
/// none. HarfBuzz, for Latin text (what the reference answers were made
/// with), takes `latn`.
#[test]
fn the_latin_script_is_chosen_before_the_default() {
    let font = fira();
    let ttf = FontData::parse(font.clone()).unwrap();
    let a = ttf.ttf().glyph_index('a').unwrap();
    let one = singles(1, a, a);
    for (scripts, expect) in [
        (vec![(b"DFLT", false), (b"latn", true)], true),
        (vec![(b"latn", true), (b"DFLT", false)], true),
        (vec![(b"DFLT", true), (b"latn", false)], false),
        (vec![(b"DFLT", true)], true),
    ] {
        let font = with_table(font.clone(), b"GSUB", &gsub_scripts(&scripts, 1, &one));
        let tags: Vec<String> = scripts
            .iter()
            .map(|(t, on)| format!("{}{}", String::from_utf8_lossy(*t), if *on { "+" } else { "" }))
            .collect();
        assert_eq!(changes(font, &['a', 'b']), expect, "{tags:?}");
    }
}

/// The review of 2026-12-04: a ligature's pieces are made for cells of
/// the font's advance (Fira Code's `->` is a shaft in the `-` cell that
/// runs a pixel into the next, and a head in the `>` cell), but the cells
/// are the advance rounded, plus `cell_width_adjust`: with cells 3 pixels
/// wider, the shaft stopped short of the head, a gap in the arrow. Pieces
/// are stretched to their cells now, and join.
#[test]
fn a_ligatures_pieces_join_when_cells_are_wider_than_the_font() {
    use patter_font::Shaped;
    for adjust in [0, 1, 3, -1] {
        let mut cfg = FontConfig::new(FontData::parse(fira()).unwrap(), 16.0);
        cfg.cell_width_adjust = adjust;
        let mut fonts = Fonts::new(cfg);
        let w = fonts.metrics().width as i32;
        let mut out = Vec::new();
        assert!(fonts.ligatures(&['-', '>'], Style::Regular, false, false, &mut out));
        let [Shaped::Glyph(shaft), Shaped::Glyph(head)] = out[..] else { panic!("{out:?}") };
        let shaft = fonts.glyph_id(shaft, Style::Regular).unwrap();
        let head = fonts.glyph_id(head, Style::Regular).unwrap();
        let (shaft_end, head_start) = (shaft.left as i32 + shaft.w as i32, w + head.left as i32);
        assert!(
            shaft_end >= head_start,
            "adjust {adjust}: the shaft ends at {shaft_end}, the head starts at {head_start}"
        );
    }
}

/// A `GSUB` whose default language lists feature 0 (`calt`) `n` times,
/// that feature listing lookup 0 `n` times (the language and the feature
/// tables overlap, so the table stays small).
fn repeated_features(n: u16) -> Vec<u8> {
    let mut d = Vec::new();
    be16(&mut d, 1);
    be16(&mut d, 0);
    be16(&mut d, 0); // script list, set below
    be16(&mut d, 0); // feature list, set below
    be16(&mut d, 0); // lookup list, set below
    // Lookup list: one lookup, type 1, no subtables.
    let lookups = d.len();
    set16(&mut d, 8, lookups);
    be16(&mut d, 1);
    be16(&mut d, 4);
    be16(&mut d, 1);
    be16(&mut d, 0);
    be16(&mut d, 0);
    // Script list: DFLT, its table with a default language (set below).
    let scripts = d.len();
    set16(&mut d, 4, scripts);
    be16(&mut d, 1);
    d.extend_from_slice(b"DFLT");
    be16(&mut d, 8);
    let script = d.len();
    be16(&mut d, 0);
    be16(&mut d, 0);
    // Feature list: one record, calt (its table set below).
    let features = d.len();
    set16(&mut d, 6, features);
    be16(&mut d, 1);
    d.extend_from_slice(b"calt");
    be16(&mut d, 0);
    // The language table at `lang`, the feature table at `lang + 2`.
    let lang = d.len();
    set16(&mut d, script, lang - script);
    set16(&mut d, features + 6, lang + 2 - features);
    be16(&mut d, 0); // lookup order
    be16(&mut d, n); // required feature / the feature's parameters
    be16(&mut d, n); // feature count / the feature's lookup count
    for _ in 0..n as usize + 1 {
        be16(&mut d, 0);
    }
    d
}

/// The review of 2026-12-04, after D-162 lifted the caps on a language's
/// features and a feature's lookups: a language listing `calt` 65,535
/// times, and `calt` lookup 0 as often, made the shaper read 4·10⁹
/// indices on the thread that draws (9 s in a release build). Every read
/// is a step of a budget now; past it the face has no ligatures.
#[test]
fn a_feature_listed_over_and_over_is_read_within_a_budget() {
    let font = with_table(fira(), b"GSUB", &repeated_features(65_535));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let _ = changes(font, &['-', '>']);
        let _ = tx.send(start.elapsed());
    });
    let took = rx.recv_timeout(std::time::Duration::from_secs(60));
    assert!(took.is_ok_and(|t| t < std::time::Duration::from_secs(2)), "the first word took {took:?}");
}

/// The review of 2026-12-04, after D-162: the stretch was the cell's
/// width over the piece's own advance, so a ligature that is one glyph
/// two cells wide (fonts that merge `->` into one, drawn from the first
/// cell) was squeezed into one cell. It is the face's cell advance now.
#[test]
fn a_glyph_two_cells_wide_keeps_its_width() {
    let font = fira();
    let g = FontData::parse(font.clone()).unwrap().ttf().glyph_index('W').unwrap();
    let table = |tag: &[u8; 4]| {
        let n = u16::from_be_bytes([font[4], font[5]]) as usize;
        let rec = (0..n).map(|i| 12 + 16 * i).find(|&r| &font[r..r + 4] == tag).unwrap();
        u32::from_be_bytes(font[rec + 8..rec + 12].try_into().unwrap()) as usize
    };
    let hhea = table(b"hhea");
    assert!((g as usize) < u16::from_be_bytes([font[hhea + 34], font[hhea + 35]]) as usize);
    let at = table(b"hmtx") + 4 * g as usize;
    let adv = u16::from_be_bytes([font[at], font[at + 1]]);
    let mut wide = font.clone();
    wide[at..at + 2].copy_from_slice(&(adv * 2).to_be_bytes());
    let width = |f: Vec<u8>| {
        let mut fonts = Fonts::new(FontConfig::new(FontData::parse(f).unwrap(), 16.0));
        fonts.glyph_id(g, Style::Regular).unwrap().w
    };
    let (one, two) = (width(font), width(wide));
    assert!(two + 1 >= one, "the glyph was squeezed: {one} px wide, then {two}");
}
