//! Links under a cell (`PLAN.md` 11.4): an OSC 8 hyperlink, else a URL in
//! the text found without regular expressions. Both are looked for over the
//! logical line (soft-wrapped rows joined), so a link can cross a wrap.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::row::Hyperlink;
use crate::search::{Match, push_row};
use crate::term::Terminal;

/// A link and the cells it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Its target.
    pub uri: String,
    /// The cells, as absolute lines and columns (as search matches are).
    pub range: Match,
}

/// URL schemes recognized in plain text.
const TEXT_SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

/// Rows looked at on each side of the pointer's row: the lookup runs on
/// every mouse move, and a logical line can be the whole scrollback (a URL
/// longer than this many rows is cut, which no real one is).
const NEAR_ROWS: usize = 32;

/// One logical line (or the part near the pointer): each character with the
/// cell it came from (absolute line, column, width) and the cell's
/// hyperlink. Every code point of a cluster is there, against its cell, and
/// the padding a wide character leaves at a row's end is not.
struct Logical {
    chars: Vec<char>,
    cells: Vec<(usize, usize, usize)>,
    links: Vec<Option<Arc<Hyperlink>>>,
}

fn logical_line(term: &Terminal, line: usize) -> Option<Logical> {
    term.line(line)?;
    let mut first = line;
    while first > 0 && line - first < NEAR_ROWS && term.line(first - 1).is_some_and(|r| r.wrapped()) {
        first -= 1;
    }
    let cols = term.size().cols as usize;
    let mut l = Logical { chars: Vec::new(), cells: Vec::new(), links: Vec::new() };
    let mut at = first;
    while let Some(row) = term.line(at) {
        let from = l.cells.len();
        push_row(row, at, cols, false, &mut l.chars, &mut l.cells);
        l.links
            .extend(l.cells[from..].iter().map(|&(_, col, _)| row.extra(&row.cell(col)).and_then(|e| e.link.clone())));
        at += 1;
        if !row.wrapped() || at > line + NEAR_ROWS {
            break;
        }
    }
    (!l.chars.is_empty()).then_some(l)
}

/// Cells belong to one link: the same hyperlink, or (drawn in pieces) the
/// same `id=` and target.
fn same_link(a: &Hyperlink, b: &Arc<Hyperlink>) -> bool {
    core::ptr::eq(a, &**b) || (a.id.is_some() && a.id == b.id && a.uri == b.uri)
}

/// The link at absolute line `line`, column `col`: the cell's OSC 8
/// hyperlink (all the cells around it with the same link), else a URL in the
/// text around it.
pub fn link_at(term: &Terminal, line: usize, col: usize) -> Option<Link> {
    let l = logical_line(term, line)?;
    let i = l.cells.iter().position(|&(ln, c, w)| ln == line && (c..c + w).contains(&col))?;
    let range = |a: usize, b: usize| {
        let (l0, c0, _) = l.cells[a];
        let (l1, c1, w1) = l.cells[b - 1];
        Match { start: (l0, c0), end: (l1, c1 + w1) }
    };
    if let Some(link) = &l.links[i] {
        let same = |k: usize| l.links[k].as_ref().is_some_and(|o| same_link(link, o));
        let a = (0..=i).rev().take_while(|&k| same(k)).last().unwrap_or(i);
        let b = (i..l.links.len()).take_while(|&k| same(k)).last().unwrap_or(i) + 1;
        return Some(Link { uri: link.uri.clone(), range: range(a, b) });
    }
    let (a, b) = url_around(&l.chars, i)?;
    Some(Link { uri: l.chars[a..b].iter().collect(), range: range(a, b) })
}

/// The URLs written as plain text (not OSC 8 links) on absolute lines
/// `[first, last]`, each once, oldest first: what a multiplexer passes on as
/// OSC 8 so that the terminal it runs in can open them.
pub fn text_links(term: &Terminal, first: usize, last: usize) -> Vec<Link> {
    let mut out: Vec<Link> = Vec::new();
    let mut line = first;
    while line <= last {
        let Some(l) = logical_line(term, line) else { break };
        let covered = l.cells.last().map_or(line, |c| c.0);
        let mut i = 0;
        while i < l.chars.len() {
            let scheme = TEXT_SCHEMES.iter().find(|p| l.chars[i..].iter().take(p.len()).copied().eq(p.chars()));
            let Some(p) = scheme else {
                i += 1;
                continue;
            };
            let at = (i + p.len()).min(l.chars.len() - 1);
            match url_around(&l.chars, at) {
                Some((a, b)) if a == i && l.links[a..b].iter().all(Option::is_none) => {
                    let (l0, c0, _) = l.cells[a];
                    let (l1, c1, w1) = l.cells[b - 1];
                    let range = Match { start: (l0, c0), end: (l1, c1 + w1) };
                    if range.end.0 >= first && range.start.0 <= last && !out.iter().any(|o| o.range == range) {
                        out.push(Link { uri: l.chars[a..b].iter().collect(), range });
                    }
                    i = b;
                }
                _ => i += p.len(),
            }
        }
        line = covered.max(line) + 1;
    }
    out
}

/// A character that can be part of a URL found in text.
fn url_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^')
}

/// The URL in `chars` covering index `i`, as a range.
fn url_around(chars: &[char], i: usize) -> Option<(usize, usize)> {
    if !url_char(chars[i]) {
        return None;
    }
    // The run of URL characters around `i`, then a scheme inside it at or
    // before `i`.
    let mut a = i;
    while a > 0 && url_char(chars[a - 1]) {
        a -= 1;
    }
    let mut b = i + 1;
    while b < chars.len() && url_char(chars[b]) {
        b += 1;
    }
    let start = (a..=i).rev().find(|&s| {
        TEXT_SCHEMES.iter().any(|p| chars.len() >= s + p.len() && chars[s..s + p.len()].iter().copied().eq(p.chars()))
    })?;
    // Trailing punctuation is the sentence's, and a closing bracket without
    // its opening one inside the URL is the text around it: `(see https://x)`.
    // The brackets are counted once (counting again for each one cut made
    // a URL followed by rows of `)` cost 57 ms per mouse move).
    let count = |ch: char| chars[start..b].iter().filter(|&&c| c == ch).count();
    let (round, mut round_closed) = (count('('), count(')'));
    let (square, mut square_closed) = (count('['), count(']'));
    loop {
        let &last = chars[start..b].last()?;
        match last {
            '.' | ',' | ':' | ';' | '!' | '?' | '\'' => {}
            ')' if round_closed > round => round_closed -= 1,
            ']' if square_closed > square => square_closed -= 1,
            _ => break,
        }
        b -= 1;
    }
    let scheme_len = TEXT_SCHEMES.iter().find(|p| chars[start..].iter().take(p.len()).copied().eq(p.chars()))?.len();
    // A scheme alone is not a link, and `i` must be inside what is left.
    (b > start + scheme_len && i < b).then_some((start, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str, at: usize) -> Option<String> {
        let chars: Vec<char> = text.chars().collect();
        url_around(&chars, at).map(|(a, b)| chars[a..b].iter().collect())
    }

    #[test]
    fn urls_in_text() {
        assert_eq!(url("see https://example.com/a?b=1.", 10).as_deref(), Some("https://example.com/a?b=1"));
        assert_eq!(
            url("(see https://en.wikipedia.org/wiki/Rust_(language))", 20).as_deref(),
            Some("https://en.wikipedia.org/wiki/Rust_(language)")
        );
        assert_eq!(url("(https://x.org/a)", 3).as_deref(), Some("https://x.org/a"));
        assert_eq!(url("file:///etc/hosts, then", 2).as_deref(), Some("file:///etc/hosts"));
        assert_eq!(url("<http://a.b>", 3).as_deref(), Some("http://a.b"));
        assert_eq!(url("just text", 2), None);
        assert_eq!(url("https:// alone", 2), None);
        assert_eq!(url("ftp://not.this", 3), None);
        // The click must be on the URL, not on the punctuation trimmed off.
        assert_eq!(url("https://a.b.", 11), None);
    }
}
