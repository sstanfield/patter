//! The terminal: state, the escape sequence handlers, and the public API.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use patter_unicode::{GraphemeBreak, GraphemeSegmenter, Props, Width};

use crate::cell::{Attrs, Cell, CellChar, Color, ColorKind, UnderlineStyle};
use crate::modes::{BitSet, CursorShape, CursorView, Damage, Modes, MouseEncoding, MouseTracking};
use crate::palette::{Palette, Rgb, parse_color_spec};
use crate::parser::{Limits, Params, Parser, Perform};
use crate::reflow::{self, Point};
use crate::row::{CellExtra, CellText, Hyperlink, Line, Row, RowId, RowMarks, RowMut};
use crate::screen::{Screen, next_id};

/// The crate version: what XTVERSION and DA2 report unless the embedding
/// program gives its own ([`TermOptions::version`]).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Grid dimensions in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GridSize {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
}

impl GridSize {
    /// A size.
    pub const fn new(cols: u16, rows: u16) -> GridSize {
        GridSize { cols, rows }
    }
}

/// Which clipboard an OSC 52 request addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClipboardKind {
    /// The system clipboard (`c`).
    Clipboard,
    /// The primary selection (`p`, `s`).
    Primary,
}

/// What OSC 52 may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Osc52 {
    /// Ignore OSC 52.
    Off,
    /// Applications may set the clipboard (the default).
    #[default]
    Copy,
    /// Applications may also read it (a remote host could read your clipboard).
    CopyPaste,
}

/// Construction options.
#[derive(Clone, Debug)]
pub struct TermOptions {
    /// Scrollback rows kept for the primary screen; 0 disables scrollback.
    pub scrollback_lines: usize,
    /// East Asian Ambiguous characters take two cells.
    pub ambiguous_wide: bool,
    /// OSC 52 policy.
    pub osc52: Osc52,
    /// Parser string limits.
    pub limits: Limits,
    /// The initial palette (also what OSC 104/110/111/112 reset to).
    pub palette: Palette,
    /// Terminal name reported by XTGETTCAP `TN`.
    pub term_name: String,
    /// The cursor shape at start, after RIS and after `DECSCUSR 0` (config
    /// `cursor_shape`).
    pub cursor_shape: CursorShape,
    /// The version XTVERSION and DA2 report: the program's that embeds the
    /// core (this crate's, [`VERSION`], by default).
    pub version: String,
    /// The name XTVERSION reports before the version: the program's that
    /// embeds the core (`patter` by default; pitter's panes say `pitter`).
    pub program: String,
    /// Programs may set key pass-through ([`Modes::key_passthrough`]);
    /// false: the mode is permanently reset (patter's `key_passthrough`
    /// setting).
    pub key_passthrough: bool,
}

impl Default for TermOptions {
    fn default() -> Self {
        TermOptions {
            scrollback_lines: 10_000,
            ambiguous_wide: false,
            osc52: Osc52::Copy,
            limits: Limits::default(),
            palette: Palette::default(),
            term_name: String::from("patter"),
            cursor_shape: CursorShape::Block,
            version: String::from(VERSION),
            program: String::from("patter"),
            key_passthrough: true,
        }
    }
}

/// Everything the core needs from the outside world. All methods have no-op
/// defaults, so a headless user implements only what it needs.
pub trait Host {
    /// Bytes for the child: replies to DA, DSR, DECRQM, OSC queries...
    fn write_to_pty(&mut self, _bytes: &[u8]) {}
    /// BEL.
    fn bell(&mut self) {}
    /// The window title changed (OSC 0/2, `ESC k`, title stack pop).
    fn set_title(&mut self, _title: &str) {}
    /// OSC 7: the shell's working directory as a `file://host/path` URI.
    fn set_cwd(&mut self, _uri: &str) {}
    /// OSC 52 set.
    fn clipboard_store(&mut self, _kind: ClipboardKind, _data: &[u8]) {}
    /// OSC 52 query (only called if [`Osc52::CopyPaste`]). `end` is how
    /// the query ended (BEL or ST): the reply ends the same way, as xterm's
    /// does, also one sent later ([`osc52_reply`]).
    fn clipboard_load(&mut self, _kind: ClipboardKind, _end: &'static [u8]) -> Option<Vec<u8>> {
        None
    }
    /// A palette entry or default color changed.
    fn palette_changed(&mut self) {}
    /// DECSCUSR or mode 12 changed the cursor style.
    fn cursor_style_changed(&mut self) {}
    /// Mouse tracking or encoding changed.
    fn mouse_mode_changed(&mut self) {}
    /// Window size in pixels for `CSI 14 t`, if known.
    fn report_window_size_px(&mut self) -> Option<(u32, u32)> {
        None
    }
}

/// A [`Host`] that does nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHost;
impl Host for NoHost {}

/// How to move the scrollback view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollDelta {
    /// Lines; positive scrolls back into history.
    Lines(isize),
    /// One screen back.
    PageUp,
    /// One screen forward.
    PageDown,
    /// The oldest line.
    Top,
    /// The live screen.
    Bottom,
}

/// Counters for things the core parsed but did not act on.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Sequences parsed and ignored.
    pub ignored: u64,
    /// Ignored sequences by kind (`"CSI ? 1005 h"`, `"OSC 9"`), counted
    /// until 64 kinds are known.
    pub ignored_kinds: BTreeMap<String, u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Charset {
    Ascii,
    DecGraphics,
}

#[derive(Clone, Debug, PartialEq)]
struct Pen {
    fg: Color,
    bg: Color,
    attrs: Attrs,
    extra: CellExtra,
}

impl Pen {
    fn new() -> Pen {
        Pen { fg: Color::DEFAULT, bg: Color::DEFAULT, attrs: Attrs(0), extra: CellExtra::default() }
    }
}

#[derive(Clone, Debug)]
struct Cursor {
    row: usize,
    col: usize,
    wrap_pending: bool,
    pen: Pen,
    charsets: [Charset; 2],
    gl: usize,
}

#[derive(Clone, Debug)]
struct Saved {
    row: usize,
    col: usize,
    wrap_pending: bool,
    pen: Pen,
    charsets: [Charset; 2],
    gl: usize,
    origin: bool,
}

/// DEC Special Graphics for 0x5F..=0x7E.
const DEC_GRAPHICS: [char; 32] = [
    ' ', '◆', '▒', '␉', '␌', '␍', '␊', '°', '±', '␤', '␋', '┘', '┐', '┌', '└', '┼', '⎺', '⎻', '─', '⎼', '⎽', '├', '┤',
    '┴', '┬', '│', '≤', '≥', 'π', '≠', '£', '·',
];

const TITLE_STACK_MAX: usize = 10;
const IGNORED_KINDS_MAX: usize = 64;
/// An OSC 8 `id` is kept to this many bytes (cut at a character boundary).
const LINK_ID_MAX: usize = 256;
/// What the OSC 8 links alive in a terminal may take, their text and what
/// each costs besides (`LINK_OVERHEAD`); more are refused (D-141). A day of
/// `ls --hyperlink` in a full scrollback takes some 20 MB.
const LINK_BUDGET: usize = 32 << 20;
const LINK_OVERHEAD: usize = 64;

/// The OSC 8 links a terminal made that may still be alive, and what they
/// take. A link lives as long as a cell (or the pen) holds it; it is not
/// told when it dies, so the dead are found when the budget looks spent,
/// and no more often than input pays for: a prune that leaves the budget
/// all but full waits for a quarter of it in refused links before the next.
#[derive(Default)]
struct LinkBudget {
    links: Vec<(alloc::sync::Weak<Hyperlink>, usize)>,
    /// What `links` take, the dead included until the next prune.
    bytes: usize,
    /// The last prune left the budget nearly full.
    full: bool,
    /// Refused since then.
    refused: usize,
}

impl LinkBudget {
    /// Whether `link` may be made (and then it is counted).
    fn admit(&mut self, link: &Arc<Hyperlink>) -> bool {
        let size = link.uri.len() + link.id.as_ref().map_or(0, String::len) + LINK_OVERHEAD;
        if self.bytes + size > LINK_BUDGET {
            if self.full {
                self.refused += size;
                if self.refused < LINK_BUDGET / 4 {
                    return false;
                }
            }
            self.links.retain(|(l, _)| l.strong_count() > 0);
            self.bytes = self.links.iter().map(|&(_, n)| n).sum();
            self.refused = 0;
            self.full = self.bytes > LINK_BUDGET - LINK_BUDGET / 8;
            if self.full || self.bytes + size > LINK_BUDGET {
                self.full = true;
                return false;
            }
        }
        self.links.push((Arc::downgrade(link), size));
        self.bytes += size;
        true
    }
}

/// The terminal emulator core.
///
/// Feed it the child's output with [`advance`](Terminal::advance); read the
/// screen, cursor, modes and damage for rendering; encode input with the
/// functions in [`input`](crate::input).
pub struct Terminal {
    parser: Parser,
    st: State,
    /// This terminal among the process's ([`instance`](Self::instance)).
    instance: u32,
}

/// Terminals made so far (their [`Terminal::instance`]).
static INSTANCES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

struct State {
    opts: TermOptions,
    cols: usize,
    lines: usize,
    primary: Screen,
    alt: Screen,
    cur: Cursor,
    saved_primary: Option<Saved>,
    saved_alt: Option<Saved>,
    top: usize,
    bottom: usize,
    tabs: Vec<bool>,
    modes: Modes,
    palette: Palette,
    title: String,
    title_stack: Vec<String>,
    cursor_shape: CursorShape,
    /// The program set the cursor's style ([`CursorView::styled`]).
    cursor_styled: bool,
    /// Synchronized updates begun (mode 2026 set while reset).
    sync_updates: u64,
    ids: u64,
    // Grapheme clustering: the segmenter and the cell holding the current
    // cluster. `last_char` is for REP.
    seg: GraphemeSegmenter,
    last: Option<(usize, usize)>,
    last_char: Option<char>,
    display_offset: usize,
    /// Kitty keyboard enhancement flags per screen (primary, alternate):
    /// a stack whose first entry is never popped (an emptied stack is flags
    /// 0); the last entry is the current flags, mirrored in
    /// `modes.kitty_keyboard` for the active screen.
    kitty: [Vec<u8>; 2],
    damage_all: bool,
    seen_rows: Vec<(RowId, u32)>,
    seen_cursor: Option<CursorView>,
    seen_offset: usize,
    stats: Stats,
    links: LinkBudget,
}

impl core::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Terminal")
            .field("cols", &self.st.cols)
            .field("lines", &self.st.lines)
            .field("cursor", &self.cursor())
            .finish_non_exhaustive()
    }
}

impl Terminal {
    /// A terminal of `size` (each dimension at least 1).
    pub fn new(size: GridSize, opts: TermOptions) -> Terminal {
        let cols = (size.cols as usize).max(1);
        let lines = (size.rows as usize).max(1);
        let mut ids = 0;
        let primary = Screen::new(cols, lines, opts.scrollback_lines, &mut ids);
        let alt = Screen::new(cols, lines, 0, &mut ids);
        let st = State {
            cols,
            lines,
            primary,
            alt,
            cur: Cursor { row: 0, col: 0, wrap_pending: false, pen: Pen::new(), charsets: [Charset::Ascii; 2], gl: 0 },
            saved_primary: None,
            saved_alt: None,
            top: 0,
            bottom: lines - 1,
            tabs: default_tabs(cols),
            modes: Modes::default(),
            palette: opts.palette.clone(),
            title: String::new(),
            title_stack: Vec::new(),
            cursor_shape: opts.cursor_shape,
            cursor_styled: false,
            sync_updates: 0,
            ids,
            seg: GraphemeSegmenter::new(),
            last: None,
            last_char: None,
            display_offset: 0,
            kitty: [alloc::vec![0], alloc::vec![0]],
            damage_all: true,
            seen_rows: Vec::new(),
            seen_cursor: None,
            seen_offset: 0,
            stats: Stats::default(),
            links: LinkBudget::default(),
            opts,
        };
        let instance = INSTANCES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        Terminal { parser: Parser::new(st.opts.limits), st, instance }
    }

    /// Which terminal of the process this is: no two made have the same
    /// (until 2³² have been made). Row ids ([`Row::id`](crate::Row::id))
    /// are a terminal's own; something that keeps rows by id for more than
    /// one terminal tells them apart by this.
    pub fn instance(&self) -> u32 {
        self.instance
    }

    /// Feeds bytes from the child. Replies and other side effects go to `host`.
    pub fn advance(&mut self, bytes: &[u8], host: &mut dyn Host) {
        let mut h = Handler { st: &mut self.st, host };
        self.parser.advance(bytes, &mut h);
        self.st.primary.settle();
        self.st.alt.settle();
    }

    /// Forgets the scrollback, as `CSI 3 J` does, for the user (the menu's
    /// Clear Scrollback). Not through the parser: the program's output may
    /// be in the middle of a sequence or a character, which bytes fed in
    /// between would cut in two.
    pub fn clear_scrollback(&mut self) {
        self.st.primary.clear_scrollback();
        self.st.display_offset = 0;
        self.st.damage_all = true;
    }

    /// Checks where the rows keep their cells (D-127): each chunk counts
    /// the rows in it, no two rows share a cell. For tests.
    #[doc(hidden)]
    pub fn check_rows(&self) -> Result<(), String> {
        self.st.primary.check()?;
        self.st.alt.check()
    }

    /// What both screens' rows hold (D-127). For tests and measurements.
    #[doc(hidden)]
    pub fn stored_cells(&self) -> StoredCells {
        let (a, b) = (self.st.primary.cells.usage(), self.st.alt.cells.usage());
        StoredCells { chunks: a.0 + b.0, cells: a.1 + b.1, rows: a.2 + b.2 }
    }

    /// Resets the terminal as RIS (`ESC c`) does, for the user (the menu's
    /// Reset Terminal). Not through the parser (see `clear_scrollback`): a
    /// sequence the program is in the middle of still ends normally. But a
    /// string never ended (an OSC from a binary file: everything after it
    /// is swallowed, the terminal looks dead) is abandoned, which is what
    /// the user resets for.
    pub fn reset(&mut self, host: &mut dyn Host) {
        if self.parser.in_string() {
            self.parser.reset();
        }
        Handler { st: &mut self.st, host }.full_reset();
    }

    /// Resizes (st-style: columns truncated or padded; when the height shrinks,
    /// rows above the cursor move into scrollback so the cursor row stays).
    pub fn resize(&mut self, size: GridSize) {
        self.st.resize((size.cols as usize).max(1), (size.rows as usize).max(1));
    }

    /// Takes new options (a configuration reload). Colors a program changed
    /// (OSC 4, 10 to 12) keep the program's value: an entry takes the new
    /// configured value only if it still had the old one. The same for the
    /// cursor shape. The new scrollback size and limits apply to a new
    /// terminal only.
    pub fn set_options(&mut self, opts: TermOptions) {
        let st = &mut self.st;
        let (old, new) = (&st.opts.palette, &opts.palette);
        let p = &mut st.palette;
        for i in 0..256 {
            if p.colors[i] == old.colors[i] {
                p.colors[i] = new.colors[i];
            }
        }
        if p.foreground == old.foreground {
            p.foreground = new.foreground;
        }
        if p.background == old.background {
            p.background = new.background;
        }
        if p.cursor == old.cursor {
            p.cursor = new.cursor;
        }
        if st.cursor_shape == st.opts.cursor_shape {
            st.cursor_shape = opts.cursor_shape;
        }
        let keep = (st.opts.scrollback_lines, st.opts.limits);
        if !opts.key_passthrough {
            st.modes.key_passthrough = false;
        }
        st.opts = opts;
        (st.opts.scrollback_lines, st.opts.limits) = keep;
        st.damage_all = true;
    }

    /// The scrollback's size in lines: the one it was made with (a reload's
    /// new size applies to a new terminal only, [`Terminal::set_options`]).
    pub fn scrollback_lines(&self) -> usize {
        self.st.opts.scrollback_lines
    }

    /// Grid size.
    pub fn size(&self) -> GridSize {
        GridSize { cols: self.st.cols as u16, rows: self.st.lines as u16 }
    }

    /// The active screen (primary or alternate).
    pub fn screen(&self) -> &Screen {
        self.st.screen()
    }

    /// The primary screen (whose scrollback persists while the alternate screen is active).
    pub fn primary_screen(&self) -> &Screen {
        &self.st.primary
    }

    /// Visible row `i` taking the scrollback view into account: with a
    /// display offset of `n`, the top `n` rows come from scrollback.
    pub fn display_row(&self, i: usize) -> Row<'_> {
        self.st.display_row(i)
    }

    /// Modes, for the input encoder and the renderer.
    pub fn modes(&self) -> &Modes {
        &self.st.modes
    }

    /// The cursor.
    pub fn cursor(&self) -> CursorView {
        self.st.cursor_view()
    }

    /// The palette (as modified by OSC 4/10/11/12).
    pub fn palette(&self) -> &Palette {
        &self.st.palette
    }

    /// The window title.
    pub fn title(&self) -> &str {
        &self.st.title
    }

    /// The scroll region (top and bottom row, inclusive).
    pub fn scroll_region(&self) -> (usize, usize) {
        (self.st.top, self.st.bottom)
    }

    /// The tab stops (one flag per column).
    pub fn tab_stops(&self) -> &[bool] {
        &self.st.tabs
    }

    /// Counters for ignored sequences.
    pub fn stats(&self) -> &Stats {
        &self.st.stats
    }

    /// What changed since the last call.
    pub fn take_damage(&mut self) -> Damage {
        self.st.take_damage()
    }

    /// Moves the scrollback view (does not change the emulated state).
    pub fn scroll_display(&mut self, delta: ScrollDelta) {
        let st = &mut self.st;
        let max = st.screen().sb_len();
        let page = st.lines as isize;
        let cur = st.display_offset as isize;
        let new = match delta {
            ScrollDelta::Lines(n) => cur.saturating_add(n),
            ScrollDelta::PageUp => cur + page,
            ScrollDelta::PageDown => cur - page,
            ScrollDelta::Top => max as isize,
            ScrollDelta::Bottom => 0,
        };
        st.display_offset = new.clamp(0, max as isize) as usize;
    }

    /// How many rows the view is scrolled back.
    pub fn display_offset(&self) -> usize {
        self.st.display_offset
    }

    /// Rows of the active screen including its scrollback: scrollback rows
    /// first (oldest at 0), then the visible rows. The alternate screen has
    /// no scrollback.
    pub fn line_count(&self) -> usize {
        let s = self.screen();
        s.scrollback().len() + s.lines()
    }

    /// Row `abs` in the numbering of [`line_count`](Self::line_count).
    pub fn line(&self, abs: usize) -> Option<Row<'_>> {
        (abs < self.line_count()).then(|| self.screen().line(abs))
    }

    /// The nearest line above `from` (or below it, if `!up`) where a prompt
    /// starts (OSC 133 ; A), in the numbering of [`line_count`](Self::line_count).
    pub fn prompt_line(&self, from: usize, up: bool) -> Option<usize> {
        let is_prompt = |l: usize| self.line(l).is_some_and(|r| r.marks().has(RowMarks::PROMPT));
        if up {
            (0..from.min(self.line_count())).rev().find(|&l| is_prompt(l))
        } else {
            (from + 1..self.line_count()).find(|&l| is_prompt(l))
        }
    }

    /// Scrolls the view so that absolute line `abs` is at its top (or as
    /// near as the scrollback allows; lines on the live screen show it).
    pub fn scroll_to_line(&mut self, abs: usize) {
        let n = self.screen().scrollback().len();
        self.st.display_offset = n.saturating_sub(abs);
    }

    /// The absolute line shown at the top of the view.
    pub fn view_top(&self) -> usize {
        let n = self.screen().scrollback().len();
        n - self.display_offset().min(n)
    }

    /// The absolute line of the row with this id, if it still exists
    /// (visible rows are searched first, then scrollback from the newest).
    pub fn find_row(&self, id: RowId) -> Option<usize> {
        let s = self.screen();
        let n = s.scrollback().len();
        if let Some(i) = s.rows().position(|r| r.id() == id) {
            return Some(n + i);
        }
        s.scrollback().iter().rev().position(|r| r.id() == id).map(|i| n - 1 - i)
    }

    /// East Asian Ambiguous characters take two cells
    /// ([`TermOptions::ambiguous_wide`]).
    pub fn ambiguous_wide(&self) -> bool {
        self.st.opts.ambiguous_wide
    }

    /// True while the application holds frames (mode 2026). The front end
    /// should still render after a timeout (150 ms) in case the app died.
    pub fn is_synchronized(&self) -> bool {
        self.st.modes.synchronized_output
    }

    /// How many synchronized updates have begun. A front end that finds mode
    /// 2026 still set but this number changed is looking at a new update:
    /// its timeout starts again (each update gets its own 150 ms).
    pub fn sync_updates(&self) -> u64 {
        self.st.sync_updates
    }
}

/// What the screens' rows hold ([`Terminal::stored_cells`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredCells {
    /// Chunks in use.
    pub chunks: usize,
    /// Cells the chunks have room for (free ones' included).
    pub cells: usize,
    /// Rows holding cells.
    pub rows: usize,
}

fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|c| c.is_multiple_of(8) && c != 0).collect()
}

// ----------------------------------------------------------------------------
// State: screen operations
// ----------------------------------------------------------------------------

impl State {
    #[inline]
    fn screen(&self) -> &Screen {
        if self.modes.alt_screen { &self.alt } else { &self.primary }
    }

    #[inline]
    fn screen_mut(&mut self) -> &mut Screen {
        if self.modes.alt_screen { &mut self.alt } else { &mut self.primary }
    }

    #[inline]
    fn row_mut(&mut self, r: usize) -> RowMut<'_> {
        self.screen_mut().row_mut(r)
    }

    fn display_row(&self, i: usize) -> Row<'_> {
        let s = self.screen();
        let n = s.sb_len();
        s.line(n - self.display_offset.min(n) + i)
    }

    fn cursor_view(&self) -> CursorView {
        CursorView {
            row: self.cur.row,
            col: self.cur.col,
            shape: self.cursor_shape,
            blinking: self.modes.cursor_blink,
            visible: self.modes.cursor_visible,
            wrap_pending: self.cur.wrap_pending,
            styled: self.cursor_styled,
        }
    }

    fn take_damage(&mut self) -> Damage {
        let mut rows = BitSet::new(self.lines);
        let mut all = self.damage_all || self.seen_offset != self.display_offset || self.seen_rows.len() != self.lines;
        self.seen_rows.resize(self.lines, (RowId(0), 0));
        for i in 0..self.lines {
            let r = self.display_row(i);
            let key = (r.id(), r.seq());
            if self.seen_rows[i] != key {
                rows.insert(i);
                self.seen_rows[i] = key;
            }
        }
        if all {
            for i in 0..self.lines {
                rows.insert(i);
            }
        }
        let cv = self.cursor_view();
        let cursor = self.seen_cursor != Some(cv);
        self.seen_cursor = Some(cv);
        self.seen_offset = self.display_offset;
        all |= core::mem::take(&mut self.damage_all);
        Damage { all, rows, cursor }
    }

    fn pen_blank(&self) -> Cell {
        Cell::blank(self.cur.pen.bg)
    }

    /// Counts an ignored sequence. Its kind is recorded while fewer than
    /// [`IGNORED_KINDS_MAX`] kinds are known; after that only the total grows
    /// (building the key allocates, and steady-state output must not).
    fn ignored(&mut self, kind: impl FnOnce() -> String) {
        self.stats.ignored += 1;
        if self.stats.ignored_kinds.len() < IGNORED_KINDS_MAX {
            *self.stats.ignored_kinds.entry(kind()).or_insert(0) += 1;
        }
    }

    /// Ends the current grapheme cluster (any non-print action does).
    #[inline]
    fn break_cluster(&mut self) {
        self.last = None;
        self.seg.reset();
    }

    fn set_wrap_pending(&mut self, v: bool) {
        self.cur.wrap_pending = v;
    }

    // ----- cursor motion -----

    fn goto(&mut self, row: usize, col: usize) {
        let (lo, hi) = if self.modes.origin { (self.top, self.bottom) } else { (0, self.lines - 1) };
        self.cur.row = (row + if self.modes.origin { self.top } else { 0 }).clamp(lo, hi);
        self.cur.col = col.min(self.cols - 1);
        self.cur.wrap_pending = false;
    }

    fn move_up(&mut self, n: usize) {
        let lim = if self.cur.row >= self.top { self.top } else { 0 };
        self.cur.row = self.cur.row.saturating_sub(n).max(lim);
        self.cur.wrap_pending = false;
    }

    fn move_down(&mut self, n: usize) {
        let lim = if self.cur.row <= self.bottom { self.bottom } else { self.lines - 1 };
        self.cur.row = (self.cur.row + n).min(lim);
        self.cur.wrap_pending = false;
    }

    fn move_right(&mut self, n: usize) {
        self.cur.col = (self.cur.col + n).min(self.cols - 1);
        self.cur.wrap_pending = false;
    }

    fn move_left(&mut self, n: usize) {
        self.cur.col = self.cur.col.saturating_sub(n);
        self.cur.wrap_pending = false;
    }

    fn carriage_return(&mut self) {
        self.cur.col = 0;
        self.cur.wrap_pending = false;
    }

    /// IND: down one row, scrolling the region at its bottom.
    #[inline]
    fn index(&mut self) {
        if self.cur.row == self.bottom {
            self.scroll_up(self.top, self.bottom, 1);
        } else if self.cur.row < self.lines - 1 {
            self.cur.row += 1;
        }
        self.cur.wrap_pending = false;
    }

    /// RI: up one row, scrolling the region at its top.
    fn reverse_index(&mut self) {
        if self.cur.row == self.top {
            self.scroll_down(self.top, self.bottom, 1);
        } else if self.cur.row > 0 {
            self.cur.row -= 1;
        }
        self.cur.wrap_pending = false;
    }

    /// HT and CHT. A pending wrap stays, as in xterm (`TabToNextStop` does
    /// not touch the wrap flag): the cursor is in the last column then, so
    /// the tab moves nothing and the next character still wraps. (`ls`
    /// pads its columns with tabs; a name that ends in the last column
    /// must not have the next one written over its last letter.)
    fn tab_forward(&mut self, n: usize) {
        for _ in 0..n {
            let next = (self.cur.col + 1..self.cols).find(|&c| self.tabs[c]).unwrap_or(self.cols - 1);
            if next == self.cur.col {
                break; // at the margin: more tabs change nothing
            }
            self.cur.col = next;
        }
    }

    fn tab_backward(&mut self, n: usize) {
        for _ in 0..n {
            let prev = (0..self.cur.col).rev().find(|&c| self.tabs[c]).unwrap_or(0);
            if prev == self.cur.col {
                break;
            }
            self.cur.col = prev;
        }
        self.cur.wrap_pending = false;
    }

    // ----- scrolling -----

    #[inline]
    fn scroll_up(&mut self, top: usize, bottom: usize, n: usize) {
        let n = n.min(bottom + 1 - top);
        if n == 0 {
            return;
        }
        let blank = self.pen_blank();
        if top == 0 && bottom == self.lines - 1 {
            for _ in 0..n {
                let alt = self.modes.alt_screen;
                let mut ids = self.ids;
                let pushed = self.screen_mut().scroll_up_full(blank, &mut ids);
                self.ids = ids;
                if pushed && !alt && self.display_offset > 0 {
                    self.display_offset = (self.display_offset + 1).min(self.primary.sb_len());
                }
            }
        } else if top == 0 && !self.modes.alt_screen && self.primary.limit() > 0 {
            // A region from the top row with lines kept below (a status
            // line, apt's progress bar): what scrolls off the top is
            // history too, as in xterm, VTE and Alacritty.
            for _ in 0..n {
                let mut ids = self.ids;
                self.primary.scroll_up_from_top(bottom, blank, &mut ids);
                self.ids = ids;
                if self.display_offset > 0 {
                    self.display_offset = (self.display_offset + 1).min(self.primary.sb_len());
                }
            }
        } else {
            let screen = self.screen_mut();
            for i in top..bottom + 1 - n {
                screen.swap(i, i + n);
            }
            for i in bottom + 1 - n..=bottom {
                let id = next_id(&mut self.ids);
                self.row_mut(i).reset(blank, id);
            }
        }
    }

    fn scroll_down(&mut self, top: usize, bottom: usize, n: usize) {
        let n = n.min(bottom + 1 - top);
        if n == 0 {
            return;
        }
        let blank = self.pen_blank();
        let screen = self.screen_mut();
        for i in (top + n..=bottom).rev() {
            screen.swap(i, i - n);
        }
        for i in top..top + n {
            let id = next_id(&mut self.ids);
            self.row_mut(i).reset(blank, id);
        }
    }

    // ----- erasing and editing within a row -----

    /// Before `[a, b)` is overwritten (or split at `a == b`): a wide
    /// character with only one half inside loses both halves. Only stored
    /// cells can be wide (and a pair is stored whole).
    fn split_wide_around(row: &mut RowMut<'_>, a: usize, b: usize) {
        Self::split_wide(row.cells_mut_to(0), a, b);
    }

    /// [`split_wide_around`](Self::split_wide_around) on a row's stored
    /// cells.
    #[inline]
    fn split_wide(cells: &mut [Cell], a: usize, b: usize) {
        let len = cells.len();
        if a > 0 && a < len && cells[a].is_spacer() {
            cells[a - 1] = Cell::blank(cells[a - 1].bg);
            cells[a] = Cell::blank(cells[a].bg);
        }
        if b > 0 && b < len && cells[b - 1].is_wide() {
            cells[b - 1] = Cell::blank(cells[b - 1].bg);
            cells[b] = Cell::blank(cells[b].bg);
        }
    }

    /// Erases cells `[a, b)` of row `r` with the current background.
    fn erase_cells(&mut self, r: usize, a: usize, b: usize) {
        let b = b.min(self.cols);
        if a >= b {
            return;
        }
        let blank = self.pen_blank();
        let mut row = self.row_mut(r);
        Self::split_wide_around(&mut row, a, b);
        if blank != Cell::DEFAULT {
            row.cells_mut_to(b)[a..b].fill(blank);
        } else if b >= row.len() {
            // Empty to the end: no longer stored.
            row.truncate(a);
        } else {
            row.cells_mut_to(0)[a..b].fill(blank);
        }
    }

    fn erase_rows(&mut self, from: usize, to: usize) {
        for r in from..to {
            self.erase_cells(r, 0, self.cols);
            self.row_mut(r).set_wrapped(false);
            self.row_mut(r).clear_marks();
        }
    }

    /// ICH: inserts `n` blanks at the cursor, shifting the rest right.
    fn insert_blanks(&mut self, r: usize, c: usize, n: usize) {
        let cols = self.cols;
        let n = n.min(cols - c);
        let blank = self.pen_blank();
        let mut row = self.row_mut(r);
        Self::split_wide_around(&mut row, c, c);
        let len = row.len();
        if blank == Cell::DEFAULT && c >= len {
            return; // empty from the cursor on, and stays so
        }
        // What moves is stored cells (and the blanks before them): the row
        // grows by `n`, up to the edge.
        let end = if blank == Cell::DEFAULT { (len + n).min(cols) } else { cols };
        let cells = &mut row.cells_mut_to(end)[..end];
        cells.copy_within(c..end - n, c + n);
        cells[c..c + n].fill(blank);
        // A wide character pushed half off the edge goes.
        if end == cols && cells[cols - 1].is_wide() {
            cells[cols - 1] = Cell::blank(cells[cols - 1].bg);
        }
    }

    /// DCH: deletes `n` cells at the cursor, shifting the rest left.
    fn delete_cells(&mut self, r: usize, c: usize, n: usize) {
        let cols = self.cols;
        let n = n.min(cols - c);
        let blank = self.pen_blank();
        let mut row = self.row_mut(r);
        Self::split_wide_around(&mut row, c, c + n);
        if blank != Cell::DEFAULT {
            let cells = row.cells_mut();
            cells.copy_within(c + n..cols, c);
            cells[cols - n..].fill(blank);
            return;
        }
        // Empty cells come in at the edge: the stored ones move left and
        // the row is `n` shorter.
        let len = row.len();
        if c + n < len {
            row.cells_mut_to(0).copy_within(c + n..len, c);
            row.truncate(len - n);
        } else {
            row.truncate(c);
        }
    }

    fn insert_lines(&mut self, n: usize) {
        if self.cur.row < self.top || self.cur.row > self.bottom {
            return;
        }
        self.scroll_down(self.cur.row, self.bottom, n);
        self.cur.col = 0;
        self.cur.wrap_pending = false;
    }

    fn delete_lines(&mut self, n: usize) {
        if self.cur.row < self.top || self.cur.row > self.bottom {
            return;
        }
        self.scroll_up(self.cur.row, self.bottom, n);
        self.cur.col = 0;
        self.cur.wrap_pending = false;
    }

    // ----- printing -----

    /// The cell index for the current pen's extra data in row `r` (0 = none).
    #[inline]
    fn pen_extra(&mut self, r: usize) -> u16 {
        if self.cur.pen.extra.is_empty() { 0 } else { self.intern_pen_extra(r) }
    }

    #[cold]
    fn intern_pen_extra(&mut self, r: usize) -> u16 {
        let e = self.cur.pen.extra.clone();
        self.row_mut(r).intern_extra(&e)
    }

    /// True if a soft wrap from row `r` goes on to another row. On the
    /// last line below the scroll region IND does not move: the text
    /// continues over the same row, which is then not soft-wrapped.
    fn wraps_onward(&self, r: usize) -> bool {
        r == self.bottom || r < self.lines - 1
    }

    /// Soft-wraps: marks the row and moves to the start of the next.
    fn wrap(&mut self) {
        let r = self.cur.row;
        if self.wraps_onward(r) {
            self.row_mut(r).set_wrapped(true);
        }
        self.index();
        self.cur.col = 0;
    }

    /// Writes a new cell of width `w` (1 or 2) at the cursor and advances.
    /// Returns false if nothing was written (the character did not fit):
    /// then no cell is the last written, so a combining mark that follows is
    /// not attached to the cell before.
    fn put_cell(&mut self, ch: CellChar, w: usize) -> bool {
        let cols = self.cols;
        if w > cols {
            self.last = None;
            return false;
        }
        if self.cur.wrap_pending && self.modes.autowrap {
            self.wrap();
        }
        if w == 2 && self.cur.col == cols - 1 {
            if !self.modes.autowrap {
                self.last = None;
                return false;
            }
            // Nothing fits in the last column; xterm leaves it as is and wraps.
            // An empty last cell is marked as padding (reflow drops it).
            // Only on a row that wraps: the mark means "skip this cell when
            // joining the row with the next" (reflow counted it as text on
            // a row that stayed unwrapped).
            let (r, last) = (self.cur.row, cols - 1);
            let onward = self.wraps_onward(r);
            let mut row = self.row_mut(r);
            // (Not a wide character's spacer: that is its second half.)
            if onward && row.cell(last).ch.is_empty() && !row.cell(last).is_spacer() {
                row.cells_mut_to(last + 1)[last].attrs.set(Attrs::WRAP_PAD, true);
            }
            self.wrap();
        }
        let (r, c) = (self.cur.row, self.cur.col);
        if self.modes.insert {
            self.insert_blanks(r, c, w);
        }
        let extra = self.pen_extra(r);
        let pen = &self.cur.pen;
        let mut attrs = pen.attrs;
        if w == 2 {
            attrs.set(Attrs::WIDE, true);
        }
        let cell = Cell { ch, fg: pen.fg, bg: pen.bg, attrs, extra };
        let mut row = self.row_mut(r);
        // Cells that come in are empty: splitting after is the same.
        let cells = row.cells_mut_to(c + w);
        Self::split_wide(cells, c, c + w);
        cells[c] = cell;
        if w == 2 {
            let mut spacer = cell;
            spacer.ch = CellChar::EMPTY;
            spacer.attrs.set(Attrs::WIDE, false);
            spacer.attrs.set(Attrs::WIDE_SPACER, true);
            cells[c + 1] = spacer;
        }
        self.last = Some((r, c));
        self.advance_cursor(c + w);
        true
    }

    #[inline]
    fn advance_cursor(&mut self, col: usize) {
        if col >= self.cols {
            self.cur.col = self.cols - 1;
            self.cur.wrap_pending = self.modes.autowrap;
        } else {
            self.cur.col = col;
            self.cur.wrap_pending = false;
        }
    }

    fn translate(&self, c: char) -> char {
        if self.cur.charsets[self.cur.gl] == Charset::DecGraphics && ('\x5f'..='\x7e').contains(&c) {
            DEC_GRAPHICS[c as usize - 0x5f]
        } else {
            c
        }
    }

    /// The cells `c` takes when printed now (at least 1).
    fn printed_width(&self, c: char) -> usize {
        match patter_unicode::props(c).width() {
            Width::Ambiguous if self.cur.charsets[self.cur.gl] == Charset::DecGraphics => 1,
            w => w.cells(self.opts.ambiguous_wide).max(1),
        }
    }

    /// How many times REP must print `c` to leave what `n` times would, so
    /// `CSI 65535 b` in a loop cannot hold the lock for seconds.
    ///
    /// Without autowrap, once the cursor is in the last column every more
    /// only rewrites that cell (or, a wide character, is dropped). With
    /// it, once the screen is full of `c`, every `k` more (as many as fit
    /// in a row) only scroll identical rows into the scrollback: a large
    /// `n` is cut to a screenful and the same remainder. Two screenfuls
    /// where a row has a column left over (a wide character on an odd
    /// width never writes the last column): only rows that scrolled in
    /// blank are the same as after printing every one.
    fn rep_count(&self, c: char, n: usize) -> usize {
        let w = self.printed_width(c);
        if !self.modes.autowrap {
            return n.min(self.cols - self.cur.col + 1);
        }
        let k = (self.cols / w).max(1);
        let screens = if self.cols.is_multiple_of(w) { 1 } else { 2 };
        let cap = k * (screens * self.lines + 1);
        if n <= cap { n } else { cap + (n - cap) % k }
    }

    /// REP: prints `c` `n` more times, each its own cluster. Row by row: in
    /// insert mode the rest of the row is shifted once for all the
    /// characters that fit (not once per character, which made a screenful
    /// cost columns times as much), and ASCII goes through the fast path.
    fn repeat(&mut self, c: char, n: usize) {
        let w = self.printed_width(c);
        let mut left = self.rep_count(c, n);
        let ascii = c == ' ' || c.is_ascii_graphic();
        self.break_cluster();
        while left > 0 {
            let room = if self.cur.wrap_pending { 0 } else { (self.cols - self.cur.col) / w };
            let m = left.min(room);
            if m == 0 {
                // This one wraps first (or, without autowrap, rewrites the
                // last column or is dropped).
                self.print(c);
                self.break_cluster();
                left -= 1;
                continue;
            }
            let insert = self.modes.insert;
            if insert {
                let (r, col) = (self.cur.row, self.cur.col);
                self.insert_blanks(r, col, m * w);
                self.modes.insert = false;
            }
            if ascii {
                let run = [c as u8; 256];
                let mut todo = m;
                while todo > 0 {
                    let k = todo.min(run.len());
                    self.print_ascii(&run[..k]);
                    todo -= k;
                }
            } else {
                // The first through `print` (the pen, links, charsets), the
                // rest of the row as copies of its cell: a screenful of
                // `print` calls per sequence held the lock for a second per
                // 64 KiB of `CSI 9999 b` at 300x80.
                let (r, c0) = (self.cur.row, self.cur.col);
                self.print(c);
                let placed = self.last == Some((r, c0)) && self.cur.col == c0 + w && !self.cur.wrap_pending;
                self.break_cluster();
                let end = c0 + m * w;
                if m > 1 && placed {
                    let mut row = self.row_mut(r);
                    // (In the cell's own row: its cluster and extra stay
                    // meaningful.)
                    let cells = row.cells_mut_to(end);
                    Self::split_wide(cells, c0 + w, end);
                    if w == 1 {
                        let cell = cells[c0];
                        cells[c0 + 1..end].fill(cell);
                    } else {
                        let pair = [cells[c0], cells[c0 + 1]];
                        cells[c0 + 2..end].as_chunks_mut::<2>().0.fill(pair);
                    }
                    self.advance_cursor(end);
                } else {
                    for _ in 1..m {
                        self.print(c);
                        self.break_cluster();
                    }
                }
            }
            self.modes.insert = insert;
            left -= m;
        }
        self.break_cluster();
    }

    fn print(&mut self, c: char) {
        let c = self.translate(c);
        let p = patter_unicode::props(c);
        let starts = self.seg.feed_props(p);
        if !starts && self.attach(c, p) {
            return;
        }
        let w = match p.width() {
            // DEC graphics are always narrow, also with ambiguous_width = 2.
            Width::Ambiguous if self.cur.charsets[self.cur.gl] == Charset::DecGraphics => 1,
            w => w.cells(self.opts.ambiguous_wide),
        };
        if w == 0 {
            // A zero-width code point with nothing to attach to is dropped.
            self.last = None;
            return;
        }
        // A cluster that grows to emoji presentation in mode 2027 is widened
        // in `attach`; a single Emoji_Presentation code point is already wide.
        if self.put_cell(CellChar::from_char(c), w) {
            self.last_char = Some(c);
        }
    }

    /// Appends `c` to the cluster in the last written cell, if the width
    /// rules allow it. Returns false if `c` must start a new cell instead.
    fn attach(&mut self, c: char, p: Props) -> bool {
        let Some((r, col)) = self.last else { return false };
        let row = self.screen().row(r);
        let base_char = match row.text(col) {
            CellText::Char(b) => b,
            CellText::Cluster(s) => s.chars().next().unwrap_or(' '),
            CellText::Empty => return false,
        };
        // Tag characters spell a subdivision flag after U+1F3F4 and mean
        // nothing anywhere else. They draw nothing, so text hidden in them
        // (a command after `ls`) would be copied and pasted unseen: dropped.
        if ('\u{E0020}'..='\u{E007F}').contains(&c) && base_char != '\u{1F3F4}' {
            return true;
        }
        let base = patter_unicode::props(base_char);
        let cell = row.cell(col);
        let cur_w = if cell.is_wide() { 2 } else { 1 };
        let vs16 = c == '\u{FE0F}' && base.is_emoji();
        // An emoji sequence (D-76): VS16, a skin-tone modifier on an emoji
        // that takes one (not on a digit, `#` or ©, which have the Emoji
        // property too), or an emoji joined by ZWJ (the segmenter only
        // continues a cluster with an Extended_Pictographic code point
        // after `ExtPict Extend* ZWJ`).
        let modifier = ('\u{1F3FB}'..='\u{1F3FF}').contains(&c) && base.is_emoji_modifier_base();
        let emoji_seq = vs16 || modifier || (base.is_emoji() && p.is_extended_pictographic());
        let new_w = if self.modes.grapheme_clusters {
            // Mode 2027: the cluster's width; emoji presentation makes it 2.
            let ri_pair = p.grapheme_break() == GraphemeBreak::RegionalIndicator
                && base.grapheme_break() == GraphemeBreak::RegionalIndicator;
            if vs16 || ri_pair || (p.is_emoji_presentation() && p.grapheme_break() != GraphemeBreak::RegionalIndicator)
            {
                2
            } else {
                cur_w
            }
        } else if emoji_seq {
            // Default mode: an emoji sequence is one wide emoji, as in other
            // terminals and Node's string-width (not wcswidth's sum)...
            2
        } else {
            // ...otherwise the cluster grows by the code point's wcwidth and
            // must stay within two cells, so cursors line up with wcswidth
            // (Indic conjuncts, combining marks).
            cur_w + p.width().cells(self.opts.ambiguous_wide)
        };
        if new_w > 2 {
            if self.modes.grapheme_clusters {
                self.row_mut(r).push_to_cluster(col, c);
                return true;
            }
            return false;
        }
        if new_w > cur_w {
            // Widen: the cursor must be right after the cell, with room for a spacer.
            let room = col + 1 < self.cols && self.cur.row == r && self.cur.col == col + 1 && !self.cur.wrap_pending;
            if !room {
                if self.modes.grapheme_clusters || emoji_seq {
                    // No room: keep it narrow rather than lose the code point.
                    self.row_mut(r).push_to_cluster(col, c);
                    return true;
                }
                return false;
            }
            if self.modes.insert {
                self.insert_blanks(r, col + 1, 1);
            }
            let mut row = self.row_mut(r);
            Self::split_wide_around(&mut row, col + 1, col + 2);
            let cells = row.cells_mut_to(col + 2);
            let mut spacer = cells[col];
            cells[col].attrs.set(Attrs::WIDE, true);
            spacer.ch = CellChar::EMPTY;
            spacer.extra = cells[col].extra;
            spacer.attrs.set(Attrs::WIDE_SPACER, true);
            cells[col + 1] = spacer;
            row.push_to_cluster(col, c);
            self.advance_cursor(col + 2);
            return true;
        }
        self.row_mut(r).push_to_cluster(col, c);
        true
    }

    /// The ASCII fast path: a run of printable bytes with no clustering or
    /// width lookups.
    fn print_ascii(&mut self, bytes: &[u8]) {
        let mut bytes = bytes;
        // A Prepend code point clusters with what follows; and charsets or
        // insert mode need the general path.
        if self.seg.previous() == Some(GraphemeBreak::Prepend) {
            self.print(bytes[0] as char);
            bytes = &bytes[1..];
        }
        if self.cur.charsets[self.cur.gl] != Charset::Ascii || self.modes.insert {
            for &b in bytes {
                self.print(b as char);
            }
            return;
        }
        if bytes.is_empty() {
            return;
        }
        let cols = self.cols;
        let last_byte = bytes[bytes.len() - 1];
        while !bytes.is_empty() {
            if self.cur.wrap_pending && self.modes.autowrap {
                self.wrap();
            }
            let (r, c) = (self.cur.row, self.cur.col);
            let n = bytes.len().min(cols - c);
            let extra = self.pen_extra(r);
            let pen = &self.cur.pen;
            let mut cell = Cell { ch: CellChar::EMPTY, fg: pen.fg, bg: pen.bg, attrs: pen.attrs, extra };
            let autowrap = self.modes.autowrap;
            let mut row = self.row_mut(r);
            // Cells past those stored come in as `Cell::DEFAULT`: with a
            // default pen only their character needs storing (one store per
            // cell instead of four; this is most of `cat`).
            let fresh = if cell == Cell::DEFAULT { row.len().clamp(c, c + n) } else { c + n };
            let cells = row.cells_mut_to(c + n);
            // (Cells that came in are empty: splitting after is the same.)
            if cells[c].is_spacer() || cells[c + n - 1].is_wide() {
                Self::split_wide(cells, c, c + n);
            }
            for (dst, &b) in cells[c..fresh].iter_mut().zip(&bytes[..fresh - c]) {
                cell.ch = CellChar::from_char(b as char);
                *dst = cell;
            }
            for (dst, &b) in cells[fresh..c + n].iter_mut().zip(&bytes[fresh - c..n]) {
                dst.ch = CellChar::from_char(b as char);
            }
            if autowrap || c + n < cols {
                bytes = &bytes[n..];
                self.last = Some((r, c + n - 1));
                self.advance_cursor(c + n);
            } else {
                // No autowrap: the rest of the run overwrites the last column.
                cells[cols - 1].ch = CellChar::from_char(last_byte as char);
                self.last = Some((r, cols - 1));
                self.advance_cursor(cols);
                bytes = &[];
            }
        }
        // The run ended a cluster; its last byte starts the next one.
        self.seg.set_after_printable_ascii();
        self.last_char = Some(last_byte as char);
    }

    // ----- saving and screens -----

    fn save_cursor(&mut self) {
        let s = Saved {
            row: self.cur.row,
            col: self.cur.col,
            wrap_pending: self.cur.wrap_pending,
            pen: self.cur.pen.clone(),
            charsets: self.cur.charsets,
            gl: self.cur.gl,
            origin: self.modes.origin,
        };
        if self.modes.alt_screen {
            self.saved_alt = Some(s);
        } else {
            self.saved_primary = Some(s);
        }
    }

    fn restore_cursor(&mut self) {
        let saved = if self.modes.alt_screen { self.saved_alt.clone() } else { self.saved_primary.clone() };
        match saved {
            Some(s) => {
                // With origin mode the cursor stays inside the (current) region.
                self.cur.row = if s.origin { s.row.clamp(self.top, self.bottom) } else { s.row.min(self.lines - 1) };
                self.cur.col = s.col.min(self.cols - 1);
                self.cur.wrap_pending = s.wrap_pending && s.col == self.cols - 1;
                self.cur.pen = s.pen;
                self.cur.charsets = s.charsets;
                self.cur.gl = s.gl;
                self.modes.origin = s.origin;
            }
            None => {
                // DECRC without DECSC: home, default rendition (xterm).
                self.cur.row = 0;
                self.cur.col = 0;
                self.cur.wrap_pending = false;
                self.cur.pen = Pen::new();
                self.cur.charsets = [Charset::Ascii; 2];
                self.cur.gl = 0;
                self.modes.origin = false;
            }
        }
    }

    fn enter_alt(&mut self, clear: bool) {
        if self.modes.alt_screen {
            return;
        }
        self.modes.alt_screen = true;
        self.sync_kitty();
        if clear {
            self.erase_rows(0, self.lines);
        }
        self.display_offset = 0;
        self.damage_all = true;
    }

    fn leave_alt(&mut self, clear: bool) {
        if !self.modes.alt_screen {
            return;
        }
        if clear {
            self.erase_rows(0, self.lines);
        }
        self.modes.alt_screen = false;
        self.sync_kitty();
        self.damage_all = true;
    }

    // ----- kitty keyboard protocol -----

    /// Most entries of a kitty keyboard stack (the oldest is evicted).
    const KITTY_STACK_MAX: usize = 16;

    fn kitty_stack(&mut self) -> &mut Vec<u8> {
        &mut self.kitty[self.modes.alt_screen as usize]
    }

    fn sync_kitty(&mut self) {
        let flags = *self.kitty[self.modes.alt_screen as usize].last().unwrap_or(&0);
        self.modes.kitty_keyboard = flags;
    }

    /// `CSI > flags u`.
    fn kitty_push(&mut self, flags: u16) {
        let s = self.kitty_stack();
        if s.len() > Self::KITTY_STACK_MAX {
            s.remove(1);
        }
        s.push((flags & 31) as u8);
        self.sync_kitty();
    }

    /// `CSI < n u`: popping everything leaves flags 0.
    fn kitty_pop(&mut self, n: u16) {
        let s = self.kitty_stack();
        let n = n.max(1) as usize;
        if n >= s.len() {
            s.truncate(1);
            s[0] = 0;
        } else {
            s.truncate(s.len() - n);
        }
        self.sync_kitty();
    }

    /// `CSI = flags ; mode u`: 1 sets exactly, 2 adds, 3 removes.
    fn kitty_set(&mut self, flags: u16, mode: u16) {
        let f = (flags & 31) as u8;
        let s = self.kitty_stack();
        let cur = s.last_mut().expect("the base entry");
        *cur = match mode {
            2 => *cur | f,
            3 => *cur & !f,
            _ => f,
        };
        self.sync_kitty();
    }

    // ----- resets -----

    fn soft_reset(&mut self) {
        self.modes.cursor_visible = true;
        self.modes.insert = false;
        self.modes.origin = false;
        self.modes.autowrap = true;
        self.modes.app_cursor = false;
        self.modes.app_keypad = false;
        self.top = 0;
        self.bottom = self.lines - 1;
        self.cur.charsets = [Charset::Ascii; 2];
        self.cur.gl = 0;
        self.cur.pen = Pen::new();
        self.cur.wrap_pending = false;
        self.saved_primary = None;
        self.saved_alt = None;
    }

    fn full_reset(&mut self) {
        if self.modes.alt_screen {
            self.leave_alt(false);
        }
        self.soft_reset();
        self.modes = Modes::default();
        self.kitty = [alloc::vec![0], alloc::vec![0]];
        self.cur.row = 0;
        self.cur.col = 0;
        self.cur.pen = Pen::new();
        let blank = Cell::DEFAULT;
        for r in 0..self.lines {
            let id = next_id(&mut self.ids);
            self.primary.row_mut(r).reset(blank, id);
            let id = next_id(&mut self.ids);
            self.alt.row_mut(r).reset(blank, id);
        }
        self.tabs = default_tabs(self.cols);
        self.palette = self.opts.palette.clone();
        self.title.clear();
        self.title_stack.clear();
        self.cursor_shape = self.opts.cursor_shape;
        self.cursor_styled = false;
        self.display_offset = 0;
        self.damage_all = true;
        self.last_char = None;
    }

    fn resize(&mut self, cols: usize, lines: usize) {
        if cols == self.cols && lines == self.lines {
            return;
        }
        self.break_cluster();
        let old_lines = self.lines;
        // The primary screen (with its scrollback) is reflowed and placed
        // again; the alternate screen gets st's resize.
        let reflowed = true;
        self.reflow_primary(cols, lines);
        // Keep the cursor row on screen: move rows off the top.
        for alt in [false, true] {
            if !alt && reflowed {
                continue;
            }
            let active = alt == self.modes.alt_screen;
            let cursor_row = if active {
                self.cur.row
            } else {
                let saved = if alt { &self.saved_alt } else { &self.saved_primary };
                saved.as_ref().map_or(0, |s| s.row)
            };
            let shift = if lines < old_lines { cursor_row.saturating_sub(lines - 1) } else { 0 };
            let screen = if alt { &mut self.alt } else { &mut self.primary };
            for _ in 0..shift {
                // Without scrollback (or when full) the row is dropped.
                screen.remove_top();
            }
            // Removes rows from the bottom or adds blank ones.
            screen.resize_plain(cols, lines, &mut self.ids);
            if active {
                self.cur.row -= shift;
            }
            // The screen's saved cursor moves with its rows (active or not).
            let saved = if alt { &mut self.saved_alt } else { &mut self.saved_primary };
            if let Some(s) = saved {
                s.row = s.row.saturating_sub(shift);
            }
        }
        let old_cols = self.cols;
        self.cols = cols;
        self.lines = lines;
        // Reflowed positions are placed already.
        let primary_active = !self.modes.alt_screen;
        self.cur.row = self.cur.row.min(lines - 1);
        if !(reflowed && primary_active) {
            (self.cur.col, self.cur.wrap_pending) = resized_col(self.cur.col, self.cur.wrap_pending, old_cols, cols);
        }
        let saved = [(&mut self.saved_primary, reflowed), (&mut self.saved_alt, false)];
        for (s, placed) in saved.into_iter().filter_map(|(s, placed)| Some((s.as_mut()?, placed))) {
            s.row = s.row.min(lines - 1);
            if !placed {
                (s.col, s.wrap_pending) = resized_col(s.col, s.wrap_pending, old_cols, cols);
            }
        }
        let old_cols = self.tabs.len();
        self.tabs.resize(cols, false);
        for (c, tab) in self.tabs.iter_mut().enumerate().skip(old_cols) {
            *tab = c.is_multiple_of(8);
        }
        self.top = 0;
        self.bottom = lines - 1;
        self.display_offset = self.display_offset.min(self.screen().sb_len());
        self.damage_all = true;
    }
}

impl State {
    /// Reflows the primary screen and its scrollback to `cols` columns and
    /// places the result in `lines` rows (`reflow.rs` has the rules). The
    /// cursor and saved cursor keep their place in the text.
    ///
    /// Placement: the grid starts where it did, at the text its first row
    /// began with (so a screen cleared with the prompt at the top stays
    /// that: nothing comes back from the scrollback because the window got
    /// narrower, wider or shorter). From there:
    /// - a cursor on the bottom row stays on the bottom row: when lines
    ///   above it join again (wider), the rows that narrowing pushed into
    ///   the scrollback come back (shrink then grow gives back the screen);
    /// - a taller window brings back as many rows as it gained;
    /// - the grid moves down as far as the cursor needs to be on it; rows
    ///   above go to scrollback (within its limit), rows below a grid the
    ///   cursor holds up are dropped (as st's height shrink).
    ///
    /// Behind the alternate screen the primary screen has no cursor of its
    /// own (a saved one can be old: mode 47 does not save on entry, and it
    /// would drop newer rows); the end of its text is held in its place.
    fn reflow_primary(&mut self, cols: usize, lines: usize) {
        let active = !self.modes.alt_screen;
        let old_lines = self.lines;
        let old_cols = self.cols;
        let screen = &mut self.primary;
        let (mut rows, above) = screen.take_lines();
        let mut points = Vec::new();
        if active {
            points.push(Point { row: above + self.cur.row, col: self.cur.col, pending: self.cur.wrap_pending });
        }
        if let Some(s) = &self.saved_primary {
            points.push(Point { row: above + s.row, col: s.col, pending: s.wrap_pending });
        }
        // Blank rows below the content (and any cursor) are not text.
        let content = rows.iter().rposition(|r| r.wrapped() || screen.cells.get(r).iter().any(|c| *c != Cell::DEFAULT));
        let keep = points.iter().map(|p| p.row + 1).chain(content.map(|i| i + 1)).max().unwrap_or(0);
        for mut l in rows.drain(keep.min(rows.len())..) {
            screen.cells.release(&mut l);
        }
        // The grid's first row, to find again (when anything of the grid
        // is left), and the grid row of what is held on it: the cursor, or
        // the end of the text behind the alternate screen.
        let on_screen = keep > above;
        let held = if active { Some(self.cur.row) } else { keep.checked_sub(above + 1) };
        if on_screen {
            points.push(Point { row: above, col: 0, pending: false });
        }
        let mut new = reflow::reflow(rows, &mut screen.cells, old_cols, cols, &mut points, &mut self.ids);
        let anchor = if on_screen { points.pop().map_or(new.len(), |p| p.row) } else { new.len() };
        let held =
            held.map(|was| (if active { points[0].row } else { new.len().saturating_sub(1) }, was.min(old_lines - 1)));
        // Where the grid starts in `new`: where it did...
        let mut top = anchor;
        // ...earlier when what was on the bottom row would leave it (lines
        // above it joined)...
        if let Some((now, was)) = held
            && was + 1 == old_lines
        {
            top = top.min(now.saturating_sub(was));
        }
        // ...earlier by the rows a taller window gained...
        if lines > old_lines {
            top = top.saturating_sub(lines - old_lines);
        }
        // ...and later as far as needed to hold the cursor on it.
        if let Some((now, _)) = held {
            top = top.max((now + 1).saturating_sub(lines)).min(now);
        }
        // Rows below the grid are dropped.
        for mut l in new.drain((top + lines).min(new.len())..) {
            screen.cells.release(&mut l);
        }
        let mut grid: Vec<Line> = new.drain(top.min(new.len())..).collect();
        while grid.len() < lines {
            grid.push(Line::new(next_id(&mut self.ids)));
        }
        screen.set_lines(new, grid, cols);
        let on_grid = |p: &Point| (p.row.saturating_sub(top).min(lines - 1), p.col.min(cols - 1), p.pending);
        let mut it = points.iter();
        if active && let Some(p) = it.next() {
            (self.cur.row, self.cur.col, self.cur.wrap_pending) = on_grid(p);
        }
        if let (Some(s), Some(p)) = (&mut self.saved_primary, it.next()) {
            (s.row, s.col, s.wrap_pending) = on_grid(p);
        }
    }
}

// ----------------------------------------------------------------------------
// Handler: the parser's callbacks
// ----------------------------------------------------------------------------

struct Handler<'a> {
    st: &'a mut State,
    host: &'a mut dyn Host,
}

impl Perform for Handler<'_> {
    #[inline]
    fn print(&mut self, c: char) {
        self.st.print(c);
    }

    #[inline]
    fn print_ascii(&mut self, bytes: &[u8]) {
        self.st.print_ascii(bytes);
    }

    #[inline]
    fn execute(&mut self, b: u8) {
        let st = &mut *self.st;
        st.break_cluster();
        match b {
            0x07 => self.host.bell(),
            0x08 => st.move_left(1),
            0x09 => st.tab_forward(1),
            0x0A..=0x0C => {
                st.index();
                if st.modes.newline {
                    st.carriage_return();
                }
            }
            0x0D => st.carriage_return(),
            0x0E => st.cur.gl = 1,
            0x0F => st.cur.gl = 0,
            0x00 | 0x05 | 0x11 | 0x13 => {}
            0x80..=0x9F => st.ignored(|| format!("C1 {b:#04x}")),
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, inter: &[u8], b: u8) {
        let st = &mut *self.st;
        st.break_cluster();
        match (inter, b) {
            ([], b'7') => st.save_cursor(),
            ([], b'8') => st.restore_cursor(),
            ([], b'D') => st.index(),
            ([], b'E') => {
                st.index();
                st.carriage_return();
            }
            ([], b'M') => st.reverse_index(),
            ([], b'H') => {
                let c = st.cur.col;
                st.tabs[c] = true;
            }
            ([], b'c') => self.full_reset(),
            ([], b'=') => st.modes.app_keypad = true,
            ([], b'>') => st.modes.app_keypad = false,
            ([], b'\\') => {}
            ([g @ (b'(' | b')')], b'0' | b'B') => {
                let set = if b == b'0' { Charset::DecGraphics } else { Charset::Ascii };
                st.cur.charsets[(*g == b')') as usize] = set;
            }
            ([b'#'], b'8') => {
                // DECALN: fill with 'E', reset margins, home.
                for r in 0..st.lines {
                    let mut row = st.row_mut(r);
                    row.cells_mut().fill(Cell { ch: CellChar::from_char('E'), ..Cell::DEFAULT });
                    row.set_wrapped(false);
                }
                st.top = 0;
                st.bottom = st.lines - 1;
                st.cur.row = 0;
                st.cur.col = 0;
                st.cur.wrap_pending = false;
            }
            ([b'%'], b'G' | b'@') => {} // UTF-8 is always on
            _ => st.ignored(|| format!("ESC {}{}", String::from_utf8_lossy(inter), b as char)),
        }
    }

    fn csi_dispatch(&mut self, params: &Params, inter: &[u8], f: u8) {
        if f != b'm' {
            self.st.break_cluster();
        }
        let p0 = |d: u16| params.value_or(0, d) as usize;
        match (inter, f) {
            ([], b'@') => {
                let (r, c) = (self.st.cur.row, self.st.cur.col);
                self.st.insert_blanks(r, c, p0(1));
                self.st.set_wrap_pending(false);
            }
            ([], b'A') => self.st.move_up(p0(1)),
            ([], b'B') => self.st.move_down(p0(1)),
            ([], b'C') => self.st.move_right(p0(1)),
            ([], b'D') => self.st.move_left(p0(1)),
            ([], b'E') => {
                self.st.move_down(p0(1));
                self.st.carriage_return();
            }
            ([], b'F') => {
                self.st.move_up(p0(1));
                self.st.carriage_return();
            }
            ([], b'G' | b'`') => {
                self.st.cur.col = (p0(1) - 1).min(self.st.cols - 1);
                self.st.cur.wrap_pending = false;
            }
            ([], b'H' | b'f') => {
                let row = params.value_or(0, 1) as usize - 1;
                let col = params.value_or(1, 1) as usize - 1;
                self.st.goto(row, col);
            }
            ([], b'I') => self.st.tab_forward(p0(1)),
            ([], b'Z') => self.st.tab_backward(p0(1)),
            ([] | [b'?'], b'J') => self.erase_display(params.value(0)),
            ([] | [b'?'], b'K') => {
                let (r, c, cols) = (self.st.cur.row, self.st.cur.col, self.st.cols);
                match params.value(0) {
                    0 => self.st.erase_cells(r, c, cols),
                    1 => self.st.erase_cells(r, 0, c + 1),
                    2 => self.st.erase_cells(r, 0, cols),
                    _ => {}
                }
                if params.value(0) != 1 {
                    self.st.row_mut(r).set_wrapped(false);
                }
                self.st.cur.wrap_pending = false;
            }
            ([], b'L') => self.st.insert_lines(p0(1)),
            ([], b'M') => self.st.delete_lines(p0(1)),
            ([], b'P') => {
                let (r, c) = (self.st.cur.row, self.st.cur.col);
                self.st.delete_cells(r, c, p0(1));
                self.st.cur.wrap_pending = false;
            }
            ([], b'S') => {
                let (t, b) = (self.st.top, self.st.bottom);
                self.st.scroll_up(t, b, p0(1));
            }
            ([], b'T') if params.len() == 1 => {
                let (t, b) = (self.st.top, self.st.bottom);
                self.st.scroll_down(t, b, p0(1));
            }
            ([], b'X') => {
                let (r, c) = (self.st.cur.row, self.st.cur.col);
                self.st.erase_cells(r, c, c + p0(1));
                self.st.cur.wrap_pending = false;
            }
            ([], b'a') => self.st.move_right(p0(1)),
            ([], b'b') => {
                if let Some(c) = self.st.last_char {
                    self.st.repeat(c, p0(1));
                }
            }
            ([], b'c') if params.value(0) == 0 => self.host.write_to_pty(b"\x1b[?62;22c"),
            ([b'>'], b'c') if params.value(0) == 0 => {
                let reply = format!("\x1b[>1;{};0c", version_number(&self.st.opts.version));
                self.host.write_to_pty(reply.as_bytes());
            }
            ([], b'd') => {
                let col = self.st.cur.col;
                self.st.goto(p0(1) - 1, col);
            }
            ([], b'e') => self.st.move_down(p0(1)),
            ([], b'g') => match params.value(0) {
                0 => {
                    let c = self.st.cur.col;
                    self.st.tabs[c] = false;
                }
                3 => self.st.tabs.fill(false),
                _ => {}
            },
            ([], b'h') => self.set_ansi_modes(params, true),
            ([], b'l') => self.set_ansi_modes(params, false),
            ([b'?'], b'h') => self.set_dec_modes(params, true),
            ([b'?'], b'l') => self.set_dec_modes(params, false),
            ([], b'm') => self.sgr(params),
            ([], b'n') => self.dsr(params.value(0), false),
            ([b'?'], b'n') => self.dsr(params.value(0), true),
            ([b'$'], b'p') => self.decrqm(params.value(0), false),
            ([b'?', b'$'], b'p') => self.decrqm(params.value(0), true),
            ([], b'r') => {
                let lines = self.st.lines;
                let top = params.value_or(0, 1) as usize - 1;
                let bottom = (params.value_or(1, lines as u16) as usize).min(lines) - 1;
                if top < bottom {
                    self.st.top = top;
                    self.st.bottom = bottom;
                    self.st.goto(0, 0);
                }
            }
            ([], b's') => self.st.save_cursor(),
            // XTSHIFTESCAPE: 1 and 2 let the program have Shift with the
            // mouse; 0 and 3 (and nothing) leave it the terminal's.
            ([b'>'], b's') => self.st.modes.shift_escape = matches!(params.value(0), 1 | 2),
            ([], b'u') => self.st.restore_cursor(),
            ([b'>'], b'u') => self.st.kitty_push(params.value(0)),
            ([b'<'], b'u') => self.st.kitty_pop(params.value_or(0, 1)),
            ([b'='], b'u') => self.st.kitty_set(params.value(0), params.value_or(1, 1)),
            ([b'?'], b'u') => {
                let reply = format!("\x1b[?{}u", self.st.modes.kitty_keyboard);
                self.host.write_to_pty(reply.as_bytes());
            }
            ([], b't') => self.window_ops(params),
            ([b' '], b'q') => {
                let (shape, blink) = match params.value(0) {
                    // As at start and after RIS (D-49): the configured shape,
                    // not blinking.
                    0 => (self.st.opts.cursor_shape, false),
                    1 => (CursorShape::Block, true),
                    2 => (CursorShape::Block, false),
                    3 => (CursorShape::Underline, true),
                    4 => (CursorShape::Underline, false),
                    5 => (CursorShape::Bar, true),
                    6 => (CursorShape::Bar, false),
                    _ => return,
                };
                self.st.cursor_shape = shape;
                self.st.modes.cursor_blink = blink;
                self.st.cursor_styled = params.value(0) != 0;
                self.host.cursor_style_changed();
            }
            ([b'>'], b'q') if params.value(0) == 0 => {
                // The embedder's own text, but a reply all the same: only
                // what a version is made of goes back to the program.
                let version: String =
                    self.st.opts.version.chars().filter(|c| c.is_ascii_alphanumeric() || ".-+".contains(*c)).collect();
                let program: String =
                    self.st.opts.program.chars().filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
                let reply = format!("\x1bP>|{program} {version}\x1b\\");
                self.host.write_to_pty(reply.as_bytes());
            }
            ([b'!'], b'p') => self.st.soft_reset(),
            _ => {
                let st = &mut *self.st;
                st.ignored(|| {
                    let mut s = String::from("CSI ");
                    let (private, rest) = match inter.first() {
                        Some(&m @ (b'?' | b'>' | b'<' | b'=')) => (Some(m), &inter[1..]),
                        _ => (None, inter),
                    };
                    if let Some(m) = private {
                        s.push(m as char);
                        s.push(' ');
                    }
                    // Modes are worth telling apart; other parameters are not.
                    if matches!(f, b'h' | b'l' | b'p') {
                        s.push_str(&format!("{} ", params.value(0)));
                    }
                    s.push_str(&String::from_utf8_lossy(rest));
                    s.push(f as char);
                    s
                });
            }
        }
    }

    fn osc_dispatch(&mut self, data: &[u8], bell: bool) {
        // Like every non-print action, whatever the terminator (ST arrives
        // as `ESC \`, which ended the cluster before; BEL did not).
        self.st.break_cluster();
        let term: &'static [u8] = if bell { b"\x07" } else { b"\x1b\\" };
        let (num, rest) = match data.iter().position(|&b| b == b';') {
            Some(i) => (&data[..i], &data[i + 1..]),
            None => (data, &[][..]),
        };
        let Some(num) = parse_num(num) else {
            self.st.ignored(|| String::from("OSC ?"));
            return;
        };
        match num {
            0 | 2 => self.set_title(rest),
            1 => {}
            4 => self.osc_palette(rest, term),
            104 => {
                if rest.is_empty() {
                    self.st.palette.colors = self.st.opts.palette.colors;
                } else {
                    for i in rest.split(|&b| b == b';').filter_map(parse_num) {
                        if i < 256 {
                            self.st.palette.colors[i] = self.st.opts.palette.colors[i];
                        }
                    }
                }
                self.palette_changed();
            }
            10..=12 => self.osc_dynamic_colors(num, rest, term),
            110 => self.reset_dynamic(10),
            111 => self.reset_dynamic(11),
            112 => self.reset_dynamic(12),
            7 => {
                // Not with a control character (DEL, C1: the parser drops
                // C0): the value goes into titles and new shells' paths.
                match core::str::from_utf8(rest) {
                    Ok(s) if !s.chars().any(char::is_control) => self.host.set_cwd(s),
                    _ => self.st.ignored(|| String::from("OSC 7 malformed")),
                }
            }
            133 => {
                let m = match rest.first() {
                    Some(b'A') => RowMarks::PROMPT,
                    Some(b'B') => RowMarks::INPUT,
                    Some(b'C') => RowMarks::OUTPUT,
                    Some(b'D') => RowMarks::END,
                    _ => return self.st.ignored(|| String::from("OSC 133 ?")),
                };
                let r = self.st.cur.row;
                self.st.row_mut(r).add_marks(m);
            }
            8 => self.osc_hyperlink(rest),
            52 => self.osc_clipboard(rest, term),
            _ => self.st.ignored(|| format!("OSC {num}")),
        }
    }

    fn dcs_dispatch(&mut self, _params: &Params, inter: &[u8], f: u8, data: &[u8]) {
        self.st.break_cluster();
        match (inter, f) {
            ([b'$'], b'q') => self.decrqss(data),
            ([b'+'], b'q') => self.xtgettcap(data),
            _ => self.st.ignored(|| format!("DCS {}{}", String::from_utf8_lossy(inter), f as char)),
        }
    }

    fn title_dispatch(&mut self, data: &[u8]) {
        self.st.break_cluster();
        self.set_title(data);
    }
}

/// `major.minor.patch` as DA2's one number (`1.22.3` is 12203; a part
/// over 99 counts as 99).
fn version_number(version: &str) -> u32 {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0).min(99));
    let (a, b, c) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    a * 10000 + b * 100 + c
}

fn parse_num(s: &[u8]) -> Option<usize> {
    if s.is_empty() || s.len() > 6 {
        return None;
    }
    let mut v = 0usize;
    for &b in s {
        if !b.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (b - b'0') as usize;
    }
    Some(v)
}

fn rgb_spec(c: Rgb) -> String {
    format!("rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}", c.r, c.g, c.b)
}

impl Handler<'_> {
    /// RIS: the state, and everything the host keeps a copy of.
    fn full_reset(&mut self) {
        self.st.full_reset();
        self.host.set_title("");
        self.host.palette_changed();
        self.host.cursor_style_changed();
        self.host.mouse_mode_changed();
    }

    fn palette_changed(&mut self) {
        self.st.damage_all = true;
        self.host.palette_changed();
    }

    fn set_title(&mut self, data: &[u8]) {
        let title = String::from_utf8_lossy(data);
        // Control characters in a title are not displayable.
        let title: String = title.chars().filter(|c| !c.is_control()).collect();
        self.host.set_title(&title);
        self.st.title = title;
    }

    fn erase_display(&mut self, mode: u16) {
        let st = &mut *self.st;
        let (r, c, cols, lines) = (st.cur.row, st.cur.col, st.cols, st.lines);
        match mode {
            0 => {
                st.erase_cells(r, c, cols);
                st.row_mut(r).set_wrapped(false);
                st.erase_rows(r + 1, lines);
            }
            1 => {
                st.erase_rows(0, r);
                st.erase_cells(r, 0, c + 1);
            }
            2 => st.erase_rows(0, lines),
            3 => {
                st.screen_mut().clear_scrollback();
                st.display_offset = 0;
                st.damage_all = true;
            }
            _ => {}
        }
        st.cur.wrap_pending = false;
    }

    fn set_ansi_modes(&mut self, params: &Params, on: bool) {
        for p in params.iter() {
            match p[0] {
                4 => self.st.modes.insert = on,
                20 => self.st.modes.newline = on,
                n => self.st.ignored(|| format!("CSI {n} {}", if on { 'h' } else { 'l' })),
            }
        }
    }

    fn set_dec_modes(&mut self, params: &Params, on: bool) {
        for p in params.iter() {
            let st = &mut *self.st;
            match p[0] {
                1 => st.modes.app_cursor = on,
                5 => {
                    if st.modes.reverse_video != on {
                        st.modes.reverse_video = on;
                        st.damage_all = true;
                    }
                }
                6 => {
                    st.modes.origin = on;
                    st.goto(0, 0);
                }
                7 => {
                    st.modes.autowrap = on;
                    if !on {
                        st.cur.wrap_pending = false;
                    }
                }
                12 => {
                    st.modes.cursor_blink = on;
                    st.cursor_styled = true;
                    self.host.cursor_style_changed();
                }
                25 => st.modes.cursor_visible = on,
                47 => {
                    if on {
                        st.enter_alt(false)
                    } else {
                        st.leave_alt(false)
                    }
                }
                1047 => {
                    if on {
                        st.enter_alt(false)
                    } else {
                        st.leave_alt(true)
                    }
                }
                1048 => {
                    if on {
                        st.save_cursor()
                    } else {
                        st.restore_cursor()
                    }
                }
                1049 => {
                    if on {
                        if !st.modes.alt_screen {
                            st.save_cursor();
                            st.enter_alt(true);
                        }
                    } else if st.modes.alt_screen {
                        st.leave_alt(false);
                        st.restore_cursor();
                    }
                }
                m @ (1000 | 1002 | 1003) => {
                    let mode = match m {
                        1000 => MouseTracking::Press,
                        1002 => MouseTracking::ButtonMotion,
                        _ => MouseTracking::AnyMotion,
                    };
                    // One value, as in xterm and kitty: resetting any of
                    // the three turns tracking off, whichever was set (a
                    // program that sets 1000 and 1002 and resets only 1000
                    // when it leaves must not leave the mouse on).
                    st.modes.mouse = if on { mode } else { MouseTracking::None };
                    self.host.mouse_mode_changed();
                }
                m @ (1006 | 1016) => {
                    // The same for the encoding: resetting either gives X10.
                    let enc = if m == 1006 { MouseEncoding::Sgr } else { MouseEncoding::SgrPixels };
                    st.modes.mouse_encoding = if on { enc } else { MouseEncoding::X10 };
                    self.host.mouse_mode_changed();
                }
                1004 => st.modes.focus_reporting = on,
                2004 => st.modes.bracketed_paste = on,
                2026 => {
                    if on && !st.modes.synchronized_output {
                        st.sync_updates += 1;
                    }
                    st.modes.synchronized_output = on;
                }
                2027 => st.modes.grapheme_clusters = on,
                crate::modes::KEY_PASSTHROUGH => st.modes.key_passthrough = on && st.opts.key_passthrough,
                n => st.ignored(|| format!("CSI ? {n} {}", if on { 'h' } else { 'l' })),
            }
        }
    }

    /// DECRQM reply value: 0 not recognized, 1 set, 2 reset, 4 permanently reset.
    fn mode_state(&self, mode: u16, dec: bool) -> u8 {
        let m = &self.st.modes;
        let b = |v: bool| if v { 1 } else { 2 };
        if !dec {
            return match mode {
                4 => b(m.insert),
                20 => b(m.newline),
                _ => 0,
            };
        }
        match mode {
            1 => b(m.app_cursor),
            5 => b(m.reverse_video),
            6 => b(m.origin),
            7 => b(m.autowrap),
            12 => b(m.cursor_blink),
            25 => b(m.cursor_visible),
            47 | 1047 | 1049 => b(m.alt_screen),
            1048 => 2,
            1000 => b(m.mouse == MouseTracking::Press),
            1002 => b(m.mouse == MouseTracking::ButtonMotion),
            1003 => b(m.mouse == MouseTracking::AnyMotion),
            1004 => b(m.focus_reporting),
            1006 => b(m.mouse_encoding == MouseEncoding::Sgr),
            1016 => b(m.mouse_encoding == MouseEncoding::SgrPixels),
            2004 => b(m.bracketed_paste),
            2026 => b(m.synchronized_output),
            2027 => b(m.grapheme_clusters),
            crate::modes::KEY_PASSTHROUGH if !self.st.opts.key_passthrough => 4,
            crate::modes::KEY_PASSTHROUGH => b(m.key_passthrough),
            9 | 1001 | 1005 | 1015 => 4,
            _ => 0,
        }
    }

    fn decrqm(&mut self, mode: u16, dec: bool) {
        let v = self.mode_state(mode, dec);
        let reply = format!("\x1b[{}{mode};{v}$y", if dec { "?" } else { "" });
        self.host.write_to_pty(reply.as_bytes());
    }

    fn dsr(&mut self, n: u16, private: bool) {
        let st = &*self.st;
        let row = (st.cur.row + 1).saturating_sub(if st.modes.origin { st.top } else { 0 });
        let col = st.cur.col + 1;
        let reply = match (n, private) {
            (5, false) => String::from("\x1b[0n"),
            (6, false) => format!("\x1b[{row};{col}R"),
            (6, true) => format!("\x1b[?{row};{col};1R"),
            _ => return,
        };
        self.host.write_to_pty(reply.as_bytes());
    }

    fn window_ops(&mut self, params: &Params) {
        match params.value(0) {
            14 => {
                if let Some((w, h)) = self.host.report_window_size_px() {
                    let reply = format!("\x1b[4;{h};{w}t");
                    self.host.write_to_pty(reply.as_bytes());
                }
            }
            18 => {
                let reply = format!("\x1b[8;{};{}t", self.st.lines, self.st.cols);
                self.host.write_to_pty(reply.as_bytes());
            }
            22 => {
                if matches!(params.value(1), 0 | 2) {
                    if self.st.title_stack.len() == TITLE_STACK_MAX {
                        self.st.title_stack.remove(0);
                    }
                    let t = self.st.title.clone();
                    self.st.title_stack.push(t);
                }
            }
            23 => {
                if matches!(params.value(1), 0 | 2)
                    && let Some(t) = self.st.title_stack.pop()
                {
                    self.host.set_title(&t);
                    self.st.title = t;
                }
            }
            n => self.st.ignored(|| format!("CSI {n} t")),
        }
    }

    // ----- SGR -----

    fn sgr(&mut self, params: &Params) {
        let pen = &mut self.st.cur.pen;
        let mut i = 0;
        while i < params.len() {
            let p = params.get(i).unwrap();
            match p[0] {
                0 => {
                    let link = pen.extra.link.take();
                    *pen = Pen::new();
                    pen.extra.link = link;
                }
                1 => pen.attrs.set(Attrs::BOLD, true),
                2 => pen.attrs.set(Attrs::DIM, true),
                3 => pen.attrs.set(Attrs::ITALIC, true),
                4 => {
                    let style = match p.get(1) {
                        None => UnderlineStyle::Single,
                        Some(0) => UnderlineStyle::None,
                        Some(1) => UnderlineStyle::Single,
                        Some(2) => UnderlineStyle::Double,
                        Some(3) => UnderlineStyle::Curly,
                        Some(4) => UnderlineStyle::Dotted,
                        Some(5) => UnderlineStyle::Dashed,
                        Some(_) => pen.attrs.underline(),
                    };
                    pen.attrs.set_underline(style);
                }
                5 | 6 => pen.attrs.set(Attrs::BLINK, true),
                7 => pen.attrs.set(Attrs::INVERSE, true),
                8 => pen.attrs.set(Attrs::HIDDEN, true),
                9 => pen.attrs.set(Attrs::STRIKE, true),
                21 => pen.attrs.set_underline(UnderlineStyle::Double),
                22 => pen.attrs.set(Attrs::BOLD | Attrs::DIM, false),
                23 => pen.attrs.set(Attrs::ITALIC, false),
                24 => pen.attrs.set_underline(UnderlineStyle::None),
                25 => pen.attrs.set(Attrs::BLINK, false),
                27 => pen.attrs.set(Attrs::INVERSE, false),
                28 => pen.attrs.set(Attrs::HIDDEN, false),
                29 => pen.attrs.set(Attrs::STRIKE, false),
                n @ 30..=37 => pen.fg = Color::indexed((n - 30) as u8),
                39 => pen.fg = Color::DEFAULT,
                n @ 40..=47 => pen.bg = Color::indexed((n - 40) as u8),
                49 => pen.bg = Color::DEFAULT,
                53 => pen.attrs.set(Attrs::OVERLINE, true),
                55 => pen.attrs.set(Attrs::OVERLINE, false),
                59 => pen.extra.underline_color = Color::DEFAULT,
                n @ 90..=97 => pen.fg = Color::indexed((n - 90 + 8) as u8),
                n @ 100..=107 => pen.bg = Color::indexed((n - 100 + 8) as u8),
                n @ (38 | 48 | 58) => {
                    if let Some(c) = extended_color(params, &mut i) {
                        match n {
                            38 => pen.fg = c,
                            48 => pen.bg = c,
                            _ => pen.extra.underline_color = c,
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn sgr_string(&self) -> String {
        let pen = &self.st.cur.pen;
        let mut s = String::from("0");
        let a = pen.attrs;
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
            if a.has(flag) {
                s.push(';');
                s.push_str(code);
            }
        }
        match a.underline() {
            UnderlineStyle::None => {}
            UnderlineStyle::Single => s.push_str(";4"),
            u => s.push_str(&format!(";4:{}", u as u8)),
        }
        let color = |s: &mut String, c: Color, base: u16, ext: u16| match c.kind() {
            ColorKind::Default => {}
            ColorKind::Indexed(i) if i < 8 && base != 0 => s.push_str(&format!(";{}", base + i as u16)),
            ColorKind::Indexed(i) if i < 16 && base != 0 => s.push_str(&format!(";{}", base + 60 + i as u16 - 8)),
            ColorKind::Indexed(i) => s.push_str(&format!(";{ext};5;{i}")),
            ColorKind::Rgb(r, g, b) => s.push_str(&format!(";{ext};2;{r};{g};{b}")),
        };
        color(&mut s, pen.fg, 30, 38);
        color(&mut s, pen.bg, 40, 48);
        color(&mut s, pen.extra.underline_color, 0, 58);
        s
    }

    // ----- OSC -----

    fn osc_palette(&mut self, rest: &[u8], term: &[u8]) {
        let mut parts = rest.split(|&b| b == b';');
        let mut changed = false;
        while let (Some(idx), Some(spec)) = (parts.next(), parts.next()) {
            let Some(i) = parse_num(idx).filter(|i| *i < 256) else { continue };
            if spec == b"?" {
                let reply = format!("\x1b]4;{i};{}", rgb_spec(self.st.palette.colors[i]));
                self.host.write_to_pty(reply.as_bytes());
                self.host.write_to_pty(term);
            } else if let Some(c) = parse_color_spec(spec) {
                self.st.palette.colors[i] = c;
                changed = true;
            }
        }
        if changed {
            self.palette_changed();
        }
    }

    fn osc_dynamic_colors(&mut self, first: usize, rest: &[u8], term: &[u8]) {
        // OSC 10;fg;bg;cursor: each value applies to the next number.
        let mut changed = false;
        for (k, spec) in rest.split(|&b| b == b';').enumerate() {
            let num = first + k;
            if num > 12 {
                break;
            }
            if spec == b"?" {
                let p = &self.st.palette;
                let c = match num {
                    10 => p.foreground,
                    11 => p.background,
                    _ => p.cursor.unwrap_or(p.foreground),
                };
                let reply = format!("\x1b]{num};{}", rgb_spec(c));
                self.host.write_to_pty(reply.as_bytes());
                self.host.write_to_pty(term);
            } else if let Some(c) = parse_color_spec(spec) {
                let p = &mut self.st.palette;
                match num {
                    10 => p.foreground = c,
                    11 => p.background = c,
                    _ => p.cursor = Some(c),
                }
                changed = true;
            }
        }
        if changed {
            self.palette_changed();
        }
    }

    fn reset_dynamic(&mut self, num: usize) {
        let base = &self.st.opts.palette;
        let p = &mut self.st.palette;
        match num {
            10 => p.foreground = base.foreground,
            11 => p.background = base.background,
            _ => p.cursor = base.cursor,
        }
        self.palette_changed();
    }

    fn osc_hyperlink(&mut self, rest: &[u8]) {
        let (params, uri) = match rest.iter().position(|&b| b == b';') {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => {
                self.st.ignored(|| String::from("OSC 8 malformed"));
                return;
            }
        };
        if uri.is_empty() {
            self.st.cur.pen.extra.link = None;
            return;
        }
        // The parser drops C0 from an OSC string, but DEL and the C1
        // controls (as UTF-8) reach here. A link's URI is shown to the
        // user, handed to the system and (pitter) written to another
        // terminal, where U+009C would end the sequence and the rest
        // would be read as the program's own: such a URI is no link. An
        // id is only compared, so it is cleaned and kept short.
        let uri = String::from_utf8_lossy(uri);
        if uri.chars().any(char::is_control) {
            self.st.ignored(|| String::from("OSC 8 control character in the URI"));
            self.st.cur.pen.extra.link = None;
            return;
        }
        let id = params.split(|&b| b == b':').find_map(|kv| kv.strip_prefix(b"id=")).map(|v| {
            let mut id: String = String::from_utf8_lossy(v).chars().filter(|c| !c.is_control()).collect();
            let mut end = id.len().min(LINK_ID_MAX);
            while !id.is_char_boundary(end) {
                end -= 1;
            }
            id.truncate(end);
            id
        });
        let link = Arc::new(Hyperlink { id, uri: uri.into_owned() });
        if !self.st.links.admit(&link) {
            // The text is printed, not linked.
            self.st.ignored(|| String::from("OSC 8 over the links' budget"));
            self.st.cur.pen.extra.link = None;
            return;
        }
        self.st.cur.pen.extra.link = Some(link);
    }

    fn osc_clipboard(&mut self, rest: &[u8], term: &'static [u8]) {
        let policy = self.st.opts.osc52;
        if policy == Osc52::Off {
            self.st.ignored(|| String::from("OSC 52 (off)"));
            return;
        }
        let Some(i) = rest.iter().position(|&b| b == b';') else { return };
        let (sel, data) = (&rest[..i], &rest[i + 1..]);
        // The selection parameter is a set (xterm): `pc` names both. Each
        // kind once, in the order given; `s` (SELECT) is PRIMARY here.
        let mut kinds: [Option<ClipboardKind>; 2] = [None, None];
        for b in sel {
            let k = match b {
                b'c' => ClipboardKind::Clipboard,
                b'p' | b's' => ClipboardKind::Primary,
                _ => continue,
            };
            if !kinds.contains(&Some(k)) {
                let free = if kinds[0].is_none() { 0 } else { 1 };
                kinds[free] = Some(k);
            }
        }
        if sel.is_empty() {
            kinds[0] = Some(ClipboardKind::Clipboard);
        }
        // A query is answered from the first one named.
        let Some(kind) = kinds[0] else { return };
        if data == b"?" {
            if policy != Osc52::CopyPaste {
                self.st.ignored(|| String::from("OSC 52 query (disabled)"));
                return;
            }
            if let Some(text) = self.host.clipboard_load(kind, term) {
                let c = if kind == ClipboardKind::Clipboard { 'c' } else { 'p' };
                let mut reply = Vec::from(format!("\x1b]52;{c};").as_bytes());
                base64_encode(&text, &mut reply);
                reply.extend_from_slice(term);
                self.host.write_to_pty(&reply);
            }
            return;
        }
        if let Some(decoded) = base64_decode(data) {
            for kind in kinds.into_iter().flatten() {
                self.host.clipboard_store(kind, &decoded);
            }
        }
    }

    // ----- DCS -----

    fn decrqss(&mut self, data: &[u8]) {
        let st = &*self.st;
        let value = match data {
            b"m" => Some(format!("{}m", self.sgr_string())),
            b"r" => Some(format!("{};{}r", st.top + 1, st.bottom + 1)),
            b" q" => {
                let n = match (st.cursor_shape, st.modes.cursor_blink) {
                    (CursorShape::Block, true) => 1,
                    (CursorShape::Block, false) => 2,
                    (CursorShape::Underline, true) => 3,
                    (CursorShape::Underline, false) => 4,
                    (CursorShape::Bar, true) => 5,
                    (CursorShape::Bar, false) => 6,
                };
                Some(format!("{n} q"))
            }
            _ => None,
        };
        let reply = match value {
            Some(v) => format!("\x1bP1$r{v}\x1b\\"),
            None => String::from("\x1bP0$r\x1b\\"),
        };
        self.host.write_to_pty(reply.as_bytes());
    }

    fn xtgettcap(&mut self, data: &[u8]) {
        for name_hex in data.split(|&b| b == b';') {
            let name = hex_decode(name_hex);
            let value: Option<String> = match name.as_deref() {
                Some(b"TN") | Some(b"name") => Some(self.st.opts.term_name.clone()),
                Some(b"Co") | Some(b"colors") => Some(String::from("256")),
                Some(b"RGB") => Some(String::from("8/8/8")),
                _ => None,
            };
            let mut reply = Vec::new();
            match value {
                Some(v) => {
                    reply.extend_from_slice(b"\x1bP1+r");
                    reply.extend_from_slice(name_hex);
                    reply.push(b'=');
                    hex_encode(v.as_bytes(), &mut reply);
                }
                None => {
                    reply.extend_from_slice(b"\x1bP0+r");
                    // Echoed only when it is hex: anything else (a CR and a
                    // command line) would be typed into the shell's input.
                    if name.is_some() {
                        reply.extend_from_slice(name_hex);
                    }
                }
            }
            reply.extend_from_slice(b"\x1b\\");
            self.host.write_to_pty(&reply);
        }
    }
}

/// Parses `38;5;n`, `38;2;r;g;b` and the colon forms `38:5:n`,
/// `38:2::r:g:b`, `38:2:r:g:b`. Advances `i` past what it consumed.
fn extended_color(params: &Params, i: &mut usize) -> Option<Color> {
    let p = params.get(*i)?;
    let to_u8 = |v: u16| u8::try_from(v).ok();
    if p.len() > 1 {
        return match p[1] {
            5 => p.get(2).copied().and_then(to_u8).map(Color::indexed),
            2 => {
                let rgb = match p.len() {
                    n if n >= 6 => &p[3..6],
                    5 => &p[2..5],
                    _ => return None,
                };
                Some(Color::rgb(to_u8(rgb[0])?, to_u8(rgb[1])?, to_u8(rgb[2])?))
            }
            _ => None,
        };
    }
    match params.value(*i + 1) {
        5 if *i + 2 < params.len() => {
            let v = params.value(*i + 2);
            *i += 2;
            to_u8(v).map(Color::indexed)
        }
        2 if *i + 4 < params.len() => {
            let (r, g, b) = (params.value(*i + 2), params.value(*i + 3), params.value(*i + 4));
            *i += 4;
            Some(Color::rgb(to_u8(r)?, to_u8(g)?, to_u8(b)?))
        }
        _ => {
            // Malformed: skip the rest, as xterm does.
            *i = params.len();
            None
        }
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The cursor column after a width change. A cursor parked after the last
/// column (pending wrap) moves on to the next column when the screen widens
/// (it once stayed, and the next character overwrote the last one); when it
/// narrows, the cursor is clamped and the wrap forgotten, as before.
fn resized_col(col: usize, pending: bool, old_cols: usize, cols: usize) -> (usize, bool) {
    if pending && cols > old_cols { ((col + 1).min(cols - 1), false) } else { (col.min(cols - 1), false) }
}

/// The reply to an OSC 52 query (`OSC 52 ; c ; ? ST`): `data` base64
/// encoded, ended with `end` (as the query was: [`Host::clipboard_load`]
/// says how). For hosts that answer later, outside `clipboard_load` (the
/// clipboard lives on another thread); also an OSC 52 that sets another
/// terminal's clipboard (`end` ST then).
pub fn osc52_reply(kind: ClipboardKind, data: &[u8], end: &[u8]) -> Vec<u8> {
    let c = if kind == ClipboardKind::Clipboard { 'c' } else { 'p' };
    let mut out = Vec::from(format!("\x1b]52;{c};").as_bytes());
    base64_encode(data, &mut out);
    out.extend_from_slice(end);
    out
}

pub(crate) fn base64_encode(data: &[u8], out: &mut Vec<u8>) {
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * k)) as usize & 63]);
            } else {
                out.push(b'=');
            }
        }
    }
}

pub(crate) fn base64_decode(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    let mut padding = 0;
    for &c in data {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        if padding > 0 {
            return None;
        }
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    if padding > 2 {
        return None;
    }
    Some(out)
}

fn hex_decode(s: &[u8]) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    s.chunks(2)
        .map(|p| {
            let h = (p[0] as char).to_digit(16)?;
            let l = (p[1] as char).to_digit(16)?;
            Some((h * 16 + l) as u8)
        })
        .collect()
}

fn hex_encode(s: &[u8], out: &mut Vec<u8>) {
    const H: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s {
        out.push(H[(b >> 4) as usize]);
        out.push(H[(b & 15) as usize]);
    }
}

// The terminal moves between threads (behind a mutex in the app).
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<Terminal>();
};
