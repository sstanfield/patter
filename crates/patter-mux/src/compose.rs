//! What pitter draws itself into a client's frame (the panes are copied in
//! by the server): the dividers, the status row, and the part of a bigger
//! terminal the session does not cover.

use patter_render_vt::{Frame, VCell};
use patter_vt::{Attrs, Color};

use crate::layout::{Placed, Rect, Split};

/// A divider next to the active pane.
pub const ACTIVE: Color = Color::indexed(2);
/// The status row's colors.
pub const STATUS_FG: Color = Color::indexed(0);
/// See [`STATUS_FG`].
pub const STATUS_BG: Color = Color::indexed(2);

/// One window in the status row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowLabel {
    /// Its number.
    pub index: u32,
    /// Its name.
    pub name: String,
    /// The current window.
    pub current: bool,
    /// The window current before.
    pub last: bool,
    /// Its active pane is zoomed.
    pub zoomed: bool,
}

/// What the status row shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The session's name.
    pub session: String,
    /// The windows.
    pub windows: Vec<WindowLabel>,
    /// At the right end: a message, or the keys of a binding begun.
    pub right: String,
}

/// A match of the find prompt: foreground and background.
pub const MATCH: (Color, Color) = (Color::indexed(0), Color::indexed(3));
/// The current match.
pub const MATCH_CURRENT: (Color, Color) = (Color::indexed(15), Color::indexed(1));

/// Names are cut to this many columns in the status row.
const NAME_MAX: usize = 24;

fn cut(s: &str, max: usize) -> String {
    let mut w = 0;
    let mut out = String::new();
    for ch in s.chars().filter(|c| !c.is_control()) {
        let cw = patter_unicode::width(ch).cells(false) as usize;
        if w + cw > max {
            out.push('…');
            break;
        }
        w += cw;
        out.push(ch);
    }
    out
}

/// Draws the status row on `row`; returns where each window's label is
/// (first column, end column, window number) for clicks.
pub fn draw_status(frame: &mut Frame, row: usize, s: &Status) -> Vec<(u16, u16, u32)> {
    let cols = frame.cols();
    let style = VCell::styled(' ', STATUS_FG, STATUS_BG, 0);
    frame.fill((0, row), (cols, 1), &style);
    let right = cut(&s.right, cols / 2);
    let right_w: usize = right.chars().map(|c| patter_unicode::width(c).cells(false) as usize).sum();
    let room = cols.saturating_sub(if right_w > 0 { right_w + 1 } else { 0 });
    let mut x = frame.put_str(0, row, &format!("[{}] ", cut(&s.session, NAME_MAX)), &style, room);
    let mut spans = Vec::new();
    for w in &s.windows {
        let flag = match (w.current, w.last) {
            (true, _) => "*",
            (false, true) => "-",
            _ => "",
        };
        let z = if w.zoomed { "Z" } else { "" };
        let label = format!("{}:{}{flag}{z}", w.index, cut(&w.name, NAME_MAX));
        let st = if w.current { VCell { attrs: Attrs::BOLD, ..style.clone() } } else { style.clone() };
        let start = x;
        x += frame.put_str(x, row, &label, &st, room.saturating_sub(x));
        spans.push((start as u16, x as u16, w.index));
        x += frame.put_str(x, row, " ", &style, room.saturating_sub(x));
    }
    if right_w > 0 {
        frame.put_str(cols - right_w, row, &right, &style, right_w);
    }
    spans
}

/// Draws a prompt on `row` in the status row's colors: `label`, then
/// `text` (its end, if it is too long), `right` at the right end. Returns
/// the column after the text, for the cursor.
pub fn draw_prompt(frame: &mut Frame, row: usize, label: &str, text: &str, right: &str) -> usize {
    let cols = frame.cols();
    let style = VCell::styled(' ', STATUS_FG, STATUS_BG, 0);
    frame.fill((0, row), (cols, 1), &style);
    let right = cut(right, cols / 3);
    let right_w: usize = right.chars().map(|c| patter_unicode::width(c).cells(false) as usize).sum();
    let room = cols.saturating_sub(if right_w > 0 { right_w + 1 } else { 0 }).saturating_sub(1);
    let x = frame.put_str(0, row, label, &style, room);
    // The end of the text, with room for the cursor after it.
    let width = |s: &str| s.chars().map(|c| patter_unicode::width(c).cells(false) as usize).sum::<usize>();
    let mut shown = text;
    while width(shown) > room.saturating_sub(x) {
        let mut cs = shown.chars();
        cs.next();
        shown = cs.as_str();
    }
    let x = x + frame.put_str(x, row, shown, &style, room.saturating_sub(x));
    if right_w > 0 {
        frame.put_str(cols - right_w, row, &right, &style, right_w);
    }
    x.min(cols.saturating_sub(1))
}

/// Draws the dividers of `placed`; those along the active pane's edges in
/// [`ACTIVE`]. Where dividers meet, the line joins them (`┼`, `├`, `┬` ...).
pub fn draw_dividers(frame: &mut Frame, placed: &Placed, active: Option<Rect>) {
    let (cols, rows) = (frame.cols(), frame.rows());
    let mut on = vec![false; cols * rows];
    for d in &placed.dividers {
        each(d.rect, cols, rows, |x, y| on[y * cols + x] = true);
    }
    let at = |x: isize, y: isize| {
        x >= 0 && y >= 0 && (x as usize) < cols && (y as usize) < rows && on[y as usize * cols + x as usize]
    };
    let near = |x: usize, y: usize| {
        active.is_some_and(|r| {
            let (x, y) = (x as i32, y as i32);
            x >= r.x as i32 - 1 && x <= (r.x + r.w) as i32 && y >= r.y as i32 - 1 && y <= (r.y + r.h) as i32
        })
    };
    for d in &placed.dividers {
        each(d.rect, cols, rows, |x, y| {
            let (xi, yi) = (x as isize, y as isize);
            let (u, dn, l, r) = (at(xi, yi - 1), at(xi, yi + 1), at(xi - 1, yi), at(xi + 1, yi));
            let ch = match (u, dn, l, r) {
                (true, true, true, true) => '┼',
                (true, true, true, false) => '┤',
                (true, true, false, true) => '├',
                (false, true, true, true) => '┬',
                (true, false, true, true) => '┴',
                (false, true, false, true) => '┌',
                (false, true, true, false) => '┐',
                (true, false, false, true) => '└',
                (true, false, true, false) => '┘',
                (true, _, false, false) | (_, true, false, false) => '│',
                (false, false, true, _) | (false, false, _, true) => '─',
                (false, false, false, false) if d.split == Split::Right => '│',
                (false, false, false, false) => '─',
            };
            let fg = if near(x, y) { ACTIVE } else { Color::DEFAULT };
            *frame.cell_mut(x, y) = VCell::styled(ch, fg, Color::DEFAULT, 0);
        });
    }
}

fn each(r: Rect, cols: usize, rows: usize, mut f: impl FnMut(usize, usize)) {
    for y in r.y as usize..((r.y + r.h) as usize).min(rows) {
        for x in r.x as usize..((r.x + r.w) as usize).min(cols) {
            f(x, y);
        }
    }
}

/// Marks the cells of `region` (a client's rows for windows) that the
/// session's window `area` does not cover: the client is bigger than the
/// one the session is sized for.
pub fn draw_outside(frame: &mut Frame, region: Rect, area: Rect) {
    let dot = VCell::styled('.', Color::indexed(8), Color::DEFAULT, 0);
    each(region, frame.cols(), frame.rows(), |x, y| {
        if !area.contains(x as u16, y as u16) {
            *frame.cell_mut(x, y) = dot.clone();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Layout;
    use patter_render_vt::Text;

    fn text(f: &Frame) -> Vec<String> {
        (0..f.rows())
            .map(|r| {
                f.row(r)
                    .iter()
                    .filter(|c| !c.spacer)
                    .map(|c| match &c.text {
                        Text::Empty => ' ',
                        Text::Char(ch) => *ch,
                        Text::Cluster(s) => s.chars().next().unwrap_or(' '),
                    })
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn dividers_join() {
        // 1 | 2 over 3, and 4 below everything.
        let mut l = Layout::new(1);
        l.split(1, Split::Down, 4);
        l.split(1, Split::Right, 2);
        l.split(2, Split::Down, 3);
        let mut f = Frame::new(11, 7);
        let p = l.layout(Rect { x: 0, y: 0, w: 11, h: 7 });
        draw_dividers(&mut f, &p, p.rect(3));
        assert_eq!(
            text(&f),
            ["     │     ", "     ├─────", "     │     ", "─────┴─────", "           ", "           ", "           ",]
        );
        // Pane 3 (right, middle) is active: the dividers around it are
        // colored, the far ones not.
        let fg = |x, y| f.cell(x, y).fg;
        assert_eq!(fg(5, 2), ACTIVE);
        assert_eq!(fg(8, 1), ACTIVE);
        assert_eq!(fg(8, 3), ACTIVE);
        assert_eq!(fg(5, 0), Color::DEFAULT);
        assert_eq!(fg(1, 3), Color::DEFAULT);
    }

    #[test]
    fn status_row_and_outside() {
        let mut f = Frame::new(40, 4);
        let s = Status {
            session: "work".into(),
            windows: vec![
                WindowLabel { index: 1, name: "zsh".into(), current: false, last: true, zoomed: false },
                WindowLabel { index: 2, name: "vim".into(), current: true, last: false, zoomed: true },
            ],
            right: "ctrl+a".into(),
        };
        let spans = draw_status(&mut f, 3, &s);
        draw_outside(&mut f, Rect { x: 0, y: 0, w: 40, h: 3 }, Rect { x: 0, y: 0, w: 36, h: 2 });
        assert_eq!(
            text(&f),
            [
                "                                    ....",
                "                                    ....",
                "........................................",
                "[work] 1:zsh- 2:vim*Z             ctrl+a",
            ]
        );
        assert_eq!(spans, vec![(7, 13, 1), (14, 21, 2)]);
        assert_eq!(f.cell(14, 3).attrs, Attrs::BOLD, "the current window");
        assert_eq!(f.cell(0, 3).bg, STATUS_BG);
        // Too narrow: cut, never past the edge.
        let mut f = Frame::new(12, 1);
        draw_status(&mut f, 0, &Status { session: "a-long-session-name".into(), ..s });
        assert_eq!(text(&f), ["[a-lo ctrl+a"]);
    }
}
