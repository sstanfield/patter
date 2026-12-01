//! Links under a cell (`PLAN.md` 11.4): an OSC 8 hyperlink, else a URL in
//! the text found without regular expressions. Both are looked for over the
//! logical line (soft-wrapped rows joined), so a link can cross a wrap.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::row::{CellText, Hyperlink};
use crate::search::Match;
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

/// One logical line: each character with the cell it came from (absolute
/// line, column, width) and the cell's hyperlink.
struct Logical {
    chars: Vec<char>,
    cells: Vec<(usize, usize, usize)>,
    links: Vec<Option<Arc<Hyperlink>>>,
}

fn logical_line(term: &Terminal, line: usize) -> Option<Logical> {
    let mut first = line;
    while first > 0 && term.line(first - 1).is_some_and(|r| r.wrapped()) {
        first -= 1;
    }
    let cols = term.size().cols as usize;
    let mut l = Logical { chars: Vec::new(), cells: Vec::new(), links: Vec::new() };
    let mut at = first;
    while let Some(row) = term.line(at) {
        for col in 0..cols {
            let cell = row.cell(col);
            if cell.is_spacer() {
                continue;
            }
            let w = if cell.is_wide() { 2 } else { 1 };
            let link = row.extra(&cell).and_then(|e| e.link.clone());
            let mut push = |c: char| {
                l.chars.push(c);
                l.cells.push((at, col, w));
                l.links.push(link.clone());
            };
            match row.text_of(cell.ch) {
                CellText::Empty => push(' '),
                CellText::Char(c) => push(c),
                CellText::Cluster(s) => s.chars().take(1).for_each(&mut push),
            }
        }
        at += 1;
        if !row.wrapped() {
            break;
        }
    }
    (!l.chars.is_empty()).then_some(l)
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
        let same = |k: usize| l.links[k].as_ref().is_some_and(|o| Arc::ptr_eq(o, link));
        let a = (0..=i).rev().take_while(|&k| same(k)).last().unwrap_or(i);
        let b = (i..l.links.len()).take_while(|&k| same(k)).last().unwrap_or(i) + 1;
        return Some(Link { uri: link.uri.clone(), range: range(a, b) });
    }
    let (a, b) = url_around(&l.chars, i)?;
    Some(Link { uri: l.chars[a..b].iter().collect(), range: range(a, b) })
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
    loop {
        let &last = chars[start..b].last()?;
        let unbalanced = |open: char, close: char| {
            last == close
                && chars[start..b].iter().filter(|&&c| c == close).count()
                    > chars[start..b].iter().filter(|&&c| c == open).count()
        };
        if matches!(last, '.' | ',' | ':' | ';' | '!' | '?' | '\'') || unbalanced('(', ')') || unbalanced('[', ']') {
            b -= 1;
        } else {
            break;
        }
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
