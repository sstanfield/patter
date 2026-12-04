//! Terminal modes, damage and cursor views: the read-only state front ends need.

use alloc::vec::Vec;

/// Which mouse events the application asked for (DEC modes 1000/1002/1003).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MouseTracking {
    /// No mouse reporting.
    #[default]
    None,
    /// 1000: presses and releases (and the wheel).
    Press,
    /// 1002: also motion while a button is held.
    ButtonMotion,
    /// 1003: all motion.
    AnyMotion,
}

/// How mouse events are encoded (DEC modes 1006/1016).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MouseEncoding {
    /// Legacy X10 bytes (`CSI M b x y`), coordinates up to 223.
    #[default]
    X10,
    /// 1006: `CSI < b ; x ; y M/m`.
    Sgr,
    /// 1016: like SGR with pixel coordinates.
    SgrPixels,
}

/// The modes that front ends and the input encoder need. Read-only outside
/// the core: the application changes them with escape sequences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM (1): cursor keys send `ESC O x`.
    pub app_cursor: bool,
    /// DECKPAM / DECKPNM: keypad sends application sequences.
    pub app_keypad: bool,
    /// DECAWM (7): autowrap at the right margin.
    pub autowrap: bool,
    /// DECOM (6): cursor addressing relative to the scroll region.
    pub origin: bool,
    /// IRM (4): insert mode.
    pub insert: bool,
    /// LNM (20): LF also does CR, Enter sends CR LF.
    pub newline: bool,
    /// DECTCEM (25): cursor visible.
    pub cursor_visible: bool,
    /// Mode 12: cursor blink requested by the application.
    pub cursor_blink: bool,
    /// DECSCNM (5): reverse video.
    pub reverse_video: bool,
    /// The alternate screen is active (47, 1047, 1049).
    pub alt_screen: bool,
    /// Mouse reporting.
    pub mouse: MouseTracking,
    /// Mouse encoding.
    pub mouse_encoding: MouseEncoding,
    /// Focus in/out reporting (1004).
    pub focus_reporting: bool,
    /// Bracketed paste (2004).
    pub bracketed_paste: bool,
    /// Synchronized output (2026): hold rendering while set.
    pub synchronized_output: bool,
    /// Grapheme cluster mode (2027): cluster widths from the whole cluster.
    pub grapheme_clusters: bool,
    /// Kitty keyboard protocol: the active screen's current enhancement
    /// flags (1 disambiguate, 2 event types, 4 alternate keys, 8 all keys as
    /// escape codes, 16 associated text); 0 means the legacy encoding.
    pub kitty_keyboard: u8,
    /// Key pass-through ([`KEY_PASSTHROUGH`], patter's own, D-85): the
    /// program asks for the chords its terminal would act on itself for the
    /// session (copy, find, scrolling ...) and for Cmd chords, sent as
    /// `CSI u` ([`crate::input::encode_passthrough`]). The embedder applies
    /// it; the core only keeps it.
    pub key_passthrough: bool,
    /// XTSHIFTESCAPE (`CSI > 1 s` or `2`): Shift with the mouse is the
    /// program's (a modifier in its reports), not the terminal's way to take
    /// the mouse back.
    pub shift_escape: bool,
}

/// The DEC private mode number of [`Modes::key_passthrough`]: "PATT" on a
/// phone keypad; checked against the modes other terminals use (D-91).
pub const KEY_PASSTHROUGH: u16 = 7288;

impl Default for Modes {
    fn default() -> Self {
        Modes {
            app_cursor: false,
            app_keypad: false,
            autowrap: true,
            origin: false,
            insert: false,
            newline: false,
            cursor_visible: true,
            cursor_blink: false,
            reverse_video: false,
            alt_screen: false,
            mouse: MouseTracking::None,
            mouse_encoding: MouseEncoding::X10,
            focus_reporting: false,
            bracketed_paste: false,
            synchronized_output: false,
            grapheme_clusters: false,
            kitty_keyboard: 0,
            key_passthrough: false,
            shift_escape: false,
        }
    }
}

/// Cursor shape (DECSCUSR).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CursorShape {
    /// A filled block.
    #[default]
    Block,
    /// An underline.
    Underline,
    /// A vertical bar.
    Bar,
}

/// What a renderer needs to draw the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorView {
    /// Row on the active screen (not adjusted for the scrollback view).
    pub row: usize,
    /// Column.
    pub col: usize,
    /// Shape.
    pub shape: CursorShape,
    /// The application asked for blinking (honoured only if enabled in config).
    pub blinking: bool,
    /// DECTCEM.
    pub visible: bool,
    /// The program chose the style (DECSCUSR 1 to 6, or mode 12); false at
    /// start, after RIS and after DECSCUSR 0. A terminal drawn into
    /// another (pitter) then leaves that terminal's own style alone.
    pub styled: bool,
    /// The cursor is past the last column; the next character wraps.
    pub wrap_pending: bool,
}

/// A fixed-size set of small integers.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BitSet {
    words: Vec<u64>,
    len: usize,
}

impl BitSet {
    /// An empty set for values `0..len`.
    pub fn new(len: usize) -> BitSet {
        BitSet { words: alloc::vec![0; len.div_ceil(64)], len }
    }

    /// The capacity (values are `0..len`).
    pub fn capacity(&self) -> usize {
        self.len
    }

    /// Adds `i` (ignored if out of range).
    pub fn insert(&mut self, i: usize) {
        if i < self.len {
            self.words[i / 64] |= 1 << (i % 64);
        }
    }

    /// True if `i` is in the set.
    pub fn contains(&self, i: usize) -> bool {
        i < self.len && self.words[i / 64] & (1 << (i % 64)) != 0
    }

    /// True if no value is in the set.
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|w| *w == 0)
    }

    /// The values in increasing order.
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.len).filter(|i| self.contains(*i))
    }

    /// Number of values in the set.
    pub fn count(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }
}

/// What changed since the last [`Terminal::take_damage`](crate::Terminal::take_damage).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    /// Everything must be redrawn: resize, screen switch, palette change,
    /// reverse video, scrollback view change, reset.
    pub all: bool,
    /// Visible rows (display indices) whose content or identity changed.
    pub rows: BitSet,
    /// The cursor moved or changed shape or visibility.
    pub cursor: bool,
}

impl Damage {
    /// True if nothing needs redrawing.
    pub fn is_empty(&self) -> bool {
        !self.all && !self.cursor && self.rows.is_empty()
    }
}
