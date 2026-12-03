//! Dead keys on X11 (review of the copy). On the keyboards of most of
//! Europe and on "US international" the accent keys are dead keys: the
//! acute accent and then e type é (Xlib's compose table for UTF-8
//! locales, `en_US.UTF-8/Compose`: `<dead_acute> <e> : "é"`), in xterm
//! and in every toolkit. The copy turns each key's keysym into a
//! character by itself (`XLookupString`, `xkb_keysym_to_utf32`): a dead
//! key gives none, the accent is lost and the e is a plain e. There is no
//! input method (XIM) and no compose table behind the window, so the
//! Compose key does nothing either. Fixed with xkbcommon's compose tables,
//! the module Wayland uses too (`native/compose.rs`); still no XIM.
//!
//! The test gives a key code no key uses the keysym `dead_acute`, as a
//! keyboard map would, and takes it away again. First it gives that key
//! `eacute` itself: a change of the keyboard's map must be followed (a
//! person runs `setxkbmap`), and that part passes.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test compose`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::Mutex;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler, KeyCode, KeyMods};

const TITLE: &str = "patter-miniquad compose test";

/// Every character typed, and every key that went up.
static CHARS: Mutex<Vec<char>> = Mutex::new(Vec::new());
static UPS: Mutex<usize> = Mutex::new(0);
static PROBLEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Recorder;

impl EventHandler for Recorder {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn char_event(&mut self, character: char, _mods: KeyMods, _repeat: bool) {
        CHARS.lock().unwrap().push(character);
    }
    fn key_up_event(&mut self, _key: KeyCode, _mods: KeyMods) {
        *UPS.lock().unwrap() += 1;
    }
}

/// Types the keys and gives the characters the window heard for them.
fn typed(x: &x11::X, window: x11::Window, keys: &[u32]) -> Result<String, String> {
    let (before, ups) = (CHARS.lock().unwrap().len(), *UPS.lock().unwrap());
    for key in keys {
        x.type_key(window, *key, 0);
    }
    x11::wait_for(|| (*UPS.lock().unwrap() >= ups + keys.len()).then_some(()))
        .ok_or("the window did not hear the keys go up")?;
    Ok(CHARS.lock().unwrap()[before..].iter().collect())
}

fn control(x: &x11::X, key: u32) -> Result<(), String> {
    let window = x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    // XK_e.
    let e = x.key_for(0x65).ok_or("the keyboard has no e")?;
    let mut problems = Vec::new();
    // XK_eacute: a key that types é by itself.
    x.map_key(key, 0xe9);
    let got = typed(x, window, &[key])?;
    if got != "é" {
        problems.push(format!("a key newly mapped to eacute typed {:?}", got));
    }
    // XK_dead_acute, then e.
    x.map_key(key, 0xfe51);
    let got = typed(x, window, &[key, e])?;
    if got != "é" {
        problems.push(format!("dead_acute and e typed {:?}, not \"é\"", got));
    }
    PROBLEMS.lock().unwrap().extend(problems);
    Ok(())
}

#[test]
fn a_dead_key_and_a_letter_type_the_accented_letter() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        let problem = match x11::wait_for(|| x11::window_named(TITLE)).and_then(|_| x11::X::open()) {
            None => Some(String::from("no window, or no second connection to the X server")),
            Some(x) => match x.free_key() {
                None => Some(String::from("the keyboard has no key code to spare")),
                Some(key) => {
                    let problem = control(&x, key).err();
                    // The keyboard as it was.
                    x.map_key(key, 0);
                    problem
                }
            },
        };
        PROBLEMS.lock().unwrap().extend(problem);
        window::order_quit();
    });
    let conf = Conf {
        window_title: String::from(TITLE),
        window_width: 200,
        window_height: 100,
        platform: Platform { blocking_event_loop: true, linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Recorder));
    controller.join().unwrap();
    assert_eq!(*PROBLEMS.lock().unwrap(), Vec::<String>::new());
}
