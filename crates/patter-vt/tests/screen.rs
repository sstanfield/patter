//! Resize (`PLAN.md` 3.7), scrollback (3.3) and damage (3.5).

mod common;
use common::*;
use patter_vt::debug::{scrollback_text, snapshot};
use patter_vt::{GridSize, ScrollDelta, TermOptions};

/// M8: narrowing rewraps lines (the start of the first goes to
/// scrollback, soft-wrapped); widening joins them again.
#[test]
fn narrowing_rewraps_and_widening_joins_again() {
    let mut t = term(5, 2);
    t.advance(b"abcde\r\nfg", &mut Rec::default());
    t.resize(GridSize::new(3, 2));
    check(snapshot(&t), "|de·|\n|fg·|\ncursor 2,1 visible block");
    assert_eq!(scrollback_text(&t), "abc\\\n");
    t.resize(GridSize::new(6, 2));
    check(snapshot(&t), "|abcde·|\n|fg····|\ncursor 2,1 visible block");
    assert_eq!(scrollback_text(&t), "");
}

/// A wide character that does not fit in what is left of a row starts the
/// next one; it is never split.
#[test]
fn reflow_never_splits_a_wide_character() {
    let mut t = term(4, 1);
    t.advance("a中b".as_bytes(), &mut Rec::default());
    t.resize(GridSize::new(2, 1));
    check(snapshot(&t), "|b·|\ncursor 1,0 visible block");
    assert_eq!(scrollback_text(&t), "a\\\n中\\\n");
    // Back to four columns: the padding after "a" is not text, and the
    // cursor is where printing left it (after "b", a wrap pending).
    t.resize(GridSize::new(4, 1));
    check(snapshot(&t), "|a中›b|\ncursor 3,0 visible block pending");
}

/// Widening while a wrap is pending: the next character goes after the
/// last one (it once overwrote it), and so does a restored saved cursor.
#[test]
fn widening_with_a_pending_wrap_keeps_the_last_character() {
    let mut t = term(5, 2);
    t.advance(b"abcde", &mut Rec::default());
    t.resize(GridSize::new(8, 2));
    t.advance(b"f", &mut Rec::default());
    check(snapshot(&t), "|abcdef··|\n|········|\ncursor 6,0 visible block");
    let mut t = term(5, 2);
    t.advance(b"abcde\x1b7", &mut Rec::default());
    t.resize(GridSize::new(8, 2));
    t.advance(b"\x1b[2;1H\x1b8g", &mut Rec::default());
    check(snapshot(&t), "|abcdeg··|\n|········|\ncursor 6,0 visible block");
}

#[test]
fn shrinking_height_keeps_the_cursor_row_by_moving_rows_to_scrollback() {
    let mut t = term(3, 4);
    t.advance(b"1\r\n2\r\n3\r\n4", &mut Rec::default());
    t.resize(GridSize::new(3, 2));
    check(snapshot(&t), "|3··|\n|4··|\ncursor 1,1 visible block");
    assert_eq!(scrollback_text(&t), "1\n2\n");
}

#[test]
fn shrinking_height_with_the_cursor_at_the_top_drops_bottom_rows() {
    let mut t = term(3, 4);
    t.advance(b"1\r\n2\r\n3\r\n4\x1b[H", &mut Rec::default());
    t.resize(GridSize::new(3, 2));
    check(snapshot(&t), "|1··|\n|2··|\ncursor 0,0 visible block");
    assert_eq!(scrollback_text(&t), "");
}

#[test]
fn growing_height_adds_blank_rows_at_the_bottom() {
    let mut t = term(3, 2);
    t.advance(b"1\r\n2", &mut Rec::default());
    t.resize(GridSize::new(3, 3));
    check(snapshot(&t), "|1··|\n|2··|\n|···|\ncursor 1,1 visible block");
}

#[test]
fn resize_resets_the_scroll_region_and_clamps_the_cursor() {
    let mut t = term(10, 10);
    t.advance(b"\x1b[2;5r\x1b[10;10H", &mut Rec::default());
    t.resize(GridSize::new(4, 3));
    assert_eq!(t.scroll_region(), (0, 2));
    let c = t.cursor();
    assert_eq!((c.col, c.row), (3, 2));
}

#[test]
fn resize_extends_tab_stops() {
    let mut t = term(8, 1);
    t.resize(GridSize::new(20, 1));
    t.advance(b"\t\tx", &mut Rec::default());
    check(snapshot(&t), "|················x···|\ncursor 17,0 visible block");
}

#[test]
fn resize_on_the_alternate_screen_and_back() {
    let mut t = term(4, 3);
    t.advance(b"a\r\nb\r\nc\x1b[?1049h\x1b[3;1Hz", &mut Rec::default());
    t.resize(GridSize::new(4, 2));
    check(snapshot(&t), "|····|\n|z···|\ncursor 1,1 visible block");
    t.advance(b"\x1b[?1049l", &mut Rec::default());
    // The primary screen kept its cursor row: "a" moved into scrollback.
    check(snapshot(&t), "|b···|\n|c···|\ncursor 1,1 visible block");
    assert_eq!(scrollback_text(&t), "a\n");
}

#[test]
fn zero_size_is_clamped() {
    let mut t = term(0, 0);
    t.advance(b"abc", &mut Rec::default());
    t.resize(GridSize::new(0, 0));
    assert_eq!(t.size(), GridSize::new(1, 1));
}

#[test]
fn scrollback_keeps_soft_wraps_and_row_width() {
    let mut t = term(4, 1);
    t.advance(b"abcdef\r\ngh  \r\nx", &mut Rec::default());
    assert_eq!(scrollback_text(&t), "abcd\\\nef\ngh\n");
    // Rows store the cells they were written to (D-127; D-14 kept the
    // width): "ef" two, "gh  " four (typed spaces are characters).
    let lens: Vec<usize> = t.screen().scrollback().iter().map(|r| r.len()).collect();
    assert_eq!(lens, [4, 2, 4]);
}

// ----- where rows keep their cells (D-127) -----

/// "hi" on a screen 120 columns wide stores 2 cells, not 120: on screen and
/// in the scrollback, and after resizes either way.
#[test]
fn rows_store_only_what_was_written() {
    let mut t = term(120, 2);
    for _ in 0..5 {
        t.advance(b"hi\r\n", &mut Rec::default());
    }
    let lens = |t: &patter_vt::Terminal| -> Vec<usize> {
        let s = t.screen();
        s.scrollback().iter().chain(s.rows()).map(|r| r.len()).collect()
    };
    assert_eq!(lens(&t), [2, 2, 2, 2, 2, 0]);
    t.resize(GridSize::new(150, 2));
    assert_eq!(lens(&t), [2, 2, 2, 2, 2, 0]);
    t.resize(GridSize::new(40, 2));
    assert_eq!(lens(&t), [2, 2, 2, 2, 2, 0]);
}

/// A soft-wrapped row is text to the edge, also where it was erased and so
/// no longer stores cells: rejoined, the erased cells are blanks in the
/// line ("ab··ef"), not dropped ("abef").
#[test]
fn a_wrapped_row_keeps_its_erased_cells_through_a_reflow() {
    let mut t = term(4, 2);
    t.advance(b"abcdef\x1b[1;3H\x1b[2X", &mut Rec::default());
    check(snapshot(&t), "|ab··|\\\n|ef··|\ncursor 2,0 visible block");
    t.resize(GridSize::new(8, 2));
    check(snapshot(&t), "|ab··ef··|\n|········|\ncursor 2,0 visible block");
}

/// A line's fill is its last cell, at the edge: colored blanks in the
/// middle are not (the widened row is plain after "a"); colored to the edge
/// is (the widened row is colored to its new edge).
#[test]
fn a_rows_fill_is_its_cell_at_the_edge() {
    let mut t = term(6, 2);
    t.advance(b"a\x1b[41m\x1b[2X\x1b[m", &mut Rec::default());
    t.resize(GridSize::new(10, 2));
    let row = t.screen().row(0);
    assert_eq!(row.len(), 1, "only \"a\" is stored");
    assert_eq!(row.cell(1), patter_vt::Cell::DEFAULT);

    let mut t = term(6, 2);
    t.advance(b"a\x1b[41m\x1b[K\x1b[m", &mut Rec::default());
    let red = t.screen().row(0).cell(5).bg;
    assert!(!red.is_default());
    t.resize(GridSize::new(10, 2));
    let row = t.screen().row(0);
    assert_eq!(row.len(), 10);
    assert!((1..10).all(|c| row.cell(c).bg == red && row.cell(c).ch.is_empty()));
}

/// Short lines take what they hold: 20,000 lines of "short" on a screen 120
/// wide keep 10,000 rows, of 5 cells, in chunks with room for under a
/// tenth of the 1.2 million cells rows as wide as the screen took.
#[test]
fn the_cells_stored_follow_the_text_not_the_width() {
    let mut t = term(120, 24);
    let out = b"short\r\n".repeat(20_000);
    t.advance(&out, &mut Rec::default());
    assert_eq!(t.screen().scrollback().len(), 10_000);
    let cells = t.stored_cells().cells;
    assert!(cells < 120_000, "{cells} cells");
    t.check_rows().unwrap();
}

/// Rows dropped from a full scrollback give their chunks back: the chunks
/// held stay as many however long output goes on.
#[test]
fn chunks_are_given_back_as_the_scrollback_drops_rows() {
    let mut t = term_with(80, 24, TermOptions { scrollback_lines: 1000, ..Default::default() });
    let out: Vec<u8> = (0..20_000).flat_map(|i| format!("line {i} of the output\r\n").into_bytes()).collect();
    t.advance(&out, &mut Rec::default());
    let before = t.stored_cells();
    for _ in 0..10 {
        t.advance(&out, &mut Rec::default());
    }
    assert!(t.stored_cells().chunks <= before.chunks + 1, "{before:?} then {:?}", t.stored_cells());
    t.check_rows().unwrap();
}

/// Rows kept on screen while output scrolls past them (a status area under
/// a scroll region), written at different times, do not each hold the
/// chunk they were written in: they move on as chunks start.
#[test]
fn rows_kept_on_screen_do_not_hold_old_chunks() {
    let mut t = term_with(40, 24, TermOptions { scrollback_lines: 1000, ..Default::default() });
    let out: Vec<u8> = (0..3000).flat_map(|i| format!("line {i}\r\n").into_bytes()).collect();
    t.advance(b"\x1b[1;2r", &mut Rec::default());
    for k in 2..24 {
        t.advance(format!("\x1b[{};1Hstatus {k}\x1b[2;1H", k + 1).as_bytes(), &mut Rec::default());
        t.advance(&out, &mut Rec::default());
    }
    // A thousand rows of some 10 cells, in chunks of 16,384: two or three.
    let chunks = t.stored_cells().chunks;
    assert!(chunks <= 4, "{chunks} chunks");
    assert_eq!(t.screen().row(23).to_text(), "status 23");
    assert_eq!(t.screen().row(2).to_text(), "status 2");
    t.check_rows().unwrap();
}

/// The alternate screen (no scrollback) reuses its rows' cells as it
/// scrolls: a long run of output stays in its first chunk, which has room
/// for two screenfuls (each row moves once, to have the whole width).
#[test]
fn the_alternate_screen_reuses_its_rows() {
    let mut t = term(80, 24);
    t.advance(b"\x1b[?1049h", &mut Rec::default());
    let out: Vec<u8> = (0..50_000).flat_map(|i| format!("line {i} of the output\r\n").into_bytes()).collect();
    t.advance(&out, &mut Rec::default());
    let s = t.stored_cells();
    assert_eq!((s.chunks, s.cells), (1, 2 * 80 * 24));
    t.check_rows().unwrap();
}

/// An erased row keeps its room for what is written next, also the one at
/// the head of its chunk. (Giving that back made the row before it the
/// head: erasing rows written bottom to top released every one, and the
/// chunk, emptied, was made ready again on every redraw.)
#[test]
fn an_erased_screen_keeps_its_rows_room() {
    let mut t = term(10, 4);
    for k in (1..=4).rev() {
        t.advance(format!("\x1b[{k};1Hrow {k}").as_bytes(), &mut Rec::default());
    }
    assert_eq!(t.stored_cells().rows, 4);
    t.advance(b"\x1b[2J", &mut Rec::default());
    assert_eq!(t.stored_cells().rows, 4);
    assert!(t.screen().rows().all(|r| r.is_empty()));
    t.check_rows().unwrap();
}

#[test]
fn scrollback_limit() {
    let opts = TermOptions { scrollback_lines: 3, ..Default::default() };
    let mut t = term_with(2, 1, opts);
    for i in 0..10 {
        t.advance(format!("{i}\r\n").as_bytes(), &mut Rec::default());
    }
    assert_eq!(scrollback_text(&t), "7\n8\n9\n");
    let opts = TermOptions { scrollback_lines: 0, ..Default::default() };
    let mut t = term_with(2, 1, opts);
    t.advance(b"1\r\n2\r\n", &mut Rec::default());
    assert_eq!(scrollback_text(&t), "");
}

/// A region from the top row with lines kept below it (a status line:
/// apt's progress bar) scrolls into the scrollback, as in xterm, VTE and
/// Alacritty: what goes off the top of the primary screen is history
/// (`PLAN.md` 3.3). It was dropped. A region that starts lower, and the
/// alternate screen, keep nothing.
#[test]
fn a_region_from_the_top_row_feeds_scrollback() {
    let mut t = term(4, 4);
    // Rows 1 to 3 scroll, row 4 is the status line.
    t.advance(b"\x1b[1;3r\x1b[4;1Hbar\x1b[1;1H1\r\n2\r\n3\r\n4\r\n5", &mut Rec::default());
    check(snapshot(&t), "|3···|\n|4···|\n|5···|\n|bar·|\ncursor 1,2 visible block");
    assert_eq!(scrollback_text(&t), "1\n2\n");
    // SU in such a region too; the view stays on what it showed.
    t.scroll_display(patter_vt::ScrollDelta::Lines(1));
    t.advance(b"\x1b[2S", &mut Rec::default());
    assert_eq!(scrollback_text(&t), "1\n2\n3\n4\n");
    assert_eq!(t.display_offset(), 3);
    // The limit holds (rows are recycled).
    let opts = TermOptions { scrollback_lines: 2, ..Default::default() };
    let mut t = term_with(2, 3, opts);
    t.advance(b"\x1b[1;2r1\r\n2\r\n3\r\n4\r\n5", &mut Rec::default());
    assert_eq!(scrollback_text(&t), "2\n3\n");
    check(snapshot(&t), "|4·|\n|5·|\n|··|\ncursor 1,1 visible block");
    // A region below the top row, the alternate screen, no scrollback.
    let mut t = term(2, 3);
    t.advance(b"\x1b[2;3r\x1b[3;1H1\n2\n3", &mut Rec::default());
    assert_eq!(scrollback_text(&t), "");
    let mut t = term(2, 3);
    t.advance(b"\x1b[?1049h\x1b[1;2r\x1b[2;1H1\n2\n3\x1b[?1049l", &mut Rec::default());
    assert_eq!(scrollback_text(&t), "");
    let mut t = term_with(2, 3, TermOptions { scrollback_lines: 0, ..Default::default() });
    t.advance(b"\x1b[1;2r\x1b[2;1H1\r\n2\r\n3", &mut Rec::default());
    assert_eq!(scrollback_text(&t), "");
    check(snapshot(&t), "|2·|\n|3·|\n|··|\ncursor 1,1 visible block");
}

#[test]
fn display_offset_views_scrollback() {
    let mut t = term(2, 2);
    t.advance(b"1\r\n2\r\n3\r\n4", &mut Rec::default());
    t.scroll_display(ScrollDelta::Lines(1));
    assert_eq!(t.display_offset(), 1);
    let rows: Vec<String> = (0..2).map(|i| t.display_row(i).to_text()).collect();
    assert_eq!(rows, ["2", "3"]);
    t.scroll_display(ScrollDelta::Top);
    assert_eq!(t.display_offset(), 2);
    t.scroll_display(ScrollDelta::Lines(10));
    assert_eq!(t.display_offset(), 2);
    t.scroll_display(ScrollDelta::PageDown);
    assert_eq!(t.display_offset(), 0);
    t.scroll_display(ScrollDelta::PageUp);
    assert_eq!(t.display_offset(), 2);
    t.scroll_display(ScrollDelta::Bottom);
    assert_eq!(t.display_offset(), 0);
}

#[test]
fn new_output_keeps_a_scrolled_back_view_anchored() {
    let mut t = term(2, 2);
    t.advance(b"1\r\n2\r\n3\r\n4", &mut Rec::default());
    t.scroll_display(ScrollDelta::Lines(1));
    t.advance(b"\r\n5", &mut Rec::default());
    assert_eq!(t.display_offset(), 2);
    let rows: Vec<String> = (0..2).map(|i| t.display_row(i).to_text()).collect();
    assert_eq!(rows, ["2", "3"]);
}

#[test]
fn damage_tracks_changed_rows_and_the_cursor() {
    let mut t = term(4, 3);
    let d = t.take_damage();
    assert!(d.all);
    assert!(t.take_damage().is_empty());
    t.advance(b"\x1b[2;1Hx", &mut Rec::default());
    let d = t.take_damage();
    assert!(!d.all);
    assert_eq!(d.rows.iter().collect::<Vec<_>>(), [1]);
    assert!(d.cursor);
    t.advance(b"\x1b[3;1H", &mut Rec::default());
    let d = t.take_damage();
    assert!(d.rows.is_empty() && d.cursor);
    // Writing the same content still counts (no content comparison).
    t.advance(b"\x1b[2;1Hx\x1b[3;1H", &mut Rec::default());
    assert_eq!(t.take_damage().rows.iter().collect::<Vec<_>>(), [1]);
}

#[test]
fn damage_after_scroll_reports_moved_rows_but_keeps_their_ids() {
    let mut t = term(2, 3);
    t.advance(b"a\r\nb\r\nc", &mut Rec::default());
    t.take_damage();
    let ids: Vec<_> = t.screen().rows().map(|r| (r.id(), r.seq())).collect();
    t.advance(b"\r\nd", &mut Rec::default());
    let d = t.take_damage();
    assert_eq!(d.rows.count(), 3);
    let now: Vec<_> = t.screen().rows().map(|r| (r.id(), r.seq())).collect();
    // Rows "b" and "c" moved up unchanged: same id and seq (renderer cache hits).
    assert_eq!(now[0], ids[1]);
    assert_eq!(now[1], ids[2]);
    assert_ne!(now[2].0, ids[0].0);
}

#[test]
fn damage_all_on_palette_change_resize_screen_switch_and_view_change() {
    let mut t = term(2, 2);
    t.take_damage();
    t.advance(b"\x1b]4;1;#000000\x07", &mut Rec::default());
    assert!(t.take_damage().all);
    t.resize(GridSize::new(3, 2));
    assert!(t.take_damage().all);
    t.advance(b"\x1b[?1049h", &mut Rec::default());
    assert!(t.take_damage().all);
    t.advance(b"\x1b[?1049l1\r\n2\r\n3", &mut Rec::default());
    t.take_damage();
    t.scroll_display(ScrollDelta::Lines(1));
    assert!(t.take_damage().all);
}

#[test]
fn row_seq_changes_on_every_edit() {
    let mut t = term(4, 1);
    let s0 = t.screen().row(0).seq();
    t.advance(b"a", &mut Rec::default());
    let s1 = t.screen().row(0).seq();
    assert_ne!(s0, s1);
    t.advance(b"\x1b[K", &mut Rec::default());
    assert_ne!(s1, t.screen().row(0).seq());
}

#[test]
fn resize_moves_the_active_screens_saved_cursor_with_its_rows() {
    // Regression: only the inactive screen's saved cursor was shifted.
    let mut t = term(10, 24);
    t.advance(b"\x1b[21;1HSAVED\x1b[21;3H\x1b7\x1b[24;1H", &mut Rec::default());
    t.resize(GridSize::new(10, 10));
    t.advance(b"\x1b8x", &mut Rec::default());
    assert_eq!(t.screen().row(6).to_text(), "SAxED");
}

#[test]
fn extreme_scroll_deltas_saturate() {
    let mut t = term(2, 2);
    t.advance(b"1\r\n2\r\n3", &mut Rec::default());
    t.scroll_display(ScrollDelta::Lines(isize::MAX));
    assert_eq!(t.display_offset(), 1);
    t.scroll_display(ScrollDelta::Lines(isize::MIN));
    assert_eq!(t.display_offset(), 0);
}

#[test]
fn recycled_rows_carry_nothing_over() {
    // Rows full of colored, wide and clustered text are recycled through a
    // one-row scrollback; plain text printed on them must be plain.
    let opts = TermOptions { scrollback_lines: 1, ..Default::default() };
    let mut t = term_with(6, 2, opts);
    for _ in 0..5 {
        t.advance(
            "\x1b[41;1;4:3;58;5;2mXX中e\u{301}\x1b]8;;http://x\x07L\x1b]8;;\x07\x1b[m\r\n".as_bytes(),
            &mut Rec::default(),
        );
    }
    t.advance(b"\x1b[2Jab\r\ncd", &mut Rec::default());
    check(snapshot(&t), "|ab····|\n|cd····|\ncursor 2,1 visible block");
    // And with a colored pen, partly over old cells.
    t.advance(b"\r\n\x1b[44mxyz\x1b[m", &mut Rec::default());
    check(snapshot(&t), "|cd····|\n|xyz···|\ncursor 3,1 visible block\nattrs  r1 c0-2 bg=4");
}

#[test]
fn plain_text_over_colored_cells_replaces_their_attributes() {
    check(snap(b"\x1b[41;1mXXXX\x1b[m\rab", 4, 1), "|abXX|\ncursor 2,0 visible block\nattrs  r0 c2-3 bold bg=1");
}

/// The menu's Clear Scrollback and Reset Terminal act on the terminal
/// directly, not as bytes through the parser: the program's output is
/// often in the middle of a sequence or a character at that moment (reads
/// end anywhere), and `ESC [ 3 J` fed in between cut it in two, printing
/// the rest ("196mred") as text.
#[test]
fn the_users_commands_do_not_cut_the_programs_sequences() {
    let row0 = |t: &patter_vt::Terminal| t.screen().row(0).to_text().trim_end().to_string();
    // In the middle of an SGR sequence.
    let mut t = term(20, 2);
    t.advance(b"a\r\nb\r\nc\r\n\x1b[H\x1b[2K\x1b[38;5;", &mut Rec::default());
    assert!(t.line_count() > 2, "something scrolled out");
    t.clear_scrollback();
    assert_eq!(t.line_count(), 2, "the scrollback is gone");
    t.advance(b"196mred", &mut Rec::default());
    assert_eq!(row0(&t), "red");
    // In the middle of a character (3 bytes), and from the alternate screen.
    let mut t = term(20, 2);
    t.advance("x\r\ny\r\nz\x1b[?1049h\x1b[H中".as_bytes().split_last().unwrap().1, &mut Rec::default());
    t.clear_scrollback();
    t.advance(&"中".as_bytes()[2..], &mut Rec::default());
    assert_eq!(row0(&t), "中");
    t.advance(b"\x1b[?1049l", &mut Rec::default());
    assert_eq!(t.line_count(), 2, "the primary screen's scrollback, also from the alternate one");
    // Reset in the middle of a sequence: the sequence still ends normally.
    let mut t = term(20, 2);
    let mut h = Rec::default();
    t.advance(b"\x1b]2;title\x07\x1b[?25l\x1b[5;", &mut h);
    t.reset(&mut h);
    assert!(t.cursor().visible && t.title().is_empty(), "reset as RIS does");
    t.advance(b"31mred", &mut h);
    assert_eq!(row0(&t), "red");
    // Reset inside a string that never ended (a binary file's OSC): the
    // string is abandoned, or everything after it would stay swallowed.
    let mut t = term(20, 2);
    t.advance(b"\x1b]0;never ended ", &mut h);
    t.reset(&mut h);
    t.advance(b"ok", &mut h);
    assert_eq!(row0(&t), "ok");
}
