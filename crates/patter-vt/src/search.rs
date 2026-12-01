//! Searching the scrollback and screen (`PLAN.md` 11.3, the search bar).
//!
//! Searches logical lines (soft-wrapped rows joined), so a match can cross a
//! wrap. Smart case: without an upper-case letter in the needle the search
//! ignores case. Matches are reported in absolute lines
//! ([`Terminal::line`]) and cell columns, oldest first.

use alloc::vec::Vec;

use crate::row::{CellText, Row};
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
    let mut out = Vec::new();
    if needle.is_empty() || limit == 0 {
        return out;
    }
    let fold = !needle.chars().any(char::is_uppercase);
    let needle: Vec<char> = needle.chars().map(|c| if fold { lower(c) } else { c }).collect();
    let cols = term.size().cols as usize;
    // One logical line at a time, newest first: its characters and the cell
    // each came from; `out` is built newest first and reversed at the end.
    let mut chars: Vec<char> = Vec::new();
    let mut cells: Vec<(usize, usize, usize)> = Vec::new(); // (line, col, width)
    let mut found: Vec<Match> = Vec::new();
    let mut end = term.line_count();
    while end > 0 && out.len() < limit {
        let mut first = end - 1;
        while first > 0 && term.line(first - 1).is_some_and(|r| r.wrapped()) {
            first -= 1;
        }
        chars.clear();
        cells.clear();
        for line in first..end {
            if let Some(row) = term.line(line) {
                push_row(row, line, cols, fold, &mut chars, &mut cells);
            }
        }
        end = first;
        let n = needle.len();
        found.clear();
        let mut i = 0;
        while i + n <= chars.len() {
            if chars[i..i + n] == needle[..] {
                let (l0, c0, _) = cells[i];
                let (l1, c1, w1) = cells[i + n - 1];
                found.push(Match { start: (l0, c0), end: (l1, c1 + w1) });
                i += n;
            } else {
                i += 1;
            }
        }
        let room = limit - out.len();
        out.extend(found.iter().rev().take(room));
    }
    out.reverse();
    out
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The row's characters (empty cells as spaces, spacers skipped), each with
/// its cell and the cell's width.
pub(crate) fn push_row(
    row: &Row,
    line: usize,
    cols: usize,
    fold: bool,
    chars: &mut Vec<char>,
    cells: &mut Vec<(usize, usize, usize)>,
) {
    for col in 0..cols {
        let cell = row.cell(col);
        // Spacers, and the padding a wide character left at a row's end.
        let pad = row.wrapped() && col + 1 == cols && cell.attrs.has(crate::Attrs::WRAP_PAD);
        if cell.is_spacer() || pad {
            continue;
        }
        let w = if cell.is_wide() { 2 } else { 1 };
        let mut push = |c: char| {
            chars.push(if fold { lower(c) } else { c });
            cells.push((line, col, w));
        };
        match row.text_of(cell.ch) {
            CellText::Empty => push(' '),
            CellText::Char(c) => push(c),
            CellText::Cluster(s) => s.chars().for_each(push),
        }
    }
}
