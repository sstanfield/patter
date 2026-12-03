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

/// Seam 7 (the multiplexer notes): a search kept across output. Lines that
/// did not change are not scanned again, new and changed ones are, and the
/// result is always what a fresh search finds.
#[test]
fn a_kept_search_follows_output() {
    use patter_vt::search::Search;
    let opts = TermOptions { scrollback_lines: 1000, ..TermOptions::default() };
    let mut t = Terminal::new(GridSize::new(12, 4), opts);
    let mut s = Search::new(100);
    s.set_text("ab");
    t.advance(b"ab\r\nxx ab ab\r\nzz", &mut NoHost);
    assert!(s.update(&t));
    assert_eq!(s.matches(), [m(0, 0, 0, 2), m(1, 3, 1, 5), m(1, 6, 1, 8)]);
    assert!(!s.update(&t), "nothing changed");
    // A line changes (the last match goes), another is written.
    t.advance(b"\x1b[2;7HXX\x1b[4;1Hab", &mut NoHost);
    assert!(s.update(&t));
    assert_eq!(s.matches(), [m(0, 0, 0, 2), m(1, 3, 1, 5), m(3, 0, 3, 2)]);
    assert_eq!(s.matches(), find_all(&t, "ab", 100));
    // A line wraps into the next: one logical line, matched across.
    t.advance(b"\r\n0123456789xa", &mut NoHost);
    s.update(&t);
    t.advance(b"b", &mut NoHost);
    s.update(&t);
    assert_eq!(s.matches(), find_all(&t, "ab", 100));
    assert_eq!(s.matches().last(), Some(&m(4, 11, 5, 1)));
}

/// The current match is held by its row, so it stays the same text when
/// the scrollback is full and every line number shifts; a match that goes
/// away leaves no current one.
#[test]
fn the_current_match_follows_its_row() {
    use patter_vt::search::Search;
    let opts = TermOptions { scrollback_lines: 5, ..TermOptions::default() };
    let mut t = Terminal::new(GridSize::new(10, 3), opts);
    for i in 0..8 {
        t.advance(format!("row {i}\r\n").as_bytes(), &mut NoHost);
    }
    let mut s = Search::new(100);
    s.set_text("row 6");
    s.update(&t);
    s.set_current(Some(0));
    let before = s.current_match().unwrap();
    t.advance(b"more\r\nand more\r\n", &mut NoHost); // the scrollback is full: lines shift
    s.update(&t);
    let after = s.current_match().unwrap();
    assert_eq!(after.start.0 + 2, before.start.0, "the same row, two lines up now");
    // Stepping from it, and round.
    s.set_text("row");
    s.update(&t);
    let n = s.matches().len();
    assert_eq!(s.current(), None);
    s.step(false);
    assert_eq!(s.current(), Some(n - 1), "from none: the newest");
    s.step(true);
    assert_eq!(s.current(), Some(0), "round to the oldest");
    // Its row scrolls out of the scrollback: no current match.
    for _ in 0..20 {
        t.advance(b"x\r\n", &mut NoHost);
    }
    s.update(&t);
    assert_eq!(s.current(), None);
    assert!(s.matches().is_empty());
}

/// Review (2026-12-02): the edges. The very first and the very last cell,
/// a needle longer than a row and one as long as the whole logical line,
/// letters outside ASCII folded, a needle of blanks at a row's end.
#[test]
fn edges() {
    let t = term(4, 3, "abcdefghijkl");
    assert_eq!(find_all(&t, "a", 10), [m(0, 0, 0, 1)]);
    assert_eq!(find_all(&t, "l", 10), [m(2, 3, 2, 4)]);
    assert_eq!(find_all(&t, "bcdefghijk", 10), [m(0, 1, 2, 3)], "longer than a row");
    assert_eq!(find_all(&t, "abcdefghijkl", 10), [m(0, 0, 2, 4)], "the whole line");
    assert!(find_all(&t, "abcdefghijklm", 10).is_empty(), "longer than the line");
    let t = term(12, 2, "ÉCOLE Ärger\r\nx");
    assert_eq!(find_all(&t, "école", 10), [m(0, 0, 0, 5)]);
    assert_eq!(find_all(&t, "ärger", 10), [m(0, 6, 0, 11)]);
    assert!(find_all(&t, "École", 10).is_empty(), "a capital: case counts");
    // The blank cells after the text are spaces; the next row is another line.
    assert_eq!(find_all(&t, "r ", 10), [m(0, 10, 0, 12)]);
    assert!(find_all(&t, "r x", 10).is_empty(), "not across a hard line end");
}

/// Review (2026-12-02): a kept search against one made new, through
/// output that scrolls rows out of a small scrollback, resizes that
/// reflow, wide characters at the wrap, erasing and the alternate screen.
#[test]
fn a_kept_search_is_a_fresh_one_through_everything() {
    use patter_vt::search::Search;
    let mut rng = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |n: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % n
    };
    let opts = TermOptions { scrollback_lines: 12, ..TermOptions::default() };
    let mut t = Terminal::new(GridSize::new(9, 4), opts);
    let mut s = Search::new(7);
    let words = [
        "ab",
        "abab",
        "中ab",
        "b a",
        "É",
        "é",
        "\r\n",
        "\r\n",
        "\x1b[2J",
        "\x1b[H",
        "\x1b[K",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "aba\u{301}b",
    ];
    for step in 0..3000 {
        match next(12) {
            0 => t.resize(GridSize::new(2 + next(12) as u16, 1 + next(5) as u16)),
            1 => s.set_text(["ab", "a", "b a", "é", "É", "ba", ""][next(7) as usize]),
            2 => s.step(next(2) == 0),
            _ => t.advance(words[next(words.len() as u64) as usize].as_bytes(), &mut NoHost),
        }
        s.update(&t);
        assert_eq!(s.matches(), find_all(&t, s.text(), 7), "step {step}: {:?}", s.text());
        if let Some(c) = s.current_match() {
            assert!(s.matches().contains(&c), "step {step}");
        }
        let top = t.view_top();
        let rows = t.size().rows as usize;
        let want: Vec<Match> =
            s.matches().iter().copied().filter(|m| m.end.0 >= top && m.start.0 < top + rows).collect();
        assert_eq!(s.visible(top, rows), want, "step {step}");
    }
}
