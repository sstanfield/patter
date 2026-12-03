//! A second connection to the X server, for tests that do to a window
//! what a window manager or a person does (give it the focus, grab the
//! keyboard). libX11 is loaded by name, as the crate itself loads it:
//! nothing links to it.

use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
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

/// The connection and the calls the tests make on it. Used by the thread
/// that opened it only.
pub struct X {
    display: *mut c_void,
    root: Window,
    set_input_focus: SetInputFocus,
    grab_keyboard: GrabKeyboard,
    ungrab_keyboard: UngrabKeyboard,
    sync: Sync,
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
        let (open, root, set_input_focus, grab_keyboard, ungrab_keyboard, sync) = unsafe {
            (
                std::mem::transmute::<*mut c_void, OpenDisplay>(symbol(lib, "XOpenDisplay")?),
                std::mem::transmute::<*mut c_void, RootWindow>(symbol(lib, "XDefaultRootWindow")?),
                std::mem::transmute::<*mut c_void, SetInputFocus>(symbol(lib, "XSetInputFocus")?),
                std::mem::transmute::<*mut c_void, GrabKeyboard>(symbol(lib, "XGrabKeyboard")?),
                std::mem::transmute::<*mut c_void, UngrabKeyboard>(symbol(lib, "XUngrabKeyboard")?),
                std::mem::transmute::<*mut c_void, Sync>(symbol(lib, "XSync")?),
            )
        };
        // SAFETY: a null name means the display of `DISPLAY`.
        let display = unsafe { open(std::ptr::null()) };
        if display.is_null() {
            return None;
        }
        // SAFETY: `display` is the open connection.
        let root = unsafe { root(display) };
        Some(X { display, root, set_input_focus, grab_keyboard, ungrab_keyboard, sync })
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
