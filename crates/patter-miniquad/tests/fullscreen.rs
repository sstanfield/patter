//! The window asks to be fullscreen, and to be a window again (review of
//! the copy). EWMH: a client asks the window manager with a
//! `_NET_WM_STATE` message to the root window, whose first value is 1 to
//! add a state and 0 to remove it, and whose second names the state.
//! Upstream's `set_fullscreen(false)` sent 1 with an atom it had interned
//! for the empty name, after hiding the window and showing it again with
//! that atom as its state: it could not leave fullscreen, and asked for
//! a state that does not exist.
//!
//! The test is the window manager (under Xvfb there is none): it hears
//! what is sent to the root window.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test fullscreen`).
#![cfg(target_os = "linux")]

mod x11;

use std::ffi::c_long;
use std::sync::Mutex;
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

const TITLE: &str = "patter-miniquad fullscreen test";

static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Nothing;

impl EventHandler for Nothing {
    fn update(&mut self) {}
    fn draw(&mut self) {}
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    x.ignore_errors();
    x.be_window_manager();
    let (state, fullscreen) = (x.atom("_NET_WM_STATE"), x.atom("_NET_WM_STATE_FULLSCREEN"));
    let limit = Duration::from_secs(5);
    // 1 adds the state, 0 removes it.
    for (on, action) in [(true, 1), (false, 0)] {
        window::set_fullscreen(on);
        let asked = x
            .hear_message(state, limit)
            .ok_or_else(|| format!("set_fullscreen({}): the window manager was asked nothing", on))?;
        if asked.window != window || asked.format != 32 || asked.data[..2] != [action, fullscreen as c_long] {
            return Err(format!(
                "set_fullscreen({}) asked the window manager for {:?} on {:#x}; expected [{}, {}] on {:#x}",
                on,
                &asked.data[..2],
                asked.window,
                action,
                fullscreen,
                window
            ));
        }
    }
    // And the window is still shown.
    x11::window_named(TITLE).map(|_| ()).ok_or_else(|| String::from("the window is no longer shown"))
}

#[test]
fn the_window_asks_for_fullscreen_and_to_leave_it() {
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
    miniquad::start(conf, || Box::new(Nothing));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}
