//! Where the pointer is in the grid, in pixels (`PLAN.md` 10.2). What the
//! mouse then does (clicks, drags, the selection, reports to the program)
//! is `patter_session::gestures`' (pitter's too); `app.rs` feeds it.

use patter_render::{CellMetrics, Insets};

/// The pointer in grid terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridPos {
    /// The view row under the pointer, clamped to the grid.
    pub row: usize,
    /// The cell under the pointer, clamped to the grid.
    pub col: usize,
    /// The cell boundary nearest the pointer (0 to `cols`): selections by
    /// cell start and end between cells.
    pub boundary: usize,
    /// Pixels inside the grid, for SGR-pixel mouse reports (1016).
    pub px: u32,
    /// See `px`.
    pub py: u32,
    /// Rows the pointer is above (negative) or below (positive) the grid:
    /// dragging there scrolls.
    pub outside: i32,
}

/// Where framebuffer point `(x, y)` falls in a grid of `grid` cells drawn
/// with `pad` and metrics `m`.
pub fn grid_pos(x: f32, y: f32, pad: Insets, m: CellMetrics, grid: (u16, u16)) -> GridPos {
    let (w, h) = (m.width.max(1) as f32, m.height.max(1) as f32);
    let (cols, rows) = (grid.0.max(1) as usize, grid.1.max(1) as usize);
    let gx = x - pad.left as f32;
    let gy = y - pad.top as f32;
    let col_f = (gx / w).max(0.0);
    let col = (col_f as usize).min(cols - 1);
    let boundary = (col_f.round() as usize).min(cols);
    let row = ((gy / h).max(0.0) as usize).min(rows - 1);
    let outside = if gy < 0.0 {
        -((-gy / h).floor() as i32 + 1)
    } else if gy >= rows as f32 * h {
        ((gy - rows as f32 * h) / h).floor() as i32 + 1
    } else {
        0
    };
    let px = (gx.max(0.0) as u32).min(cols as u32 * m.width.max(1) - 1);
    let py = (gy.max(0.0) as u32).min(rows as u32 * m.height.max(1) - 1);
    GridPos { row, col, boundary, px, py, outside }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> CellMetrics {
        CellMetrics {
            width: 10,
            height: 20,
            baseline: 16,
            underline_y: 18,
            underline_thickness: 1,
            strike_y: 10,
            strike_thickness: 1,
        }
    }

    #[test]
    fn positions() {
        let (pad, m, grid) = (Insets::all(5), metrics(), (8, 4));
        let p = grid_pos(5.0 + 23.0, 5.0 + 45.0, pad, m, grid);
        assert_eq!((p.row, p.col, p.boundary, p.outside), (2, 2, 2, 0));
        // Right half of a cell: the boundary after it.
        assert_eq!(grid_pos(5.0 + 27.0, 10.0, pad, m, grid).boundary, 3);
        // In the padding and beyond: clamped, and how far outside.
        let p = grid_pos(0.0, 0.0, pad, m, grid);
        assert_eq!((p.row, p.col, p.boundary, p.outside), (0, 0, 0, -1));
        let p = grid_pos(500.0, 5.0 + 80.0 + 25.0, pad, m, grid);
        assert_eq!((p.row, p.col, p.boundary, p.outside), (3, 7, 8, 2));
        assert_eq!((p.px, p.py), (79, 79));
    }
}
