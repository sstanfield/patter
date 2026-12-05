//! What pitter shows over the panes for one client (D-129): the menu (a
//! right click, `leader m`) and a pager for the Help (the whole terminal)
//! and About (a box) texts. Drawn with characters only, so they work in
//! any terminal. Pure: keys and the mouse go in, what the server should do
//! comes out ([`Outcome`]); the server keeps one per client and draws it
//! last.

use patter_keys::{KeyCode, Mods};
use patter_render_vt::{Frame, VCell};
use patter_vt::input::{MouseButton, MouseEvent, MouseEventKind};
use patter_vt::{Attrs, Color};

use crate::command::Command;
use crate::compose::{Colors, Pair};
use crate::layout::Rect;

/// What a key or the mouse asks of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing changed.
    Nothing,
    /// Draw again (the selection moved, the text scrolled).
    Redraw,
    /// Close it.
    Close,
    /// Close it and run this.
    Run(Command),
}

/// A line of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Something to do.
    Entry {
        /// What it is called.
        label: String,
        /// The keys that do it without the menu (shown at the right).
        keys: String,
        /// What it runs.
        cmd: Command,
        /// It can be done now (else drawn dim and passed over).
        enabled: bool,
    },
    /// A line between groups.
    Separator,
}

impl Item {
    fn enabled(&self) -> bool {
        matches!(self, Item::Entry { enabled: true, .. })
    }
}

/// The width of `s` in cells.
fn width(s: &str) -> usize {
    s.chars().map(|c| patter_unicode::width(c).cells(false) as usize).sum()
}

/// Whether a terminal of `cols` by `rows` is big enough to show the menu
/// or a pager (a box needs 4 by 3). In a smaller one it is not opened, and
/// one open is closed: drawn nowhere, it took every key unseen (the review
/// of 2026-12-04).
pub fn shown_in(cols: u16, rows: u16) -> bool {
    cols >= 4 && rows >= 3
}

/// The menu: a box of entries with their keys, one of them selected.
#[derive(Clone, Debug)]
pub struct Menu {
    title: String,
    /// At the bottom edge (the leader key).
    footer: String,
    items: Vec<Item>,
    selected: Option<usize>,
    /// Its top left corner where the pointer was, or centred.
    at: Option<(u16, u16)>,
    /// The cell of the right press that opened it: the release there is
    /// that press's, not a choice.
    opened_at: Option<(u16, u16)>,
    /// The first item shown (a terminal shorter than the menu scrolls it).
    top: usize,
    /// Where it was drawn last (for the mouse).
    rect: Rect,
}

impl Menu {
    /// A menu of `items`; at the pointer (`at`, opened by a right press
    /// there) or centred. Nothing is selected until a key or the pointer
    /// selects something.
    pub fn new(title: &str, footer: &str, items: Vec<Item>, at: Option<(u16, u16)>) -> Menu {
        Menu {
            title: title.to_string(),
            footer: footer.to_string(),
            items,
            selected: None,
            at,
            opened_at: at,
            top: 0,
            rect: Rect { x: 0, y: 0, w: 0, h: 0 },
        }
    }

    /// The items.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The selected item.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Where it goes in a terminal of `cols` by `rows`.
    fn place(&self, cols: u16, rows: u16) -> Rect {
        let entries = self.items.iter().filter_map(|i| match i {
            Item::Entry { label, keys, .. } => Some((width(label), width(keys))),
            Item::Separator => None,
        });
        let (label_w, keys_w) = entries.fold((0, 0), |(a, b), (l, k)| (a.max(l), b.max(k)));
        // `│ label  keys │`, and room for the title and footer in the edges.
        let inner = (label_w + if keys_w > 0 { 3 + keys_w } else { 0 })
            .max(width(&self.title) + 2)
            .max(width(&self.footer) + 2);
        let w = ((inner + 4) as u16).min(cols);
        let h = ((self.items.len() + 2) as u16).min(rows);
        let (x, y) = match self.at {
            Some((px, py)) => {
                let x = px.min(cols - w);
                // A pointer row the terminal no longer has (it was made
                // shorter while the menu was open) is its last.
                let py = py.min(rows.saturating_sub(1));
                // Below the pointer if it fits, else above it, else as low
                // as it goes.
                let y = if u32::from(py) + u32::from(h) <= u32::from(rows) {
                    py
                } else if py + 1 >= h {
                    py + 1 - h
                } else {
                    rows - h
                };
                (x, y)
            }
            None => ((cols - w) / 2, (rows - h) / 2),
        };
        Rect { x, y, w, h }
    }

    /// Item rows shown.
    fn visible(&self) -> usize {
        usize::from(self.rect.h.saturating_sub(2)).max(1)
    }

    /// The item at a cell, if one is shown there.
    fn item_at(&self, col: u16, row: u16) -> Option<usize> {
        let r = self.rect;
        // In `u32`: a mouse report's cell may be the last a `u16` holds.
        let (c, w, x) = (u32::from(col), u32::from(r.w), u32::from(r.x));
        let (rw, y, h) = (u32::from(row), u32::from(r.y), u32::from(r.h));
        if r.w < 3 || c <= x || c + 1 >= x + w || rw <= y || rw + 1 >= y + h {
            return None;
        }
        let i = self.top + usize::from(row - r.y - 1);
        (i < self.items.len()).then_some(i)
    }

    fn select(&mut self, i: usize) {
        self.selected = Some(i);
        let vis = self.visible();
        if i < self.top {
            self.top = i;
        } else if i >= self.top + vis {
            self.top = i + 1 - vis;
        }
    }

    /// Moves the selection `by` enabled items, round the ends.
    fn step(&mut self, by: isize) -> Outcome {
        let enabled: Vec<usize> = (0..self.items.len()).filter(|&i| self.items[i].enabled()).collect();
        if enabled.is_empty() {
            return Outcome::Nothing;
        }
        let n = enabled.len() as isize;
        let k = match self.selected.and_then(|s| enabled.iter().position(|&e| e == s)) {
            Some(k) => (k as isize + by).rem_euclid(n),
            None if by > 0 => by - 1,
            None => n + by,
        };
        self.select(enabled[k.clamp(0, n - 1) as usize]);
        Outcome::Redraw
    }

    fn run(&self, i: usize) -> Outcome {
        match &self.items[i] {
            Item::Entry { cmd, enabled: true, .. } => Outcome::Run(cmd.clone()),
            _ => Outcome::Nothing,
        }
    }

    /// A key.
    pub fn key(&mut self, code: KeyCode, mods: Mods) -> Outcome {
        let code = typed(code, mods);
        let ctrl = mods.ctrl;
        let page = self.visible() as isize;
        match code {
            KeyCode::Up | KeyCode::Char('k') if !ctrl => self.step(-1),
            KeyCode::Char('p') if ctrl => self.step(-1),
            KeyCode::Tab if mods.shift => self.step(-1),
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') if !ctrl => self.step(1),
            KeyCode::Char('n') if ctrl => self.step(1),
            KeyCode::Char('c' | 'g') if ctrl => Outcome::Close,
            KeyCode::Home | KeyCode::Char('g') => {
                self.selected = None;
                self.step(1)
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.selected = None;
                self.step(-1)
            }
            KeyCode::PageUp => self.step(-page),
            KeyCode::PageDown => self.step(page),
            KeyCode::Enter | KeyCode::KpEnter | KeyCode::Char(' ') => match self.selected {
                Some(i) => self.run(i),
                None => Outcome::Nothing,
            },
            KeyCode::Escape | KeyCode::Char('q') => Outcome::Close,
            _ => Outcome::Nothing,
        }
    }

    /// The mouse: the pointer selects, a click (or the right button let go
    /// on an entry) runs it, a press elsewhere closes the menu, the wheel
    /// moves the selection.
    pub fn mouse(&mut self, m: &MouseEvent) -> Outcome {
        let at = self.item_at(m.col, m.row);
        let inside = self.rect.contains(m.col, m.row);
        let opening = std::mem::take(&mut self.opened_at);
        match (m.kind, m.button) {
            (MouseEventKind::Press, MouseButton::WheelUp) => self.step(-1),
            (MouseEventKind::Press, MouseButton::WheelDown) => self.step(1),
            (MouseEventKind::Press, MouseButton::Left) => match at {
                Some(i) => self.run(i),
                None if inside => Outcome::Nothing,
                None => Outcome::Close,
            },
            (MouseEventKind::Press, _) if !inside => Outcome::Close,
            // The button that opened it (the right one, or the left with
            // Ctrl), let go on an entry. A left press on an entry ran it
            // already, so a left release comes only after a Ctrl+click or
            // a press beside the entries.
            (MouseEventKind::Release, MouseButton::Right | MouseButton::Left) if opening == Some((m.col, m.row)) => {
                Outcome::Nothing
            }
            (MouseEventKind::Release, MouseButton::Right | MouseButton::Left) => {
                at.map_or(Outcome::Nothing, |i| self.run(i))
            }
            (MouseEventKind::Motion | MouseEventKind::Press, _) => {
                // Keep waiting for the opening press's release while the
                // pointer has not moved off its cell.
                if m.kind == MouseEventKind::Motion && opening == Some((m.col, m.row)) {
                    self.opened_at = opening;
                }
                match at.filter(|&i| self.items[i].enabled()) {
                    Some(i) if self.selected != Some(i) => {
                        self.select(i);
                        Outcome::Redraw
                    }
                    _ => Outcome::Nothing,
                }
            }
            _ => Outcome::Nothing,
        }
    }

    /// Places it in a terminal of `cols` by `rows`, as it will be drawn:
    /// done when it opens, so that the mouse finds its entries before the
    /// first frame (a press, a move and a release read at once).
    pub fn fit(&mut self, cols: u16, rows: u16) {
        self.rect = if !shown_in(cols, rows) { Rect { x: 0, y: 0, w: 0, h: 0 } } else { self.place(cols, rows) };
    }

    /// Draws it over `frame`.
    pub fn draw(&mut self, frame: &mut Frame, colors: &Colors) {
        self.fit(frame.cols() as u16, frame.rows() as u16);
        if self.rect.w == 0 {
            return;
        }
        if let Some(i) = self.selected {
            self.select(i); // still in view after a resize
        }
        let vis = self.visible();
        self.top = self.top.min(self.items.len().saturating_sub(vis));
        let r = self.rect;
        let (body, border) = (style(colors.menu()), style(colors.menu_border()));
        frame_box(frame, r, &border, &body, &self.title, &self.footer);
        let (x0, inner) = (r.x as usize + 2, r.w as usize - 4);
        if self.top > 0 {
            frame.put_str(r.x as usize + r.w as usize - 2, r.y as usize, "▲", &border, 1);
        }
        if self.top + vis < self.items.len() {
            frame.put_str(r.x as usize + r.w as usize - 2, (r.y + r.h - 1) as usize, "▼", &border, 1);
        }
        for (k, item) in self.items.iter().enumerate().skip(self.top).take(vis) {
            let y = r.y as usize + 1 + (k - self.top);
            match item {
                Item::Separator => {
                    let line: String = "─".repeat(r.w as usize - 2);
                    frame.put_str(r.x as usize, y, "├", &border, 1);
                    frame.put_str(r.x as usize + 1, y, &line, &border, r.w as usize - 2);
                    frame.put_str((r.x + r.w - 1) as usize, y, "┤", &border, 1);
                }
                Item::Entry { label, keys, enabled, .. } => {
                    let st = if self.selected == Some(k) {
                        style(colors.menu_selected())
                    } else if !enabled {
                        VCell::styled(' ', Color::indexed(8), body.bg, 0)
                    } else {
                        body.clone()
                    };
                    frame.fill((r.x as usize + 1, y), (r.w as usize - 2, 1), &st);
                    frame.put_str(x0, y, label, &st, inner);
                    // The keys at the right, as much as the label leaves: two
                    // blanks between, one where that is all the room there is
                    // (a narrow terminal: "Ctrl+A…" where "Ctrl+A %" fits).
                    let gap = if width(label) + 2 + width(keys) <= inner { 2 } else { 1 };
                    let room = inner.saturating_sub(width(label) + gap);
                    let shown = cut_start(keys, room);
                    let kw = width(&shown);
                    let dim = if *enabled && self.selected != Some(k) {
                        VCell::styled(' ', st.fg, st.bg, Attrs::DIM)
                    } else {
                        st.clone()
                    };
                    frame.put_str(x0 + inner - kw, y, &shown, &dim, kw);
                }
            }
        }
    }
}

/// A key as typed: the bindings see `G` as Shift and `g`
/// (`patter_keys::capital`); here it is `G`.
fn typed(code: KeyCode, mods: Mods) -> KeyCode {
    match code {
        KeyCode::Char(c) if mods.shift && !mods.ctrl && c.is_ascii_lowercase() => KeyCode::Char(c.to_ascii_uppercase()),
        c => c,
    }
}

/// `s` cut to `max` cells, keeping its start (`…` where it was cut).
fn cut_start(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = width(c.encode_utf8(&mut [0; 4]));
        if w + cw + 1 > max {
            break;
        }
        w += cw;
        out.push(c);
    }
    if max > 0 {
        out.push('…');
    }
    out
}

fn style((fg, bg): Pair) -> VCell {
    VCell::styled(' ', fg, bg, 0)
}

/// A box at `r`: its edges in `border` with `title` in the top one and
/// `footer` in the bottom one, its inside filled with `body`.
fn frame_box(frame: &mut Frame, r: Rect, border: &VCell, body: &VCell, title: &str, footer: &str) {
    let (x, y, w, h) = (r.x as usize, r.y as usize, r.w as usize, r.h as usize);
    frame.fill((x + 1, y + 1), (w - 2, h - 2), body);
    let line = "─".repeat(w - 2);
    for (row, l, rt) in [(y, "┌", "┐"), (y + h - 1, "└", "┘")] {
        frame.put_str(x, row, l, border, 1);
        frame.put_str(x + 1, row, &line, border, w - 2);
        frame.put_str(x + w - 1, row, rt, border, 1);
    }
    for row in y + 1..y + h - 1 {
        frame.put_str(x, row, "│", border, 1);
        frame.put_str(x + w - 1, row, "│", border, 1);
    }
    let label = |t: &str| if t.is_empty() { String::new() } else { format!(" {t} ") };
    let bold = VCell::styled(' ', border.fg, border.bg, Attrs::BOLD);
    frame.put_str(x + 1, y, &label(title), &bold, w.saturating_sub(3));
    frame.put_str(x + 1, y + h - 1, &label(footer), border, w.saturating_sub(3));
}

/// A line of a pager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Its text.
    pub text: String,
    /// A heading (drawn bold).
    pub heading: bool,
}

impl Line {
    /// A line of text.
    pub fn text(s: impl Into<String>) -> Line {
        Line { text: s.into(), heading: false }
    }

    /// A heading.
    pub fn heading(s: impl Into<String>) -> Line {
        Line { text: s.into(), heading: true }
    }
}

/// Text in a box that scrolls: the Help (`full`: the whole terminal) and
/// About (a box as big as its text, centred).
#[derive(Clone, Debug)]
pub struct Pager {
    title: String,
    lines: Vec<Line>,
    /// `lines` wrapped to the width last drawn at.
    shown: Vec<Line>,
    full: bool,
    /// The first line shown.
    top: usize,
    /// Where it was drawn last.
    rect: Rect,
    /// Lines a notch of the wheel scrolls (`wheel_lines`).
    wheel: usize,
}

impl Pager {
    /// `lines` under `title`; the whole terminal or a box.
    pub fn new(title: &str, lines: Vec<Line>, full: bool) -> Pager {
        let shown = lines.clone();
        let rect = Rect { x: 0, y: 0, w: 0, h: 0 };
        Pager { title: title.to_string(), lines, shown, full, top: 0, rect, wheel: 3 }
    }

    /// Lines a notch of the wheel scrolls, as `wheel_lines` says (3
    /// unless set; it was always 3).
    pub fn with_wheel(mut self, lines: usize) -> Pager {
        self.wheel = lines.max(1);
        self
    }

    /// The first line shown.
    pub fn top(&self) -> usize {
        self.top
    }

    fn visible(&self) -> usize {
        usize::from(self.rect.h.saturating_sub(2)).max(1)
    }

    /// All of it is shown.
    fn fits(&self) -> bool {
        self.shown.len() <= self.visible()
    }

    fn scroll_to(&mut self, top: usize) -> Outcome {
        let top = top.min(self.shown.len().saturating_sub(self.visible()));
        if top == self.top {
            return Outcome::Nothing;
        }
        self.top = top;
        Outcome::Redraw
    }

    /// A key: the arrows, `j` `k`, the pages, `g` `G`, `q` and Escape (as
    /// in `less`). Text that fits closes on any other key.
    pub fn key(&mut self, code: KeyCode, mods: Mods) -> Outcome {
        let code = typed(code, mods);
        let (t, page) = (self.top, self.visible());
        let half = (page / 2).max(1);
        let ch = |c: char| code == KeyCode::Char(c) && !mods.ctrl;
        let ctrl = |c: char| code == KeyCode::Char(c) && mods.ctrl;
        if code == KeyCode::Escape || ch('q') || ctrl('c') {
            return Outcome::Close;
        }
        if code == KeyCode::Up || ch('k') || ctrl('p') || ctrl('y') {
            self.scroll_to(t.saturating_sub(1))
        } else if code == KeyCode::Down || ch('j') || ctrl('n') || ctrl('e') || (self.full && code == KeyCode::Enter) {
            self.scroll_to(t + 1)
        } else if code == KeyCode::PageUp || ch('b') || ctrl('b') {
            self.scroll_to(t.saturating_sub(page))
        } else if code == KeyCode::PageDown || ch(' ') || ch('f') || ctrl('f') {
            self.scroll_to(t + page)
        } else if ctrl('u') {
            self.scroll_to(t.saturating_sub(half))
        } else if ctrl('d') {
            self.scroll_to(t + half)
        } else if code == KeyCode::Home || ch('g') {
            self.scroll_to(0)
        } else if code == KeyCode::End || ch('G') {
            self.scroll_to(usize::MAX)
        } else if self.fits() && !self.full {
            Outcome::Close
        } else {
            Outcome::Nothing
        }
    }

    /// The mouse: the wheel scrolls; a press outside a box closes it (and
    /// in a box that holds all its text, a press anywhere).
    pub fn mouse(&mut self, m: &MouseEvent) -> Outcome {
        match (m.kind, m.button) {
            (MouseEventKind::Press, MouseButton::WheelUp) => self.scroll_to(self.top.saturating_sub(self.wheel)),
            (MouseEventKind::Press, MouseButton::WheelDown) => self.scroll_to(self.top.saturating_add(self.wheel)),
            (MouseEventKind::Press, MouseButton::Left | MouseButton::Right | MouseButton::Middle)
                if !self.full && (!self.rect.contains(m.col, m.row) || self.fits()) =>
            {
                Outcome::Close
            }
            _ => Outcome::Nothing,
        }
    }

    /// Draws it over `frame`.
    pub fn draw(&mut self, frame: &mut Frame, colors: &Colors) {
        let (cols, rows) = (frame.cols() as u16, frame.rows() as u16);
        if !shown_in(cols, rows) {
            self.rect = Rect { x: 0, y: 0, w: 0, h: 0 };
            return;
        }
        self.rect = if self.full {
            Rect { x: 0, y: 0, w: cols, h: rows }
        } else {
            let text_w = self.lines.iter().map(|l| width(&l.text)).max().unwrap_or(0);
            // Room for the title and for the footer ("any key: close").
            let w = ((text_w.max(width(&self.title) + 2).max(16) + 4) as u16).min(cols);
            // As tall as the text once wrapped to the box.
            let h = ((wrap(&self.lines, w as usize - 4).len() + 2) as u16).min(rows);
            Rect { x: (cols - w) / 2, y: (rows - h) / 2, w, h }
        };
        let inner = self.rect.w as usize - 4;
        // The first line shown stays where it is when the width changes.
        let first = self.shown.get(self.top).map(|l| (l.heading, l.text.clone()));
        self.shown = wrap(&self.lines, inner);
        if let Some(f) = first
            && self.shown.get(self.top).map(|l| (l.heading, l.text.clone())) != Some(f.clone())
        {
            self.top = self.shown.iter().position(|l| (l.heading, l.text.clone()) == f).unwrap_or(self.top);
        }
        self.top = self.top.min(self.shown.len().saturating_sub(self.visible()));
        let r = self.rect;
        let (body, border) = (style(colors.menu()), style(colors.menu_border()));
        let vis = self.visible();
        let last = (self.top + vis).min(self.shown.len());
        let footer = match (self.full, self.fits()) {
            (true, true) => String::from("q: close"),
            (true, false) => {
                format!("↑↓ PgUp PgDn Home End  q: close  {}–{last} of {}", self.top + 1, self.shown.len())
            }
            (false, true) => String::from("any key: close"),
            (false, false) => String::from("↑↓  q: close"),
        };
        frame_box(frame, r, &border, &body, &self.title, &footer);
        let head = VCell::styled(' ', body.fg, body.bg, Attrs::BOLD);
        for (k, line) in self.shown.iter().skip(self.top).take(vis).enumerate() {
            let st = if line.heading { &head } else { &body };
            frame.put_str(r.x as usize + 2, r.y as usize + 1 + k, &line.text, st, inner);
        }
    }
}

/// `lines` wrapped at blanks to `max` columns. A line that goes on
/// starts under its second column when it has one (a row of a table:
/// `  what   keys`), else a little in from where it started.
fn wrap(lines: &[Line], max: usize) -> Vec<Line> {
    let mut out = Vec::new();
    for line in lines {
        let text = &line.text;
        if width(text) <= max || max < 8 {
            out.push(line.clone());
            continue;
        }
        let lead = text.len() - text.trim_start().len();
        // The second column: after the first run of two blanks.
        let second =
            text[lead..].find("  ").map(|i| lead + i + text[lead + i..].len() - text[lead + i..].trim_start().len());
        let indent = second.filter(|&c| c <= max / 2).unwrap_or(lead + 2).min(max / 2);
        let mut rest: &str = text;
        let mut first = true;
        while !rest.is_empty() {
            let room = if first { max } else { max - indent };
            let piece = if width(rest) <= room {
                rest
            } else {
                // The last blank that fits, else cut where it must.
                let cut = rest
                    .char_indices()
                    .take_while(|(i, _)| width(&rest[..*i]) <= room)
                    .map(|(i, _)| i)
                    .last()
                    .unwrap_or(rest.len());
                // Not before the second column: a label is not left alone
                // on its row (a long path is cut instead).
                let after = if first { indent } else { 0 };
                let at = rest[..cut].rfind(' ').filter(|&b| b > after).unwrap_or(cut);
                &rest[..at]
            };
            let pad = if first { String::new() } else { " ".repeat(indent) };
            out.push(Line { text: format!("{pad}{}", piece.trim_end()), heading: line.heading });
            rest = rest[piece.len()..].trim_start();
            first = false;
        }
    }
    out
}

/// What a client shows over its panes.
#[derive(Clone, Debug)]
pub enum Overlay {
    /// The menu, and the pane it acts on.
    Menu(Menu, crate::pane::PaneId),
    /// Help or About.
    Pager(Pager),
}

#[cfg(test)]
mod tests {
    use super::*;
    use patter_vt::input::Mods as VtMods;

    fn items() -> Vec<Item> {
        let e = |label: &str, keys: &str, cmd: Command, enabled: bool| Item::Entry {
            label: label.to_string(),
            keys: keys.to_string(),
            cmd,
            enabled,
        };
        vec![
            e("Copy", "Ctrl+A y", Command::Copy, false),
            e("Find…", "Ctrl+A /", Command::Find, true),
            Item::Separator,
            e("Split Right", "Ctrl+A %", Command::SplitRight, true),
            e("Split Down", "Ctrl+A \"", Command::SplitDown, true),
        ]
    }

    fn text_of(frame: &Frame) -> Vec<String> {
        text(frame)
    }

    fn text(frame: &Frame) -> Vec<String> {
        (0..frame.rows())
            .map(|r| {
                (0..frame.cols())
                    .map(|c| match &frame.cell(c, r).text {
                        patter_render_vt::Text::Char(ch) => *ch,
                        _ => ' ',
                    })
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    fn mouse(kind: MouseEventKind, button: MouseButton, col: u16, row: u16) -> MouseEvent {
        MouseEvent { kind, button, col, row, px: 0, py: 0, mods: VtMods::NONE }
    }

    /// The menu as a box at the pointer: the title above, the leader below,
    /// each entry with its keys at the right; a separator joins the edges.
    #[test]
    fn the_menu_is_a_box_at_the_pointer() {
        let mut f = Frame::new(40, 12);
        let mut m = Menu::new("pitter", "leader Ctrl+A", items(), Some((3, 2)));
        m.draw(&mut f, &Colors::default());
        let t = text(&f);
        // 22 columns inside: the longest label, three blanks, the longest keys.
        let row = |label: &str, keys: &str| format!("   │ {label:<14}{keys} │");
        assert_eq!(t[2], format!("   ┌ pitter {}┐", "─".repeat(16)));
        assert_eq!(t[3], row("Copy", "Ctrl+A y"));
        assert_eq!(t[4], row("Find…", "Ctrl+A /"));
        assert_eq!(t[5], format!("   ├{}┤", "─".repeat(24)));
        assert_eq!(t[6], row("Split Right", "Ctrl+A %"));
        assert_eq!(t[8], format!("   └ leader Ctrl+A {}┘", "─".repeat(9)));
        // Copy is dim (cannot be done), Find is not.
        assert_eq!(f.cell(5, 3).fg, Color::indexed(8));
        assert_ne!(f.cell(5, 4).fg, Color::indexed(8));
    }

    /// Near the edges it moves in: above the pointer when there is no room
    /// below, left of it at the right edge; centred without a pointer.
    #[test]
    fn the_menu_stays_inside_the_terminal() {
        let mut f = Frame::new(40, 12);
        let mut m = Menu::new("pitter", "", items(), Some((38, 11)));
        m.draw(&mut f, &Colors::default());
        assert_eq!(m.rect, Rect { x: 14, y: 5, w: 26, h: 7 });
        let mut m = Menu::new("pitter", "", items(), None);
        m.draw(&mut f, &Colors::default());
        assert_eq!(m.rect, Rect { x: 7, y: 2, w: 26, h: 7 });
        // Shorter than the menu: it scrolls to keep the selection in view.
        let mut f = Frame::new(40, 4);
        m.draw(&mut f, &Colors::default());
        assert_eq!(m.rect.h, 4);
        m.key(KeyCode::End, Mods::default());
        m.draw(&mut f, &Colors::default());
        let t = text(&f);
        assert!(t[2].contains("Split Down"), "{t:?}");
        assert!(t[0].contains('▲'), "{t:?}");
    }

    /// Keys move over what can be done (not separators, not Copy), round
    /// the ends; Enter runs, Escape closes.
    #[test]
    fn keys_move_and_run() {
        let mut f = Frame::new(40, 12);
        let mut m = Menu::new("pitter", "", items(), None);
        m.draw(&mut f, &Colors::default());
        let none = Mods::default();
        assert_eq!(m.key(KeyCode::Enter, none), Outcome::Nothing, "nothing selected yet");
        m.key(KeyCode::Down, none);
        assert_eq!(m.selected(), Some(1), "Copy is passed over");
        m.key(KeyCode::Down, none);
        assert_eq!(m.selected(), Some(3), "the separator too");
        m.key(KeyCode::Char('j'), none);
        m.key(KeyCode::Down, none);
        assert_eq!(m.selected(), Some(1), "round the end");
        m.key(KeyCode::Up, none);
        assert_eq!(m.key(KeyCode::Enter, none), Outcome::Run(Command::SplitDown));
        assert_eq!(m.key(KeyCode::Escape, none), Outcome::Close);
        assert_eq!(m.key(KeyCode::Char('x'), none), Outcome::Nothing);
    }

    /// The pointer selects; a click runs; the right button let go on an
    /// entry runs it, but not where it was pressed to open the menu; a
    /// press outside closes.
    #[test]
    fn the_mouse_selects_and_runs() {
        use MouseButton::*;
        use MouseEventKind::*;
        let mut f = Frame::new(40, 12);
        let mut m = Menu::new("pitter", "", items(), Some((3, 2)));
        m.draw(&mut f, &Colors::default());
        // Opened by a right press at (3, 2): its release there is nothing.
        assert_eq!(m.mouse(&mouse(Release, Right, 3, 2)), Outcome::Nothing);
        assert_eq!(m.mouse(&mouse(Motion, None, 6, 6)), Outcome::Redraw);
        assert_eq!(m.selected(), Some(3));
        assert_eq!(m.mouse(&mouse(Motion, None, 6, 3)), Outcome::Nothing, "Copy cannot be selected");
        assert_eq!(m.mouse(&mouse(Press, Left, 6, 5)), Outcome::Nothing, "the separator");
        assert_eq!(m.mouse(&mouse(Press, Left, 6, 4)), Outcome::Run(Command::Find));
        assert_eq!(m.mouse(&mouse(Release, Right, 6, 7)), Outcome::Run(Command::SplitDown));
        assert_eq!(m.mouse(&mouse(Press, Left, 1, 1)), Outcome::Close);
        // Pressed, dragged onto an entry, let go: it runs.
        let mut m = Menu::new("pitter", "", items(), Some((3, 2)));
        m.draw(&mut f, &Colors::default());
        assert_eq!(m.mouse(&mouse(Motion, Right, 6, 6)), Outcome::Redraw);
        assert_eq!(m.mouse(&mouse(Release, Right, 6, 6)), Outcome::Run(Command::SplitRight));
        // Placed when it opens, before any frame: the mouse finds entries.
        let mut m = Menu::new("pitter", "", items(), Some((3, 2)));
        m.fit(40, 12);
        assert_eq!(m.mouse(&mouse(Motion, Right, 6, 6)), Outcome::Redraw);
        // Opened by Ctrl+click: the same with the left button.
        let mut m = Menu::new("pitter", "", items(), Some((3, 2)));
        m.draw(&mut f, &Colors::default());
        assert_eq!(m.mouse(&mouse(Release, Left, 3, 2)), Outcome::Nothing);
        let mut m = Menu::new("pitter", "", items(), Some((3, 2)));
        m.draw(&mut f, &Colors::default());
        assert_eq!(m.mouse(&mouse(Motion, Left, 6, 6)), Outcome::Redraw);
        assert_eq!(m.mouse(&mouse(Release, Left, 6, 6)), Outcome::Run(Command::SplitRight));
    }

    /// Review (2026-12-04, pitter's menu). A menu opened at the pointer low
    /// in a tall terminal, then the terminal made shorter (a resize while it
    /// is open): `place` puts it above a pointer row that is no longer in
    /// the terminal (`py + 1 - h`), so the whole box is drawn below the
    /// last row: nothing of it shows, yet it still takes every key and the
    /// mouse. It must stay inside the terminal.
    #[test]
    fn a_menu_open_low_stays_inside_a_terminal_made_shorter() {
        let mut m = Menu::new("pitter", "", items(), Some((3, 25)));
        let mut f = Frame::new(40, 30);
        m.draw(&mut f, &Colors::default());
        assert!(text(&f).iter().any(|r| r.contains("┌ pitter")));
        // Resized to 10 rows while open.
        let mut f = Frame::new(40, 10);
        m.draw(&mut f, &Colors::default());
        assert!(m.rect.y + m.rect.h <= 10, "placed below the terminal: {:?}", m.rect);
        assert!(text(&f).iter().any(|r| r.contains("┌ pitter")), "not drawn: {:?}", text(&f));
    }

    /// Review (2026-12-04, pitter's menu). A mouse report's column or row
    /// comes from the outer terminal, up to 65535 (`\e[<0;65536;4M`):
    /// `item_at` adds one to it in `u16` (`col + 1`, `row + 1`). With
    /// overflow checks (debug builds, `cargo run -p pitter`) that panics
    /// the server's one thread, ending every session; without them it
    /// wraps to 0 and a press far right of the box counts as inside it,
    /// running the entry on that row instead of closing the menu.
    #[test]
    fn a_press_at_the_last_column_closes_the_menu() {
        let mut f = Frame::new(40, 12);
        let mut m = Menu::new("pitter", "", items(), Some((3, 2)));
        m.draw(&mut f, &Colors::default());
        // Row 4 is Find… (enabled): far to the right of it.
        let out = m.mouse(&mouse(MouseEventKind::Press, MouseButton::Left, u16::MAX, 4));
        assert_eq!(out, Outcome::Close);
        let mut m = Menu::new("pitter", "", items(), Some((3, 2)));
        m.draw(&mut f, &Colors::default());
        let out = m.mouse(&mouse(MouseEventKind::Motion, MouseButton::None, 6, u16::MAX));
        assert_eq!(out, Outcome::Nothing);
    }

    fn lines(n: usize) -> Vec<Line> {
        (1..=n).map(|i| Line::text(format!("line {i}"))).collect()
    }

    /// The review of 2026-12-04: the wheel in the Help and About scrolled
    /// 3 lines whatever `wheel_lines` said (patter's own follow it).
    #[test]
    fn the_pagers_wheel_follows_wheel_lines() {
        let mut f = Frame::new(50, 10);
        let mut p = Pager::new("Help", lines(30), true).with_wheel(5);
        p.draw(&mut f, &Colors::default());
        p.mouse(&mouse(MouseEventKind::Press, MouseButton::WheelDown, 5, 5));
        assert_eq!(p.top(), 5);
        p.mouse(&mouse(MouseEventKind::Press, MouseButton::WheelUp, 5, 5));
        assert_eq!(p.top(), 0);
    }

    /// The Help fills the terminal and scrolls; the footer says where.
    #[test]
    fn the_help_scrolls() {
        let mut f = Frame::new(50, 10);
        let mut p = Pager::new("Help", lines(30), true);
        p.draw(&mut f, &Colors::default());
        let t = text(&f);
        assert_eq!(t[0], format!("┌ Help {}┐", "─".repeat(42)));
        assert_eq!(t[1], format!("│ {:<46} │", "line 1"));
        assert!(t[9].contains("q: close  1–8 of 30"), "{t:?}");
        let none = Mods::default();
        assert_eq!(p.key(KeyCode::PageDown, none), Outcome::Redraw);
        assert_eq!(p.top(), 8);
        p.key(KeyCode::Char('G'), none);
        assert_eq!(p.top(), 22, "the end shows a full page");
        assert_eq!(p.key(KeyCode::Down, none), Outcome::Nothing, "no further");
        p.mouse(&mouse(MouseEventKind::Press, MouseButton::WheelUp, 5, 5));
        assert_eq!(p.top(), 19);
        p.key(KeyCode::Char('g'), none);
        assert_eq!(p.top(), 0);
        assert_eq!(p.key(KeyCode::Char('x'), none), Outcome::Nothing, "the Help stays open");
        assert_eq!(p.mouse(&mouse(MouseEventKind::Press, MouseButton::Left, 5, 5)), Outcome::Nothing);
        assert_eq!(p.key(KeyCode::Char('q'), none), Outcome::Close);
        assert_eq!(p.key(KeyCode::Escape, none), Outcome::Close);
    }

    /// Lines wider than the box go on below, at a blank, under their
    /// second column; scrolling counts the lines shown.
    #[test]
    fn long_lines_wrap() {
        let mut f = Frame::new(40, 8);
        let text = vec![
            Line::text("The leader is Ctrl+A: press it, let go, then the next key."),
            Line::text("  Split right  Ctrl+A %, Ctrl+A |, Ctrl+Shift+D"),
        ];
        let mut p = Pager::new("Help", text, true);
        p.draw(&mut f, &Colors::default());
        let t = text_of(&f);
        let row = |s: &str| format!("│ {s:<36} │");
        assert_eq!(t[1], row("The leader is Ctrl+A: press it, let"));
        assert_eq!(t[2], row("  go, then the next key."));
        assert_eq!(t[3], row("  Split right  Ctrl+A %, Ctrl+A |,"));
        assert_eq!(t[4], row("               Ctrl+Shift+D"));
        assert_eq!(t[5], row(""));
        assert!(t[7].starts_with("└ q: close ─"), "all of it shows: {t:?}");
        // A value with no blank goes on where it must, not after its label.
        let mut f = Frame::new(30, 8);
        let mut p = Pager::new("About", vec![Line::text("Socket  /tmp/pitter-501/default")], true);
        p.draw(&mut f, &Colors::default());
        let t = text_of(&f);
        assert_eq!(t[1], format!("│ {:<26} │", "Socket  /tmp/pitter-501/de"));
        assert_eq!(t[2], format!("│ {:<26} │", "        fault"));
    }

    /// About is a box as big as its text, centred; any key or click closes
    /// it.
    #[test]
    fn about_is_a_box_any_key_closes() {
        let mut f = Frame::new(40, 10);
        let mut p = Pager::new("About pitter", vec![Line::heading("pitter 1.0"), Line::text("a line")], false);
        p.draw(&mut f, &Colors::default());
        let t = text(&f);
        assert_eq!(t[3], format!("          ┌ About pitter {}┐", "─".repeat(4)));
        assert_eq!(t[4], format!("          │ {:<16} │", "pitter 1.0"));
        assert_eq!(t[6], format!("          └ any key: close {}┘", "─".repeat(2)));
        assert!(f.cell(12, 4).attrs & Attrs::BOLD != 0, "the heading is bold");
        assert_eq!(p.key(KeyCode::Char('x'), Mods::default()), Outcome::Close);
        assert_eq!(p.mouse(&mouse(MouseEventKind::Press, MouseButton::Left, 1, 1)), Outcome::Close);
    }
}
