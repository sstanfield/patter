//! What the window tells its handler about the keyboard, on X11 (patter's:
//! tf-updates.md M-3 and M-10). A second connection to the server does
//! what a window manager and a person at the keypad do; the handler's
//! calls are recorded.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either; CI runs it under
//! Xvfb (`xvfb-run -a cargo test -p patter-miniquad --test input`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, KeyCode, KeyMods, window};

const TITLE: &str = "patter-miniquad input test";

/// Every `window_focus_event`, in order.
static FOCUS: Mutex<Vec<bool>> = Mutex::new(Vec::new());
/// Every key and character event, in order, as text.
static KEYS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The wheel's motion told so far (x, y).
static WHEEL: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));
/// What the controller could not do, if anything.
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Recorder;

impl EventHandler for Recorder {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn window_focus_event(&mut self, focused: bool) {
        FOCUS.lock().unwrap().push(focused);
    }
    fn key_down_event(&mut self, key: KeyCode, _mods: KeyMods, _repeat: bool) {
        KEYS.lock().unwrap().push(format!("down {:?}", key));
    }
    fn key_up_event(&mut self, key: KeyCode, _mods: KeyMods) {
        KEYS.lock().unwrap().push(format!("up {:?}", key));
    }
    fn char_event(&mut self, character: char, _mods: KeyMods, _repeat: bool) {
        KEYS.lock().unwrap().push(format!("char {:?}", character));
    }
    fn mouse_wheel_event(&mut self, x: f32, y: f32) {
        let mut w = WHEEL.lock().unwrap();
        *w = (w.0 + x, w.1 + y);
    }
}

/// The wheel as every backend tells it: up and left are positive (towards
/// the start), as macOS's and Wayland's (`tests/wayland.rs`, `wheel`; the
/// review of 2026-12-04: Wayland's horizontal was the other way).
/// patter takes no horizontal motion yet.
fn wheel(x: &x11::X, window: x11::Window) -> Result<(), String> {
    let told = |want: (f32, f32)| {
        x11::wait_for(|| (*WHEEL.lock().unwrap() == want).then_some(()))
            .ok_or_else(|| format!("the wheel: told {:?}, expected {want:?}", *WHEEL.lock().unwrap()))
    };
    x.click(window, 4);
    told((0.0, 1.0))?;
    x.click(window, 5);
    x.click(window, 5);
    told((0.0, -1.0))?;
    x.click(window, 7);
    x.click(window, 7);
    told((-2.0, -1.0))?;
    x.click(window, 6);
    told((-1.0, -1.0))
}

/// Types the key and waits until the handler has heard `events` more
/// events; gives them.
fn typed(x: &x11::X, window: x11::Window, keycode: u32, state: u32, events: usize) -> Result<Vec<String>, String> {
    let before = KEYS.lock().unwrap().len();
    x.type_key(window, keycode, state);
    x11::wait_for(|| (KEYS.lock().unwrap().len() >= before + events).then_some(()))
        .ok_or_else(|| format!("fewer than {} events for the key: {:?}", events, &KEYS.lock().unwrap()[before..]))?;
    Ok(KEYS.lock().unwrap()[before..].to_vec())
}

/// The keypad: a key is named by what it does with the locks as they are.
fn keypad(x: &x11::X, window: x11::Window) -> Result<(), String> {
    // XK_KP_Home (the 7 key) and XK_KP_Delete (the decimal key).
    let seven = x.key_for(0xff95).ok_or("the keyboard has no keypad 7")?;
    let decimal = x.key_for(0xff9f).ok_or("the keyboard has no keypad decimal")?;
    let expect = |got: Vec<String>, want: &[&str]| {
        if got == want { Ok(()) } else { Err(format!("the keypad: got {:?}, expected {:?}", got, want)) }
    };
    // Num Lock off: Home and Delete, and no character.
    expect(typed(x, window, seven, 0, 2)?, &["down Home", "up Home"])?;
    expect(typed(x, window, decimal, 0, 2)?, &["down Delete", "up Delete"])?;
    // Num Lock on: the keypad's keys, and they type (X11: the character
    // comes before its key).
    expect(typed(x, window, seven, x11::NUM_LOCK, 3)?, &["char '7'", "down Kp7", "up Kp7"])?;
    expect(typed(x, window, decimal, x11::NUM_LOCK, 3)?, &["char '.'", "down KpDecimal", "up KpDecimal"])?;
    // (What Shift does to the keypad is the keyboard map's choice, and
    // maps differ: not tested. The key follows what the map gives.)
    Ok(())
}

/// Waits until the last focus event is `want`.
fn focus_becomes(want: bool) -> Result<(), String> {
    x11::wait_for(|| (FOCUS.lock().unwrap().last() == Some(&want)).then_some(()))
        .ok_or_else(|| format!("the focus never became {want}: {:?}", FOCUS.lock().unwrap()))
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    x.focus(window);
    focus_becomes(true)?;
    // A window manager's key chord: the keyboard is grabbed and let go.
    // The server sends the window FocusOut and FocusIn for it.
    if !x.grab_and_release() {
        return Err(String::from("the keyboard grab was refused"));
    }
    x.focus(0);
    focus_becomes(false)?;
    x.focus(window);
    focus_becomes(true)?;
    keypad(&x, window)?;
    wheel(&x, window)
}

#[test]
fn the_window_tells_of_focus_and_of_what_keypad_keys_do() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        *PROBLEM.lock().unwrap() = control().err();
        window::order_quit();
    });
    let conf = Conf {
        window_title: String::from(TITLE),
        window_width: 200,
        window_height: 100,
        platform: Platform { blocking_event_loop: true, linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Recorder));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
    // Given, taken, given: three changes. The grab in between made none
    // (upstream passed its FocusOut and FocusIn on: five events), and no
    // value comes twice in a row.
    assert_eq!(*FOCUS.lock().unwrap(), [true, false, true]);
}
