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

/// A bar (an underline, a hollow block) is drawn in the color of the
/// character under it only if that stands out from the cell's background.
/// solarized with `set list` draws spaces and line ends a shade from the
/// background: nvim's insert mode bar was in that shade there, unseen
/// (Steve's report).
#[test]
fn a_cursor_beside_the_text_stands_out_from_the_background() {
    let mut f = fonts();
    // Text the colour of its background's neighbour, then plain text.
    let dim = "\x1b[38;2;7;54;66;48;2;0;43;54m··¬\x1b[38;2;131;148;150mhello";
    let mut bar_color = |input: &str, shape: &str| {
        let t = term(12, 2, &format!("{dim}{input}{shape}"));
        let mut b = FrameBuilder::new(FrameOptions::default());
        let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
        frame.decorations.last().map(|d| d.color)
    };
    // On the dim mark: the default text color (light on this dark cell).
    let default_fg = TermOptions::default().palette.foreground;
    let on_dim = [default_fg.r, default_fg.g, default_fg.b, 255];
    assert_eq!(bar_color("\x1b[1;2H", "\x1b[6 q"), Some(on_dim), "a bar on a dim mark");
    assert_eq!(bar_color("\x1b[1;3H", "\x1b[4 q"), Some(on_dim), "an underline on a dim mark");
    // On text that stands out: its own color, as before.
    assert_eq!(bar_color("\x1b[1;5H", "\x1b[6 q"), Some([131, 148, 150, 255]), "a bar on text");
    // A cursor color that was set wins, whatever it is on.
    assert_eq!(bar_color("\x1b]12;#073642\x07\x1b[1;2H", "\x1b[6 q"), Some([7, 54, 66, 255]));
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

/// The bar is a touch wider than the underline cursor: a third more than
/// the font's underline (at least 2 pixels), and at least a pixel more;
/// never wider than the cell.
#[test]
fn the_bar_is_a_touch_wider_than_the_underline() {
    let mut f = fonts();
    let mut size = |shape: &str| {
        let t = term(4, 2, &format!("ab{shape}"));
        let mut b = FrameBuilder::new(FrameOptions::default());
        let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
        frame.decorations.last().map(|d| d.size)
    };
    let underline = size("\x1b[4 q").expect("an underline cursor")[1];
    let bar = size("\x1b[6 q").expect("a bar cursor")[0];
    assert!(underline >= 2);
    assert_eq!(bar, underline + (underline / 3).max(1), "the bar beside an underline {underline} thick");
    let cell = f.metrics().width as u16;
    assert!(bar < cell, "a bar {bar} as wide as its cell {cell}");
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

/// The character under a focused block cursor is drawn once, by the cursor
/// (in the cell's background color), not also by its row in the text color
/// underneath: with a cursor color of its own, the row's copy showed at the
/// glyph's edges.
#[test]
fn the_block_cursor_replaces_its_character() {
    let mut f = fonts();
    let t = term(5, 1, "ab\x1b]12;#ff0000\x07\x1b[1;1H");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let frame = b.build(&t, &mut f, VIEW, &Overlays::default());
    let w = f.metrics().width as i32;
    let pad = FrameOptions::default().padding.left as i32;
    let in_cell = |g: &&patter_render::GlyphInstance| {
        let mid = g.pos[0] as i32 + g.size[0] as i32 / 2;
        g.size[0] > 0 && (pad..pad + w).contains(&mid)
    };
    assert_eq!(frame.glyphs.iter().filter(in_cell).count(), 1, "{:?}", frame.glyphs);
}

/// Composition over underlined text: the underline is cut around it (and
/// the rest of the row keeps its underline).
#[test]
fn preedit_cuts_decorations_under_it() {
    let mut f = fonts();
    let t = term(10, 1, "\x1b[4mabcdefgh\x1b[m\x1b[1;3H");
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let ov = Overlays { preedit: Some("xy"), ..Overlays::default() };
    let frame = b.build(&t, &mut f, VIEW, &ov);
    let w = f.metrics().width as i32;
    let pad = FrameOptions::default().padding.left as i32;
    let (x0, x1) = (pad + 2 * w, pad + 4 * w);
    let underline_color = frame.decorations.last().unwrap().color; // the preedit's own
    for d in frame.decorations.iter().filter(|d| d.size[0] > 0) {
        let (dx0, dx1) = (d.pos[0] as i32, d.pos[0] as i32 + d.size[0] as i32);
        let is_preedit = (dx0, dx1) == (x0, x1) && d.color == underline_color;
        assert!(is_preedit || dx1 <= x0 || dx0 >= x1, "{d:?} overlaps the composition");
    }
    // Underline remains on both sides.
    assert!(frame.decorations.iter().any(|d| d.size[0] > 0 && (d.pos[0] as i32) < x0));
    assert!(frame.decorations.iter().any(|d| d.size[0] > 0 && (d.pos[0] as i32) >= x1));
}

/// A screen that needs more glyphs than the atlas holds: the atlas grows,
/// the frame is rebuilt once, and later frames are cached (it once emptied
/// the atlas again in the retry, so every frame rebuilt everything with
/// stale slots).
#[test]
fn an_atlas_overflow_grows_it_and_does_not_thrash() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    let mut cfg = FontConfig::new(FontData::load(dir.join("DejaVuSansMono.ttf")).unwrap(), 16.0);
    cfg.atlas_page_size = 64;
    cfg.atlas_max_pages = 1;
    let mut f = Fonts::new(cfg);
    let text: String = ('!'..='~').chain('À'..='ÿ').collect();
    let t = term(40, 5, &text);
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let ov = Overlays::default();
    b.build(&t, &mut f, VIEW, &ov);
    assert!(f.evictions() >= 1, "the test needs an overflow");
    assert!(f.atlas_max_pages() > 1, "the atlas grew");
    let generation = f.generation();
    let glyphs = b.build(&t, &mut f, VIEW, &ov).glyphs.len();
    assert_eq!(f.generation(), generation, "no further clearing");
    assert!(!b.stats().full && b.stats().rows_rebuilt == 0, "{:?}", b.stats());
    // Every character is drawn (none dropped once the atlas had grown).
    assert!(glyphs >= text.chars().count() - 1, "{glyphs}");
}

/// Text being composed on the last row does not cut the underline of a
/// hovered link on another row: the last row's decorations were taken to
/// run to the end of the list, which the overlays had added to.
#[test]
fn preedit_on_the_last_row_leaves_a_link_underline_on_another_row_alone() {
    let mut f = fonts();
    let m = f.metrics();
    // A link on row 0, columns 0..10; the cursor on the last row at column 2.
    let t = term(20, 3, "http://x.y\x1b[3;3H");
    let view = Size::new(20 * m.width, 3 * m.height);
    let link = [Span { row: 0, col0: 0, col1: 10 }];
    let underlines = |preedit: Option<&str>, f: &mut Fonts| -> Vec<(i16, u16)> {
        let mut b = FrameBuilder::new(FrameOptions::default());
        let ov = Overlays { link: &link, preedit, ..Overlays::default() };
        let frame = b.build(&t, f, view, &ov);
        frame.decorations.iter().filter(|d| (d.pos[1] as u32) < m.height).map(|d| (d.pos[0], d.size[0])).collect()
    };
    let without = underlines(None, &mut f);
    assert_eq!(without, [(0, 10 * m.width as u16)]);
    assert_eq!(underlines(Some("ab"), &mut f), without, "composing on row 2 changed the underline on row 0");
}

/// The status line (where a hovered link leads): over the bottom or the
/// top row from the left, with a blank cell each side, in inverse colors;
/// what it covers is not drawn (text, the link's underline, the cursor);
/// too long, it is cut and ends with `…`.
#[test]
fn the_status_line_covers_its_row_and_is_cut_to_it() {
    use patter_render::StatusLine;
    let mut f = fonts();
    let m = f.metrics();
    // The cursor ends on the bottom row, column 3.
    let t = term(20, 3, "top row with a link\r\n\r\nabc");
    let view = Size::new(20 * m.width, 3 * m.height);
    let link = [Span { row: 0, col0: 0, col1: 19 }];
    let build = |status: Option<StatusLine<'_>>, f: &mut Fonts| {
        let mut b = FrameBuilder::new(FrameOptions::default());
        let ov = Overlays { link: &link, status, ..Overlays::default() };
        let frame = b.build(&t, f, view, &ov);
        let row_of = |y: i16| (y.max(0) as u32 / m.height) as usize;
        // Per row: glyphs drawn (not emptied), the widest background's
        // span, and the decorations as (x, width).
        let glyphs: Vec<usize> =
            (0..3).map(|r| frame.glyphs.iter().filter(|g| g.size != [0, 0] && row_of(g.pos[1]) == r).count()).collect();
        let bg: Vec<u16> = (0..3)
            .map(|r| frame.bg.iter().filter(|b| b.row as usize == r).map(|b| b.span).max().unwrap_or(0))
            .collect();
        let deco: Vec<(usize, i16, u16)> =
            frame.decorations.iter().map(|d| (row_of(d.pos[1]), d.pos[0], d.size[0])).collect();
        let fg = frame.bg.last().map(|b| b.color);
        (glyphs, bg, deco, fg)
    };
    let w = m.width as u16;
    let (glyphs, _, deco, _) = build(None, &mut f);
    assert_eq!(glyphs, [15, 0, 3]);
    assert!(deco.contains(&(0, 0, 19 * w)), "the link's underline: {deco:?}");
    assert!(deco.iter().any(|d| d.0 == 2) || glyphs[2] == 3, "the cursor is on the bottom row");

    // Over the bottom row: "abc" and the cursor are gone, the status's
    // seven characters are there on nine cells of inverse background.
    let (glyphs, bg, deco, fg) = build(Some(StatusLine { text: "x.y/abc", top: false }), &mut f);
    assert_eq!((glyphs[0], glyphs[2], bg[2]), (15, 7, 9));
    assert_eq!(fg, Some([229, 229, 229, 255]), "the default foreground as background");
    assert!(!deco.iter().any(|d| d.0 == 2), "no cursor under the status line: {deco:?}");
    assert!(deco.contains(&(0, 0, 19 * w)), "the underline on the top row stays");

    // Over the top row, too long: 17 characters and `…` on all 20 cells;
    // the link's underline under it is not drawn.
    let long = "https://example.com/a/very/long/path";
    let (glyphs, bg, deco, _) = build(Some(StatusLine { text: long, top: true }), &mut f);
    assert_eq!((glyphs[0], bg[0], glyphs[2]), (18, 20, 3));
    assert!(!deco.iter().any(|d| d.0 == 0), "{deco:?}");

    // Shorter than the link: the underline goes on where the status ends.
    let (_, bg, deco, _) = build(Some(StatusLine { text: "ab", top: true }), &mut f);
    assert_eq!(bg[0], 4);
    assert!(deco.contains(&(0, 4 * w as i16, 15 * w)), "{deco:?}");

    // Nothing to say, or no room: nothing is drawn, nothing panics.
    let (glyphs, ..) = build(Some(StatusLine { text: "", top: true }), &mut f);
    assert_eq!(glyphs, [15, 0, 3]);
    for (cols, rows) in [(1u16, 1u16), (2, 1), (3, 2), (4, 1)] {
        let t = term(cols, rows, "中");
        let mut b = FrameBuilder::new(FrameOptions::default());
        let ov =
            Overlays { status: Some(StatusLine { text: "https://中文.example", top: false }), ..Overlays::default() };
        b.build(&t, &mut f, Size::new(cols as u32 * m.width, rows as u32 * m.height), &ov);
    }
}

fn fira() -> Fonts {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fonts/FiraCode");
    Fonts::new(FontConfig::new(FontData::load(dir.join("FiraCode-Regular.ttf")).unwrap(), 16.0))
}

/// The glyphs of display row `row`, as (x, atlas position).
fn row_glyphs(frame: &patter_render::Frame<'_>, m: patter_font::CellMetrics, row: usize) -> Vec<(i16, [u16; 2])> {
    let (top, bottom) = (row as i32 * m.height as i32, (row as i32 + 1) * m.height as i32);
    let mut g: Vec<_> = frame
        .glyphs
        .iter()
        .filter(|g| {
            let y = g.pos[1] as i32 + g.size[1] as i32 / 2;
            (top..bottom).contains(&y)
        })
        .map(|g| (g.pos[0], g.uv))
        .collect();
    g.sort();
    g
}

/// Ligatures (D-149): off by default and then nothing changes; on, the
/// font's pieces replace the characters' glyphs except in the word under
/// the cursor, whose row alone is built again as the cursor moves.
#[test]
fn ligatures_are_drawn_when_asked_except_under_the_cursor() {
    let mut f = fira();
    let m = f.metrics();
    // Two rows with the same arrow; the cursor on the second row, away.
    let mut t = term(20, 3, "a -> b\r\na -> b\r\n");
    let mut b = FrameBuilder::new(FrameOptions::default());
    let off = row_glyphs(&b.build(&t, &mut f, VIEW, &Overlays::default()), m, 0);
    assert_eq!(off.len(), 4, "a - > b");
    // (The cursor is not drawn: a block adds its character's glyph. The
    // word under it is plain whether it is drawn or blinking.)
    let mut lig = FrameBuilder::new(FrameOptions { ligatures: true, cursor_on: false, ..FrameOptions::default() });
    let frame = lig.build(&t, &mut f, VIEW, &Overlays::default());
    let on = row_glyphs(&frame, m, 0);
    assert_ne!(on, off, "the arrow is the font's");
    assert_eq!(row_glyphs(&frame, m, 1), on, "both rows alike");
    assert!(on.iter().any(|g| g.0 < 4 * m.width as i16 - 2), "the head draws back over the hyphen's cell");
    // The cursor onto the second row's arrow: that row is plain, and only
    // it is built again.
    t.advance(b"\x1b[2;4H", &mut NoHost);
    let frame = lig.build(&t, &mut f, VIEW, &Overlays::default());
    let (r0, r1) = (row_glyphs(&frame, m, 0), row_glyphs(&frame, m, 1));
    assert_eq!(r1, off, "the word under the cursor is plain");
    assert_eq!(r0, on);
    assert_eq!(lig.stats().rows_rebuilt, 1, "{:?}", lig.stats());
    // Along the word, still plain; past it, the arrow again.
    t.advance(b"\x1b[2;3H", &mut NoHost);
    assert_eq!(row_glyphs(&lig.build(&t, &mut f, VIEW, &Overlays::default()), m, 1), off);
    t.advance(b"\x1b[2;6H", &mut NoHost);
    assert_eq!(row_glyphs(&lig.build(&t, &mut f, VIEW, &Overlays::default()), m, 1), on);
    // A hidden cursor hides nothing.
    t.advance(b"\x1b[2;4H\x1b[?25l", &mut NoHost);
    assert_eq!(row_glyphs(&lig.build(&t, &mut f, VIEW, &Overlays::default()), m, 1), on);
    // Turned off: every row again, as without.
    lig.set_options(FrameOptions::default());
    let r0 = row_glyphs(&lig.build(&t, &mut f, VIEW, &Overlays::default()), m, 0);
    assert!(lig.stats().full);
    assert_eq!(r0, off);
}

/// Review 2026-12-04: the status line (a hovered link's address) covers
/// the cells it is drawn over by emptying the glyphs whose middle lies
/// there (`clear_cells`). A ligature is one glyph drawn from one cell over
/// several (Fira Code draws `==` from its second cell, back over the
/// first), so a word cut by the status line's end is either kept whole,
/// drawn over the status line's last cell, or emptied whole, taking the
/// characters right of the status line with it. Over cells 0 to 3 here
/// ("ab" and a blank each side): `  === x` loses the `=` in cell 4,
/// `  <!-- x` the `--` in cells 4 and 5; `   == x` and `   www x` draw
/// their first character's part over the status line's cell 3.
#[test]
fn a_ligature_cut_by_the_status_line_neither_covers_it_nor_vanishes() {
    use patter_render::StatusLine;
    let mut f = fira();
    let m = f.metrics();
    let w = m.width as i32;
    // The status covers cells 0 to 3: x below `end`.
    let end = 4 * w;
    for (text, last) in [("  === x", 4), ("  <!-- x", 5), ("   == x", 4), ("   www x", 5)] {
        let t = term(12, 3, &format!("{text}\r\n\r\n"));
        let view = Size::new(12 * m.width, 3 * m.height);
        let mut b = FrameBuilder::new(FrameOptions { ligatures: true, cursor_on: false, ..FrameOptions::default() });
        let ov = Overlays { status: Some(StatusLine { text: "ab", top: true }), ..Overlays::default() };
        let frame = b.build(&t, &mut f, view, &ov);
        // The top row's own glyphs (the status's text is in the default
        // background color), as pixel columns [x0, x1).
        let fg = TermOptions::default().palette.foreground;
        let own: Vec<(i32, i32)> = frame
            .glyphs
            .iter()
            .filter(|g| g.size != [0, 0] && (g.pos[1] as i32) < m.height as i32)
            .filter(|g| g.color == [fg.r, fg.g, fg.b, 255])
            .map(|g| (g.pos[0] as i32, g.pos[0] as i32 + g.size[0] as i32))
            .collect();
        // Every cell from the status line's end to the word's last is drawn.
        for cell in 4..=last {
            let mid = cell * w + w / 2;
            assert!(
                own.iter().any(|&(x0, x1)| x0 <= mid && mid < x1),
                "{text:?}: cell {cell}, right of the status line, draws nothing: {own:?}"
            );
        }
        // And nothing of the row is drawn over the status line (a pixel of
        // overhang allowed, as plain glyphs have).
        assert!(own.iter().all(|&(x0, _)| x0 >= end - 1), "{text:?}: drawn over the status line: {own:?}");
    }
}

/// Review 2026-12-04: the same with an input method's text, which empties
/// the glyphs under it the same way and is moved left when it would not fit
/// right of the cursor. The cursor on the last column (a blank: the word
/// left of it is shaped), composing four cells: they go over columns 8 to
/// 11, and `==` in columns 7 and 8 is one glyph drawn from column 8, so the
/// `=` in column 7, left of the composition, is not drawn.
#[test]
fn a_ligature_cut_by_composed_text_keeps_its_cells_outside() {
    let mut f = fira();
    let m = f.metrics();
    let w = m.width as i32;
    let t = term(12, 2, "       ==\x1b[1;12H");
    let view = Size::new(12 * m.width, 2 * m.height);
    let mut b = FrameBuilder::new(FrameOptions { ligatures: true, ..FrameOptions::default() });
    let ov = Overlays { preedit: Some("abcd"), ..Overlays::default() };
    let frame = b.build(&t, &mut f, view, &ov);
    let fg = TermOptions::default().palette.foreground;
    let own: Vec<(i32, i32)> = frame
        .glyphs
        .iter()
        .filter(|g| g.size != [0, 0] && (g.pos[1] as i32) < m.height as i32)
        .filter(|g| g.color == [fg.r, fg.g, fg.b, 255])
        .map(|g| (g.pos[0] as i32, g.pos[0] as i32 + g.size[0] as i32))
        .collect();
    // The composition's own four glyphs, and something drawn in column 7.
    let mid = 7 * w + w / 2;
    assert!(own.iter().any(|&(x0, x1)| x0 <= mid && mid < x1), "column 7 draws nothing: {own:?}");
}

/// Review 2026-12-04 (a measurement: run with `--release -- --ignored`):
/// `PLAN.md` M3 wants a full-damage frame of 300×80 in under 1 ms, and
/// D-149 measured 793 µs with ligatures, every word already cached. Text
/// not seen before is what output brings: a screen of minified JavaScript
/// (one word of 300 characters a row, none alike) takes some 20 ms with
/// ligatures (Fira Code, M2), shaping each row's word anew; without them
/// well under the target. Asserted here with five times the target's room.
#[test]
#[ignore]
fn a_full_frame_of_new_text_with_ligatures_builds_within_budget() {
    let mut f = fira();
    let m = f.metrics();
    let (cols, rows) = (300u16, 80u16);
    let alpha: Vec<char> = "abcdefxyz(){}=>;,.!=&&||+-*/<>?:[]\"'0123".chars().collect();
    let mut x: u64 = 0x2545_f491_4f6c_dd1d;
    let mut text = String::new();
    for r in 0..rows {
        for _ in 0..cols {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            text.push(alpha[(x % alpha.len() as u64) as usize]);
        }
        if r + 1 < rows {
            text.push_str("\r\n");
        }
    }
    let mut t = term(cols, rows, &text);
    let view = Size::new(cols as u32 * m.width, rows as u32 * m.height);
    let mut b = FrameBuilder::new(FrameOptions { ligatures: true, cursor_on: false, ..FrameOptions::default() });
    // A first screen (its glyphs rasterized), then a second of new words
    // made of the same characters (nothing left to rasterize).
    b.build(&t, &mut f, view, &Overlays::default());
    let mut text2 = String::new();
    for c in text.chars() {
        text2.push(match c {
            'a' => 'b',
            'b' => 'a',
            '1' => '2',
            '2' => '1',
            c => c,
        });
    }
    t.advance(b"\x1b[H", &mut NoHost);
    t.advance(text2.as_bytes(), &mut NoHost);
    let start = std::time::Instant::now();
    b.build(&t, &mut f, view, &Overlays::default());
    let took = start.elapsed();
    assert_eq!(b.stats().rows_rebuilt, rows as u32);
    assert!(took < std::time::Duration::from_millis(5), "a full frame of new words took {took:?}");
}

/// The review of 2026-12-04: row ids are a terminal's own, and every
/// terminal's start alike, so a builder drawing a second terminal took the
/// first one's cached rows for its own and drew the first's text. It
/// starts over when the terminal changes.
#[test]
fn a_builder_given_another_terminal_draws_that_ones_rows() {
    let mut f = fonts();
    let mut b = FrameBuilder::new(FrameOptions::default());
    let (one, two) = (term(10, 2, "aaaa"), term(10, 2, "bb"));
    let n = |frame: &patter_render::Frame<'_>| frame.glyphs.iter().filter(|g| g.size != [0, 0]).count();
    let first = n(&b.build(&one, &mut f, VIEW, &Overlays::default()));
    let second = n(&b.build(&two, &mut f, VIEW, &Overlays::default()));
    assert_eq!((first, second), (4, 2), "each terminal's own text");
    assert_ne!(one.instance(), two.instance());
}
