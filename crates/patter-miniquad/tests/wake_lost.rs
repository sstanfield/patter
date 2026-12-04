//! Review (2026-12-04, the application and the copy since their reviews):
//! a wake from another thread can be lost on X11.
//!
//! `window::order_quit` and every request (`set_window_title` and the
//! rest) set their flag or queue their request, then write a byte to the
//! wake pipe (`wake::nudge`). The loop looks at the quit flag and the
//! requests at the top of each turn, and `turn` then empties the pipe
//! (`wake::take_update`) and waits when no update was asked for. A nudge
//! that comes after the loop looked and before `take_update` empties the
//! pipe is thrown away with its byte: the loop then waits for the X server
//! with the quit or the request not seen, until some other event comes.
//! Only `request_update` (`schedule_update`) is safe, as its flag is read
//! after the pipe is emptied.
//!
//! The window is busy at such a moment whenever it handles an event; since
//! D-151 it hears every change of the root window's properties, and a
//! change of `RESOURCE_MANAGER` costs it a round trip to the server (it
//! reads the resources again). Here the root's resources are rewritten
//! (with the same scale: nothing to redraw) and a title is asked for at
//! once, many times; each title must show within a second. (The quit
//! ordered at the end of the review's `xft_dpi_bad` test was lost the
//! same way in most runs: the test hung.)
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test wake_lost`). It sets
//! the root window's `RESOURCE_MANAGER` and deletes it again.
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

const TITLE: &str = "patter-miniquad lost wake test";
const ROUNDS: usize = 200;

static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Nothing;

impl EventHandler for Nothing {
    fn update(&mut self) {}
    fn draw(&mut self) {}
}

/// Waits up to `limit` for a window called `name`.
fn shows(name: &str, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if x11::window_named(name).is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn control() -> Result<(), String> {
    x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let (resources, string) = (x.atom("RESOURCE_MANAGER"), x.atom("STRING"));
    let mut lost = None;
    for round in 0..ROUNDS {
        x.set_bytes(x.root(), resources, string, b"Xft.dpi:\t96\n");
        let title = format!("{TITLE} {round}");
        window::set_window_title(&title);
        if !shows(&title, Duration::from_secs(1)) {
            // Wakes it as an update does, which is not lost: the title then
            // shows, so it was the wake that was.
            window::schedule_update();
            let late = shows(&title, Duration::from_secs(2));
            lost = Some(format!(
                "the title asked for in round {round} of {ROUNDS} did not show within a second \
                 (it showed after an update was asked for: {late})"
            ));
            break;
        }
    }
    x.delete_property(x.root(), resources);
    lost.map_or(Ok(()), Err)
}

#[test]
fn a_request_from_another_thread_is_not_lost_while_the_window_is_busy() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        *PROBLEM.lock().unwrap() = control().err();
        window::order_quit();
        // The quit itself may be lost the same way: an update is not.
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
    miniquad::start(conf, || Box::new(Nothing));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}
