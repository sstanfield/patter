//! Input encoding: keys, mouse, paste and focus events to the bytes the
//! child expects, depending on the terminal's modes.
//!
//! Keys follow the legacy xterm encoding as st's `config.def.h` key table
//! does it. The kitty keyboard protocol comes later (`PLAN.md` M9).

use alloc::vec::Vec;

use crate::modes::{Modes, MouseEncoding, MouseTracking};

/// A key, independent of any windowing library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A character key, already shifted by the platform (`Shift+a` is `'A'`).
    Char(char),
    /// Return.
    Enter,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Escape.
    Escape,
    /// Arrow up.
    Up,
    /// Arrow down.
    Down,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Insert.
    Insert,
    /// Delete (forward).
    Delete,
    /// F1 to F12 (others produce nothing).
    F(u8),
    /// Keypad digit 0 to 9.
    KpDigit(u8),
    /// Keypad `.`.
    KpDecimal,
    /// Keypad `/`.
    KpDivide,
    /// Keypad `*`.
    KpMultiply,
    /// Keypad `-`.
    KpSubtract,
    /// Keypad `+`.
    KpAdd,
    /// Keypad Enter.
    KpEnter,
    /// Keypad `=`.
    KpEqual,
}

/// Modifier keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Mods(pub u8);

impl Mods {
    /// No modifiers.
    pub const NONE: Mods = Mods(0);
    /// Shift.
    pub const SHIFT: Mods = Mods(1);
    /// Alt (Option on macOS when configured as Alt), sent as an ESC prefix.
    pub const ALT: Mods = Mods(2);
    /// Control.
    pub const CTRL: Mods = Mods(4);
    /// Super / Cmd: never sent to the child.
    pub const SUPER: Mods = Mods(8);

    /// True if all modifiers in `m` are held.
    pub const fn has(self, m: Mods) -> bool {
        self.0 & m.0 == m.0
    }

    /// Union.
    pub const fn with(self, m: Mods) -> Mods {
        Mods(self.0 | m.0)
    }

    /// The xterm modifier parameter (1 + shift + 2·alt + 4·ctrl), or `None`
    /// when no modifier that xterm encodes is held.
    fn xterm_param(self) -> Option<u8> {
        let v = self.0 & 7;
        (v != 0).then_some(1 + v)
    }
}

impl core::ops::BitOr for Mods {
    type Output = Mods;
    fn bitor(self, rhs: Mods) -> Mods {
        self.with(rhs)
    }
}

fn push_num(out: &mut Vec<u8>, mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&buf[i..]);
}

/// `CSI 1 ; m <final>` with modifiers, else `SS3 <final>` (application mode)
/// or `CSI <final>`.
fn cursor_like(out: &mut Vec<u8>, final_byte: u8, mods: Mods, app: bool) {
    match mods.xterm_param() {
        Some(m) => {
            out.extend_from_slice(b"\x1b[1;");
            push_num(out, m as u32);
            out.push(final_byte);
        }
        None if app => out.extend_from_slice(&[0x1b, b'O', final_byte]),
        None => out.extend_from_slice(&[0x1b, b'[', final_byte]),
    }
}

/// `CSI n ~` or `CSI n ; m ~`.
fn tilde(out: &mut Vec<u8>, n: u32, mods: Mods) {
    out.extend_from_slice(b"\x1b[");
    push_num(out, n);
    if let Some(m) = mods.xterm_param() {
        out.push(b';');
        push_num(out, m as u32);
    }
    out.push(b'~');
}

/// Encodes a key press. Appends nothing for keys that send nothing
/// (Super combinations, F13 and above).
pub fn encode_key(key: Key, mods: Mods, modes: &Modes, out: &mut Vec<u8>) {
    if mods.has(Mods::SUPER) {
        return;
    }
    let alt = mods.has(Mods::ALT);
    let ctrl = mods.has(Mods::CTRL);
    let esc_prefix = |out: &mut Vec<u8>| {
        if alt {
            out.push(0x1b);
        }
    };
    match key {
        Key::Char(c) => {
            esc_prefix(out);
            if ctrl {
                if let Some(b) = ctrl_byte(c) {
                    out.push(b);
                    return;
                }
            }
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        Key::Enter => {
            esc_prefix(out);
            out.extend_from_slice(if modes.newline { b"\r\n" } else { b"\r" });
        }
        Key::Tab => {
            if mods.has(Mods::SHIFT) {
                out.extend_from_slice(b"\x1b[Z");
            } else {
                esc_prefix(out);
                out.push(b'\t');
            }
        }
        Key::Backspace => {
            esc_prefix(out);
            out.push(if ctrl { 0x08 } else { 0x7f });
        }
        Key::Escape => {
            esc_prefix(out);
            out.push(0x1b);
        }
        Key::Up => cursor_like(out, b'A', mods, modes.app_cursor),
        Key::Down => cursor_like(out, b'B', mods, modes.app_cursor),
        Key::Right => cursor_like(out, b'C', mods, modes.app_cursor),
        Key::Left => cursor_like(out, b'D', mods, modes.app_cursor),
        Key::Home => cursor_like(out, b'H', mods, modes.app_cursor),
        Key::End => cursor_like(out, b'F', mods, modes.app_cursor),
        Key::Insert => tilde(out, 2, mods),
        Key::Delete => tilde(out, 3, mods),
        Key::PageUp => tilde(out, 5, mods),
        Key::PageDown => tilde(out, 6, mods),
        Key::F(n @ 1..=4) => cursor_like(out, b'P' + (n - 1), mods, true),
        Key::F(n @ 5..=12) => {
            const CODES: [u32; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
            tilde(out, CODES[n as usize - 5], mods)
        }
        Key::F(_) => {}
        k => keypad(k, mods, modes, out),
    }
}

fn keypad(key: Key, mods: Mods, modes: &Modes, out: &mut Vec<u8>) {
    let (app_final, ch) = match key {
        Key::KpDigit(d) if d <= 9 => (b'p' + d, b'0' + d),
        Key::KpDecimal => (b'n', b'.'),
        Key::KpDivide => (b'o', b'/'),
        Key::KpMultiply => (b'j', b'*'),
        Key::KpSubtract => (b'm', b'-'),
        Key::KpAdd => (b'k', b'+'),
        Key::KpEnter => (b'M', b'\r'),
        Key::KpEqual => (b'X', b'='),
        _ => return,
    };
    if modes.app_keypad {
        match mods.xterm_param() {
            Some(m) => {
                out.extend_from_slice(b"\x1b[1;");
                push_num(out, m as u32);
                out.push(app_final);
            }
            None => out.extend_from_slice(&[0x1b, b'O', app_final]),
        }
    } else {
        if mods.has(Mods::ALT) {
            out.push(0x1b);
        }
        if key == Key::KpEnter && modes.newline {
            out.extend_from_slice(b"\r\n");
        } else {
            out.push(ch);
        }
    }
}

/// The C0 byte for Ctrl + `c`, as xterm and st map it.
fn ctrl_byte(c: char) -> Option<u8> {
    Some(match c {
        'a'..='z' => c as u8 - b'a' + 1,
        'A'..='Z' => c as u8 - b'A' + 1,
        '@' | ' ' | '2' | '`' => 0,
        '[' | '3' | '{' => 0x1b,
        '\\' | '4' | '|' => 0x1c,
        ']' | '5' | '}' => 0x1d,
        '^' | '6' | '~' => 0x1e,
        '_' | '7' | '/' | '-' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Left.
    Left,
    /// Middle.
    Middle,
    /// Right.
    Right,
    /// Wheel up (one notch).
    WheelUp,
    /// Wheel down.
    WheelDown,
    /// Wheel left.
    WheelLeft,
    /// Wheel right.
    WheelRight,
    /// No button (motion only).
    None,
}

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseEventKind {
    /// A button went down (or a wheel notch).
    Press,
    /// A button went up.
    Release,
    /// The pointer moved (`button` is the one held, or `None`).
    Motion,
}

/// A mouse event in grid coordinates (0-based) and pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MouseEvent {
    /// What happened.
    pub kind: MouseEventKind,
    /// Which button.
    pub button: MouseButton,
    /// Column.
    pub col: u16,
    /// Row.
    pub row: u16,
    /// Pixel x inside the grid (for mode 1016).
    pub px: u32,
    /// Pixel y inside the grid.
    pub py: u32,
    /// Modifiers held.
    pub mods: Mods,
}

/// Encodes a mouse event if the application asked for it. Returns false if
/// the event is not reported (the front end may then use it itself, e.g. for
/// selection or scrollback).
pub fn encode_mouse(ev: MouseEvent, modes: &Modes, out: &mut Vec<u8>) -> bool {
    let wanted = match (modes.mouse, ev.kind) {
        (MouseTracking::None, _) => false,
        (_, MouseEventKind::Press | MouseEventKind::Release) => true,
        (MouseTracking::Press, MouseEventKind::Motion) => false,
        (MouseTracking::ButtonMotion, MouseEventKind::Motion) => ev.button != MouseButton::None,
        (MouseTracking::AnyMotion, MouseEventKind::Motion) => true,
    };
    let is_wheel = matches!(
        ev.button,
        MouseButton::WheelUp | MouseButton::WheelDown | MouseButton::WheelLeft | MouseButton::WheelRight
    );
    if !wanted || (is_wheel && ev.kind == MouseEventKind::Release) {
        return false;
    }
    let mut code: u32 = match ev.button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::None => 3,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
        MouseButton::WheelLeft => 66,
        MouseButton::WheelRight => 67,
    };
    if ev.kind == MouseEventKind::Motion {
        code += 32;
    }
    if ev.mods.has(Mods::SHIFT) {
        code += 4;
    }
    if ev.mods.has(Mods::ALT) {
        code += 8;
    }
    if ev.mods.has(Mods::CTRL) {
        code += 16;
    }
    match modes.mouse_encoding {
        MouseEncoding::Sgr | MouseEncoding::SgrPixels => {
            let (x, y) = if modes.mouse_encoding == MouseEncoding::Sgr {
                (ev.col as u32 + 1, ev.row as u32 + 1)
            } else {
                (ev.px + 1, ev.py + 1)
            };
            out.extend_from_slice(b"\x1b[<");
            push_num(out, code);
            out.push(b';');
            push_num(out, x);
            out.push(b';');
            push_num(out, y);
            out.push(if ev.kind == MouseEventKind::Release { b'm' } else { b'M' });
        }
        MouseEncoding::X10 => {
            // Legacy: releases do not say which button; coordinates up to 223.
            if ev.kind == MouseEventKind::Release {
                code = (code & !3) | 3;
            }
            let (x, y) = (ev.col as u32 + 1, ev.row as u32 + 1);
            if x > 223 || y > 223 {
                return false;
            }
            out.extend_from_slice(b"\x1b[M");
            out.push((32 + code) as u8);
            out.push((32 + x) as u8);
            out.push((32 + y) as u8);
        }
    }
    true
}

/// Encodes pasted text. Newlines become CR. With bracketed paste (2004) the
/// text is wrapped in `ESC[200~ … ESC[201~` and every ESC inside is removed,
/// so pasted content cannot end the bracket early. Without it, and with
/// `sanitize`, C0 controls other than HT, CR and LF (and DEL) are removed.
pub fn encode_paste(text: &str, modes: &Modes, sanitize: bool, out: &mut Vec<u8>) {
    if modes.bracketed_paste {
        out.extend_from_slice(b"\x1b[200~");
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        match b {
            b'\r' => {
                out.push(b'\r');
                if bytes.get(i) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => out.push(b'\r'),
            0x1b if modes.bracketed_paste => {}
            b'\t' => out.push(b),
            0x00..=0x1f | 0x7f if sanitize && !modes.bracketed_paste => {}
            _ => out.push(b),
        }
    }
    if modes.bracketed_paste {
        out.extend_from_slice(b"\x1b[201~");
    }
}

/// Encodes a focus change if focus reporting (1004) is on.
pub fn encode_focus(focused: bool, modes: &Modes, out: &mut Vec<u8>) {
    if modes.focus_reporting {
        out.extend_from_slice(if focused { b"\x1b[I" } else { b"\x1b[O" });
    }
}
