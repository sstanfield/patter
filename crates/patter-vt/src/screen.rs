//! Screens: the visible rows after the scrollback in one deque, their cells
//! in the screen's chunks (`store.rs`, D-127).

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::cell::Cell;
use crate::row::{Line, Row, RowId, RowMut};
use crate::store::Cells;

pub(crate) fn next_id(ids: &mut u64) -> RowId {
    *ids += 1;
    RowId(*ids)
}

/// One screen: visible rows and, for the primary screen, scrollback.
#[derive(Clone, Debug)]
pub struct Screen {
    /// The scrollback, oldest first, then the visible rows, top first.
    lines: VecDeque<Line>,
    /// Visible rows: the last `rows` of `lines`.
    rows: usize,
    cols: usize,
    /// The most scrollback rows kept.
    limit: usize,
    pub(crate) cells: Cells,
    /// The chunks' generation when the visible rows were last checked for
    /// old chunks (`unpin`).
    scanned: u32,
}

/// Rows that scrolled off the top of the primary screen, oldest first.
#[derive(Clone, Copy, Debug)]
pub struct Scrollback<'a> {
    screen: &'a Screen,
}

impl<'a> Scrollback<'a> {
    /// Number of rows.
    pub fn len(self) -> usize {
        self.screen.sb_len()
    }

    /// True if there are no rows.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// The most rows kept.
    pub fn limit(self) -> usize {
        self.screen.limit
    }

    /// Row `i`, 0 being the oldest.
    pub fn row(self, i: usize) -> Option<Row<'a>> {
        (i < self.len()).then(|| self.screen.line(i))
    }

    /// The rows, oldest first.
    pub fn iter(self) -> impl DoubleEndedIterator<Item = Row<'a>> + ExactSizeIterator {
        let s = self.screen;
        s.lines.range(..s.sb_len()).map(move |l| Row::new(&s.cells, l))
    }
}

impl Screen {
    pub(crate) fn new(cols: usize, lines: usize, scrollback: usize, ids: &mut u64) -> Screen {
        Screen {
            lines: (0..lines).map(|_| Line::new(next_id(ids))).collect(),
            rows: lines,
            cols,
            limit: scrollback,
            cells: Cells::new(cols * lines),
            scanned: 0,
        }
    }

    /// Number of visible rows.
    #[inline]
    pub fn lines(&self) -> usize {
        self.rows
    }

    /// Number of columns.
    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Rows in the scrollback.
    #[inline]
    pub(crate) fn sb_len(&self) -> usize {
        self.lines.len() - self.rows
    }

    /// The most scrollback rows kept.
    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    /// Row `abs` counting the scrollback's first as 0 (it must exist).
    #[inline]
    pub(crate) fn line(&self, abs: usize) -> Row<'_> {
        Row::new(&self.cells, &self.lines[abs])
    }

    /// Visible row `i` (0 = top).
    #[inline]
    pub fn row(&self, i: usize) -> Row<'_> {
        self.line(self.sb_len() + i)
    }

    /// The visible rows, top to bottom.
    pub fn rows(&self) -> impl DoubleEndedIterator<Item = Row<'_>> + ExactSizeIterator {
        self.lines.range(self.sb_len()..).map(|l| Row::new(&self.cells, l))
    }

    /// The scrollback (always empty on the alternate screen).
    pub fn scrollback(&self) -> Scrollback<'_> {
        Scrollback { screen: self }
    }

    /// Visible row `i`, to change.
    #[inline]
    pub(crate) fn row_mut(&mut self, i: usize) -> RowMut<'_> {
        let k = self.lines.len() - self.rows + i;
        RowMut { line: &mut self.lines[k], cells: &mut self.cells, cols: self.cols }
    }

    /// Swaps visible rows `a` and `b`.
    #[inline]
    pub(crate) fn swap(&mut self, a: usize, b: usize) {
        let sb = self.sb_len();
        self.lines.swap(sb + a, sb + b);
    }

    /// A row for the bottom: the oldest of a full scrollback, emptied (its
    /// side table kept: no allocation in steady state), or a new one.
    fn fresh(&mut self, id: RowId) -> Line {
        if self.sb_len() >= self.limit
            && let Some(mut l) = self.lines.pop_front()
        {
            self.cells.release(&mut l);
            l.renew(id);
            return l;
        }
        Line::new(id)
    }

    /// Scrolls the whole screen up by one: the top row goes to scrollback (if
    /// any), a blank row appears at the bottom. Returns true if a row entered
    /// scrollback. Nothing is copied: the top row stays where it is.
    #[inline]
    pub(crate) fn scroll_up_full(&mut self, blank: Cell, ids: &mut u64) -> bool {
        let id = next_id(ids);
        if self.limit == 0 {
            // The top row comes round as the bottom one, its cells reused.
            let top = self.lines.pop_front().unwrap();
            self.lines.push_back(top);
            self.row_mut(self.rows - 1).reset(blank, id);
            self.check_pins();
            return false;
        }
        let fresh = self.fresh(id);
        self.lines.push_back(fresh);
        if blank != Cell::DEFAULT {
            self.row_mut(self.rows - 1).cells_mut().fill(blank);
        }
        self.check_pins();
        true
    }

    /// Scrolls rows `0..=bottom` up by one, the rows below staying where
    /// they are: the top row goes to scrollback, a blank row appears at
    /// `bottom`. Only with a scrollback (`limit > 0`).
    pub(crate) fn scroll_up_from_top(&mut self, bottom: usize, blank: Cell, ids: &mut u64) {
        let id = next_id(ids);
        let fresh = self.fresh(id);
        // After the top row, now the scrollback's last: it is row `bottom`.
        let at = self.sb_len() + bottom + 1;
        self.lines.insert(at, fresh);
        if blank != Cell::DEFAULT {
            self.row_mut(bottom).cells_mut().fill(blank);
        }
        self.check_pins();
    }

    /// After a chunk started: visible rows whose cells are in older chunks
    /// than the newest two move to the head (an empty one gives its cells
    /// back), so that a row kept on screen (a status line) does not hold a
    /// chunk the scrollback has left. A screenful fits in a chunk, so rows
    /// output is going through are never moved.
    #[inline]
    fn check_pins(&mut self) {
        if self.cells.generation() != self.scanned {
            self.unpin();
        }
    }

    #[cold]
    fn unpin(&mut self) {
        self.scanned = self.cells.generation();
        let sb = self.sb_len();
        for l in self.lines.range_mut(sb..) {
            if l.cap > 0 && !self.cells.is_recent(l) {
                self.cells.relocate(l);
            }
        }
        // And every row (the scrollback's too) of a chunk that is mostly
        // dead cells: one row kept a whole chunk alive (the store's docs).
        let keep = self.lines.iter().take(sb).find(|l| l.cap > 0).map(|l| l.chunk);
        let sparse = self.cells.sparse(keep);
        if !sparse.is_empty() {
            for l in self.lines.iter_mut() {
                if l.cap > 0 && sparse.get(l.chunk as usize) == Some(&true) {
                    self.cells.relocate(l);
                }
            }
        }
    }

    /// What [`check_pins`](Self::check_pins) does, for the end of a batch
    /// of output: a screen that does not scroll never got there, and its
    /// rows each kept an old chunk (the review of 2026-12-04).
    #[inline]
    pub(crate) fn settle(&mut self) {
        self.check_pins();
    }

    /// Forgets the scrollback.
    pub(crate) fn clear_scrollback(&mut self) {
        let sb = self.sb_len();
        for mut l in self.lines.drain(..sb) {
            self.cells.release(&mut l);
        }
    }

    /// Removes the top row (st-style resize, keeping the cursor on screen):
    /// it goes to the scrollback, or is dropped without one. The screen has
    /// one row fewer until [`resize_plain`](Self::resize_plain).
    pub(crate) fn remove_top(&mut self) {
        self.rows -= 1;
        self.trim_scrollback();
    }

    /// Drops the oldest scrollback rows past the limit.
    fn trim_scrollback(&mut self) {
        while self.sb_len() > self.limit {
            let mut l = self.lines.pop_front().unwrap();
            self.cells.release(&mut l);
        }
    }

    /// st-style resize: columns truncated; rows removed from or added at
    /// the bottom. The caller first moves rows off the top if the cursor
    /// would fall off.
    pub(crate) fn resize_plain(&mut self, cols: usize, lines: usize, ids: &mut u64) {
        while self.rows > lines {
            let mut l = self.lines.pop_back().unwrap();
            self.cells.release(&mut l);
            self.rows -= 1;
        }
        let sb = self.sb_len();
        for l in self.lines.range_mut(sb..) {
            RowMut { line: l, cells: &mut self.cells, cols }.cut(cols);
        }
        while self.rows < lines {
            self.lines.push_back(Line::new(next_id(ids)));
            self.rows += 1;
        }
        self.cols = cols;
        self.cells.set_screen(cols * lines);
    }

    /// Takes every row out (scrollback then visible rows), and how many were
    /// scrollback: the screen has none until [`set_lines`](Self::set_lines).
    pub(crate) fn take_lines(&mut self) -> (Vec<Line>, usize) {
        let sb = self.sb_len();
        self.rows = 0;
        (self.lines.drain(..).collect(), sb)
    }

    /// Puts rows back: `scrollback` (oldest first; the newest `limit` are
    /// kept), then the visible rows, at a new size.
    pub(crate) fn set_lines(&mut self, scrollback: Vec<Line>, grid: Vec<Line>, cols: usize) {
        self.rows = grid.len();
        self.lines = scrollback.into();
        self.lines.extend(grid);
        self.trim_scrollback();
        self.cols = cols;
        self.cells.set_screen(cols * self.rows);
    }

    /// Checks the cells' bookkeeping (for tests).
    pub(crate) fn check(&self) -> Result<(), alloc::string::String> {
        self.cells.check(self.lines.iter())
    }
}
