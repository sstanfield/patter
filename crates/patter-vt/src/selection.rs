//! Text selection (`PLAN.md` 10.4): what is selected, what is copied.
//!
//! A selection is two anchors, each a row (by [`RowId`], so it follows the
//! row through scrolling and into scrollback) and a column. For
//! [`SelectionKind::Cells`] and [`SelectionKind::Block`] the column is a
//! boundary between cells (0 to `cols`); for `Words` and `Lines` it is the
//! cell clicked, and the selection grows to whole words or logical lines.
//! Where a selection lies is worked out on demand ([`Selection::resolve`]),
//! from the rows that exist now.
//!
//! A selection goes away when one of its rows disappears (scrolled out of
//! scrollback, the screen was cleared or switched) or a visible row inside
//! it changes ([`Selection::still_valid`], st's behaviour).

use alloc::string::String;
use alloc::vec::Vec;

use crate::row::{CellText, Row, RowId};
use crate::term::Terminal;

/// How a selection grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectionKind {
    /// Cell by cell (click and drag).
    Cells,
    /// Whole words (double click, then drag).
    Words,
    /// Whole logical lines, following soft wraps (triple click).
    Lines,
    /// A rectangle (Alt/Option + drag).
    Block,
}

/// One end of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Anchor {
    /// The row.
    pub row: RowId,
    /// A cell boundary (`Cells`, `Block`) or the cell (`Words`, `Lines`).
    pub col: usize,
}

/// Where a selection lies now, in absolute lines ([`Terminal::line`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// First line and the first column selected on it.
    pub start: (usize, usize),
    /// Last line and the column after the last one selected on it.
    pub end: (usize, usize),
    /// A rectangle: every line from `start.0` to `end.0` has columns
    /// `start.1..end.1`.
    pub block: bool,
}

impl Resolved {
    /// The selected columns `[c0, c1)` of absolute line `line` (`cols`: the
    /// grid width), or `None` if the line is not selected.
    pub fn columns(&self, line: usize, cols: usize) -> Option<(usize, usize)> {
        if line < self.start.0 || line > self.end.0 {
            return None;
        }
        let (c0, c1) = if self.block {
            (self.start.1, self.end.1)
        } else {
            (if line == self.start.0 { self.start.1 } else { 0 }, if line == self.end.0 { self.end.1 } else { cols })
        };
        (c0 < c1.min(cols)).then_some((c0, c1.min(cols)))
    }
}

/// A selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    kind: SelectionKind,
    start: Anchor,
    end: Anchor,
    /// The visible rows inside the selection and their `seq` when last
    /// checked; empty until the first check after a change.
    seen: Vec<(RowId, u32)>,
}

/// Characters that end a word for double-click selection by default: blanks,
/// quotes, brackets, `|`, `,`, `;` and the box-drawing bar. `:` and `/` are
/// not, so paths and URLs select whole.
pub const DEFAULT_WORD_SEPARATORS: &str = " \t`'\"()[]{}<>|,;│";

impl Selection {
    /// A selection of `kind` starting and ending at `at` (empty for cells and
    /// blocks until extended; a word or line at once).
    pub fn new(kind: SelectionKind, at: Anchor) -> Selection {
        Selection { kind, start: at, end: at, seen: Vec::new() }
    }

    /// How it grows.
    pub fn kind(&self) -> SelectionKind {
        self.kind
    }

    /// Moves the end (dragging, Shift+click); false if it was there already.
    pub fn extend(&mut self, to: Anchor) -> bool {
        if to == self.end {
            return false;
        }
        self.end = to;
        self.seen.clear();
        true
    }

    /// Where the selection lies now, or `None` if an anchor's row is gone
    /// or nothing is selected (a click without a drag).
    pub fn resolve(&self, term: &Terminal, separators: &str) -> Option<Resolved> {
        // A click without a drag selects nothing, even inside a wide
        // character (snapping would otherwise widen it to the character).
        if self.start == self.end && matches!(self.kind, SelectionKind::Cells | SelectionKind::Block) {
            return None;
        }
        let a = (term.find_row(self.start.row)?, self.start.col);
        let b = (term.find_row(self.end.row)?, self.end.col);
        let cols = term.size().cols as usize;
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let r = match self.kind {
            SelectionKind::Cells => {
                let start = (lo.0, snap_start(term, lo.0, lo.1));
                let end = (hi.0, snap_end(term, hi.0, hi.1));
                Resolved { start, end, block: false }
            }
            SelectionKind::Block => {
                let (c0, c1) = (a.1.min(b.1), a.1.max(b.1));
                Resolved { start: (lo.0, c0), end: (hi.0, c1), block: true }
            }
            SelectionKind::Words => {
                let start = word_start(term, lo.0, lo.1.min(cols.saturating_sub(1)), separators);
                let end = word_end(term, hi.0, hi.1.min(cols.saturating_sub(1)), separators);
                Resolved { start, end, block: false }
            }
            SelectionKind::Lines => {
                let mut first = lo.0;
                while first > 0 && term.line(first - 1).is_some_and(Row::wrapped) {
                    first -= 1;
                }
                let mut last = hi.0;
                while term.line(last).is_some_and(Row::wrapped) && last + 1 < term.line_count() {
                    last += 1;
                }
                Resolved { start: (first, 0), end: (last, cols), block: false }
            }
        };
        let empty = if r.block { r.start.1 >= r.end.1 } else { r.start >= r.end };
        (!empty).then_some(r)
    }

    /// False once a row of the selection has gone or a visible row inside it
    /// changed since the last call (the first call after creating or
    /// extending the selection only records the rows).
    pub fn still_valid(&mut self, term: &Terminal, separators: &str) -> bool {
        if term.find_row(self.start.row).is_none() || term.find_row(self.end.row).is_none() {
            return false;
        }
        let Some(r) = self.resolve(term, separators) else { return true };
        let first_visible = term.line_count() - term.screen().lines();
        let now: Vec<(RowId, u32)> = (r.start.0.max(first_visible)..=r.end.0)
            .filter_map(|l| term.line(l))
            .map(|row| (row.id(), row.seq()))
            .collect();
        if self.seen.is_empty() {
            self.seen = now;
            return true;
        }
        // Rows that scrolled from the screen into scrollback keep id and seq.
        // A visible row in the range must be one recorded, unchanged (a new
        // one means a line was inserted inside the selection), and every
        // recorded row must still exist (deleted lines).
        let unchanged = now.iter().all(|(id, seq)| self.seen.iter().any(|(sid, sseq)| sid == id && sseq == seq));
        unchanged && self.seen.iter().all(|(id, _)| term.find_row(*id).is_some())
    }

    /// The selected text (`PLAN.md` 10.4): soft-wrapped rows joined without
    /// a newline, `\n` at hard line ends, trailing blanks trimmed there, wide
    /// characters and clusters whole, empty cells as spaces. A block gives
    /// each row's slice, trimmed, with `\n` between.
    pub fn text(&self, term: &Terminal, separators: &str) -> String {
        let Some(r) = self.resolve(term, separators) else { return String::new() };
        let cols = term.size().cols as usize;
        let mut out = String::new();
        for line in r.start.0..=r.end.0 {
            let Some(row) = term.line(line) else { continue };
            let joined = !r.block && line != r.end.0 && row.wrapped();
            let Some((c0, c1)) = r.columns(line, cols) else {
                // Nothing selected on this row (the start is at its end).
                if line != r.end.0 && !joined {
                    out.push('\n');
                }
                continue;
            };
            // A wide character that did not fit in the last column wrapped
            // and left that cell empty: not a space in the text.
            let c1 = if joined && c1 == cols && skipped_last_cell(term, line) { c1 - 1 } else { c1 };
            push_cells(row, c0, c1, &mut out);
            let joined = joined && r.columns(line, cols).is_some_and(|(_, e)| e == cols);
            if !joined {
                out.truncate(out.trim_end_matches(' ').len());
                if line != r.end.0 {
                    out.push('\n');
                }
            }
        }
        out
    }
}

/// True if `line` wrapped because a wide character did not fit in its last
/// column: that cell is marked `WRAP_PAD`.
fn skipped_last_cell(term: &Terminal, line: usize) -> bool {
    let Some(row) = term.line(line) else { return false };
    let cols = term.size().cols as usize;
    // (Not in one column: there the mark, moved by DCH, is on the only
    // cell, and `cols - 1 - 1` underflowed in the word search.)
    row.wrapped() && cols > 1 && row.cell(cols - 1).attrs.has(crate::Attrs::WRAP_PAD)
}

/// The text of cells `[c0, c1)`: spacers skipped, empty cells as spaces.
fn push_cells(row: &Row, c0: usize, c1: usize, out: &mut String) {
    for col in c0..c1 {
        let cell = row.cell(col);
        if cell.is_spacer() {
            continue;
        }
        match row.text_of(cell.ch) {
            CellText::Empty => out.push(' '),
            CellText::Char(c) => out.push(c),
            CellText::Cluster(s) => out.push_str(s),
        }
    }
}

/// A start boundary inside a wide character moves before it.
fn snap_start(term: &Terminal, line: usize, col: usize) -> usize {
    match term.line(line) {
        Some(row) if col > 0 && row.cell(col).is_spacer() => col - 1,
        _ => col,
    }
}

/// An end boundary inside a wide character moves after it.
fn snap_end(term: &Terminal, line: usize, col: usize) -> usize {
    match term.line(line) {
        Some(row) if col > 0 && row.cell(col - 1).is_wide() => col + 1,
        _ => col,
    }
}

/// What a cell counts as for word selection.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Blank,
    Separator(char),
    Word,
}

fn class(term: &Terminal, line: usize, col: usize, separators: &str) -> Class {
    let Some(row) = term.line(line) else { return Class::Blank };
    let mut c = col;
    if c > 0 && row.cell(c).is_spacer() {
        c -= 1;
    }
    match row.text_of(row.cell(c).ch) {
        CellText::Empty => Class::Blank,
        CellText::Char(ch) if ch == ' ' || ch == '\t' => Class::Blank,
        CellText::Char(ch) if separators.contains(ch) => Class::Separator(ch),
        _ => Class::Word,
    }
}

/// The first cell of the word (or run of blanks, or of one separator) at
/// `(line, col)`, continuing back over soft wraps.
fn word_start(term: &Terminal, line: usize, col: usize, separators: &str) -> (usize, usize) {
    let cols = term.size().cols as usize;
    let want = class(term, line, col, separators);
    let (mut l, mut c) = (line, col);
    loop {
        if c > 0 {
            if class(term, l, c - 1, separators) != want {
                break;
            }
            c -= 1;
        } else if l > 0 && term.line(l - 1).is_some_and(Row::wrapped) && {
            let last = cols - 1 - skipped_last_cell(term, l - 1) as usize;
            class(term, l - 1, last, separators) == want
        } {
            l -= 1;
            c = cols - 1 - skipped_last_cell(term, l) as usize;
        } else {
            break;
        }
    }
    (l, snap_start(term, l, c))
}

/// The boundary after the word at `(line, col)` (see [`word_start`]).
fn word_end(term: &Terminal, line: usize, col: usize, separators: &str) -> (usize, usize) {
    let cols = term.size().cols as usize;
    let want = class(term, line, col, separators);
    let (mut l, mut c) = (line, col);
    loop {
        let end = cols - skipped_last_cell(term, l) as usize;
        if c + 1 < end {
            if class(term, l, c + 1, separators) != want {
                break;
            }
            c += 1;
        } else if term.line(l).is_some_and(Row::wrapped)
            && l + 1 < term.line_count()
            && class(term, l + 1, 0, separators) == want
        {
            l += 1;
            c = 0;
        } else {
            break;
        }
    }
    (l, snap_end(term, l, c + 1))
}
