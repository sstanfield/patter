//! Selection and copy (`PLAN.md` 10.4). Expected texts are written from the
//! plan's rules, not taken from the output.

use patter_vt::{
    Anchor, DEFAULT_WORD_SEPARATORS as SEP, GridSize, NoHost, ScrollDelta, Selection, SelectionKind, TermOptions,
    Terminal,
};

fn term(cols: u16, rows: u16, input: &str) -> Terminal {
    let mut t = Terminal::new(GridSize::new(cols, rows), TermOptions::default());
    t.advance(input.as_bytes(), &mut NoHost);
    t
}

/// Anchor on visible row `row`, column `col`.
fn at(t: &Terminal, row: usize, col: usize) -> Anchor {
    Anchor { row: t.screen().row(row).id(), col }
}

fn select(t: &Terminal, kind: SelectionKind, from: (usize, usize), to: (usize, usize)) -> Selection {
    let mut s = Selection::new(kind, at(t, from.0, from.1));
    s.extend(at(t, to.0, to.1));
    s
}

fn copy(t: &Terminal, kind: SelectionKind, from: (usize, usize), to: (usize, usize)) -> String {
    select(t, kind, from, to).text(t, SEP)
}

#[test]
fn cells_within_and_across_lines() {
    let t = term(10, 3, "hello\r\nworld   x\r\nthird");
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 1), (0, 4)), "ell");
    // Backwards drag selects the same.
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 4), (0, 1)), "ell");
    // Hard line ends: \n, trailing blanks trimmed.
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 3), (2, 2)), "lo\nworld   x\nth");
    assert_eq!(copy(&t, SelectionKind::Cells, (1, 0), (1, 8)), "world");
    // A click without a drag selects nothing.
    assert_eq!(copy(&t, SelectionKind::Cells, (1, 2), (1, 2)), "");
}

/// M5 acceptance: copying soft-wrapped lines adds no newlines, and a blank
/// at the wrap point is kept.
#[test]
fn soft_wrapped_lines_join() {
    let t = term(5, 4, "abcde fghij\r\nnext");
    assert!(t.screen().row(0).wrapped() && t.screen().row(1).wrapped());
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 0), (3, 4)), "abcde fghij\nnext");
    assert_eq!(copy(&t, SelectionKind::Lines, (1, 2), (1, 2)), "abcde fghij");
}

#[test]
fn wide_characters_are_whole() {
    let t = term(10, 1, "a中文b");
    // Starting inside 中 (its spacer at col 2) includes it; ending inside 文
    // (boundary 4, between 文 and its spacer) includes it.
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 2), (0, 4)), "中文");
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 0), (0, 10)), "a中文b");
    let t = term(10, 1, "e\u{301}x 👍🏽!");
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 0), (0, 10)), "e\u{301}x 👍🏽!");
}

#[test]
fn words() {
    let t = term(40, 1, "ls /usr/local/bin; echo \"a b\" x,y");
    let word = |col| copy(&t, SelectionKind::Words, (0, col), (0, col));
    assert_eq!(word(5), "/usr/local/bin", "paths select whole");
    assert_eq!(word(17), ";");
    assert_eq!(word(20), "echo");
    assert_eq!(word(25), "a");

    assert_eq!(word(30), "x");
    // A blank selects the run of blanks (copied as nothing: trailing blanks
    // are trimmed).
    let blanks = |col| select(&t, SelectionKind::Words, (0, col), (0, col)).resolve(&t, SEP).unwrap().columns(0, 40);
    assert_eq!(blanks(26), Some((26, 27)));
    assert_eq!(word(26), "");
    // Dragging extends word by word.
    assert_eq!(copy(&t, SelectionKind::Words, (0, 1), (0, 20)), "ls /usr/local/bin; echo");
    // Words continue over a soft wrap.
    let t = term(6, 2, "foo barbaz");
    assert_eq!(copy(&t, SelectionKind::Words, (1, 1), (1, 1)), "barbaz");
}

#[test]
fn lines_follow_wraps() {
    // 4 columns: "two three" takes rows 1 to 3 (two soft wraps).
    let t = term(4, 6, "one\r\ntwo three\r\nend");
    assert_eq!(copy(&t, SelectionKind::Lines, (0, 1), (0, 1)), "one");
    assert_eq!(copy(&t, SelectionKind::Lines, (2, 0), (2, 0)), "two three");
    assert_eq!(copy(&t, SelectionKind::Lines, (0, 0), (1, 0)), "one\ntwo three");
}

/// M5 acceptance: rectangular selection.
#[test]
fn block() {
    let t = term(10, 3, "abcdefgh\r\n123\r\nABCDEFGH");
    assert_eq!(copy(&t, SelectionKind::Block, (0, 2), (2, 5)), "cde\n3\nCDE");
    assert_eq!(copy(&t, SelectionKind::Block, (2, 5), (0, 2)), "cde\n3\nCDE");
}

/// Anchors follow their rows into scrollback; the selection resolves to the
/// same text after output scrolled it up, and goes when the row is evicted.
#[test]
fn follows_scrolling_and_ends_with_the_row() {
    let opts = TermOptions { scrollback_lines: 2, ..TermOptions::default() };
    let mut t = Terminal::new(GridSize::new(10, 2), opts);
    t.advance(b"first\r\nsecond", &mut NoHost);
    let mut s = select(&t, SelectionKind::Cells, (0, 0), (0, 5));
    assert!(s.still_valid(&t, SEP));
    t.advance(b"\r\nthird", &mut NoHost);
    assert_eq!(s.text(&t, SEP), "first");
    assert!(s.still_valid(&t, SEP), "scrolling into scrollback is not a change");
    let r = s.resolve(&t, SEP).unwrap();
    assert_eq!(r.start.0, 0, "now the oldest scrollback line");
    // Scrolling the view does not change it either.
    t.scroll_display(ScrollDelta::Top);
    assert_eq!(s.text(&t, SEP), "first");
    t.advance(b"\r\n4\r\n5\r\n6", &mut NoHost);
    assert!(!s.still_valid(&t, SEP), "evicted from scrollback");
    assert_eq!(s.text(&t, SEP), "");
}

/// A visible row inside the selection that changes ends it (st); output
/// elsewhere does not.
#[test]
fn changes_inside_end_it() {
    let mut t = term(10, 3, "keep\r\nme\r\n");
    let mut s = select(&t, SelectionKind::Cells, (0, 0), (1, 2));
    assert!(s.still_valid(&t, SEP));
    t.advance(b"below", &mut NoHost);
    assert!(s.still_valid(&t, SEP), "row 2 is outside");
    t.advance(b"\x1b[2;1Hxx", &mut NoHost);
    assert!(!s.still_valid(&t, SEP));
}

/// Switching to the alternate screen: the rows are not there.
#[test]
fn alternate_screen_ends_it() {
    let mut t = term(10, 2, "text");
    let mut s = select(&t, SelectionKind::Cells, (0, 0), (0, 4));
    assert!(s.still_valid(&t, SEP));
    t.advance(b"\x1b[?1049h", &mut NoHost);
    assert!(!s.still_valid(&t, SEP));
}

#[test]
fn columns_per_line() {
    let t = term(10, 3, "a\r\nb\r\nc");
    let r = select(&t, SelectionKind::Cells, (0, 3), (2, 2)).resolve(&t, SEP).unwrap();
    assert_eq!(r.columns(0, 10), Some((3, 10)));
    assert_eq!(r.columns(1, 10), Some((0, 10)));
    assert_eq!(r.columns(2, 10), Some((0, 2)));
    assert_eq!(r.columns(3, 10), None);
}

/// Review fixes (2026-11-30): each case went wrong before.
#[test]
fn a_click_inside_a_wide_character_selects_nothing() {
    let t = term(10, 1, "中文");
    let s = Selection::new(SelectionKind::Cells, at(&t, 0, 1));
    assert_eq!(s.resolve(&t, SEP), None);
    assert_eq!(s.text(&t, SEP), "");
}

#[test]
fn starting_at_the_end_of_a_wrapped_row_adds_no_newline() {
    let t = term(5, 2, "abcdefgh");
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 5), (1, 3)), "fgh");
}

/// A wide character that did not fit at the end of a row wrapped and left
/// that cell empty: copies and words skip it.
#[test]
fn the_cell_left_by_a_wrapped_wide_character_is_not_a_space() {
    let t = term(5, 2, "abcd中x");
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 0), (1, 3)), "abcd中x");
    assert_eq!(copy(&t, SelectionKind::Lines, (0, 0), (0, 0)), "abcd中x");
    assert_eq!(copy(&t, SelectionKind::Words, (0, 1), (0, 1)), "abcd中x");
    assert_eq!(copy(&t, SelectionKind::Words, (1, 0), (1, 0)), "abcd中x");
}

/// Lines inserted into or deleted from the middle of a selection end it.
#[test]
fn inserted_or_deleted_lines_inside_end_it() {
    for seq in ["\x1b[2;1H\x1b[M", "\x1b[2;1H\x1b[L"] {
        let mut t = term(5, 4, "A\r\nB\r\nC");
        let mut s = select(&t, SelectionKind::Cells, (0, 0), (2, 1));
        assert!(s.still_valid(&t, SEP));
        t.advance(seq.as_bytes(), &mut NoHost);
        assert!(!s.still_valid(&t, SEP), "{seq:?}");
    }
}

/// A double click in a one-column alternate screen whose row above is
/// wrapped with the padding mark on its only cell (DCH moved it there):
/// the word search computed `cols - 1 - 1` and, in a release build, walked
/// down from `usize::MAX` for ever.
#[test]
fn word_selection_in_one_column_does_not_underflow() {
    let mut t = Terminal::new(GridSize::new(2, 3), TermOptions::default());
    t.advance("\x1b[?1049ha中\x1b[H\x1b[P".as_bytes(), &mut patter_vt::NoHost);
    t.resize(GridSize::new(1, 3));
    let row1 = t.screen().row(1).id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let s = Selection::new(SelectionKind::Words, Anchor { row: row1, col: 0 });
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            s.resolve(&t, patter_vt::DEFAULT_WORD_SEPARATORS).is_some()
        }));
        let _ = tx.send(r.is_ok());
    });
    match rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(ok) => assert!(ok, "resolve panicked (subtraction overflow in the word search)"),
        Err(_) => panic!("resolve did not return in 5 s"),
    }
}

/// Review (fourth, hardening): tag characters (U+E0020 to U+E007F) draw
/// nothing and are Grapheme_Cluster_Break=Extend, so they attach to any
/// character (up to fifteen in a cell) and came out again in the copied
/// text: ASCII nobody saw, carried by what looked like plain text ("ASCII
/// smuggling"; D-81 already shows them as U+FFFD in a link's address).
/// They mean something only in an emoji tag sequence, after U+1F3F4
/// (UTS #51): there they stay.
#[test]
fn copy_carries_no_hidden_tag_characters() {
    let t = term(20, 1, "ls\u{E0072}\u{E006D}\u{E0020}\u{E002D}\u{E0072}\u{E0066} x");
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 0), (0, 20)), "ls x");
    // The flag of England: a black flag, five tags and the cancel tag.
    let england = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
    let t = term(20, 1, england);
    assert_eq!(copy(&t, SelectionKind::Cells, (0, 0), (0, 20)), england);
}
