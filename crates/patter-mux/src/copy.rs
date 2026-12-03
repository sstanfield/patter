//! Copy mode, with vi's keys (tmux's `mode-keys vi`; D-94): a cursor moved
//! by keys over a pane's screen and scrollback, a selection made from it.
//! Pure: it moves its cursor and scrolls the [`Terminal`]'s view; the
//! server shows the selection, copies it and leaves.
//!
//! The cursor keeps its row by id ([`RowId`]), so it stays on its text
//! while output scrolls the screen, and the view is held on its text too
//! ([`CopyMode::hold`]; tmux holds it the same way): what is being read
//! and selected does not run away under the cursor.

use patter_keys::{KeyCode, Mods};
use patter_vt::search::find_all;
use patter_vt::{Anchor, CellText, RowId, ScrollDelta, Selection, SelectionKind, Terminal};

/// Most matches `n` and `N` look through (the newest).
const MAX_MATCHES: usize = 10_000;

/// What a key asks of the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The cursor, the view or the selection may have changed.
    Moved,
    /// The selection was dropped (Escape with one).
    Cleared,
    /// Copy the selection and leave (`y`, Enter).
    Copy,
    /// Leave (`q`, Escape without a selection).
    Leave,
    /// Open the find prompt, to search down (`/`) or up (`?`).
    Prompt {
        /// Toward newer lines.
        down: bool,
    },
    /// Something to tell the user.
    Message(&'static str),
}

/// A cell: its row (by id) and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pos {
    row: RowId,
    col: usize,
}

/// One pane's copy mode.
#[derive(Debug)]
pub struct CopyMode {
    at: Pos,
    /// The absolute line `at` was last found on (the nearest one is taken
    /// if its row goes away).
    line: usize,
    /// Where the selection began, and how it grows.
    anchor: Option<(Pos, SelectionKind)>,
    /// A count typed before a motion (`5j`).
    count: usize,
    /// The last search: its text, and whether it went down.
    search: Option<(String, bool)>,
    /// The view as copy mode last left it: its top row and the display
    /// offset. Tells a view moved by output (offset 0 before and after,
    /// another top row) from one the user moved (the wheel).
    view: (RowId, usize),
}

impl CopyMode {
    /// Copy mode in `term`: the cursor where the terminal's is, or at the
    /// bottom left of a view scrolled back.
    pub fn new(term: &Terminal) -> Option<CopyMode> {
        let (rows, cols) = (term.size().rows as usize, term.size().cols as usize);
        let top = term.view_top();
        let c = term.cursor();
        let (line, col) =
            if term.display_offset() == 0 { (top + c.row.min(rows - 1), c.col) } else { (top + rows - 1, 0) };
        let row = term.line(line)?.id();
        let view = (term.line(top)?.id(), term.display_offset());
        Some(CopyMode { at: Pos { row, col: col.min(cols - 1) }, line, anchor: None, count: 0, search: None, view })
    }

    /// The view now: its top row and the display offset.
    fn view_now(term: &Terminal) -> Option<(RowId, usize)> {
        Some((term.line(term.view_top())?.id(), term.display_offset()))
    }

    /// Whether output moved the view since copy mode last placed it (the
    /// screen scrolled while the view followed it).
    fn moved_by_output(&self, term: &Terminal) -> bool {
        CopyMode::view_now(term).is_some_and(|now| now.0 != self.view.0 && now.1 == 0 && self.view.1 == 0)
    }

    /// Puts the view back on the rows it showed when output has scrolled
    /// the screen (call it before drawing): the text under the cursor
    /// stays where it is. Where the rows are gone (no scrollback, the
    /// alternate screen) the view cannot be held; the cursor still keeps
    /// its row for as long as it exists.
    pub fn hold(&mut self, term: &mut Terminal) {
        if self.moved_by_output(term)
            && let Some(line) = term.find_row(self.view.0)
        {
            term.scroll_to_line(line);
            self.view.1 = term.display_offset();
        }
    }

    /// The cursor's absolute line and column.
    pub fn cursor(&mut self, term: &Terminal) -> (usize, usize) {
        let last = term.line_count() - 1;
        match term.find_row(self.at.row) {
            Some(l) => self.line = l,
            None => {
                // Trimmed from a full scrollback (it was older than every
                // line left): the oldest line is the nearest. Gone some
                // other way (a clear, a resize): the line of that number.
                let trimmed = term.line(0).is_some_and(|r| self.at.row < r.id());
                self.line = if trimmed { 0 } else { self.line.min(last) };
                if let Some(r) = term.line(self.line) {
                    self.at.row = r.id();
                }
            }
        }
        // (On a wide character's first cell, whatever was written there
        // since.)
        let mut col = self.at.col.min(term.size().cols as usize - 1);
        if let Some(row) = term.line(self.line) {
            while col > 0 && row.cell(col).is_spacer() {
                col -= 1;
            }
        }
        (self.line, col)
    }

    /// The cursor in the view (row, column), keeping it in the view when
    /// the user moved the view without it (the wheel). Not when output
    /// moved it: the cursor and a selection being made stay on their text
    /// (the cursor is then shown at the view's edge nearest to it).
    pub fn in_view(&mut self, term: &Terminal) -> (usize, usize) {
        let (line, col) = self.cursor(term);
        let (top, rows) = (term.view_top(), term.size().rows as usize);
        let shown = line.clamp(top, top + rows - 1);
        if !self.moved_by_output(term) {
            self.put(term, shown, col);
            self.seen(term);
        }
        (shown - top, col)
    }

    /// The view is where copy mode wants it.
    fn seen(&mut self, term: &Terminal) {
        if let Some(v) = CopyMode::view_now(term) {
            self.view = v;
        }
    }

    /// A selection is being made.
    pub fn selecting(&self) -> bool {
        self.anchor.is_some()
    }

    /// The selection from the anchor to the cursor (both cells included).
    pub fn selection(&mut self, term: &Terminal) -> Option<Selection> {
        let (mut a, kind) = self.anchor?;
        let (line, col) = self.cursor(term);
        let al = match term.find_row(a.row) {
            Some(l) => l,
            // Where it began was trimmed from the scrollback: from the
            // oldest line left.
            None => {
                let oldest = term.line(0).filter(|r| a.row < r.id())?;
                a = Pos { row: oldest.id(), col: 0 };
                self.anchor = Some((a, kind));
                0
            }
        };
        let cur = Pos { row: self.at.row, col };
        let anchor = |p: Pos, col: usize| Anchor { row: p.row, col };
        let mut s = match kind {
            SelectionKind::Block => {
                let (c0, c1) = (a.col.min(col), a.col.max(col));
                let mut s = Selection::new(kind, anchor(a, c0));
                s.extend(anchor(cur, c1 + 1));
                return Some(s);
            }
            SelectionKind::Cells | SelectionKind::Words => {
                let (lo, hi) = if (al, a.col) <= (line, col) { (a, cur) } else { (cur, a) };
                let mut s = Selection::new(SelectionKind::Cells, anchor(lo, lo.col));
                s.extend(anchor(hi, hi.col + 1));
                return Some(s);
            }
            SelectionKind::Lines => Selection::new(kind, anchor(a, a.col)),
        };
        s.extend(anchor(cur, col));
        Some(s)
    }

    /// The search `n` repeats; goes to its first match from the cursor.
    pub fn search(&mut self, term: &mut Terminal, text: &str, down: bool) -> Outcome {
        if text.is_empty() {
            return Outcome::Moved;
        }
        self.search = Some((text.to_string(), down));
        let out = self.again(term, false);
        self.seen(term);
        out
    }

    /// A key (`code` with `mods`, as the bindings see it).
    pub fn key(&mut self, term: &mut Terminal, code: KeyCode, mods: Mods) -> Outcome {
        let out = self.key_in(term, code, mods);
        self.seen(term);
        out
    }

    fn key_in(&mut self, term: &mut Terminal, code: KeyCode, mods: Mods) -> Outcome {
        if mods.alt || mods.logo {
            return Outcome::Moved;
        }
        let ch = match code {
            KeyCode::Char(c) if mods.shift && c.is_ascii_lowercase() => Some(c.to_ascii_uppercase()),
            KeyCode::Char(c) => Some(c),
            _ => None,
        };
        let ctrl = mods.ctrl;
        if !ctrl
            && let Some(d @ '0'..='9') = ch
            && (d != '0' || self.count > 0)
        {
            self.count = (self.count * 10 + (d as usize - '0' as usize)).min(99_999);
            return Outcome::Moved;
        }
        let n = std::mem::take(&mut self.count).max(1);
        let (line, col) = self.cursor(term);
        let (rows, last, top) = (term.size().rows as usize, term.line_count() - 1, term.view_top());
        match (code, ch, ctrl) {
            (KeyCode::Left, ..) | (_, Some('h'), false) => {
                let mut c = col;
                for _ in 0..n {
                    c = left(term, line, c);
                }
                self.go(term, line, c);
            }
            (KeyCode::Right, ..) | (_, Some('l'), false) => {
                let mut c = col;
                for _ in 0..n {
                    c = right(term, line, c);
                }
                self.go(term, line, c);
            }
            (KeyCode::Down, ..) | (_, Some('j'), false) => self.go(term, (line + n).min(last), col),
            (KeyCode::Up, ..) | (_, Some('k'), false) => self.go(term, line.saturating_sub(n), col),
            (KeyCode::Home, ..) | (_, Some('0'), false) => self.go(term, line, 0),
            (_, Some('^'), false) => {
                let c = (0..cols(term)).find(|&c| class(term, line, c, false) != 0).unwrap_or(0);
                self.go(term, line, c);
            }
            (KeyCode::End, ..) | (_, Some('$'), false) => {
                let c = (0..cols(term)).rev().find(|&c| class(term, line, c, false) != 0).unwrap_or(0);
                self.go(term, line, c);
            }
            (_, Some(w @ ('w' | 'W' | 'b' | 'B' | 'e' | 'E')), false) => {
                let big = w.is_ascii_uppercase();
                let mut p = (line, col);
                for _ in 0..n {
                    p = match w.to_ascii_lowercase() {
                        'w' => word_forward(term, p, big),
                        'b' => word_back(term, p, big),
                        _ => word_end(term, p, big),
                    };
                }
                self.go(term, p.0, p.1);
            }
            (_, Some('g'), false) => self.go(term, 0, 0),
            (_, Some('G'), false) => self.go(term, last, 0),
            (_, Some('H'), false) => self.go(term, top, col),
            (_, Some('M'), false) => self.go(term, top + (rows - 1) / 2, col),
            (_, Some('L'), false) => self.go(term, top + rows - 1, col),
            (_, Some('u'), true) => self.page(term, true, (rows / 2).max(1) * n),
            (_, Some('d'), true) => self.page(term, false, (rows / 2).max(1) * n),
            (KeyCode::PageUp, ..) | (_, Some('b'), true) => self.page(term, true, rows * n),
            (KeyCode::PageDown, ..) | (_, Some('f'), true) => self.page(term, false, rows * n),
            (_, Some('y'), true) => {
                term.scroll_display(ScrollDelta::Lines(n as isize));
                self.in_view(term);
            }
            (_, Some('e'), true) => {
                term.scroll_display(ScrollDelta::Lines(-(n as isize)));
                self.in_view(term);
            }
            (_, Some(' '), false) => self.anchor = Some((self.at_col(col), SelectionKind::Cells)),
            (_, Some('v'), false) => return self.toggle(col, SelectionKind::Cells),
            (_, Some('V'), false) => return self.toggle(col, SelectionKind::Lines),
            (_, Some('v'), true) => return self.toggle(col, SelectionKind::Block),
            (_, Some('o'), false) => {
                if let Some((a, kind)) = self.anchor
                    && let Some(al) = term.find_row(a.row)
                {
                    self.anchor = Some((self.at_col(col), kind));
                    self.go(term, al, a.col);
                }
            }
            (KeyCode::Enter | KeyCode::KpEnter, ..) | (_, Some('y'), false) => return Outcome::Copy,
            (KeyCode::Escape, ..) | (_, Some('c'), true) => {
                return if self.anchor.take().is_some() && !ctrl { Outcome::Cleared } else { Outcome::Leave };
            }
            (_, Some('q'), false) => return Outcome::Leave,
            (_, Some('/'), false) => return Outcome::Prompt { down: true },
            (_, Some('?'), false) => return Outcome::Prompt { down: false },
            (_, Some('n'), false) => return self.again(term, false),
            (_, Some('N'), false) => return self.again(term, true),
            _ => {}
        }
        Outcome::Moved
    }

    fn at_col(&self, col: usize) -> Pos {
        Pos { row: self.at.row, col }
    }

    /// `v`, `V`, `ctrl+v`: a selection of `kind` from the cursor; the same
    /// key again ends it; another changes its kind.
    fn toggle(&mut self, col: usize, kind: SelectionKind) -> Outcome {
        match self.anchor {
            Some((_, k)) if k == kind => {
                self.anchor = None;
                return Outcome::Cleared;
            }
            Some((a, _)) => self.anchor = Some((a, kind)),
            None => self.anchor = Some((self.at_col(col), kind)),
        }
        Outcome::Moved
    }

    /// The cursor and the view move `by` lines together.
    fn page(&mut self, term: &mut Terminal, up: bool, by: usize) {
        let (line, col) = self.cursor(term);
        term.scroll_display(ScrollDelta::Lines(if up { by as isize } else { -(by as isize) }));
        let line = if up { line.saturating_sub(by) } else { (line + by).min(term.line_count() - 1) };
        self.go(term, line, col);
    }

    /// `n` (`reverse`: `N`): the next match of the last search.
    fn again(&mut self, term: &mut Terminal, reverse: bool) -> Outcome {
        let Some((text, down)) = self.search.clone() else { return Outcome::Message("no search yet") };
        let down = down != reverse;
        let ms = find_all(term, &text, MAX_MATCHES);
        let at = self.cursor(term);
        let m = if down {
            ms.iter().find(|m| m.start > at).or(ms.first())
        } else {
            ms.iter().rev().find(|m| m.start < at).or(ms.last())
        };
        let Some(m) = m else { return Outcome::Message("no matches") };
        self.go(term, m.start.0, m.start.1);
        Outcome::Moved
    }

    /// The cursor goes to `line`, `col`, and the view follows it.
    fn go(&mut self, term: &mut Terminal, line: usize, col: usize) {
        let line = line.min(term.line_count() - 1);
        self.put(term, line, col);
        let (top, rows) = (term.view_top(), term.size().rows as usize);
        if line < top {
            term.scroll_to_line(line);
        } else if line >= top + rows {
            term.scroll_to_line(line + 1 - rows);
        }
    }

    /// The cursor at `line`, `col` (on a wide character's first cell).
    fn put(&mut self, term: &Terminal, line: usize, col: usize) {
        let Some(row) = term.line(line) else { return };
        let mut col = col.min(cols(term) - 1);
        while col > 0 && row.cell(col).is_spacer() {
            col -= 1;
        }
        self.at = Pos { row: row.id(), col };
        self.line = line;
    }
}

fn cols(term: &Terminal) -> usize {
    term.size().cols as usize
}

/// The cell before `col` (a wide character is one step).
fn left(term: &Terminal, line: usize, col: usize) -> usize {
    let mut c = col.saturating_sub(1);
    while c > 0 && term.line(line).is_some_and(|r| r.cell(c).is_spacer()) {
        c -= 1;
    }
    c
}

/// The cell after `col` (a wide character is one step).
fn right(term: &Terminal, line: usize, col: usize) -> usize {
    let last = cols(term) - 1;
    let mut c = (col + 1).min(last);
    while c < last && term.line(line).is_some_and(|r| r.cell(c).is_spacer()) {
        c += 1;
    }
    if term.line(line).is_some_and(|r| r.cell(c).is_spacer()) { col } else { c }
}

/// What a cell holds, as vi tells words apart: 0 blank, 1 punctuation,
/// 2 a word's character (letters, digits, `_`, anything not ASCII). With
/// `big` (`W`, `B`, `E`) only blanks separate words.
fn class(term: &Terminal, line: usize, col: usize, big: bool) -> u8 {
    let Some(row) = term.line(line) else { return 0 };
    let mut c = col;
    while c > 0 && row.cell(c).is_spacer() {
        c -= 1;
    }
    let ch = match row.text(c) {
        CellText::Empty => return 0,
        CellText::Char(ch) => ch,
        CellText::Cluster(s) => s.chars().next().unwrap_or(' '),
    };
    if ch.is_whitespace() {
        0
    } else if big || ch.is_alphanumeric() || ch == '_' || !ch.is_ascii() {
        2
    } else {
        1
    }
}

/// The cell after `p`, and whether a line ended between them (a soft wrap
/// does not end one).
fn next(term: &Terminal, (l, c): (usize, usize)) -> Option<((usize, usize), bool)> {
    if c + 1 < cols(term) {
        Some(((l, c + 1), false))
    } else if l + 1 < term.line_count() {
        Some(((l + 1, 0), !term.line(l).is_some_and(|r| r.wrapped())))
    } else {
        None
    }
}

/// The cell before `p`, and whether a line ended between them.
fn prev(term: &Terminal, (l, c): (usize, usize)) -> Option<((usize, usize), bool)> {
    if c > 0 {
        Some(((l, c - 1), false))
    } else if l > 0 {
        Some(((l - 1, cols(term) - 1), !term.line(l - 1).is_some_and(|r| r.wrapped())))
    } else {
        None
    }
}

/// `w`: the start of the next word (a line's end ends a word too). With
/// no word after this one: this word's last character, as vi (not the
/// last cell of the screen, blank rows away).
fn word_forward(term: &Terminal, p: (usize, usize), big: bool) -> (usize, usize) {
    let k = class(term, p.0, p.1, big);
    // Where to stay if nothing follows.
    let mut stay = p;
    let mut p = p;
    if k != 0 {
        loop {
            let Some((q, ended)) = next(term, p) else { return p };
            p = q;
            if ended || class(term, q.0, q.1, big) != k {
                break;
            }
            stay = q;
        }
    }
    while class(term, p.0, p.1, big) == 0 {
        let Some((q, _)) = next(term, p) else { return stay };
        p = q;
    }
    p
}

/// `e`: the end of this word or the next.
fn word_end(term: &Terminal, start: (usize, usize), big: bool) -> (usize, usize) {
    let Some((mut p, _)) = next(term, start) else { return start };
    while class(term, p.0, p.1, big) == 0 {
        // No word after this one: the cursor stays.
        let Some((q, _)) = next(term, p) else { return start };
        p = q;
    }
    let k = class(term, p.0, p.1, big);
    loop {
        match next(term, p) {
            Some((q, false)) if class(term, q.0, q.1, big) == k => p = q,
            _ => return p,
        }
    }
}

/// `b`: the start of this word or the one before.
fn word_back(term: &Terminal, p: (usize, usize), big: bool) -> (usize, usize) {
    let Some((mut p, _)) = prev(term, p) else { return p };
    while class(term, p.0, p.1, big) == 0 {
        let Some((q, _)) = prev(term, p) else { return p };
        p = q;
    }
    let k = class(term, p.0, p.1, big);
    loop {
        match prev(term, p) {
            Some((q, false)) if class(term, q.0, q.1, big) == k => p = q,
            _ => return p,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use patter_vt::{GridSize, NoHost, TermOptions};

    /// A 20x4 terminal that printed `text` (with scrollback).
    fn term(text: &str) -> Terminal {
        let mut t = Terminal::new(GridSize { cols: 20, rows: 4 }, TermOptions::default());
        t.advance(text.replace('\n', "\r\n").as_bytes(), &mut NoHost);
        t
    }

    fn ch(c: char) -> (KeyCode, Mods) {
        (KeyCode::Char(c), Mods::default())
    }

    fn ctrl(c: char) -> (KeyCode, Mods) {
        (KeyCode::Char(c), Mods { ctrl: true, ..Mods::default() })
    }

    fn keys(m: &mut CopyMode, t: &mut Terminal, s: &str) -> Outcome {
        let mut out = Outcome::Moved;
        for c in s.chars() {
            let (k, mods) = ch(c);
            out = m.key(t, k, mods);
        }
        out
    }

    fn text(m: &mut CopyMode, t: &Terminal) -> String {
        m.selection(t).map(|s| s.text(t, "")).unwrap_or_default()
    }

    /// Starts at the terminal's cursor; h j k l, 0 ^ $, counts; the view
    /// follows the cursor into the scrollback and back.
    #[test]
    fn moving() {
        let mut t = term("one\ntwo\n  three four\nfive\nsix\n$ ");
        // Lines: one two "  three four" five six "$ " (6), 2 in scrollback.
        let mut m = CopyMode::new(&t).unwrap();
        assert_eq!(m.cursor(&t), (5, 2));
        keys(&mut m, &mut t, "hk");
        assert_eq!(m.cursor(&t), (4, 1));
        keys(&mut m, &mut t, "2k^");
        assert_eq!(m.cursor(&t), (2, 2));
        keys(&mut m, &mut t, "$");
        assert_eq!(m.cursor(&t), (2, 11));
        keys(&mut m, &mut t, "0");
        assert_eq!(m.cursor(&t), (2, 0));
        assert_eq!(t.display_offset(), 0);
        keys(&mut m, &mut t, "k");
        assert_eq!((m.cursor(&t), t.view_top()), ((1, 0), 1), "the view followed");
        keys(&mut m, &mut t, "g");
        assert_eq!((m.cursor(&t), t.view_top()), ((0, 0), 0));
        keys(&mut m, &mut t, "G");
        assert_eq!((m.cursor(&t), t.view_top()), ((5, 0), 2));
        keys(&mut m, &mut t, "50l");
        assert_eq!(m.cursor(&t), (5, 19), "up to the last column");
        keys(&mut m, &mut t, "H");
        assert_eq!(m.cursor(&t), (2, 19));
    }

    /// Words as vi sees them: w, b, e and the big ones; a line's end ends
    /// a word, a soft wrap does not.
    #[test]
    fn words() {
        let mut t = term("foo.bar baz\nqux aaaaaaaaaaaaaaaaaaaaaaaa end\n");
        // Line 0 "foo.bar baz"; 1 "qux aaaa..." wraps (20 columns) into 2.
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "gw");
        assert_eq!(m.cursor(&t), (0, 3), ".");
        keys(&mut m, &mut t, "w");
        assert_eq!(m.cursor(&t), (0, 4), "bar");
        keys(&mut m, &mut t, "ww");
        assert_eq!(m.cursor(&t), (1, 0), "qux, over the line's end");
        keys(&mut m, &mut t, "b");
        assert_eq!(m.cursor(&t), (0, 8), "baz");
        keys(&mut m, &mut t, "gW");
        assert_eq!(m.cursor(&t), (0, 8), "foo.bar is one big word");
        keys(&mut m, &mut t, "j0we");
        assert_eq!(m.cursor(&t), (2, 7), "the a's end on the next row");
        keys(&mut m, &mut t, "b");
        assert_eq!(m.cursor(&t), (1, 4), "and start on this one");
        keys(&mut m, &mut t, "E");
        assert_eq!(m.cursor(&t), (2, 7));
    }

    /// v, V and ctrl+v select from the anchor to the cursor, both
    /// included; `o` swaps the ends; Escape drops the selection, then
    /// leaves; y copies.
    #[test]
    fn selecting() {
        let mut t = term("alpha beta\ngamma delta\n");
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "gwv");
        assert!(m.selecting());
        assert_eq!(text(&mut m, &t), "b");
        keys(&mut m, &mut t, "e");
        assert_eq!(text(&mut m, &t), "beta");
        keys(&mut m, &mut t, "j");
        assert_eq!(text(&mut m, &t), "beta\ngamma delt");
        keys(&mut m, &mut t, "o");
        assert_eq!(m.cursor(&t), (0, 6));
        keys(&mut m, &mut t, "b");
        assert_eq!(text(&mut m, &t), "alpha beta\ngamma delt", "the other end moved");
        keys(&mut m, &mut t, "V");
        assert_eq!(text(&mut m, &t), "alpha beta\ngamma delta");
        let (k, mods) = ctrl('v');
        m.key(&mut t, k, mods);
        keys(&mut m, &mut t, "2l");
        assert_eq!(text(&mut m, &t), "pha beta\nmma delt", "a block: columns 2 to 9 of both");
        assert_eq!(keys(&mut m, &mut t, "y"), Outcome::Copy);
        assert_eq!(m.key(&mut t, KeyCode::Escape, Mods::default()), Outcome::Cleared);
        assert!(!m.selecting());
        assert_eq!(m.key(&mut t, KeyCode::Escape, Mods::default()), Outcome::Leave);
        keys(&mut m, &mut t, "v");
        assert_eq!(keys(&mut m, &mut t, "v"), Outcome::Cleared, "v again ends it");
    }

    /// `/` and `?` ask for the prompt; the search goes to the next match
    /// down or up, wrapping; n and N repeat it.
    #[test]
    fn searching() {
        let mut t = term("cat 1\ndog\ncat 2\ndog\ncat 3\n");
        let mut m = CopyMode::new(&t).unwrap();
        assert_eq!(keys(&mut m, &mut t, "n"), Outcome::Message("no search yet"));
        assert_eq!(keys(&mut m, &mut t, "?"), Outcome::Prompt { down: false });
        assert_eq!(m.search(&mut t, "cat", false), Outcome::Moved);
        assert_eq!(m.cursor(&t), (4, 0));
        keys(&mut m, &mut t, "n");
        assert_eq!((m.cursor(&t), t.view_top()), ((2, 0), 2));
        keys(&mut m, &mut t, "n");
        assert_eq!((m.cursor(&t), t.view_top()), ((0, 0), 0));
        keys(&mut m, &mut t, "n");
        assert_eq!(m.cursor(&t), (4, 0), "wrapped");
        keys(&mut m, &mut t, "N");
        assert_eq!(m.cursor(&t), (0, 0), "N goes the other way");
        assert_eq!(m.search(&mut t, "bird", true), Outcome::Message("no matches"));
    }

    /// The cursor stays on its text while output scrolls the screen, and
    /// in the view when the view moves without it.
    #[test]
    fn output_and_the_wheel() {
        let mut t = term("a\nb\nc\n");
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "k");
        assert_eq!(m.cursor(&t), (2, 0), "on c");
        t.advance(b"d\r\ne\r\nf\r\n", &mut NoHost);
        assert_eq!(m.cursor(&t), (2, 0), "still on c");
        t.scroll_display(ScrollDelta::Top);
        assert_eq!(m.in_view(&t), (2, 0));
        t.scroll_display(ScrollDelta::Bottom);
        assert_eq!(m.in_view(&t), (0, 0), "the view's top row");
        assert_eq!(m.cursor(&t), (3, 0));
        let (k, mods) = ctrl('y');
        m.key(&mut t, k, mods);
        assert_eq!((m.cursor(&t), t.view_top()), ((3, 0), 2), "ctrl+y: the view, not the cursor");
    }

    /// Review, exploratory (passes): wide characters: a step is a character, a selection takes
    /// whole characters.
    #[test]
    fn explore_wide_characters() {
        // "日本語 abc": 日 at 0-1, 本 at 2-3, 語 at 4-5, blank 6, abc 7-9.
        let mut t = term("日本語 abc\n");
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "g");
        assert_eq!(m.cursor(&t), (0, 0));
        keys(&mut m, &mut t, "l");
        assert_eq!(m.cursor(&t), (0, 2));
        keys(&mut m, &mut t, "v");
        assert_eq!(text(&mut m, &t), "本");
        keys(&mut m, &mut t, "l");
        assert_eq!(m.cursor(&t), (0, 4));
        assert_eq!(text(&mut m, &t), "本語");
        keys(&mut m, &mut t, "hh");
        assert_eq!(m.cursor(&t), (0, 0));
        assert_eq!(text(&mut m, &t), "日本", "backwards: the anchor's character is in");
        keys(&mut m, &mut t, "vw");
        assert_eq!(m.cursor(&t), (0, 7), "abc");
        keys(&mut m, &mut t, "b");
        assert_eq!(m.cursor(&t), (0, 0));
        keys(&mut m, &mut t, "e");
        assert_eq!(m.cursor(&t), (0, 4), "on 語, not on its second cell");
        keys(&mut m, &mut t, "$");
        assert_eq!(m.cursor(&t), (0, 9));
        // A rectangle over the first cells of wide characters takes them whole.
        let mut t = term("日本語\nabcdef\n");
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "gl");
        let (k, mods) = ctrl('v');
        m.key(&mut t, k, mods);
        keys(&mut m, &mut t, "j");
        assert_eq!(m.cursor(&t), (1, 2));
        assert_eq!(text(&mut m, &t), "本\nc");
    }

    /// Review, exploratory (passes): selections at the edges: the last column, backwards, a
    /// rectangle and lines made upwards.
    #[test]
    fn explore_selection_edges() {
        // Row 0 is full (20 columns), not wrapped.
        let mut t = term("aaaaaaaaaaaaaaaaaaab\nalpha beta\ngamma delta\n");
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "g$");
        assert_eq!(m.cursor(&t), (0, 19));
        keys(&mut m, &mut t, "v");
        assert_eq!(text(&mut m, &t), "b");
        keys(&mut m, &mut t, "j");
        assert_eq!(m.cursor(&t), (1, 19));
        assert_eq!(text(&mut m, &t), "b\nalpha beta");
        keys(&mut m, &mut t, "v");
        // Backwards over a line's end: from (2, 4) up to (1, 6).
        keys(&mut m, &mut t, "Gk04lvk2l");
        assert_eq!(m.cursor(&t), (1, 6));
        assert_eq!(text(&mut m, &t), "beta\ngamma");
        keys(&mut m, &mut t, "v");
        // A rectangle made up and to the left: columns 2 to 9 of both.
        keys(&mut m, &mut t, "j09l");
        let (k, mods) = ctrl('v');
        m.key(&mut t, k, mods);
        keys(&mut m, &mut t, "k7h");
        assert_eq!(m.cursor(&t), (1, 2));
        assert_eq!(text(&mut m, &t), "pha beta\nmma delt");
        m.key(&mut t, k, mods);
        // Lines, upwards.
        keys(&mut m, &mut t, "jVk");
        assert_eq!(text(&mut m, &t), "alpha beta\ngamma delta");
        // `o` in a rectangle and back.
        keys(&mut m, &mut t, "V0v3lo");
        assert_eq!(m.cursor(&t), (1, 0));
        assert_eq!(text(&mut m, &t), "alph");
    }

    /// Review, exploratory (passes): counts, and motions at the first and last lines.
    #[test]
    fn explore_counts_and_ends() {
        let mut t = term("one two three four five six\nx\n");
        // 20 columns: "one two three four f" wraps into "ive six"; then "x".
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "g10l");
        assert_eq!(m.cursor(&t), (0, 10));
        keys(&mut m, &mut t, "0");
        assert_eq!(m.cursor(&t), (0, 0));
        keys(&mut m, &mut t, "3w");
        assert_eq!(m.cursor(&t), (0, 14), "four");
        keys(&mut m, &mut t, "w");
        assert_eq!(m.cursor(&t), (0, 19), "five, begun on the last column");
        keys(&mut m, &mut t, "e");
        assert_eq!(m.cursor(&t), (1, 2), "its end is on the next row");
        keys(&mut m, &mut t, "2b");
        assert_eq!(m.cursor(&t), (0, 14));
        keys(&mut m, &mut t, "99999999999999999999k9999h");
        assert_eq!(m.cursor(&t), (0, 0));
        keys(&mut m, &mut t, "bhk");
        assert_eq!(m.cursor(&t), (0, 0));
        keys(&mut m, &mut t, "99j");
        assert_eq!(m.cursor(&t), (3, 0));
        keys(&mut m, &mut t, "G$wle");
        assert_eq!(m.cursor(&t).0, 3, "still on the last line");
        for (k, mods) in [ctrl('d'), ctrl('f'), ctrl('e'), ctrl('u'), ctrl('b'), ctrl('y')] {
            m.key(&mut t, k, mods);
            let (l, c) = m.cursor(&t);
            assert!(l < t.line_count() && c < 20);
        }
        // An empty terminal.
        let mut t = Terminal::new(GridSize { cols: 2, rows: 1 }, TermOptions::default());
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "hjklwbeWBE0^$gGHMLvVoy5j3wnN");
        let (l, c) = m.cursor(&t);
        assert!(l == 0 && c < 2);
    }

    /// Review R6: `w` and `e` with no word after the cursor. vi leaves the
    /// cursor on the last word (its last character); here it goes to the
    /// bottom right cell of the screen, blank rows away.
    #[test]
    fn w_and_e_after_the_last_word() {
        let mut t = term("one two\n");
        // Line 0 "one two"; lines 1 to 3 blank.
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "gw");
        assert_eq!(m.cursor(&t), (0, 4), "two");
        keys(&mut m, &mut t, "w");
        assert_eq!(m.cursor(&t), (0, 6), "no next word: the last word's end, as vi");
        keys(&mut m, &mut t, "e");
        assert_eq!(m.cursor(&t), (0, 6), "no next word");
    }

    /// Review R4: as the server's frame calls it (`in_view` for each frame):
    /// output that scrolls the screen while copy mode is on must leave the
    /// cursor and a selection being made on their text (D-94: "it stays on
    /// its text while output scrolls"; tmux holds the view still).
    #[test]
    fn output_while_selecting_keeps_the_selection() {
        let mut t = term("a\nb\nc\n");
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "kkV");
        assert_eq!(m.cursor(&t), (1, 0));
        assert_eq!(text(&mut m, &t), "b");
        // Four more lines: "b" is in the scrollback now.
        t.advance(b"d\r\ne\r\nf\r\ng\r\n", &mut NoHost);
        m.in_view(&t); // a frame is drawn
        assert_eq!(m.cursor(&t), (1, 0), "still on b");
        assert_eq!(text(&mut m, &t), "b", "the selection is what was selected");
    }

    /// Review R5: rows trimmed from a full scrollback while copy mode is on.
    #[test]
    fn scrollback_trimmed_under_the_cursor() {
        let mut t = Terminal::new(
            GridSize { cols: 20, rows: 4 },
            TermOptions { scrollback_lines: 5, ..TermOptions::default() },
        );
        t.advance(b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n", &mut NoHost);
        // Lines 1..5 in the scrollback (5), 6 7 8 and a blank on screen.
        assert_eq!(t.line_count(), 9);
        let mut m = CopyMode::new(&t).unwrap();
        keys(&mut m, &mut t, "g3jv");
        assert_eq!(m.cursor(&t), (3, 0), "on 4");
        // Two more lines: 1 and 2 are trimmed, 4 is line 1 now.
        t.advance(b"9\r\n10\r\n", &mut NoHost);
        assert_eq!(m.cursor(&t), (1, 0), "still on 4");
        assert_eq!(text(&mut m, &t), "4");
        // Five more: 4 itself is gone. The nearest line left is the oldest.
        t.advance(b"11\r\n12\r\n13\r\n14\r\n15\r\n", &mut NoHost);
        let _ = m.selection(&t);
        assert_eq!(m.cursor(&t), (0, 0), "the oldest line");
    }

    /// Review, exploratory: random keys and output, a small scrollback,
    /// resizes: the cursor stays inside, nothing panics.
    #[test]
    fn explore_random_keys() {
        struct Rng(u64);
        impl Rng {
            fn below(&mut self, n: u64) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0 % n.max(1)
            }
        }
        let mut rng = Rng(0x1357_9bdf_2468_ace1);
        let all = "hjklwbeWBE0^$gGHMLvVoy /?nN123459q";
        let texts: [&[u8]; 8] = [
            b"word another\r\n",
            "日本語 テスト e\u{301}\r\n".as_bytes(),
            b"\r\n",
            b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n",
            b"\x1b[?1049h",
            b"\x1b[?1049l",
            b"\x1b[2J\x1b[H",
            "x\t\u{1f600}y  z.z,z\r\n".as_bytes(),
        ];
        for round in 0..300 {
            let size = GridSize { cols: 2 + rng.below(12) as u16, rows: 1 + rng.below(5) as u16 };
            let mut t =
                Terminal::new(size, TermOptions { scrollback_lines: rng.below(8) as usize, ..TermOptions::default() });
            for _ in 0..rng.below(10) {
                t.advance(texts[rng.below(4) as usize], &mut NoHost);
            }
            let Some(mut m) = CopyMode::new(&t) else { panic!("round {round}: no copy mode") };
            for _ in 0..120 {
                match rng.below(12) {
                    0 => t.advance(texts[rng.below(texts.len() as u64) as usize], &mut NoHost),
                    1 => t.resize(GridSize { cols: 2 + rng.below(12) as u16, rows: 1 + rng.below(5) as u16 }),
                    2 => t.scroll_display(ScrollDelta::Lines(rng.below(7) as isize - 3)),
                    3 => {
                        let c = ['u', 'd', 'b', 'f', 'y', 'e', 'v', 'c'][rng.below(8) as usize];
                        let (k, mods) = ctrl(c);
                        m.key(&mut t, k, mods);
                    }
                    4 => {
                        let k = [
                            KeyCode::Left,
                            KeyCode::Right,
                            KeyCode::Up,
                            KeyCode::Down,
                            KeyCode::Home,
                            KeyCode::End,
                            KeyCode::PageUp,
                            KeyCode::PageDown,
                            KeyCode::Escape,
                            KeyCode::Enter,
                        ][rng.below(10) as usize];
                        m.key(&mut t, k, Mods::default());
                    }
                    5 => {
                        m.search(&mut t, ["a", "z", "日", "word", ""][rng.below(5) as usize], rng.below(2) == 0);
                    }
                    _ => {
                        let c = all.chars().nth(rng.below(all.chars().count() as u64) as usize).unwrap();
                        let (k, mods) = ch(c);
                        m.key(&mut t, k, mods);
                    }
                }
                let (cols, rows) = (t.size().cols as usize, t.size().rows as usize);
                let (l, c) = m.cursor(&t);
                assert!(l < t.line_count() && c < cols, "round {round}: {l},{c}");
                let (vr, vc) = m.in_view(&t);
                assert!(vr < rows && vc < cols, "round {round}: view {vr},{vc}");
                assert!(!t.line(m.cursor(&t).0).unwrap().cell(m.cursor(&t).1).is_spacer() || m.cursor(&t).1 == 0);
                if let Some(s) = m.selection(&t) {
                    let _ = s.text(&t, "");
                    let mut g = patter_session::gestures::Gestures::default();
                    g.set_selection(s);
                    let _ = g.spans(&t, " ");
                }
            }
        }
    }
}
