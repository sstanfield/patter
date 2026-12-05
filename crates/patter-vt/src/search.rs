//! Searching the scrollback and screen (`PLAN.md` 11.3, the search bar).
//!
//! Searches logical lines (soft-wrapped rows joined), so a match can cross a
//! wrap. Smart case: without an upper-case letter in the needle the search
//! ignores case. Matches are reported in absolute lines
//! ([`Terminal::line`]) and cell columns, oldest first.
//!
//! [`Search`] keeps what it found per logical line, keyed by its rows' ids
//! and `seq`s: run again after output, it rescans only the lines that
//! changed, and its current match follows its row (absolute line numbers
//! shift once the scrollback is full). [`row_chars`] is the one place that
//! turns cells into text: search, links and selection copy all use it.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use crate::row::{CellText, Row, RowId};
use crate::term::Terminal;

/// A match: from `start` to `end` (exclusive), as (absolute line, column).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Match {
    /// First cell.
    pub start: (usize, usize),
    /// The cell after the last one, on `end.0`.
    pub end: (usize, usize),
}

impl Match {
    /// Columns `[c0, c1)` of absolute line `line` covered by the match.
    pub fn columns(&self, line: usize, cols: usize) -> Option<(usize, usize)> {
        if line < self.start.0 || line > self.end.0 {
            return None;
        }
        let c0 = if line == self.start.0 { self.start.1 } else { 0 };
        let c1 = if line == self.end.0 { self.end.1 } else { cols };
        (c0 < c1).then_some((c0, c1))
    }
}

/// Every match of `needle`, oldest first: the newest `limit` of them when
/// there are more (the ones on the screen matter most).
pub fn find_all(term: &Terminal, needle: &str, limit: usize) -> Vec<Match> {
    let mut s = Search::new(limit);
    s.set_text(needle);
    s.update(term);
    s.matches
}

/// What one logical line held: its rows (id, seq) and its last `limit`
/// matches as (row within the line, column) pairs (only the newest are
/// ever shown: a line of a million matches kept them all, tens of MB, the
/// review of 2026-12-04).
#[derive(Debug, Default)]
struct Line {
    rows: Vec<(RowId, u32)>,
    found: alloc::collections::VecDeque<((usize, usize), (usize, usize))>,
    seen: bool,
}

/// A search kept up to date as the terminal changes.
#[derive(Debug, Default)]
pub struct Search {
    text: String,
    needle: Vec<char>,
    /// The needle's border table ([`borders`]).
    border: Vec<usize>,
    fold: bool,
    limit: usize,
    /// The grid width the cache was made at (it decides where rows wrap).
    cols: usize,
    /// Per logical line, by its first row.
    lines: BTreeMap<RowId, Line>,
    matches: Vec<Match>,
    /// Each match's first row.
    starts: Vec<RowId>,
    /// The current match: its first row and column.
    current: Option<(RowId, usize)>,
}

impl Search {
    /// An empty search keeping at most `limit` matches (the newest).
    pub fn new(limit: usize) -> Search {
        Search { limit, ..Search::default() }
    }

    /// What is searched for.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Searches for `text` from now on (the matches come with the next
    /// [`update`](Search::update)); the current match is forgotten.
    pub fn set_text(&mut self, text: &str) {
        if text == self.text {
            return;
        }
        self.text = text.into();
        self.fold = !text.chars().any(char::is_uppercase);
        self.needle = text.chars().map(|c| if self.fold { lower(c) } else { c }).collect();
        self.border = borders(&self.needle);
        self.lines.clear();
        self.matches.clear();
        self.starts.clear();
        self.current = None;
    }

    /// The matches, oldest first.
    pub fn matches(&self) -> &[Match] {
        &self.matches
    }

    /// The matches that touch absolute lines `[top, top + rows)`.
    pub fn visible(&self, top: usize, rows: usize) -> &[Match] {
        let a = self.matches.partition_point(|m| m.end.0 < top);
        let b = a + self.matches[a..].partition_point(|m| m.start.0 < top + rows);
        &self.matches[a..b]
    }

    /// The index of the current match.
    pub fn current(&self) -> Option<usize> {
        let (row, col) = self.current?;
        self.starts.iter().zip(&self.matches).position(|(r, m)| *r == row && m.start.1 == col)
    }

    /// The current match.
    pub fn current_match(&self) -> Option<Match> {
        self.current().map(|i| self.matches[i])
    }

    /// Makes match `i` the current one (`None`: none).
    pub fn set_current(&mut self, i: Option<usize>) {
        self.current = i.and_then(|i| Some((*self.starts.get(i)?, self.matches[i].start.1)));
    }

    /// The next older match (`newer`: the next newer), wrapping round; from
    /// none, the newest.
    pub fn step(&mut self, newer: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        let next = match self.current() {
            None => n - 1,
            Some(i) if newer => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
        };
        self.set_current(Some(next));
    }

    /// Brings the matches up to date with `term`, rescanning only the
    /// logical lines whose rows changed. True if the matches changed.
    pub fn update(&mut self, term: &Terminal) -> bool {
        let cols = term.size().cols as usize;
        if cols != self.cols {
            self.lines.clear();
            self.cols = cols;
        }
        let old_len = self.matches.len();
        let old_first = self.matches.first().copied();
        let old_last = self.matches.last().copied();
        self.matches.clear();
        self.starts.clear();
        if self.needle.is_empty() || self.limit == 0 {
            self.lines.clear();
            return old_len != 0;
        }
        for l in self.lines.values_mut() {
            l.seen = false;
        }
        let n = self.needle.len();
        let mut rows: Vec<(RowId, u32)> = Vec::new();
        // Where the last `n` characters were (row within the line, column,
        // width), by their index modulo `n`: the line is matched as it is
        // read, character by character, rather than read whole into a
        // buffer first (a line wrapped over the whole scrollback took some
        // 30 bytes a cell: 80 MB at 10,000 rows of 300, the review of
        // 2026-12-04).
        let mut recent: Vec<(usize, usize, usize)> = alloc::vec![(0, 0, 0); n];
        // One logical line at a time, newest first; matches are gathered
        // newest first and reversed at the end.
        let mut end = term.line_count();
        while end > 0 && self.matches.len() < self.limit {
            let mut first = end - 1;
            while first > 0 && term.line(first - 1).is_some_and(|r| r.wrapped()) {
                first -= 1;
            }
            rows.clear();
            rows.extend((first..end).filter_map(|l| term.line(l)).map(|r| (r.id(), r.seq())));
            let Some(&(key, _)) = rows.first() else { break };
            let line = self.lines.entry(key).or_default();
            if line.rows != rows {
                line.found.clear();
                let (found, limit) = (&mut line.found, self.limit);
                let mut kmp = Kmp::default();
                let mut at = 0usize;
                for (i, l) in (first..end).enumerate() {
                    let Some(row) = term.line(l) else { continue };
                    row_chars(row, cols, 0..cols, |c, col, w| {
                        recent[at % n] = (i, col, w);
                        if kmp.step(if self.fold { lower(c) } else { c }, &self.needle, &self.border) {
                            let (r0, c0, _) = recent[(at + 1) % n];
                            let (r1, c1, w1) = recent[at % n];
                            if found.len() == limit {
                                found.pop_front();
                            }
                            found.push_back(((r0, c0), (r1, c1 + w1)));
                        }
                        at += 1;
                    });
                }
                line.rows.clone_from(&rows);
            }
            line.seen = true;
            let room = self.limit - self.matches.len();
            for &((r0, c0), (r1, c1)) in line.found.iter().rev().take(room) {
                self.matches.push(Match { start: (first + r0, c0), end: (first + r1, c1) });
                self.starts.push(rows[r0].0);
            }
            end = first;
        }
        self.lines.retain(|_, l| l.seen);
        self.matches.reverse();
        self.starts.reverse();
        self.matches.len() != old_len
            || self.matches.first().copied() != old_first
            || self.matches.last().copied() != old_last
    }
}

/// For each prefix `needle[..=i]`, the length of its longest proper
/// prefix that is also its suffix (Knuth, Morris and Pratt's table).
fn borders(needle: &[char]) -> Vec<usize> {
    let mut b = alloc::vec![0; needle.len()];
    let mut k = 0;
    for i in 1..needle.len() {
        while k > 0 && needle[i] != needle[k] {
            k = b[k - 1];
        }
        if needle[i] == needle[k] {
            k += 1;
        }
        b[i] = k;
    }
    b
}

/// Knuth–Morris–Pratt over characters given one at a time: matches do
/// not overlap (after one, matching starts over). Linear in the
/// characters (naive matching was quadratic for a long needle with a
/// long repeated prefix over a long wrapped line).
#[derive(Default)]
struct Kmp {
    /// How much of the needle the characters so far end with.
    k: usize,
    /// Comparisons made (tests: linear).
    steps: usize,
}

impl Kmp {
    /// Takes `c`; true if a match of `needle` (not empty) ends with it.
    fn step(&mut self, c: char, needle: &[char], border: &[usize]) -> bool {
        loop {
            self.steps += 1;
            if c == needle[self.k] {
                self.k += 1;
                break;
            }
            if self.k == 0 {
                break;
            }
            self.k = border[self.k - 1];
        }
        if self.k == needle.len() {
            self.k = 0;
            return true;
        }
        false
    }
}

/// Calls `f` with the start of each occurrence of `needle` in `hay`, from
/// the left, none overlapping the one before (after a match the search
/// goes on at its end). Linear in `hay` (naive matching was quadratic for
/// a long needle with a long repeated prefix over a long wrapped line);
/// returns the number of character comparisons it made. `border` is
/// `borders` of `needle`. (The search itself runs [`Kmp`] as it reads.)
#[cfg(test)]
fn occurrences(hay: &[char], needle: &[char], border: &[usize], mut f: impl FnMut(usize)) -> usize {
    let mut kmp = Kmp::default();
    if needle.is_empty() {
        return 0;
    }
    for (i, &c) in hay.iter().enumerate() {
        if kmp.step(c, needle, border) {
            f(i + 1 - needle.len());
        }
    }
    kmp.steps
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Each character of `row`'s cells `[range)`, with its column and width:
/// empty cells as spaces, every code point of a cluster against its cell,
/// the right halves of wide characters skipped, and so is the padding a wide
/// character leaves at the end of a row that wrapped (`cols`: the grid
/// width). Search, links and selection copy read cells through this.
pub fn row_chars(row: Row<'_>, cols: usize, range: Range<usize>, mut f: impl FnMut(char, usize, usize)) {
    for col in range.start..range.end.min(cols) {
        let cell = row.cell(col);
        let pad = row.wrapped() && col + 1 == cols && cell.attrs.has(crate::Attrs::WRAP_PAD);
        if cell.is_spacer() || pad {
            continue;
        }
        let w = if cell.is_wide() { 2 } else { 1 };
        match row.text_of(cell.ch) {
            CellText::Empty => f(' ', col, w),
            CellText::Char(c) => f(c, col, w),
            CellText::Cluster(s) => s.chars().for_each(|c| f(c, col, w)),
        }
    }
}

/// The row's characters with their cells (`line`, column, width), case
/// folded if `fold`.
pub(crate) fn push_row(
    row: Row<'_>,
    line: usize,
    cols: usize,
    fold: bool,
    chars: &mut Vec<char>,
    cells: &mut Vec<(usize, usize, usize)>,
) {
    row_chars(row, cols, 0..cols, |c, col, w| {
        chars.push(if fold { lower(c) } else { c });
        cells.push((line, col, w));
    });
}

#[cfg(test)]
mod tests {
    use super::{borders, occurrences};
    use alloc::vec::Vec;

    /// What naive matching finds: leftmost, then on from the match's end.
    fn naive(hay: &[char], needle: &[char]) -> Vec<usize> {
        let (mut out, mut i) = (Vec::new(), 0);
        while i + needle.len() <= hay.len() {
            if hay[i..i + needle.len()] == *needle {
                out.push(i);
                i += needle.len();
            } else {
                i += 1;
            }
        }
        out
    }

    fn find(hay: &[char], needle: &[char]) -> (Vec<usize>, usize) {
        let mut out = Vec::new();
        let steps = occurrences(hay, needle, &borders(needle), |i| out.push(i));
        (out, steps)
    }

    /// The same matches as naive matching (non-overlapping, from the left),
    /// on every haystack and needle over a two-letter alphabet up to a size,
    /// where repeated prefixes and overlaps are everywhere.
    #[test]
    fn the_matches_are_the_naive_ones() {
        let word =
            |bits: u32, len: u32| (0..len).map(|i| if bits >> i & 1 == 1 { 'b' } else { 'a' }).collect::<Vec<_>>();
        for nl in 1..=5 {
            for nb in 0..1 << nl {
                let needle = word(nb, nl);
                for hl in 0..=11 {
                    for hb in 0..1 << hl {
                        let hay = word(hb, hl);
                        assert_eq!(find(&hay, &needle).0, naive(&hay, &needle), "{hay:?} {needle:?}");
                    }
                }
            }
        }
    }

    /// The Later list's case: a needle of 2,000 `a` and a `b`, over a line
    /// of 200,000 `a` (a long wrapped line). Naive matching compared
    /// 2,000 characters at each of 200,000 places; now at most two
    /// comparisons per character of the line.
    #[test]
    fn a_long_needle_with_a_long_repeated_prefix_is_linear() {
        let mut needle = alloc::vec!['a'; 2000];
        needle.push('b');
        let mut hay = alloc::vec!['a'; 200_000];
        let (found, steps) = find(&hay, &needle);
        assert!(found.is_empty());
        assert!(steps <= 2 * hay.len(), "{steps} comparisons");
        hay.extend_from_slice(&needle);
        assert_eq!(find(&hay, &needle).0, [200_000]);
    }
}
