//! Which key presses are repeats, on X11 (review of the copy). The copy
//! asks the server for detectable auto-repeat (a held key sends presses
//! and one release at the end) and calls a press a repeat when it has
//! seen a press of that key and no release since (`repeated_keycodes`).
//!
//! X sends a key's release to the window that has the focus when the key
//! goes up. A key that is down when the window loses the focus (a dialog
//! or another window comes up under the finger; the key that asked for
//! it) is released somewhere else, the window never hears of it, and its
//! table keeps the key as held for good: the next press of it, minutes
//! later, is told as a repeat. patter passes that on (`mq.rs`), and under
//! the kitty keyboard protocol reports a repeat with no press before it.
//! patter's own `mq.rs` forgets its modifiers on a focus change for the
//! same reason; GLFW and SDL forget every key.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test repeat`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler, KeyCode, KeyMods};

const TITLE: &str = "patter-miniquad repeat test";

/// Every `window_focus_event`, in order.
static FOCUS: Mutex<Vec<bool>> = Mutex::new(Vec::new());
/// Every key press, in order: whether it was told as a repeat.
static PRESSES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Recorder;

impl EventHandler for Recorder {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn window_focus_event(&mut self, focused: bool) {
        FOCUS.lock().unwrap().push(focused);
    }
    fn key_down_event(&mut self, key: KeyCode, _mods: KeyMods, repeat: bool) {
        PRESSES.lock().unwrap().push(format!("{:?} {}", key, if repeat { "repeat" } else { "press" }));
    }
}

fn focus_becomes(want: bool) -> Result<(), String> {
    x11::wait_for(|| (FOCUS.lock().unwrap().last() == Some(&want)).then_some(()))
        .ok_or_else(|| format!("the focus never became {}: {:?}", want, FOCUS.lock().unwrap()))
}

fn presses(count: usize) -> Result<(), String> {
    x11::wait_for(|| (PRESSES.lock().unwrap().len() >= count).then_some(()))
        .ok_or_else(|| format!("fewer than {} presses heard: {:?}", count, PRESSES.lock().unwrap()))
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    // XK_a.
    let a = x.key_for(0x61).ok_or("the keyboard has no a")?;
    x.focus(window);
    focus_becomes(true)?;
    // The key goes down and is held: a press, then the server's repeats.
    x.press(window, a, 0);
    x.press(window, a, 0);
    presses(2)?;
    // The focus goes elsewhere with the key still down; the key goes up
    // there, and this window is not told.
    x.focus(0);
    focus_becomes(false)?;
    x.focus(window);
    focus_becomes(true)?;
    // Later the key is pressed again.
    x.press(window, a, 0);
    x.release(window, a, 0);
    presses(3)
}

#[test]
fn a_key_released_while_the_window_had_no_focus_is_not_held_for_ever() {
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
    assert_eq!(*PRESSES.lock().unwrap(), ["A press", "A repeat", "A press"]);
}
