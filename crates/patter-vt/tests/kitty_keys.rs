//! The kitty keyboard protocol (`PLAN.md` 6.4, M9), against kitty's own
//! encoder: `tests/data/kitty-keys.txt` is what kitty 0.51.1 sends for a grid
//! of keys, modifiers, enhancement flags and event types (made by
//! `tests/data/make-kitty-keys.py`). Every line must give the same bytes.
//! Left out: modifier keys themselves (reported with flag 8: the platform
//! does not say which modifier key changed), and flags with neither 1 nor 8
//! (2 or 4 alone enhance nothing patter sends as an escape code; kitty then
//! uses its own legacy encoding, patter its st-style one).

use patter_vt::Modes;
use patter_vt::input::{Key, KeyAction, KeyEvent, Mods, encode_kitty_key};

fn unescape(s: &str) -> Vec<u8> {
    if s == "-" {
        return Vec::new();
    }
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && b.get(i + 1) == Some(&b'x') {
            out.push(u8::from_str_radix(&s[i + 2..i + 4], 16).unwrap());
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

fn fkey(name: &str) -> Option<Key> {
    Some(match name {
        "ENTER" => Key::Enter,
        "TAB" => Key::Tab,
        "BACKSPACE" => Key::Backspace,
        "ESCAPE" => Key::Escape,
        "UP" => Key::Up,
        "DOWN" => Key::Down,
        "LEFT" => Key::Left,
        "RIGHT" => Key::Right,
        "HOME" => Key::Home,
        "END" => Key::End,
        "INSERT" => Key::Insert,
        "DELETE" => Key::Delete,
        "PAGE_UP" => Key::PageUp,
        "PAGE_DOWN" => Key::PageDown,
        "KP_DECIMAL" => Key::KpDecimal,
        "KP_DIVIDE" => Key::KpDivide,
        "KP_MULTIPLY" => Key::KpMultiply,
        "KP_SUBTRACT" => Key::KpSubtract,
        "KP_ADD" => Key::KpAdd,
        "KP_ENTER" => Key::KpEnter,
        "KP_EQUAL" => Key::KpEqual,
        "KP_BEGIN" => Key::Begin,
        f if f.starts_with("KP_") => Key::KpDigit(f[3..].parse().ok()?),
        f if f.starts_with('F') => Key::F(f[1..].parse().ok()?),
        _ => return None, // modifier keys
    })
}

fn shifted(c: char) -> char {
    match c {
        'a'..='z' => c.to_ascii_uppercase(),
        '1' => '!',
        '/' => '?',
        '[' => '{',
        '`' => '~',
        c => c,
    }
}

#[test]
fn every_key_encodes_as_kitty_does() {
    let table = include_str!("data/kitty-keys.txt");
    let modes = Modes::default();
    let (mut checked, mut failures) = (0, Vec::new());
    for line in table.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let [flags, action, mods, key, want] = f[..] else { panic!("bad line {line:?}") };
        let flags: u8 = flags.parse().unwrap();
        if flags & 9 == 0 {
            continue;
        }
        let action = match action {
            "press" => KeyAction::Press,
            "repeat" => KeyAction::Repeat,
            _ => KeyAction::Release,
        };
        let mut m = Mods::NONE;
        for (ch, bit) in [('s', Mods::SHIFT), ('a', Mods::ALT), ('c', Mods::CTRL)] {
            if mods.contains(ch) {
                m = m | bit;
            }
        }
        let mut buf = [0u8; 4];
        let (k, sh, text) = match key.split_once(':').unwrap() {
            ("c", name) => {
                let c = if name == "space" { ' ' } else { name.chars().next().unwrap() };
                let typed = if m.has(Mods::SHIFT) { shifted(c) } else { c };
                // Text as the platform gives it: only without Ctrl and Alt.
                let text = (m.0 & (Mods::ALT.0 | Mods::CTRL.0) == 0).then(|| &*typed.encode_utf8(&mut buf));
                (Key::Char(c), Some(shifted(c)), text)
            }
            (_, name) => match fkey(name) {
                Some(k) => (k, None, None),
                None => continue,
            },
        };
        let ev = KeyEvent { key: k, mods: m, action, shifted: sh, text };
        let mut out = Vec::new();
        encode_kitty_key(&ev, flags, &modes, &mut out);
        checked += 1;
        let want = unescape(want);
        if out != want {
            failures.push(format!("{line}: got {:?}", String::from_utf8_lossy(&out)));
        }
    }
    assert!(checked > 10_000, "{checked} lines checked");
    let by_flags: std::collections::BTreeMap<&str, usize> = failures.iter().fold(Default::default(), |mut m, l| {
        *m.entry(l.split(' ').next().unwrap()).or_default() += 1;
        m
    });
    let serious: Vec<&String> = failures
        .iter()
        .filter(|l| {
            let f: u8 = l.split(' ').next().unwrap().parse().unwrap();
            f & 9 != 0
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {checked} differ (by flags {by_flags:?}), e.g.:\n{}",
        failures.len(),
        serious.iter().take(25).map(|s| s.as_str()).collect::<Vec<_>>().join("\n")
    );
}

/// Review (fourth): a keypad key that types text. kitty sends a key's
/// text as it is unless flag 8 asks for every key as an escape code
/// (`encode_glfw_key_event`: text is sent standalone without "report all
/// keys"; the spec's flag 1 covers "all non text keypad keys"), so with
/// Num Lock keypad 5 types `5` under flag 1 (what fish, neovim and helix
/// push). The table from kitty has the keypad without text only, and the
/// encoder ignored `text` for every key but `Key::Char`: `CSI 57404 u`.
/// (`patter-session`'s `Keyboard::kitty` passes no text for these keys and
/// reports them used, so the platform's text is dropped too.)
#[test]
fn a_keypad_key_that_types_text_sends_it_without_flag_8() {
    let modes = Modes::default();
    let enc = |key: Key, text: &str, flags: u8| {
        let ev = KeyEvent { key, mods: Mods::NONE, action: KeyAction::Press, shifted: None, text: Some(text) };
        let mut out = Vec::new();
        encode_kitty_key(&ev, flags, &modes, &mut out);
        String::from_utf8(out).unwrap()
    };
    for flags in [1, 3, 5, 7] {
        assert_eq!(enc(Key::KpDigit(5), "5", flags), "5", "flags {flags}");
        assert_eq!(enc(Key::KpAdd, "+", flags), "+", "flags {flags}");
        assert_eq!(enc(Key::KpDecimal, ".", flags), ".", "flags {flags}");
    }
    // With flag 8 it is the keypad's own number; with 16 too, its text.
    assert_eq!(enc(Key::KpDigit(5), "5", 8), "\x1b[57404u");
    assert_eq!(enc(Key::KpDigit(5), "5", 24), "\x1b[57404;;53u");
    // What stays an escape code under flag 1: the key's release (flag 2),
    // a chord with Ctrl or Alt, a key whose "text" is a control character
    // (keypad Enter), and a key with no text (Num Lock off).
    let full = |key: Key, mods: Mods, action: KeyAction, text: Option<&str>, flags: u8| {
        let ev = KeyEvent { key, mods, action, shifted: None, text };
        let mut out = Vec::new();
        encode_kitty_key(&ev, flags, &modes, &mut out);
        String::from_utf8(out).unwrap()
    };
    assert_eq!(full(Key::KpDigit(5), Mods::NONE, KeyAction::Repeat, Some("5"), 3), "5");
    assert_eq!(full(Key::KpDigit(5), Mods::NONE, KeyAction::Release, Some("5"), 3), "\x1b[57404;1:3u");
    assert_eq!(full(Key::KpDigit(5), Mods::NONE, KeyAction::Release, Some("5"), 1), "");
    assert_eq!(full(Key::KpDigit(5), Mods::CTRL, KeyAction::Press, Some("5"), 1), "\x1b[57404;5u");
    assert_eq!(full(Key::KpDigit(5), Mods::ALT, KeyAction::Press, Some("5"), 1), "\x1b[57404;3u");
    assert_eq!(full(Key::KpDigit(5), Mods::SHIFT, KeyAction::Press, Some("5"), 1), "5");
    assert_eq!(full(Key::KpEnter, Mods::NONE, KeyAction::Press, Some("\r"), 1), "\x1b[57414u");
    assert_eq!(full(Key::KpDigit(5), Mods::NONE, KeyAction::Press, None, 1), "\x1b[57404u");
    assert_eq!(full(Key::KpDigit(5), Mods::NONE, KeyAction::Press, Some(""), 1), "\x1b[57404u");
}
