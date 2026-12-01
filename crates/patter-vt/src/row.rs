//! Rows: cells plus per-row metadata and a small side table for the rare
//! things that do not fit in a cell (multi-code-point clusters, underline
//! colors, hyperlinks).

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::cell::{Cell, CellChar, Color};

/// A stable identity for a row, assigned when the row is created and kept
/// while it scrolls (into scrollback, or inside a scroll region). Renderers
/// cache per-row work by `(RowId, seq)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowId(pub u64);

/// Shell integration marks on a row (OSC 133, `PLAN.md` 6.6): where a
/// prompt, the command typed, its output and its end were. Bits, since one
/// row can carry several (a prompt and its command line).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RowMarks(pub u8);

impl RowMarks {
    /// `OSC 133 ; A`: a prompt starts on this row.
    pub const PROMPT: u8 = 1;
    /// `OSC 133 ; B`: the command line (input) starts on this row.
    pub const INPUT: u8 = 2;
    /// `OSC 133 ; C`: the command's output starts on this row.
    pub const OUTPUT: u8 = 4;
    /// `OSC 133 ; D`: a command finished (with this row as the cursor's).
    pub const END: u8 = 8;

    /// True if all bits of `m` are set.
    pub const fn has(self, m: u8) -> bool {
        self.0 & m == m
    }
}

/// An OSC 8 hyperlink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hyperlink {
    /// The `id=` parameter, if given (cells with the same id belong to one link).
    pub id: Option<String>,
    /// The target.
    pub uri: String,
}

/// Cell data that does not fit in the 16-byte [`Cell`].
#[derive(Clone, Debug, Default)]
pub struct CellExtra {
    /// SGR 58 underline color; [`Color::DEFAULT`] means "the foreground".
    pub underline_color: Color,
    /// OSC 8 hyperlink.
    pub link: Option<Arc<Hyperlink>>,
}

impl CellExtra {
    /// True if nothing is set (such a cell needs no side-table entry).
    pub fn is_empty(&self) -> bool {
        self.underline_color.is_default() && self.link.is_none()
    }
}

impl PartialEq for CellExtra {
    fn eq(&self, other: &Self) -> bool {
        self.underline_color == other.underline_color
            && match (&self.link, &other.link) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

/// The text of one cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellText<'a> {
    /// Nothing (renders as a space). Also the spacer half of a wide character.
    Empty,
    /// One code point.
    Char(char),
    /// A grapheme cluster of several code points.
    Cluster(&'a str),
}

/// Longest cluster kept, in bytes; further combining code points are dropped
/// (a stream of combining marks must not grow a cell without bound).
const MAX_CLUSTER_BYTES: usize = 64;

#[derive(Clone, Debug, Default)]
struct Side {
    /// Cluster texts; only the first `live` are in use. The rest are kept
    /// (with their allocations) for the row's next use: a recycled row
    /// stores new clusters without allocating (`PLAN.md` 3.8).
    clusters: Vec<String>,
    live: usize,
    extras: Vec<CellExtra>,
}

/// One row of cells.
#[derive(Clone, Debug)]
pub struct Row {
    cells: Vec<Cell>,
    /// Every cell from here on is `Cell::DEFAULT`, so clearing the row for
    /// reuse only touches the written part (recycled rows are cold in cache).
    used: usize,
    wrapped: bool,
    seq: u32,
    id: RowId,
    marks: RowMarks,
    side: Option<Box<Side>>,
}

impl Row {
    pub(crate) fn new(cols: usize, blank: Cell, id: RowId) -> Row {
        let used = if blank == Cell::DEFAULT { 0 } else { cols };
        Row { cells: alloc::vec![blank; cols], used, wrapped: false, seq: 0, id, marks: RowMarks(0), side: None }
    }

    /// Clears the row for reuse as a new row.
    #[inline]
    pub(crate) fn reset(&mut self, cols: usize, blank: Cell, id: RowId) {
        if self.cells.len() != cols {
            self.cells.clear();
            self.cells.resize(cols, blank);
            self.used = cols;
        } else if blank == Cell::DEFAULT {
            self.cells[..self.used].fill(Cell::DEFAULT);
            self.used = 0;
        } else {
            self.cells.fill(blank);
            self.used = cols;
        }
        self.wrapped = false;
        self.marks = RowMarks(0);
        self.seq = self.seq.wrapping_add(1);
        self.id = id;
        if self.side.is_some() {
            self.clear_side();
        }
    }

    /// Empties the side table, keeping its allocations for the row's next use.
    #[cold]
    fn clear_side(&mut self) {
        if let Some(side) = &mut self.side {
            side.live = 0;
            side.extras.clear();
        }
    }

    /// The cells. Screen rows have exactly as many cells as the screen has
    /// columns; scrollback rows may be shorter (trailing empty cells trimmed)
    /// or longer (written before a resize).
    #[inline]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Number of cells stored.
    #[inline]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// True if no cells are stored.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Cell `col`, or an empty default cell beyond the stored ones.
    #[inline]
    pub fn cell(&self, col: usize) -> Cell {
        self.cells.get(col).copied().unwrap_or(Cell::DEFAULT)
    }

    /// The text of cell `col`.
    pub fn text(&self, col: usize) -> CellText<'_> {
        self.text_of(self.cell(col).ch)
    }

    /// The text of a cell taken from this row.
    pub fn text_of(&self, ch: CellChar) -> CellText<'_> {
        if let Some(c) = ch.as_char() {
            return CellText::Char(c);
        }
        match (ch.cluster_handle(), &self.side) {
            (Some(h), Some(side)) => {
                side.clusters[..side.live].get(h as usize).map_or(CellText::Empty, |s| CellText::Cluster(s.as_str()))
            }
            _ => CellText::Empty,
        }
    }

    /// The side-table data of a cell taken from this row.
    pub fn extra(&self, cell: &Cell) -> Option<&CellExtra> {
        if cell.extra == 0 {
            return None;
        }
        self.side.as_ref().and_then(|s| s.extras.get(cell.extra as usize - 1))
    }

    /// True if the row continues on the next one (soft wrap). Used for
    /// reflow, selection and copy.
    #[inline]
    pub fn wrapped(&self) -> bool {
        self.wrapped
    }

    /// The shell integration marks on this row (OSC 133).
    #[inline]
    pub fn marks(&self) -> RowMarks {
        self.marks
    }

    /// Erases the row's marks (its prompt was erased).
    pub(crate) fn clear_marks(&mut self) {
        if self.marks.0 != 0 {
            self.marks.0 = 0;
            self.touch();
        }
    }

    pub(crate) fn add_marks(&mut self, m: u8) {
        if self.marks.0 | m != self.marks.0 {
            self.marks.0 |= m;
            self.touch();
        }
    }

    /// Bumped on every change.
    #[inline]
    pub fn seq(&self) -> u32 {
        self.seq
    }

    /// The row's stable identity.
    #[inline]
    pub fn id(&self) -> RowId {
        self.id
    }

    /// The row's text: empty cells as spaces, wide spacers skipped, trailing
    /// spaces trimmed.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for cell in &self.cells {
            if cell.is_spacer() {
                continue;
            }
            match self.text_of(cell.ch) {
                CellText::Empty => s.push(' '),
                CellText::Char(c) => s.push(c),
                CellText::Cluster(t) => s.push_str(t),
            }
        }
        s.truncate(s.trim_end_matches(' ').len());
        s
    }

    // ----- mutation (crate-internal) -----

    #[inline]
    pub(crate) fn touch(&mut self) {
        self.seq = self.seq.wrapping_add(1);
    }

    /// Cells from here on are `Cell::DEFAULT`.
    #[inline]
    pub(crate) fn used(&self) -> usize {
        self.used
    }

    /// All cells, for any change.
    #[inline]
    pub(crate) fn cells_mut(&mut self) -> &mut [Cell] {
        self.seq = self.seq.wrapping_add(1);
        self.used = self.cells.len();
        &mut self.cells
    }

    /// All cells, for a change that leaves cells from `end` on untouched.
    #[inline]
    pub(crate) fn cells_mut_to(&mut self, end: usize) -> &mut [Cell] {
        self.seq = self.seq.wrapping_add(1);
        self.used = self.used.max(end.min(self.cells.len()));
        &mut self.cells
    }

    pub(crate) fn set_wrapped(&mut self, w: bool) {
        if self.wrapped != w {
            self.wrapped = w;
            self.touch();
        }
    }

    /// Truncates or pads to `cols` cells (st-style resize).
    pub(crate) fn resize(&mut self, cols: usize, blank: Cell) {
        if cols < self.cells.len() {
            self.cells.truncate(cols);
            self.used = self.used.min(cols);
            // A wide character cut in half loses its first half too.
            if let Some(last) = self.cells.last_mut()
                && last.is_wide()
            {
                *last = Cell::blank(last.bg);
            }
        } else {
            self.cells.resize(cols, blank);
            if blank != Cell::DEFAULT {
                self.used = cols;
            }
        }
        self.touch();
    }

    /// Writes `cell`, taken from row `src`, at `col`, interning its cluster
    /// and extra in this row (a cell's handles mean something only in its own
    /// row: CLAUDE.md trap 3). Nothing after `col` changes.
    pub(crate) fn put_from(&mut self, col: usize, src: &Row, mut cell: Cell) {
        if cell.ch.cluster_handle().is_some() {
            cell.ch = match src.text_of(cell.ch) {
                CellText::Cluster(s) => CellChar::cluster(self.add_cluster(|t| t.push_str(s))),
                CellText::Char(c) => CellChar::from_char(c),
                CellText::Empty => CellChar::EMPTY,
            };
        }
        if cell.extra != 0 {
            cell.extra = match src.extra(&cell) {
                Some(e) if !e.is_empty() => self.intern_extra(&e.clone()),
                _ => 0,
            };
        }
        if let Some(slot) = self.cells_mut_to(col + 1).get_mut(col) {
            *slot = cell;
        }
    }

    /// Appends `c` to the cluster in cell `col`. Returns false if the cluster
    /// is full and `c` was dropped.
    pub(crate) fn push_to_cluster(&mut self, col: usize, c: char) -> bool {
        let ch = self.cells[col].ch;
        if let (Some(h), Some(side)) = (ch.cluster_handle(), self.side.as_mut()) {
            let s = &mut side.clusters[h as usize];
            if s.len() + c.len_utf8() > MAX_CLUSTER_BYTES {
                return false;
            }
            s.push(c);
            self.touch();
            return true;
        }
        let Some(base) = ch.as_char() else {
            return false; // empty cell: nothing to attach to
        };
        let h = self.add_cluster(|s| {
            s.push(base);
            s.push(c);
        });
        self.cells_mut()[col].ch = CellChar::cluster(h);
        true
    }

    /// A new cluster, its text written by `fill` into a kept string if
    /// there is one.
    fn add_cluster(&mut self, fill: impl FnOnce(&mut String)) -> u32 {
        let limit = 2 * self.cells.len() + 8;
        if self.side.as_ref().is_some_and(|side| side.live >= limit) {
            self.compact();
        }
        let side = self.side.get_or_insert_with(Default::default);
        if side.live == side.clusters.len() {
            side.clusters.push(String::new());
        }
        let s = &mut side.clusters[side.live];
        s.clear();
        fill(s);
        side.live += 1;
        (side.live - 1) as u32
    }

    /// The side-table index (+1) for `e`, adding it if new. `e` must not be empty.
    pub(crate) fn intern_extra(&mut self, e: &CellExtra) -> u16 {
        if let Some(side) = &self.side
            && let Some(i) = side.extras.iter().position(|x| x == e)
        {
            return i as u16 + 1;
        }
        let limit = (self.cells.len() + 16).min(u16::MAX as usize - 1);
        if self.side.as_ref().is_some_and(|side| side.extras.len() >= limit) {
            self.compact();
        }
        let side = self.side.get_or_insert_with(Default::default);
        side.extras.push(e.clone());
        side.extras.len() as u16
    }

    /// Drops side-table entries no cell refers to and renumbers the rest.
    fn compact(&mut self) {
        let Some(side) = self.side.as_mut() else { return };
        let mut clusters = Vec::new();
        let mut extras: Vec<CellExtra> = Vec::new();
        for cell in &mut self.cells {
            if let Some(h) = cell.ch.cluster_handle() {
                clusters.push(core::mem::take(&mut side.clusters[h as usize]));
                cell.ch = CellChar::cluster(clusters.len() as u32 - 1);
            }
            if cell.extra != 0 {
                let e = &side.extras[cell.extra as usize - 1];
                let i = match extras.iter().position(|x| x == e) {
                    Some(i) => i,
                    None => {
                        extras.push(e.clone());
                        extras.len() - 1
                    }
                };
                cell.extra = i as u16 + 1;
            }
        }
        side.live = clusters.len();
        side.clusters = clusters;
        side.extras = extras;
    }
}
