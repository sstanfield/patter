//! What the window tells its handler about the keyboard, on X11 (patter's:
//! tf-updates.md M-3). A second connection to the server does what a
//! window manager does; the handler's calls are recorded.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either; CI runs it under
//! Xvfb (`xvfb-run -a cargo test -p patter-miniquad --test input`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler};

const TITLE: &str = "patter-miniquad input test";

/// Every `window_focus_event`, in order.
static FOCUS: Mutex<Vec<bool>> = Mutex::new(Vec::new());
/// What the controller could not do, if anything.
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Recorder;

impl EventHandler for Recorder {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn window_focus_event(&mut self, focused: bool) {
        FOCUS.lock().unwrap().push(focused);
    }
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
    Ok(())
}

#[test]
fn the_window_tells_of_focus_and_not_of_keyboard_grabs() {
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
