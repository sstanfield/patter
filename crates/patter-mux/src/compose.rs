//! What pitter draws itself into a client's frame (the panes are copied in
//! by the server): the dividers, the status row, and the part of a bigger
//! terminal the session does not cover.

use patter_render_vt::{Frame, VCell};
use patter_vt::{Attrs, Color};

use crate::layout::{Placed, Rect, Split};

/// A foreground and a background.
pub type Pair = (Color, Color);

/// The colors of what pitter draws, and the panes' own default colors
/// (`[colors]` in `pitter.conf`). `None`: as the entry it falls back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Colors {
    /// The status row (and what it falls back to: the windows' labels,
    /// messages, the find prompt).
    pub status: Pair,
    /// The windows' labels in the status row (else the status row's).
    pub window: (Option<Color>, Option<Color>),
    /// The current window's label (bold; else the windows').
    pub current_window: (Option<Color>, Option<Color>),
    /// Messages, and the find prompt (else the status row's).
    pub message: (Option<Color>, Option<Color>),
    /// Dividers.
    pub divider: Pair,
    /// Dividers along the active pane.
    pub active_divider: Pair,
    /// A selection; both `None`: reverse video.
    pub selection: (Option<Color>, Option<Color>),
    /// The find prompt's matches.
    pub find: Pair,
    /// Its current match.
    pub find_current: Pair,
    /// What a pane's default foreground and background are drawn in
    /// (`Color::DEFAULT`: the terminal's own).
    pub pane: Pair,
    /// The same for panes other than the active one (else `pane`).
    pub inactive_pane: (Option<Color>, Option<Color>),
    /// The menu, Help and About (else the panes' own).
    pub menu: (Option<Color>, Option<Color>),
    /// The menu's selected entry (else the status row's).
    pub menu_selected: (Option<Color>, Option<Color>),
    /// Their edges (else the active divider's).
    pub menu_border: (Option<Color>, Option<Color>),
}

impl Default for Colors {
    fn default() -> Colors {
        Colors {
            status: (Color::indexed(0), Color::indexed(2)),
            window: (None, None),
            current_window: (None, None),
            message: (None, None),
            divider: (Color::DEFAULT, Color::DEFAULT),
            active_divider: (Color::indexed(2), Color::DEFAULT),
            selection: (None, None),
            find: (Color::indexed(0), Color::indexed(3)),
            find_current: (Color::indexed(15), Color::indexed(1)),
            pane: (Color::DEFAULT, Color::DEFAULT),
            inactive_pane: (None, None),
            menu: (None, None),
            menu_selected: (None, None),
            menu_border: (None, None),
        }
    }
}

fn or(p: (Option<Color>, Option<Color>), base: Pair) -> Pair {
    (p.0.unwrap_or(base.0), p.1.unwrap_or(base.1))
}

impl Colors {
    /// The windows' labels.
    pub fn window(&self) -> Pair {
        or(self.window, self.status)
    }
    /// The current window's label.
    pub fn current_window(&self) -> Pair {
        or(self.current_window, self.window())
    }
    /// Messages and the find prompt.
    pub fn message(&self) -> Pair {
        or(self.message, self.status)
    }
    /// The menu, Help and About.
    pub fn menu(&self) -> Pair {
        or(self.menu, self.pane)
    }
    /// The menu's selected entry.
    pub fn menu_selected(&self) -> Pair {
        or(self.menu_selected, self.status)
    }
    /// The edges of the menu, Help and About (on the menu's background
    /// unless set).
    pub fn menu_border(&self) -> Pair {
        let (fg, _) = self.active_divider;
        or(self.menu_border, (fg, self.menu().1))
    }
    /// A pane's default colors: `active` or not.
    pub fn pane(&self, active: bool) -> Pair {
        if active { self.pane } else { or(self.inactive_pane, self.pane) }
    }
}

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
    /// `right` is a message (in the message colors).
    pub message: bool,
}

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

/// The shortest a window's name is cut to in a crowded status row.
const NAME_MIN: usize = 4;

/// Draws the status row on `row`; returns where each window's label is
/// (first column, end column, window number) for clicks.
pub fn draw_status(frame: &mut Frame, row: usize, s: &Status, colors: &Colors) -> Vec<(u16, u16, u32)> {
    let cols = frame.cols();
    let style = VCell::styled(' ', colors.status.0, colors.status.1, 0);
    let (wf, wb) = colors.window();
    let window = VCell::styled(' ', wf, wb, 0);
    let (cf, cb) = colors.current_window();
    let current = VCell::styled(' ', cf, cb, Attrs::BOLD);
    frame.fill((0, row), (cols, 1), &style);
    let width = |t: &str| t.chars().map(|c| patter_unicode::width(c).cells(false) as usize).sum::<usize>();
    let labels = |cap: usize| -> Vec<String> {
        let label = |w: &WindowLabel| {
            let flag = match (w.current, w.last) {
                (true, _) => "*",
                (false, true) => "-",
                _ => "",
            };
            let z = if w.zoomed { "Z" } else { "" };
            format!("{}:{}{flag}{z}", w.index, cut(&w.name, cap))
        };
        s.windows.iter().map(label).collect()
    };
    // The labels' cells with a blank between them.
    let span = |l: &[String]| l.iter().map(|t| width(t)).sum::<usize>() + l.len().saturating_sub(1);
    let session = format!("[{}] ", cut(&s.session, NAME_MAX));
    // The right end (a message, the keys of a sequence so far) gets the
    // room the windows leave, and half the row at least: a mistake in the
    // configuration is `file:line:col: what`, and cut to half a row with
    // room to spare it showed the file's name only.
    let left = width(&session) + span(&labels(NAME_MAX));
    let right = cut(&s.right, (cols / 2).max(cols.saturating_sub(left + 1)));
    let right_w = width(&right);
    let room = cols.saturating_sub(if right_w > 0 { right_w + 1 } else { 0 });
    let mut x = frame.put_str(0, row, &session, &style, room);
    // The windows: with shorter names if they do not fit, and if they
    // still do not, those around the current one (`<` and `>` where more
    // are). The current window is always there to be seen and clicked.
    let avail = room.saturating_sub(x);
    let mut cap = NAME_MAX;
    let mut shown = labels(cap);
    while span(&shown) > avail && cap > NAME_MIN {
        cap -= 1;
        shown = labels(cap);
    }
    let n = shown.len();
    let (mut lo, mut hi) = (0, n);
    if span(&shown) > avail {
        let fits = |lo: usize, hi: usize| {
            span(&shown[lo..hi]) + if lo > 0 { 2 } else { 0 } + if hi < n { 2 } else { 0 } <= avail
        };
        lo = s.windows.iter().position(|w| w.current).unwrap_or(0);
        hi = lo + 1;
        loop {
            let before = (lo, hi);
            if hi < n && fits(lo, hi + 1) {
                hi += 1;
            }
            if lo > 0 && fits(lo - 1, hi) {
                lo -= 1;
            }
            if (lo, hi) == before {
                break;
            }
        }
    }
    let mut spans = Vec::new();
    if lo > 0 {
        x += frame.put_str(x, row, "< ", &style, room.saturating_sub(x));
    }
    for (w, label) in s.windows.iter().zip(&shown).take(hi).skip(lo) {
        let st = if w.current { &current } else { &window };
        let start = x;
        x += frame.put_str(x, row, label, st, room.saturating_sub(x));
        spans.push((start as u16, x as u16, w.index));
        x += frame.put_str(x, row, " ", &style, room.saturating_sub(x));
    }
    if hi < n {
        frame.put_str(x, row, ">", &style, room.saturating_sub(x));
    }
    if right_w > 0 {
        let (mf, mb) = colors.message();
        let st = if s.message { VCell::styled(' ', mf, mb, 0) } else { style.clone() };
        frame.put_str(cols - right_w, row, &right, &st, right_w);
    }
    spans
}

/// Draws a prompt on `row` in the message colors: `label`, then `text`
/// (its end, if it is too long), `right` at the right end. Returns the
/// column after the text, for the cursor.
pub fn draw_prompt(frame: &mut Frame, row: usize, label: &str, text: &str, right: &str, colors: &Colors) -> usize {
    let cols = frame.cols();
    let (fg, bg) = colors.message();
    let style = VCell::styled(' ', fg, bg, 0);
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
/// the active divider's colors. Where dividers meet, the line joins them
/// (`┼`, `├`, `┬` ...).
pub fn draw_dividers(frame: &mut Frame, placed: &Placed, active: Option<Rect>, colors: &Colors) {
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
            let (fg, bg) = if near(x, y) { colors.active_divider } else { colors.divider };
            *frame.cell_mut(x, y) = VCell::styled(ch, fg, bg, 0);
        });
    }
}

/// Draws the default colors of the pane at `r` as `fg` and `bg` (the
/// panes' colors of `[colors]`); nothing to do for the terminal's own.
pub fn pane_colors(frame: &mut Frame, r: Rect, (fg, bg): Pair) {
    if fg == Color::DEFAULT && bg == Color::DEFAULT {
        return;
    }
    each(r, frame.cols(), frame.rows(), |x, y| {
        let c = frame.cell_mut(x, y);
        if c.fg == Color::DEFAULT {
            c.fg = fg;
        }
        if c.bg == Color::DEFAULT {
            c.bg = bg;
        }
    });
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
        draw_dividers(&mut f, &p, p.rect(3), &Colors::default());
        assert_eq!(
            text(&f),
            ["     │     ", "     ├─────", "     │     ", "─────┴─────", "           ", "           ", "           ",]
        );
        // Pane 3 (right, middle) is active: the dividers around it are
        // colored, the far ones not.
        let fg = |x, y| f.cell(x, y).fg;
        let active = Colors::default().active_divider.0;
        assert_eq!(fg(5, 2), active);
        assert_eq!(fg(8, 1), active);
        assert_eq!(fg(8, 3), active);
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
            message: false,
        };
        let spans = draw_status(&mut f, 3, &s, &Colors::default());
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
        assert_eq!(f.cell(0, 3).bg, Colors::default().status.1);
        // Too narrow: cut, never past the edge.
        let mut f = Frame::new(12, 1);
        draw_status(&mut f, 0, &Status { session: "a-long-session-name".into(), ..s }, &Colors::default());
        assert_eq!(text(&f), ["[a-lo ctrl+a"]);
    }

    fn label(index: u32, name: &str, current: bool) -> WindowLabel {
        WindowLabel { index, name: name.into(), current, last: false, zoomed: false }
    }

    /// Review R7: more windows than the row holds (four with a shell's
    /// usual title are enough at 80 columns): the current window's label
    /// must still be on the row, and a click on it must find it.
    #[test]
    fn the_current_window_is_always_shown() {
        let title = "steve@host: ~/work/patter"; // 25 columns: cut to 24 and an ellipsis
        let s = Status {
            session: "0".into(),
            windows: (1..=5).map(|i| label(i, title, i == 5)).collect(),
            right: String::new(),
            message: false,
        };
        let mut f = Frame::new(80, 1);
        let spans = draw_status(&mut f, 0, &s, &Colors::default());
        let row = &text(&f)[0];
        assert!(row.contains("5:"), "the current window is not in the row: {row:?}");
        assert!(row.contains('*'), "nothing marks the current window: {row:?}");
        let (a, b, _) = spans.iter().find(|s| s.2 == 5).copied().unwrap();
        assert!(b > a, "the current window's label has no cells to click: {spans:?}");
        let bold = (a..b).all(|x| f.cell(x as usize, 0).attrs == Attrs::BOLD);
        assert!(bold, "its cells are the current window's");
    }

    /// Review R16: a mistake in `pitter.conf` is shown in the status row
    /// (the manual's 11.4) as `file:line:col: message`. A message is cut to
    /// half the row whatever room there is, so at 80 columns the file's
    /// path is all that shows and the mistake itself never does.
    #[test]
    fn a_message_takes_the_room_there_is() {
        let msg = "/Users/steve/.config/pitter/pitter.conf:2:10: unknown key `bogus`"; // 65 columns
        let s = Status { session: "0".into(), windows: vec![label(1, "sh", true)], right: msg.into(), message: true };
        let mut f = Frame::new(80, 1);
        draw_status(&mut f, 0, &s, &Colors::default());
        // "[0] 1:sh* " takes 10 columns: 70 are left for the 65.
        assert_eq!(text(&f)[0], format!("[0] 1:sh*{:>71}", msg));
    }

    /// Review, exploratory: every width from 0 to 6, long, wide and
    /// combining names, a message: nothing panics, nothing past the edge,
    /// wide pairs whole, the spans inside the row and in order.
    #[test]
    fn explore_narrow_rows() {
        let names = [
            "",
            "a",
            "日本語のなまえ",
            "e\u{301}e\u{301}e\u{301}",
            "👨\u{200d}👩\u{200d}👧",
            "a\tb\x1b[31m",
            "❤\u{fe0f}x",
        ];
        for cols in 0..=7usize {
            for rows in 0..=2usize {
                for name in names {
                    for right in ["", "m", "ctrl+a", "日本語", "\u{301}"] {
                        let s = Status {
                            session: name.into(),
                            windows: (1..=3).map(|i| label(i * 1000, name, i == 2)).collect(),
                            right: right.into(),
                            message: !right.is_empty(),
                        };
                        let mut f = Frame::new(cols, rows);
                        for row in 0..=rows {
                            if cols == 0 && !right.is_empty() {
                                continue; // the server never makes a frame without columns
                            }
                            let spans = draw_status(&mut f, row, &s, &Colors::default());
                            let mut end = 0;
                            for (a, b, _) in spans {
                                assert!(a <= b && b as usize <= cols && a >= end, "{cols}: {a} {b}");
                                end = b;
                            }
                            let x = draw_prompt(&mut f, row, "find: ", name, right, &Colors::default());
                            assert!(x < cols.max(1));
                        }
                        for r in 0..rows {
                            let cells = f.row(r);
                            for (i, c) in cells.iter().enumerate() {
                                if c.wide {
                                    assert!(
                                        i + 1 < cols && cells[i + 1].spacer,
                                        "half a wide character at {i} of {cols}"
                                    );
                                }
                                if c.spacer {
                                    assert!(i > 0 && cells[i - 1].wide);
                                }
                            }
                        }
                    }
                }
                // Dividers of a layout too big for the frame.
                let mut l = Layout::new(1);
                l.split(1, Split::Down, 4);
                l.split(1, Split::Right, 2);
                l.split(2, Split::Down, 3);
                let mut f = Frame::new(cols, rows);
                for a in [Rect { x: 0, y: 0, w: 11, h: 7 }, Rect { x: 0, y: 1, w: cols as u16, h: rows as u16 }] {
                    let p = l.layout(a);
                    draw_dividers(&mut f, &p, p.rect(3), &Colors::default());
                    pane_colors(&mut f, a, (Color::indexed(1), Color::indexed(2)));
                    draw_outside(&mut f, Rect { x: 0, y: 0, w: 20, h: 20 }, a);
                }
            }
        }
    }
}
