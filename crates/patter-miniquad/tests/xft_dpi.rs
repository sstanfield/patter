//! The scale follows `Xft.dpi` while the window is open. Desktops set it
//! in the root window's `RESOURCE_MANAGER` property (`xrdb`), and change it
//! there when the user picks another scale or moves to another monitor
//! setup. The copy read it once, from what Xlib kept when the display was
//! opened: a window kept its first scale for its life.
//!
//! Now a change of the property is heard, the value read again, and a
//! change of scale is told to the application with a resize (patter
//! computes its font from `dpi_scale()` on a resize), with `high_dpi`.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test xft_dpi`). It sets
//! the root window's `RESOURCE_MANAGER` and deletes it again.
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

const TITLE: &str = "patter-miniquad Xft.dpi test";

/// The scale at the first update.
static FIRST: Mutex<Option<f32>> = Mutex::new(None);
/// Each resize: its size and the scale then.
static RESIZES: Mutex<Vec<(f32, f32, f32)>> = Mutex::new(Vec::new());
static UPDATES: AtomicUsize = AtomicUsize::new(0);
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Watch;

impl EventHandler for Watch {
    fn update(&mut self) {
        UPDATES.fetch_add(1, Ordering::SeqCst);
        FIRST.lock().unwrap().get_or_insert(window::dpi_scale());
    }
    fn draw(&mut self) {}
    fn resize_event(&mut self, width: f32, height: f32) {
        RESIZES.lock().unwrap().push((width, height, window::dpi_scale()));
    }
}

fn control() -> Result<(), String> {
    x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    x11::wait_for(|| *FIRST.lock().unwrap()).ok_or("no first update")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let (resources, string) = (x.atom("RESOURCE_MANAGER"), x.atom("STRING"));
    // As xrdb writes it: other resources around it.
    x.set_bytes(x.root(), resources, string, b"Xcursor.size:\t24\nXft.dpi:\t192\nXft.antialias:\t1\n");
    let found = x11::wait_for(|| RESIZES.lock().unwrap().iter().find(|r| r.2 == 2.0).copied());
    // A change that leaves the scale as it is says nothing.
    let before = RESIZES.lock().unwrap().len();
    x.set_bytes(x.root(), resources, string, b"Xft.dpi:\t192\nXft.hinting:\t0\n");
    x.sync();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let after = RESIZES.lock().unwrap().len();
    // Read before the property goes: without it the scale is 1 again, and
    // a window quick to hear that made this fail (CI, 2026-12-04).
    let scale = window::dpi_scale();
    x.delete_property(x.root(), resources);
    let found = found.ok_or_else(|| format!("no resize at scale 2 (resizes: {:?})", RESIZES.lock().unwrap()))?;
    if found.0 != 200.0 || found.1 != 100.0 {
        return Err(format!("the resize says {} x {}; the window is 200 x 100", found.0, found.1));
    }
    if scale != 2.0 {
        return Err(format!("dpi_scale() is {scale} after the resize at 2"));
    }
    if after != before {
        return Err(format!("{} resize(s) for a change that kept the scale", after - before));
    }
    Ok(())
}

#[test]
fn the_scale_follows_xft_dpi() {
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
        high_dpi: true,
        platform: Platform { blocking_event_loop: true, linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Watch));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
    assert_eq!(*FIRST.lock().unwrap(), Some(1.0), "Xvfb has no Xft.dpi: scale 1 at the start");
}
