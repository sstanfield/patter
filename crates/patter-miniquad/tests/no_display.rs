//! `LinuxBackend::X11WithWaylandFallback` when there is no X server to
//! reach (review of the copy, X11): a Wayland session without Xwayland,
//! or a `DISPLAY` left over from somewhere else. patter asks for this
//! backend by default and counts on the fallback (`mq.rs`,
//! `x11_will_be_used`: "the preferred one if its display is reachable,
//! else the other"). But `linux_x11::run` gives an error only when a
//! library is missing; when `XOpenDisplay` fails it panics, and Wayland is
//! never tried: patter does not start there unless `PATTER_BACKEND=wayland`
//! is set.
//!
//! Here neither is there: X11 fails, Wayland is tried and fails, and
//! `start` returns (as it does for `WaylandWithX11Fallback`'s first half).
//! No window is opened and no X server is needed.
#![cfg(target_os = "linux")]

use miniquad::EventHandler;
use miniquad::conf::{Conf, LinuxBackend, Platform};

struct Nothing;

impl EventHandler for Nothing {
    fn update(&mut self) {}
    fn draw(&mut self) {}
}

#[test]
fn with_no_x_server_wayland_is_tried() {
    // Display 64999: no socket of that name, and no such TCP port. No
    // compositor either, even on a machine that runs one.
    // SAFETY: the one test of this process, and no other thread of it is
    // running yet: nothing else reads the environment.
    unsafe {
        std::env::set_var("DISPLAY", ":64999");
        std::env::set_var("WAYLAND_DISPLAY", "patter-test-no-such-compositor");
    }
    let conf = Conf {
        platform: Platform { linux_backend: LinuxBackend::X11WithWaylandFallback, ..Default::default() },
        ..Default::default()
    };
    let ran = std::panic::catch_unwind(|| {
        miniquad::start(conf, || -> Box<dyn EventHandler> { Box::new(Nothing) });
    });
    assert!(ran.is_ok(), "with no X server to reach, X11WithWaylandFallback panicked and never tried Wayland");
}
