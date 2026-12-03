//! What happens to the window's other events while it reads CLIPBOARD
//! (review of the copy, X11). `get_clipboard` runs its own loop of
//! `XNextEvent` until the owner's `SelectionNotify` comes, and throws away
//! every other event it meets: keys typed while the paste waits for its
//! owner, a key's release (the key then counts as held: its next press is
//! a "repeat"), a resize, the close button.
//!
//! And the event loop's turn counted the waiting events before it handled
//! the first (`XPending`, then that many `XNextEvent`): the events the
//! read took are no longer there, and the turn blocks in `XNextEvent` for
//! as many new events, where no wake from another thread reaches it. A
//! terminal then shows nothing new (not even the paste) until the pointer
//! moves.
//!
//! The test pastes with a key, as patter does from its key binding, with
//! two more key events already waiting behind it.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test clipboard_events`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, KeyCode, KeyMods, window};

const TITLE: &str = "patter-miniquad clipboard events test";
const TEXT: &str = "text of another program";

/// Every key event and the paste, in order, as text.
static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DRAWS: AtomicUsize = AtomicUsize::new(0);
/// While set, `draw` does not return: events pile up behind it.
static HOLD: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
static PROBLEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Paster;

impl EventHandler for Paster {
    fn update(&mut self) {}
    fn draw(&mut self) {
        DRAWS.fetch_add(1, Ordering::SeqCst);
        let since = Instant::now();
        while HOLD.load(Ordering::SeqCst) && since.elapsed() < Duration::from_secs(20) {
            HELD.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn key_down_event(&mut self, key: KeyCode, _mods: KeyMods, _repeat: bool) {
        HEARD.lock().unwrap().push(format!("down {:?}", key));
        if key == KeyCode::V {
            let got = window::clipboard_get();
            HEARD.lock().unwrap().push(format!("pasted {:?}", got));
        }
    }
    fn key_up_event(&mut self, key: KeyCode, _mods: KeyMods) {
        HEARD.lock().unwrap().push(format!("up {:?}", key));
    }
}

fn heard(what: &str) -> bool {
    HEARD.lock().unwrap().iter().any(|h| h == what)
}

/// Waits up to `limit` for `f`.
fn within(limit: Duration, f: impl Fn() -> bool) -> bool {
    let end = Instant::now() + limit;
    while !f() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let (clipboard, utf8) = (x.atom("CLIPBOARD"), x.atom("UTF8_STRING"));
    let me = x.window();
    if !x.own(clipboard, me) {
        return Err(String::from("could not own CLIPBOARD"));
    }
    // XK_v and XK_a.
    let v = x.key_for(0x76).ok_or("the keyboard has no v")?;
    let a = x.key_for(0x61).ok_or("the keyboard has no a")?;

    // While the loop is busy with a frame: the paste key, and an a typed
    // right after it. All three events wait when the loop next looks.
    HOLD.store(true, Ordering::SeqCst);
    window::schedule_update();
    if !within(Duration::from_secs(10), || HELD.load(Ordering::SeqCst)) {
        return Err(String::from("the loop never drew"));
    }
    x.press(window, v, 0);
    x.type_key(window, a, 0);
    HOLD.store(false, Ordering::SeqCst);

    // The other program answers the paste, as it should.
    let request = x.hear_request(Duration::from_secs(10)).ok_or("the window never asked for CLIPBOARD")?;
    x.set_bytes(request.requestor, request.property, utf8, TEXT.as_bytes());
    x.answer(&request, request.property);
    let pasted = format!("pasted {:?}", Some(TEXT));
    if !within(Duration::from_secs(10), || heard(&pasted)) {
        return Err(format!("the paste did not come: {:?}", HEARD.lock().unwrap()));
    }

    // The a that was typed behind the paste key is still typed.
    let mut problems = Vec::new();
    if !within(Duration::from_secs(2), || heard("down A") && heard("up A")) {
        problems.push(format!(
            "the key typed while the paste waited for its owner was lost: heard {:?}",
            HEARD.lock().unwrap()
        ));
    }
    // And the loop turns again when it is woken, with no event to help.
    let before = DRAWS.load(Ordering::SeqCst);
    window::schedule_update();
    if !within(Duration::from_secs(2), || DRAWS.load(Ordering::SeqCst) > before) {
        problems.push(String::from(
            "after the paste a wake from another thread draws no frame: the loop waits in XNextEvent for the events the read took",
        ));
        // Free it, so that the test ends: events for it to wait for.
        let shift = x.key_for(0xffe1).ok_or("the keyboard has no left shift")?;
        for _ in 0..20 {
            x.type_key(window, shift, 0);
            if within(Duration::from_millis(200), || DRAWS.load(Ordering::SeqCst) > before) {
                break;
            }
        }
    }
    PROBLEMS.lock().unwrap().extend(problems);
    Ok(())
}

#[test]
fn a_paste_loses_no_event_and_leaves_the_loop_awake() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        let problem = control().err();
        PROBLEMS.lock().unwrap().extend(problem);
        HOLD.store(false, Ordering::SeqCst);
        window::order_quit();
    });
    let conf = Conf {
        window_title: String::from(TITLE),
        window_width: 200,
        window_height: 100,
        platform: Platform {
            blocking_event_loop: true,
            linux_backend: LinuxBackend::X11Only,
            swap_interval: Some(0),
            ..Default::default()
        },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Paster));
    controller.join().unwrap();
    assert_eq!(*PROBLEMS.lock().unwrap(), Vec::<String>::new());
}
