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
//! - Clusters and extras are interned in the new rows (`Row::put_from`).

use alloc::vec::Vec;

use crate::cell::{Attrs, Cell};
use crate::row::Row;
use crate::screen::next_id;

/// A position carried through a reflow: an absolute row of the rows given,
/// a column, and whether a wrap is pending (the position is after the cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Point {
    pub row: usize,
    pub col: usize,
    pub pending: bool,
}

/// Wraps `rows` at `cols` columns; `points` are moved to their new rows (as
/// indices into the returned rows) and columns.
///
/// Most lines are one row whose text fits the new width: such a row is
/// kept (resized in place, its `RowId` and so the renderer's cache with it)
/// instead of rebuilt.
pub(crate) fn reflow(rows: Vec<Row>, cols: usize, points: &mut [Point], ids: &mut u64) -> Vec<Row> {
    let cols = cols.max(1);
    let mut out = Vec::with_capacity(rows.len());
    let mut moved = points.to_vec();
    let mut line: Vec<Row> = Vec::new();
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
            && let Some((n, fill)) = fits(&line[0], cols)
        {
            for (m, _) in moved.iter_mut().zip(points.iter()).filter(|(_, p)| p.row == first) {
                *m = Point { row: out.len(), col: 0, pending: false };
            }
            let mut row = line.pop().unwrap();
            row.resize(cols, fill);
            // After the text, the fill (as a rebuilt row would have it).
            if row.cells()[n..].iter().any(|c| *c != fill) {
                row.cells_mut()[n..].fill(fill);
            }
            out.push(row);
        } else {
            wrap_line(&line, first, cols, points, &mut moved, &mut out, ids);
            line.clear();
        }
        first = i + 1;
    }
    if !line.is_empty() {
        // The last row was wrapped (nothing after it): a line all the same.
        wrap_line(&line, first, cols, points, &mut moved, &mut out, ids);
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
fn fits(row: &Row, cols: usize) -> Option<(usize, Cell)> {
    let cells = row.cells();
    let n = cells.iter().rposition(|c| !blank(c)).map_or(0, |i| i + 1);
    if n > cols {
        return None;
    }
    Some((n, cells.last().filter(|c| blank(c)).map_or(Cell::DEFAULT, |c| Cell::blank(c.bg))))
}

/// One logical line: `line` are its rows, the first being row `first` of
/// the input.
fn wrap_line(
    line: &[Row],
    first: usize,
    cols: usize,
    points: &[Point],
    moved: &mut [Point],
    out: &mut Vec<Row>,
    ids: &mut u64,
) {
    // The line's cells: (row in `line`, cell), and where each row starts.
    let mut cells: Vec<(usize, Cell)> = Vec::new();
    let mut starts = Vec::with_capacity(line.len());
    let mut fill = Cell::DEFAULT;
    for (k, row) in line.iter().enumerate() {
        starts.push(cells.len());
        let mut n = row.len();
        if k + 1 < line.len() {
            if n > 0 && row.cell(n - 1).attrs.has(Attrs::WRAP_PAD) {
                n -= 1;
            }
        } else {
            n = row.cells().iter().rposition(|c| !blank(c)).map_or(0, |i| i + 1);
            if let Some(last) = row.cells().last().filter(|c| blank(c)) {
                fill = Cell::blank(last.bg);
            }
        }
        // The padding mark belongs to the old layout: a marked cell moved
        // inside a row (DCH) is text now, and the new layout marks its own.
        let unmarked = |c: Cell| Cell { attrs: Attrs(c.attrs.0 & !Attrs::WRAP_PAD), ..c };
        cells.extend(row.cells()[..n].iter().map(|&c| (k, unmarked(c))));
    }
    let len = cells.len();
    // Offsets of the points on this line.
    let offsets: Vec<(usize, usize)> = points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.row >= first && p.row < first + line.len())
        .map(|(i, p)| (i, starts[p.row - first] + p.col + p.pending as usize))
        .collect();

    // Marks (OSC 133) go to the new row where their old row's text starts.
    let marks: Vec<(usize, u8)> =
        line.iter().enumerate().filter(|(_, r)| r.marks().0 != 0).map(|(k, r)| (starts[k], r.marks().0)).collect();

    let mut row = Row::new(cols, Cell::DEFAULT, next_id(ids));
    let mut col = 0;
    let mut i = 0;
    // The next mark to place: they are in order of `at` (a pass over all
    // of them per cell made one long line with a mark on each row
    // quadratic: seconds to resize).
    let mut next_mark = 0;
    while i < len {
        let (k, mut cell) = cells[i];
        let src = &line[k];
        let pair = cell.is_wide() && cells.get(i + 1).is_some_and(|(_, c)| c.is_spacer());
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
        if col + w > cols {
            if col < cols {
                // The cell left over is padding.
                let pad = Cell { attrs: Attrs(Attrs::WRAP_PAD), ..Cell::DEFAULT };
                row.put_from(cols - 1, src, pad);
            }
            row.set_wrapped(true);
            out.push(core::mem::replace(&mut row, Row::new(cols, Cell::DEFAULT, next_id(ids))));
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
            let (k2, spacer) = cells[i + 1];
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
    }
    let here = out.len();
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
    out.push(row);
}
