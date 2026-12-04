#![allow(dead_code)]

use std::sync::mpsc;

use crate::event::KeyCode;

pub(crate) struct NativeDisplayData {
    pub screen_width: i32,
    pub screen_height: i32,
    pub screen_position: (u32, u32),
    pub dpi_scale: f32,
    pub high_dpi: bool,
    pub quit_requested: bool,
    pub quit_ordered: bool,
    pub native_requests: mpsc::Sender<Request>,
    /// The backend's clipboard, until `set_display` moves it to its own
    /// lock: a read of the clipboard waits for another program, and must
    /// not hold this structure's lock while it does.
    pub clipboard: Option<Box<dyn Clipboard>>,
    pub blocking_event_loop: bool,
}

impl NativeDisplayData {
    pub fn new(
        screen_width: i32,
        screen_height: i32,
        native_requests: mpsc::Sender<Request>,
        clipboard: Box<dyn Clipboard>,
    ) -> NativeDisplayData {
        NativeDisplayData {
            screen_width,
            screen_height,
            screen_position: (0, 0),
            dpi_scale: 1.,
            high_dpi: false,
            quit_requested: false,
            quit_ordered: false,
            native_requests,
            clipboard: Some(clipboard),
            blocking_event_loop: false,
        }
    }
}

#[derive(Debug)]
pub(crate) enum Request {
    ShowMouse(bool),
    SetMouseCursor(crate::CursorIcon),
    SetWindowSize {
        new_width: u32,
        new_height: u32,
    },
    SetWindowPosition {
        new_x: u32,
        new_y: u32,
    },
    SetFullscreen(bool),
    SetWindowTitle(String),
    /// Where the text cursor is (an input method's candidates go there),
    /// in the window's pixels.
    SetImeArea {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
    SetImeEnabled(bool),
}

pub trait Clipboard: Send + Sync {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, string: &str);
}

pub mod module;

pub mod linux_x11;

pub mod linux_wayland;

pub mod egl;

pub(crate) mod compose;

pub(crate) mod wake;

/// The keyboard focus as the application was last told: it hears of
/// changes only (`EventHandler::window_focus_event`).
#[derive(Default)]
pub(crate) struct Focus(Option<bool>);

impl Focus {
    /// The window system says the window has the focus (or not): the value
    /// to pass on, if it is news.
    pub(crate) fn set(&mut self, focused: bool) -> Option<bool> {
        if self.0 == Some(focused) {
            return None;
        }
        self.0 = Some(focused);
        Some(focused)
    }
}

/// A keypad key named by what it does at this moment (patter's:
/// tf-updates.md M-10). `key` is the key by its place (the backends look
/// that up without modifiers, so the digit keys are `Kp0` to `Kp9` and
/// `KpDecimal` always); `keysym` is what the key gives with the modifiers
/// and locks as they are (what Shift does to the keypad is the keyboard
/// map's choice). With Num Lock off that is `KP_Home`, `KP_Up` and the
/// rest, the key types nothing, and it is the navigation key: other programs' terminals send Home and the arrows
/// for it, and upstream said `Kp7` either way, so an application could not
/// tell a 7 from Home. The middle key is `KpBegin` then.
pub(crate) fn keypad_now(key: KeyCode, keysym: u32) -> KeyCode {
    let digit_key = matches!(
        key,
        KeyCode::Kp0
            | KeyCode::Kp1
            | KeyCode::Kp2
            | KeyCode::Kp3
            | KeyCode::Kp4
            | KeyCode::Kp5
            | KeyCode::Kp6
            | KeyCode::Kp7
            | KeyCode::Kp8
            | KeyCode::Kp9
            | KeyCode::KpDecimal
    );
    if !digit_key {
        return key;
    }
    // X11's keysymdef.h and xkbcommon-keysyms.h: XK_KP_Home to XK_KP_Delete.
    match keysym {
        0xff95 => KeyCode::Home,
        0xff96 => KeyCode::Left,
        0xff97 => KeyCode::Up,
        0xff98 => KeyCode::Right,
        0xff99 => KeyCode::Down,
        0xff9a => KeyCode::PageUp,
        0xff9b => KeyCode::PageDown,
        0xff9c => KeyCode::End,
        0xff9d => KeyCode::KpBegin,
        0xff9e => KeyCode::Insert,
        0xff9f => KeyCode::Delete,
        _ => key,
    }
}

#[cfg(test)]
mod keypad_tests {
    use super::keypad_now;
    use crate::event::KeyCode;

    #[test]
    fn a_keypad_key_is_what_it_does_now() {
        // Num Lock on: the keysym is the digit's (XK_KP_7 is 0xffb7,
        // XK_KP_Decimal 0xffae), and the key is the keypad's.
        assert_eq!(keypad_now(KeyCode::Kp7, 0xffb7), KeyCode::Kp7);
        assert_eq!(keypad_now(KeyCode::KpDecimal, 0xffae), KeyCode::KpDecimal);
        // Num Lock off: the navigation keys, as printed on the keypad.
        let off = [
            (KeyCode::Kp7, 0xff95, KeyCode::Home),
            (KeyCode::Kp4, 0xff96, KeyCode::Left),
            (KeyCode::Kp8, 0xff97, KeyCode::Up),
            (KeyCode::Kp6, 0xff98, KeyCode::Right),
            (KeyCode::Kp2, 0xff99, KeyCode::Down),
            (KeyCode::Kp9, 0xff9a, KeyCode::PageUp),
            (KeyCode::Kp3, 0xff9b, KeyCode::PageDown),
            (KeyCode::Kp1, 0xff9c, KeyCode::End),
            // (It was `Unknown`, and sent nothing.)
            (KeyCode::Kp5, 0xff9d, KeyCode::KpBegin),
            (KeyCode::Kp0, 0xff9e, KeyCode::Insert),
            (KeyCode::KpDecimal, 0xff9f, KeyCode::Delete),
        ];
        for (key, keysym, now) in off {
            assert_eq!(keypad_now(key, keysym), now, "{key:?} with keysym {keysym:#x}");
        }
        // The other keypad keys do the same either way, and a key that is
        // not the keypad's is never renamed.
        assert_eq!(keypad_now(KeyCode::KpEnter, 0xff8d), KeyCode::KpEnter);
        assert_eq!(keypad_now(KeyCode::KpAdd, 0xffab), KeyCode::KpAdd);
        assert_eq!(keypad_now(KeyCode::A, 0xff95), KeyCode::A);
        assert_eq!(keypad_now(KeyCode::Home, 0xff50), KeyCode::Home);
    }
}

#[cfg(test)]
mod focus_tests {
    use super::Focus;

    #[test]
    fn only_changes_of_focus_are_passed_on() {
        let mut f = Focus::default();
        // The first word is news, whichever it is.
        assert_eq!(f.set(false), Some(false));
        assert_eq!(f.set(false), None);
        assert_eq!(f.set(true), Some(true));
        assert_eq!(f.set(true), None);
        assert_eq!(f.set(false), Some(false));
        assert_eq!(Focus::default().set(true), Some(true));
    }
}

pub mod gl;
