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

/// What one logical line held: its rows (id, seq) and its matches as (row
/// within the line, column) pairs.
#[derive(Debug, Default)]
struct Line {
    rows: Vec<(RowId, u32)>,
    found: Vec<((usize, usize), (usize, usize))>,
    seen: bool,
}

/// A search kept up to date as the terminal changes.
#[derive(Debug, Default)]
pub struct Search {
    text: String,
    needle: Vec<char>,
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
        let mut chars: Vec<char> = Vec::new();
        let mut cells: Vec<(usize, usize, usize)> = Vec::new();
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
                chars.clear();
                cells.clear();
                for (i, l) in (first..end).enumerate() {
                    if let Some(row) = term.line(l) {
                        push_row(row, i, cols, self.fold, &mut chars, &mut cells);
                    }
                }
                line.found.clear();
                let mut i = 0;
                while i + n <= chars.len() {
                    if chars[i..i + n] == self.needle[..] {
                        let (r0, c0, _) = cells[i];
                        let (r1, c1, w1) = cells[i + n - 1];
                        line.found.push(((r0, c0), (r1, c1 + w1)));
                        i += n;
                    } else {
                        i += 1;
                    }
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
