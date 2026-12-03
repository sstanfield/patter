//! The window system About names is the one the window is on
//! (`Platform::window_system`). patter named it from the environment
//! before the window was open (`patter_platform::window_system`, gone):
//! `WAYLAND_DISPLAY` set and Wayland preferred said "Wayland". But a
//! `WAYLAND_DISPLAY` left over from elsewhere names no compositor,
//! miniquad falls back to X11, and About said Wayland for a window on
//! X11.
//!
//! One test in this file: a process opens one window. It needs an X server
//! and skips without one
//! (`xvfb-run -a cargo test -p patter-platform --test window_system`).
#![cfg(target_os = "linux")]

use std::sync::Mutex;

use patter_platform::{App, Gpu, Platform, PlatformEvent, WindowConfig};

/// What the platform said the window is on.
static SAID: Mutex<Option<String>> = Mutex::new(None);

struct Quit {
    _gpu: Gpu,
}

impl App for Quit {
    fn event(&mut self, _: PlatformEvent, _: &mut dyn Platform) -> bool {
        false
    }
    fn draw(&mut self, platform: &mut dyn Platform) {
        platform.quit();
    }
}

#[test]
fn about_names_the_window_system_the_window_is_on() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    // SAFETY: the one test of this process, and no other thread of it is
    // running yet: nothing else reads the environment.
    unsafe { std::env::set_var("WAYLAND_DISPLAY", "patter-test-no-such-compositor") };
    let cfg = WindowConfig {
        title: String::from("patter-platform window system test"),
        width: 200,
        height: 100,
        wayland: true,
        blocking: Some(true),
        ..WindowConfig::default()
    };
    patter_platform::run(cfg, move |platform, gpu| {
        *SAID.lock().unwrap() = Some(platform.window_system().to_string());
        Box::new(Quit { _gpu: gpu })
    });
    assert_eq!(
        SAID.lock().unwrap().as_deref(),
        Some("X11"),
        "Wayland was asked for and not there: the window is on X11"
    );
}
