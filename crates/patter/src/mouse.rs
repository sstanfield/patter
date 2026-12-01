//! Mouse gestures (`PLAN.md` 10.2, 10.4): where the pointer is in the grid,
//! click counting, and what a press does. Pure, so it is unit tested;
//! `app.rs` applies the decisions.

use std::time::{Duration, Instant};

use patter_platform::{Mods, MouseButton};
use patter_render::{CellMetrics, Insets};
use patter_vt::SelectionKind;
use patter_vt::input::Mods as VtMods;

/// Presses this close together on the same cell count as a double or triple
/// click.
pub const MULTI_CLICK: Duration = Duration::from_millis(400);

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

/// Counts clicks: a press within [`MULTI_CLICK`] of the last one, on the
/// same cell, continues the count (1, 2, 3, then 1 again).
#[derive(Debug, Default)]
pub struct Clicks {
    last: Option<(Instant, (usize, usize), u8)>,
}

impl Clicks {
    /// A left press at `cell` (absolute line, column); returns the count.
    pub fn press(&mut self, now: Instant, cell: (usize, usize)) -> u8 {
        let n = match self.last {
            Some((t, c, n)) if c == cell && now.duration_since(t) <= MULTI_CLICK && n < 3 => n + 1,
            _ => 1,
        };
        self.last = Some((now, cell, n));
        n
    }
}

/// What a button press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Report it to the program (it asked for the mouse).
    Report,
    /// Start a selection.
    Select(SelectionKind),
    /// Move the end of the selection here.
    Extend,
    /// Paste the primary selection.
    PastePrimary,
    /// Nothing (the right button: the context menu comes with M6).
    Nothing,
}

/// The decision for a press of `button` (the `clicks`-th in a row) with
/// `mods` held, when the program does (`reporting`) or does not want the
/// mouse. Shift takes the mouse back from the program (`PLAN.md` 10.4).
pub fn press(button: MouseButton, clicks: u8, mods: Mods, reporting: bool, has_selection: bool) -> Press {
    // Side buttons (back, forward) have no meaning here, and xterm's
    // encodings have no code for them that programs expect.
    if button == MouseButton::Other {
        return Press::Nothing;
    }
    if reporting && !mods.shift {
        return Press::Report;
    }
    match button {
        MouseButton::Left if mods.shift && has_selection && !reporting => Press::Extend,
        MouseButton::Left => Press::Select(match clicks {
            1 if mods.alt => SelectionKind::Block,
            1 => SelectionKind::Cells,
            2 => SelectionKind::Words,
            _ => SelectionKind::Lines,
        }),
        MouseButton::Middle => Press::PastePrimary,
        _ => Press::Nothing,
    }
}

/// The modifiers a mouse report carries (Shift is never one when it took
/// the mouse back).
pub fn vt_mods(m: Mods) -> VtMods {
    let mut v = VtMods::NONE;
    if m.shift {
        v = v | VtMods::SHIFT;
    }
    if m.alt {
        v = v | VtMods::ALT;
    }
    if m.ctrl {
        v = v | VtMods::CTRL;
    }
    v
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

    #[test]
    fn click_counting() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut c = Clicks::default();
        assert_eq!(c.press(t, (5, 3)), 1);
        assert_eq!(c.press(t + ms(200), (5, 3)), 2);
        assert_eq!(c.press(t + ms(400), (5, 3)), 3);
        assert_eq!(c.press(t + ms(500), (5, 3)), 1, "after three, a new count");
        assert_eq!(c.press(t + ms(600), (5, 4)), 1, "another cell");
        assert_eq!(c.press(t + ms(1200), (5, 4)), 1, "too slow");
    }

    #[test]
    fn press_decisions() {
        let none = Mods::default();
        let shift = Mods { shift: true, ..none };
        let alt = Mods { alt: true, ..none };
        use MouseButton::*;
        assert_eq!(press(Left, 1, none, false, false), Press::Select(SelectionKind::Cells));
        assert_eq!(press(Left, 2, none, false, false), Press::Select(SelectionKind::Words));
        assert_eq!(press(Left, 3, none, false, false), Press::Select(SelectionKind::Lines));
        assert_eq!(press(Left, 1, alt, false, false), Press::Select(SelectionKind::Block));
        assert_eq!(press(Left, 1, shift, false, true), Press::Extend);
        assert_eq!(press(Left, 1, shift, false, false), Press::Select(SelectionKind::Cells));
        assert_eq!(press(Middle, 1, none, false, false), Press::PastePrimary);
        assert_eq!(press(Right, 1, none, false, false), Press::Nothing);
        // The program wants the mouse: it gets it, unless Shift is held.
        assert_eq!(press(Left, 1, none, true, true), Press::Report);
        assert_eq!(press(Middle, 1, alt, true, false), Press::Report);
        assert_eq!(press(Left, 1, shift, true, true), Press::Select(SelectionKind::Cells));
        assert_eq!(press(Middle, 1, shift, true, false), Press::PastePrimary);
        // Side buttons do nothing, reported or not (they once sent a
        // motion-less "button 3" report).
        assert_eq!(press(Other, 1, none, true, false), Press::Nothing);
        assert_eq!(press(Other, 1, none, false, false), Press::Nothing);
    }
}
