//! Review (2026-12-04, the application and the copy since their reviews):
//! `Xft.dpi` is read with `atof` and divided by 96, with no check of what
//! it says. The root window's `RESOURCE_MANAGER` is any program's to write
//! (`xrdb` does, and so can a typo in `~/.Xresources`), and since D-151
//! the window follows it while it is open. `Xft.dpi: 0` makes
//! `window::dpi_scale()` 0, `-96` makes it -1, a number too big for an
//! `f32` (or `inf`) makes it infinite, `nan` NaN: a scale nothing can
//! draw at, told to the application with a resize. (patter checks the
//! scale of a resize, but not every use of `dpi_scale()` at the start:
//! `frame_options` and the popups take it as it is.) A value that is not a
//! scale should leave the scale as it was (or 1).
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test xft_dpi_bad`). It sets
//! the root window's `RESOURCE_MANAGER` and deletes it again.
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

const TITLE: &str = "patter-miniquad bad Xft.dpi test";

static STARTED: AtomicBool = AtomicBool::new(false);
/// The scale at each resize.
static SCALES: Mutex<Vec<f32>> = Mutex::new(Vec::new());
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Watch;

impl EventHandler for Watch {
    fn update(&mut self) {
        STARTED.store(true, Ordering::SeqCst);
    }
    fn draw(&mut self) {}
    fn resize_event(&mut self, _: f32, _: f32) {
        SCALES.lock().unwrap().push(window::dpi_scale());
    }
}

fn control() -> Result<(), String> {
    x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    x11::wait_for(|| STARTED.load(Ordering::SeqCst).then_some(())).ok_or("no first update")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let (resources, string) = (x.atom("RESOURCE_MANAGER"), x.atom("STRING"));
    let mut wrong = Vec::new();
    for value in ["0", "-96", "1e40", "nan"] {
        x.set_bytes(x.root(), resources, string, format!("Xft.dpi:\t{value}\n").as_bytes());
        x.sync();
        std::thread::sleep(Duration::from_millis(400));
        let scale = window::dpi_scale();
        if !(scale.is_finite() && scale > 0.0) {
            wrong.push(format!("Xft.dpi {value} gives dpi_scale() {scale}"));
        }
        // Back to a good one, so that each value is a change.
        x.set_bytes(x.root(), resources, string, b"Xft.dpi:\t96\n");
        x.sync();
        std::thread::sleep(Duration::from_millis(200));
    }
    x.delete_property(x.root(), resources);
    let told: Vec<f32> = SCALES.lock().unwrap().iter().copied().filter(|s| !(s.is_finite() && *s > 0.0)).collect();
    if !told.is_empty() {
        wrong.push(format!("resizes told at scales {told:?}"));
    }
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

#[test]
fn a_scale_that_is_not_one_is_not_taken_from_xft_dpi() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        *PROBLEM.lock().unwrap() = control().err();
        window::order_quit();
        // A quit ordered while the window handles an event can be lost
        // (`wake_lost.rs`); an update asked for is not.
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
    miniquad::start(conf, || Box::new(Watch));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}
