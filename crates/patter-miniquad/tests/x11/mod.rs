//! A second connection to the X server, for tests that do to a window
//! what a window manager or a person does (give it the focus, grab the
//! keyboard, press a key). libX11 is loaded by name, as the crate itself loads it:
//! nothing links to it.
//!
//! `more.rs` has what another program does with selections, properties
//! and the keyboard's map. Each test file uses a part of all this.
#![allow(dead_code)]

mod more;
#[allow(unused_imports)]
pub use more::*;

use std::ffi::{CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::process::Command;
use std::time::{Duration, Instant};

/// X's `Window`.
pub type Window = c_ulong;

type OpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type RootWindow = unsafe extern "C" fn(*mut c_void) -> Window;
type SetInputFocus = unsafe extern "C" fn(*mut c_void, Window, c_int, c_ulong) -> c_int;
type GrabKeyboard = unsafe extern "C" fn(*mut c_void, Window, c_int, c_int, c_int, c_ulong) -> c_int;
type UngrabKeyboard = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type Sync = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type KeysymToKeycode = unsafe extern "C" fn(*mut c_void, c_ulong) -> u8;
type SendEvent = unsafe extern "C" fn(*mut c_void, Window, c_int, c_long, *mut Event) -> c_int;

/// Xlib's `XKeyEvent`.
#[repr(C)]
#[derive(Clone, Copy)]
struct KeyEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: Window,
    root: Window,
    subwindow: Window,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    keycode: c_uint,
    same_screen: c_int,
}

/// Xlib's `XEvent`: every event's structure, and the size Xlib reads.
#[repr(C)]
union Event {
    key: KeyEvent,
    pad: [c_long; 24],
}

/// Mod2, which is Num Lock in the keyboard maps X servers start with.
pub const NUM_LOCK: c_uint = 1 << 4;

/// The connection and the calls the tests make on it. Used by the thread
/// that opened it only.
pub struct X {
    /// libX11, for the functions `more.rs` looks up by name.
    lib: *mut c_void,
    display: *mut c_void,
    root: Window,
    set_input_focus: SetInputFocus,
    grab_keyboard: GrabKeyboard,
    ungrab_keyboard: UngrabKeyboard,
    sync: Sync,
    keysym_to_keycode: KeysymToKeycode,
    send_event: SendEvent,
}

/// The address of `name` in the library `lib`, or `None`.
fn symbol(lib: *mut c_void, name: &str) -> Option<*mut c_void> {
    let name = CString::new(name).ok()?;
    // SAFETY: `lib` is a handle dlopen returned and `name` a C string.
    let p = unsafe { libc::dlsym(lib, name.as_ptr()) };
    (!p.is_null()).then_some(p)
}

impl X {
    /// Opens the display `DISPLAY` names; `None` without libX11 or a server.
    pub fn open() -> Option<X> {
        let lib = CString::new("libX11.so.6").ok()?;
        // SAFETY: a C string; the library stays loaded for the process.
        let lib = unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_NOW) };
        if lib.is_null() {
            return None;
        }
        // SAFETY: each address is that of the Xlib function of that name,
        // whose C signature is the type it is given here.
        let (open, root, set_input_focus, grab_keyboard, ungrab_keyboard, sync, keysym_to_keycode, send_event) = unsafe {
            (
                std::mem::transmute::<*mut c_void, OpenDisplay>(symbol(lib, "XOpenDisplay")?),
                std::mem::transmute::<*mut c_void, RootWindow>(symbol(lib, "XDefaultRootWindow")?),
                std::mem::transmute::<*mut c_void, SetInputFocus>(symbol(lib, "XSetInputFocus")?),
                std::mem::transmute::<*mut c_void, GrabKeyboard>(symbol(lib, "XGrabKeyboard")?),
                std::mem::transmute::<*mut c_void, UngrabKeyboard>(symbol(lib, "XUngrabKeyboard")?),
                std::mem::transmute::<*mut c_void, Sync>(symbol(lib, "XSync")?),
                std::mem::transmute::<*mut c_void, KeysymToKeycode>(symbol(lib, "XKeysymToKeycode")?),
                std::mem::transmute::<*mut c_void, SendEvent>(symbol(lib, "XSendEvent")?),
            )
        };
        // SAFETY: a null name means the display of `DISPLAY`.
        let display = unsafe { open(std::ptr::null()) };
        if display.is_null() {
            return None;
        }
        // SAFETY: `display` is the open connection.
        let root = unsafe { root(display) };
        Some(X {
            lib,
            display,
            root,
            set_input_focus,
            grab_keyboard,
            ungrab_keyboard,
            sync,
            keysym_to_keycode,
            send_event,
        })
    }

    /// Gives `window` the keyboard focus; 0 (`None`) takes it from every
    /// window.
    pub fn focus(&self, window: Window) {
        // SAFETY: the open connection; RevertToNone (0), CurrentTime (0).
        unsafe {
            (self.set_input_focus)(self.display, window, 0, 0);
            (self.sync)(self.display, 0);
        }
    }

    /// Grabs the keyboard for the root window and lets it go, as a window
    /// manager does around a key chord. True if the grab was given.
    pub fn grab_and_release(&self) -> bool {
        // SAFETY: the open connection; owner_events false, both modes
        // GrabModeAsync (1), CurrentTime (0).
        unsafe {
            let got = (self.grab_keyboard)(self.display, self.root, 0, 1, 1, 0) == 0;
            (self.sync)(self.display, 0);
            (self.ungrab_keyboard)(self.display, 0);
            (self.sync)(self.display, 0);
            got
        }
    }
}

impl X {
    /// The key (its code on this server's keyboard) that gives `keysym` at
    /// some level; `None` if the keyboard has no such key.
    pub fn key_for(&self, keysym: c_ulong) -> Option<c_uint> {
        // SAFETY: the open connection.
        let code = unsafe { (self.keysym_to_keycode)(self.display, keysym) };
        (code != 0).then_some(c_uint::from(code))
    }

    /// Sends `window` a press and a release of the key `keycode` with the
    /// modifiers and locks of `state`, as if typed (the events are marked
    /// as sent by a client; the window's own lookup of what the key gives
    /// is the same).
    pub fn type_key(&self, window: Window, keycode: c_uint, state: c_uint) {
        // KeyPress is 2 with KeyPressMask 1; KeyRelease 3 with mask 2.
        self.send_input(window, keycode, state, [(2, 1), (3, 2)]);
    }

    /// Sends `window` a press and a release of the pointer's `button` (4
    /// and 5 the wheel up and down, 6 and 7 left and right), the pointer
    /// at (1, 1). `XButtonEvent` is laid out as `XKeyEvent`, the button
    /// where the key code is.
    pub fn click(&self, window: Window, button: c_uint) {
        // ButtonPress is 4 with ButtonPressMask 4; ButtonRelease 5 with 8.
        self.send_input(window, button, 0, [(4, 4), (5, 8)]);
    }

    fn send_input(&self, window: Window, keycode: c_uint, state: c_uint, kinds: [(c_int, c_long); 2]) {
        for (kind, mask) in kinds {
            let mut event = Event { pad: [0; 24] };
            event.key = KeyEvent {
                kind,
                serial: 0,
                send_event: 1,
                display: self.display,
                window,
                root: self.root,
                subwindow: 0,
                time: 0,
                x: 1,
                y: 1,
                x_root: 1,
                y_root: 1,
                state,
                keycode,
                same_screen: 1,
            };
            // SAFETY: the open connection, and an event of the size and
            // layout Xlib reads, alive for the call.
            unsafe {
                (self.send_event)(self.display, window, 0, mask, &mut event);
                (self.sync)(self.display, 0);
            }
        }
    }
}

/// The id of the window called `name`, as `xwininfo` finds it, once the
/// window is on the screen (the server refuses the focus to a window that
/// is not: `BadMatch`).
pub fn window_named(name: &str) -> Option<Window> {
    let out = Command::new("xwininfo").args(["-name", name]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !text.contains("Map State: IsViewable") {
        return None;
    }
    // "xwininfo: Window id: 0x200001 "the name""
    let id = text.split("Window id: 0x").nth(1)?.split_whitespace().next()?;
    Window::from_str_radix(id, 16).ok()
}

/// Waits up to ten seconds for `f` to give something.
pub fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(v) = f() {
            return Some(v);
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// True if there is an X server to talk to and `xwininfo` to find windows
/// with; says why not otherwise.
pub fn usable() -> bool {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return false;
    }
    if Command::new("xwininfo").arg("-version").output().is_err() {
        eprintln!("skipped: no xwininfo");
        return false;
    }
    true
}
