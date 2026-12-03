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
#![allow(
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::unused_unit,
    clippy::identity_op,
    clippy::missing_safety_doc
)]
// What clippy says of upstream's code beyond the lints upstream allowed
// itself (above). Each line here is a debt: the review of this crate
// (D-102) removes them one by one, with the code they hide.
#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    clippy::unnecessary_map_or,
    clippy::needless_range_loop,
    clippy::mut_from_ref,
    clippy::result_large_err,
    clippy::missing_transmute_annotations,
    clippy::macro_metavars_in_unsafe,
    clippy::collapsible_match,
    clippy::unnecessary_unwrap
)]

pub mod conf;
mod event;
pub mod fs;
pub mod graphics;
pub mod native;
use std::collections::HashMap;
use std::ops::{Index, IndexMut};

#[cfg(feature = "log-impl")]
pub mod log;

pub use event::*;

pub use graphics::*;

mod default_icon;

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

    pub fn remove(&mut self, id: usize) -> T {
        // Let it crash if the resource is not found
        self.resources.remove(&id).unwrap()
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

pub mod date {
    pub fn now() -> f64 {
        use std::time::SystemTime;

        let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_else(|e| panic!("{}", e));
        time.as_secs_f64()
    }
}

pub type Context = dyn RenderingBackend;

use std::sync::{Mutex, OnceLock};

static NATIVE_DISPLAY: OnceLock<Mutex<native::NativeDisplayData>> = OnceLock::new();

fn set_display(display: native::NativeDisplayData) {
    NATIVE_DISPLAY.set(Mutex::new(display)).unwrap_or_else(|_| panic!("NATIVE_DISPLAY already set"));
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
    /// Capture mouse cursor to the current window
    /// On desktop this will bound cursor to windows border
    /// NOTICE: on desktop cursor will not be automatically released after window lost focus
    ///         so set_cursor_grab(false) on window's focus lost is recommended.
    /// TODO: implement window focus events
    pub fn set_cursor_grab(grab: bool) {
        request(native::Request::SetCursorGrab(grab));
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

    /// Get current OS clipboard value
    pub fn clipboard_get() -> Option<String> {
        let mut d = native_display().lock().unwrap();
        d.clipboard.get()
    }

    /// Save value to OS clipboard
    pub fn clipboard_set(data: &str) {
        let mut d = native_display().lock().unwrap();
        d.clipboard.set(data)
    }
    pub fn dropped_file_count() -> usize {
        let d = native_display().lock().unwrap();
        d.dropped_files.bytes.len()
    }
    pub fn dropped_file_bytes(index: usize) -> Option<Vec<u8>> {
        let d = native_display().lock().unwrap();
        d.dropped_files.bytes.get(index).cloned()
    }
    pub fn dropped_file_path(index: usize) -> Option<std::path::PathBuf> {
        let d = native_display().lock().unwrap();
        d.dropped_files.paths.get(index).cloned()
    }

    /// Show/hide onscreen keyboard.
    /// Only works on Android right now.
    pub fn show_keyboard(show: bool) {
        request(native::Request::ShowKeyboard(show));
    }

    /// Set the position of the IME candidate window.
    /// The position is in window client coordinates (pixels).
    /// This should be called when the text cursor moves to keep the IME
    /// candidate window near the insertion point.
    pub fn set_ime_position(x: i32, y: i32) {
        request(native::Request::SetImePosition { x, y });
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

/// Start miniquad.
pub fn start<F>(conf: conf::Conf, f: F)
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    let mut f = Some(f);
    let f = &mut f;
    match conf.platform.linux_backend {
        conf::LinuxBackend::X11Only => native::linux_x11::run(&conf, f).expect("X11 backend failed"),
        conf::LinuxBackend::WaylandOnly => native::linux_wayland::run(&conf, f).expect("Wayland backend failed"),
        conf::LinuxBackend::X11WithWaylandFallback => {
            if let Err(err) = native::linux_x11::run(&conf, f) {
                eprintln!("{err:?}");
                eprintln!("Failed to initialize through X11! Trying wayland instead");
                native::linux_wayland::run(&conf, f);
            }
        }
        conf::LinuxBackend::WaylandWithX11Fallback => {
            if native::linux_wayland::run(&conf, f).is_none() {
                eprintln!("Failed to initialize through wayland! Trying X11 instead");
                native::linux_x11::run(&conf, f).unwrap()
            }
        }
    }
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
