//! Draws terminal panes into another terminal with escape sequences: the
//! renderer of a multiplexer that runs inside a terminal (pitter, as tmux
//! does), where patter's other renderers draw pixels.
//!
//! - A [`Frame`] is what one client sees: a grid of [`VCell`]s the size of
//!   its terminal, composed from panes ([`Frame::put_pane`] copies a
//!   `patter_vt::Terminal`'s visible rows), dividers and a status row
//!   ([`Frame::put_str`]).
//! - A [`VtRenderer`] remembers what the client shows and writes only the
//!   difference to the next frame: cursor moves, SGR changes as small as
//!   they can be, OSC 8 links, erase-to-end for blank tails; the whole
//!   frame wrapped in synchronized output (mode 2026) where the terminal
//!   has it.
//! - [`Caps`] says what the outer terminal can show; what it lacks is
//!   degraded (nearest color, plain underline), never sent blind.
//!
//! The outer terminal may measure a character's width differently from
//! `patter-vt` (an emoji sequence, an ambiguous character): after any cell
//! that is not plain ASCII the cursor is placed explicitly, so a
//! disagreement costs one misdrawn cell and never shifts the rest of the
//! row ([`Caps::same_widths`] skips that when the outer terminal is
//! patter).
//!
//! Text from a pane never reaches the outer terminal as a control: cells
//! holding a C0 or C1 control are drawn as U+FFFD, and link targets lose
//! control characters (the pane's program must not be able to send the
//! outer terminal sequences of its own).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod color;

use std::sync::Arc;

use patter_vt::{Attrs, Cell, CellText, Color, ColorKind, CursorShape, Hyperlink, Terminal, UnderlineStyle};

pub use color::Depth;

/// What the outer terminal can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    /// Colors.
    pub depth: Depth,
    /// Curly, dotted, dashed and double underlines (`SGR 4:n`).
    pub underline_styles: bool,
    /// Underline colors (`SGR 58`).
    pub underline_color: bool,
    /// Overline (`SGR 53`).
    pub overline: bool,
    /// OSC 8 hyperlinks.
    pub hyperlinks: bool,
    /// Synchronized output (mode 2026).
    pub sync: bool,
    /// The outer terminal measures characters as `patter-vt` does (it is
    /// patter, with the same Unicode version): no explicit cursor
    /// placement after wide characters and clusters.
    pub same_widths: bool,
}

impl Caps {
    /// patter itself: everything, same widths.
    pub const PATTER: Caps = Caps {
        depth: Depth::True,
        underline_styles: true,
        underline_color: true,
        overline: true,
        hyperlinks: true,
        sync: true,
        same_widths: true,
    };

    /// A 256-color xterm.
    pub const XTERM_256: Caps = Caps {
        depth: Depth::C256,
        underline_styles: false,
        underline_color: false,
        overline: false,
        hyperlinks: true,
        sync: true,
        same_widths: false,
    };

    /// A 16-color terminal with nothing else (the Linux console, an old
    /// xterm).
    pub const BASIC: Caps = Caps {
        depth: Depth::C16,
        underline_styles: false,
        underline_color: false,
        overline: false,
        hyperlinks: false,
        sync: false,
        same_widths: false,
    };

    /// What a terminal that answered XTVERSION (`DCS > | text ST`) with
    /// `text` can show beyond what `TERM` said: the modern terminals that
    /// answer have everything but the same widths; xterm has 24-bit
    /// colors. Others (tmux, unknown names) leave it as it was. `TERM` and
    /// `COLORTERM` are often lost on the way (ssh, sudo), the answer is not.
    pub fn refine(self, text: &str) -> Caps {
        let t = text.trim().to_ascii_lowercase();
        let modern = ["patter", "pitter", "kitty", "wezterm", "foot", "ghostty", "contour", "iterm2"];
        if modern.iter().any(|m| t.starts_with(m)) {
            Caps { depth: Depth::True, same_widths: self.same_widths, ..Caps::PATTER }
        } else if t.starts_with("xterm") {
            Caps { depth: Depth::True, ..self }
        } else {
            self
        }
    }

    /// A first guess from `TERM` and `COLORTERM` (the answer to XTVERSION
    /// at attach refines it: [`Caps::refine`]).
    pub fn from_env(term: &str, colorterm: &str) -> Caps {
        let modern = ["patter", "xterm-kitty", "wezterm", "foot", "xterm-ghostty", "alacritty", "contour"];
        let is_modern = modern.iter().any(|m| term == *m || term.starts_with(&format!("{m}-")));
        let truecolor = matches!(colorterm, "truecolor" | "24bit") || is_modern;
        let depth = if truecolor {
            Depth::True
        } else if term.contains("256color") {
            Depth::C256
        } else {
            Depth::C16
        };
        let console = term == "linux" || term == "vt100" || term == "vt220" || term == "dumb";
        Caps {
            depth,
            underline_styles: is_modern,
            underline_color: is_modern,
            overline: is_modern,
            hyperlinks: !console,
            sync: !console,
            same_widths: false,
        }
    }
}

/// The text of a cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Text {
    /// Nothing (drawn as a space); also the right half of a wide character.
    #[default]
    Empty,
    /// One code point.
    Char(char),
    /// A grapheme cluster of several.
    Cluster(Box<str>),
}

/// One cell of what a client sees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VCell {
    /// Its text.
    pub text: Text,
    /// A wide character: the next cell is its right half.
    pub wide: bool,
    /// The right half of a wide character (drawn by the left one).
    pub spacer: bool,
    /// Foreground.
    pub fg: Color,
    /// Background.
    pub bg: Color,
    /// SGR attributes (`patter_vt::Attrs`' bits inside `Attrs::SGR_MASK`).
    pub attrs: u16,
    /// Underline color (`Color::DEFAULT`: the foreground's).
    pub underline_color: Color,
    /// OSC 8 link.
    pub link: Option<Arc<Hyperlink>>,
}

impl VCell {
    /// An empty cell with default colors.
    pub const BLANK: VCell = VCell {
        text: Text::Empty,
        wide: false,
        spacer: false,
        fg: Color::DEFAULT,
        bg: Color::DEFAULT,
        attrs: 0,
        underline_color: Color::DEFAULT,
        link: None,
    };

    /// A narrow character with these colors and attributes.
    pub fn styled(ch: char, fg: Color, bg: Color, attrs: u16) -> VCell {
        VCell { text: Text::Char(ch), fg, bg, attrs, ..VCell::BLANK }
    }

    /// Blank with the default background, no attributes and no link: what
    /// erasing to the end of a line leaves.
    fn is_erased(&self) -> bool {
        matches!(self.text, Text::Empty | Text::Char(' '))
            && !self.wide
            && !self.spacer
            && self.bg.is_default()
            && self.attrs == 0
            && self.link.is_none()
    }

    /// Plain ASCII (its width is the same in every terminal).
    fn is_ascii(&self) -> bool {
        match self.text {
            Text::Empty => true,
            Text::Char(c) => (' '..='~').contains(&c),
            Text::Cluster(_) => false,
        }
    }
}

/// What a client sees: a grid of cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    cols: usize,
    rows: usize,
    cells: Vec<VCell>,
}

impl Frame {
    /// A blank frame.
    pub fn new(cols: usize, rows: usize) -> Frame {
        Frame { cols, rows, cells: vec![VCell::BLANK; cols * rows] }
    }

    /// Columns.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Row `r`'s cells.
    pub fn row(&self, r: usize) -> &[VCell] {
        &self.cells[r * self.cols..(r + 1) * self.cols]
    }

    /// The cell at `col`, `row`.
    pub fn cell(&self, col: usize, row: usize) -> &VCell {
        &self.cells[row * self.cols + col]
    }

    /// The cell at `col`, `row`, to change. Keep wide pairs whole: a wide
    /// cell needs its spacer after it.
    pub fn cell_mut(&mut self, col: usize, row: usize) -> &mut VCell {
        &mut self.cells[row * self.cols + col]
    }

    /// Everything blank again.
    pub fn clear(&mut self) {
        self.cells.fill(VCell::BLANK);
    }

    /// Copies `term`'s visible rows (its scrollback view included) into the
    /// rectangle at `at` (column, row) of `size` cells. A wide character cut
    /// by the rectangle's edge becomes a blank.
    pub fn put_pane(&mut self, term: &Terminal, at: (usize, usize), size: (usize, usize)) {
        let reverse = term.modes().reverse_video;
        let t = term.size();
        let cols = size.0.min(self.cols.saturating_sub(at.0));
        let rows = size.1.min(self.rows.saturating_sub(at.1)).min(t.rows as usize);
        for vr in 0..rows {
            let row = term.display_row(vr);
            let base = (at.1 + vr) * self.cols + at.0;
            for c in 0..cols {
                let cell = if c < row.len() { row.cell(c) } else { Cell::DEFAULT };
                let mut v = VCell {
                    text: match row.text_of(cell.ch) {
                        CellText::Empty => Text::Empty,
                        CellText::Char(ch) => Text::Char(ch),
                        CellText::Cluster(s) => Text::Cluster(s.into()),
                    },
                    wide: cell.is_wide(),
                    spacer: cell.is_spacer(),
                    fg: cell.fg,
                    bg: cell.bg,
                    attrs: cell.attrs.0 & Attrs::SGR_MASK & !Attrs::WRAP_PAD,
                    underline_color: Color::DEFAULT,
                    link: None,
                };
                if let Some(e) = row.extra(&cell) {
                    v.underline_color = e.underline_color;
                    v.link = e.link.clone();
                }
                if reverse {
                    v.attrs ^= Attrs::INVERSE;
                }
                // A wide character whose other half is outside the rectangle.
                if (v.wide && c + 1 >= cols) || (v.spacer && c == 0) {
                    v = VCell { bg: v.bg, attrs: v.attrs & Attrs::INVERSE, ..VCell::BLANK };
                }
                self.cells[base + c] = v;
            }
        }
    }

    /// Writes `text` from `col` on row `row` in the style of `style` (its
    /// text is ignored), at most `max` columns; returns the columns used.
    /// Wide characters take two; one that does not fit ends the text.
    pub fn put_str(&mut self, col: usize, row: usize, text: &str, style: &VCell, max: usize) -> usize {
        if row >= self.rows {
            return 0;
        }
        let end = (col + max).min(self.cols);
        let mut x = col;
        for ch in text.chars() {
            let w = patter_unicode::width(ch).cells(false) as usize;
            if w == 0 || ch.is_control() {
                continue;
            }
            if x + w > end {
                break;
            }
            let base = row * self.cols;
            self.split_pairs(row, x, x + w);
            self.cells[base + x] = VCell { text: Text::Char(ch), wide: w == 2, spacer: false, ..style.clone() };
            if w == 2 {
                self.cells[base + x + 1] = VCell { text: Text::Empty, wide: false, spacer: true, ..style.clone() };
            }
            x += w;
        }
        x - col
    }

    /// Fills a rectangle with copies of `cell` (narrow).
    pub fn fill(&mut self, at: (usize, usize), size: (usize, usize), cell: &VCell) {
        let end = (at.0 + size.0).min(self.cols);
        for r in at.1..(at.1 + size.1).min(self.rows) {
            self.split_pairs(r, at.0, end);
            for c in at.0..end {
                self.cells[r * self.cols + c] = cell.clone();
            }
        }
    }

    /// Before cells `[a, b)` of `row` are overwritten: a wide character
    /// with one half inside and one outside loses the outside half too (a
    /// blank in its colors), as in a terminal. Half a pair left behind was
    /// drawn as the whole character over what was written, or never drawn.
    fn split_pairs(&mut self, row: usize, a: usize, b: usize) {
        let base = row * self.cols;
        let blank = |v: &VCell| VCell { bg: v.bg, attrs: v.attrs & Attrs::INVERSE, ..VCell::BLANK };
        if a < b && a > 0 && a < self.cols && self.cells[base + a].spacer {
            self.cells[base + a - 1] = blank(&self.cells[base + a - 1]);
        }
        if a < b && b < self.cols && self.cells[base + b].spacer {
            self.cells[base + b] = blank(&self.cells[base + b]);
        }
    }
}

/// Where the cursor is and how it looks; `None` to a renderer: hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorState {
    /// Column on the client's screen.
    pub col: usize,
    /// Row on the client's screen.
    pub row: usize,
    /// Shape.
    pub shape: CursorShape,
    /// Blinking.
    pub blinking: bool,
    /// Shown with this shape and blinking; else in the outer terminal's
    /// own style (`CSI 0 q`): a pane's program that never chose one, which
    /// would otherwise replace the user's cursor with a block.
    pub styled: bool,
}

/// The cursor of `term` drawn with its top-left at `at`, if it is visible
/// and inside the view (a scrolled-back view may hide it).
pub fn pane_cursor(term: &Terminal, at: (usize, usize)) -> Option<CursorState> {
    let c = term.cursor();
    if !c.visible {
        return None;
    }
    let row = c.row + term.display_offset();
    let size = term.size();
    if row >= size.rows as usize {
        return None;
    }
    Some(CursorState {
        col: at.0 + c.col.min(size.cols as usize - 1),
        row: at.1 + row,
        shape: c.shape,
        blinking: c.blinking,
        styled: c.styled,
    })
}

/// The SGR state at the outer terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pen {
    fg: Color,
    bg: Color,
    attrs: u16,
    ul: Color,
}

impl Pen {
    const DEFAULT: Pen = Pen { fg: Color::DEFAULT, bg: Color::DEFAULT, attrs: 0, ul: Color::DEFAULT };
}

/// Draws frames into one client's terminal, as differences from what it
/// shows.
#[derive(Debug)]
pub struct VtRenderer {
    caps: Caps,
    /// What the client shows; `None`: not known (the next frame clears and
    /// draws everything).
    shown: Option<Frame>,
    /// The SGR state there; `None`: not known.
    pen: Option<Pen>,
    /// The link open there.
    link: Option<Arc<Hyperlink>>,
    /// Where the cursor is, if known.
    at: Option<(usize, usize)>,
    /// The cursor as last shown (`None`: hidden); unknown at first.
    cursor: Option<Option<CursorState>>,
    /// The cursor style last sent (DECSCUSR's number), if known.
    style: Option<u8>,
    /// Bytes of link addresses written in this frame.
    link_bytes: usize,
    /// Cells of this frame drawn without their link.
    unlinked: Vec<(usize, usize)>,
}

/// The longest link address passed on to the outer terminal (VTE's limit;
/// longer ones are not links there either).
const LINK_MAX: usize = 2083;
/// Bytes of link addresses one frame writes at most; cells past it are
/// drawn without their link, and get it in a later frame.
const LINK_BUDGET: usize = 256 * 1024;
/// Characters of a link's id passed on.
const ID_MAX: usize = 250;

/// Unchanged cells between two changed ones that are rewritten anyway
/// rather than jumped over (a cursor move costs about this much).
const GAP: usize = 8;

impl VtRenderer {
    /// A renderer for a terminal with `caps` that shows nothing known yet.
    pub fn new(caps: Caps) -> VtRenderer {
        VtRenderer {
            caps,
            shown: None,
            pen: None,
            link: None,
            at: None,
            cursor: None,
            style: None,
            link_bytes: 0,
            unlinked: Vec::new(),
        }
    }

    /// The capabilities.
    pub fn caps(&self) -> Caps {
        self.caps
    }

    /// New capabilities (after queries at attach): everything is drawn
    /// again.
    pub fn set_caps(&mut self, caps: Caps) {
        self.caps = caps;
        self.invalidate();
    }

    /// Forgets what the client shows (it was resized, or something else
    /// wrote to it): the next frame clears it and draws everything.
    pub fn invalidate(&mut self) {
        self.shown = None;
        self.pen = None;
        self.link = None;
        self.at = None;
        self.cursor = None;
        self.style = None;
    }

    /// Writes to `out` what turns the client's screen into `frame`, then
    /// places the cursor (`None`: hidden). Writes nothing if nothing
    /// changed.
    pub fn render(&mut self, frame: &Frame, cursor: Option<CursorState>, out: &mut Vec<u8>) {
        // An unstyled cursor's shape is not shown: not a change.
        let cursor =
            cursor.map(|c| if c.styled { c } else { CursorState { shape: CursorShape::Block, blinking: false, ..c } });
        let start = out.len();
        let mut body = Vec::new();
        let full = match &self.shown {
            Some(s) => s.cols != frame.cols || s.rows != frame.rows,
            None => true,
        };
        if full {
            // What the screen's last user may have left on, and what would
            // make the cells written here land elsewhere: the line-drawing
            // character set, insert mode, origin mode, a scroll region, a
            // link left open. And no wrapping at the right edge: every cell
            // is placed, and a character this terminal draws wider than
            // the frame has it (an ambiguous-width one in a terminal set
            // for East Asian text) would wrap into the next row from the
            // last column, or scroll the screen from the last cell.
            // (pitter's client turns wrapping on again when it leaves.)
            body.extend_from_slice(b"\x0f\x1b(B\x1b[4l\x1b[?6l\x1b[r\x1b[?7l");
            if self.caps.hyperlinks {
                body.extend_from_slice(b"\x1b]8;;\x1b\\");
            }
            // Reset the pen first: erasing uses the current background.
            body.extend_from_slice(b"\x1b[0m\x1b[H\x1b[2J");
            self.pen = Some(Pen::DEFAULT);
            self.link = None;
            self.at = Some((0, 0));
            self.shown = Some(Frame::new(frame.cols, frame.rows));
        }
        let shown = self.shown.take().expect("set above");
        self.link_bytes = 0;
        self.unlinked.clear();
        for r in 0..frame.rows {
            let (old, new) = (shown.row(r), frame.row(r));
            if old != new {
                self.draw_row(r, old, new, &mut body);
            }
        }
        self.close_link(&mut body);
        let mut now = frame.clone();
        // Cells drawn without their link: remembered so, and drawn with it
        // by a later frame.
        for (x, r) in self.unlinked.drain(..) {
            now.cell_mut(x, r).link = None;
        }
        self.shown = Some(now);
        let cursor_changed = self.cursor != Some(cursor);
        if body.is_empty() && !cursor_changed {
            return;
        }
        let sync = self.caps.sync && !body.is_empty();
        if sync {
            out.extend_from_slice(b"\x1b[?2026h");
        }
        // Without synchronized output the cursor would be seen jumping.
        let was_visible = matches!(self.cursor, Some(Some(_)) | None);
        if !sync && !body.is_empty() && was_visible {
            out.extend_from_slice(b"\x1b[?25l");
            self.cursor = Some(None);
        }
        out.extend_from_slice(&body);
        self.place_cursor(cursor, out);
        if sync {
            out.extend_from_slice(b"\x1b[?2026l");
        }
        debug_assert!(out.len() > start);
    }

    fn place_cursor(&mut self, cursor: Option<CursorState>, out: &mut Vec<u8>) {
        let before = self.cursor;
        match cursor {
            Some(c) => {
                if self.at != Some((c.col, c.row)) {
                    cup(c.col, c.row, out);
                    self.at = Some((c.col, c.row));
                }
                // The style as last sent, kept apart from whether the cursor
                // is shown: hiding it while a frame is drawn (no synchronized
                // output) sent the style again every frame.
                let n = if c.styled {
                    let base: u8 = match c.shape {
                        CursorShape::Block => 1,
                        CursorShape::Underline => 3,
                        CursorShape::Bar => 5,
                    };
                    base + u8::from(!c.blinking)
                } else {
                    0
                };
                if self.style != Some(n) {
                    out.extend_from_slice(format!("\x1b[{n} q").as_bytes());
                    self.style = Some(n);
                }
                if !matches!(before, Some(Some(_))) {
                    out.extend_from_slice(b"\x1b[?25h");
                }
            }
            None => {
                if before != Some(None) {
                    out.extend_from_slice(b"\x1b[?25l");
                }
            }
        }
        self.cursor = Some(cursor);
    }

    /// Rewrites the parts of row `r` that differ.
    fn draw_row(&mut self, r: usize, old: &[VCell], new: &[VCell], out: &mut Vec<u8>) {
        let cols = new.len();
        // Changed spans, joined across short gaps.
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut c = 0;
        while c < cols {
            if old[c] == new[c] {
                c += 1;
                continue;
            }
            let mut a = c;
            // Start at the left half of a wide character.
            if new[a].spacer && a > 0 {
                a -= 1;
            }
            let mut b = c;
            while b + 1 < cols && old[b + 1] != new[b + 1] {
                b += 1;
            }
            if new[b].wide && b + 1 < cols {
                b += 1;
            }
            match spans.last_mut() {
                Some(last) if a <= last.1 + GAP => last.1 = last.1.max(b),
                _ => spans.push((a, b)),
            }
            c = b + 1;
        }
        // From here on the new row is blank: erased with one EL, not written.
        let mut tail = cols;
        while tail > 0 && new[tail - 1].is_erased() {
            tail -= 1;
        }
        for (a, b) in spans {
            let erase_from = (b + 1 >= tail).then_some(tail.max(a));
            // Already blank there: nothing to erase.
            let erase_from = erase_from.filter(|&t| old[t..] != new[t..] || t < a);
            let end = erase_from.unwrap_or(b + 1);
            let mut x = a;
            while x < end {
                let cell = &new[x];
                if cell.spacer {
                    x += 1;
                    continue;
                }
                if self.at != Some((x, r)) {
                    cup(x, r, out);
                }
                if !self.set_link(cell.link.as_ref(), out) {
                    self.unlinked.push((x, r));
                }
                self.set_pen(cell, out);
                push_text(cell, out);
                let w = if cell.wide { 2 } else { 1 };
                x += w;
                // Past the last column the cursor waits (pending wrap):
                // place it explicitly next time; also after a character
                // whose width the outer terminal may see differently.
                self.at = if x >= cols || (!cell.is_ascii() && !self.caps.same_widths) { None } else { Some((x, r)) };
            }
            if let Some(t) = erase_from
                && t < cols
            {
                if self.at != Some((t, r)) {
                    cup(t, r, out);
                }
                self.set_link(None, out);
                self.set_pen(&VCell::BLANK, out);
                out.extend_from_slice(b"\x1b[K");
                self.at = Some((t, r));
            }
            if erase_from.is_some() {
                break;
            }
        }
    }

    fn close_link(&mut self, out: &mut Vec<u8>) {
        self.set_link(None, out);
    }

    /// Opens `link` (or closes the open one) for the cells that follow;
    /// false if the link was left out: its address is longer than a
    /// terminal takes ([`LINK_MAX`]), or this frame has written
    /// [`LINK_BUDGET`] bytes of links already. A link is written whole
    /// wherever it starts again, so a pane that alternates two long links
    /// cell by cell made one frame of tens of megabytes.
    fn set_link(&mut self, link: Option<&Arc<Hyperlink>>, out: &mut Vec<u8>) -> bool {
        if !self.caps.hyperlinks || self.link.as_ref() == link {
            return true;
        }
        let fits = link.is_none_or(|l| l.uri.len() <= LINK_MAX && self.link_bytes + l.uri.len() <= LINK_BUDGET);
        let link = link.filter(|_| fits);
        if self.link.as_ref() == link {
            return fits;
        }
        out.extend_from_slice(b"\x1b]8;");
        if let Some(l) = link {
            self.link_bytes += l.uri.len();
            if let Some(id) = &l.id {
                out.extend_from_slice(b"id=");
                // By characters: a C1 control is two bytes above 0x80.
                let mut buf = [0u8; 4];
                let id = id.chars().filter(|&c| !is_control(c) && !matches!(c, ' ' | ':' | ';')).take(ID_MAX);
                for c in id {
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
            }
            out.push(b';');
            push_clean(&l.uri, out);
        } else {
            out.push(b';');
        }
        out.extend_from_slice(b"\x1b\\");
        self.link = link.cloned();
        fits
    }

    /// Sets the SGR state for `cell`, with as little as it takes.
    fn set_pen(&mut self, cell: &VCell, out: &mut Vec<u8>) {
        let caps = self.caps;
        let mut attrs = cell.attrs;
        if !caps.overline {
            attrs &= !Attrs::OVERLINE;
        }
        let mut a = Attrs(attrs);
        if !caps.underline_styles && a.underline() != UnderlineStyle::None {
            a.set_underline(UnderlineStyle::Single);
        }
        let want = Pen {
            fg: color::degrade(cell.fg, caps.depth),
            bg: color::degrade(cell.bg, caps.depth),
            attrs: a.0,
            // An underline color shows only under an underline.
            ul: if caps.underline_color && a.underline() != UnderlineStyle::None {
                color::degrade(cell.underline_color, caps.depth)
            } else {
                Color::DEFAULT
            },
        };
        if self.pen == Some(want) {
            return;
        }
        let mut p: Vec<String> = Vec::new();
        let from = match self.pen {
            // Something to turn off: start from a reset (every attribute
            // has its own "off", but bold and dim share one).
            Some(cur)
                if cur.attrs & !want.attrs == 0
                    && (want.fg == cur.fg || !want.fg.is_default())
                    && (want.bg == cur.bg || !want.bg.is_default())
                    && (want.ul == cur.ul || !want.ul.is_default()) =>
            {
                cur
            }
            _ => {
                p.push(String::from("0"));
                Pen::DEFAULT
            }
        };
        let new_attrs = Attrs(want.attrs & !from.attrs);
        for (flag, code) in [
            (Attrs::BOLD, "1"),
            (Attrs::DIM, "2"),
            (Attrs::ITALIC, "3"),
            (Attrs::BLINK, "5"),
            (Attrs::INVERSE, "7"),
            (Attrs::HIDDEN, "8"),
            (Attrs::STRIKE, "9"),
            (Attrs::OVERLINE, "53"),
        ] {
            if new_attrs.has(flag) {
                p.push(String::from(code));
            }
        }
        let u = Attrs(want.attrs).underline();
        if u != Attrs(from.attrs).underline() {
            match u {
                UnderlineStyle::None => p.push(String::from("24")),
                UnderlineStyle::Single => p.push(String::from("4")),
                u => p.push(format!("4:{}", u as u8)),
            }
        }
        if want.fg != from.fg {
            push_color(&mut p, want.fg, 30, 90, 38, caps.depth);
        }
        if want.bg != from.bg {
            push_color(&mut p, want.bg, 40, 100, 48, caps.depth);
        }
        if want.ul != from.ul {
            match want.ul.kind() {
                ColorKind::Default => p.push(String::from("59")),
                ColorKind::Indexed(i) => p.push(format!("58;5;{i}")),
                ColorKind::Rgb(r, g, b) => p.push(format!("58;2;{r};{g};{b}")),
            }
        }
        if p.is_empty() {
            p.push(String::from("0"));
        }
        out.extend_from_slice(b"\x1b[");
        out.extend_from_slice(p.join(";").as_bytes());
        out.push(b'm');
        self.pen = Some(want);
    }
}

/// An SGR color: `base + i` for the first 8, `bright + i - 8` for the next
/// 8, `ext;5;i` or `ext;2;r;g;b` for the rest (the depth allowing).
fn push_color(p: &mut Vec<String>, c: Color, base: u8, bright: u8, ext: u8, depth: Depth) {
    match c.kind() {
        ColorKind::Default => p.push(format!("{}", ext + 1)),
        ColorKind::Indexed(i) if i < 8 => p.push(format!("{}", base + i)),
        ColorKind::Indexed(i) if i < 16 && depth == Depth::C16 => p.push(format!("{}", bright + i - 8)),
        ColorKind::Indexed(i) => p.push(format!("{ext};5;{i}")),
        ColorKind::Rgb(r, g, b) => p.push(format!("{ext};2;{r};{g};{b}")),
    }
}

/// `CSI row ; col H` (1-based).
fn cup(col: usize, row: usize, out: &mut Vec<u8>) {
    if col == 0 {
        out.extend_from_slice(format!("\x1b[{}H", row + 1).as_bytes());
    } else {
        out.extend_from_slice(format!("\x1b[{};{}H", row + 1, col + 1).as_bytes());
    }
}

fn is_control(c: char) -> bool {
    c < ' ' || ('\u{7f}'..='\u{9f}').contains(&c)
}

fn push_text(cell: &VCell, out: &mut Vec<u8>) {
    let mut buf = [0u8; 4];
    match &cell.text {
        Text::Empty => out.push(b' '),
        Text::Char(c) if is_control(*c) => out.extend_from_slice("\u{fffd}".as_bytes()),
        Text::Char(c) => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
        Text::Cluster(s) => {
            for c in s.chars() {
                let c = if is_control(c) { '\u{fffd}' } else { c };
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
}

/// Text without control characters (a link's target).
fn push_clean(s: &str, out: &mut Vec<u8>) {
    let mut buf = [0u8; 4];
    for c in s.chars().filter(|&c| !is_control(c)) {
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    }
}
