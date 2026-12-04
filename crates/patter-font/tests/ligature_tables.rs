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
    assert!(took.is_some_and(|t| t < Duration::from_millis(500)), "one word took {took:?} (None: over 10 s)");
}
