//! The window's title can be changed while it is open (patter's M-2;
//! upstream sets a title only when the window is made).
//!
//! One test in this file: a process opens one miniquad window. It needs
//! an X server and the `xwininfo` program to look for the window by its
//! name, and skips without either; CI runs it under Xvfb
//! (`xvfb-run -a cargo test -p patter-miniquad --test title`).
//!
//! While the window is open it also checks what the X11 backend loaded:
//! not libXi. Upstream needed it to open a window at all, for raw mouse
//! motion, which this copy does not have (D-107). And the window's icon
//! (D-138): `_NET_WM_ICON` holds the three sizes given, read with `xprop`
//! (skipped without it).
#![cfg(target_os = "linux")]

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, window};

const FIRST: &str = "patter-miniquad title test, first";
/// As a program would send it: the control characters do not arrive.
const SENT: &str = "patter-miniquad title\x1b test,\0 second\n";
const SECOND: &str = "patter-miniquad title test, second";

static FOUND_FIRST: AtomicBool = AtomicBool::new(false);
static FOUND_SECOND: AtomicBool = AtomicBool::new(false);
static FIRST_GONE: AtomicBool = AtomicBool::new(false);
static XI_LOADED: AtomicBool = AtomicBool::new(true);
/// `None`: no `xprop` to read it with.
static ICON: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

struct Nothing;

impl EventHandler for Nothing {
    fn update(&mut self) {}
    fn draw(&mut self) {}
}

/// True if the X server has a window called `name`.
fn named(name: &str) -> bool {
    Command::new("xwininfo").args(["-name", name]).output().is_ok_and(|o| o.status.success())
}

/// Waits (up to ten seconds) until `named(name)` is `want`.
fn wait_named(name: &str, want: bool) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if named(name) == want {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn the_title_changes_while_the_window_is_open() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    if Command::new("xwininfo").arg("-version").output().is_err() {
        eprintln!("skipped: no xwininfo");
        return;
    }
    let controller = std::thread::spawn(|| {
        FOUND_FIRST.store(wait_named(FIRST, true), Ordering::SeqCst);
        // The window is up, so every library the backend loads is mapped.
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
        XI_LOADED.store(maps.is_empty() || maps.contains("libXi.so"), Ordering::SeqCst);
        if let Ok(o) = Command::new("xprop")
            // Numbers, not the picture xprop draws of an icon by default.
            .args(["-name", FIRST, "-f", "_NET_WM_ICON", "32c", " = $0+\\n", "_NET_WM_ICON"])
            .output()
        {
            *ICON.lock().unwrap() = Some(String::from_utf8_lossy(&o.stdout).into_owned());
        }
        // From another thread, with the loop waiting: the request wakes it.
        window::set_window_title(SENT);
        FOUND_SECOND.store(wait_named(SECOND, true), Ordering::SeqCst);
        FIRST_GONE.store(wait_named(FIRST, false), Ordering::SeqCst);
        window::order_quit();
    });
    let conf = Conf {
        window_title: String::from(FIRST),
        window_width: 200,
        window_height: 100,
        icon: Some(miniquad::conf::Icon {
            small: [0x11; 16 * 16 * 4],
            medium: [0x22; 32 * 32 * 4],
            big: [0x33; 64 * 64 * 4],
        }),
        platform: Platform { blocking_event_loop: true, linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Nothing));
    controller.join().unwrap();
    assert!(FOUND_FIRST.load(Ordering::SeqCst), "the window opens with the configured title");
    assert!(FOUND_SECOND.load(Ordering::SeqCst), "the new title is the window's, cleaned of controls");
    assert!(FIRST_GONE.load(Ordering::SeqCst), "no window has the old title");
    assert!(!XI_LOADED.load(Ordering::SeqCst), "the X11 backend loads no libXi");
    match ICON.lock().unwrap().take() {
        None => eprintln!("icon not checked: no xprop"),
        Some(icon) => {
            // Width, height, then ARGB pixels, for each size in turn.
            let words: Vec<&str> = icon.split(['=', ',']).skip(1).map(str::trim).collect();
            assert_eq!(words.len(), 3 * 2 + 16 * 16 + 32 * 32 + 64 * 64, "{}", &icon[..icon.len().min(200)]);
            assert_eq!(words[..3], ["16", "16", &(0x11111111u32).to_string()]);
            let big = 2 + 16 * 16 + 2 + 32 * 32;
            assert_eq!(words[big..big + 3], ["64", "64", &(0x33333333u32).to_string()]);
        }
    }
}
