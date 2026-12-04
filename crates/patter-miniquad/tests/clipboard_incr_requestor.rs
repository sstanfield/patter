//! Review (2026-12-04, the application and the copy since their reviews):
//! the window sends a big CLIPBOARD in pieces (`clipboard::Sends`). To
//! hear the asker take each piece it calls `XSelectInput(requestor,
//! PropertyChangeMask)`, and when the transfer ends or is given up
//! `XSelectInput(requestor, NoEventMask)`. An event mask is per client and
//! window, and that call replaces this client's whole mask on the window.
//! The requestor is whatever window the asker names in its
//! `ConvertSelection`: it may name the window's own, or the root window.
//!
//! - The window's own: its mask becomes `PropertyChangeMask` at once (no
//!   more keys, buttons, exposures or focus), and `NoEventMask` five
//!   seconds later, when the transfer is given up (its pieces are never
//!   heard: the loop passes only other windows' property changes to
//!   `Sends`). The terminal is deaf for good.
//! - The root window: when the transfer is given up the root's
//!   `PropertyChangeMask` is taken away, and `Xft.dpi` (D-151's scale that
//!   follows `RESOURCE_MANAGER`) is no longer heard.
//!
//! Any program on the display can do it with one request, by mistake or
//! not. The window should listen to a requestor only when the window is
//! not one it listens to already (its own, the root), or add to its mask
//! rather than replace it.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test clipboard_incr_requestor`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, KeyMods, window};

const TITLE: &str = "patter-miniquad INCR requestor test";
/// More than X.Org's largest request (4 194 303 units of four bytes): sent
/// in pieces.
const SIZE: usize = 20 * 1024 * 1024;

static COPIED: AtomicBool = AtomicBool::new(false);
static CHARS: Mutex<String> = Mutex::new(String::new());
static RESIZES: Mutex<Vec<f32>> = Mutex::new(Vec::new());
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Copier;

impl EventHandler for Copier {
    fn update(&mut self) {
        if !COPIED.swap(true, Ordering::SeqCst) {
            window::clipboard_set(&"x".repeat(SIZE));
        }
    }
    fn draw(&mut self) {}
    fn char_event(&mut self, ch: char, _: KeyMods, _: bool) {
        CHARS.lock().unwrap().push(ch);
    }
    fn resize_event(&mut self, _: f32, _: f32) {
        RESIZES.lock().unwrap().push(window::dpi_scale());
    }
}

/// Types the key for `ch` into `window`; true if the window heard it.
fn typed(x: &x11::X, window: x11::Window, ch: char) -> Result<bool, String> {
    let key = x.key_for(ch as std::ffi::c_ulong).ok_or("no key for the letter")?;
    x.type_key(window, key, 0);
    Ok(x11::wait_for(|| CHARS.lock().unwrap().contains(ch).then_some(())).is_some())
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    x.ignore_errors();
    let (clipboard, utf8) = (x.atom("CLIPBOARD"), x.atom("UTF8_STRING"));
    x11::wait_for(|| (x.owner(clipboard) == window).then_some(())).ok_or("the window never owned CLIPBOARD")?;
    if !typed(&x, window, 'a')? {
        return Err(String::from("the window heard no key before anything was asked"));
    }
    let mut problems = Vec::new();

    // The root window as the requestor: nobody takes the pieces, and the
    // transfer is given up after five seconds.
    x.convert(clipboard, utf8, x.atom("PATTER_TEST_ROOT"), x.root());
    x.sync();
    std::thread::sleep(Duration::from_secs(7));
    // A turn of the window's loop, which sends what Xlib holds (the mask
    // the given-up transfer set is buffered until then).
    if !typed(&x, window, 'c')? {
        return Err(String::from("the window heard no key after a transfer to the root window"));
    }
    let (resources, string) = (x.atom("RESOURCE_MANAGER"), x.atom("STRING"));
    x.set_bytes(x.root(), resources, string, b"Xft.dpi:\t192\n");
    let heard = x11::wait_for(|| RESIZES.lock().unwrap().contains(&2.0).then_some(()));
    x.delete_property(x.root(), resources);
    if heard.is_none() {
        problems.push(String::from(
            "after a transfer to the root window was given up, a change of Xft.dpi was not heard \
             (the root's PropertyChangeMask was taken away)",
        ));
    }

    // The window's own as the requestor.
    x.convert(clipboard, utf8, x.atom("PATTER_TEST_SELF"), window);
    x.sync();
    std::thread::sleep(Duration::from_millis(500));
    if !typed(&x, window, 'b')? {
        problems.push(String::from(
            "after a request naming the window itself as the requestor, the window heard no key \
             (its event mask was replaced by PropertyChangeMask)",
        ));
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
}

#[test]
fn a_transfer_in_pieces_leaves_the_windows_own_event_masks_alone() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        *PROBLEM.lock().unwrap() = control().err();
        window::order_quit();
        // A quit can be lost while the window is busy (`wake_lost.rs`).
        window::schedule_update();
    });
    let conf = Conf {
        window_title: String::from(TITLE),
        window_width: 200,
        window_height: 100,
        high_dpi: true,
        platform: Platform { blocking_event_loop: true, linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Copier));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}
