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
        Key::Begin,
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

// ---- Review (2026-12-02) ----

fn key(key: Key, mods: Mods) -> KeyInput {
    KeyInput { key, mods, action: KeyAction::Press, shifted: None, text: String::new() }
}

/// The characters typed by a list of events (keys with no modifier but
/// Shift): what a shell in the pane would see as text.
fn typed(events: &[Input]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            Input::Key(k) if k.mods.0 & !Mods::SHIFT.0 == 0 => match k.key {
                Key::Char(c) => Some(c),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A read can end anywhere, and pitter flushes the decoder `escape_time`
/// after bytes that leave something pending (0 in Steve's settings: at
/// once). A flush decides what an ESC is; it must not turn the rest of a
/// sequence that was cut by a read into typed text. Each of these, cut at
/// each byte with a flush in between, types nothing.
#[test]
fn a_flush_between_two_reads_types_none_of_a_sequence() {
    let sequences: [&[u8]; 8] = [
        b"\x1b[1;5A",                        // Ctrl+Up
        b"\x1b[97;5u",                       // Ctrl+a, kitty
        b"\x1b[<35;120;40M",                 // mouse motion, SGR
        b"\x1b[15;2~",                       // Shift+F5
        b"\x1b[?62;22c",                     // device attributes
        b"\x1bP>|patter 0.3.1\x1b\\",        // XTVERSION's answer (pitter asks at attach)
        b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\", // a color
        b"\x1b[I",                           // focus in
    ];
    for seq in sequences {
        // Cut after the introducer at the earliest: ESC alone and ESC with
        // one byte are what the wait is for.
        for cut in 3..seq.len() {
            let mut d = Decoder::new();
            let mut out = Vec::new();
            d.feed(&seq[..cut], &mut out);
            d.flush(&mut out);
            d.feed(&seq[cut..], &mut out);
            d.flush(&mut out);
            assert_eq!(typed(&out), "", "{} cut at {cut}: {out:?}", show(seq));
        }
    }
}

/// A character cut by a read is still that character after a flush: an
/// incomplete character is not an ESC to decide about (with `escape_time
/// = 0` every character split across two reads became two U+FFFD).
#[test]
fn a_flush_between_two_reads_keeps_a_character_whole() {
    for text in ["é", "中", "😀"] {
        let b = text.as_bytes();
        for cut in 1..b.len() {
            let mut d = Decoder::new();
            let mut out = Vec::new();
            d.feed(&b[..cut], &mut out);
            d.flush(&mut out);
            d.feed(&b[cut..], &mut out);
            d.flush(&mut out);
            assert_eq!(typed(&out), text, "{text} cut at {cut}: {out:?}");
        }
    }
    // Alt and a character, cut inside the character (the flush made it
    // Alt and the first byte read as Latin-1, then U+FFFD).
    let mut d = Decoder::new();
    let mut out = Vec::new();
    d.feed(b"\x1b\xc3", &mut out);
    d.flush(&mut out);
    d.feed(b"\xa9", &mut out);
    d.flush(&mut out);
    assert_eq!(out, [Input::Key(key(Key::Char('é'), Mods::ALT))]);
}

/// A control sequence longer than the decoder keeps is dropped whole: its
/// tail is not typed.
#[test]
fn an_over_long_control_sequence_types_nothing() {
    let mut seq = b"\x1b[".to_vec();
    for _ in 0..200 {
        seq.extend_from_slice(b"1;");
    }
    seq.extend_from_slice(b"5A");
    let whole = decode_all(&seq, false);
    assert_eq!(typed(&whole), "", "{whole:?}");
    // And in two reads.
    let mut d = Decoder::new();
    let mut out = Vec::new();
    d.feed(&seq[..300], &mut out);
    d.feed(&seq[300..], &mut out);
    d.feed(b"x", &mut out);
    assert_eq!(typed(&out), "x");
}

/// Everything the decoder knows, in one stream (no ESC that stands alone),
/// cut in two at every byte, and fed byte by byte: the same events as fed
/// whole.
#[test]
fn every_cut_decodes_alike() {
    for pixels in [false, true] {
        let mut stream = Vec::new();
        let parts: [&[u8]; 30] = [
            b"a",
            "é中😀".as_bytes(),
            b"\x1b[A",
            b"\x1bOA",
            b"\x1bOP",
            b"\x1bOM",
            b"\x1b[1;5p",
            b"\x1b[1;3D",
            b"\x1b[3;5~",
            b"\x1b[24~",
            b"\x1b[Z",
            b"\x1b[97:65;6:3;65u",
            b"\x1b[57414;9u",
            b"\x1b[57441;2u",
            b"\x1b[13~",
            b"\x1b[M !!",
            b"\x1b[M#\xff\xff",
            b"\x1b[<0;10;5M",
            b"\x1b[<64;1;1M",
            b"\x1b[<3;300;200m",
            b"\x1b[I\x1b[O",
            b"\x1b[200~paste \x1b[20 \x1b[A\r\n\x1b[201~",
            b"\x1b[200~\x1b[201~",
            b"\x1b]11;rgb:0000/0000/0000\x07",
            b"\x1bP>|kitty(0.40)\x1b\\",
            b"\x1b[?2026;2$y",
            b"\x1b[5;10R",
            b"\x1b\x1b[A",
            b"\x1bx\x1b\x7f\x1b\r",
            b"\x00\x03\x09\x0d\x7f\x1f\xff\xc3(",
        ];
        for p in parts {
            stream.extend_from_slice(p);
        }
        stream.push(b'z');
        let whole = decode_all(&stream, pixels);
        assert!(whole.len() > 40, "{whole:?}");
        for cut in 1..stream.len() {
            let mut d = Decoder::new();
            d.set_mouse_pixels(pixels);
            let mut out = Vec::new();
            d.feed(&stream[..cut], &mut out);
            d.feed(&stream[cut..], &mut out);
            d.flush(&mut out);
            assert_eq!(out, whole, "cut at {cut}: {}", show(&stream[..cut]));
        }
        let mut d = Decoder::new();
        d.set_mouse_pixels(pixels);
        let mut out = Vec::new();
        for b in &stream {
            d.feed(&[*b], &mut out);
        }
        d.flush(&mut out);
        assert_eq!(out, whole, "byte by byte");
    }
}

/// Every key with every modifier, written by the encoders in the forms
/// that say everything (the kitty protocol with all keys as escape codes;
/// the pass-through form), decodes to that key with those modifiers.
#[test]
fn keys_that_say_everything_decode_exactly() {
    let modes = Modes::default();
    let mut keys: Vec<Key> = legacy_keys().into_iter().filter(|k| !matches!(k, Key::Char(_))).collect();
    keys.extend((13..=35).map(Key::F));
    for c in ('a'..='z').chain("0123456789 `-=[]\\;',./éß中".chars()) {
        keys.push(Key::Char(c));
    }
    let mut checked = 0;
    for &k in &keys {
        for m in 0..16u8 {
            let mods = Mods(m);
            // Pass-through: Super too.
            let mut bytes = Vec::new();
            encode_passthrough(k, mods, &mut bytes);
            assert!(!bytes.is_empty(), "{k:?}");
            assert_eq!(decode_all(&bytes, false), [Input::Key(key(k, mods))], "{k:?} {mods:?} {}", show(&bytes));
            checked += 1;
            if mods.has(Mods::SUPER) {
                continue; // the kitty encoder sends nothing with Super
            }
            for flags in [8u8, 9, 10, 11, 12, 15] {
                for action in [KeyAction::Press, KeyAction::Repeat, KeyAction::Release] {
                    let ev = KeyEvent { key: k, mods, action, shifted: None, text: None };
                    let mut bytes = Vec::new();
                    encode_kitty_key(&ev, flags, &modes, &mut bytes);
                    if bytes.is_empty() {
                        assert!(action == KeyAction::Release && flags & 2 == 0, "{ev:?} flags {flags}");
                        continue;
                    }
                    let want_action = if flags & 2 != 0 { action } else { KeyAction::Press };
                    let want = KeyInput { action: want_action, ..key(k, mods) };
                    assert_eq!(decode_all(&bytes, false), [Input::Key(want)], "{ev:?} flags {flags} {}", show(&bytes));
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 15_000, "{checked}");
}

/// The legacy forms that are not ambiguous by their bytes (every key but
/// the characters, Tab, Enter, Escape and Backspace; F3 with modifiers is
/// a cursor position report) decode to the key and modifiers pressed, in
/// every mode.
#[test]
fn legacy_special_keys_decode_exactly() {
    let mut checked = 0;
    for app_cursor in [false, true] {
        for app_keypad in [false, true] {
            let modes = Modes { app_cursor, app_keypad, ..Modes::default() };
            for k in legacy_keys() {
                let keypad = matches!(
                    k,
                    Key::KpDigit(_)
                        | Key::KpDecimal
                        | Key::KpDivide
                        | Key::KpMultiply
                        | Key::KpSubtract
                        | Key::KpAdd
                        | Key::KpEnter
                        | Key::KpEqual
                );
                let by_its_bytes = matches!(k, Key::Char(_) | Key::Tab | Key::Enter | Key::Escape | Key::Backspace);
                if by_its_bytes || (keypad && !app_keypad) {
                    continue;
                }
                for mods in all_mods() {
                    if k == Key::F(3) && mods.0 != 0 {
                        continue;
                    }
                    let mut bytes = Vec::new();
                    encode_key(k, mods, &modes, &mut bytes);
                    assert_eq!(
                        decode_all(&bytes, false),
                        [Input::Key(key(k, mods))],
                        "{k:?} {mods:?} {}",
                        show(&bytes)
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 700, "{checked}");
}

/// A megabyte of a paste, of a string that never ends, of sequences: the
/// time to decode grows with the bytes, not with their square. Fed in
/// reads of 1 KiB (a macOS terminal's).
#[test]
fn a_megabyte_decodes_in_linear_time() {
    let run = |data: &[u8]| {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        let start = std::time::Instant::now();
        for chunk in data.chunks(1024) {
            d.feed(chunk, &mut out);
            out.clear();
        }
        start.elapsed()
    };
    let base = run(&vec![b'a'; 1 << 20]);
    let limit = (base * 40).max(std::time::Duration::from_millis(400));
    // A paste.
    let mut paste = b"\x1b[200~".to_vec();
    paste.extend(std::iter::repeat_n(b"\x1b[20", 1 << 18).flatten());
    let t = run(&paste);
    assert!(t < limit, "paste: {t:?} against {base:?} for plain text");
    // A string that does not end (below the limit: the decoder waits).
    let mut osc = b"\x1b]52;c;".to_vec();
    osc.extend(std::iter::repeat_n(b'A', (1 << 20) - 100));
    let t = run(&osc);
    assert!(t < limit, "an OSC that does not end: {t:?} against {base:?} for plain text");
    // Alt and an arrow as some terminals send it, 256 KiB of them in one
    // read.
    let alt_up: Vec<u8> = std::iter::repeat_n(b"\x1b\x1b[A", (1 << 18) / 4).flatten().copied().collect();
    let mut d = Decoder::new();
    let mut out = Vec::new();
    let start = std::time::Instant::now();
    d.feed(&alt_up, &mut out);
    let t = start.elapsed();
    assert!(t < limit, "256 KiB of ESC ESC [ A in one read: {t:?} against {base:?} for a megabyte of text");
}

/// The review of 2026-12-04: a string (OSC, DCS...) cut by reads was looked
/// through from its start at every read, for its end: an OSC 52 reply of
/// 1 MiB (a big clipboard) arriving 256 bytes a read was scanned some 2 GB
/// over, seconds of pitter's one thread. Each byte is looked at about once
/// now; and an ST cut between two reads, or a BEL, still ends it.
#[test]
fn a_long_reply_cut_into_many_reads_is_scanned_once() {
    let mut reply = b"\x1b]52;c;".to_vec();
    reply.resize((1 << 20) - 64, b'A');
    reply.extend_from_slice(b"\x1b\\");
    let mut d = Decoder::new();
    let mut out = Vec::new();
    let start = std::time::Instant::now();
    for piece in reply.chunks(256) {
        d.feed(piece, &mut out);
    }
    let took = start.elapsed();
    assert_eq!(out, vec![Input::Reply(reply.clone())]);
    assert!(took < std::time::Duration::from_millis(1500), "{took:?}");
    // Its end cut anywhere: between ESC and \, after BEL, and with a typed
    // key after it.
    for end in [&b"\x1b\\"[..], b"\x07"] {
        let mut whole = b"\x1b]11;rgb:0000/0000/0000".to_vec();
        whole.extend_from_slice(end);
        for cut in 1..whole.len() {
            let (mut d, mut out) = (Decoder::new(), Vec::new());
            for piece in [&whole[..cut], &whole[cut..], b"x"] {
                for b in piece.chunks(3) {
                    d.feed(b, &mut out);
                }
            }
            assert_eq!(out.first(), Some(&Input::Reply(whole.clone())), "cut at {cut}");
            assert_eq!(out.len(), 2, "cut at {cut}: {out:?}");
        }
    }
}
