//! Keys from the outer terminal: as chords for pitter's bindings, and as
//! bytes for a pane, encoded again with the pane's own modes.
//!
//! When the outer terminal and the pane use the same encoding (the server
//! mirrors the pane's kitty flags to the outer terminal) the bytes come out
//! as they went in (`patter-vt`'s `tests/input_decode.rs` round trips).
//! When they differ (the outer terminal has no kitty protocol, or a mode
//! changed in between), the key is encoded as patter would encode it.

use patter_keys::{Chord, KeyCode, Mods};
use patter_vt::Modes;
use patter_vt::input::decode::KeyInput;
use patter_vt::input::{Key, KeyAction, KeyEvent, Mods as VtMods, encode_key, encode_kitty_key};

/// The chord a decoded key is, for the bindings. A symbol typed with Shift
/// alone is its shifted character, as without the kitty protocol (`%`, not
/// `shift+5`), so a binding written `%` matches however it was reported.
pub fn chord_of(k: &KeyInput) -> (KeyCode, Mods) {
    let code = match k.key {
        Key::Char(c) => KeyCode::Char(c),
        Key::Enter => KeyCode::Enter,
        Key::Tab => KeyCode::Tab,
        Key::Backspace => KeyCode::Backspace,
        Key::Escape => KeyCode::Escape,
        Key::Up => KeyCode::Up,
        Key::Down => KeyCode::Down,
        Key::Left => KeyCode::Left,
        Key::Right => KeyCode::Right,
        Key::Home => KeyCode::Home,
        Key::End => KeyCode::End,
        Key::Begin => KeyCode::Begin,
        Key::PageUp => KeyCode::PageUp,
        Key::PageDown => KeyCode::PageDown,
        Key::Insert => KeyCode::Insert,
        Key::Delete => KeyCode::Delete,
        Key::F(n) => KeyCode::F(n),
        Key::KpDigit(n) => KeyCode::KpDigit(n),
        Key::KpDecimal => KeyCode::KpDecimal,
        Key::KpDivide => KeyCode::KpDivide,
        Key::KpMultiply => KeyCode::KpMultiply,
        Key::KpSubtract => KeyCode::KpSubtract,
        Key::KpAdd => KeyCode::KpAdd,
        Key::KpEnter => KeyCode::KpEnter,
        Key::KpEqual => KeyCode::KpEqual,
    };
    let m = k.mods.0;
    let mods = Mods {
        shift: m & VtMods::SHIFT.0 != 0,
        alt: m & VtMods::ALT.0 != 0,
        ctrl: m & VtMods::CTRL.0 != 0,
        logo: m & VtMods::SUPER.0 != 0,
        ..Mods::default()
    };
    if let KeyCode::Char(c) = code
        && mods == (Mods { shift: true, ..Mods::default() })
        && !c.is_alphabetic()
    {
        let s = k.shifted.unwrap_or_else(|| patter_keys::shifted(c));
        if s != c {
            return (KeyCode::Char(s), Mods::default());
        }
    }
    // A capital letter as typed without the kitty protocol is the letter
    // with Shift, as the protocol reports it and the bindings write it.
    patter_keys::capital(code, mods)
}

/// A chord as a key press (the leader, sent on to a program).
pub fn key_input(c: &Chord) -> Option<KeyInput> {
    let key = match c.key {
        KeyCode::Char(ch) => Key::Char(ch),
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
        KeyCode::KpDigit(n) => Key::KpDigit(n),
        KeyCode::KpDecimal => Key::KpDecimal,
        KeyCode::KpDivide => Key::KpDivide,
        KeyCode::KpMultiply => Key::KpMultiply,
        KeyCode::KpSubtract => Key::KpSubtract,
        KeyCode::KpAdd => Key::KpAdd,
        KeyCode::KpEnter => Key::KpEnter,
        KeyCode::KpEqual => Key::KpEqual,
        KeyCode::Modifier | KeyCode::Other => return None,
    };
    let m = c.mods;
    let mut mods = 0;
    for (on, bit) in [(m.shift, VtMods::SHIFT), (m.alt, VtMods::ALT), (m.ctrl, VtMods::CTRL), (m.logo, VtMods::SUPER)] {
        if on {
            mods |= bit.0;
        }
    }
    Some(KeyInput { key, mods: VtMods(mods), action: KeyAction::Press, shifted: None, text: String::new() })
}

const NOT_TEXT: u8 = VtMods::ALT.0 | VtMods::CTRL.0 | VtMods::SUPER.0;

/// The character a key types: as decoded without the kitty protocol, or
/// the key's own with Shift applied.
fn typed(k: &KeyInput, c: char) -> char {
    if k.mods.0 & VtMods::SHIFT.0 != 0 { k.shifted.unwrap_or_else(|| patter_keys::shifted(c)) } else { c }
}

/// Appends to `out` the bytes for `k` in a pane with `modes`.
pub fn encode_for_pane(k: &KeyInput, modes: &Modes, out: &mut Vec<u8>) {
    let flags = modes.kitty_keyboard;
    // As patter's keyboard: flags 2 or 4 alone change nothing.
    let kitty = flags & 9 != 0;
    let plain = matches!(k.key, Key::Char(_)) && k.mods.0 & NOT_TEXT == 0;
    if k.action == KeyAction::Release {
        if kitty && flags & 2 != 0 {
            encode_kitty(k, flags, modes, out);
        }
        return;
    }
    if plain && (!kitty || flags & 8 == 0) {
        // Typed text.
        if !k.text.is_empty() {
            let mut m = VtMods::NONE;
            for c in k.text.chars() {
                encode_key(Key::Char(c), m, modes, out);
                m = VtMods::NONE;
            }
        } else if let Key::Char(c) = k.key {
            encode_key(Key::Char(typed(k, c)), VtMods::NONE, modes, out);
        }
        return;
    }
    if kitty {
        encode_kitty(k, flags, modes, out);
        return;
    }
    if k.mods.0 & VtMods::SUPER.0 != 0 {
        return; // Super is never sent without the protocol (patter's rule)
    }
    match k.key {
        Key::Char(c) => encode_key(Key::Char(typed(k, c)), VtMods(k.mods.0 & !VtMods::SHIFT.0), modes, out),
        key => encode_key(key, k.mods, modes, out),
    }
}

fn encode_kitty(k: &KeyInput, flags: u8, modes: &Modes, out: &mut Vec<u8>) {
    // The protocol reports a character key as its own character with Shift;
    // one decoded without the protocol is the shifted character.
    let (key, mods, shifted) = match k.key {
        Key::Char(c) if c.is_uppercase() && k.mods.0 & VtMods::SHIFT.0 == 0 => {
            let lower = c.to_lowercase().next().unwrap_or(c);
            (Key::Char(lower), VtMods(k.mods.0 | VtMods::SHIFT.0), Some(c))
        }
        Key::Char(c) => (Key::Char(c), k.mods, k.shifted.or(Some(patter_keys::shifted(c)))),
        key => (key, k.mods, None),
    };
    let plain = matches!(key, Key::Char(_)) && mods.0 & NOT_TEXT == 0;
    let mut buf = [0u8; 4];
    let text = if !k.text.is_empty() {
        Some(k.text.as_str())
    } else if let (true, Key::Char(c)) = (plain, key) {
        let t = if mods.0 & VtMods::SHIFT.0 != 0 { shifted.unwrap_or(c) } else { c };
        Some(&*t.encode_utf8(&mut buf))
    } else {
        None
    };
    let ev = KeyEvent { key, mods, action: k.action, shifted, text: if plain { text } else { None } };
    encode_kitty_key(&ev, flags, modes, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use patter_vt::input::decode::{Decoder, Input};

    fn decode(bytes: &[u8]) -> Vec<KeyInput> {
        let mut d = Decoder::new();
        let mut v = Vec::new();
        d.feed(bytes, &mut v);
        d.flush(&mut v);
        v.into_iter()
            .filter_map(|i| match i {
                Input::Key(k) => Some(k),
                _ => None,
            })
            .collect()
    }

    fn through(bytes: &[u8], modes: &Modes) -> Vec<u8> {
        let mut out = Vec::new();
        for k in decode(bytes) {
            encode_for_pane(&k, modes, &mut out);
        }
        out
    }

    /// Same encoding on both sides: the bytes pass unchanged.
    #[test]
    fn same_modes_pass_bytes_unchanged() {
        let legacy = Modes::default();
        for b in
            [&b"hello"[..], b"\x01", b"\x1bx", b"\x1b[A", b"\x1b[1;5C", b"\x1b[3~", b"\x7f", b"\r", "é中".as_bytes()]
        {
            assert_eq!(through(b, &legacy), b, "{b:?}");
        }
        let kitty = Modes { kitty_keyboard: 1, ..Modes::default() };
        for b in [&b"a"[..], b"\x1b[97;5u", b"\x1b[27u", b"\x1b[13;2u", b"\x1b[1;5A"] {
            assert_eq!(through(b, &kitty), b, "{b:?}");
        }
        let all = Modes { kitty_keyboard: 1 | 2 | 8, ..Modes::default() };
        for b in [&b"\x1b[97u"[..], b"\x1b[97;1:3u", b"\x1b[97;2u"] {
            assert_eq!(through(b, &all), b, "{b:?}");
        }
    }

    /// The outer terminal reports with the kitty protocol, the pane wants
    /// legacy bytes (or the reverse): the key is what patter would send.
    #[test]
    fn different_modes_reencode() {
        let legacy = Modes::default();
        assert_eq!(through(b"\x1b[97;5u", &legacy), b"\x01", "Ctrl+a");
        assert_eq!(through(b"\x1b[97;2u", &legacy), b"A", "Shift+a");
        assert_eq!(through(b"\x1b[27u", &legacy), b"\x1b", "Escape");
        assert_eq!(through(b"\x1b[97;1:3u", &legacy), b"", "a release");
        assert_eq!(through(b"\x1b[97;9u", &legacy), b"", "Super is not sent");
        let kitty = Modes { kitty_keyboard: 1, ..Modes::default() };
        assert_eq!(through(b"\x01", &kitty), b"\x1b[97;5u");
        assert_eq!(through(b"A", &kitty), b"A", "text stays text");
        let all = Modes { kitty_keyboard: 1 | 8, ..Modes::default() };
        assert_eq!(through(b"A", &all), b"\x1b[97;2u", "Shift+a as a key");
    }

    #[test]
    fn chords_for_bindings() {
        let k = &decode(b"\x01")[0];
        assert_eq!(chord_of(k), (KeyCode::Char('a'), Mods { ctrl: true, ..Mods::default() }));
        let k = &decode(b"d")[0];
        assert_eq!(chord_of(k), (KeyCode::Char('d'), Mods::default()));
        let k = &decode(b"\x1b[100;6u")[0];
        assert_eq!(chord_of(k), (KeyCode::Char('d'), Mods { ctrl: true, shift: true, ..Mods::default() }));
        // `%` typed, and Shift+5 as the kitty protocol reports it: the same.
        let pct = (KeyCode::Char('%'), Mods::default());
        assert_eq!(chord_of(&decode(b"%")[0]), pct);
        assert_eq!(chord_of(&decode(b"\x1b[53;2u")[0]), pct);
        assert_eq!(chord_of(&decode(b"\x1b[53:37;2u")[0]), pct);
        // Letters keep Shift; so do chords with Ctrl.
        let k = &decode(b"\x1b[97;2u")[0];
        assert_eq!(chord_of(k), (KeyCode::Char('a'), Mods { shift: true, ..Mods::default() }));
        let k = &decode(b"\x1b[93;6u")[0];
        assert_eq!(chord_of(k), (KeyCode::Char(']'), Mods { ctrl: true, shift: true, ..Mods::default() }));
    }

    #[test]
    fn the_leader_as_a_key() {
        let mut out = Vec::new();
        let k = key_input(&Chord::parse("ctrl+a").unwrap()).unwrap();
        encode_for_pane(&k, &Modes::default(), &mut out);
        assert_eq!(out, b"\x01");
        out.clear();
        let k = key_input(&Chord::parse("ctrl+b").unwrap()).unwrap();
        encode_for_pane(&k, &Modes { kitty_keyboard: 1, ..Modes::default() }, &mut out);
        assert_eq!(out, b"\x1b[98;5u");
    }
}
