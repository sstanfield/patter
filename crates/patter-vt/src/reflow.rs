//! Reflow on a width change (`PLAN.md` 3.7, M8): soft-wrapped rows are
//! joined into logical lines and wrapped again at the new width. Positions
//! (the cursor, a saved cursor) are carried to the same place in their line.
//!
//! Rules:
//! - A logical line is a run of rows each `wrapped` into the next.
//! - The last cell of a wrapped row marked `WRAP_PAD` was left empty by a
//!   wide character that did not fit: padding, dropped (and marked again
//!   where the new layout leaves such a cell).
//! - Blank cells at the end of a line (no character, no attributes) are not
//!   content, whatever their background: erasing or scrolling with a
//!   background color fills rows with them. Their color is the line's fill:
//!   the new last row is painted with it to its end, so a colored row stays
//!   colored to the edge without filler becoming rows of its own (if the
//!   text ends exactly at the row's end, no cell is left for the fill and it
//!   is lost). A space written there is content.
//! - A wide character never splits: if it does not fit in what is left of
//!   a row, the row ends early (padded) and the character starts the next.
//!   In a one-column grid it becomes a blank.
//! - A position past the end of its line's content stays on the line's last
//!   row, its column clamped (no rows are made of blank space); a position
//!   just after the content keeps a pending wrap if the row is then full.
//! - Clusters and extras are interned in the new rows (`RowMut::put_from`).
//!
//! Every row was written at the old width (the primary screen is reflowed
//! on every change of it), whatever it stores (D-127): its cells past those
//! stored are empty.

use alloc::vec::Vec;

use crate::cell::{Attrs, Cell};
use crate::row::{Line, Row, RowMut};
use crate::screen::next_id;
use crate::store::Cells;

/// A position carried through a reflow: an absolute row of the rows given,
/// a column, and whether a wrap is pending (the position is after the cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Point {
    pub row: usize,
    pub col: usize,
    pub pending: bool,
}

/// Wraps `rows`, written `old` columns wide, at `cols` columns; `points`
/// are moved to their new rows (as indices into the returned rows) and
/// columns. New rows' cells go in `cells`; the old ones' are given back.
///
/// Most lines are one row whose text fits the new width: such a row is
/// kept (resized in place, its `RowId` and so the renderer's cache with it)
/// instead of rebuilt.
pub(crate) fn reflow(
    rows: Vec<Line>,
    cells: &mut Cells,
    old: usize,
    cols: usize,
    points: &mut [Point],
    ids: &mut u64,
) -> Vec<Line> {
    let cols = cols.max(1);
    let mut out = Vec::with_capacity(rows.len());
    let mut moved = points.to_vec();
    let mut line: Vec<Line> = Vec::new();
    // `wrap_line`'s row of cells.
    let mut buf = Vec::new();
    let mut first = 0;
    for (i, row) in rows.into_iter().enumerate() {
        let wrapped = row.wrapped();
        line.push(row);
        if wrapped {
            continue;
        }
        // A point at the very start of its line stays there whatever becomes
        // of the line (the placement's mark on the grid's first row): it
        // does not make the line one to rebuild.
        let at_start = |p: &Point| p.row == first && p.col == 0 && !p.pending;
        let has_point = points.iter().any(|p| p.row >= first && p.row <= i && !at_start(p));
        if line.len() == 1
            && !has_point
            && let Some((n, fill)) = fits(Row::new(cells, &line[0]), old, cols)
        {
            for (m, _) in moved.iter_mut().zip(points.iter()).filter(|(_, p)| p.row == first) {
                *m = Point { row: out.len(), col: 0, pending: false };
            }
            let mut l = line.pop().unwrap();
            // After the text, the fill (as a rebuilt row would have it):
            // an empty fill is not stored.
            let mut row = RowMut { line: &mut l, cells, cols };
            row.truncate(if fill == Cell::DEFAULT { n } else { cols });
            if fill != Cell::DEFAULT {
                row.cells_mut()[n..].fill(fill);
            }
            out.push(l);
        } else {
            wrap_line(&mut line, cells, &mut buf, old, first, cols, points, &mut moved, &mut out, ids);
            line.clear();
        }
        first = i + 1;
    }
    if !line.is_empty() {
        // The last row was wrapped (nothing after it): a line all the same.
        wrap_line(&mut line, cells, &mut buf, old, first, cols, points, &mut moved, &mut out, ids);
        line.clear();
    }
    points.copy_from_slice(&moved);
    out
}

/// A blank cell: no character, no attributes (a background is allowed).
fn blank(c: &Cell) -> bool {
    c.ch.is_empty() && c.attrs.0 == 0 && c.extra == 0
}

/// If the text of a one-row line fits in `cols`: where the text ends and
/// the cell after it (its fill), for resizing the row in place.
fn fits(row: Row<'_>, old: usize, cols: usize) -> Option<(usize, Cell)> {
    let n = row.cells().iter().rposition(|c| !blank(c)).map_or(0, |i| i + 1);
    if n > cols {
        return None;
    }
    Some((n, fill_of(row, old)))
}

/// The fill of a line ending with `row`: its last cell's background if
/// that is blank.
fn fill_of(row: Row<'_>, old: usize) -> Cell {
    let last = row.cell(old.max(1) - 1);
    if blank(&last) { Cell::blank(last.bg) } else { Cell::DEFAULT }
}

/// One logical line: `line` are its rows, the first being row `first` of
/// the input. Each is released once its cells are placed (its line keeps
/// its side table for what was placed from it).
///
/// The cells are read from the rows as they are placed, and each row's
/// given back once passed: a line as long as the scrollback (a file with no
/// newline, 30 million cells at 300 columns) made a copy of every cell
/// first, 24 bytes each, beside both the old rows and the new.
#[allow(clippy::too_many_arguments)]
fn wrap_line(
    line: &mut [Line],
    store: &mut Cells,
    buf: &mut Vec<Cell>,
    old: usize,
    first: usize,
    cols: usize,
    points: &[Point],
    moved: &mut [Point],
    out: &mut Vec<Line>,
    ids: &mut u64,
) {
    // How many cells each row gives the line, and where each row starts.
    let mut counts = Vec::with_capacity(line.len());
    let mut starts = Vec::with_capacity(line.len());
    let mut len = 0;
    let mut fill = Cell::DEFAULT;
    for (k, l) in line.iter().enumerate() {
        let row = Row::new(store, l);
        starts.push(len);
        // A row wrapped onward is all text, to the old width (erased cells
        // in it are blanks, stored or not)...
        let mut n = old;
        if k + 1 < line.len() {
            if n > 0 && row.cell(n - 1).attrs.has(Attrs::WRAP_PAD) {
                n -= 1;
            }
        } else {
            // ...the last to the end of its text.
            n = row.cells().iter().rposition(|c| !blank(c)).map_or(0, |i| i + 1);
            fill = fill_of(row, old);
        }
        counts.push(n);
        len += n;
    }
    // The padding mark belongs to the old layout: a marked cell moved
    // inside a row (DCH) is text now, and the new layout marks its own.
    let unmarked = |cell: Cell| Cell { attrs: Attrs(cell.attrs.0 & !Attrs::WRAP_PAD), ..cell };
    // The place after `(k, c)`, past rows that give nothing.
    let after = |(mut k, mut c): (usize, usize)| {
        c += 1;
        while k < counts.len() && c >= counts[k] {
            (k, c) = (k + 1, 0);
        }
        (k, c)
    };
    // Offsets of the points on this line.
    let offsets: Vec<(usize, usize)> = points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.row >= first && p.row < first + line.len())
        .map(|(i, p)| (i, starts[p.row - first] + p.col + p.pending as usize))
        .collect();

    // Marks (OSC 133) go to the new row where their old row's text starts.
    let marks: Vec<(usize, u8)> = line
        .iter()
        .enumerate()
        .map(|(k, l)| (starts[k], Row::new(store, l).marks().0))
        .filter(|&(_, m)| m != 0)
        .collect();

    let mut new = Line::new(next_id(ids));
    let mut col = 0;
    let mut i = 0;
    // Where cell `i` is, and the rows before it already given back.
    let mut place = (counts.iter().position(|&n| n > 0).unwrap_or(counts.len()), 0);
    let mut released = 0;
    // The cells of the row being placed, read at once (one row's worth).
    let mut buf_row = usize::MAX;
    // The next mark to place: they are in order of `at` (a pass over all
    // of them per cell made one long line with a mark on each row
    // quadratic: seconds to resize).
    let mut next_mark = 0;
    while i < len {
        let k = place.0;
        if buf_row != k {
            // Rows wholly placed: their cells back to the store, for the
            // new rows to take.
            while released < k {
                store.release(&mut line[released]);
                released += 1;
            }
            let row = Row::new(store, &line[k]);
            let stored = row.cells();
            buf.clear();
            buf.extend(stored[..counts[k].min(stored.len())].iter().map(|&c| unmarked(c)));
            buf.resize(counts[k], Cell::DEFAULT);
            buf_row = k;
        }
        let mut cell = buf[place.1];
        let next = if place.1 + 1 < buf.len() { (k, place.1 + 1) } else { after(place) };
        let following = (i + 1 < len).then(|| {
            let c = if next.0 == k { buf[next.1] } else { unmarked(Row::new(store, &line[next.0]).cell(next.1)) };
            (next.0, c)
        });
        let pair = cell.is_wide() && following.is_some_and(|(_, c)| c.is_spacer());
        if cell.is_spacer() || (cell.is_wide() && !pair) {
            // Half of a pair cut by an earlier resize: a blank.
            cell = Cell::blank(cell.bg);
        }
        let mut w = if pair { 2 } else { 1 };
        if pair && cols == 1 {
            // A wide character cannot fit at all.
            cell = Cell::blank(cell.bg);
            w = 1;
        }
        let src = &line[k];
        let mut row = RowMut { line: &mut new, cells: store, cols };
        if col + w > cols {
            if col < cols {
                // The cell left over is padding.
                let pad = Cell { attrs: Attrs(Attrs::WRAP_PAD), ..Cell::DEFAULT };
                row.put_from(cols - 1, src, pad);
            }
            row.set_wrapped(true);
            out.push(core::mem::replace(&mut new, Line::new(next_id(ids))));
            row = RowMut { line: &mut new, cells: store, cols };
            col = 0;
        }
        let here = out.len();
        while let Some(&(_, m)) = marks.get(next_mark).filter(|(at, _)| *at <= i) {
            row.add_marks(m);
            next_mark += 1;
        }
        for &(p, off) in &offsets {
            // A point on the spacer goes to the second cell, or to the blank
            // that replaced a pair in a one-column grid.
            if off == i || (pair && off == i + 1) {
                moved[p] = Point { row: here, col: col + (off - i).min(w - 1), pending: false };
            }
        }
        if w == 2 {
            row.put_from(col, src, cell);
            let (k2, spacer) = following.expect("a pair has its second half");
            row.put_from(col + 1, &line[k2], spacer);
        } else {
            let mut c = cell;
            if pair {
                c.attrs = Attrs(c.attrs.0 & !Attrs::WIDE);
            }
            row.put_from(col, src, c);
        }
        col += w;
        i += if pair { 2 } else { 1 };
        place = match pair {
            true if next.0 == k && next.1 + 1 < buf.len() => (k, next.1 + 1),
            true => after(next),
            false => next,
        };
    }
    let here = out.len();
    let mut row = RowMut { line: &mut new, cells: store, cols };
    for &(p, off) in &offsets {
        if off == len {
            moved[p] = if col < cols {
                Point { row: here, col, pending: false }
            } else {
                Point { row: here, col: cols - 1, pending: true }
            };
        } else if off > len {
            moved[p] = Point { row: here, col: (col + off - len).min(cols - 1), pending: false };
        }
    }
    for &(_, m) in &marks[next_mark..] {
        row.add_marks(m);
    }
    if fill != Cell::DEFAULT {
        for c in col..cols {
            row.put_from(c, &line[line.len() - 1], fill);
        }
    }
    out.push(new);
    for l in &mut line[released..] {
        store.release(l);
    }
}
