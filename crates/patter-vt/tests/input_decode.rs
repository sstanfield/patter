//! Input decoding against the encoders (the multiplexer plan's P1): what
//! the encoders write, decoded and encoded again with the same modes, is
//! the same bytes, for every key, modifier, mouse event and mode
//! combination they have; bytes fed whole, in chunks and one at a time
//! decode alike; random bytes never panic and never grow the decoder.
//!
//! The long run of the last one:
//!
//! ```sh
//! FUZZ_SECS=120 cargo test --profile fuzz -p patter-vt --test input_decode -- --ignored --nocapture
//! ```

use patter_vt::Modes;
use patter_vt::MouseEncoding;
use patter_vt::MouseTracking;
use patter_vt::input::decode::{Decoder, Input, KeyInput, PASTE_PIECE};
use patter_vt::input::*;

fn decode_all(bytes: &[u8], pixels: bool) -> Vec<Input> {
    let mut d = Decoder::new();
    d.set_mouse_pixels(pixels);
    let mut out = Vec::new();
    d.feed(bytes, &mut out);
    d.flush(&mut out);
    out
}

fn show(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace('\x1b', "^[")
}

/// Every key the encoders know, as `encode_key` takes it (characters
/// already shifted).
fn legacy_keys() -> Vec<Key> {
    let mut v: Vec<Key> = Vec::new();
    for c in ('a'..='z').chain('A'..='Z').chain('0'..='9') {
        v.push(Key::Char(c));
    }
    for c in " !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~éß中😀".chars() {
        v.push(Key::Char(c));
    }
    v.extend([
        Key::Enter,
        Key::Tab,
        Key::Backspace,
        Key::Escape,
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::Insert,
        Key::Delete,
        Key::KpDecimal,
        Key::KpDivide,
        Key::KpMultiply,
        Key::KpSubtract,
        Key::KpAdd,
        Key::KpEnter,
        Key::KpEqual,
    ]);
    v.extend((1..=12).map(Key::F));
    v.extend((0..=9).map(Key::KpDigit));
    v
}

fn all_mods() -> Vec<Mods> {
    (0..8).map(Mods).collect()
}

/// Encodes a decoded key again, legacy encoding.
fn reencode_legacy(k: &KeyInput, modes: &Modes, out: &mut Vec<u8>) {
    encode_key(k.key, k.mods, modes, out);
}

/// Legacy keys: decode then encode again gives the same bytes. The one
/// exception is F3 with modifiers (`CSI 1;m R`), which is also how a
/// cursor position report looks: it decodes as a reply (as in tmux).
#[test]
fn legacy_keys_round_trip() {
    let mut checked = 0;
    for app_cursor in [false, true] {
        for app_keypad in [false, true] {
            let modes = Modes { app_cursor, app_keypad, ..Modes::default() };
            for key in legacy_keys() {
                for mods in all_mods() {
                    let mut bytes = Vec::new();
                    encode_key(key, mods, &modes, &mut bytes);
                    if bytes.is_empty() {
                        continue;
                    }
                    let events = decode_all(&bytes, false);
                    if key == Key::F(3) && mods.0 != 0 {
                        assert!(matches!(events.as_slice(), [Input::Reply(_)]), "{events:?}");
                        continue;
                    }
                    let mut again = Vec::new();
                    for ev in &events {
                        let Input::Key(k) = ev else { panic!("{key:?} {mods:?} {}: {ev:?}", show(&bytes)) };
                        reencode_legacy(k, &modes, &mut again);
                    }
                    assert_eq!(
                        show(&again),
                        show(&bytes),
                        "{key:?} {mods:?} app_cursor {app_cursor} app_keypad {app_keypad}: {events:?}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 2000, "{checked}");
}

/// Hand-written expectations for what the bytes alone say.
#[test]
fn legacy_keys_decode_as_expected() {
    let k =
        |key, mods| Input::Key(KeyInput { key, mods, action: KeyAction::Press, shifted: None, text: String::new() });
    let ch = |c: char| {
        Input::Key(KeyInput {
            key: Key::Char(c),
            mods: Mods::NONE,
            action: KeyAction::Press,
            shifted: None,
            text: c.to_string(),
        })
    };
    assert_eq!(decode_all(b"A", false), [ch('A')]);
    assert_eq!(decode_all(b"\x1b[1;6C", false), [k(Key::Right, Mods::CTRL | Mods::SHIFT)]);
    assert_eq!(
        decode_all(b"\x1bOA\x1bOP\x1b[15;3~", false),
        [k(Key::Up, Mods::NONE), k(Key::F(1), Mods::NONE), k(Key::F(5), Mods::ALT)]
    );
    assert_eq!(decode_all(b"\x1b[Z", false), [k(Key::Tab, Mods::SHIFT)]);
    assert_eq!(decode_all(b"\x1b[1;5p", false), [k(Key::KpDigit(0), Mods::CTRL)]);
    // Other terminals' Home and End, and rxvt's F1 to F4.
    assert_eq!(
        decode_all(b"\x1b[1~\x1b[4~\x1b[7~\x1b[8~\x1b[11~", false),
        [
            k(Key::Home, Mods::NONE),
            k(Key::End, Mods::NONE),
            k(Key::Home, Mods::NONE),
            k(Key::End, Mods::NONE),
            k(Key::F(1), Mods::NONE),
        ]
    );
}

/// Kitty key events in every flag combination: decode then encode again
/// with the same flags gives the same bytes.
#[test]
fn kitty_keys_round_trip() {
    let modes = Modes::default();
    let mut keys: Vec<(Key, Option<char>)> = Vec::new();
    for c in ('a'..='z').chain("1;[/é".chars()) {
        let shifted = match c {
            '1' => '!',
            ';' => ':',
            '[' => '{',
            '/' => '?',
            c => c.to_uppercase().next().unwrap(),
        };
        keys.push((Key::Char(c), Some(shifted)));
    }
    for k in legacy_keys().into_iter().filter(|k| !matches!(k, Key::Char(_))) {
        keys.push((k, None));
    }
    keys.extend((13..=24).map(|n| (Key::F(n), None)));
    let mut checked = 0;
    for flags in 1u8..32 {
        for &(key, shifted) in &keys {
            for mods in (0..8).map(Mods) {
                for action in [KeyAction::Press, KeyAction::Repeat, KeyAction::Release] {
                    let mut buf = [0u8; 4];
                    let text = match (key, shifted) {
                        (Key::Char(c), Some(s)) if mods.0 & 6 == 0 => {
                            Some(&*(if mods.has(Mods::SHIFT) { s } else { c }).encode_utf8(&mut buf))
                        }
                        _ => None,
                    };
                    let ev = KeyEvent { key, mods, action, shifted, text };
                    let mut bytes = Vec::new();
                    encode_kitty_key(&ev, flags, &modes, &mut bytes);
                    if bytes.is_empty() || (key == Key::F(3) && flags & 9 == 0 && mods.0 != 0) {
                        continue;
                    }
                    let events = decode_all(&bytes, false);
                    let mut again = Vec::new();
                    for d in &events {
                        let Input::Key(k) = d else { panic!("{ev:?} flags {flags}: {}: {d:?}", show(&bytes)) };
                        let t = (!k.text.is_empty()).then_some(k.text.as_str());
                        let e2 = KeyEvent { key: k.key, mods: k.mods, action: k.action, shifted: k.shifted, text: t };
                        encode_kitty_key(&e2, flags, &modes, &mut again);
                    }
                    assert_eq!(show(&again), show(&bytes), "{ev:?} flags {flags}: {events:?}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 10_000, "{checked}");
}

/// What the kitty protocol says is all there after decoding.
#[test]
fn kitty_keys_decode_as_expected() {
    let got = decode_all(b"\x1b[97:65;6:3;65u", false);
    assert_eq!(
        got,
        [Input::Key(KeyInput {
            key: Key::Char('a'),
            mods: Mods::SHIFT | Mods::CTRL,
            action: KeyAction::Release,
            shifted: Some('A'),
            text: "A".into(),
        })]
    );
    let got = decode_all(b"\x1b[57414;9u\x1b[13~\x1b[27u", false);
    let k =
        |key, mods| Input::Key(KeyInput { key, mods, action: KeyAction::Press, shifted: None, text: String::new() });
    assert_eq!(got, [k(Key::KpEnter, Mods::SUPER), k(Key::F(3), Mods::NONE), k(Key::Escape, Mods::NONE)]);
    // A modifier key alone (flag 8) is not a key event; Caps Lock does not
    // count as a modifier.
    assert_eq!(
        decode_all(b"\x1b[57441;2u\x1b[97;65u", false),
        [Input::Key(KeyInput {
            key: Key::Char('a'),
            mods: Mods::NONE,
            action: KeyAction::Press,
            shifted: None,
            text: String::new(),
        })]
    );
}

fn mouse_events() -> Vec<MouseEvent> {
    let mut v = Vec::new();
    let buttons = [
        MouseButton::Left,
        MouseButton::Middle,
        MouseButton::Right,
        MouseButton::None,
        MouseButton::WheelUp,
        MouseButton::WheelDown,
        MouseButton::WheelLeft,
        MouseButton::WheelRight,
    ];
    for kind in [MouseEventKind::Press, MouseEventKind::Release, MouseEventKind::Motion] {
        for button in buttons {
            for mods in [Mods::NONE, Mods::SHIFT, Mods::ALT, Mods::CTRL, Mods(7)] {
                for (col, row, px, py) in [(0, 0, 0, 0), (79, 23, 799, 479), (300, 120, 3005, 2410)] {
                    v.push(MouseEvent { kind, button, col, row, px, py, mods });
                }
            }
        }
    }
    v
}

/// Mouse reports in each encoding: decode then encode again gives the
/// same bytes.
#[test]
fn mouse_reports_round_trip() {
    let mut checked = 0;
    for encoding in [MouseEncoding::X10, MouseEncoding::Sgr, MouseEncoding::SgrPixels] {
        let modes = Modes { mouse: MouseTracking::AnyMotion, mouse_encoding: encoding, ..Modes::default() };
        for ev in mouse_events() {
            let mut bytes = Vec::new();
            if !encode_mouse(ev, &modes, &mut bytes) {
                continue;
            }
            let events = decode_all(&bytes, encoding == MouseEncoding::SgrPixels);
            let [Input::Mouse(m)] = events.as_slice() else { panic!("{ev:?}: {} {events:?}", show(&bytes)) };
            let mut again = Vec::new();
            assert!(encode_mouse(*m, &modes, &mut again));
            assert_eq!(show(&again), show(&bytes), "{ev:?} {encoding:?}: {m:?}");
            checked += 1;
        }
    }
    assert!(checked > 500, "{checked}");
}

/// A paste and the focus reports, encoded and decoded.
#[test]
fn pastes_and_focus_round_trip() {
    let modes = Modes { bracketed_paste: true, focus_reporting: true, ..Modes::default() };
    for text in ["ls -la\nexit\n", "naïve 中文\r\n", "", "\x1b[201~ inside"] {
        let mut bytes = Vec::new();
        encode_paste(text, &modes, true, &mut bytes);
        let events = decode_all(&bytes, false);
        let content: Vec<u8> = events
            .iter()
            .map(|e| match e {
                Input::Paste(p) => p.clone(),
                e => panic!("{text:?}: {e:?}"),
            })
            .collect::<Vec<_>>()
            .concat();
        let mut again = b"\x1b[200~".to_vec();
        again.extend_from_slice(&content);
        again.extend_from_slice(b"\x1b[201~");
        assert_eq!(show(&again), show(&bytes), "{text:?}");
    }
    for focused in [true, false] {
        let mut bytes = Vec::new();
        encode_focus(focused, &modes, &mut bytes);
        assert_eq!(decode_all(&bytes, false), [Input::Focus(focused)]);
    }
}

/// A stream of input (no lone ESC in it: that one waits for a timeout)
/// fed whole, in random chunks and byte by byte decodes alike.
#[test]
fn split_feeds_decode_alike() {
    let mut stream = Vec::new();
    let modes = Modes { mouse: MouseTracking::AnyMotion, mouse_encoding: MouseEncoding::Sgr, ..Modes::default() };
    for (i, key) in legacy_keys().into_iter().enumerate() {
        if key == Key::Escape {
            continue;
        }
        encode_key(key, Mods((i % 8) as u8 & !2), &modes, &mut stream);
        if i % 7 == 0 {
            stream.extend_from_slice(b"\x1b[200~pasted\r\x1b[201~\x1b]11;rgb:1/2/3\x07\x1b[I");
        }
        if i % 5 == 0 {
            let ev = MouseEvent {
                kind: MouseEventKind::Press,
                button: MouseButton::Left,
                col: i as u16,
                row: 3,
                px: 0,
                py: 0,
                mods: Mods::NONE,
            };
            encode_mouse(ev, &modes, &mut stream);
        }
    }
    let whole = decode_all(&stream, false);
    let mut rng = 0x1234_5678_9abc_def0u64;
    for round in 0..20 {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        let mut i = 0;
        while i < stream.len() {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let n = if round == 0 { 1 } else { 1 + (rng % 9) as usize };
            let end = (i + n).min(stream.len());
            d.feed(&stream[i..end], &mut out);
            i = end;
        }
        d.flush(&mut out);
        assert_eq!(out, whole, "round {round}");
    }
}

fn fuzz(secs: u64, max_iters: usize) {
    let start = std::time::Instant::now();
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let pieces: &[&[u8]] = &[
        b"\x1b",
        b"\x1b[",
        b"\x1b[<",
        b"\x1b]",
        b"\x1bP",
        b"\x1b\\",
        b"\x07",
        b"\x1b[200~",
        b"\x1b[201~",
        b"\x1bO",
        b"\x1b[M",
        b";",
        b":",
        b"1",
        b"65",
        b"57441",
        b"u",
        b"~",
        b"M",
        b"m",
        b"\xe4\xb8",
        b"\xad",
        b"\xff",
        b"a",
    ];
    let mut iters = 0;
    while iters < max_iters && (secs == 0 || start.elapsed().as_secs() < secs) {
        let mut d = Decoder::new();
        d.set_mouse_pixels(next() % 2 == 0);
        let mut out = Vec::new();
        for _ in 0..(next() % 64) {
            let mut chunk = Vec::new();
            for _ in 0..(next() % 16) {
                if next() % 3 == 0 {
                    chunk.push(next() as u8);
                } else {
                    chunk.extend_from_slice(pieces[(next() % pieces.len() as u64) as usize]);
                }
            }
            d.feed(&chunk, &mut out);
            if next() % 4 == 0 {
                d.flush(&mut out);
            }
            for ev in &out {
                if let Input::Paste(p) = ev {
                    assert!(p.len() <= PASTE_PIECE);
                }
            }
            out.clear();
        }
        iters += 1;
    }
}

/// Random bytes: no panic.
#[test]
fn random_bytes_never_panic() {
    fuzz(0, 3000);
}

/// The long run (`FUZZ_SECS`, default 60).
#[test]
#[ignore]
fn fuzz_decoder() {
    let secs = std::env::var("FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    fuzz(secs, usize::MAX);
}
