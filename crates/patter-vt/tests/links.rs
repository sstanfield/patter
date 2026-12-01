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
