//! A program asks the window for CLIPBOARD and is gone before the window
//! answers (review of the copy, X11): a paste tool with a timeout, a
//! clipboard manager that polls, a program that is closed while it
//! pastes. The answer is a property written to the asker's window, which
//! no longer exists: the server says `BadWindow`, and Xlib's own error
//! handler prints the error and ends the process. The copy installs no
//! handler of its own (its window's creation even puts Xlib's back). In
//! patter one is installed by `x11_primary.rs`, for the whole process,
//! when it can open its connection; the window should not depend on it.
//!
//! When this fails the test program is ended by Xlib ("X Error of failed
//! request: BadWindow"), so no test result is printed.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test clipboard_requestor_gone`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler};

const TITLE: &str = "patter-miniquad requestor test";
const TEXT: &str = "copied in the window";

static COPIED: AtomicBool = AtomicBool::new(false);
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Copier;

impl EventHandler for Copier {
    fn update(&mut self) {
        if !COPIED.swap(true, Ordering::SeqCst) {
            window::clipboard_set(TEXT);
        }
    }
    fn draw(&mut self) {}
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let (clipboard, utf8, place) = (x.atom("CLIPBOARD"), x.atom("UTF8_STRING"), x.atom("PATTER_TEST_PLACE"));
    x11::wait_for(|| (x.owner(clipboard) == window).then_some(())).ok_or("the window never owned CLIPBOARD")?;
    // Asks, and is gone: the server passes the request on and destroys
    // the window, in that order, before the owner can have answered.
    let gone = x.window();
    x.convert(clipboard, utf8, place, gone);
    x.destroy(gone);
    x.sync();
    // The owner is still there for the next one who asks.
    let me = x.window();
    x.convert(clipboard, utf8, place, me);
    x.sync();
    let answer = x.hear_notify(Duration::from_secs(5)).ok_or("no answer after a requestor that went away")?;
    let value = x.property(me, answer.property).map(|v| v.bytes);
    if value.as_deref() != Some(TEXT.as_bytes()) {
        return Err(format!("the next requestor got {:?}", value));
    }
    Ok(())
}

#[test]
fn a_requestor_that_went_away_does_not_end_the_process() {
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
    miniquad::start(conf, || Box::new(Copier));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}
