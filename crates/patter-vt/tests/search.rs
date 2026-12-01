//! Scrollback search (the search bar). Expected matches written by hand.

use patter_vt::search::{Match, find_all};
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

fn term(cols: u16, rows: u16, input: &str) -> Terminal {
    let mut t = Terminal::new(GridSize::new(cols, rows), TermOptions::default());
    t.advance(input.as_bytes(), &mut NoHost);
    t
}

fn m(l0: usize, c0: usize, l1: usize, c1: usize) -> Match {
    Match { start: (l0, c0), end: (l1, c1) }
}

#[test]
fn finds_every_match_oldest_first_with_smart_case() {
    let t = term(20, 3, "foo bar Foo\r\nfoofoo\r\nnone");
    assert_eq!(find_all(&t, "foo", 100), [m(0, 0, 0, 3), m(0, 8, 0, 11), m(1, 0, 1, 3), m(1, 3, 1, 6)]);
    // An upper-case letter makes it case-sensitive.
    assert_eq!(find_all(&t, "Foo", 100), [m(0, 8, 0, 11)]);
    assert_eq!(find_all(&t, "foo", 2).len(), 2, "the limit");
    assert!(find_all(&t, "", 100).is_empty());
    assert!(find_all(&t, "zzz", 100).is_empty());
}

/// Lines that scrolled into scrollback are searched; a match can cross a
/// soft wrap.
#[test]
fn scrollback_and_wraps() {
    let t = term(5, 2, "first\r\nabcdefgh\r\nlast");
    // "first" is in scrollback now (line 0); "abcdefgh" wraps at 5 columns.
    assert_eq!(find_all(&t, "first", 10), [m(0, 0, 0, 5)]);
    assert_eq!(find_all(&t, "def", 10), [m(1, 3, 2, 1)]);
    let mt = find_all(&t, "def", 10)[0];
    assert_eq!(mt.columns(1, 5), Some((3, 5)));
    assert_eq!(mt.columns(2, 5), Some((0, 1)));
}

/// Wide characters and clusters are matched as text and highlighted whole.
#[test]
fn wide_characters() {
    let t = term(10, 1, "a中文b");
    assert_eq!(find_all(&t, "文b", 10), [m(0, 3, 0, 6)]);
}

/// Review (2026-12-01): a match across a row that wrapped because a wide
/// character did not fit; the padding cell left at the row's end is not
/// text (copy already skipped it, search did not).
#[test]
fn search_skips_wrap_padding() {
    let t = term(4, 3, "abc日");
    assert_eq!(find_all(&t, "c日", 10).len(), 1);
}

/// More matches than the limit: the newest are kept, so the ones on the
/// screen are highlighted and the search starts there (review, after M9).
#[test]
fn the_limit_keeps_the_newest_matches() {
    let opts = TermOptions { scrollback_lines: 1000, ..TermOptions::default() };
    let mut t = Terminal::new(GridSize::new(20, 3), opts);
    for i in 0..100 {
        t.advance(format!("hit {i}\r\n").as_bytes(), &mut NoHost);
    }
    t.advance(b"hit on screen hit", &mut NoHost);
    let screen_line = t.line_count() - 1;
    let found = find_all(&t, "hit", 10);
    assert_eq!(found.len(), 10);
    assert_eq!(found[9].start, (screen_line, 14), "the newest match is kept");
    assert_eq!(found[8].start, (screen_line, 0));
    assert_eq!(found[7].start, (screen_line - 1, 0), "oldest first, as before");
    // A limit inside one logical line keeps its last matches.
    assert_eq!(find_all(&t, "hit", 1)[0].start, (screen_line, 14));
}
