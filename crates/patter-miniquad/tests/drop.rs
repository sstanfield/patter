//! Something is dragged onto the window (review of the copy, X11).
//! Upstream's window said it takes drops (`XdndAware`, version 5) and
//! answered `XdndPosition` with "yes, copy" for anything offered as
//! `UTF8_STRING`: selected text from a browser, a file from a file
//! manager. After the drop it fetched the data, read every file named in
//! it whole into memory, and never sent the `XdndFinished` the XDND
//! specification asks of a target, so the source waited for its timeout
//! with the drag still open. patter does nothing with a drop
//! (`files_dropped_event` was never its), so every drop onto it was taken,
//! lost and left unfinished; and any client could start one with three
//! messages.
//!
//! The reviewer's test played the source and expected `XdndFinished`
//! ("refusing the drop would be right too, for a window that does nothing
//! with one"). The fix took the other way: the copy no longer speaks XDND
//! at all, so this test now expects a window that does not say it takes
//! drops, and that stays silent when a source tries all the same.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test drop`).
#![cfg(target_os = "linux")]

mod x11;

use std::ffi::c_long;
use std::sync::Mutex;
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler};

const TITLE: &str = "patter-miniquad drop test";

static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

/// As patter: drops are not its business.
struct Nothing;

impl EventHandler for Nothing {
    fn update(&mut self) {}
    fn draw(&mut self) {}
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let atom = |name| x.atom(name);
    let (selection, utf8, copy) = (atom("XdndSelection"), atom("UTF8_STRING"), atom("XdndActionCopy"));
    if let Some(aware) = x.property(window, atom("XdndAware")) {
        return Err(format!("the window says it takes drops: XdndAware is {:?}", aware));
    }
    // A source that does not look and sends the protocol's messages all
    // the same (any client can): enter, position, drop.
    let me = x.window();
    if !x.own(selection, me) {
        return Err(String::from("could not own XdndSelection"));
    }
    x.message(window, atom("XdndEnter"), [me as c_long, 5 << 24, utf8 as c_long, 0, 0]);
    x.message(window, atom("XdndPosition"), [me as c_long, 0, (10 << 16) | 10, 0, copy as c_long]);
    x.message(window, atom("XdndDrop"), [me as c_long, 0, 0, 0, 0]);
    x.sync();
    // No status, and the data is never asked for.
    let limit = Duration::from_millis(700);
    if let Some(status) = x.hear_message(atom("XdndStatus"), limit) {
        return Err(format!("the window answered a drag's position: {:?}", status.data));
    }
    if x.hear_request(limit).is_some() {
        return Err(String::from("the window asked for the data of a drop"));
    }
    Ok(())
}

#[test]
fn the_window_takes_no_drops() {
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
