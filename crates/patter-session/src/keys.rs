//! Keyboard routing (`PLAN.md` 6.4, 9.1): platform key and text events to
//! the program's own actions or bytes for the child. The caller looks the
//! key up in its bindings (each program has its own actions) and passes
//! what it found.
//!
//! A key press arrives as a key event and, for keys that type something, a
//! text event right after it (`patter-platform` holds X11's text back so the
//! key always comes first). Typed text comes from text events (they know the
//! layout and Shift); Ctrl chords, special keys and the keypad come from key
//! events. A key event that did something is reported as used
//! ([`Outcome::used`]), and the platform then drops its text (and keeps it
//! from input methods). Text can also come with no key at all (an input
//! method, the character viewer), so text is never dropped here.

use patter_keys::{KeyCode, Mods, shifted};
use patter_vt::Modes;
use patter_vt::input::{Key, KeyAction, KeyEvent, Mods as VtMods, encode_key, encode_kitty_key};

/// Option as Alt on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionAsAlt {
    /// Option composes characters (é, å): what Mac users expect.
    None,
    /// Left Option is Alt; right Option composes. Where the event does not
    /// say which side was pressed (a synthesized one), both are Alt.
    Left,
    /// Right Option is Alt; left Option composes (as `Left`).
    Right,
    /// Both are Alt.
    Both,
}

/// What a key press does; `A` is the program's action type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome<A> {
    /// An application action.
    Action(A),
    /// Bytes for the child.
    Send(Vec<u8>),
    /// Nothing (the text event will carry it, or the key does nothing).
    Nothing,
}

impl<A> Outcome<A> {
    /// The key did something: its text must not be typed.
    pub fn used(&self) -> bool {
        !matches!(self, Outcome::Nothing)
    }
}

/// The keyboard state between events.
#[derive(Debug)]
pub struct Keyboard {
    /// macOS: which Option keys send ESC prefixes (patter's
    /// `macos_option_as_alt`); the others type characters. `None` elsewhere,
    /// where Alt is always Alt (its ESC prefix comes with the text event).
    option_as_alt: Option<OptionAsAlt>,
    /// Keys whose press the program got (kitty protocol): only those get a
    /// release. A key taken by a binding or a popup, or pressed before the
    /// program asked, is never seen going down, so must not be seen going up.
    down: Vec<KeyCode>,
}

/// Keys remembered as down, at most (a missed release must not grow it).
const DOWN_MAX: usize = 16;

impl Keyboard {
    /// A keyboard whose Option keys act as `option_as_alt` says (macOS);
    /// `None` where Alt is always Alt (elsewhere).
    pub fn new(option_as_alt: Option<OptionAsAlt>) -> Keyboard {
        Keyboard { option_as_alt, down: Vec::new() }
    }

    /// A new setting (a configuration reload): keys held down stay known.
    pub fn set_option_as_alt(&mut self, option_as_alt: Option<OptionAsAlt>) {
        self.option_as_alt = option_as_alt;
    }

    /// macOS: the Option key held in `mods` acts as Alt. When the platform
    /// does not say which one (`left_alt` and `right_alt` both false), any
    /// setting but `None` means both, as before sides were known.
    fn mac_option_is_alt(&self, mods: Mods) -> bool {
        let unknown = !mods.left_alt && !mods.right_alt;
        match self.option_as_alt {
            None | Some(OptionAsAlt::None) => false,
            Some(OptionAsAlt::Both) => true,
            Some(OptionAsAlt::Left) => mods.left_alt || unknown,
            Some(OptionAsAlt::Right) => mods.right_alt || unknown,
        }
    }

    /// A key went down (`repeat`: held, an auto-repeat). `bound` is what
    /// the program's bindings give the key, if anything: that wins.
    pub fn key<A>(&mut self, key: KeyCode, mods: Mods, repeat: bool, bound: Option<A>, modes: &Modes) -> Outcome<A> {
        if let Some(a) = bound {
            return Outcome::Action(a);
        }
        if kitty_on(modes) {
            let action = if repeat { KeyAction::Repeat } else { KeyAction::Press };
            return self.kitty(key, mods, action, modes).map_or(Outcome::Nothing, Outcome::Send);
        }
        let vt_mods = vt_mods(mods);
        let mut out = Vec::new();
        match key {
            KeyCode::Char(c) => {
                if mods.logo {
                    return Outcome::Nothing;
                }
                if mods.ctrl {
                    encode_key(Key::Char(c), vt_mods, modes, &mut out);
                } else if mods.alt && self.mac_option_is_alt(mods) {
                    // macOS Option as Alt: the text event would be the composed
                    // character (å), so the key event sends ESC + the character.
                    let ch = if mods.shift { shifted(c) } else { c };
                    encode_key(Key::Char(ch), VtMods::ALT, modes, &mut out);
                } else {
                    return Outcome::Nothing;
                }
            }
            KeyCode::Modifier | KeyCode::Other => return Outcome::Nothing,
            k => {
                let Some(vk) = vt_key(k) else { return Outcome::Nothing };
                encode_key(vk, vt_mods, modes, &mut out);
            }
        }
        if out.is_empty() { Outcome::Nothing } else { Outcome::Send(out) }
    }

    /// A key went up: bytes for the child only when a program asked for
    /// release events (kitty flag 2).
    pub fn key_up(&mut self, key: KeyCode, mods: Mods, modes: &Modes) -> Vec<u8> {
        let Some(i) = self.down.iter().position(|&k| k == key) else { return Vec::new() };
        self.down.remove(i);
        if !kitty_on(modes) || modes.kitty_keyboard & 2 == 0 {
            return Vec::new();
        }
        self.kitty(key, mods, KeyAction::Release, modes).unwrap_or_default()
    }

    /// A key with the kitty keyboard protocol on (D-71). Text keys alone or
    /// with Shift (the keypad's too) type through their text
    /// event (so input methods keep working), unless all keys are to be
    /// escape codes (flag 8); anything else is encoded here.
    fn kitty(&mut self, key: KeyCode, mods: Mods, action: KeyAction, modes: &Modes) -> Option<Vec<u8>> {
        let flags = modes.kitty_keyboard;
        // macOS: an Option key that composes characters (on a character key,
        // without Ctrl) is not Alt; on other keys it is, as without the
        // protocol (Option+Backspace deletes a word).
        let composes = self.option_as_alt.is_some()
            && !self.mac_option_is_alt(mods)
            && matches!(key, KeyCode::Char(_))
            && !mods.ctrl;
        let alt = mods.alt && !composes;
        let effective = Mods { alt, ..mods };
        let vk = match key {
            KeyCode::Char(c) => Key::Char(c),
            k => vt_key(k)?,
        };
        let text_key = matches!(vk, Key::Char(_)) && !effective.ctrl && !effective.alt && !effective.logo;
        if text_key && mods.alt && !alt {
            // Composed text (macOS Option, dead keys): its text event types
            // it, whatever the flags; the key itself is never reported.
            return None;
        }
        // A keypad key that is a digit or a sign types, so it is a text key
        // too (kitty sends a key's text unless flag 8 asks for every key
        // as an escape code; keypad 5 was `CSI 57404 u` to a shell that
        // pushed flag 1). macOS has no Num Lock: its keypad always types.
        // On X11 and Wayland the platform names the key by what it does
        // now (D-109): with Num Lock off it is Home or an arrow and never
        // comes here as a keypad digit.
        let keypad_types = matches!(
            key,
            KeyCode::KpDigit(_)
                | KeyCode::KpDecimal
                | KeyCode::KpDivide
                | KeyCode::KpMultiply
                | KeyCode::KpSubtract
                | KeyCode::KpAdd
                | KeyCode::KpEqual
        ) && !effective.ctrl
            && !effective.alt
            && !effective.logo;
        if (text_key || keypad_types) && flags & 8 == 0 && action != KeyAction::Release {
            self.pressed(key); // typed through its text event
            return None;
        }
        let mut buf = [0u8; 4];
        let (shifted, text) = match vk {
            Key::Char(c) => {
                let s = shifted(c);
                let typed = if mods.shift { s } else { c };
                (Some(s), text_key.then(|| &*typed.encode_utf8(&mut buf)))
            }
            _ => (None, None),
        };
        let ev = KeyEvent { key: vk, mods: vt_mods(effective), action, shifted, text };
        let mut out = Vec::new();
        encode_kitty_key(&ev, flags, modes, &mut out);
        if out.is_empty() {
            return None;
        }
        if action != KeyAction::Release {
            self.pressed(key);
        }
        Some(out)
    }

    /// The program got `key`'s press.
    fn pressed(&mut self, key: KeyCode) {
        if !self.down.contains(&key) {
            if self.down.len() == DOWN_MAX {
                self.down.remove(0);
            }
            self.down.push(key);
        }
    }

    /// A character was typed. Returns the bytes for the child.
    pub fn text(&mut self, ch: char, mods: Mods, modes: &Modes) -> Vec<u8> {
        if mods.ctrl || mods.logo {
            return Vec::new();
        }
        // Linux: Alt+x is ESC x (the text event knows Shift). macOS: text
        // typed with Option is the composed character, unless that Option is
        // Alt (then the key event already sent ESC + the key).
        let alt_prefix = match self.option_as_alt {
            None => true,
            Some(_) => self.mac_option_is_alt(mods),
        };
        let m = if mods.alt && alt_prefix { VtMods::ALT } else { VtMods::NONE };
        let mut out = Vec::new();
        encode_key(Key::Char(ch), m, modes, &mut out);
        out
    }
}

/// The kitty keyboard protocol is on (flags 2 or 4 alone change nothing:
/// see `patter_vt::input::encode_kitty_key`).
fn kitty_on(modes: &Modes) -> bool {
    modes.kitty_keyboard & 9 != 0
}

/// A chord passed to the program under key pass-through (the core's
/// `encode_passthrough`, D-91): the key without Shift, every modifier, Cmd
/// included; empty for a key with no code (a modifier alone).
pub fn passthrough(key: KeyCode, mods: Mods) -> Vec<u8> {
    let k = match key {
        KeyCode::Char(c) => Key::Char(c.to_lowercase().next().unwrap_or(c)),
        k => match vt_key(k) {
            Some(k) => k,
            None => return Vec::new(),
        },
    };
    let mut out = Vec::new();
    patter_vt::input::encode_passthrough(k, vt_mods(mods), &mut out);
    out
}

fn vt_mods(m: Mods) -> VtMods {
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
    if m.logo {
        v = v | VtMods::SUPER;
    }
    v
}

fn vt_key(k: KeyCode) -> Option<Key> {
    Some(match k {
        KeyCode::Enter => Key::Enter,
        KeyCode::Tab => Key::Tab,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Escape => Key::Escape,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Begin => Key::Begin,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Insert => Key::Insert,
        KeyCode::Delete => Key::Delete,
        KeyCode::F(n) => Key::F(n),
        KeyCode::KpDigit(d) => Key::KpDigit(d),
        KeyCode::KpDecimal => Key::KpDecimal,
        KeyCode::KpDivide => Key::KpDivide,
        KeyCode::KpMultiply => Key::KpMultiply,
        KeyCode::KpSubtract => Key::KpSubtract,
        KeyCode::KpAdd => Key::KpAdd,
        KeyCode::KpEnter => Key::KpEnter,
        KeyCode::KpEqual => Key::KpEqual,
        KeyCode::Char(_) | KeyCode::Modifier | KeyCode::Other => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Modifiers by letter: s, c, a (Alt, side unknown), l (logo), L / R
    /// (left / right Option: Alt with its side).
    fn m(s: &str) -> Mods {
        let (left, right) = (s.contains('L'), s.contains('R'));
        Mods {
            shift: s.contains('s'),
            ctrl: s.contains('c'),
            alt: s.contains('a') || left || right,
            logo: s.contains('l'),
            left_alt: left,
            right_alt: right,
        }
    }

    const LINUX: Option<OptionAsAlt> = None;
    const MAC: Option<OptionAsAlt> = Some(OptionAsAlt::None);
    const MAC_OPT_ALT: Option<OptionAsAlt> = Some(OptionAsAlt::Both);

    fn kb(p: Option<OptionAsAlt>) -> Keyboard {
        Keyboard::new(p)
    }

    fn send(b: &[u8]) -> Outcome<()> {
        Outcome::Send(b.to_vec())
    }

    /// No binding for the key.
    const NO: Option<()> = None;

    #[test]
    fn ctrl_chords_come_from_key_events() {
        let modes = Modes::default();
        for p in [LINUX, MAC] {
            let mut k = kb(p);
            assert_eq!(k.key(KeyCode::Char('c'), m("c"), false, NO, &modes), send(b"\x03"));
            // The text event for the chord (X11 sends 'c' with Ctrl) types nothing.
            assert_eq!(k.text('c', m("c"), &modes), b"");
            assert_eq!(k.key(KeyCode::Char(' '), m("c"), false, NO, &modes), send(b"\x00"));
            assert_eq!(k.key(KeyCode::Char('['), m("c"), false, NO, &modes), send(b"\x1b"));
            assert_eq!(k.key(KeyCode::Char('a'), m("ca"), false, NO, &modes), send(b"\x1b\x01"));
        }
    }

    #[test]
    fn text_and_special_keys() {
        let modes = Modes::default();
        let mut k = kb(LINUX);
        assert_eq!(k.key(KeyCode::Char('a'), m("s"), false, NO, &modes), Outcome::Nothing);
        assert_eq!(k.text('A', m("s"), &modes), b"A");
        assert_eq!(k.text('é', m(""), &modes), "é".as_bytes());
        assert_eq!(k.key(KeyCode::Up, m(""), false, NO, &modes), send(b"\x1b[A"));
        assert_eq!(k.key(KeyCode::Left, m("c"), false, NO, &modes), send(b"\x1b[1;5D"));
        assert_eq!(k.key(KeyCode::Tab, m("s"), false, NO, &modes), send(b"\x1b[Z"));
        assert_eq!(k.key(KeyCode::Backspace, m(""), false, NO, &modes), send(b"\x7f"));
        assert_eq!(k.key(KeyCode::F(5), m(""), false, NO, &modes), send(b"\x1b[15~"));
        assert_eq!(k.key(KeyCode::Modifier, m("c"), false, NO, &modes), Outcome::Nothing);
        // Linux: Alt+x is ESC x, from the text event (it knows Shift).
        assert_eq!(k.text('X', m("as"), &modes), b"\x1bX");
        let app = Modes { app_cursor: true, ..Modes::default() };
        assert_eq!(k.key(KeyCode::Up, m(""), false, NO, &app), send(b"\x1bOA"));
    }

    #[test]
    fn macos_option_and_cmd() {
        let modes = Modes::default();
        // Option composes: its text is typed as is.
        let mut k = kb(MAC);
        assert_eq!(k.key(KeyCode::Char('a'), m("a"), false, NO, &modes), Outcome::Nothing);
        assert_eq!(k.text('å', m("a"), &modes), "å".as_bytes());
        // Cmd never reaches the child.
        assert_eq!(k.key(KeyCode::Char('k'), m("l"), false, NO, &modes), Outcome::Nothing);
        assert_eq!(k.text('k', m("l"), &modes), b"");
        assert_eq!(k.key(KeyCode::Up, m("l"), false, NO, &modes), Outcome::Nothing);
        // Option as Alt: ESC + the key (used: the platform drops the
        // composed text).
        let mut k = kb(MAC_OPT_ALT);
        assert_eq!(k.key(KeyCode::Char('b'), m("a"), false, NO, &modes), send(b"\x1bb"));
        assert_eq!(k.key(KeyCode::Char('.'), m("as"), false, NO, &modes), send(b"\x1b>"));
        // The next plain key types normally.
        assert_eq!(k.key(KeyCode::Char('x'), m(""), false, NO, &modes), Outcome::Nothing);
        assert_eq!(k.text('x', m(""), &modes), b"x");
    }

    /// `left` / `right`: only that Option key is Alt; the other composes
    /// (its key is not used, so the platform gives it to the text system).
    /// Where the side is unknown (an event that does not carry it), either
    /// setting means both.
    #[test]
    fn left_and_right_option() {
        let modes = Modes::default();
        let mut k = kb(Some(OptionAsAlt::Left));
        assert_eq!(k.key(KeyCode::Char('b'), m("L"), false, NO, &modes), send(b"\x1bb"));
        assert_eq!(k.key(KeyCode::Char('e'), m("R"), false, NO, &modes), Outcome::Nothing);
        assert_eq!(k.text('´', m("R"), &modes), "´".as_bytes());
        assert_eq!(k.key(KeyCode::Char('b'), m("a"), false, NO, &modes), send(b"\x1bb"), "side unknown");
        let mut k = kb(Some(OptionAsAlt::Right));
        assert_eq!(k.key(KeyCode::Char('b'), m("R"), false, NO, &modes), send(b"\x1bb"));
        assert_eq!(k.key(KeyCode::Char('a'), m("L"), false, NO, &modes), Outcome::Nothing);
        assert_eq!(k.text('å', m("L"), &modes), "å".as_bytes());
        // Both held: the Alt one wins.
        assert_eq!(k.key(KeyCode::Char('f'), m("LR"), false, NO, &modes), send(b"\x1bf"));
    }

    /// The keypad comes from key events, in numeric and application mode,
    /// and is reported used so the platform drops its text ('5', '/'; once
    /// typed twice on Linux).
    #[test]
    fn keypad_is_sent_once() {
        for p in [LINUX, MAC] {
            let mut k = kb(p);
            let modes = Modes::default();
            let out = k.key(KeyCode::KpDigit(5), m(""), false, NO, &modes);
            assert_eq!(out, send(b"5"));
            assert!(out.used());
            let app = Modes { app_keypad: true, ..Modes::default() };
            assert_eq!(k.key(KeyCode::KpDivide, m(""), false, NO, &app), send(b"\x1bOo"));
        }
    }

    /// Kitty keyboard protocol in the app (M9, D-71): with flag 1, Ctrl+I
    /// and Tab differ, Alt+letter is an escape code (and its text dropped),
    /// plain text still types through the text event; flag 2 reports
    /// releases; flag 8 sends text keys as escape codes with their text
    /// (flag 16).
    #[test]
    fn kitty_keyboard_protocol() {
        let one = Modes { kitty_keyboard: 1, ..Modes::default() };
        let mut k = kb(LINUX);
        assert_eq!(k.key(KeyCode::Char('i'), m("c"), false, NO, &one), send(b"\x1b[105;5u"));
        assert_eq!(k.key(KeyCode::Tab, m(""), false, NO, &one), send(b"\t"));
        assert_eq!(k.key(KeyCode::Char('a'), m("a"), false, NO, &one), send(b"\x1b[97;3u"));
        assert_eq!(k.key(KeyCode::Escape, m(""), false, NO, &one), send(b"\x1b[27u"));
        assert_eq!(k.key(KeyCode::Char('a'), m(""), false, NO, &one), Outcome::Nothing);
        assert_eq!(k.key(KeyCode::Char('a'), m("s"), false, NO, &one), Outcome::Nothing);
        assert!(k.key_up(KeyCode::Char('a'), m(""), &one).is_empty(), "no releases without flag 2");
        let three = Modes { kitty_keyboard: 3, ..Modes::default() };
        assert_eq!(k.key(KeyCode::Char('a'), m(""), false, NO, &three), Outcome::Nothing);
        assert_eq!(k.key_up(KeyCode::Char('a'), m(""), &three), b"\x1b[97;1:3u");
        assert_eq!(k.key(KeyCode::Up, m(""), true, NO, &three), send(b"\x1b[1;1:2A"));
        let all = Modes { kitty_keyboard: 25, ..Modes::default() };
        assert_eq!(k.key(KeyCode::Char('a'), m("s"), false, NO, &all), send(b"\x1b[97;2;65u"));
        assert_eq!(k.key(KeyCode::Enter, m(""), false, NO, &all), send(b"\x1b[13u"));
        // macOS: an Option that composes is not Alt; one set as Alt is.
        let mut mac = kb(MAC);
        assert_eq!(mac.key(KeyCode::Char('e'), m("L"), false, NO, &one), Outcome::Nothing);
        let mut mac_alt = kb(MAC_OPT_ALT);
        assert_eq!(mac_alt.key(KeyCode::Char('e'), m("L"), false, NO, &one), send(b"\x1b[101;3u"));
        // Cmd stays the application's.
        assert_eq!(k.key(KeyCode::Char('c'), m("l"), false, NO, &one), Outcome::Nothing);
    }

    /// Kitty protocol without flag 8: a key that types sends what it types
    /// (kitty: text goes as it is unless every key is to be an escape
    /// code). A keypad digit or sign types: it is left to its text event,
    /// as letters are (the layout decides what the decimal key is), and
    /// only its release, a chord, or flag 8 makes an escape code. That is
    /// so on macOS (no Num Lock) and on Linux, where the key arrives as a
    /// keypad digit only while it types (D-109; it once could not be told
    /// from Home, and the escape code was sent, Num Lock on or off).
    #[test]
    fn kitty_keypad_types() {
        let one = Modes { kitty_keyboard: 1, ..Modes::default() };
        let mut mac = kb(MAC);
        let out = mac.key(KeyCode::KpDigit(5), m(""), false, NO, &one);
        assert_eq!(out, Outcome::Nothing);
        assert!(!out.used(), "the platform must not drop its text");
        assert_eq!(mac.text('5', m(""), &one), b"5");
        assert_eq!(mac.key(KeyCode::KpDecimal, m(""), false, NO, &one), Outcome::Nothing);
        assert_eq!(mac.text(',', m(""), &one), b",");
        assert_eq!(mac.key(KeyCode::KpAdd, m("s"), false, NO, &one), Outcome::Nothing);
        // Keypad Enter types nothing, and a chord is not text.
        assert_eq!(mac.key(KeyCode::KpEnter, m(""), false, NO, &one), send(b"\x1b[57414u"));
        assert_eq!(mac.key(KeyCode::KpDigit(5), m("c"), false, NO, &one), send(b"\x1b[57404;5u"));
        assert_eq!(mac.key(KeyCode::KpDigit(5), m("L"), false, NO, &one), send(b"\x1b[57404;3u"));
        // Its release is reported when releases are (flag 2), once.
        let three = Modes { kitty_keyboard: 3, ..Modes::default() };
        assert_eq!(mac.key(KeyCode::KpDigit(7), m(""), false, NO, &three), Outcome::Nothing);
        assert_eq!(mac.key_up(KeyCode::KpDigit(7), m(""), &three), b"\x1b[57406;1:3u");
        assert_eq!(mac.key_up(KeyCode::KpDigit(7), m(""), &three), b"");
        // Every key as an escape code (flag 8): the keypad's own number.
        let eight = Modes { kitty_keyboard: 8, ..Modes::default() };
        assert_eq!(mac.key(KeyCode::KpDigit(5), m(""), false, NO, &eight), send(b"\x1b[57404u"));
        // Linux the same: the digit is typed by its text, once.
        let mut linux = kb(LINUX);
        let out = linux.key(KeyCode::KpDigit(5), m(""), false, NO, &one);
        assert_eq!(out, Outcome::Nothing);
        assert!(!out.used(), "the platform must not drop its text");
        assert_eq!(linux.text('5', m(""), &one), b"5");
        assert_eq!(linux.key(KeyCode::KpDigit(5), m("c"), false, NO, &one), send(b"\x1b[57404;5u"));
        assert_eq!(linux.key(KeyCode::KpDigit(5), m(""), false, NO, &eight), send(b"\x1b[57404u"));
        // Num Lock off, the key is Home there: its own code, as Home's.
        assert_eq!(linux.key(KeyCode::Home, m(""), false, NO, &one), send(b"\x1b[H"));
    }

    /// macOS: Option on keys that type no character stays Alt with the
    /// protocol on, as without it (review, after M9).
    #[test]
    fn kitty_mac_option_on_other_keys_is_alt() {
        let legacy = Modes::default();
        let one = Modes { kitty_keyboard: 1, ..Modes::default() };
        let mut mac = kb(MAC);
        assert_eq!(mac.key(KeyCode::Backspace, m("L"), false, NO, &legacy), send(b"\x1b\x7f"));
        assert_eq!(mac.key(KeyCode::Left, m("L"), false, NO, &legacy), send(b"\x1b[1;3D"));
        assert_eq!(mac.key(KeyCode::Left, m("L"), false, NO, &one), send(b"\x1b[1;3D"));
        assert_eq!(mac.key(KeyCode::Backspace, m("L"), false, NO, &one), send(b"\x1b[127;3u"));
        // Ctrl+Option+letter: Option composes nothing with Ctrl.
        assert_eq!(mac.key(KeyCode::Char('x'), m("cL"), false, NO, &one), send(b"\x1b[120;7u"));
    }

    /// Under flag 8 a character composed with Option still types: the key
    /// is not reported in its place (review, after M9).
    #[test]
    fn kitty_all_keys_keep_composed_text() {
        let eight = Modes { kitty_keyboard: 8, ..Modes::default() };
        let mut mac = kb(MAC);
        assert_eq!(mac.key(KeyCode::Char('a'), m("L"), false, NO, &eight), Outcome::Nothing);
        assert_eq!(mac.text('å', m("L"), &eight), "å".as_bytes());
        let ten = Modes { kitty_keyboard: 10, ..Modes::default() };
        assert!(mac.key_up(KeyCode::Char('a'), m("L"), &ten).is_empty(), "nor its release");
    }

    /// A bound key is the program's action, never the child's: no release
    /// goes to the program for it, and text right after it is typed (an
    /// input method's text comes with no key of its own).
    #[test]
    fn a_bound_key_is_the_programs_action() {
        let three = Modes { kitty_keyboard: 3, ..Modes::default() };
        let mut k = kb(MAC);
        let out = k.key(KeyCode::PageUp, m("s"), false, Some(7u8), &three);
        assert!(out.used());
        assert_eq!(out, Outcome::Action(7));
        assert_eq!(k.key_up(KeyCode::PageUp, m("s"), &three), b"");
        assert_eq!(k.text('😀', m(""), &three), "😀".as_bytes());
        assert_eq!(k.key_up(KeyCode::Up, m(""), &three), b"", "pressed before");
        assert_eq!(k.key(KeyCode::Up, m(""), false, NO, &three), send(b"\x1b[A"));
        assert_eq!(k.key_up(KeyCode::Up, m(""), &three), b"\x1b[1;1:3A");
        assert_eq!(k.key_up(KeyCode::Up, m(""), &three), b"", "once");
    }
}
