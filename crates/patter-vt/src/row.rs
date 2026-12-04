//! Rows: cells plus per-row metadata and a small side table for the rare
//! things that do not fit in a cell (multi-code-point clusters, underline
//! colors, hyperlinks).
//!
//! A row's cells are in its screen's [`Cells`] (`store.rs`, D-127): a
//! [`Line`] is where they are and the rest of the row; [`Row`] reads a row,
//! [`RowMut`] changes one.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::cell::{Cell, CellChar, Color};
use crate::store::Cells;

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

/// A row of a screen (crate-internal): where its cells are in the
/// screen's [`Cells`], and the rest of it.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    /// The chunk and place of its cells.
    pub(crate) chunk: u32,
    pub(crate) at: u32,
    /// Cells stored: every cell from here on is `Cell::DEFAULT`.
    pub(crate) len: u32,
    /// Cells it has room for where it is (none: it holds no cells).
    pub(crate) cap: u32,
    wrapped: bool,
    marks: RowMarks,
    seq: u32,
    id: RowId,
    side: Option<Box<Side>>,
}

impl Line {
    pub(crate) fn new(id: RowId) -> Line {
        Line { chunk: 0, at: 0, len: 0, cap: 0, wrapped: false, marks: RowMarks(0), seq: 0, id, side: None }
    }

    /// Makes this a new row with no text (it must hold no cells), keeping
    /// its side table's allocations: a recycled row stores new clusters
    /// without allocating (`PLAN.md` 3.8).
    pub(crate) fn renew(&mut self, id: RowId) {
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

    #[inline]
    pub(crate) fn wrapped(&self) -> bool {
        self.wrapped
    }

    #[inline]
    fn touch(&mut self) {
        self.seq = self.seq.wrapping_add(1);
    }

    /// The text of a cell taken from this row.
    pub(crate) fn text_of(&self, ch: CellChar) -> CellText<'_> {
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
    pub(crate) fn extra(&self, cell: &Cell) -> Option<&CellExtra> {
        if cell.extra == 0 {
            return None;
        }
        self.side.as_ref().and_then(|s| s.extras.get(cell.extra as usize - 1))
    }
}

/// One row of a screen or its scrollback, to read.
///
/// A row stores the cells it was written to, up to the screen's width: the
/// cells after them are empty and not stored ([`cell`](Self::cell) returns
/// them, [`cells`](Self::cells) does not).
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    cells: &'a [Cell],
    line: &'a Line,
}

impl<'a> Row<'a> {
    #[inline]
    pub(crate) fn new(cells: &'a Cells, line: &'a Line) -> Row<'a> {
        Row { cells: cells.get(line), line }
    }

    /// The cells stored: up to the last written; the rest of the row is
    /// empty cells.
    #[inline]
    pub fn cells(self) -> &'a [Cell] {
        self.cells
    }

    /// Number of cells stored.
    #[inline]
    pub fn len(self) -> usize {
        self.cells.len()
    }

    /// True if no cells are stored (the row is empty).
    #[inline]
    pub fn is_empty(self) -> bool {
        self.cells.is_empty()
    }

    /// Cell `col`, or an empty default cell beyond the stored ones.
    #[inline]
    pub fn cell(self, col: usize) -> Cell {
        self.cells.get(col).copied().unwrap_or(Cell::DEFAULT)
    }

    /// The text of cell `col`.
    pub fn text(self, col: usize) -> CellText<'a> {
        self.text_of(self.cell(col).ch)
    }

    /// The text of a cell taken from this row.
    pub fn text_of(self, ch: CellChar) -> CellText<'a> {
        self.line.text_of(ch)
    }

    /// The side-table data of a cell taken from this row.
    pub fn extra(self, cell: &Cell) -> Option<&'a CellExtra> {
        self.line.extra(cell)
    }

    /// True if the row continues on the next one (soft wrap). Used for
    /// reflow, selection and copy.
    #[inline]
    pub fn wrapped(self) -> bool {
        self.line.wrapped
    }

    /// The shell integration marks on this row (OSC 133).
    #[inline]
    pub fn marks(self) -> RowMarks {
        self.line.marks
    }

    /// Bumped on every change.
    #[inline]
    pub fn seq(self) -> u32 {
        self.line.seq
    }

    /// The row's stable identity.
    #[inline]
    pub fn id(self) -> RowId {
        self.line.id
    }

    /// The row's text: empty cells as spaces, wide spacers skipped, trailing
    /// spaces trimmed.
    pub fn to_text(self) -> String {
        let mut s = String::new();
        for cell in self.cells {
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
}

/// One row of a screen, to change (crate-internal): its [`Line`], the
/// screen's [`Cells`] and width.
pub(crate) struct RowMut<'a> {
    pub(crate) line: &'a mut Line,
    pub(crate) cells: &'a mut Cells,
    pub(crate) cols: usize,
}

impl RowMut<'_> {
    /// Number of cells stored: every cell from here on is `Cell::DEFAULT`.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.line.len as usize
    }

    /// Cell `col`, or an empty default cell beyond the stored ones.
    #[inline]
    pub(crate) fn cell(&self, col: usize) -> Cell {
        self.cells.get(self.line).get(col).copied().unwrap_or(Cell::DEFAULT)
    }

    #[inline]
    pub(crate) fn touch(&mut self) {
        self.line.touch();
    }

    /// The cells, for a change that leaves cells from `end` on (up to the
    /// width) untouched: at least `end` of them are stored.
    #[inline(always)]
    pub(crate) fn cells_mut_to(&mut self, end: usize) -> &mut [Cell] {
        self.line.touch();
        let end = end.min(self.cols);
        if end > self.line.len as usize {
            match self.cells.grow_in_place(self.line, end) {
                Some(at) => return self.cells.head_cells(at, end),
                None => self.cells.grow(self.line, end, self.cols),
            }
        }
        self.cells.get_mut(self.line)
    }

    /// All cells, as many as the screen is wide, for any change.
    #[inline]
    pub(crate) fn cells_mut(&mut self) -> &mut [Cell] {
        self.cells_mut_to(self.cols)
    }

    /// Cells from `end` on become empty (and are no longer stored).
    pub(crate) fn truncate(&mut self, end: usize) {
        self.line.touch();
        if end < self.line.len as usize {
            self.cells.shrink(self.line, end);
        }
    }

    /// Cuts the row to `cols` cells (st-style resize): a wide character cut
    /// in half loses its first half too.
    pub(crate) fn cut(&mut self, cols: usize) {
        self.truncate(cols);
        if cols > 0
            && let Some(last) = self.cells.get_mut(self.line).get_mut(cols - 1)
            && last.is_wide()
        {
            *last = Cell::blank(last.bg);
        }
    }

    /// Clears the row for reuse as a new row filled with `blank`. Its cells
    /// stay where they are, for the new row (a row of a screen redrawn and
    /// scrolled keeps its room: giving it back made rows move again and
    /// again); one left in an old chunk is moved on when a chunk starts
    /// (`Screen::unpin`).
    #[inline]
    pub(crate) fn reset(&mut self, blank: Cell, id: RowId) {
        if self.line.cap > 0 {
            self.cells.shrink(self.line, 0);
        }
        self.line.renew(id);
        if blank != Cell::DEFAULT {
            self.cells_mut().fill(blank);
        }
    }

    /// The shell integration marks on this row (OSC 133).
    pub(crate) fn add_marks(&mut self, m: u8) {
        if self.line.marks.0 | m != self.line.marks.0 {
            self.line.marks.0 |= m;
            self.line.touch();
        }
    }

    /// Erases the row's marks (its prompt was erased).
    pub(crate) fn clear_marks(&mut self) {
        if self.line.marks.0 != 0 {
            self.line.marks.0 = 0;
            self.line.touch();
        }
    }

    pub(crate) fn set_wrapped(&mut self, w: bool) {
        if self.line.wrapped != w {
            self.line.wrapped = w;
            self.line.touch();
        }
    }

    /// Writes `cell`, taken from row `src`, at `col`, interning its cluster
    /// and extra in this row (a cell's handles mean something only in its own
    /// row: CLAUDE.md trap 3). Nothing after `col` changes.
    pub(crate) fn put_from(&mut self, col: usize, src: &Line, mut cell: Cell) {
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
        let ch = self.cell(col).ch;
        if let (Some(h), Some(side)) = (ch.cluster_handle(), self.line.side.as_mut()) {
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
        self.cells_mut_to(col + 1)[col].ch = CellChar::cluster(h);
        true
    }

    /// A new cluster, its text written by `fill` into a kept string if
    /// there is one.
    fn add_cluster(&mut self, fill: impl FnOnce(&mut String)) -> u32 {
        let limit = 2 * self.cols + 8;
        if self.line.side.as_ref().is_some_and(|side| side.live >= limit) {
            self.compact();
        }
        let side = self.line.side.get_or_insert_with(Default::default);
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
        if let Some(side) = &self.line.side
            && let Some(i) = side.extras.iter().position(|x| x == e)
        {
            return i as u16 + 1;
        }
        let limit = (self.cols + 16).min(u16::MAX as usize - 1);
        if self.line.side.as_ref().is_some_and(|side| side.extras.len() >= limit) {
            self.compact();
        }
        let side = self.line.side.get_or_insert_with(Default::default);
        side.extras.push(e.clone());
        side.extras.len() as u16
    }

    /// Drops side-table entries no cell refers to and renumbers the rest.
    fn compact(&mut self) {
        let Some(mut side) = self.line.side.take() else { return };
        let mut clusters = Vec::new();
        let mut extras: Vec<CellExtra> = Vec::new();
        for cell in self.cells.get_mut(self.line) {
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
        self.line.side = Some(side);
    }
}
