//! Screens: the visible rows in a ring buffer, plus scrollback.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::cell::Cell;
use crate::row::{Row, RowId};

/// Rows that scrolled off the top of the primary screen, oldest first.
#[derive(Clone, Debug)]
pub struct Scrollback {
    rows: VecDeque<Row>,
    limit: usize,
}

impl Scrollback {
    pub(crate) fn new(limit: usize) -> Scrollback {
        Scrollback { rows: VecDeque::new(), limit }
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// True if there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The most rows kept.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Row `i`, 0 being the oldest.
    pub fn row(&self, i: usize) -> Option<&Row> {
        self.rows.get(i)
    }

    /// The rows, oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Row> + ExactSizeIterator {
        self.rows.iter()
    }

    pub(crate) fn clear(&mut self) {
        self.rows.clear();
    }

    /// Takes every row out, oldest first.
    pub(crate) fn take_rows(&mut self) -> Vec<Row> {
        self.rows.drain(..).collect()
    }

    /// Replaces the rows (oldest first), keeping the newest `limit`.
    pub(crate) fn set_rows(&mut self, mut rows: Vec<Row>) {
        let excess = rows.len().saturating_sub(self.limit);
        rows.drain(..excess);
        self.rows = rows.into();
    }

    /// Adds `row` at the bottom. Returns the row evicted from the top, if
    /// the limit was reached, for reuse.
    pub(crate) fn push(&mut self, row: Row) -> Option<Row> {
        if self.limit == 0 {
            return Some(row);
        }
        let evicted = if self.rows.len() >= self.limit { self.rows.pop_front() } else { None };
        self.rows.push_back(row);
        evicted
    }
}

/// The visible rows of one screen (primary or alternate) in a ring buffer, so
/// that scrolling the whole screen is an index rotation.
#[derive(Clone, Debug)]
pub struct Grid {
    rows: Vec<Row>,
    top: usize,
    cols: usize,
}

impl Grid {
    pub(crate) fn new(cols: usize, lines: usize, ids: &mut u64) -> Grid {
        let rows = (0..lines).map(|_| Row::new(cols, Cell::DEFAULT, next_id(ids))).collect();
        Grid { rows, top: 0, cols }
    }

    /// Number of rows.
    #[inline]
    pub fn lines(&self) -> usize {
        self.rows.len()
    }

    /// Number of columns.
    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    #[inline]
    fn index(&self, i: usize) -> usize {
        let j = self.top + i;
        if j >= self.rows.len() { j - self.rows.len() } else { j }
    }

    /// Visible row `i` (0 = top).
    #[inline]
    pub fn row(&self, i: usize) -> &Row {
        &self.rows[self.index(i)]
    }

    #[inline]
    pub(crate) fn row_mut(&mut self, i: usize) -> &mut Row {
        let j = self.index(i);
        &mut self.rows[j]
    }

    /// The rows top to bottom.
    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        (0..self.rows.len()).map(move |i| self.row(i))
    }

    pub(crate) fn swap(&mut self, a: usize, b: usize) {
        let (a, b) = (self.index(a), self.index(b));
        self.rows.swap(a, b);
    }

    /// Replaces the top row with `new` and rotates it to the bottom; returns the old top row.
    pub(crate) fn rotate_up(&mut self, new: Row) -> Row {
        let j = self.top;
        let old = core::mem::replace(&mut self.rows[j], new);
        self.top = if self.top + 1 == self.rows.len() { 0 } else { self.top + 1 };
        old
    }

    /// Rotates the top row to the bottom, resetting it in place.
    pub(crate) fn rotate_up_reset(&mut self, blank: Cell, id: RowId) {
        let j = self.top;
        let cols = self.cols;
        self.rows[j].reset(cols, blank, id);
        self.top = if self.top + 1 == self.rows.len() { 0 } else { self.top + 1 };
    }

    /// Puts the rows in visible order starting at index 0.
    fn normalize(&mut self) {
        self.rows.rotate_left(self.top);
        self.top = 0;
    }

    /// st-style resize: columns truncated or padded; rows removed from or
    /// added at the bottom. The caller first moves rows off the top if the
    /// cursor would fall off.
    pub(crate) fn resize(&mut self, cols: usize, lines: usize, ids: &mut u64) {
        self.normalize();
        self.rows.truncate(lines);
        for row in &mut self.rows {
            row.resize(cols, Cell::DEFAULT);
        }
        while self.rows.len() < lines {
            self.rows.push(Row::new(cols, Cell::DEFAULT, next_id(ids)));
        }
        self.cols = cols;
    }

    /// Takes every row out, top first (the grid is empty until
    /// [`set_rows`](Self::set_rows)).
    pub(crate) fn take_rows(&mut self) -> Vec<Row> {
        self.normalize();
        core::mem::take(&mut self.rows)
    }

    /// Replaces the rows (top first; each `cols` wide).
    pub(crate) fn set_rows(&mut self, rows: Vec<Row>, cols: usize) {
        self.rows = rows;
        self.top = 0;
        self.cols = cols;
    }

    /// Removes the top row (the grid has one row fewer until [`push_bottom`](Self::push_bottom)).
    pub(crate) fn remove_top(&mut self) -> Row {
        self.normalize();
        self.rows.remove(0)
    }
}

pub(crate) fn next_id(ids: &mut u64) -> RowId {
    *ids += 1;
    RowId(*ids)
}

/// One screen: visible rows and, for the primary screen, scrollback.
#[derive(Clone, Debug)]
pub struct Screen {
    pub(crate) grid: Grid,
    pub(crate) scrollback: Scrollback,
}

impl Screen {
    pub(crate) fn new(cols: usize, lines: usize, scrollback: usize, ids: &mut u64) -> Screen {
        Screen { grid: Grid::new(cols, lines, ids), scrollback: Scrollback::new(scrollback) }
    }

    /// Number of visible rows.
    #[inline]
    pub fn lines(&self) -> usize {
        self.grid.lines()
    }

    /// Number of columns.
    #[inline]
    pub fn cols(&self) -> usize {
        self.grid.cols()
    }

    /// Visible row `i` (0 = top).
    #[inline]
    pub fn row(&self, i: usize) -> &Row {
        self.grid.row(i)
    }

    /// The visible rows, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.grid.iter()
    }

    /// The scrollback (always empty on the alternate screen).
    pub fn scrollback(&self) -> &Scrollback {
        &self.scrollback
    }

    /// Scrolls the whole screen up by one: the top row goes to scrollback (if
    /// any), a blank row appears at the bottom. Returns true if a row entered
    /// scrollback.
    #[inline]
    pub(crate) fn scroll_up_full(&mut self, blank: Cell, ids: &mut u64) -> bool {
        let id = next_id(ids);
        if self.scrollback.limit == 0 {
            self.grid.rotate_up_reset(blank, id);
            return false;
        }
        let cols = self.grid.cols;
        // Reuse the row evicted from scrollback when it is full: no allocation
        // in steady state.
        let fresh = match self.scrollback.rows.len() >= self.scrollback.limit {
            true => {
                let mut r = self.scrollback.rows.pop_front().unwrap();
                r.reset(cols, blank, id);
                r
            }
            false => Row::new(cols, blank, id),
        };
        let old = self.grid.rotate_up(fresh);
        self.scrollback.rows.push_back(old);
        true
    }

    /// Scrolls rows `0..=bottom` up by one, the rows below staying where
    /// they are: the top row goes to scrollback, a blank row appears at
    /// `bottom`. Only with a scrollback (`limit > 0`).
    pub(crate) fn scroll_up_from_top(&mut self, bottom: usize, blank: Cell, ids: &mut u64) {
        let id = next_id(ids);
        let cols = self.grid.cols;
        let fresh = match self.scrollback.rows.len() >= self.scrollback.limit {
            true => {
                let mut r = self.scrollback.rows.pop_front().unwrap();
                r.reset(cols, blank, id);
                r
            }
            false => Row::new(cols, blank, id),
        };
        for i in 0..bottom {
            self.grid.swap(i, i + 1);
        }
        let old = core::mem::replace(self.grid.row_mut(bottom), fresh);
        self.scrollback.rows.push_back(old);
    }
}
