//! The window owns a CLIPBOARD bigger than one X request can carry. A
//! request is at most 256 KiB, or with the BIG-REQUESTS extension what the
//! server says (16 MiB on X.Org). ICCCM 2.5: an owner sends a selection
//! that is large for the largest request with the INCR mechanism (2.7.2).
//! patter copies whatever is selected, and "select all" takes the
//! scrollback (up to a million lines).
//!
//! The review of the copy found the text written with one
//! `XChangeProperty` the server refused, and the asker told it was there;
//! the fix then refused such a text. Now it is sent in pieces: the asker
//! gets it whole. A second asker that stops reading after the first piece
//! holds nothing up: the window sends to the other meanwhile.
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

/// Numbered lines, so that a piece lost, repeated or out of order shows.
fn text() -> String {
    let mut s = String::with_capacity(SIZE + 32);
    let mut n = 0;
    while s.len() < SIZE {
        s.push_str(&format!("line {n}, ünïcödé\n"));
        n += 1;
    }
    s
}

struct Copier;

impl EventHandler for Copier {
    fn update(&mut self) {
        if !COPIED.swap(true, Ordering::SeqCst) {
            window::clipboard_set(&text());
        }
    }
    fn draw(&mut self) {}
}

/// Asks for CLIPBOARD as `UTF8_STRING` into `place` on `me`; the answer's
/// property, which must be of type INCR.
fn ask(x: &x11::X, me: x11::Window, place: x11::Atom) -> Result<(), String> {
    let (clipboard, utf8, incr) = (x.atom("CLIPBOARD"), x.atom("UTF8_STRING"), x.atom("INCR"));
    x.listen_to_properties(me, true);
    x.convert(clipboard, utf8, place, me);
    x.sync();
    let answer = x.hear_notify(Duration::from_secs(20)).ok_or("no answer to a request for a big clipboard")?;
    if answer.requestor != me {
        return Err(String::from("an answer for another window"));
    }
    if answer.property == 0 {
        return Err(format!("{SIZE} bytes were copied; the asker was refused"));
    }
    match x.property(me, place) {
        Some(value) if value.kind == incr => Ok(()),
        Some(value) => Err(format!("the asker was given {} items of format {}, not INCR", value.items, value.format)),
        None => Err(String::from("the asker was told the text is in a property, and none is there")),
    }
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    // As in patter (`x11_primary.rs`): X errors do not end the process.
    x.ignore_errors();
    let clipboard = x.atom("CLIPBOARD");
    x11::wait_for(|| (x.owner(clipboard) == window).then_some(())).ok_or("the window never owned CLIPBOARD")?;

    // One asker starts and stops after the first piece.
    let (stalled, stalled_place) = (x.window(), x.atom("PATTER_TEST_STALLED"));
    ask(&x, stalled, stalled_place)?;
    x.delete_property(stalled, stalled_place);
    x.hear_property(stalled, stalled_place, x11::NEW_VALUE, Duration::from_secs(10))
        .ok_or("no first piece for the asker that stops")?;

    // Another reads it all, piece by piece: each one deleted asks for the
    // next, and an empty one is the end.
    let (me, place) = (x.window(), x.atom("PATTER_TEST_PLACE"));
    ask(&x, me, place)?;
    x.delete_property(me, place);
    let mut got = Vec::new();
    let mut pieces = 0;
    loop {
        x.hear_property(me, place, x11::NEW_VALUE, Duration::from_secs(10))
            .ok_or_else(|| format!("no piece {} after {} bytes", pieces + 1, got.len()))?;
        let piece = x.property(me, place).ok_or("a piece announced and not there")?;
        x.delete_property(me, place);
        if piece.format != 8 || piece.kind != x.atom("UTF8_STRING") {
            return Err(format!("a piece of format {} and type {}", piece.format, piece.kind));
        }
        if piece.items == 0 {
            break;
        }
        pieces += 1;
        got.extend_from_slice(&piece.bytes);
        if got.len() > SIZE * 2 {
            return Err(String::from("more than was copied"));
        }
    }
    if pieces < 2 {
        return Err(format!("{pieces} piece(s)"));
    }
    if got != text().into_bytes() {
        return Err(format!("{} bytes arrived, not the {} copied (or not in order)", got.len(), text().len()));
    }
    Ok(())
}

#[test]
fn a_clipboard_too_big_for_one_request_is_sent_in_pieces() {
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
