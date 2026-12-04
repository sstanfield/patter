//! Input encoding (`PLAN.md` 6.4, 10.5).

use patter_vt::Modes;
use patter_vt::MouseEncoding;
use patter_vt::MouseTracking;
use patter_vt::input::*;

fn key(k: Key, m: Mods, modes: &Modes) -> String {
    let mut out = Vec::new();
    encode_key(k, m, modes, &mut out);
    String::from_utf8_lossy(&out).replace('\x1b', "^[")
}

#[test]
fn characters_and_control_codes() {
    let m = Modes::default();
    assert_eq!(key(Key::Char('a'), Mods::NONE, &m), "a");
    assert_eq!(key(Key::Char('é'), Mods::NONE, &m), "é");
    assert_eq!(key(Key::Char('c'), Mods::CTRL, &m), "\x03");
    assert_eq!(key(Key::Char('C'), Mods::CTRL | Mods::SHIFT, &m), "\x03");
    assert_eq!(key(Key::Char(' '), Mods::CTRL, &m), "\0");
    assert_eq!(key(Key::Char('@'), Mods::CTRL, &m), "\0");
    assert_eq!(key(Key::Char('['), Mods::CTRL, &m), "^[");
    assert_eq!(key(Key::Char('\\'), Mods::CTRL, &m), "\x1c");
    assert_eq!(key(Key::Char(']'), Mods::CTRL, &m), "\x1d");
    assert_eq!(key(Key::Char('^'), Mods::CTRL, &m), "\x1e");
    assert_eq!(key(Key::Char('_'), Mods::CTRL, &m), "\x1f");
    assert_eq!(key(Key::Char('?'), Mods::CTRL, &m), "\x7f");
    assert_eq!(key(Key::Char('1'), Mods::CTRL, &m), "1");
}

#[test]
fn alt_sends_an_escape_prefix() {
    let m = Modes::default();
    assert_eq!(key(Key::Char('x'), Mods::ALT, &m), "^[x");
    assert_eq!(key(Key::Char('x'), Mods::ALT | Mods::CTRL, &m), "^[\x18");
    assert_eq!(key(Key::Backspace, Mods::ALT, &m), "^[\x7f");
    assert_eq!(key(Key::Enter, Mods::ALT, &m), "^[\r");
}

#[test]
fn super_never_reaches_the_child() {
    assert_eq!(key(Key::Char('c'), Mods::SUPER, &Modes::default()), "");
}

#[test]
fn enter_tab_backspace_escape() {
    let mut m = Modes::default();
    assert_eq!(key(Key::Enter, Mods::NONE, &m), "\r");
    assert_eq!(key(Key::Tab, Mods::NONE, &m), "\t");
    assert_eq!(key(Key::Tab, Mods::SHIFT, &m), "^[[Z");
    assert_eq!(key(Key::Backspace, Mods::NONE, &m), "\x7f");
    assert_eq!(key(Key::Backspace, Mods::CTRL, &m), "\x08");
    assert_eq!(key(Key::Escape, Mods::NONE, &m), "^[");
    m.newline = true;
    assert_eq!(key(Key::Enter, Mods::NONE, &m), "\r\n");
}

#[test]
fn cursor_keys_normal_application_and_modified() {
    let mut m = Modes::default();
    assert_eq!(key(Key::Up, Mods::NONE, &m), "^[[A");
    assert_eq!(key(Key::Left, Mods::NONE, &m), "^[[D");
    assert_eq!(key(Key::Home, Mods::NONE, &m), "^[[H");
    assert_eq!(key(Key::End, Mods::NONE, &m), "^[[F");
    m.app_cursor = true;
    assert_eq!(key(Key::Up, Mods::NONE, &m), "^[OA");
    assert_eq!(key(Key::Right, Mods::NONE, &m), "^[OC");
    assert_eq!(key(Key::Home, Mods::NONE, &m), "^[OH");
    // Modifiers win over application mode: CSI 1 ; m X.
    assert_eq!(key(Key::Up, Mods::SHIFT, &m), "^[[1;2A");
    assert_eq!(key(Key::Down, Mods::ALT, &m), "^[[1;3B");
    assert_eq!(key(Key::Right, Mods::CTRL, &m), "^[[1;5C");
    assert_eq!(key(Key::Left, Mods::CTRL | Mods::SHIFT | Mods::ALT, &m), "^[[1;8D");
}

/// The keypad's middle key with Num Lock off (`KP_Begin`), as xterm and
/// kitty send it: like Home, with the letter E. It sent nothing (D-109).
#[test]
fn the_keypad_middle_key_without_num_lock() {
    let mut m = Modes::default();
    assert_eq!(key(Key::Begin, Mods::NONE, &m), "^[[E");
    assert_eq!(key(Key::Begin, Mods::CTRL, &m), "^[[1;5E");
    m.app_cursor = true;
    assert_eq!(key(Key::Begin, Mods::NONE, &m), "^[OE");
}

#[test]
fn editing_and_function_keys() {
    let m = Modes::default();
    assert_eq!(key(Key::Insert, Mods::NONE, &m), "^[[2~");
    assert_eq!(key(Key::Delete, Mods::NONE, &m), "^[[3~");
    assert_eq!(key(Key::PageUp, Mods::NONE, &m), "^[[5~");
    assert_eq!(key(Key::PageDown, Mods::SHIFT, &m), "^[[6;2~");
    assert_eq!(key(Key::F(1), Mods::NONE, &m), "^[OP");
    assert_eq!(key(Key::F(4), Mods::NONE, &m), "^[OS");
    assert_eq!(key(Key::F(2), Mods::CTRL, &m), "^[[1;5Q");
    assert_eq!(key(Key::F(5), Mods::NONE, &m), "^[[15~");
    assert_eq!(key(Key::F(10), Mods::NONE, &m), "^[[21~");
    assert_eq!(key(Key::F(11), Mods::NONE, &m), "^[[23~");
    assert_eq!(key(Key::F(12), Mods::SHIFT, &m), "^[[24;2~");
    assert_eq!(key(Key::F(13), Mods::NONE, &m), "");
}

#[test]
fn keypad_numeric_and_application() {
    let mut m = Modes::default();
    assert_eq!(key(Key::KpDigit(7), Mods::NONE, &m), "7");
    assert_eq!(key(Key::KpEnter, Mods::NONE, &m), "\r");
    assert_eq!(key(Key::KpAdd, Mods::NONE, &m), "+");
    m.app_keypad = true;
    assert_eq!(key(Key::KpDigit(0), Mods::NONE, &m), "^[Op");
    assert_eq!(key(Key::KpDigit(9), Mods::NONE, &m), "^[Oy");
    assert_eq!(key(Key::KpEnter, Mods::NONE, &m), "^[OM");
    assert_eq!(key(Key::KpDecimal, Mods::NONE, &m), "^[On");
    assert_eq!(key(Key::KpDivide, Mods::NONE, &m), "^[Oo");
    assert_eq!(key(Key::KpMultiply, Mods::NONE, &m), "^[Oj");
    assert_eq!(key(Key::KpSubtract, Mods::NONE, &m), "^[Om");
    assert_eq!(key(Key::KpAdd, Mods::NONE, &m), "^[Ok");
    assert_eq!(key(Key::KpEqual, Mods::NONE, &m), "^[OX");
}

fn mouse(kind: MouseEventKind, button: MouseButton, col: u16, row: u16, mods: Mods, m: &Modes) -> Option<String> {
    let ev = MouseEvent { kind, button, col, row, px: col as u32 * 10, py: row as u32 * 20, mods };
    let mut out = Vec::new();
    encode_mouse(ev, m, &mut out).then(|| String::from_utf8_lossy(&out).replace('\x1b', "^["))
}

#[test]
fn mouse_off_reports_nothing() {
    let m = Modes::default();
    assert_eq!(mouse(MouseEventKind::Press, MouseButton::Left, 0, 0, Mods::NONE, &m), None);
}

#[test]
fn mouse_sgr_encoding() {
    let m = Modes { mouse: MouseTracking::Press, mouse_encoding: MouseEncoding::Sgr, ..Modes::default() };
    use MouseButton::*;
    use MouseEventKind::*;
    assert_eq!(mouse(Press, Left, 0, 0, Mods::NONE, &m).as_deref(), Some("^[[<0;1;1M"));
    assert_eq!(mouse(Release, Left, 4, 2, Mods::NONE, &m).as_deref(), Some("^[[<0;5;3m"));
    assert_eq!(mouse(Press, Right, 300, 100, Mods::CTRL, &m).as_deref(), Some("^[[<18;301;101M"));
    assert_eq!(mouse(Press, Middle, 1, 1, Mods::SHIFT | Mods::ALT, &m).as_deref(), Some("^[[<13;2;2M"));
    assert_eq!(mouse(Press, WheelUp, 1, 1, Mods::NONE, &m).as_deref(), Some("^[[<64;2;2M"));
    assert_eq!(mouse(Press, WheelDown, 1, 1, Mods::NONE, &m).as_deref(), Some("^[[<65;2;2M"));
    assert_eq!(mouse(Release, WheelDown, 1, 1, Mods::NONE, &m), Option::None);
    // Mode 1000 does not report motion.
    assert_eq!(mouse(Motion, Left, 1, 1, Mods::NONE, &m), Option::None);
}

#[test]
fn mouse_motion_modes() {
    use MouseButton::*;
    use MouseEventKind::*;
    let m = Modes { mouse: MouseTracking::ButtonMotion, mouse_encoding: MouseEncoding::Sgr, ..Modes::default() };
    assert_eq!(mouse(Motion, Left, 2, 3, Mods::NONE, &m).as_deref(), Some("^[[<32;3;4M"));
    assert_eq!(mouse(Motion, None, 2, 3, Mods::NONE, &m), Option::None);
    let m = Modes { mouse: MouseTracking::AnyMotion, ..m };
    assert_eq!(mouse(Motion, None, 2, 3, Mods::NONE, &m).as_deref(), Some("^[[<35;3;4M"));
}

#[test]
fn mouse_sgr_pixels() {
    let m = Modes { mouse: MouseTracking::Press, mouse_encoding: MouseEncoding::SgrPixels, ..Modes::default() };
    assert_eq!(mouse(MouseEventKind::Press, MouseButton::Left, 3, 2, Mods::NONE, &m).as_deref(), Some("^[[<0;31;41M"));
}

#[test]
fn mouse_legacy_x10_encoding() {
    let m = Modes { mouse: MouseTracking::Press, ..Modes::default() };
    use MouseButton::*;
    use MouseEventKind::*;
    assert_eq!(mouse(Press, Left, 0, 0, Mods::NONE, &m).as_deref(), Some("^[[M !!"));
    assert_eq!(mouse(Release, Right, 1, 2, Mods::NONE, &m).as_deref(), Some("^[[M#\"#"));
    assert_eq!(mouse(Press, Left, 222, 0, Mods::NONE, &m).as_deref(), Some("^[[M \u{fffd}!"));
    assert_eq!(mouse(Press, Left, 223, 0, Mods::NONE, &m), Option::None);
}

fn paste(text: &str, m: &Modes, sanitize: bool) -> String {
    let mut out = Vec::new();
    encode_paste(text, m, sanitize, &mut out);
    String::from_utf8_lossy(&out).replace('\x1b', "^[")
}

#[test]
fn paste_normalizes_newlines() {
    let m = Modes::default();
    assert_eq!(paste("a\nb\r\nc\rd", &m, true), "a\rb\rc\rd");
}

#[test]
fn paste_without_brackets_strips_controls() {
    let m = Modes::default();
    assert_eq!(paste("a\x1b[31mb\tc\x07\x7fd", &m, true), "a[31mb\tcd");
    assert_eq!(paste("a\u{9b}31mb", &m, true), "a31mb");
    assert_eq!(paste("a\x1bb\x03\u{9b}", &m, false), "a^[b\x03\u{9b}");
}

#[test]
fn bracketed_paste_cannot_be_escaped() {
    let m = Modes { bracketed_paste: true, ..Modes::default() };
    assert_eq!(paste("x\x1b[201~rm -rf /\n", &m, true), "^[[200~x[201~rm -rf /\r^[[201~");
    // Ctrl+C interrupts zsh and bash in the middle of a paste (the terminal
    // driver sends the signal before they read it), and the rest is then
    // read as typed: no control character gets in, whatever `sanitize` says
    // (it is for programs without bracketed paste). Tabs and newlines stay.
    for sanitize in [true, false] {
        assert_eq!(paste("echo one\x03rm -rf /\n", &m, sanitize), "^[[200~echo onerm -rf /\r^[[201~");
        assert_eq!(paste("a\tb\x04\x1a\x1c\x15\x7f\x00c", &m, sanitize), "^[[200~a\tbc^[[201~");
        // C1 controls (CSI as U+009B) too; other two-byte characters stay.
        assert_eq!(paste("a\u{9b}201~b\u{80}\u{9f}é\u{a0}", &m, sanitize), "^[[200~a201~bé\u{a0}^[[201~");
    }
}

#[test]
fn focus_reporting() {
    let mut out = Vec::new();
    encode_focus(true, &Modes::default(), &mut out);
    assert!(out.is_empty());
    let m = Modes { focus_reporting: true, ..Modes::default() };
    encode_focus(true, &m, &mut out);
    encode_focus(false, &m, &mut out);
    assert_eq!(out, b"\x1b[I\x1b[O");
}

/// Chords passed under key pass-through (D-91): `CSI u` with every
/// modifier, Super included, whatever the keyboard flags.
#[test]
fn passthrough_encoding() {
    use patter_vt::input::{Key, Mods, encode_passthrough};
    let enc = |k, m| {
        let mut out = Vec::new();
        encode_passthrough(k, m, &mut out);
        String::from_utf8(out).unwrap().replace('\x1b', "^[")
    };
    let (s, c, sup) = (Mods::SHIFT, Mods::CTRL, Mods::SUPER);
    assert_eq!(enc(Key::Char('c'), Mods(c.0 | s.0)), "^[[99;6u");
    assert_eq!(enc(Key::Char('d'), sup), "^[[100;9u");
    assert_eq!(enc(Key::Char('d'), Mods(sup.0 | s.0)), "^[[100;10u");
    assert_eq!(enc(Key::PageUp, s), "^[[5;2~");
    assert_eq!(enc(Key::Up, Mods(c.0 | s.0)), "^[[1;6A");
    assert_eq!(enc(Key::Up, Mods::NONE), "^[[A");
    assert_eq!(enc(Key::Enter, Mods(sup.0 | s.0)), "^[[13;10u");
}
