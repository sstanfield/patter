//! Reading CLIPBOARD when its owner does not answer (review of the copy,
//! X11): a program that hangs, is stopped (`kill -STOP`, a debugger) or
//! simply never sends `SelectionNotify`. `get_clipboard` waits for the
//! answer in a loop of `XNextEvent` with no way out ("we will wait for
//! appropriate event forever", its own comment says), on the event loop's
//! thread, holding the display's lock: the window is dead until the other
//! program answers, and in patter that is a paste (and an OSC 52 read)
//! freezing the terminal with every shell in it.
//!
//! The limit here is generous: six seconds (Qt gives an owner five;
//! patter's own PRIMARY, `x11_primary.rs`, 300 ms).
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test clipboard_silent_owner`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

const TITLE: &str = "patter-miniquad silent owner test";
const LIMIT: Duration = Duration::from_secs(6);

/// Set by the controller: the next update reads the clipboard.
static ASK: AtomicBool = AtomicBool::new(false);
/// What the read gave, once it returned.
static READ: Mutex<Option<Option<String>>> = Mutex::new(None);
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Reader;

impl EventHandler for Reader {
    fn update(&mut self) {
        // On the event loop's thread, as a paste in the window is.
        if ASK.swap(false, Ordering::SeqCst) {
            let got = window::clipboard_get();
            *READ.lock().unwrap() = Some(got);
        }
    }
    fn draw(&mut self) {}
}

fn control() -> Result<(), String> {
    x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let clipboard = x.atom("CLIPBOARD");
    let me = x.window();
    if !x.own(clipboard, me) {
        return Err(String::from("could not own CLIPBOARD"));
    }
    ASK.store(true, Ordering::SeqCst);
    window::schedule_update();
    // The request arrives, and this owner says nothing.
    let request = x.hear_request(Duration::from_secs(5)).ok_or("the window never asked for CLIPBOARD")?;
    let asked = Instant::now();
    while READ.lock().unwrap().is_none() && asked.elapsed() < LIMIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    let gave_up = READ.lock().unwrap().clone();
    // Let the loop go, whatever happened: refuse the request.
    x.answer(&request, 0);
    x11::wait_for(|| READ.lock().unwrap().clone()).ok_or("the read did not return even after a refusal")?;
    match gave_up {
        Some(None) => Ok(()),
        Some(Some(text)) => Err(format!("a silent owner gave {:?}", text)),
        None => Err(format!(
            "the read of CLIPBOARD had not returned {:?} after its owner was asked and stayed silent",
            LIMIT
        )),
    }
}

#[test]
fn reading_the_clipboard_does_not_wait_for_ever_for_its_owner() {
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
    miniquad::start(conf, || Box::new(Reader));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}
