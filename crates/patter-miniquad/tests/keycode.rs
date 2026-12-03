//! A key event with a key code the server's keyboard does not have
//! (review of the copy, X11). Key codes on the wire are 8 to 255 (X11
//! protocol, "Keyboards"); any client can send a window an event with
//! another one (`XSendEvent` does not look inside), and the window must
//! live through it: here it is a terminal with somebody's shells in it.
//!
//! `translate_key` asks the server for the key's keysyms on every key
//! event. For a code below the keyboard's first the server answers with an
//! error (`BadValue`): with Xlib's own error handler that ends the process,
//! and with a handler that ignores errors, as patter's `x11_primary.rs`
//! installs for the whole process, `XGetKeyboardMapping` returns null and
//! an `assert!` panics the event loop.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test keycode`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, KeyCode, KeyMods, window};

const TITLE: &str = "patter-miniquad keycode test";

/// Every key event, in order, as text.
static KEYS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// What the controller could not do, if anything.
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Recorder;

impl EventHandler for Recorder {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn key_down_event(&mut self, key: KeyCode, _mods: KeyMods, _repeat: bool) {
        KEYS.lock().unwrap().push(format!("down {:?}", key));
    }
    fn key_up_event(&mut self, key: KeyCode, _mods: KeyMods) {
        KEYS.lock().unwrap().push(format!("up {:?}", key));
    }
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    // As in patter (`x11_primary.rs`): X errors do not end the process.
    x.ignore_errors();
    // No keyboard has a key 3: the first key code is 8.
    x.type_key(window, 3, 0);
    // XK_a: a key every keyboard has, typed after it.
    let a = x.key_for(0x61).ok_or("the keyboard has no a")?;
    x.type_key(window, a, 0);
    x11::wait_for(|| KEYS.lock().unwrap().iter().any(|k| k == "up A").then_some(()))
        .ok_or_else(|| format!("the a typed after the odd key never arrived: {:?}", KEYS.lock().unwrap()))
}

#[test]
fn a_key_event_with_a_key_code_no_keyboard_has_is_survived() {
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
    let ran = std::panic::catch_unwind(|| miniquad::start(conf, || Box::new(Recorder)));
    assert!(ran.is_ok(), "the event loop panicked on a key event with key code 3");
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
    // The odd key is a key with no name (or nothing at all), and the a
    // after it is an a.
    let keys = KEYS.lock().unwrap();
    let named: Vec<&str> = keys.iter().map(String::as_str).filter(|k| !k.ends_with("Unknown")).collect();
    assert_eq!(named, ["down A", "up A"]);
}
