//! Input decoding: the bytes a terminal sends for keys, the mouse, pastes
//! and focus, back into events. The inverse of [`super::encode_key`],
//! [`super::encode_kitty_key`], [`super::encode_mouse`],
//! [`super::encode_paste`] and [`super::encode_focus`], for a program that
//! is itself a terminal (pitter reads the terminal it runs in, then encodes
//! each event again for the pane it goes to).
//!
//! Decoding is incremental: [`Decoder::feed`] takes bytes as they arrive
//! (a sequence may be split anywhere) and keeps what is not complete yet.
//! A lone ESC cannot be told from the start of a sequence by its bytes; a
//! caller that sees [`Decoder::pending`] after a short wait calls
//! [`Decoder::flush`], which decides (ESC alone is the Escape key, ESC and
//! one more byte is Alt and that key). With the kitty keyboard protocol on
//! in the terminal, Escape arrives as a sequence and no wait is needed.
//!
//! What is not input (answers to queries: device attributes, cursor
//! position, mode reports, OSC and DCS replies) comes out whole as
//! [`Input::Reply`], for the caller to match against what it asked.
//!
//! Conventions for keys ([`KeyInput`]): a character typed without the
//! kitty protocol is [`Key::Char`] of the character as typed (`'A'`, no
//! Shift: the bytes do not say); with the protocol it is the key's own
//! character (`'a'`) with its modifiers, `shifted` and `text` as reported.

use alloc::string::String;
use alloc::vec::Vec;

use super::{Key, KeyAction, Mods, MouseButton, MouseEvent, MouseEventKind};

/// A decoded key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInput {
    /// The key (see the module's conventions for [`Key::Char`]).
    pub key: Key,
    /// Modifiers held (Shift, Alt, Ctrl, Super).
    pub mods: Mods,
    /// Press, repeat or release (only the kitty protocol reports the last two).
    pub action: KeyAction,
    /// The character the key gives with Shift, where the terminal reported
    /// it (kitty flag 4).
    pub shifted: Option<char>,
    /// The text the key types: the character itself for a typed
    /// character, the reported text with kitty flag 16, else empty.
    pub text: String,
}

impl KeyInput {
    fn new(key: Key, mods: Mods) -> KeyInput {
        let text = match key {
            Key::Char(c) if mods.0 & (Mods::CTRL.0 | Mods::ALT.0 | Mods::SUPER.0) == 0 => {
                let mut s = String::new();
                s.push(c);
                s
            }
            _ => String::new(),
        };
        KeyInput { key, mods, action: KeyAction::Press, shifted: None, text }
    }
}

/// One decoded event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// A key.
    Key(KeyInput),
    /// A mouse report. With SGR pixel coordinates ([`Decoder::set_mouse_pixels`])
    /// `px` and `py` are set and `col` and `row` are 0; otherwise the reverse.
    Mouse(MouseEvent),
    /// Pasted text (bracketed paste), as the terminal sent it. A long paste
    /// comes in several pieces of at most [`PASTE_PIECE`] bytes, never cut
    /// inside a UTF-8 character or between CR and LF.
    Paste(Vec<u8>),
    /// The terminal gained (true) or lost the focus (mode 1004).
    Focus(bool),
    /// A sequence that is not input: a reply to a query (`CSI ? 62 c`,
    /// `CSI 5;1 R`, `OSC 11;rgb:… ST`, `DCS >|name ST`) or one this decoder
    /// does not know. The whole sequence, introducer and terminator
    /// included.
    Reply(Vec<u8>),
}

/// A piece of a long paste, at most.
pub const PASTE_PIECE: usize = 1 << 20;
/// A control sequence (CSI) longer than this is not one: it is dropped.
const CSI_LIMIT: usize = 256;
/// An OSC, DCS or other string longer than this is dropped (an OSC 52
/// reply carries up to the clipboard's size; the parser's own limit).
const STRING_LIMIT: usize = 1 << 20;

/// The end of a bracketed paste.
const PASTE_END: &[u8] = b"\x1b[201~";

/// The decoder's state between calls.
#[derive(Debug, Default)]
pub struct Decoder {
    /// Bytes not decoded yet (an incomplete sequence or character).
    buf: Vec<u8>,
    /// Inside a bracketed paste: the text so far.
    paste: Option<Vec<u8>>,
    /// Inside a string (OSC, DCS, APC...) longer than the limit: its bytes
    /// are dropped up to its terminator.
    discarding: bool,
    /// Inside a control sequence longer than the limit: its bytes are
    /// dropped up to its final byte.
    skipping: bool,
    /// SGR mouse reports carry pixels (mode 1016), not cells.
    pixels: bool,
    /// Of the string held at the start of `buf` (OSC, DCS, APC... cut by a
    /// read), how many bytes after its introducer are known to hold no
    /// end: the next read's bytes are looked at from there. (Looked at
    /// from the start every time, a 1 MiB reply, an OSC 52 clipboard,
    /// coming a kilobyte a read was scanned some 500 MB over on pitter's
    /// one thread: the review of 2026-12-04.)
    scanned: usize,
}

/// What one step at the start of the buffer found.
enum Step {
    /// `n` bytes were used (an event may have been pushed).
    Used(usize),
    /// The bytes may be the start of something longer: wait.
    More,
}

impl Decoder {
    /// A decoder with nothing pending.
    pub fn new() -> Decoder {
        Decoder::default()
    }

    /// Whether SGR mouse reports are in pixels (the caller turned on mode
    /// 1016 in the terminal) or in cells (1006).
    pub fn set_mouse_pixels(&mut self, pixels: bool) {
        self.pixels = pixels;
    }

    /// True while bytes are held that a short wait decides ([`Decoder::flush`]):
    /// an ESC that may be the Escape key or the start of a sequence, alone
    /// or with one character after it (Alt and that key, or an introducer).
    /// Not the rest: an incomplete sequence, character, string or paste
    /// waits for its end however long that takes (a read can end anywhere,
    /// and the next one brings it).
    pub fn pending(&self) -> bool {
        self.paste.is_none()
            && !self.discarding
            && !self.skipping
            && matches!(self.buf.as_slice(), [0x1b] | [0x1b, 0..=0x7f])
    }

    /// True inside a bracketed paste (its end has not arrived yet).
    pub fn in_paste(&self) -> bool {
        self.paste.is_some()
    }

    /// True while bytes are held for an end that only more bytes bring: a
    /// paste, a string (OSC, DCS, APC), a control sequence or a character
    /// cut by a read. Not what [`Decoder::pending`] covers. If nothing comes
    /// for a long while (a second; a paste a few), the end is lost: the
    /// caller calls [`Decoder::give_up`] so typing is not swallowed.
    pub fn held(&self) -> bool {
        self.paste.is_some() || self.discarding || self.skipping || (!self.buf.is_empty() && !self.pending())
    }

    /// Gives up waiting for the end of what is [`Decoder::held`]: a paste is
    /// what came of it (its end marker, if it comes later, is ignored); a
    /// sequence or string is its introducer as Alt and a key, then the rest
    /// decoded as typed (`ESC ] 1` is Alt+] then 1); an over-long sequence
    /// or string being dropped ends; a cut character is dropped.
    pub fn give_up(&mut self, out: &mut Vec<Input>) {
        if let Some(p) = self.paste.take()
            && !p.is_empty()
        {
            out.push(Input::Paste(p));
        }
        self.discarding = false;
        self.skipping = false;
        self.scanned = 0;
        let held = core::mem::take(&mut self.buf);
        match held.as_slice() {
            [0x1b, second, rest @ ..] if second.is_ascii() => {
                let k =
                    control_or_char(*second).unwrap_or_else(|| KeyInput::new(Key::Char(*second as char), Mods::NONE));
                out.push(Input::Key(alt(k)));
                self.feed(rest, out);
            }
            [0x1b, ..] | [] => {}
            // The head of a character whose tail never came.
            [_, ..] if utf8_char(&held).is_none() => {}
            other => self.feed(other, out),
        }
    }

    /// Decodes `bytes`, appending events to `out`.
    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<Input>) {
        self.buf.extend_from_slice(bytes);
        let mut at = 0;
        loop {
            if self.paste.is_some() {
                at = self.paste_bytes(at, out);
                if self.paste.is_some() {
                    break;
                }
                continue;
            }
            if self.skipping {
                // Parameter and intermediate bytes, then the final byte;
                // anything else ends it where it stands.
                let rest = &self.buf[at..];
                match rest.iter().position(|b| !(0x20..=0x3f).contains(b)) {
                    Some(n) => {
                        at += n + usize::from((0x40..=0x7e).contains(&rest[n]));
                        self.skipping = false;
                    }
                    None => {
                        at = self.buf.len();
                        break;
                    }
                }
                continue;
            }
            if self.discarding {
                match find_string_end(&self.buf[at..]) {
                    Some(n) => {
                        at += n;
                        self.discarding = false;
                    }
                    None => {
                        // Keep a final ESC: it may be the start of ST.
                        at = if self.buf.last() == Some(&0x1b) { self.buf.len() - 1 } else { self.buf.len() };
                        break;
                    }
                }
                continue;
            }
            if at >= self.buf.len() {
                break;
            }
            match self.step(at, out) {
                Step::Used(n) => at += n,
                Step::More => break,
            }
        }
        self.buf.drain(..at);
    }

    /// Decides what is pending (after a short wait with no more bytes): a
    /// lone ESC is the Escape key, ESC and one character is Alt and that
    /// key. Nothing else is decided here: a sequence or a character that a
    /// read cut in two is completed by the next read. (Dropping the first
    /// part made the rest typed text: `;5A` for Ctrl+Up, the terminal's
    /// name from its answer to XTVERSION, two U+FFFD for an `é`.)
    pub fn flush(&mut self, out: &mut Vec<Input>) {
        if !self.pending() {
            return;
        }
        let b = core::mem::take(&mut self.buf);
        self.scanned = 0;
        match b.as_slice() {
            [0x1b] => out.push(Input::Key(KeyInput::new(Key::Escape, Mods::NONE))),
            [0x1b, c] => {
                let mut k = control_or_char(*c).unwrap_or_else(|| KeyInput::new(Key::Char(*c as char), Mods::NONE));
                k.mods = k.mods | Mods::ALT;
                k.text.clear();
                out.push(Input::Key(k));
            }
            _ => {}
        }
    }

    /// Inside a paste: moves bytes up to the end marker into the paste,
    /// emitting full pieces; returns where it stopped.
    fn paste_bytes(&mut self, at: usize, out: &mut Vec<Input>) -> usize {
        let rest = &self.buf[at..];
        let paste = self.paste.as_mut().expect("in a paste");
        let (take, end) = match find(rest, PASTE_END) {
            Some(i) => (i, Some(i + PASTE_END.len())),
            // Hold back what may be the start of the end marker.
            None => (rest.len() - partial_suffix(rest, PASTE_END), None),
        };
        paste.extend_from_slice(&rest[..take]);
        while paste.len() > PASTE_PIECE {
            let cut = piece_end(paste, PASTE_PIECE);
            let tail = paste.split_off(cut);
            out.push(Input::Paste(core::mem::replace(paste, tail)));
        }
        match end {
            Some(n) => {
                let p = self.paste.take().unwrap_or_default();
                if !p.is_empty() {
                    out.push(Input::Paste(p));
                }
                at + n
            }
            None => at + take,
        }
    }

    /// Decodes one thing at `self.buf[at..]` (not empty).
    fn step(&mut self, at: usize, out: &mut Vec<Input>) -> Step {
        let b = &self.buf[at..];
        match b[0] {
            0x1b => self.escape(at, out),
            c if c < 0x20 || c == 0x7f => {
                out.push(Input::Key(control_or_char(c).expect("a control byte")));
                Step::Used(1)
            }
            _ => match utf8_char(b) {
                Some((c, n)) => {
                    out.push(Input::Key(KeyInput::new(Key::Char(c), Mods::NONE)));
                    Step::Used(n)
                }
                None => Step::More,
            },
        }
    }

    /// Something starting with ESC.
    fn escape(&mut self, at: usize, out: &mut Vec<Input>) -> Step {
        let b = &self.buf[at..];
        let Some(&second) = b.get(1) else { return Step::More };
        match second {
            b'[' => self.csi(at, out),
            b'O' => match b.get(2) {
                None => Step::More,
                Some(&f) => match ss3_key(f) {
                    Some(key) => {
                        out.push(Input::Key(KeyInput::new(key, Mods::NONE)));
                        Step::Used(3)
                    }
                    // Not SS3: Alt+O, then whatever follows.
                    None => {
                        out.push(Input::Key(alt(KeyInput::new(Key::Char('O'), Mods::NONE))));
                        Step::Used(2)
                    }
                },
            },
            // A string only if it starts as the replies a terminal sends do
            // (`OSC 11;rgb:…`, `DCS >|name`, `DCS 1+r…`, `APC G…`): else
            // Alt and that key, at once (Alt+] then a letter was held as a
            // string until BEL or ST, swallowing what was typed).
            b']' | b'P' | b'_' | b'^' | b'X' if b.len() > 2 && !starts_reply(second, b[2]) => {
                out.push(Input::Key(alt(KeyInput::new(Key::Char(second as char), Mods::NONE))));
                Step::Used(2)
            }
            b']' | b'P' | b'_' | b'^' | b'X' => {
                // Held from an earlier read only at the start of `buf`.
                let from = if at == 0 { self.scanned.min(b.len() - 2) } else { 0 };
                match find_string_end(&b[2 + from..]).map(|n| from + n) {
                    Some(n) => {
                        self.scanned = 0;
                        out.push(Input::Reply(b[..2 + n].to_vec()));
                        Step::Used(2 + n)
                    }
                    None if b.len() > STRING_LIMIT => {
                        self.scanned = 0;
                        self.discarding = true;
                        Step::Used(b.len() - usize::from(b.last() == Some(&0x1b)))
                    }
                    None => {
                        // A final ESC may be the start of ST: looked at again.
                        self.scanned = (b.len() - 2).saturating_sub(1);
                        Step::More
                    }
                }
            }
            0x1b => match b.get(2) {
                None => Step::More,
                // ESC before a sequence: Alt and that key (some terminals
                // send Alt+Up so).
                Some(b'[' | b'O') => {
                    let mut inner = Vec::new();
                    // Decode the sequence alone, then add Alt to its key.
                    let mut d = Decoder { pixels: self.pixels, ..Decoder::default() };
                    let step = {
                        d.buf.extend_from_slice(&b[1..]);
                        d.step(0, &mut inner)
                    };
                    match step {
                        Step::More => Step::More,
                        Step::Used(n) => {
                            for ev in inner {
                                out.push(match ev {
                                    Input::Key(k) => Input::Key(alt(k)),
                                    other => other,
                                });
                            }
                            if d.paste.is_some() {
                                self.paste = d.paste;
                            }
                            // And a sequence too long, dropped whole: its
                            // tail, in the next read, is not typing (it was
                            // typed into the pane, the review of 2026-12-04).
                            self.skipping |= d.skipping;
                            self.discarding |= d.discarding;
                            Step::Used(1 + n)
                        }
                    }
                }
                Some(_) => {
                    out.push(Input::Key(alt(KeyInput::new(Key::Escape, Mods::NONE))));
                    Step::Used(2)
                }
            },
            c if c < 0x20 || c == 0x7f => {
                out.push(Input::Key(alt(control_or_char(c).expect("a control byte"))));
                Step::Used(2)
            }
            _ => match utf8_char(&b[1..]) {
                Some((c, n)) => {
                    out.push(Input::Key(alt(KeyInput::new(Key::Char(c), Mods::NONE))));
                    Step::Used(1 + n)
                }
                None => Step::More,
            },
        }
    }

    /// `ESC [` ...: keys, mouse, focus, paste start, or a reply.
    fn csi(&mut self, at: usize, out: &mut Vec<Input>) -> Step {
        let b = &self.buf[at..];
        // X10 mouse: `CSI M` and three bytes.
        if b.get(2) == Some(&b'M') {
            if b.len() < 6 {
                return Step::More;
            }
            if let Some(ev) = x10_mouse(b[3], b[4], b[5]) {
                out.push(Input::Mouse(ev));
            }
            return Step::Used(6);
        }
        let mut i = 2;
        let params_start = i;
        while i < b.len() && (0x30..=0x3f).contains(&b[i]) {
            i += 1;
        }
        let params_end = i;
        while i < b.len() && (0x20..=0x2f).contains(&b[i]) {
            i += 1;
        }
        let Some(&fin) = b.get(i) else {
            if b.len() > CSI_LIMIT {
                // Dropped whole: what follows up to its final byte is not
                // typing.
                self.skipping = true;
                return Step::Used(b.len());
            }
            return Step::More;
        };
        if !(0x40..=0x7e).contains(&fin) {
            // Not a sequence: drop what was read and go on from here.
            return Step::Used(i);
        }
        let len = i + 1;
        let whole = &b[..len];
        let params = &b[params_start..params_end];
        let inter = &b[params_end..i];
        let ev = if inter.is_empty() { csi_event(params, fin, self.pixels) } else { None };
        match ev {
            Some(CsiEvent::Input(ev)) => out.push(ev),
            Some(CsiEvent::PasteStart) => self.paste = Some(Vec::new()),
            Some(CsiEvent::Nothing) => {}
            None => out.push(Input::Reply(whole.to_vec())),
        }
        Step::Used(len)
    }
}

/// What a CSI sequence without intermediates is.
enum CsiEvent {
    Input(Input),
    PasteStart,
    /// Input that is not reported (a modifier key alone, a stray paste end).
    Nothing,
}

/// Fields of a CSI's parameters: `;` separates fields, `:` values in a field;
/// an empty value is `None`.
fn fields(params: &[u8]) -> Vec<Vec<Option<u32>>> {
    params
        .split(|&c| c == b';')
        .map(|f| {
            f.split(|&c| c == b':')
                .map(|v| {
                    if v.is_empty() || !v.iter().all(u8::is_ascii_digit) {
                        return None;
                    }
                    v.iter().try_fold(0u32, |n, d| n.checked_mul(10)?.checked_add((d - b'0') as u32))
                })
                .collect()
        })
        .collect()
}

fn csi_event(params: &[u8], fin: u8, pixels: bool) -> Option<CsiEvent> {
    let key = |k: Key, f: &[Vec<Option<u32>>]| -> Option<CsiEvent> {
        let (mods, action) = mods_field(f.get(1));
        Some(CsiEvent::Input(Input::Key(KeyInput { action, ..KeyInput::new(k, mods) })))
    };
    // SGR mouse: `CSI < b ; x ; y M/m`.
    if let Some(rest) = params.strip_prefix(b"<") {
        if fin != b'M' && fin != b'm' {
            return None;
        }
        let f = fields(rest);
        let get = |i: usize| f.get(i).and_then(|v| v.first().copied().flatten());
        let (code, x, y) = (get(0)?, get(1)?, get(2)?);
        return Some(CsiEvent::Input(Input::Mouse(mouse_event(code, x, y, fin == b'm', pixels)?)));
    }
    // Private parameters (`?`, `>`, `=`) are replies.
    if params.first().is_some_and(|c| (0x3c..=0x3f).contains(c)) {
        return None;
    }
    let f = fields(params);
    let first = f.first().and_then(|v| v.first().copied().flatten());
    match fin {
        b'A' => key(Key::Up, &f),
        b'B' => key(Key::Down, &f),
        b'C' => key(Key::Right, &f),
        b'D' => key(Key::Left, &f),
        b'H' => key(Key::Home, &f),
        b'F' => key(Key::End, &f),
        b'E' => key(Key::Begin, &f),
        b'P' => key(Key::F(1), &f),
        b'Q' => key(Key::F(2), &f),
        b'S' => key(Key::F(4), &f),
        b'Z' if params.is_empty() => Some(CsiEvent::Input(Input::Key(KeyInput::new(Key::Tab, Mods::SHIFT)))),
        b'I' if params.is_empty() => Some(CsiEvent::Input(Input::Focus(true))),
        b'O' if params.is_empty() => Some(CsiEvent::Input(Input::Focus(false))),
        b'~' => {
            let k = match first? {
                200 => return Some(CsiEvent::PasteStart),
                201 => return Some(CsiEvent::Nothing),
                1 | 7 => Key::Home,
                2 => Key::Insert,
                3 => Key::Delete,
                4 | 8 => Key::End,
                5 => Key::PageUp,
                6 => Key::PageDown,
                11 => Key::F(1),
                12 => Key::F(2),
                13 => Key::F(3),
                14 => Key::F(4),
                15 => Key::F(5),
                17..=21 => Key::F(first? as u8 - 11),
                23 => Key::F(11),
                24 => Key::F(12),
                _ => return None,
            };
            key(k, &f)
        }
        // The keypad in application mode with modifiers: `CSI 1 ; m p`
        // (exactly so: `CSI 1;3u` is Alt and keypad 5, not the kitty key
        // number 1, and `CSI 4;h;w t` is a window size).
        b'j' | b'k' | b'm' | b'n' | b'o' | b'p'..=b'y' | b'M' | b'X' if first == Some(1) && f.len() == 2 => {
            key(ss3_key(fin)?, &f)
        }
        b'u' => {
            let code_field = f.first()?;
            let code = code_field.first().copied().flatten()?;
            let k = match kitty_key(code) {
                Some(k) => k,
                None if (57344..=63743).contains(&code) => return Some(CsiEvent::Nothing),
                None => return None,
            };
            let shifted = code_field.get(1).copied().flatten().and_then(char::from_u32);
            let (mods, action) = mods_field(f.get(1));
            let text: String =
                f.get(2).map_or_else(String::new, |t| t.iter().flatten().filter_map(|&c| char::from_u32(c)).collect());
            Some(CsiEvent::Input(Input::Key(KeyInput { key: k, mods, action, shifted, text })))
        }
        _ => None,
    }
}

/// Modifiers and the event type from a `mods[:event]` field.
fn mods_field(f: Option<&Vec<Option<u32>>>) -> (Mods, KeyAction) {
    let Some(f) = f else { return (Mods::NONE, KeyAction::Press) };
    let m = f.first().copied().flatten().unwrap_or(1).saturating_sub(1);
    let action = match f.get(1).copied().flatten() {
        Some(2) => KeyAction::Repeat,
        Some(3) => KeyAction::Release,
        _ => KeyAction::Press,
    };
    // Shift, Alt, Ctrl, Super; Hyper, Meta and the locks are not kept.
    (Mods((m & 15) as u8), action)
}

/// The key of a kitty key number.
fn kitty_key(code: u32) -> Option<Key> {
    Some(match code {
        9 => Key::Tab,
        13 => Key::Enter,
        27 => Key::Escape,
        127 => Key::Backspace,
        57376..=57398 => Key::F((code - 57376 + 13) as u8),
        57399..=57408 => Key::KpDigit((code - 57399) as u8),
        57409 => Key::KpDecimal,
        57410 => Key::KpDivide,
        57411 => Key::KpMultiply,
        57412 => Key::KpSubtract,
        57413 => Key::KpAdd,
        57414 => Key::KpEnter,
        57415 => Key::KpEqual,
        57417 => Key::Left,
        57418 => Key::Right,
        57419 => Key::Up,
        57420 => Key::Down,
        57421 => Key::PageUp,
        57422 => Key::PageDown,
        57423 => Key::Home,
        57424 => Key::End,
        57425 => Key::Insert,
        57426 => Key::Delete,
        57427 => Key::Begin,
        57344..=63743 => return None,
        c => Key::Char(char::from_u32(c)?),
    })
}

/// The key of `SS3 f` (application cursor keys, F1 to F4, the keypad).
fn ss3_key(f: u8) -> Option<Key> {
    Some(match f {
        b'A' => Key::Up,
        b'B' => Key::Down,
        b'C' => Key::Right,
        b'D' => Key::Left,
        b'H' => Key::Home,
        b'F' => Key::End,
        b'E' => Key::Begin,
        b'P' => Key::F(1),
        b'Q' => Key::F(2),
        b'R' => Key::F(3),
        b'S' => Key::F(4),
        b'p'..=b'y' => Key::KpDigit(f - b'p'),
        b'n' => Key::KpDecimal,
        b'o' => Key::KpDivide,
        b'j' => Key::KpMultiply,
        b'm' => Key::KpSubtract,
        b'k' => Key::KpAdd,
        b'M' => Key::KpEnter,
        b'X' => Key::KpEqual,
        _ => return None,
    })
}

/// A C0 byte or DEL as a key (a byte that is neither: `None`).
fn control_or_char(c: u8) -> Option<KeyInput> {
    let ctrl = |ch: char| KeyInput::new(Key::Char(ch), Mods::CTRL);
    Some(match c {
        0x00 => ctrl(' '),
        0x09 => KeyInput::new(Key::Tab, Mods::NONE),
        0x0d => KeyInput::new(Key::Enter, Mods::NONE),
        0x1b => KeyInput::new(Key::Escape, Mods::NONE),
        0x7f => KeyInput::new(Key::Backspace, Mods::NONE),
        0x01..=0x1a => ctrl((b'a' + c - 1) as char),
        0x1c => ctrl('\\'),
        0x1d => ctrl(']'),
        0x1e => ctrl('^'),
        0x1f => ctrl('_'),
        _ => return None,
    })
}

fn alt(mut k: KeyInput) -> KeyInput {
    k.mods = k.mods | Mods::ALT;
    k.text.clear();
    k
}

/// A mouse report's button code and coordinates (1-based) as an event.
fn mouse_event(code: u32, x: u32, y: u32, release: bool, pixels: bool) -> Option<MouseEvent> {
    let motion = code & 32 != 0;
    let button = match code & !(4 | 8 | 16 | 32) {
        0 => MouseButton::Left,
        1 => MouseButton::Middle,
        2 => MouseButton::Right,
        3 => MouseButton::None,
        64 => MouseButton::WheelUp,
        65 => MouseButton::WheelDown,
        66 => MouseButton::WheelLeft,
        67 => MouseButton::WheelRight,
        _ => return None,
    };
    let mut mods = Mods::NONE;
    if code & 4 != 0 {
        mods = mods | Mods::SHIFT;
    }
    if code & 8 != 0 {
        mods = mods | Mods::ALT;
    }
    if code & 16 != 0 {
        mods = mods | Mods::CTRL;
    }
    let kind = if release {
        MouseEventKind::Release
    } else if motion {
        MouseEventKind::Motion
    } else {
        MouseEventKind::Press
    };
    let (x, y) = (x.saturating_sub(1), y.saturating_sub(1));
    let (col, row, px, py) =
        if pixels { (0, 0, x, y) } else { (x.min(u16::MAX as u32) as u16, y.min(u16::MAX as u32) as u16, 0, 0) };
    Some(MouseEvent { kind, button, col, row, px, py, mods })
}

/// `CSI M Cb Cx Cy`: a release does not say which button (`3`).
fn x10_mouse(cb: u8, cx: u8, cy: u8) -> Option<MouseEvent> {
    let code = cb.checked_sub(32)? as u32;
    let (x, y) = (cx.checked_sub(32)? as u32, cy.checked_sub(32)? as u32);
    let release = code & !(4 | 8 | 16) == 3;
    let mut ev = mouse_event(code, x, y, false, false)?;
    if release {
        ev.kind = MouseEventKind::Release;
    }
    Some(ev)
}

/// One UTF-8 character at the start of `b`: the character and its length;
/// `None` if `b` may be the start of one that is not complete; U+FFFD for
/// a byte that starts none.
fn utf8_char(b: &[u8]) -> Option<(char, usize)> {
    let n = match b[0] {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return Some(('\u{fffd}', 1)),
    };
    if b.len() < n {
        // Wait only while what came so far is a valid start.
        return if b[1..].iter().all(|c| (0x80..=0xbf).contains(c)) { None } else { Some(('\u{fffd}', 1)) };
    }
    match core::str::from_utf8(&b[..n]) {
        Ok(s) => s.chars().next().map(|c| (c, n)),
        Err(_) => Some(('\u{fffd}', 1)),
    }
}

/// Whether a string introduced by `ESC intro` and starting with `first`
/// can be a terminal's reply: OSC replies start with their number, DCS
/// replies with a digit (`1+r`, `0$r`), `>` (XTVERSION) or `!` (DECRPTUI),
/// APC replies with `G` (kitty graphics). PM and SOS are never replies.
fn starts_reply(intro: u8, first: u8) -> bool {
    match intro {
        b']' => first.is_ascii_digit(),
        b'P' => first.is_ascii_digit() || first == b'>' || first == b'!',
        b'_' => first == b'G',
        _ => false,
    }
}

/// Where a string (OSC, DCS, APC, PM, SOS: after its introducer) ends:
/// the length up to and including BEL or ST.
fn find_string_end(b: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            0x07 => return Some(i + 1),
            0x1b if b.get(i + 1) == Some(&b'\\') => return Some(i + 2),
            _ => {}
        }
        i += 1;
    }
    None
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// How many bytes at the end of `b` are a start of `marker`.
fn partial_suffix(b: &[u8], marker: &[u8]) -> usize {
    (1..marker.len()).rev().find(|&n| b.len() >= n && b[b.len() - n..] == marker[..n]).unwrap_or(0)
}

/// Where to cut a paste at about `max` bytes: not inside a UTF-8 character
/// and not between CR and LF.
fn piece_end(p: &[u8], max: usize) -> usize {
    let mut cut = max.min(p.len());
    while cut > 0 && cut < p.len() && ((0x80..=0xbf).contains(&p[cut]) || (p[cut - 1] == b'\r' && p[cut] == b'\n')) {
        cut -= 1;
    }
    if cut == 0 { max.min(p.len()) } else { cut }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(b: &[u8]) -> Vec<Input> {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(b, &mut out);
        d.flush(&mut out);
        out
    }

    fn k(key: Key, mods: Mods) -> Input {
        Input::Key(KeyInput::new(key, mods))
    }

    #[test]
    fn text_and_control_keys() {
        assert_eq!(decode(b"aZ"), [k(Key::Char('a'), Mods::NONE), k(Key::Char('Z'), Mods::NONE)]);
        assert_eq!(decode("é中".as_bytes()), [k(Key::Char('é'), Mods::NONE), k(Key::Char('中'), Mods::NONE)]);
        assert_eq!(
            decode(b"\x03\r\t\x7f\x00"),
            [
                k(Key::Char('c'), Mods::CTRL),
                k(Key::Enter, Mods::NONE),
                k(Key::Tab, Mods::NONE),
                k(Key::Backspace, Mods::NONE),
                k(Key::Char(' '), Mods::CTRL),
            ]
        );
        assert_eq!(decode(b"\xff"), [k(Key::Char('\u{fffd}'), Mods::NONE)]);
    }

    /// Only an ESC waits to be decided: alone, or with one character.
    /// A sequence or a character under way waits for its end.
    #[test]
    fn only_an_escape_is_decided_by_waiting() {
        for (bytes, pending) in [
            (&b"\x1b"[..], true),
            (b"\x1b[", true),
            (b"\x1b\xc3", false),
            (b"\x1b[<35;10;", false),
            (b"\x1bP>|pat", false),
            (b"\x1b]11;rgb:", false),
            (b"\xe4\xb8", false),
            (b"a", false),
        ] {
            let mut d = Decoder::new();
            let mut out = Vec::new();
            d.feed(bytes, &mut out);
            assert_eq!(d.pending(), pending, "{bytes:?}");
            let before = out.len();
            d.flush(&mut out);
            assert_eq!(out.len() > before, pending, "{bytes:?}: a flush decides only what is pending");
        }
        // The rest, when it comes, completes it: nothing is typed.
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(b"\x1bP>|pat", &mut out);
        d.flush(&mut out);
        d.feed(b"ter 0.3.1\x1b\\", &mut out);
        assert_eq!(out, [Input::Reply(b"\x1bP>|patter 0.3.1\x1b\\".to_vec())]);
    }

    #[test]
    fn escape_alone_waits_for_flush() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(b"\x1b", &mut out);
        assert!(out.is_empty() && d.pending());
        d.flush(&mut out);
        assert_eq!(out, [k(Key::Escape, Mods::NONE)]);
        assert!(!d.pending());
        // ESC [ alone: Alt+[ after the wait.
        out.clear();
        d.feed(b"\x1b[", &mut out);
        d.flush(&mut out);
        assert_eq!(out, [k(Key::Char('['), Mods::ALT)]);
    }

    #[test]
    fn split_sequences_join() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        for b in b"\x1b[1;5A\xe4\xb8\xad" {
            d.feed(&[*b], &mut out);
        }
        assert_eq!(out, [k(Key::Up, Mods::CTRL), k(Key::Char('中'), Mods::NONE)]);
    }

    #[test]
    fn pastes_end_at_the_marker_even_split() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(b"\x1b[200~ls\x1b[A\r\x1b[20", &mut out);
        assert!(out.is_empty() && d.in_paste() && !d.pending());
        d.feed(b"1~x", &mut out);
        assert_eq!(out, [Input::Paste(b"ls\x1b[A\r".to_vec()), k(Key::Char('x'), Mods::NONE)]);
    }

    #[test]
    fn long_pastes_come_in_pieces() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(b"\x1b[200~", &mut out);
        let text = "é".repeat(PASTE_PIECE);
        d.feed(text.as_bytes(), &mut out);
        d.feed(b"\x1b[201~", &mut out);
        let mut all = Vec::new();
        for ev in &out {
            let Input::Paste(p) = ev else { panic!("{ev:?}") };
            assert!(p.len() <= PASTE_PIECE);
            assert!(core::str::from_utf8(p).is_ok(), "cut inside a character");
            all.extend_from_slice(p);
        }
        assert!(out.len() >= 2);
        assert_eq!(all, text.as_bytes());
    }

    #[test]
    fn replies_come_out_whole() {
        let got =
            decode(b"\x1b[?62;22c\x1b[5;10R\x1b]11;rgb:0000/0000/0000\x1b\\\x1bP>|kitty(0.40)\x1b\\\x1b[?2026;2$y");
        let want: [&[u8]; 5] = [
            b"\x1b[?62;22c",
            b"\x1b[5;10R",
            b"\x1b]11;rgb:0000/0000/0000\x1b\\",
            b"\x1bP>|kitty(0.40)\x1b\\",
            b"\x1b[?2026;2$y",
        ];
        assert_eq!(got, want.map(|w| Input::Reply(w.to_vec())));
    }

    #[test]
    fn over_long_strings_are_dropped() {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(b"\x1b]52;c;", &mut out);
        d.feed(&alloc::vec![b'A'; STRING_LIMIT + 10], &mut out);
        assert!(!d.pending());
        d.feed(b"AAA\x07x", &mut out);
        assert_eq!(out, [k(Key::Char('x'), Mods::NONE)]);
    }

    #[test]
    fn focus_and_alt() {
        assert_eq!(decode(b"\x1b[I\x1b[O"), [Input::Focus(true), Input::Focus(false)]);
        assert_eq!(
            decode(b"\x1bx\x1b\x03\x1b\x1b[A"),
            [k(Key::Char('x'), Mods::ALT), k(Key::Char('c'), Mods::ALT | Mods::CTRL), k(Key::Up, Mods::ALT),]
        );
    }

    /// Alt+] (`ESC ]`), Alt+P, Alt+_ and Alt+^ followed at once by more
    /// typing are keys: no reply starts so. (They were taken for the start
    /// of a string and held, with what followed, until BEL or ST.)
    #[test]
    fn alt_and_a_string_introducer_then_typing() {
        let a = |c| k(Key::Char(c), Mods::ALT);
        let c = |c| k(Key::Char(c), Mods::NONE);
        assert_eq!(decode(b"\x1b]ab"), [a(']'), c('a'), c('b')]);
        assert_eq!(
            decode(b"\x1bPx\x1b_y\x1b^z\x1bXw"),
            [a('P'), c('x'), a('_'), c('y'), a('^'), c('z'), a('X'), c('w')]
        );
        // A reply is still a reply.
        assert_eq!(decode(b"\x1bP1+r544e\x1b\\"), [Input::Reply(b"\x1bP1+r544e\x1b\\".to_vec())]);
    }

    /// What waits for an end that never comes is given up: the caller's
    /// timer calls `give_up` and typing goes on.
    #[test]
    fn held_input_is_given_up() {
        let a = |c| k(Key::Char(c), Mods::ALT);
        let c = |c| k(Key::Char(c), Mods::NONE);
        let mut d = Decoder::new();
        let mut out = Vec::new();
        // Alt+] then 1: could be an OSC reply.
        d.feed(b"\x1b]1", &mut out);
        assert!(out.is_empty() && d.held() && !d.pending());
        d.give_up(&mut out);
        assert_eq!(out, [a(']'), c('1')]);
        assert!(!d.held());
        // A paste whose end does not come: what came is the paste; a late
        // end marker is nothing.
        out.clear();
        d.feed(b"\x1b[200~hello", &mut out);
        assert!(out.is_empty() && d.held());
        d.give_up(&mut out);
        d.feed(b"x\x1b[201~y", &mut out);
        assert_eq!(out, [Input::Paste(b"hello".to_vec()), c('x'), c('y')]);
        // A control sequence cut short, and a character's head.
        out.clear();
        d.feed(b"\x1b[1;5", &mut out);
        d.give_up(&mut out);
        d.feed(&[0xc3], &mut out);
        assert!(d.held());
        d.give_up(&mut out);
        d.feed(b"z", &mut out);
        assert_eq!(out, [a('['), c('1'), c(';'), c('5'), c('z')]);
        // A string over the limit being dropped ends too.
        out.clear();
        d.feed(b"\x1b]52;c;", &mut out);
        d.feed(&alloc::vec![b'A'; STRING_LIMIT + 10], &mut out);
        assert!(d.held());
        d.give_up(&mut out);
        d.feed(b"q", &mut out);
        assert_eq!(out, [c('q')]);
    }
}
