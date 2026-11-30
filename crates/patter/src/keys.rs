//! Keyboard routing (`PLAN.md` 6.4, 9.1): platform key and text events to
//! application actions or bytes for the child.
//!
//! miniquad delivers a key press as a key event and, for keys that type
//! something, a text event; X11 sends the text first, macOS the key first.
//! Typed text comes from text events (they know the layout and Shift);
//! Ctrl chords come from key events (their text is unusable); special keys
//! (arrows, F-keys) come from key events only.

use patter_platform::{KeyCode, Mods};
use patter_vt::Modes;
use patter_vt::input::{Key, Mods as VtMods, encode_key};

use crate::config::{Action, Config, OptionAsAlt};

/// What a key press does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// An application action.
    Action(Action),
    /// Bytes for the child.
    Send(Vec<u8>),
    /// Nothing (the text event will carry it, or the key does nothing).
    Nothing,
}

/// The keyboard state between events.
#[derive(Debug)]
pub struct Keyboard {
    /// Option sends ESC prefixes (macOS, config `macos_option_as_alt`).
    option_as_alt: bool,
    /// Alt (Option) types characters: macOS unless Option is Alt.
    alt_types_text: bool,
    /// Key events come before their text (macOS), so the key can claim it.
    key_before_text: bool,
    /// The last key event was handled; its text event must be dropped.
    swallow_text: bool,
}

impl Keyboard {
    /// The platform's behaviour with the configuration.
    pub fn new(cfg: &Config) -> Keyboard {
        let mac = cfg!(target_os = "macos");
        let option_as_alt = mac && cfg.macos_option_as_alt != OptionAsAlt::None;
        Keyboard::with(option_as_alt, mac && !option_as_alt, mac)
    }

    fn with(option_as_alt: bool, alt_types_text: bool, key_before_text: bool) -> Keyboard {
        Keyboard { option_as_alt, alt_types_text, key_before_text, swallow_text: false }
    }

    /// A key went down.
    pub fn key(&mut self, key: KeyCode, mods: Mods, cfg: &Config, modes: &Modes) -> Outcome {
        self.swallow_text = false;
        let out = self.key_inner(key, mods, cfg, modes);
        // A key that did something owns its text event (where it comes next).
        self.swallow_text = self.key_before_text && out != Outcome::Nothing;
        out
    }

    fn key_inner(&mut self, key: KeyCode, mods: Mods, cfg: &Config, modes: &Modes) -> Outcome {
        match cfg.action(key, mods) {
            Some(Action::None) | None => {}
            Some(a) => return Outcome::Action(a),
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
                } else if mods.alt && self.option_as_alt {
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

    /// A character was typed. Returns the bytes for the child.
    pub fn text(&mut self, ch: char, mods: Mods, modes: &Modes) -> Vec<u8> {
        if std::mem::take(&mut self.swallow_text) || mods.ctrl || mods.logo {
            return Vec::new();
        }
        let m = if mods.alt && !self.alt_types_text { VtMods::ALT } else { VtMods::NONE };
        let mut out = Vec::new();
        encode_key(Key::Char(ch), m, modes, &mut out);
        out
    }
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

/// The US-layout shifted character (for Option-as-Alt, where the text
/// event cannot be used).
fn shifted(c: char) -> char {
    const PAIRS: [(char, char); 21] = [
        ('1', '!'),
        ('2', '@'),
        ('3', '#'),
        ('4', '$'),
        ('5', '%'),
        ('6', '^'),
        ('7', '&'),
        ('8', '*'),
        ('9', '('),
        ('0', ')'),
        ('-', '_'),
        ('=', '+'),
        ('[', '{'),
        (']', '}'),
        ('\\', '|'),
        (';', ':'),
        ('\'', '"'),
        (',', '<'),
        ('.', '>'),
        ('/', '?'),
        ('`', '~'),
    ];
    PAIRS.iter().find(|(a, _)| *a == c).map(|(_, b)| *b).unwrap_or(c.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(s: &str) -> Mods {
        Mods { shift: s.contains('s'), ctrl: s.contains('c'), alt: s.contains('a'), logo: s.contains('l') }
    }

    fn cfg_no_bindings() -> Config {
        Config { keybindings: Vec::new(), ..Config::default() }
    }

    const LINUX: (bool, bool, bool) = (false, false, false);
    const MAC: (bool, bool, bool) = (false, true, true);
    const MAC_OPT_ALT: (bool, bool, bool) = (true, false, true);

    fn kb(p: (bool, bool, bool)) -> Keyboard {
        Keyboard::with(p.0, p.1, p.2)
    }

    fn send(b: &[u8]) -> Outcome {
        Outcome::Send(b.to_vec())
    }

    #[test]
    fn ctrl_chords_come_from_key_events() {
        let (cfg, modes) = (cfg_no_bindings(), Modes::default());
        for p in [LINUX, MAC] {
            let mut k = kb(p);
            assert_eq!(k.key(KeyCode::Char('c'), m("c"), &cfg, &modes), send(b"\x03"));
            // The text event for the chord (X11 sends 'c' with Ctrl) types nothing.
            assert_eq!(k.text('c', m("c"), &modes), b"");
            assert_eq!(k.key(KeyCode::Char(' '), m("c"), &cfg, &modes), send(b"\x00"));
            assert_eq!(k.key(KeyCode::Char('['), m("c"), &cfg, &modes), send(b"\x1b"));
            assert_eq!(k.key(KeyCode::Char('a'), m("ca"), &cfg, &modes), send(b"\x1b\x01"));
        }
    }

    #[test]
    fn text_and_special_keys() {
        let (cfg, modes) = (cfg_no_bindings(), Modes::default());
        let mut k = kb(LINUX);
        // X11 order: text first, then the key (which then does nothing).
        assert_eq!(k.text('A', m("s"), &modes), b"A");
        assert_eq!(k.key(KeyCode::Char('a'), m("s"), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('é', m(""), &modes), "é".as_bytes());
        assert_eq!(k.key(KeyCode::Up, m(""), &cfg, &modes), send(b"\x1b[A"));
        assert_eq!(k.key(KeyCode::Left, m("c"), &cfg, &modes), send(b"\x1b[1;5D"));
        assert_eq!(k.key(KeyCode::Tab, m("s"), &cfg, &modes), send(b"\x1b[Z"));
        assert_eq!(k.key(KeyCode::Backspace, m(""), &cfg, &modes), send(b"\x7f"));
        assert_eq!(k.key(KeyCode::F(5), m(""), &cfg, &modes), send(b"\x1b[15~"));
        assert_eq!(k.key(KeyCode::Modifier, m("c"), &cfg, &modes), Outcome::Nothing);
        // Linux: Alt+x is ESC x, from the text event (it knows Shift).
        assert_eq!(k.text('X', m("as"), &modes), b"\x1bX");
        let app = Modes { app_cursor: true, ..Modes::default() };
        assert_eq!(k.key(KeyCode::Up, m(""), &cfg, &app), send(b"\x1bOA"));
    }

    #[test]
    fn macos_option_and_cmd() {
        let (cfg, modes) = (cfg_no_bindings(), Modes::default());
        // Option composes: its text is typed as is.
        let mut k = kb(MAC);
        assert_eq!(k.key(KeyCode::Char('a'), m("a"), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('å', m("a"), &modes), "å".as_bytes());
        // Cmd never reaches the child.
        assert_eq!(k.key(KeyCode::Char('k'), m("l"), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('k', m("l"), &modes), b"");
        assert_eq!(k.key(KeyCode::Up, m("l"), &cfg, &modes), Outcome::Nothing);
        // Option as Alt: ESC + the key, and the composed text is dropped.
        let mut k = kb(MAC_OPT_ALT);
        assert_eq!(k.key(KeyCode::Char('b'), m("a"), &cfg, &modes), send(b"\x1bb"));
        assert_eq!(k.text('∫', m("a"), &modes), b"");
        assert_eq!(k.key(KeyCode::Char('.'), m("as"), &cfg, &modes), send(b"\x1b>"));
        assert_eq!(k.text('˘', m("as"), &modes), b"");
        // The next plain key types normally.
        assert_eq!(k.key(KeyCode::Char('x'), m(""), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('x', m(""), &modes), b"x");
    }

    #[test]
    fn bindings_win_and_none_unbinds() {
        let modes = Modes::default();
        let mut cfg = Config::default();
        let paste = if cfg!(target_os = "macos") { ("v", m("l")) } else { ("v", m("cs")) };
        let mut k = Keyboard::new(&cfg);
        let key = KeyCode::Char(paste.0.chars().next().unwrap());
        assert_eq!(k.key(key, paste.1, &cfg, &modes), Outcome::Action(Action::Paste));
        assert_eq!(k.key(KeyCode::PageUp, m("s"), &cfg, &modes), Outcome::Action(Action::ScrollPageUp));
        // Unbound: Shift+PageUp goes to the child.
        cfg.keybindings.push((crate::config::Chord::parse("shift+pageup").unwrap(), Action::None));
        assert_eq!(k.key(KeyCode::PageUp, m("s"), &cfg, &modes), send(b"\x1b[5;2~"));
    }

    /// macOS: a handled key swallows only its own text event, not the next one.
    #[test]
    fn swallowing_is_per_key() {
        let (cfg, modes) = (Config::default(), Modes::default());
        let mut k = kb(MAC);
        // Shift+PageUp (an action) has no text event on macOS.
        assert!(matches!(k.key(KeyCode::PageUp, m("s"), &cfg, &modes), Outcome::Action(_)));
        assert_eq!(k.key(KeyCode::Char('q'), m(""), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('q', m(""), &modes), b"q");
    }
}
