//! The window owns a CLIPBOARD bigger than one X request can carry
//! (review of the copy, X11). A request is at most 256 KiB, or with the
//! BIG-REQUESTS extension what the server says (16 MiB on X.Org). ICCCM
//! 2.5: an owner sends a selection that is large for the largest request
//! with the INCR mechanism (2.7.2). `respond_to_clipboard_request` writes
//! any text with one `XChangeProperty`: the server refuses the request
//! (`BadLength`), and the copy tells the asker the text is there all the
//! same. With Xlib's own error handler the error ends the process; with
//! errors ignored, as in patter (`x11_primary.rs`), the other program
//! pastes nothing and is told it worked, and so is the window itself when
//! it reads its own clipboard back. patter copies whatever is selected,
//! and "select all" takes the scrollback (up to a million lines).
//!
//! What must hold: the asker is refused, or is given the text (whole, or
//! as INCR); it is never pointed at a property that is not there.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test clipboard_big`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

const TITLE: &str = "patter-miniquad big clipboard test";
/// More than X.Org's largest request (4 194 303 units of four bytes).
const SIZE: usize = 20 * 1024 * 1024;

static COPIED: AtomicBool = AtomicBool::new(false);
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Copier;

impl EventHandler for Copier {
    fn update(&mut self) {
        if !COPIED.swap(true, Ordering::SeqCst) {
            window::clipboard_set(&"x".repeat(SIZE));
        }
    }
    fn draw(&mut self) {}
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    // As in patter (`x11_primary.rs`): X errors do not end the process.
    x.ignore_errors();
    let (clipboard, utf8, place) = (x.atom("CLIPBOARD"), x.atom("UTF8_STRING"), x.atom("PATTER_TEST_PLACE"));
    x11::wait_for(|| (x.owner(clipboard) == window).then_some(())).ok_or("the window never owned CLIPBOARD")?;
    let me = x.window();
    x.convert(clipboard, utf8, place, me);
    x.sync();
    let answer = x.hear_notify(Duration::from_secs(20)).ok_or("no answer to a request for a big clipboard")?;
    if answer.property == 0 {
        return Ok(());
    }
    match x.property(me, answer.property) {
        Some(value) if value.kind == x.atom("INCR") || value.items == SIZE => Ok(()),
        Some(value) => Err(format!(
            "{} bytes were copied; the asker was given {} items of format {}",
            SIZE, value.items, value.format
        )),
        None => {
            Err(format!("{} bytes were copied; the asker was told they are in a property, and none is there", SIZE))
        }
    }
}

#[test]
fn a_clipboard_too_big_for_one_request_is_refused_or_sent_in_pieces() {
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
