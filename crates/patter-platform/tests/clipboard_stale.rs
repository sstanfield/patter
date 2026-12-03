//! Pasting the clipboard on X11 when another program owns it and gives no
//! text (review of patter's miniquad backend, `mq.rs`). Something is
//! copied in patter; later a picture is copied in another program, which
//! now owns CLIPBOARD and refuses a request for text; then paste in
//! patter. Nothing should be pasted: the clipboard holds no text. `mq.rs`
//! falls back to the last text patter itself copied, whenever the read
//! gives nothing: an older command line lands in the shell. The same was
//! fixed for the primary selection (`primary_text`: "nothing rather than
//! an older text"); the memory is for a clipboard that cannot be reached,
//! not for one that says no.
//!
//! One test in this file: a process opens one window. It needs an X server
//! and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-platform --test clipboard_stale`).
#![cfg(target_os = "linux")]

// patter-miniquad's helper, formatted as that crate's edition has it.
#[rustfmt::skip]
#[path = "../../patter-miniquad/tests/x11/mod.rs"]
mod x11;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use patter_platform::{App, ClipboardKind, Gpu, Platform, PlatformEvent, Waker, WindowConfig};

const TITLE: &str = "patter-platform stale clipboard test";
const OLD: &str = "rm -rf build\n";

static WAKER: Mutex<Option<Waker>> = Mutex::new(None);
static COPIED: AtomicBool = AtomicBool::new(false);
/// Set by the controller: the next frame pastes, or closes the window.
static PASTE: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
/// What the paste gave, once it returned.
static PASTED: Mutex<Option<Option<String>>> = Mutex::new(None);
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

struct Terminal {
    /// Kept as patter keeps it: the window's drawing context.
    _gpu: Gpu,
}

impl App for Terminal {
    fn event(&mut self, _: PlatformEvent, _: &mut dyn Platform) -> bool {
        false
    }

    fn draw(&mut self, platform: &mut dyn Platform) {
        if !COPIED.swap(true, Ordering::SeqCst) {
            platform.clipboard().set(ClipboardKind::Clipboard, OLD);
        }
        if PASTE.swap(false, Ordering::SeqCst) {
            let got = platform.clipboard().get(ClipboardKind::Clipboard);
            *PASTED.lock().unwrap() = Some(got);
        }
        if QUIT.load(Ordering::SeqCst) {
            platform.quit();
        }
    }
}

fn wake() {
    if let Some(w) = WAKER.lock().unwrap().as_ref() {
        w.wake();
    }
}

fn control() -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let clipboard = x.atom("CLIPBOARD");
    x11::wait_for(|| (x.owner(clipboard) == window).then_some(())).ok_or("the window never owned CLIPBOARD")?;
    // Another program copies something that is not text.
    let me = x.window();
    if !x.own(clipboard, me) {
        return Err(String::from("could not own CLIPBOARD"));
    }
    PASTE.store(true, Ordering::SeqCst);
    wake();
    // It is asked for text, and has none.
    let request = x.hear_request(Duration::from_secs(10)).ok_or("the window never asked for CLIPBOARD")?;
    x.answer(&request, 0);
    let pasted = x11::wait_for(|| PASTED.lock().unwrap().clone()).ok_or("the paste did not return")?;
    match pasted {
        None => Ok(()),
        Some(text) => Err(format!("the clipboard's owner has no text, and the paste gave {:?}", text)),
    }
}

#[test]
fn a_clipboard_with_no_text_pastes_nothing_older() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        *PROBLEM.lock().unwrap() = control().err();
        QUIT.store(true, Ordering::SeqCst);
        wake();
    });
    let cfg = WindowConfig {
        title: String::from(TITLE),
        width: 200,
        height: 100,
        wayland: false,
        blocking: Some(true),
        ..WindowConfig::default()
    };
    patter_platform::run(cfg, |platform, gpu| {
        *WAKER.lock().unwrap() = Some(platform.waker());
        Box::new(Terminal { _gpu: gpu })
    });
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}
