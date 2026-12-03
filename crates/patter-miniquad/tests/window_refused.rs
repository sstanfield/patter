//! A window the X server refuses to make. `XCreateWindow` returns the new
//! window's id before the server has seen the request, so its value says
//! nothing; the server's answer is an error that comes later. The copy
//! asserted that the id was not 0, which it never is: a refused window
//! went on to a context, a loop and a handler that drew into nothing,
//! and `try_start` said the window had run.
//!
//! A width of 0 is one thing the server refuses (`BadValue`: "width and
//! height must be nonzero"). The window cannot be made on GLX nor on
//! EGL: `try_start` says so and the handler is never made.
//!
//! One test in this file: a process opens (or here, fails to open) one
//! miniquad window. Skips without `DISPLAY`
//! (`xvfb-run -a cargo test -p patter-miniquad --test window_refused`).
#![cfg(target_os = "linux")]

use std::sync::atomic::{AtomicBool, Ordering};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

static MADE: AtomicBool = AtomicBool::new(false);

struct QuitAtOnce;

impl EventHandler for QuitAtOnce {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

#[test]
fn a_window_the_server_refuses_is_an_error() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let conf = Conf {
        window_title: String::from("patter-miniquad refused window test"),
        window_width: 0,
        window_height: 100,
        platform: Platform { linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    let ran = miniquad::try_start(conf, || {
        MADE.store(true, Ordering::SeqCst);
        Box::new(QuitAtOnce)
    });
    assert!(!MADE.load(Ordering::SeqCst), "the handler was made for a window that is not there");
    let Err(e) = ran else { panic!("a window 0 pixels wide was opened, says try_start") };
    assert!(e.0.contains("window"), "{e}");
}
