//! The window as the owner of CLIPBOARD, asked by another program (review
//! of the copy, X11).
//!
//! ICCCM 2.6.2: "TARGETS: the owner should return a list of atoms that
//! represent the targets for which an attempt to convert the current
//! selection will (hopefully) succeed", and it is one of the targets
//! every owner is required to support. Programs ask for it first to learn
//! what a paste can be; the copy refuses everything but `UTF8_STRING`.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test clipboard_owner`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler};

const TITLE: &str = "patter-miniquad clipboard owner test";
const TEXT: &str = "copied in the window: ünïcödé 中文";
/// X's predefined atom `ATOM`.
const XA_ATOM: x11::Atom = 4;

static COPIED: AtomicBool = AtomicBool::new(false);
/// What went wrong, if anything.
static PROBLEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Copier;

impl EventHandler for Copier {
    fn update(&mut self) {
        // On the event loop's thread, as a copy in the window is.
        if !COPIED.swap(true, Ordering::SeqCst) {
            window::clipboard_set(TEXT);
        }
    }
    fn draw(&mut self) {}
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let (clipboard, utf8, targets) = (x.atom("CLIPBOARD"), x.atom("UTF8_STRING"), x.atom("TARGETS"));
    let place = x.atom("PATTER_TEST_PLACE");
    x11::wait_for(|| (x.owner(clipboard) == window).then_some(())).ok_or("the window never owned CLIPBOARD")?;
    let me = x.window();
    let limit = Duration::from_secs(5);

    // The text itself: asked for as UTF8_STRING, given as it.
    x.convert(clipboard, utf8, place, me);
    x.sync();
    let answer = x.hear_notify(limit).ok_or("no answer to a request for UTF8_STRING")?;
    let value = x.property(me, answer.property);
    if answer.property != place
        || value.as_ref().map(|v| (v.kind, v.format, v.bytes.as_slice())) != Some((utf8, 8, TEXT.as_bytes()))
    {
        return Err(format!("UTF8_STRING: answer {:?}, value {:?}", answer, value));
    }

    // What it can be given as: a list of atoms with UTF8_STRING in it.
    x.convert(clipboard, targets, place, me);
    x.sync();
    let answer = x.hear_notify(limit).ok_or("no answer to a request for TARGETS")?;
    if answer.property == 0 {
        return Err(String::from("a request for TARGETS was refused (ICCCM 2.6.2: every owner supports it)"));
    }
    let value = x.property(me, answer.property).ok_or("TARGETS: the answer names a property that is not there")?;
    if value.kind != XA_ATOM || value.format != 32 || !value.longs().contains(&utf8) {
        return Err(format!("TARGETS: not a list of atoms with UTF8_STRING ({}) in it: {:?}", utf8, value));
    }
    Ok(())
}

#[test]
fn another_program_learns_what_the_clipboard_can_be_given_as() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        let problem = control().err();
        PROBLEMS.lock().unwrap().extend(problem);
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
    assert_eq!(*PROBLEMS.lock().unwrap(), Vec::<String>::new());
}
