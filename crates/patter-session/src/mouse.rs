//! Mouse gestures (`PLAN.md` 10.2, 10.4): click counting and what a press
//! does. Pure, so it is unit tested; the window (patter) or the server
//! (pitter) applies the decisions, in pixels or in cells.

use std::time::{Duration, Instant};

use patter_keys::{Mods, MouseButton};
use patter_vt::SelectionKind;
use patter_vt::input::Mods as VtMods;

/// Presses this close together on the same cell count as a double or triple
/// click.
pub const MULTI_CLICK: Duration = Duration::from_millis(400);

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
