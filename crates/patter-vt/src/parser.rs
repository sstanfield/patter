//! The escape sequence parser.
//!
//! A hand-written state machine following Paul Williams' DEC parser diagram
//! (<https://vt100.net/emu/dec_ansi_parser>), the same model the `vte` crate
//! implements, with these choices (see `design/decisions.md`):
//!
//! - UTF-8 is decoded in the ground state, incrementally across calls. An
//!   invalid sequence gives one U+FFFD per maximal invalid subpart. Raw 8-bit
//!   C1 bytes are not controls: in a UTF-8 terminal they are invalid UTF-8.
//! - Runs of printable ASCII are handed over in one [`Perform::print_ascii`]
//!   call; that is where throughput comes from.
//! - Up to [`MAX_PARAMS`] parameters with up to [`MAX_SUBPARAMS`] values each
//!   (colon sub-parameters). Values saturate at 65535; excess parameters are
//!   dropped and the sequence still dispatches.
//! - OSC and DCS strings are collected into a buffer with a length limit and
//!   dispatched whole; over the limit the string is dropped. APC, PM and SOS
//!   are consumed and ignored. CAN and SUB end a string (it is dispatched, as
//!   the diagram's exit actions say) and abort any other sequence.
//! - `ESC k ... ST` (the old screen/st title string) is collected like an OSC.

use alloc::vec::Vec;

/// Maximum number of parameters in a control sequence.
pub const MAX_PARAMS: usize = 32;
/// Maximum number of values (the parameter and its colon sub-parameters) per parameter.
pub const MAX_SUBPARAMS: usize = 8;
const MAX_INTERMEDIATES: usize = 2;

/// String length limits for [`Parser`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Longest OSC string other than OSC 52, in bytes.
    pub osc: usize,
    /// Longest OSC 52 (clipboard) string, in bytes.
    pub osc52: usize,
    /// Longest DCS payload, in bytes.
    pub dcs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { osc: 4096, osc52: 1 << 20, dcs: 4096 }
    }
}

/// The parameters of a CSI or DCS sequence.
///
/// A missing parameter reads as 0, so `CSI ;5H` has parameters `[0, 5]`. A
/// sequence without parameters has one parameter, 0.
#[derive(Clone)]
pub struct Params {
    len: usize,
    vals: [[u16; MAX_SUBPARAMS]; MAX_PARAMS],
    sub_len: [u8; MAX_PARAMS],
    truncated: bool,
    /// Past the last parameter slot: input is dropped until the sequence ends.
    overflow: bool,
    /// Past the last sub-parameter slot of the current parameter.
    sub_overflow: bool,
}

impl Params {
    const fn new() -> Params {
        Params {
            len: 0,
            vals: [[0; MAX_SUBPARAMS]; MAX_PARAMS],
            sub_len: [0; MAX_PARAMS],
            truncated: false,
            overflow: false,
            sub_overflow: false,
        }
    }

    /// Number of parameters.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True if there are no parameters (never after a dispatch; see the type docs).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Parameter `i` with its sub-parameters (`38:2::1:2:3` is one parameter of 6 values).
    pub fn get(&self, i: usize) -> Option<&[u16]> {
        (i < self.len).then(|| &self.vals[i][..self.sub_len[i] as usize])
    }

    /// The main value of parameter `i`, 0 if missing.
    pub fn value(&self, i: usize) -> u16 {
        if i < self.len { self.vals[i][0] } else { 0 }
    }

    /// The main value of parameter `i`, `default` if missing or 0.
    pub fn value_or(&self, i: usize, default: u16) -> u16 {
        match self.value(i) {
            0 => default,
            v => v,
        }
    }

    /// The parameters in order.
    pub fn iter(&self) -> impl Iterator<Item = &[u16]> {
        (0..self.len).map(move |i| &self.vals[i][..self.sub_len[i] as usize])
    }

    /// True if parameters or sub-parameters beyond the limits were dropped.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    fn clear(&mut self) {
        self.len = 0;
        self.truncated = false;
        self.overflow = false;
        self.sub_overflow = false;
        self.sub_len[0] = 0;
        self.vals[0][0] = 0;
    }

    /// Starts the first parameter, if none has been started.
    #[inline]
    fn ensure_started(&mut self) {
        if self.len == 0 {
            self.len = 1;
            self.sub_len[0] = 1;
            self.vals[0][0] = 0;
        }
    }

    #[inline]
    fn digit(&mut self, d: u8) {
        if self.overflow || self.sub_overflow {
            return;
        }
        self.ensure_started();
        let i = self.len - 1;
        let j = self.sub_len[i] as usize - 1;
        let v = &mut self.vals[i][j];
        *v = v.saturating_mul(10).saturating_add((d - b'0') as u16);
    }

    #[inline]
    fn next_param(&mut self) {
        self.ensure_started();
        self.sub_overflow = false;
        if self.len == MAX_PARAMS || self.overflow {
            // Everything after the last parameter we keep is dropped.
            self.truncated = true;
            self.overflow = true;
            return;
        }
        self.sub_len[self.len] = 1;
        self.vals[self.len][0] = 0;
        self.len += 1;
    }

    #[inline]
    fn next_subparam(&mut self) {
        if self.overflow {
            return;
        }
        self.ensure_started();
        let i = self.len - 1;
        if self.sub_len[i] as usize == MAX_SUBPARAMS {
            self.truncated = true;
            self.sub_overflow = true;
            return;
        }
        let j = self.sub_len[i] as usize;
        self.vals[i][j] = 0;
        self.sub_len[i] += 1;
    }
}

impl core::fmt::Debug for Params {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// What the parser recognised. Implemented by the terminal; also usable on its
/// own (a multiplexer, a filter, a test harness).
pub trait Perform {
    /// A printable character (never C0, DEL or C1).
    fn print(&mut self, c: char);
    /// A run of printable ASCII (all bytes in 0x20..=0x7E).
    fn print_ascii(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.print(b as char);
        }
    }
    /// A C0 control (0x00..=0x1F except ESC), or a C1 control code point
    /// (U+0080..U+009F) received as UTF-8.
    fn execute(&mut self, byte: u8);
    /// `CSI <intermediates> <params> <intermediates> <final>`; private markers
    /// (`? > < =`) are in `intermediates`, first.
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8);
    /// `ESC <intermediates> <final>`.
    fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8);
    /// An OSC string (without `ESC ]` and terminator); `bell` if it ended with BEL.
    fn osc_dispatch(&mut self, data: &[u8], bell: bool);
    /// A complete DCS string.
    fn dcs_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8, data: &[u8]);
    /// `ESC k <title> ST`.
    fn title_dispatch(&mut self, _data: &[u8]) {}
}

/// Length of the run of printable ASCII (0x20..=0x7E) at the start of
/// `bytes`, eight bytes at a time.
#[inline]
fn printable_ascii_len(bytes: &[u8]) -> usize {
    const LO: u64 = 0x0101_0101_0101_0101;
    const HI: u64 = 0x8080_8080_8080_8080;
    let mut i = 0;
    while i + 8 <= bytes.len() {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        // A byte < 0x20, or a byte > 0x7E (0x7F and anything with the high bit).
        let below = w.wrapping_sub(LO * 0x20) & !w & HI;
        let above = (w.wrapping_add(LO) | w) & HI;
        let mask = below | above;
        if mask != 0 {
            // Borrows and carries only create false hits in bytes above a
            // true one, so the lowest flagged byte is where the run ends.
            return i + (mask.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < bytes.len() && (0x20..=0x7E).contains(&bytes[i]) {
        i += 1;
    }
    i
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    DcsEntry,
    DcsParam,
    DcsIntermediate,
    DcsPassthrough,
    DcsIgnore,
    OscString,
    /// SOS, PM, APC: consumed until ST.
    IgnoreString,
    /// `ESC k`: collected until ST.
    TitleString,
}

/// The parser. Feed it bytes with [`advance`](Parser::advance).
#[derive(Clone)]
pub struct Parser {
    state: State,
    params: Params,
    intermediates: [u8; MAX_INTERMEDIATES],
    n_intermediates: usize,
    /// More intermediates than we keep: the sequence is not dispatched.
    ignoring: bool,
    dcs_final: u8,
    string: Vec<u8>,
    string_overflow: bool,
    limits: Limits,
    // UTF-8 decoder state.
    utf8_cp: u32,
    utf8_need: u8,
    /// Allowed range of the next continuation byte.
    utf8_lo: u8,
    utf8_hi: u8,
}

impl Default for Parser {
    fn default() -> Self {
        Self::new(Limits::default())
    }
}

impl core::fmt::Debug for Parser {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Parser").field("state", &self.state).finish_non_exhaustive()
    }
}

impl Parser {
    /// A parser in the ground state.
    pub fn new(limits: Limits) -> Parser {
        Parser {
            state: State::Ground,
            params: Params::new(),
            intermediates: [0; MAX_INTERMEDIATES],
            n_intermediates: 0,
            ignoring: false,
            dcs_final: 0,
            string: Vec::new(),
            string_overflow: false,
            limits,
            utf8_cp: 0,
            utf8_need: 0,
            utf8_lo: 0x80,
            utf8_hi: 0xBF,
        }
    }

    /// True in the ground state with no partial UTF-8 sequence pending.
    pub fn is_ground(&self) -> bool {
        self.state == State::Ground && self.utf8_need == 0
    }

    /// True inside a string (OSC, DCS, a title, or one being ignored): what
    /// comes next is swallowed until the string's terminator.
    pub fn in_string(&self) -> bool {
        matches!(
            self.state,
            State::DcsPassthrough | State::DcsIgnore | State::OscString | State::IgnoreString | State::TitleString
        )
    }

    /// Back to the ground state, dropping anything partial.
    pub fn reset(&mut self) {
        self.state = State::Ground;
        self.utf8_need = 0;
        self.string.clear();
        self.string.shrink_to(4096);
    }

    /// Parses `bytes`, calling `p` for everything recognised.
    pub fn advance<P: Perform + ?Sized>(&mut self, bytes: &[u8], p: &mut P) {
        let mut i = 0;
        while i < bytes.len() {
            if self.state == State::Ground {
                i += self.ground(&bytes[i..], p);
            } else {
                let start = i;
                // Parameter bytes of a CSI in a tight loop: the same as `byte`
                // does for them, without the state dispatch per byte.
                if matches!(self.state, State::CsiEntry | State::CsiParam) {
                    let mut j = i;
                    while j < bytes.len() {
                        match bytes[j] {
                            d @ b'0'..=b'9' => self.params.digit(d),
                            b';' => self.params.next_param(),
                            b':' => self.params.next_subparam(),
                            _ => break,
                        }
                        j += 1;
                    }
                    if j > i {
                        self.state = State::CsiParam;
                        i = j;
                        continue;
                    }
                }
                // Bulk-collect string payloads; the common byte needs no state change.
                if matches!(self.state, State::OscString | State::DcsPassthrough | State::TitleString) {
                    // DEL too: the byte path decides what it means (dropped in
                    // DCS), so the result does not depend on read boundaries.
                    let n = bytes[i..].iter().position(|&b| b < 0x20 || b == 0x7F).unwrap_or(bytes.len() - i);
                    if n > 0 {
                        self.put_string(&bytes[start..start + n]);
                        i += n;
                        continue;
                    }
                }
                self.byte(bytes[i], p);
                i += 1;
            }
        }
    }

    fn ground<P: Perform + ?Sized>(&mut self, bytes: &[u8], p: &mut P) -> usize {
        let b = bytes[0];
        if self.utf8_need > 0 {
            return self.utf8_continue(b, p);
        }
        match b {
            0x20..=0x7E => {
                let n = printable_ascii_len(bytes);
                p.print_ascii(&bytes[..n]);
                n
            }
            0x1B => {
                self.enter_escape();
                1
            }
            0x00..=0x1F => {
                p.execute(b);
                1
            }
            0x7F => 1,
            _ => self.utf8_start(bytes, p),
        }
    }

    /// A UTF-8 lead byte (or an invalid byte) at `bytes[0]`. Decodes the whole
    /// sequence at once when it is in `bytes`, else starts the incremental
    /// decoder. Returns the bytes consumed; on an invalid continuation byte
    /// that byte is not consumed (it is processed again from the ground state),
    /// exactly as the incremental decoder does.
    #[inline]
    fn utf8_start<P: Perform + ?Sized>(&mut self, bytes: &[u8], p: &mut P) -> usize {
        let b = bytes[0];
        let (need, cp, lo, hi) = match b {
            0xC2..=0xDF => (1, b & 0x1F, 0x80, 0xBF),
            0xE0 => (2, b & 0x0F, 0xA0, 0xBF),
            0xE1..=0xEC | 0xEE..=0xEF => (2, b & 0x0F, 0x80, 0xBF),
            0xED => (2, b & 0x0F, 0x80, 0x9F),
            0xF0 => (3, b & 0x07, 0x90, 0xBF),
            0xF1..=0xF3 => (3, b & 0x07, 0x80, 0xBF),
            0xF4 => (3, b & 0x07, 0x80, 0x8F),
            _ => {
                p.print(char::REPLACEMENT_CHARACTER);
                return 1;
            }
        };
        if bytes.len() > need as usize {
            let mut cp = cp as u32;
            for (k, &c) in bytes[1..=need as usize].iter().enumerate() {
                let (lo, hi) = if k == 0 { (lo, hi) } else { (0x80, 0xBF) };
                if c < lo || c > hi {
                    p.print(char::REPLACEMENT_CHARACTER);
                    return k + 1;
                }
                cp = (cp << 6) | (c & 0x3F) as u32;
            }
            self.dispatch_decoded(cp, p);
            return need as usize + 1;
        }
        self.utf8_need = need;
        self.utf8_cp = cp as u32;
        self.utf8_lo = lo;
        self.utf8_hi = hi;
        1
    }

    /// A complete code point from the decoder: C1 code points execute.
    #[inline]
    fn dispatch_decoded<P: Perform + ?Sized>(&mut self, cp: u32, p: &mut P) {
        // The lead/continuation ranges exclude surrogates and overlong forms.
        let c = char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER);
        if (0x80..=0x9F).contains(&cp) {
            p.execute(cp as u8);
        } else {
            p.print(c);
        }
    }

    /// Returns the number of bytes consumed (0 if `b` ended an invalid
    /// sequence and must be processed again from the ground state).
    fn utf8_continue<P: Perform + ?Sized>(&mut self, b: u8, p: &mut P) -> usize {
        if b < self.utf8_lo || b > self.utf8_hi {
            self.utf8_need = 0;
            p.print(char::REPLACEMENT_CHARACTER);
            return 0;
        }
        self.utf8_cp = (self.utf8_cp << 6) | (b & 0x3F) as u32;
        self.utf8_lo = 0x80;
        self.utf8_hi = 0xBF;
        self.utf8_need -= 1;
        if self.utf8_need == 0 {
            self.dispatch_decoded(self.utf8_cp, p);
        }
        1
    }

    fn enter_escape(&mut self) {
        self.state = State::Escape;
        self.n_intermediates = 0;
        self.ignoring = false;
        self.params.clear();
    }

    fn collect(&mut self, b: u8) {
        if self.n_intermediates == MAX_INTERMEDIATES {
            self.ignoring = true;
        } else {
            self.intermediates[self.n_intermediates] = b;
            self.n_intermediates += 1;
        }
    }

    fn start_string(&mut self, state: State) {
        self.state = state;
        self.string.clear();
        self.string_overflow = false;
    }

    fn string_limit(&self) -> usize {
        match self.state {
            State::DcsPassthrough => self.limits.dcs,
            // Only an OSC: an `ESC k` title starting with "52;" is a title.
            State::OscString if self.string.starts_with(b"52;") => self.limits.osc52,
            _ => self.limits.osc,
        }
    }

    fn put_string(&mut self, bytes: &[u8]) {
        if self.string_overflow {
            return;
        }
        self.string.extend_from_slice(bytes);
        // The OSC 52 limit applies once the string is known to start with "52;".
        if self.string.len() > self.string_limit() {
            self.string_overflow = true;
            self.string.clear();
        }
    }

    /// Ends a string state; dispatches unless it overflowed or was aborted.
    fn end_string<P: Perform + ?Sized>(&mut self, p: &mut P, bell: bool) {
        if !self.string_overflow {
            match self.state {
                State::OscString => p.osc_dispatch(&self.string, bell),
                State::DcsPassthrough => {
                    if !self.ignoring {
                        p.dcs_dispatch(
                            &self.params,
                            &self.intermediates[..self.n_intermediates],
                            self.dcs_final,
                            &self.string,
                        )
                    }
                }
                State::TitleString => p.title_dispatch(&self.string),
                _ => {}
            }
        }
        if self.string.capacity() > 65536 {
            self.string = Vec::new();
        } else {
            self.string.clear();
        }
    }

    fn csi_dispatch<P: Perform + ?Sized>(&mut self, p: &mut P, b: u8) {
        self.state = State::Ground;
        if self.ignoring {
            return;
        }
        self.params.ensure_started();
        p.csi_dispatch(&self.params, &self.intermediates[..self.n_intermediates], b);
    }

    fn byte<P: Perform + ?Sized>(&mut self, b: u8, p: &mut P) {
        use State::*;
        // "Anywhere" transitions.
        match b {
            0x18 | 0x1A => {
                // CAN, SUB: abort the sequence. A string still runs its exit
                // action (dispatch), as in the diagram and vte.
                if matches!(self.state, OscString | DcsPassthrough | TitleString) {
                    self.end_string(p, false);
                }
                p.execute(b);
                self.state = Ground;
                return;
            }
            0x1B => {
                if matches!(self.state, OscString | DcsPassthrough | TitleString) {
                    // ESC ends the string (ESC \ is ST); the `\` is dispatched as ESC.
                    self.end_string(p, false);
                }
                self.enter_escape();
                return;
            }
            _ => {}
        }
        match self.state {
            Ground => unreachable!(),
            Escape => match b {
                0x00..=0x1F => p.execute(b),
                0x20..=0x2F => {
                    self.collect(b);
                    self.state = EscapeIntermediate;
                }
                b'P' => {
                    self.params.clear();
                    self.state = DcsEntry;
                }
                b'[' => {
                    self.params.clear();
                    self.state = CsiEntry;
                }
                b']' => self.start_string(OscString),
                b'X' | b'^' | b'_' => self.state = IgnoreString,
                b'k' => self.start_string(TitleString),
                0x30..=0x7E => {
                    self.state = Ground;
                    if !self.ignoring {
                        p.esc_dispatch(&[], b);
                    }
                }
                _ => {} // DEL and bytes >= 0x80 are ignored
            },
            EscapeIntermediate => match b {
                0x00..=0x1F => p.execute(b),
                0x20..=0x2F => self.collect(b),
                0x30..=0x7E => {
                    self.state = Ground;
                    if !self.ignoring {
                        p.esc_dispatch(&self.intermediates[..self.n_intermediates], b);
                    }
                }
                _ => {}
            },
            CsiEntry => match b {
                0x00..=0x1F => p.execute(b),
                0x20..=0x2F => {
                    self.collect(b);
                    self.state = CsiIntermediate;
                }
                b'0'..=b'9' => {
                    self.params.digit(b);
                    self.state = CsiParam;
                }
                b':' => {
                    self.params.next_subparam();
                    self.state = CsiParam;
                }
                b';' => {
                    self.params.next_param();
                    self.state = CsiParam;
                }
                0x3C..=0x3F => {
                    self.collect(b);
                    self.state = CsiParam;
                }
                0x40..=0x7E => self.csi_dispatch(p, b),
                _ => {}
            },
            CsiParam => match b {
                0x00..=0x1F => p.execute(b),
                0x20..=0x2F => {
                    self.collect(b);
                    self.state = CsiIntermediate;
                }
                b'0'..=b'9' => self.params.digit(b),
                b':' => self.params.next_subparam(),
                b';' => self.params.next_param(),
                0x3C..=0x3F => self.state = CsiIgnore,
                0x40..=0x7E => self.csi_dispatch(p, b),
                _ => {}
            },
            CsiIntermediate => match b {
                0x00..=0x1F => p.execute(b),
                0x20..=0x2F => self.collect(b),
                0x30..=0x3F => self.state = CsiIgnore,
                0x40..=0x7E => self.csi_dispatch(p, b),
                _ => {}
            },
            CsiIgnore => match b {
                0x00..=0x1F => p.execute(b),
                0x40..=0x7E => self.state = Ground,
                _ => {}
            },
            DcsEntry => match b {
                0x20..=0x2F => {
                    self.collect(b);
                    self.state = DcsIntermediate;
                }
                b'0'..=b'9' => {
                    self.params.digit(b);
                    self.state = DcsParam;
                }
                b':' => {
                    self.params.next_subparam();
                    self.state = DcsParam;
                }
                b';' => {
                    self.params.next_param();
                    self.state = DcsParam;
                }
                0x3C..=0x3F => {
                    self.collect(b);
                    self.state = DcsParam;
                }
                0x40..=0x7E => self.dcs_hook(b),
                _ => {}
            },
            DcsParam => match b {
                0x20..=0x2F => {
                    self.collect(b);
                    self.state = DcsIntermediate;
                }
                b'0'..=b'9' => self.params.digit(b),
                b':' => self.params.next_subparam(),
                b';' => self.params.next_param(),
                0x3C..=0x3F => self.state = DcsIgnore,
                0x40..=0x7E => self.dcs_hook(b),
                _ => {}
            },
            DcsIntermediate => match b {
                0x20..=0x2F => self.collect(b),
                0x30..=0x3F => self.state = DcsIgnore,
                0x40..=0x7E => self.dcs_hook(b),
                _ => {}
            },
            DcsPassthrough => match b {
                0x7F => {}
                _ => self.put_string(&[b]),
            },
            DcsIgnore | IgnoreString => {}
            OscString | TitleString => match b {
                0x07 => {
                    self.end_string(p, true);
                    self.state = Ground;
                }
                0x00..=0x1F => {}
                _ => self.put_string(&[b]),
            },
        }
    }

    fn dcs_hook(&mut self, b: u8) {
        self.params.ensure_started();
        self.dcs_final = b;
        self.start_string(State::DcsPassthrough);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec;

    #[derive(Default)]
    struct Log(Vec<String>);

    impl Perform for Log {
        fn print(&mut self, c: char) {
            self.0.push(format!("print {c:?}"));
        }
        fn print_ascii(&mut self, bytes: &[u8]) {
            self.0.push(format!("ascii {:?}", core::str::from_utf8(bytes).unwrap()));
        }
        fn execute(&mut self, byte: u8) {
            self.0.push(format!("exec {byte:#04x}"));
        }
        fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8) {
            self.0.push(format!(
                "csi {:?} {params:?} {}",
                core::str::from_utf8(intermediates).unwrap(),
                final_byte as char
            ));
        }
        fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8) {
            self.0.push(format!("esc {:?} {}", core::str::from_utf8(intermediates).unwrap(), final_byte as char));
        }
        fn osc_dispatch(&mut self, data: &[u8], bell: bool) {
            self.0.push(format!("osc {:?} bell={bell}", String::from_utf8_lossy(data)));
        }
        fn dcs_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8, data: &[u8]) {
            self.0.push(format!(
                "dcs {:?} {params:?} {} {:?}",
                core::str::from_utf8(intermediates).unwrap(),
                final_byte as char,
                String::from_utf8_lossy(data)
            ));
        }
        fn title_dispatch(&mut self, data: &[u8]) {
            self.0.push(format!("title {:?}", String::from_utf8_lossy(data)));
        }
    }

    fn parse(chunks: &[&[u8]]) -> Vec<String> {
        let mut p = Parser::default();
        let mut log = Log::default();
        for c in chunks {
            p.advance(c, &mut log);
        }
        log.0
    }

    #[test]
    fn ascii_run_and_controls() {
        assert_eq!(parse(&[b"ab\r\ncd"]), ["ascii \"ab\"", "exec 0x0d", "exec 0x0a", "ascii \"cd\""]);
    }

    #[test]
    fn csi_params_and_subparams() {
        assert_eq!(parse(&[b"\x1b[38:2::1:2:3;1m"]), ["csi \"\" [[38, 2, 0, 1, 2, 3], [1]] m"]);
        assert_eq!(parse(&[b"\x1b[m"]), ["csi \"\" [[0]] m"]);
        assert_eq!(parse(&[b"\x1b[;5H"]), ["csi \"\" [[0], [5]] H"]);
        assert_eq!(parse(&[b"\x1b[?25h"]), ["csi \"?\" [[25]] h"]);
        assert_eq!(parse(&[b"\x1b[2 q"]), ["csi \" \" [[2]] q"]);
        assert_eq!(parse(&[b"\x1b[99999A"]), ["csi \"\" [[65535]] A"]);
    }

    #[test]
    fn csi_split_across_calls() {
        assert_eq!(parse(&[b"\x1b", b"[", b"1", b"2", b";3", b"H"]), ["csi \"\" [[12], [3]] H"]);
    }

    #[test]
    fn too_many_params_are_dropped() {
        let mut s = Vec::from(&b"\x1b["[..]);
        for i in 0..40 {
            s.extend_from_slice(format!("{i};").as_bytes());
        }
        s.push(b'm');
        let mut p = Parser::default();
        struct Count(usize, bool);
        impl Perform for Count {
            fn print(&mut self, _: char) {}
            fn execute(&mut self, _: u8) {}
            fn csi_dispatch(&mut self, params: &Params, _: &[u8], _: u8) {
                self.0 = params.len();
                self.1 = params.truncated();
                assert_eq!(params.value(31), 31);
            }
            fn esc_dispatch(&mut self, _: &[u8], _: u8) {}
            fn osc_dispatch(&mut self, _: &[u8], _: bool) {}
            fn dcs_dispatch(&mut self, _: &Params, _: &[u8], _: u8, _: &[u8]) {}
        }
        let mut c = Count(0, false);
        p.advance(&s, &mut c);
        assert_eq!((c.0, c.1), (MAX_PARAMS, true));
    }

    #[test]
    fn digits_after_the_last_subparameter_are_dropped() {
        // Regression: they were appended to the 8th value (7 became 789).
        assert_eq!(parse(&[b"\x1b[38:1:2:3:4:5:6:7:8:9;1m"]), ["csi \"\" [[38, 1, 2, 3, 4, 5, 6, 7], [1]] m"]);
    }

    #[test]
    fn private_marker_after_params_is_ignored() {
        assert_eq!(parse(&[b"\x1b[1?hx"]), ["ascii \"x\""]);
    }

    #[test]
    fn controls_inside_csi_execute() {
        assert_eq!(parse(&[b"\x1b[1\n2H"]), ["exec 0x0a", "csi \"\" [[12]] H"]);
    }

    #[test]
    fn can_aborts_csi() {
        assert_eq!(parse(&[b"\x1b[12\x18H"]), ["exec 0x18", "ascii \"H\""]);
    }

    #[test]
    fn esc_restarts() {
        assert_eq!(parse(&[b"\x1b[12\x1b[3H"]), ["csi \"\" [[3]] H"]);
        assert_eq!(parse(&[b"\x1b(0\x1b#8\x1b7"]), ["esc \"(\" 0", "esc \"#\" 8", "esc \"\" 7"]);
    }

    #[test]
    fn osc_terminators() {
        assert_eq!(parse(&[b"\x1b]0;hi\x07"]), ["osc \"0;hi\" bell=true"]);
        assert_eq!(parse(&[b"\x1b]2;h\xc3\xa9\x1b\\"]), ["osc \"2;hé\" bell=false", "esc \"\" \\"]);
        assert_eq!(parse(&[b"\x1b]2;ab", b"cd\x07"]), ["osc \"2;abcd\" bell=true"]);
        assert_eq!(parse(&[b"\x1b]2;ab\x18x"]), ["osc \"2;ab\" bell=false", "exec 0x18", "ascii \"x\""]);
    }

    #[test]
    fn osc_limits() {
        let mut long = Vec::from(&b"\x1b]2;"[..]);
        long.extend(core::iter::repeat_n(b'a', 5000));
        long.extend_from_slice(b"\x07x");
        assert_eq!(parse(&[&long]), ["ascii \"x\""]);
        let mut clip = Vec::from(&b"\x1b]52;c;"[..]);
        clip.extend(core::iter::repeat_n(b'Q', 100_000));
        clip.push(7);
        let log = parse(&[&clip]);
        assert_eq!(log.len(), 1);
        assert!(log[0].starts_with("osc \"52;c;QQQ"));
    }

    #[test]
    fn dcs_collects() {
        assert_eq!(parse(&[b"\x1bP$qm\x1b\\"]), ["dcs \"$\" [[0]] q \"m\"", "esc \"\" \\"]);
        assert_eq!(parse(&[b"\x1bP+q544e\x1b\\"]), ["dcs \"+\" [[0]] q \"544e\"", "esc \"\" \\"]);
    }

    #[test]
    fn apc_pm_sos_ignored() {
        assert_eq!(parse(&[b"\x1b_Gabc\x1b\\x"]), ["esc \"\" \\", "ascii \"x\""]);
        // BEL does not end SOS/PM/APC; only ST does.
        assert_eq!(parse(&[b"\x1b^pm\x07x"]), Vec::<String>::new());
    }

    #[test]
    fn title_string() {
        assert_eq!(parse(&[b"\x1bkvim\x1b\\"]), ["title \"vim\"", "esc \"\" \\"]);
    }

    #[test]
    fn utf8_decoding() {
        assert_eq!(parse(&["é中😀".as_bytes()]), ["print 'é'", "print '中'", "print '😀'"]);
        // Split across calls.
        let s = "😀".as_bytes();
        assert_eq!(parse(&[&s[..1], &s[1..3], &s[3..]]), ["print '😀'"]);
        // Invalid: lone continuation, overlong, surrogate, truncated by ESC and by ASCII.
        assert_eq!(parse(&[b"\x80"]), ["print '\u{fffd}'"]);
        assert_eq!(parse(&[b"\xc0\xaf"]), ["print '\u{fffd}'", "print '\u{fffd}'"]);
        assert_eq!(parse(&[b"\xed\xa0\x80"]), vec!["print '\u{fffd}'"; 3]);
        assert_eq!(parse(&[b"\xe4\xb8a"]), ["print '\u{fffd}'", "ascii \"a\""]);
        assert_eq!(parse(&[b"\xe4\x1b[m"]), ["print '\u{fffd}'", "csi \"\" [[0]] m"]);
        // Maximal subpart: F1 80 80 then 'a' is one U+FFFD.
        assert_eq!(parse(&[b"\xf1\x80\x80a"]), ["print '\u{fffd}'", "ascii \"a\""]);
        // C1 code point received as UTF-8 executes, a raw C1 byte does not.
        assert_eq!(parse(&[b"\xc2\x9b"]), ["exec 0x9b"]);
        assert_eq!(parse(&[b"\x9b"]), ["print '\u{fffd}'"]);
    }

    #[test]
    fn printable_run_length() {
        for len in 0..40 {
            for bad in [0x00u8, 0x1f, 0x7f, 0x80, 0xff] {
                for pos in 0..=len {
                    let mut v = alloc::vec![b'a'; len];
                    v.insert(pos, bad);
                    assert_eq!(printable_ascii_len(&v), pos, "len {len} bad {bad:#x} at {pos}");
                }
            }
            assert_eq!(printable_ascii_len(&alloc::vec![b'~'; len]), len);
            assert_eq!(printable_ascii_len(&alloc::vec![b' '; len]), len);
        }
        // Several offending bytes in one word, against a naive scan.
        let mut x: u32 = 12345;
        for _ in 0..20_000 {
            let v: Vec<u8> = (0..24)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    if x.is_multiple_of(5) { x as u8 } else { b'a' }
                })
                .collect();
            let naive = v.iter().position(|b| !(0x20..=0x7e).contains(b)).unwrap_or(v.len());
            assert_eq!(printable_ascii_len(&v), naive, "{v:?}");
        }
    }

    #[test]
    fn del_ignored_in_ground() {
        assert_eq!(parse(&[b"a\x7fb"]), ["ascii \"a\"", "ascii \"b\""]);
    }
}
