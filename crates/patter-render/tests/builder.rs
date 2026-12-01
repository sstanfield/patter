//! The frame builder: caching, instance contents, overlays.

use std::path::PathBuf;

use patter_font::{FontConfig, FontData, Fonts};
use patter_render::{BgInstance, FrameBuilder, FrameOptions, Overlays, RectInstance, Size, Span};
use patter_vt::{GridSize, NoHost, ScrollDelta, TermOptions, Terminal};

fn fonts() -> Fonts {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    Fonts::new(FontConfig::new(FontData::load(dir.join("DejaVuSansMono.ttf")).unwrap(), 16.0))
}

fn term(cols: u16, rows: u16, input: &str) -> Terminal {
    let mut t = Terminal::new(GridSize::new(cols, rows), TermOptions::default());
    t.advance(input.as_bytes(), &mut NoHost);
    t
}

const VIEW: Size = Size::new(800, 600);

#[test]
fn rows_are_cached_and_follow_scrolling() {
    let mut f = fonts();
    let mut t = term(10, 4, "one\r\ntwo\r\nthree\r\nfour");
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let ov = Overlays::default();
    b.build(&t, &mut f, VIEW, &ov);
    assert_eq!((b.stats().rows_rebuilt, b.stats().full), (4, true));
    b.build(&t, &mut f, VIEW, &ov);
    assert_eq!((b.stats().rows_rebuilt, b.stats().rows_cached), (0, 4));
    t.advance(b"\r\nfive", &mut NoHost);
    let ys: Vec<i16> = b.build(&t, &mut f, VIEW, &ov).glyphs.iter().map(|g| g.pos[1]).collect();
    assert_eq!(b.stats().rows_rebuilt, 1, "only the new row is built after a scroll");
    // The moved rows are drawn at their new positions.
    let h = f.metrics().height as i16;
    let bands: Vec<i16> = ys.iter().map(|y| y / h).collect();
    // "two" "three" "four" "five": each glyph in its row's band, in order.
    assert_eq!(bands, [0, 0, 0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3], "{ys:?}");
    t.advance(b"X", &mut NoHost);
    b.build(&t, &mut f, VIEW, &ov);
    assert_eq!(b.stats().rows_rebuilt, 1);
}

#[test]
fn palette_and_option_changes_rebuild_everything() {
    let mut f = fonts();
    let mut t = term(10, 3, "a\r\nb\r\nc");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let ov = Overlays::default();
    b.build(&t, &mut f, VIEW, &ov);
    t.advance(b"\x1b]4;1;#123456\x07", &mut NoHost);
    b.build(&t, &mut f, VIEW, &ov);
    assert!(b.stats().full && b.stats().rows_rebuilt == 3);
    b.set_options(FrameOptions { bold_is_bright: true, ..Default::default() });
    b.build(&t, &mut f, VIEW, &ov);
    assert!(b.stats().full);
    // Scrolling the view back shows other rows (scrollback): rebuilt, not invalidated.
    t.advance(b"\r\nd\r\ne", &mut NoHost);
    b.build(&t, &mut f, VIEW, &ov);
    t.scroll_display(ScrollDelta::Lines(2));
    b.build(&t, &mut f, VIEW, &ov);
    assert!(!b.stats().full);
}

#[test]
fn background_runs_merge_and_extend_into_the_padding() {
    let mut f = fonts();
    let t = term(6, 2, "\x1b[41mabc\x1b[42mde\x1b[44mf\x1b[m\r\n\x1b[41m  \x1b[m  \x1b[41m  ");
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    let runs: Vec<(u16, u16, u16, u16)> = frame.bg.iter().map(|r| (r.row, r.col, r.span, r.flags)).collect();
    assert_eq!(
        runs,
        [
            (0, 0, 3, 0),
            (0, 3, 2, 0),
            (0, 5, 1, BgInstance::EXTEND_RIGHT),
            (1, 0, 2, BgInstance::EXTEND_DOWN),
            (1, 4, 2, BgInstance::EXTEND_RIGHT | BgInstance::EXTEND_DOWN),
        ]
    );
}

#[test]
fn decorations_merge_across_cells() {
    let mut f = fonts();
    let t = term(10, 1, "\x1b[4mabc\x1b[4:3mde\x1b[24m f");
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    let m = f.metrics();
    let d: Vec<(u8, u16)> = frame.decorations.iter().map(|r| (r.style, r.size[0])).collect();
    assert_eq!(d, [(RectInstance::SOLID, 3 * m.width as u16), (RectInstance::CURLY, 2 * m.width as u16)]);
}

#[test]
fn hidden_text_has_no_glyphs_and_spaces_have_none() {
    let mut f = fonts();
    let t = term(10, 1, "a b\x1b[8mhid\x1b[m");
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    assert_eq!(frame.glyphs.len(), 2);
}

#[test]
fn cursor_and_overlays() {
    let mut f = fonts();
    let mut t = term(10, 3, "ab");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let sel = [Span { row: 0, col0: 0, col1: 2 }];
    let ov = Overlays { selection: &sel, ..Default::default() };
    let frame = b.build(&t, &mut f, VIEW, &ov);
    // Selection, then the block cursor (at column 2).
    assert_eq!(frame.bg.len(), 2);
    assert_eq!((frame.bg[1].col, frame.bg[1].row), (2, 0));
    // Hidden cursor: nothing.
    t.advance(b"\x1b[?25l", &mut NoHost);
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    assert!(frame.bg.is_empty() && frame.decorations.is_empty());
    // The cursor moves down with a scrolled-back view, and off the bottom.
    t.advance(b"\x1b[?25h\r\n\r\n\r\n\r\nx", &mut NoHost);
    t.scroll_display(ScrollDelta::Lines(1));
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    assert!(frame.bg.is_empty(), "the cursor row is below the view");
}

#[test]
fn atlas_pages_are_announced_once_and_updates_flow() {
    let mut f = fonts();
    let mut t = term(10, 1, "abc");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    assert_eq!(frame.new_pages.len(), 1);
    assert!(!frame.atlas_updates.is_empty());
    t.advance(b"d", &mut NoHost);
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    assert!(frame.new_pages.is_empty());
    assert_eq!(frame.atlas_updates.len(), 1, "the new glyph's region");
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    assert!(frame.atlas_updates.is_empty());
    b.renderer_lost(&mut f);
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    assert_eq!(frame.new_pages.len(), 1);
    assert_eq!(frame.atlas_updates.len(), 1, "the whole page again");
}

#[test]
fn new_fonts_rebuild_rows_and_announce_pages() {
    // Same metrics, another face set: every row must be rebuilt (the atlas
    // positions differ) and the new atlas's pages created.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    let t = term(10, 2, "\x1b[1mbold\x1b[m text");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let mut f1 = fonts();
    b.build(&t, &mut f1, VIEW, &Overlays::default());
    let mut cfg = FontConfig::new(FontData::load(dir.join("DejaVuSansMono.ttf")).unwrap(), 16.0);
    cfg.bold = Some(FontData::load(dir.join("DejaVuSansMono-Bold.ttf")).unwrap());
    let mut f2 = Fonts::new(cfg);
    assert_eq!(f1.metrics(), f2.metrics());
    let frame = b.build(&t, &mut f2, VIEW, &Overlays::default());
    assert_eq!(frame.new_pages.len(), 1);
    assert!(b.stats().full && b.stats().rows_rebuilt == 2);
}

#[test]
fn cursor_blink_focus_and_gamma_do_not_rebuild_rows() {
    let mut f = fonts();
    let t = term(10, 3, "a\r\nb\r\nc");
    let mut b = FrameBuilder::new(FrameOptions::default());
    b.build(&t, &mut f, VIEW, &Overlays::default());
    for opts in [
        FrameOptions { cursor_on: false, ..Default::default() },
        FrameOptions { focused: false, ..Default::default() },
        FrameOptions { font_gamma: 1.4, ..Default::default() },
    ] {
        b.set_options(opts);
        b.build(&t, &mut f, VIEW, &Overlays::default());
        assert_eq!((b.stats().rows_rebuilt, b.stats().full), (0, false), "{opts:?}");
    }
}

#[test]
fn rows_and_columns_beyond_the_viewport_or_i16_are_skipped() {
    // 200 rows of 608 px cells would put positions past i16::MAX.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    let mut f = Fonts::new(FontConfig::new(FontData::load(dir.join("DejaVuSansMono.ttf")).unwrap(), 512.0));
    let mut t = Terminal::new(GridSize::new(80, 200), TermOptions::default());
    t.advance(b"\x1b[4mx\x1b[m\x1b[200;80Hy\x1b[4 q", &mut NoHost);
    let mut b = FrameBuilder::new(FrameOptions::default());
    let frame = b.build(&t, &mut f, Size::new(60_000, 60_000), &Overlays::default());
    assert!(frame.glyphs.iter().all(|g| g.pos[0] >= 0 && g.pos[1] >= 0), "no wrapped positions");
    assert_eq!(frame.glyphs.len(), 1, "only the x at the top left is in range");
    let frame = b.build(&t, &mut f, Size::new(100, 100), &Overlays::default());
    assert!(frame.glyphs.len() <= 1);
}

#[test]
fn wide_character_in_the_last_column_is_drawn_in_one_cell() {
    let mut f = fonts();
    // Written at 6 columns, viewed at 5 from scrollback: 中 sits in column 4.
    let mut t = Terminal::new(GridSize::new(6, 1), TermOptions::default());
    t.advance("abcd中\r\nx".as_bytes(), &mut NoHost);
    t.resize(GridSize::new(5, 1));
    t.scroll_display(ScrollDelta::Lines(1));
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    let m = f.metrics();
    let right = 5 * m.width as i32;
    assert!(frame.glyphs.iter().all(|g| g.pos[0] as i32 + g.size[0] as i32 <= right + 1), "inside the grid");
}

#[test]
fn underline_cursor_in_a_tiny_cell() {
    // A damaged font found by fuzzing gives a very small cell.
    let data = include_bytes!("../../patter-font/tests/data/fuzz-tiny-cell.ttf").to_vec();
    let Ok(font) = FontData::parse(data) else { return };
    let mut f = Fonts::new(FontConfig::new(font, 4.0));
    let t = term(4, 2, "ab\x1b[4 q");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    let h = f.metrics().height as u16;
    assert!(frame.decorations.iter().all(|d| d.size[1] <= h));
    eprintln!("tiny cell: {:?}", f.metrics());
}

/// Input method text wider than the row: only the clusters that fit are
/// drawn, shifted left to end at the last column; a cursor off screen draws
/// none of it.
#[test]
fn preedit_is_cut_to_the_row_and_needs_the_cursor_on_screen() {
    let mut f = fonts();
    let t = term(5, 2, "abc");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let ov = Overlays { preedit: Some("中文字x"), ..Overlays::default() };
    let frame = b.build(&t, &mut f, VIEW, &ov);
    let pre = frame.bg.iter().find(|g| g.row == 0 && g.span == 4).copied();
    // Cursor at column 3; two wide clusters (4 cells) fit in 5 columns.
    assert_eq!(pre.map(|g| g.col), Some(1), "{:?}", frame.bg);
    let underline = frame.decorations.iter().find(|d| d.style == RectInstance::SOLID).unwrap();
    assert_eq!(underline.size[0] as u32, 4 * f.metrics().width);
    // Scrolled back so the cursor's row is out of view: no preedit.
    let mut t = term(5, 2, "1\r\n2\r\n3\r\n4");
    t.scroll_display(ScrollDelta::Top);
    let frame = b.build(&t, &mut f, VIEW, &ov);
    assert!(frame.bg.iter().all(|g| g.span != 4), "{:?}", frame.bg);
}
