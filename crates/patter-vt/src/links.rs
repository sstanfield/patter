//! Links under a cell (`PLAN.md` 11.4): an OSC 8 hyperlink, else a URL in
//! the text found without regular expressions. Both are looked for over the
//! logical line (soft-wrapped rows joined), so a link can cross a wrap.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::row::{Hyperlink, RowId};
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
        let n = l.chars.len();
        let mut i = 0;
        while i < n {
            if !url_char(l.chars[i]) {
                i += 1;
                continue;
            }
            // One run of URL characters, looked at once: every scheme in
            // it is a step, not another pass over the run (a screen of
            // `http://http://...` once cost 195 ms a call at 300x80).
            let end = i + l.chars[i..].iter().position(|&c| !url_char(c)).unwrap_or(n - i);
            let mut s = i;
            while s < end {
                let Some(scheme) = scheme_at(&l.chars, s) else {
                    s += 1;
                    continue;
                };
                // Of schemes one right after the other the last one starts
                // the URL, as under the pointer (`url_around`).
                if scheme_at(&l.chars, s + scheme).is_some() {
                    s += scheme;
                    continue;
                }
                match url_from(&l.chars, s, scheme, end) {
                    Some(b) if l.links[s..b].iter().all(Option::is_none) => {
                        let (l0, c0, _) = l.cells[s];
                        let (l1, c1, w1) = l.cells[b - 1];
                        let range = Match { start: (l0, c0), end: (l1, c1 + w1) };
                        if range.end.0 >= first && range.start.0 <= last && !out.iter().any(|o| o.range == range) {
                            out.push(Link { uri: l.chars[s..b].iter().collect(), range });
                        }
                        s = b;
                    }
                    _ => s += scheme,
                }
            }
            i = end;
        }
        line = covered.max(line) + 1;
    }
    out
}

/// [`text_links`] kept between frames: found again only when a row it
/// reads (the range and the rows a wrapped line may reach beyond it)
/// changed, by each row's identity and change count, or the range or the
/// width did. A multiplexer redraws every pane on any change; the panes
/// that did not change cost a look at their rows' counts.
#[derive(Debug, Default)]
pub struct TextLinks {
    key: Vec<(RowId, u32)>,
    range: (usize, usize, u16),
    links: Vec<Link>,
    /// How many times the links were found (tests).
    runs: usize,
}

impl TextLinks {
    /// Nothing kept yet.
    pub fn new() -> TextLinks {
        TextLinks::default()
    }

    /// [`text_links`]`(term, first, last)`, again only if what it reads
    /// changed.
    pub fn get(&mut self, term: &Terminal, first: usize, last: usize) -> &[Link] {
        let range = (first, last, term.size().cols);
        let lines = first.saturating_sub(NEAR_ROWS)..=last.saturating_add(NEAR_ROWS);
        let mut same = range == self.range;
        let mut n = 0;
        for line in lines {
            let Some(row) = term.line(line) else { break };
            let k = (row.id(), row.seq());
            if same && self.key.get(n) != Some(&k) {
                same = false;
                self.key.truncate(n);
            }
            if !same {
                self.key.push(k);
            }
            n += 1;
        }
        if !same || self.key.len() != n {
            self.key.truncate(n);
            self.range = range;
            self.links = text_links(term, first, last);
            self.runs += 1;
        }
        &self.links
    }

    /// How many times the links were found rather than kept.
    pub fn runs(&self) -> usize {
        self.runs
    }
}

/// A URL found in text is at most this many characters; a longer one is cut
/// there (none is: what browsers and servers take ends far below). It
/// bounds what one lookup costs and what is handed on as a link.
const URL_MAX: usize = 4096;

/// A character that can be part of a URL found in text.
fn url_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^')
}

/// The length of the scheme that starts at `chars[s]`, if one does.
fn scheme_at(chars: &[char], s: usize) -> Option<usize> {
    let rest = chars.get(s..)?;
    TEXT_SCHEMES.iter().find(|p| rest.iter().take(p.len()).copied().eq(p.chars())).map(|p| p.len())
}

/// Where the URL that starts at `chars[start]` with a scheme of `scheme`
/// characters ends, inside the run of URL characters that ends at `end`;
/// `None` when nothing is left after the scheme.
fn url_from(chars: &[char], start: usize, scheme: usize, end: usize) -> Option<usize> {
    let mut b = end.min(start + URL_MAX);
    // Trailing punctuation is the sentence's, and a closing bracket without
    // its opening one inside the URL is the text around it: `(see https://x)`.
    // The brackets are counted once (counting again for each one cut made
    // a URL followed by rows of `)` cost 57 ms per mouse move).
    let count = |ch: char| chars[start..b].iter().filter(|&&c| c == ch).count();
    let (round, mut round_closed) = (count('('), count(')'));
    let (square, mut square_closed) = (count('['), count(']'));
    while b > start + scheme {
        match chars[b - 1] {
            '.' | ',' | ':' | ';' | '!' | '?' | '\'' => {}
            ')' if round_closed > round => round_closed -= 1,
            ']' if square_closed > square => square_closed -= 1,
            _ => return Some(b),
        }
        b -= 1;
    }
    None // a scheme alone is not a link
}

/// The URL in `chars` covering index `i`, as a range.
fn url_around(chars: &[char], i: usize) -> Option<(usize, usize)> {
    if !url_char(chars[i]) {
        return None;
    }
    // The last scheme at or before `i` in the run of URL characters around
    // it, no further back than a URL is long.
    let mut start = i;
    let scheme = loop {
        if let Some(len) = scheme_at(chars, start) {
            break len;
        }
        if start == 0 || i - start + 1 >= URL_MAX || !url_char(chars[start - 1]) {
            return None;
        }
        start -= 1;
    };
    let limit = chars.len().min(start + URL_MAX);
    let mut end = i + 1;
    while end < limit && url_char(chars[end]) {
        end += 1;
    }
    // `i` must be inside what is left when the punctuation is cut.
    url_from(chars, start, scheme, end).filter(|&b| i < b).map(|b| (start, b))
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

    /// The fourth review's Later list: pitter found every pane's links on
    /// every frame. `TextLinks` finds them again only when a row changed.
    #[test]
    fn text_links_are_kept_until_a_row_changes() {
        use crate::{GridSize, NoHost, TermOptions};
        let mut t = Terminal::new(GridSize { cols: 20, rows: 4 }, TermOptions::default());
        t.advance(b"see https://a.b/c\r\nand more", &mut NoHost);
        let mut cache = TextLinks::new();
        let top = t.view_top();
        let want = text_links(&t, top, top + 3);
        assert_eq!(want.len(), 1);
        assert_eq!(cache.get(&t, top, top + 3), want.as_slice());
        assert_eq!(cache.get(&t, top, top + 3), want.as_slice());
        assert_eq!(cache.runs(), 1, "kept");
        // A row written to: found again.
        t.advance(b"\r\nhttp://x.y", &mut NoHost);
        let want = text_links(&t, top, top + 3);
        assert_eq!(want.len(), 2);
        assert_eq!(cache.get(&t, top, top + 3), want.as_slice());
        assert_eq!(cache.runs(), 2);
        // A different range: found again.
        cache.get(&t, top, top + 1);
        assert_eq!(cache.runs(), 3);
        // Cleared rows: found again, and nothing is left of the old ones.
        t.advance(b"\x1b[2J", &mut NoHost);
        assert_eq!(cache.get(&t, top, top + 1), &[]);
        assert_eq!(cache.runs(), 4);
    }
}
