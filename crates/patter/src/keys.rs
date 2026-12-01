//! Keyboard routing (`PLAN.md` 6.4, 9.1): platform key and text events to
//! application actions or bytes for the child.
//!
//! A key press arrives as a key event and, for keys that type something, a
//! text event right after it (`patter-platform` holds X11's text back so the
//! key always comes first). Typed text comes from text events (they know the
//! layout and Shift); Ctrl chords, special keys and the keypad come from key
//! events. A key event that did something is reported as used
//! ([`Outcome::used`]), and the platform then drops its text (and keeps it
//! from input methods). Text can also come with no key at all (an input
//! method, the character viewer), so text is never dropped here.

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

impl Outcome {
    /// The key did something: its text must not be typed.
    pub fn used(&self) -> bool {
        *self != Outcome::Nothing
    }
}

/// The keyboard state between events.
#[derive(Debug)]
pub struct Keyboard {
    /// macOS: which Option keys send ESC prefixes (config
    /// `macos_option_as_alt`); the others type characters. `None` elsewhere,
    /// where Alt is always Alt (its ESC prefix comes with the text event).
    option_as_alt: Option<OptionAsAlt>,
}

impl Keyboard {
    /// The platform's behaviour with the configuration.
    pub fn new(cfg: &Config) -> Keyboard {
        Keyboard::with(cfg!(target_os = "macos").then_some(cfg.macos_option_as_alt))
    }

    fn with(option_as_alt: Option<OptionAsAlt>) -> Keyboard {
        Keyboard { option_as_alt }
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

    /// A key went down.
    pub fn key(&mut self, key: KeyCode, mods: Mods, cfg: &Config, modes: &Modes) -> Outcome {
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
                } else if mods.alt && self.mac_option_is_alt(mods) {
                    // macOS Option as Alt: the text event would be the composed
                    // character (å), so the key event sends ESC + the character.
                    let ch = if mods.shift { crate::config::shifted(c) } else { c };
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

    fn cfg_no_bindings() -> Config {
        Config { keybindings: Vec::new(), ..Config::default() }
    }

    const LINUX: Option<OptionAsAlt> = None;
    const MAC: Option<OptionAsAlt> = Some(OptionAsAlt::None);
    const MAC_OPT_ALT: Option<OptionAsAlt> = Some(OptionAsAlt::Both);

    fn kb(p: Option<OptionAsAlt>) -> Keyboard {
        Keyboard::with(p)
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
        assert_eq!(k.key(KeyCode::Char('a'), m("s"), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('A', m("s"), &modes), b"A");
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
        // Option as Alt: ESC + the key (used: the platform drops the
        // composed text).
        let mut k = kb(MAC_OPT_ALT);
        assert_eq!(k.key(KeyCode::Char('b'), m("a"), &cfg, &modes), send(b"\x1bb"));
        assert_eq!(k.key(KeyCode::Char('.'), m("as"), &cfg, &modes), send(b"\x1b>"));
        // The next plain key types normally.
        assert_eq!(k.key(KeyCode::Char('x'), m(""), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('x', m(""), &modes), b"x");
    }

    /// `left` / `right`: only that Option key is Alt; the other composes
    /// (its key is not used, so the platform gives it to the text system).
    /// Where the side is unknown (miniquad), either setting means both.
    #[test]
    fn left_and_right_option() {
        let (cfg, modes) = (cfg_no_bindings(), Modes::default());
        let mut k = kb(Some(OptionAsAlt::Left));
        assert_eq!(k.key(KeyCode::Char('b'), m("L"), &cfg, &modes), send(b"\x1bb"));
        assert_eq!(k.key(KeyCode::Char('e'), m("R"), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('´', m("R"), &modes), "´".as_bytes());
        assert_eq!(k.key(KeyCode::Char('b'), m("a"), &cfg, &modes), send(b"\x1bb"), "side unknown");
        let mut k = kb(Some(OptionAsAlt::Right));
        assert_eq!(k.key(KeyCode::Char('b'), m("R"), &cfg, &modes), send(b"\x1bb"));
        assert_eq!(k.key(KeyCode::Char('a'), m("L"), &cfg, &modes), Outcome::Nothing);
        assert_eq!(k.text('å', m("L"), &modes), "å".as_bytes());
        // Both held: the Alt one wins.
        assert_eq!(k.key(KeyCode::Char('f'), m("LR"), &cfg, &modes), send(b"\x1bf"));
    }

    /// A binding written `alt+...` matches either Option key.
    #[test]
    fn bindings_ignore_the_alt_side() {
        let mut cfg = cfg_no_bindings();
        cfg.keybindings.push((crate::config::Chord::parse("alt+enter").unwrap(), Action::Paste));
        for side in ["a", "L", "R"] {
            assert_eq!(cfg.action(KeyCode::Enter, m(side)), Some(Action::Paste), "{side}");
        }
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

    /// The keypad comes from key events, in numeric and application mode,
    /// and is reported used so the platform drops its text ('5', '/'; once
    /// typed twice on Linux).
    #[test]
    fn keypad_is_sent_once() {
        let cfg = cfg_no_bindings();
        for p in [LINUX, MAC] {
            let mut k = kb(p);
            let modes = Modes::default();
            let out = k.key(KeyCode::KpDigit(5), m(""), &cfg, &modes);
            assert_eq!(out, send(b"5"));
            assert!(out.used());
            let app = Modes { app_keypad: true, ..Modes::default() };
            assert_eq!(k.key(KeyCode::KpDivide, m(""), &cfg, &app), send(b"\x1bOo"));
        }
    }

    /// Text is typed even right after a used key: text from an input method
    /// or the character viewer comes with no key of its own (dropping "the
    /// next text" after a used key once lost it).
    #[test]
    fn text_after_a_used_key_is_typed() {
        let (cfg, modes) = (Config::default(), Modes::default());
        let mut k = kb(MAC);
        let out = k.key(KeyCode::PageUp, m("s"), &cfg, &modes);
        assert!(matches!(out, Outcome::Action(_)) && out.used());
        assert_eq!(k.text('😀', m(""), &modes), "😀".as_bytes());
        assert!(!k.key(KeyCode::Char('q'), m(""), &cfg, &modes).used());
    }
}
