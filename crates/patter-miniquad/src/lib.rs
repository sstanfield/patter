//! patter's window and OpenGL layer for X11 and Wayland: a trimmed copy of
//! miniquad 0.4.11 by Fedor Logachev and its contributors
//! (<https://github.com/not-fl3/miniquad>, MIT OR Apache-2.0). `VENDORED.md`
//! next to the manifest says what was taken and why; upstream's own
//! description is `README.upstream.md`.
//!
//! The library keeps the name `miniquad`. patter uses it through
//! `patter-platform` (`mq.rs`: the window, events, the clipboard) and
//! `patter-render-miniquad` (the OpenGL renderer).
//!
//! The crate is empty on every system but Linux: patter's other windows
//! are its own (AppKit and Metal on macOS, D-52).
#![cfg(target_os = "linux")]
// As in patter's other crates that may use `unsafe`: every block says why
// it is sound (the review of the copy wrote what upstream had not).
#![deny(clippy::undocumented_unsafe_blocks)]
// The body of an `unsafe fn` works under the function's own contract, as
// in the editions upstream was written for: most of them are callbacks
// whose whole body is calls into the window system's libraries, and a
// block around each body would only say its function's contract again.
#![allow(unsafe_op_in_unsafe_fn)]

pub mod conf;
mod event;
pub mod graphics;
pub mod native;
use std::collections::HashMap;
use std::ops::{Index, IndexMut};

pub use event::*;

pub use graphics::*;

pub use native::gl;

#[derive(Clone)]
pub(crate) struct ResourceManager<T> {
    id: usize,
    resources: HashMap<usize, T>,
}

impl<T> Default for ResourceManager<T> {
    fn default() -> Self {
        Self { id: 0, resources: HashMap::new() }
    }
}

impl<T> ResourceManager<T> {
    pub fn add(&mut self, resource: T) -> usize {
        self.resources.insert(self.id, resource);
        self.id += 1;
        self.id - 1
    }

    /// The resource `id`, if it was made and is not removed.
    pub fn get(&self, id: usize) -> Option<&T> {
        self.resources.get(&id)
    }

    /// The resource `id`, taken out; `None` if it was removed already
    /// (upstream panicked).
    pub fn remove(&mut self, id: usize) -> Option<T> {
        self.resources.remove(&id)
    }
}

impl<T> Index<usize> for ResourceManager<T> {
    type Output = T;
    fn index(&self, index: usize) -> &Self::Output {
        &self.resources[&index]
    }
}

impl<T> IndexMut<usize> for ResourceManager<T> {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        self.resources.get_mut(&index).unwrap()
    }
}

pub type Context = dyn RenderingBackend;

use std::sync::{Mutex, OnceLock};

static NATIVE_DISPLAY: OnceLock<Mutex<native::NativeDisplayData>> = OnceLock::new();

/// The backend's clipboard, behind its own lock. Reading the clipboard
/// waits for the program that owns it; upstream did that with the
/// display's lock held, which every other `window::*` call and (on
/// Wayland) the backend's own listeners take: a paste while the pointer
/// moved locked the one thread twice.
static CLIPBOARD: Mutex<Option<Box<dyn native::Clipboard>>> = Mutex::new(None);

/// The window system the window was opened on: 0 none yet, 1 X11, 2 Wayland.
static WINDOW_SYSTEM: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The window system a window is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSystem {
    X11,
    Wayland,
}

/// Called by a backend once it has reached its display.
pub(crate) fn set_window_system(system: WindowSystem) {
    let n = match system {
        WindowSystem::X11 => 1,
        WindowSystem::Wayland => 2,
    };
    WINDOW_SYSTEM.store(n, std::sync::atomic::Ordering::Release);
}

/// Called by a backend before it closes its connection: the clipboard
/// holds that connection.
pub(crate) fn drop_clipboard() {
    *CLIPBOARD.lock().unwrap() = None;
}

fn set_display(mut display: native::NativeDisplayData) {
    *CLIPBOARD.lock().unwrap() = display.clipboard.take();
    // A backend that got this far and then gave up leaves its data here;
    // the backend tried next replaces it (upstream panicked: "already set").
    match NATIVE_DISPLAY.get() {
        Some(current) => *current.lock().unwrap() = display,
        None => {
            let _ = NATIVE_DISPLAY.set(Mutex::new(display));
        }
    }
}
fn native_display() -> &'static Mutex<native::NativeDisplayData> {
    NATIVE_DISPLAY.get().expect("Backend has not initialized NATIVE_DISPLAY yet.")
    //|| Mutex::new(Default::default()))
}

/// Window and associated to window rendering context related functions.
/// in macroquad <= 0.3, it was ctx.screen_size(). Now it is window::screen_size()
pub mod window {
    use super::*;

    /// The drawing context of the window: OpenGL (the only one this copy has).
    pub fn new_rendering_backend() -> Box<dyn RenderingBackend> {
        Box::new(GlContext::new())
    }

    /// The current framebuffer size in pixels
    /// NOTE: [High DPI Rendering](../conf/index.html#high-dpi-rendering)
    pub fn screen_size() -> (f32, f32) {
        let d = native_display().lock().unwrap();
        (d.screen_width as f32, d.screen_height as f32)
    }

    /// The dpi scaling factor (window pixels to framebuffer pixels)
    /// NOTE: [High DPI Rendering](../conf/index.html#high-dpi-rendering)
    pub fn dpi_scale() -> f32 {
        let d = native_display().lock().unwrap();
        d.dpi_scale
    }

    /// True when high_dpi was requested and actually running in a high-dpi scenario
    /// NOTE: [High DPI Rendering](../conf/index.html#high-dpi-rendering)
    pub fn high_dpi() -> bool {
        let d = native_display().lock().unwrap();
        d.high_dpi
    }

    pub fn blocking_event_loop() -> bool {
        let d = native_display().lock().unwrap();
        d.blocking_event_loop
    }

    /// This function simply quits the application without
    /// giving the user a chance to intervene. Usually this might
    /// be called when the user clicks the 'Ok' button in a 'Really Quit?'
    /// dialog box
    /// Window might not be actually closed right away (exit(0) might not
    /// happen in the order_quit implmentation) and execution might continue for some time after
    /// But the window is going to be inevitably closed at some point.
    pub fn order_quit() {
        let mut d = native_display().lock().unwrap();
        d.quit_ordered = true;
        drop(d);
        // A loop that waits must come round to see it.
        native::wake::nudge();
    }

    /// Shortcut for `order_quit`. Will add a legacy attribute at some point.
    pub fn quit() {
        order_quit()
    }

    /// Calling request_quit() will trigger "quit_requested_event" event , giving
    /// the user code a chance to intervene and cancel the pending quit process
    /// (for instance to show a 'Really Quit?' dialog box).
    /// If the event handler callback does nothing, the application will be quit as usual.
    /// To prevent this, call the function "cancel_quit()"" from inside the event handler.
    pub fn request_quit() {
        let mut d = native_display().lock().unwrap();
        d.quit_requested = true;
        drop(d);
        native::wake::nudge();
    }

    /// Cancels a pending quit request, either initiated
    /// by the user clicking the window close button, or programmatically
    /// by calling "request_quit()". The only place where calling this
    /// function makes sense is from inside the event handler callback when
    /// the "quit_requested_event" event has been received
    pub fn cancel_quit() {
        let mut d = native_display().lock().unwrap();
        d.quit_requested = false;
    }

    /// With `conf.platform.blocking_event_loop`, `schedule_update` called from an
    /// event handler makes draw()/update() functions to be called without waiting
    /// for a next event.
    ///
    /// Does nothing without `conf.platform.blocking_event_loop`.
    ///
    /// patter's copy: it may be called from any thread, and wakes a loop
    /// that waits (`native/wake.rs`). It takes no lock.
    pub fn schedule_update() {
        native::wake::request_update();
    }

    /// Hands a request to the event loop, and wakes the loop if it waits:
    /// requests are looked at once per turn.
    fn request(request: native::Request) {
        let d = native_display().lock().unwrap();
        // The loop is gone when its end of the channel is: nothing to ask.
        let _ = d.native_requests.send(request);
        drop(d);
        native::wake::nudge();
    }

    /// Show or hide the mouse cursor
    pub fn show_mouse(shown: bool) {
        request(native::Request::ShowMouse(shown));
    }

    /// Set the mouse cursor icon.
    pub fn set_mouse_cursor(cursor_icon: CursorIcon) {
        request(native::Request::SetMouseCursor(cursor_icon));
    }

    /// Set the application's window size.
    pub fn set_window_size(new_width: u32, new_height: u32) {
        request(native::Request::SetWindowSize { new_width, new_height });
    }

    pub fn set_window_position(new_x: u32, new_y: u32) {
        request(native::Request::SetWindowPosition { new_x, new_y });
    }

    /// Get the position of the window.
    /// TODO: implement for other platforms
    pub fn get_window_position() -> (u32, u32) {
        let d = native_display().lock().unwrap();
        d.screen_position
    }

    pub fn set_fullscreen(fullscreen: bool) {
        request(native::Request::SetFullscreen(fullscreen));
    }

    /// Changes the window's title (patter's: tf-updates.md M-2; upstream
    /// takes a title only from `Conf::window_title`, when the window is
    /// made). From any thread. The title is cleaned as [`title_text`] says.
    pub fn set_window_title(title: &str) {
        request(native::Request::SetWindowTitle(title_text(title)));
    }

    /// Get current OS clipboard value. `None` before there is a window.
    pub fn clipboard_get() -> Option<String> {
        CLIPBOARD.lock().unwrap().as_mut()?.get()
    }

    /// Save value to OS clipboard
    pub fn clipboard_set(data: &str) {
        if let Some(clipboard) = CLIPBOARD.lock().unwrap().as_mut() {
            clipboard.set(data)
        }
    }

    /// The window system the window is on (patter's: with a fallback
    /// between the two, only the backend that started knows; an
    /// application that guessed from the environment guessed wrong when a
    /// display was named and not there). `None` before a backend has
    /// reached its display.
    pub fn window_system() -> Option<WindowSystem> {
        match WINDOW_SYSTEM.load(std::sync::atomic::Ordering::Acquire) {
            1 => Some(WindowSystem::X11),
            2 => Some(WindowSystem::Wayland),
            _ => None,
        }
    }

    /// Set the position of the IME candidate window.
    /// The position is in window client coordinates (pixels).
    /// This should be called when the text cursor moves to keep the IME
    /// candidate window near the insertion point.
    pub fn set_ime_position(x: i32, y: i32) {
        request(native::Request::SetImeArea { x, y, w: 0, h: 0 });
    }

    /// Where the text cursor is: `w` by `h` at `x`, `y`, in the window's
    /// pixels. An input method shows its candidates beside it (patter's;
    /// Wayland's text-input v3 takes a rectangle). Nothing on X11, which
    /// speaks to no input method.
    pub fn set_ime_area(x: i32, y: i32, w: i32, h: i32) {
        request(native::Request::SetImeArea { x, y, w, h });
    }

    /// Enable or disable IME (Input Method Editor) for the window.
    /// When enabled, the IME will process keyboard input for CJK text input.
    /// When disabled, keyboard events are sent directly to the application,
    /// which is useful for game controls (e.g., WASD movement).
    ///
    /// # Arguments
    /// * `enabled` - `true` to enable IME (for text input), `false` to disable (for game controls)
    pub fn set_ime_enabled(enabled: bool) {
        request(native::Request::SetImeEnabled(enabled));
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Hash, Eq)]
pub enum CursorIcon {
    Default,
    Help,
    Pointer,
    Wait,
    Crosshair,
    Text,
    Move,
    NotAllowed,
    EWResize,
    NSResize,
    NESWResize,
    NWSEResize,
}

/// The longest title handed to the window system, in characters: more
/// than any title bar or task list shows.
pub const TITLE_MAX: usize = 1024;

/// A title as the window system gets it: no control characters (a NUL
/// would end it early, and upstream panicked on one; a title bar is one
/// line, and window managers and task lists show what they are given),
/// and at most [`TITLE_MAX`] characters. Titles come from programs (OSC 0
/// and 2 in a terminal), so they are not trusted to be either.
pub fn title_text(title: &str) -> String {
    title.chars().filter(|c| !c.is_control()).take(TITLE_MAX).collect()
}

/// [`title_text`] for a C function. Never fails: nothing in it is a NUL.
pub(crate) fn title_c(title: &str) -> std::ffi::CString {
    std::ffi::CString::new(title_text(title)).unwrap_or_default()
}

/// No window could be opened: why, for each window system that was tried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoWindow(pub String);

impl std::fmt::Display for NoWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "no window could be opened ({})", self.0)
    }
}

impl std::error::Error for NoWindow {}

/// Start miniquad. Returns when the window has closed, and also, with a
/// line on standard error, when none could be opened ([`try_start`] says
/// which it was).
pub fn start<F>(conf: conf::Conf, f: F)
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    if let Err(e) = try_start(conf, f) {
        eprintln!("{e}");
    }
}

/// Opens the window and runs until it closes; an error when no window
/// could be opened on the window systems `conf` asks for (patter's:
/// upstream panicked for some reasons and returned silently for others,
/// and with no X server never tried the Wayland it was to fall back to).
pub fn try_start<F>(conf: conf::Conf, f: F) -> Result<(), NoWindow>
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    let mut f = Some(f);
    let f = &mut f;
    let x11 = |f: &mut Option<F>| native::linux_x11::run(&conf, f).map_err(|e| format!("X11: {e}"));
    let wayland = |f: &mut Option<F>| {
        native::linux_wayland::run(&conf, f).ok_or_else(|| String::from("Wayland: no compositor or library to use"))
    };
    let tried = match conf.platform.linux_backend {
        conf::LinuxBackend::X11Only => x11(f),
        conf::LinuxBackend::WaylandOnly => wayland(f),
        conf::LinuxBackend::X11WithWaylandFallback => {
            x11(f).or_else(|first| wayland(f).map_err(|second| format!("{first}; {second}")))
        }
        conf::LinuxBackend::WaylandWithX11Fallback => {
            wayland(f).or_else(|first| x11(f).map_err(|second| format!("{first}; {second}")))
        }
    };
    tried.map_err(NoWindow)
}

#[cfg(test)]
mod title_tests {
    use super::*;

    #[test]
    fn a_title_holds_no_control_and_has_an_end() {
        assert_eq!(title_text("vim: notes.txt"), "vim: notes.txt");
        assert_eq!(title_text("日本語 ✓"), "日本語 ✓");
        // NUL, C0, DEL and C1 (U+009B is CSI to a terminal that shows it).
        assert_eq!(title_text("a\0b\x1b[31mc\nd\x7fe\u{9b}f"), "ab[31mcdef");
        assert_eq!(title_c("a\0b").as_bytes(), b"ab");
        let long = "é".repeat(TITLE_MAX + 50);
        assert_eq!(title_text(&long).chars().count(), TITLE_MAX);
        assert_eq!(title_text(""), "");
    }
}
