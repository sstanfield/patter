//! What the mouse does in a terminal (`PLAN.md` 10.2, 10.4), as a state
//! machine fed with cells: presses, drags, releases and motion become
//! reports to the program, a selection, a paste of the primary selection.
//! patter feeds it from pixels (a pointer between two cells says which
//! boundary is nearer); pitter from the cells its terminal reports (the
//! boundary then follows the drag's direction). Each acts on the
//! [`Outcome`]: bytes for the program, a selection to copy, a redraw, a
//! timer for scrolling while the drag is beyond an edge.

use std::time::{Duration, Instant};

use patter_keys::{Mods, MouseButton};
use patter_vt::input::{MouseButton as VtButton, MouseEvent, MouseEventKind, encode_mouse};
use patter_vt::{Anchor, MouseEncoding, MouseTracking, ScrollDelta, Selection, SelectionKind, Terminal};

use crate::mouse::{Clicks, Press, press, vt_mods};

/// How often a drag beyond the top or bottom edge scrolls.
pub const AUTOSCROLL: Duration = Duration::from_millis(50);

/// Where the pointer is, in the terminal's cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    /// The view row, clamped to the grid.
    pub row: usize,
    /// The cell, clamped to the grid.
    pub col: usize,
    /// The cell boundary nearest the pointer (0 to `cols`), when the
    /// pointer is known finer than a cell; `None`: from the drag's
    /// direction (the cell under the pointer is included).
    pub boundary: Option<usize>,
    /// Pixels inside the grid, for SGR-pixel reports (1016).
    pub px: u32,
    /// See `px`.
    pub py: u32,
    /// Rows the pointer is above (negative) or below (positive) the grid.
    pub outside: i32,
}

impl Pointer {
    /// The pointer on a cell (no finer position, inside the grid).
    pub fn cell(row: usize, col: usize) -> Pointer {
        Pointer { row, col, ..Pointer::default() }
    }
}

/// What an event asks of whoever feeds the gestures.
#[derive(Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct Outcome {
    /// Bytes for the program (a mouse report).
    pub to_program: Vec<u8>,
    /// Paste the primary selection.
    pub paste_primary: bool,
    /// A selection was made (a drag ended): copy it to the primary
    /// selection (and to the clipboard with `copy_on_select`).
    pub selected: bool,
    /// What is shown changed.
    pub redraw: bool,
    /// A drag is beyond an edge: call [`Gestures::autoscroll`] again after
    /// [`AUTOSCROLL`].
    pub autoscroll: bool,
}

/// The mouse state of one terminal.
#[derive(Debug, Default)]
pub struct Gestures {
    selection: Option<Selection>,
    /// A drag is extending the selection.
    selecting: bool,
    clicks: Clicks,
    /// Buttons whose press the program got (their releases are reported
    /// too; motion carries the first).
    reported: Vec<VtButton>,
    /// Where motion was last reported: once per cell (or pixel, 1016).
    last_motion: Option<(u32, u32)>,
    /// The cell a selection by cells began on, when the pointer is known by
    /// cells only: the selection always includes it.
    pressed: Option<Anchor>,
}

impl Gestures {
    /// A button went down at `p`.
    pub fn press(&mut self, term: &Terminal, button: MouseButton, p: Pointer, mods: Mods, now: Instant) -> Outcome {
        let mut out = Outcome::default();
        let reporting = term.modes().mouse != MouseTracking::None;
        let line = term.view_top() + p.row;
        let clicks = if button == MouseButton::Left { self.clicks.press(now, (line, p.col)) } else { 1 };
        // With XTSHIFTESCAPE the program has Shift too: it no longer takes
        // the mouse back (the report still carries it).
        let policy = if reporting && term.modes().shift_escape { Mods { shift: false, ..mods } } else { mods };
        match press(button, clicks, policy, reporting, self.selection.is_some()) {
            Press::Report => {
                let b = vt_button(button);
                if !self.reported.contains(&b) {
                    self.reported.push(b);
                }
                self.last_motion = Some(motion_key(term, p));
                report(term, MouseEventKind::Press, b, p, mods, &mut out.to_program);
            }
            Press::Select(kind) => {
                let at = p.boundary.unwrap_or(p.col);
                self.selection = anchor(term, p, kind, at).map(|a| Selection::new(kind, a));
                self.pressed = self.selection.as_ref().filter(|_| p.boundary.is_none()).map(Selection::start);
                self.selecting = self.selection.is_some();
                out.redraw = true;
            }
            Press::Extend => {
                if self.selection.is_some() {
                    self.extend(term, p);
                    self.selecting = true;
                }
                out.redraw = true;
            }
            Press::PastePrimary => out.paste_primary = true,
            Press::Nothing => {}
        }
        out
    }

    /// A button came up at `p`.
    pub fn release(&mut self, term: &Terminal, button: MouseButton, p: Pointer, mods: Mods) -> Outcome {
        let mut out = Outcome::default();
        let b = vt_button(button);
        if let Some(i) = self.reported.iter().position(|r| *r == b) {
            self.reported.remove(i);
            report(term, MouseEventKind::Release, b, p, mods, &mut out.to_program);
        }
        if self.selecting && button == MouseButton::Left {
            self.selecting = false;
            out.selected = true;
        }
        out
    }

    /// The pointer moved to `p` (with or without a button down).
    pub fn motion(&mut self, term: &Terminal, p: Pointer, mods: Mods) -> Outcome {
        let mut out = Outcome::default();
        if self.selecting {
            out.redraw = self.extend(term, p);
            out.autoscroll = p.outside != 0;
            return out;
        }
        let key = motion_key(term, p);
        let reporting = term.modes().mouse != MouseTracking::None;
        let shift_takes = mods.shift && !term.modes().shift_escape;
        if reporting && self.last_motion != Some(key) && (!self.reported.is_empty() || !shift_takes) {
            self.last_motion = Some(key);
            let b = self.reported.first().copied().unwrap_or(VtButton::None);
            report(term, MouseEventKind::Motion, b, p, mods, &mut out.to_program);
        }
        out
    }

    /// A drag beyond an edge, [`AUTOSCROLL`] after the last step: scrolls
    /// the view (more lines the further away, at most 10) and extends the
    /// selection to the pointer, now at `p`. `autoscroll` in the outcome:
    /// keep going.
    pub fn autoscroll(&mut self, term: &mut Terminal, p: Pointer) -> Outcome {
        let mut out = Outcome::default();
        if !self.selecting || p.outside == 0 {
            return out;
        }
        let before = term.display_offset();
        term.scroll_display(ScrollDelta::Lines((-p.outside).clamp(-10, 10) as isize));
        out.redraw = term.display_offset() != before;
        out.redraw |= self.extend(term, p);
        out.autoscroll = true;
        out
    }

    /// The drag ends without its release (the window lost the focus): true
    /// if a selection was being made (copy it, as on a release).
    pub fn end_drag(&mut self) -> bool {
        std::mem::take(&mut self.selecting)
    }

    /// A drag is selecting.
    pub fn selecting(&self) -> bool {
        self.selecting
    }

    /// The selection.
    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    /// No selection; true if there was one.
    pub fn clear(&mut self) -> bool {
        self.selecting = false;
        self.pressed = None;
        self.selection.take().is_some()
    }

    /// Selects `s` (made with keys: pitter's copy mode).
    pub fn set_selection(&mut self, s: Selection) {
        self.selection = Some(s);
        self.selecting = false;
        // Not the mouse's: a Shift+click extends it from its own start,
        // not from the cell of a press before it.
        self.pressed = None;
    }

    /// Selects every line, scrollback included; false if there are none.
    pub fn select_all(&mut self, term: &Terminal) -> bool {
        let last = term.line_count().saturating_sub(1);
        let (Some(first), Some(end)) = (term.line(0), term.line(last)) else { return false };
        let mut s = Selection::new(SelectionKind::Cells, Anchor { row: first.id(), col: 0 });
        s.extend(Anchor { row: end.id(), col: term.size().cols as usize });
        self.selection = Some(s);
        self.selecting = false;
        self.pressed = None;
        true
    }

    /// The selected text (`separators`: what ends a word).
    pub fn text(&self, term: &Terminal, separators: &str) -> String {
        self.selection.as_ref().map_or_else(String::new, |s| s.text(term, separators))
    }

    /// The selection's cells in the view, as (view row, first column, end
    /// column). A selection whose rows changed or went away is dropped here
    /// (`PLAN.md` 10.4), and a drag making it ends.
    pub fn spans(&mut self, term: &Terminal, separators: &str) -> Vec<(usize, usize, usize)> {
        let Some(s) = &mut self.selection else { return Vec::new() };
        if !s.still_valid(term, separators) {
            self.clear();
            return Vec::new();
        }
        let Some(r) = s.resolve(term, separators) else { return Vec::new() };
        let (cols, rows) = (term.size().cols as usize, term.size().rows as usize);
        let top = term.view_top();
        (0..rows).filter_map(|v| r.columns(top + v, cols).map(|(c0, c1)| (v, c0, c1))).collect()
    }

    /// Moves the selection's end to `p`; true if it moved.
    fn extend(&mut self, term: &Terminal, p: Pointer) -> bool {
        let Some(s) = &self.selection else { return false };
        let kind = s.kind();
        let by_cells = matches!(kind, SelectionKind::Cells | SelectionKind::Block);
        if let (None, Some(pressed), true) = (p.boundary, self.pressed, by_cells) {
            // Known by the cell only: the cells pressed and under the pointer
            // are both in, whichever way the drag goes.
            let Some(line) = term.find_row(pressed.row) else { return false };
            let here = (term.view_top() + p.row, p.col);
            // (A rectangle's columns do not follow its rows: the smaller
            // column to the larger, whichever corner was pressed.)
            let (from, to) = if kind == SelectionKind::Block {
                (pressed.col.min(p.col), pressed.col.max(p.col) + 1)
            } else if here >= (line, pressed.col) {
                (pressed.col, p.col + 1)
            } else {
                (pressed.col + 1, p.col)
            };
            let Some(end) = anchor(term, p, kind, to) else { return false };
            if s.start().col == from && s.end() == end {
                return false;
            }
            let mut s = Selection::new(kind, Anchor { col: from, ..pressed });
            s.extend(end);
            self.selection = Some(s);
            return true;
        }
        // Known by the cell only, and no press to go from (a selection made
        // with keys, extended with Shift+click): the cell under the pointer
        // is in when it is at or after the selection's start.
        let after = by_cells
            && term.find_row(s.start().row).is_some_and(|l| (term.view_top() + p.row, p.col) >= (l, s.start().col));
        let at = p.boundary.unwrap_or(p.col + usize::from(after));
        match (anchor(term, p, kind, at), &mut self.selection) {
            (Some(a), Some(s)) => s.extend(a),
            _ => false,
        }
    }
}

/// An anchor for a selection of `kind` at `p`: `boundary` for cells and
/// blocks, the cell for words and lines.
fn anchor(term: &Terminal, p: Pointer, kind: SelectionKind, boundary: usize) -> Option<Anchor> {
    let row = term.line(term.view_top() + p.row)?.id();
    let col = match kind {
        SelectionKind::Cells | SelectionKind::Block => boundary,
        SelectionKind::Words | SelectionKind::Lines => p.col,
    };
    Some(Anchor { row, col })
}

/// Motion is reported once per cell, or per pixel when the program asked
/// for pixel coordinates (1016).
fn motion_key(term: &Terminal, p: Pointer) -> (u32, u32) {
    if term.modes().mouse_encoding == MouseEncoding::SgrPixels { (p.px, p.py) } else { (p.col as u32, p.row as u32) }
}

fn report(term: &Terminal, kind: MouseEventKind, button: VtButton, p: Pointer, mods: Mods, out: &mut Vec<u8>) {
    let ev = MouseEvent { kind, button, col: p.col as u16, row: p.row as u16, px: p.px, py: p.py, mods: vt_mods(mods) };
    encode_mouse(ev, term.modes(), out);
}

/// The core's button for a platform button.
pub fn vt_button(b: MouseButton) -> VtButton {
    match b {
        MouseButton::Left => VtButton::Left,
        MouseButton::Middle => VtButton::Middle,
        MouseButton::Right => VtButton::Right,
        MouseButton::Other => VtButton::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use patter_vt::{DEFAULT_WORD_SEPARATORS as SEP, GridSize, NoHost, TermOptions};

    fn term(text: &str) -> Terminal {
        let opts = TermOptions { scrollback_lines: 100, ..TermOptions::default() };
        let mut t = Terminal::new(GridSize::new(20, 4), opts);
        t.advance(text.as_bytes(), &mut NoHost);
        t
    }

    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, logo: false, left_alt: false, right_alt: false };

    /// A drag known by cells only: the cells under the press and the
    /// release are both in, whichever way it goes.
    #[test]
    fn drags_by_cells() {
        let t = term("hello world\r\nsecond line");
        let mut g = Gestures::default();
        let now = Instant::now();
        let left = MouseButton::Left;
        assert!(g.press(&t, left, Pointer::cell(0, 6), NONE, now).redraw);
        assert!(g.selecting());
        assert!(g.motion(&t, Pointer::cell(0, 10), NONE).redraw);
        let out = g.release(&t, left, Pointer::cell(0, 10), NONE);
        assert!(out.selected && !g.selecting());
        assert_eq!(g.text(&t, SEP), "world");
        // Backwards, across a line.
        let _ = g.press(&t, left, Pointer::cell(1, 5), NONE, now + Duration::from_secs(1));
        let _ = g.motion(&t, Pointer::cell(0, 6), NONE);
        let _ = g.release(&t, left, Pointer::cell(0, 6), NONE);
        assert_eq!(g.text(&t, SEP), "world\nsecond");
        assert_eq!(g.spans(&t, SEP), [(0, 6, 20), (1, 0, 6)]);
    }

    /// Double click: a word; triple: the line; Shift+click extends; a
    /// finer pointer (patter's pixels) uses its boundary.
    #[test]
    fn words_lines_and_extending() {
        let t = term("one two/three four");
        let mut g = Gestures::default();
        let now = Instant::now();
        let ms = Duration::from_millis;
        let left = MouseButton::Left;
        for i in 0..2 {
            let _ = g.press(&t, left, Pointer::cell(0, 6), NONE, now + ms(i * 100));
        }
        let _ = g.release(&t, left, Pointer::cell(0, 6), NONE);
        assert_eq!(g.text(&t, SEP), "two/three");
        let _ = g.press(&t, left, Pointer::cell(0, 6), NONE, now + ms(200));
        assert_eq!(g.text(&t, SEP), "one two/three four");
        let _ = g.release(&t, left, Pointer::cell(0, 6), NONE);
        // Cells by boundary, then Shift+click moves the end.
        let at = |col, boundary| Pointer { boundary: Some(boundary), ..Pointer::cell(0, col) };
        let _ = g.press(&t, left, at(0, 0), NONE, now + ms(2000));
        let _ = g.motion(&t, at(2, 2), NONE);
        let _ = g.release(&t, left, at(2, 2), NONE);
        assert_eq!(g.text(&t, SEP), "on");
        let shift = Mods { shift: true, ..NONE };
        let _ = g.press(&t, left, at(6, 7), shift, now + ms(4000));
        assert_eq!(g.text(&t, SEP), "one two");
        assert!(g.release(&t, left, at(6, 7), shift).selected);
    }

    /// A program that asked for the mouse gets presses, motion and
    /// releases in its cells; Shift takes the mouse back.
    #[test]
    fn reports_to_the_program() {
        let t = term("\x1b[?1002h\x1b[?1006hx");
        let mut g = Gestures::default();
        let now = Instant::now();
        let left = MouseButton::Left;
        let out = g.press(&t, left, Pointer::cell(1, 2), NONE, now);
        assert_eq!(out.to_program, b"\x1b[<0;3;2M");
        assert!(g.selection().is_none());
        assert_eq!(g.motion(&t, Pointer::cell(1, 2), NONE).to_program, b"", "the same cell");
        assert_eq!(g.motion(&t, Pointer::cell(1, 3), NONE).to_program, b"\x1b[<32;4;2M");
        assert_eq!(g.release(&t, left, Pointer::cell(1, 3), NONE).to_program, b"\x1b[<0;4;2m");
        let shift = Mods { shift: true, ..NONE };
        let out = g.press(&t, left, Pointer::cell(0, 0), shift, now + Duration::from_secs(1));
        assert!(out.to_program.is_empty() && g.selecting());
        assert!(g.press(&t, MouseButton::Middle, Pointer::cell(0, 0), shift, now).paste_primary);
    }

    /// XTSHIFTESCAPE: Shift no longer takes the mouse from a program that
    /// asked for it (pitter uses this to see Shift+drag, D-91); it is in the
    /// report instead.
    #[test]
    fn shift_escape_leaves_shift_to_the_program() {
        let t = term("\x1b[?1002h\x1b[?1006h\x1b[>1sx");
        let mut g = Gestures::default();
        let shift = Mods { shift: true, ..NONE };
        let out = g.press(&t, MouseButton::Left, Pointer::cell(0, 0), shift, Instant::now());
        assert_eq!(out.to_program, b"\x1b[<4;1;1M");
        assert!(g.selection().is_none());
        assert_eq!(g.motion(&t, Pointer::cell(0, 1), shift).to_program, b"\x1b[<36;2;1M");
        // Not reporting: Shift+click still extends a selection.
        let t = term("hello");
        let mut g = Gestures::default();
        let _ = g.press(&t, MouseButton::Left, Pointer::cell(0, 0), NONE, Instant::now());
        let _ = g.release(&t, MouseButton::Left, Pointer::cell(0, 0), NONE);
        let _ = g.press(&t, MouseButton::Left, Pointer::cell(0, 3), shift, Instant::now() + Duration::from_secs(1));
        assert_eq!(g.text(&t, SEP), "hell");
    }

    /// Dragging below the grid scrolls back to the live screen, line by
    /// line, and the selection follows; nothing to scroll: it stops.
    #[test]
    fn dragging_past_an_edge_scrolls() {
        let text: String = (0..10).map(|i| format!("line {i}\r\n")).collect();
        let mut t = term(&text);
        t.scroll_display(ScrollDelta::Lines(3));
        let mut g = Gestures::default();
        let left = MouseButton::Left;
        let _ = g.press(&t, left, Pointer::cell(0, 0), NONE, Instant::now());
        let below = Pointer { outside: 1, ..Pointer::cell(3, 4) };
        assert!(g.motion(&t, below, NONE).autoscroll);
        let out = g.autoscroll(&mut t, below);
        assert!(out.redraw && out.autoscroll);
        assert_eq!(t.display_offset(), 2);
        let _ = g.release(&t, left, below, NONE);
        assert!(g.text(&t, SEP).starts_with("line 4\nline 5\nline 6\nline 7\nline"), "{:?}", g.text(&t, SEP));
        assert_eq!(g.autoscroll(&mut t, below), Outcome::default(), "the drag ended");
    }

    /// Review (2026-12-02). A rectangle dragged by cells (Alt+drag in
    /// pitter) has the columns of the cell pressed and of the cell under
    /// the pointer, both included, whichever way it goes: down and to the
    /// left it lost both (the row order decided which end got the "+1",
    /// but a rectangle's columns do not follow its rows).
    #[test]
    fn rectangles_by_cells_include_both_corner_cells() {
        let t = term("0123456789\r\nabcdefghij\r\nABCDEFGHIJ");
        let alt = Mods { alt: true, ..NONE };
        let left = MouseButton::Left;
        let now = Instant::now();
        let drag = |from: (usize, usize), to: (usize, usize)| {
            let mut g = Gestures::default();
            let _ = g.press(&t, left, Pointer::cell(from.0, from.1), alt, now);
            let _ = g.motion(&t, Pointer::cell(to.0, to.1), alt);
            let _ = g.release(&t, left, Pointer::cell(to.0, to.1), alt);
            g.text(&t, SEP)
        };
        // Down and right, then the same rectangle from its other corners.
        assert_eq!(drag((0, 2), (2, 5)), "2345\ncdef\nCDEF");
        assert_eq!(drag((2, 5), (0, 2)), "2345\ncdef\nCDEF");
        assert_eq!(drag((0, 5), (2, 2)), "2345\ncdef\nCDEF", "down and left");
        assert_eq!(drag((2, 2), (0, 5)), "2345\ncdef\nCDEF", "up and right");
        // One column wide, dragged straight down.
        assert_eq!(drag((0, 4), (2, 4)), "4\ne\nE");
    }

    /// Review (2026-12-02). Shift+click extends the selection there is: one
    /// made by select all (or by copy mode's keys, `set_selection`) is not
    /// replaced by one that starts at the cell some earlier drag began on.
    #[test]
    fn shift_click_extends_the_selection_made_without_the_mouse() {
        let t = term("one\r\ntwo\r\nthree\r\nfour");
        let mut g = Gestures::default();
        let left = MouseButton::Left;
        let now = Instant::now();
        // An earlier drag on the last row: "ou".
        let _ = g.press(&t, left, Pointer::cell(3, 1), NONE, now);
        let _ = g.motion(&t, Pointer::cell(3, 2), NONE);
        let _ = g.release(&t, left, Pointer::cell(3, 2), NONE);
        assert_eq!(g.text(&t, SEP), "ou");
        // Copy mode selects the first row's "ne" with its keys.
        let row0 = t.line(0).unwrap().id();
        let mut s = Selection::new(SelectionKind::Cells, Anchor { row: row0, col: 1 });
        s.extend(Anchor { row: row0, col: 3 });
        g.set_selection(s);
        assert_eq!(g.text(&t, SEP), "ne");
        // Shift+click on the second row's 'w' moves its end there.
        let shift = Mods { shift: true, ..NONE };
        let _ = g.press(&t, left, Pointer::cell(1, 1), shift, now + Duration::from_secs(2));
        let _ = g.release(&t, left, Pointer::cell(1, 1), shift);
        assert_eq!(g.text(&t, SEP), "ne\ntw");
    }

    /// Review (2026-12-02). Events in orders a terminal can produce:
    /// releases without presses, presses on rows the grid no longer has,
    /// motion far outside. Nothing panics, nothing is reported that the
    /// program did not see go down.
    #[test]
    fn odd_orders_and_positions_are_harmless() {
        let mut t = term("\x1b[?1003h\x1b[?1006hx");
        let mut g = Gestures::default();
        let now = Instant::now();
        for b in [MouseButton::Left, MouseButton::Middle, MouseButton::Right, MouseButton::Other] {
            assert_eq!(g.release(&t, b, Pointer::cell(0, 0), NONE), Outcome::default(), "{b:?}");
        }
        // A press reported, the grid shrinks, the release still reaches
        // the program (once), at a cell of the new grid or not at all.
        assert_eq!(g.press(&t, MouseButton::Left, Pointer::cell(3, 19), NONE, now).to_program, b"\x1b[<0;20;4M");
        t.resize(GridSize::new(5, 2));
        let out = g.release(&t, MouseButton::Left, Pointer::cell(1, 4), NONE);
        assert_eq!(out.to_program, b"\x1b[<0;5;2m");
        assert_eq!(g.release(&t, MouseButton::Left, Pointer::cell(1, 4), NONE), Outcome::default());
        // Not reporting: a press beyond the grid selects nothing and does
        // not panic; nor does dragging or scrolling from there.
        let mut t = term("hello");
        let _ = g.press(&t, MouseButton::Left, Pointer::cell(900, 900), NONE, now + Duration::from_secs(1));
        let _ = g.motion(&t, Pointer { outside: i32::MAX, ..Pointer::cell(901, 0) }, NONE);
        let _ = g.autoscroll(&mut t, Pointer { outside: i32::MAX, ..Pointer::cell(3, 0) });
        let _ = g.release(&t, MouseButton::Left, Pointer::cell(900, 900), NONE);
        assert_eq!(g.text(&t, SEP), "");
        assert_eq!(g.spans(&t, SEP), []);
    }

    /// Select all takes the scrollback too; a selection whose row changes
    /// goes, and a drag making it ends.
    #[test]
    fn select_all_and_a_changed_row() {
        let mut t = term("a\r\nb\r\nc\r\nd\r\ne");
        let mut g = Gestures::default();
        assert!(g.select_all(&t));
        assert_eq!(g.text(&t, SEP), "a\nb\nc\nd\ne");
        assert_eq!(g.spans(&t, SEP).len(), 4, "every row in view");
        t.advance(b"\x1b[1;1Hz", &mut NoHost);
        assert_eq!(g.spans(&t, SEP), []);
        assert!(g.selection().is_none());
    }
}
