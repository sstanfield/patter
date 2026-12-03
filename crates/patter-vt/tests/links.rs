//! Links under a cell (`PLAN.md` 11.4, M9): OSC 8 hyperlinks and URLs in
//! the text, over soft wraps. Expected ranges worked out by hand.

mod common;
use common::*;
use patter_vt::links::link_at;
use patter_vt::search::Match;

#[test]
fn a_url_in_text_across_a_wrap() {
    // 10 columns: "go https:/" then "/a.b/c." on the next row (soft wrap).
    let mut t = term(10, 3);
    t.advance(b"go https://a.b/c.", &mut Rec::default());
    let want = Some(("https://a.b/c".to_string(), Match { start: (0, 3), end: (1, 6) }));
    for (line, col) in [(0, 3), (0, 9), (1, 0), (1, 5)] {
        assert_eq!(link_at(&t, line, col).map(|l| (l.uri, l.range)), want, "at {line},{col}");
    }
    assert_eq!(link_at(&t, 0, 1), None, "\"go\"");
    assert_eq!(link_at(&t, 1, 6), None, "the full stop after it");
}

#[test]
fn an_osc_8_link_covers_its_cells() {
    let mut t = term(20, 1);
    t.advance(b"see \x1b]8;;https://example.com\x07the docs\x1b]8;;\x07 now", &mut Rec::default());
    let l = link_at(&t, 0, 6).unwrap();
    assert_eq!((l.uri.as_str(), l.range), ("https://example.com", Match { start: (0, 4), end: (0, 12) }));
    assert_eq!(link_at(&t, 0, 13), None);
}

/// The padding a wide character leaves at a wrapped row's end is not a
/// space: the URL and the OSC 8 link go on across it (review, after M9).
#[test]
fn links_cross_the_padding_of_a_wide_character() {
    let mut t = term(10, 3);
    t.advance("https://a例.jp".as_bytes(), &mut Rec::default());
    let l = link_at(&t, 0, 0).map(|l| (l.uri, l.range));
    assert_eq!(l, Some(("https://a例.jp".to_string(), Match { start: (0, 0), end: (1, 5) })));
    let mut t = term(10, 3);
    t.advance("\x1b]8;;https://x.y\x07abcdefghi例jk\x1b]8;;\x07".as_bytes(), &mut Rec::default());
    assert_eq!(link_at(&t, 0, 0).map(|l| l.range), Some(Match { start: (0, 0), end: (1, 4) }));
}

/// A URL keeps every code point of its clusters: the link opened is the
/// text shown.
#[test]
fn a_url_keeps_its_combining_marks() {
    let mut t = term(30, 1);
    t.advance("https://cafe\u{301}.com/".as_bytes(), &mut Rec::default());
    assert_eq!(link_at(&t, 0, 0).map(|l| l.uri).as_deref(), Some("https://cafe\u{301}.com/"));
}

/// OSC 8 cells with the same id and target are one link, even drawn in
/// pieces with a style change between them (as editors do).
#[test]
fn osc_8_pieces_with_one_id_are_one_link() {
    let mut t = term(20, 1);
    t.advance(
        b"\x1b]8;id=1;https://x.y\x07foo\x1b]8;;\x07\x1b[1m\x1b]8;id=1;https://x.y\x07bar\x1b]8;;\x07",
        &mut Rec::default(),
    );
    assert_eq!(link_at(&t, 0, 0).map(|l| l.range), Some(Match { start: (0, 0), end: (0, 6) }));
    // Without ids, two separate links stay two.
    let mut t = term(20, 1);
    t.advance(b"\x1b]8;;https://x.y\x07foo\x1b]8;;\x07\x1b]8;;https://x.y\x07bar\x1b]8;;\x07", &mut Rec::default());
    assert_eq!(link_at(&t, 0, 0).map(|l| l.range), Some(Match { start: (0, 0), end: (0, 3) }));
}

/// The lookup runs on every mouse move with the link modifier held: on one
/// logical line of 10,000 rows it looks only near the pointer.
#[test]
fn a_huge_logical_line_is_looked_at_near_the_pointer() {
    let opts = patter_vt::TermOptions { scrollback_lines: 10_000, ..patter_vt::TermOptions::default() };
    let mut t = patter_vt::Terminal::new(patter_vt::GridSize::new(80, 24), opts);
    let mut s = String::from("https://start.example/");
    s.push_str(&"x".repeat(80 * 10_000));
    t.advance(s.as_bytes(), &mut Rec::default());
    let mid = t.line_count() / 2;
    let start = std::time::Instant::now();
    for _ in 0..20 {
        let _ = link_at(&t, mid, 5);
    }
    let per = start.elapsed() / 20;
    // A walk of the whole line took 10 ms per call in release (far more in
    // a debug build); near the pointer it is microseconds.
    assert!(per < std::time::Duration::from_millis(2), "{per:?} per lookup");
}

/// A URL followed by rows of closing brackets: the lookup runs on every
/// mouse move, and counted the brackets again for each one it cut
/// (57 ms per call at 300 columns).
#[test]
fn link_lookup_with_many_trailing_brackets_is_not_quadratic() {
    let cols = 300u16;
    let mut t = term(cols, 70);
    let mut s = String::from("https://x.y/");
    s.push_str(&")".repeat(cols as usize * 66));
    t.advance(s.as_bytes(), &mut patter_vt::NoHost);
    let start = std::time::Instant::now();
    for _ in 0..10 {
        assert_eq!(link_at(&t, 0, 5).map(|l| l.uri).as_deref(), Some("https://x.y/"));
    }
    let per = start.elapsed() / 10;
    assert!(per < std::time::Duration::from_millis(15), "{per:?} per lookup");
}

/// Brackets are still balanced as before: one closing bracket too many is
/// the text's, inner pairs are the URL's.
#[test]
fn trailing_brackets_are_balanced() {
    let uri = |text: &str, col: usize| {
        let mut t = term(60, 2);
        t.advance(text.as_bytes(), &mut patter_vt::NoHost);
        link_at(&t, 0, col).map(|l| l.uri)
    };
    assert_eq!(uri("(see https://a.b/w_(x))).", 8).as_deref(), Some("https://a.b/w_(x)"));
    assert_eq!(uri("[https://a.b/[1]]]", 3).as_deref(), Some("https://a.b/[1]"));
    assert_eq!(uri("https://a.b/(x)],", 3).as_deref(), Some("https://a.b/(x)"));
    assert_eq!(uri("https://a.b/x)).", 3).as_deref(), Some("https://a.b/x"));
}

/// URLs in plain text over a range of lines, for pitter's OSC 8: each
/// once, one that wraps is found from either of its rows, an OSC 8 link is
/// left alone (it is already one), and a scheme alone is nothing.
#[test]
fn text_links_over_lines() {
    use patter_vt::links::text_links;
    let mut t = term(20, 5);
    t.advance(
        b"see https://a.b/c.\r\nx https://example.org/long/path y\r\n\x1b]8;;https://z\x1b\\https://q.r\x1b]8;;\x1b\\ \r\nhttps:// no",
        &mut patter_vt::NoHost,
    );
    let all = text_links(&t, 0, 4);
    let found: Vec<(&str, Match)> = all.iter().map(|l| (l.uri.as_str(), l.range)).collect();
    assert_eq!(
        found,
        [
            ("https://a.b/c", Match { start: (0, 4), end: (0, 17) }),
            ("https://example.org/long/path", Match { start: (1, 2), end: (2, 11) }),
        ]
    );
    // From the second row of the one that wraps.
    let from_second: Vec<String> = text_links(&t, 2, 2).into_iter().map(|l| l.uri).collect();
    assert_eq!(from_second, ["https://example.org/long/path"]);
    assert!(text_links(&t, 3, 4).is_empty());
}

/// What one pass over a run of URL characters finds, by hand: of schemes
/// one right after the other the last starts the URL, a bracket around a
/// URL and the sentence's punctuation are not its, and a scheme at the
/// end is nothing.
#[test]
fn text_links_in_one_row() {
    use patter_vt::links::text_links;
    let mut t = term(80, 2);
    // Columns: 0 "http://", 7 "http://a.b/c", 19 ",", 21 "(", 22
    // "https://x.y/z", 35 ")", 37 "file:///etc/hosts", 54 ".", 56 "http://".
    t.advance(b"http://http://a.b/c, (https://x.y/z) file:///etc/hosts. http://", &mut patter_vt::NoHost);
    let all = text_links(&t, 0, 1);
    let found: Vec<(&str, Match)> = all.iter().map(|l| (l.uri.as_str(), l.range)).collect();
    assert_eq!(
        found,
        [
            ("http://a.b/c", Match { start: (0, 7), end: (0, 19) }),
            ("https://x.y/z", Match { start: (0, 22), end: (0, 35) }),
            ("file:///etc/hosts", Match { start: (0, 37), end: (0, 54) }),
        ]
    );
    // A scheme inside a URL does not start another one.
    let mut t = term(80, 2);
    t.advance(b"https://web.archive.org/web/http://example.com/ x", &mut patter_vt::NoHost);
    let all = text_links(&t, 0, 1);
    let found: Vec<(&str, Match)> = all.iter().map(|l| (l.uri.as_str(), l.range)).collect();
    assert_eq!(found, [("https://web.archive.org/web/http://example.com/", Match { start: (0, 0), end: (0, 47) })]);
}

/// A URL in text is at most 4096 characters: a longer run is cut there,
/// for the list and under the pointer alike (what is handed on as a link,
/// and what one lookup costs, stay bounded).
#[test]
fn a_url_in_text_is_cut_at_4096_characters() {
    use patter_vt::links::text_links;
    let mut t = term(300, 20);
    // 8 + 4200 characters: 14 rows of 300 and 8 more.
    let text = format!("https://{}", "a".repeat(4200));
    t.advance(text.as_bytes(), &mut patter_vt::NoHost);
    // 4096 = 13 * 300 + 196: the last one is in row 13, column 195.
    let range = Match { start: (0, 0), end: (13, 196) };
    let all = text_links(&t, 0, 0);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].range, range);
    assert_eq!(all[0].uri, text[..4096]);
    assert_eq!(link_at(&t, 13, 195).map(|l| (l.uri.len(), l.range)), Some((4096, range)));
    assert_eq!(link_at(&t, 0, 3).map(|l| (l.uri.len(), l.range)), Some((4096, range)));
    assert_eq!(link_at(&t, 13, 196), None, "past the cut");
    assert_eq!(link_at(&t, 14, 7), None, "past the cut");
}

/// Review (fourth): `text_links` (pitter calls it for every pane on every
/// frame it composes) looked at the whole run of URL characters again for
/// every scheme in it: a screen of `http://http://http://...` (no blanks)
/// cost 195 ms per call at 300x80 in a release build (1 ms at 80x24), so a
/// `cat` of such a file stalls pitter for as long as it is on screen.
/// The same number of schemes with a blank after each costs a fraction of
/// a millisecond; the two must be of the same order.
#[test]
fn text_links_with_a_scheme_in_every_word_is_not_quadratic() {
    use patter_vt::links::text_links;
    let (cols, rows) = (300u16, 80u16);
    let cells = cols as usize * rows as usize - 1;
    let time = |text: &str| {
        let mut t = term(cols, rows);
        t.advance(text.as_bytes(), &mut patter_vt::NoHost);
        let start = std::time::Instant::now();
        let n = text_links(&t, 0, rows as usize - 1).len();
        (start.elapsed(), n)
    };
    // One run of URL characters over the whole screen, a scheme every 7.
    let run: String = "http://".chars().cycle().take(cells).collect();
    // About as many schemes, a blank after each.
    let spaced: String = "http:// ".chars().cycle().take(cells).collect();
    let (spaced_time, _) = time(&spaced);
    let (run_time, _) = time(&run);
    assert!(
        run_time < spaced_time * 20 + std::time::Duration::from_millis(20),
        "{run_time:?} for one run of schemes, {spaced_time:?} with blanks between"
    );
}
