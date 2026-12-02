//! The platform layer (`PLAN.md` section 9): one trait the application talks
//! to, one implementation per windowing backend:
//!
//! - macOS: native AppKit (`macos.rs`, decision D-52), drawing with Metal
//!   ([`Gpu::Metal`], for `patter-render-metal`).
//! - X11 and Wayland: miniquad (`mq.rs`), drawing with OpenGL ([`Gpu::Gl`],
//!   for `patter-render-miniquad`). Also on macOS with
//!   [`WindowConfig::miniquad`] (`PATTER_BACKEND=miniquad`), as a fallback.
//!
//! Gaps in miniquad that patter works around, and the changes that would
//! remove the workarounds, are listed in `tf-updates.md` (M-1 to M-8).

#![warn(missing_docs)]
// The rule for this crate: every `unsafe` block says why it is sound.
#![deny(clippy::undocumented_unsafe_blocks)]

#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "macos")]
mod macos;
mod mq;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11_primary;

use std::sync::Arc;

#[cfg(target_os = "macos")]
pub use objc2_quartz_core;

/// The drawing context the window comes with, for the renderer that goes
/// with its backend.
pub enum Gpu {
    /// miniquad's OpenGL context, for `patter-render-miniquad`.
    Gl(Box<dyn miniquad::RenderingBackend>),
    /// The window's Metal layer, for `patter-render-metal`.
    #[cfg(target_os = "macos")]
    Metal(MetalSurface),
}

/// How to open the window.
#[derive(Clone, Debug)]
pub struct WindowConfig {
    /// Initial title.
    pub title: String,
    /// Initial size in logical pixels.
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// Linux: prefer Wayland (else X11, falling back to Wayland).
    pub wayland: bool,
    /// miniquad only: wait for events instead of drawing every vsync.
    /// `None`: where waking from another thread works (macOS; see
    /// tf-updates.md M-1).
    pub blocking: Option<bool>,
    /// macOS: use the miniquad backend (OpenGL) instead of the native one.
    pub miniquad: bool,
    /// X11: the window class (instance and class name); Wayland: the app
    /// id. Desktop entries match windows by it (`StartupWMClass`).
    pub class: String,
}

impl Default for WindowConfig {
    fn default() -> Self {
        WindowConfig {
            title: String::from("patter"),
            width: 800,
            height: 600,
            wayland: false,
            blocking: None,
            miniquad: false,
            class: String::from("patter"),
        }
    }
}

/// The window system a window opened with `cfg` uses, for the About
/// window: `AppKit`, or what miniquad picks (`X11` or `Wayland` on Linux:
/// the preferred one if its display is reachable, else the other).
pub fn window_system(cfg: &WindowConfig) -> &'static str {
    if cfg!(target_os = "macos") {
        return if cfg.miniquad { "AppKit through miniquad" } else { "AppKit" };
    }
    if mq::x11_will_be_used(cfg.wayland) { "X11" } else { "Wayland" }
}

/// Opens the window and runs until it closes. `make` builds the application
/// once the window and its drawing context exist.
pub fn run(cfg: WindowConfig, make: impl FnOnce(&mut dyn Platform, Gpu) -> Box<dyn App> + 'static) {
    #[cfg(target_os = "macos")]
    if !cfg.miniquad {
        return macos::run(cfg, make);
    }
    mq::run(cfg, make)
}

/// A window's Metal layer, for `patter-render-metal` (macOS).
#[cfg(target_os = "macos")]
pub struct MetalSurface {
    /// The layer (the renderer sets its device and pixel format).
    pub layer: objc2::rc::Retained<objc2_quartz_core::CAMetalLayer>,
    /// False while the window cannot be seen (minimized, covered): asking
    /// for a drawable then may block for a second, so frames are not drawn.
    pub visible: Arc<std::sync::atomic::AtomicBool>,
    /// True while the user resizes the window: frames are presented in step
    /// with AppKit's resize (`presentsWithTransaction`).
    pub live_resize: Arc<std::sync::atomic::AtomicBool>,
}
/// The miniquad version patter's backends are built against.
pub use miniquad;

/// A key, independent of the windowing library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// A printable key, as the character it produces without Shift
    /// (letters lower case). Used for Ctrl and Cmd chords; typed text arrives
    /// as [`PlatformEvent::Text`].
    Char(char),
    /// Return.
    Enter,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Escape.
    Escape,
    /// Arrows.
    Up,
    /// See `Up`.
    Down,
    /// See `Up`.
    Left,
    /// See `Up`.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Insert.
    Insert,
    /// Delete.
    Delete,
    /// F1 to F25.
    F(u8),
    /// Keypad digit.
    KpDigit(u8),
    /// Keypad `.`.
    KpDecimal,
    /// Keypad `/`.
    KpDivide,
    /// Keypad `*`.
    KpMultiply,
    /// Keypad `-`.
    KpSubtract,
    /// Keypad `+`.
    KpAdd,
    /// Keypad Enter.
    KpEnter,
    /// Keypad `=`.
    KpEqual,
    /// A modifier key on its own.
    Modifier,
    /// Anything else.
    Other,
}

/// Modifier keys held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    /// Shift.
    pub shift: bool,
    /// Control.
    pub ctrl: bool,
    /// Alt (Option on macOS).
    pub alt: bool,
    /// Super (Cmd on macOS).
    pub logo: bool,
    /// The left Alt/Option key is down, where the platform can tell the two
    /// apart (the native macOS window). Both false: not known.
    pub left_alt: bool,
    /// The right Alt/Option key is down (see `left_alt`).
    pub right_alt: bool,
}

impl Mods {
    /// The same modifiers without which Alt key is down (for comparing
    /// with keybindings, which do not say).
    pub fn sideless(self) -> Mods {
        Mods { left_alt: false, right_alt: false, ..self }
    }
}

/// Mouse buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Left.
    Left,
    /// Middle.
    Middle,
    /// Right.
    Right,
    /// Another button.
    Other,
}

/// Mouse cursor shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CursorIcon {
    /// The arrow.
    Default,
    /// The text I-beam.
    Text,
    /// The hand (over a link).
    Pointer,
}

/// What happened. Coordinates are framebuffer pixels on every platform.
#[derive(Clone, Debug, PartialEq)]
pub enum PlatformEvent {
    /// The framebuffer size changed (also when the scale factor changes).
    Resize {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// A key went down (or repeats). [`App::event`] returns whether the
    /// application used it: then its text is not typed and an input method
    /// does not see it.
    Key {
        /// Which.
        key: KeyCode,
        /// Modifiers held.
        mods: Mods,
        /// An auto-repeat.
        repeat: bool,
    },
    /// A key went up.
    KeyUp {
        /// Which.
        key: KeyCode,
        /// Modifiers held.
        mods: Mods,
    },
    /// Text typed (one character): a key's own text, or text an input
    /// method committed.
    Text {
        /// The character.
        ch: char,
        /// Modifiers held.
        mods: Mods,
    },
    /// A mouse button went down.
    MouseDown {
        /// Which.
        button: MouseButton,
        /// Position.
        x: f32,
        /// See `x`.
        y: f32,
        /// Modifiers held.
        mods: Mods,
    },
    /// A mouse button went up.
    MouseUp {
        /// Which.
        button: MouseButton,
        /// Position.
        x: f32,
        /// See `x`.
        y: f32,
        /// Modifiers held.
        mods: Mods,
    },
    /// The pointer moved.
    MouseMove {
        /// Position.
        x: f32,
        /// See `x`.
        y: f32,
        /// Modifiers held.
        mods: Mods,
    },
    /// The wheel or trackpad scrolled (positive y: away from the user), in
    /// notches of a wheel: a trackpad gives fractions. Each backend converts
    /// its own units.
    Wheel {
        /// Horizontal.
        dx: f32,
        /// Vertical.
        dy: f32,
        /// Modifiers held.
        mods: Mods,
    },
    /// The text an input method is composing (shown at the cursor, not yet
    /// typed); empty when composition ends.
    Preedit(String),
    /// The window gained (true) or lost the keyboard focus.
    Focus(bool),
    /// The user asked to close the window. Call [`Platform::quit`] to close it.
    QuitRequested,
}

/// Which clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClipboardKind {
    /// The clipboard (Ctrl+Shift+C / Cmd+C).
    Clipboard,
    /// The primary selection (select, then middle-click).
    Primary,
}

/// The clipboard (`PLAN.md` 10.1). Implementations keep the last text set
/// for each kind in memory, so copy and paste inside the terminal work even
/// when the system clipboard is unreachable.
pub trait Clipboard {
    /// Sets the text.
    fn set(&mut self, kind: ClipboardKind, text: &str);
    /// Gets the text, if any.
    fn get(&mut self, kind: ClipboardKind) -> Option<String>;
    /// True where the system really has a primary selection.
    fn has_primary(&self) -> bool;
}

/// Wakes the main thread (makes it call [`App::draw`]) from any thread.
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    /// A waker calling `f`.
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> Waker {
        Waker(Arc::new(f))
    }

    /// Wakes the main thread.
    pub fn wake(&self) {
        (self.0)();
    }
}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Waker")
    }
}

/// What the application can ask of the platform.
pub trait Platform {
    /// Framebuffer pixels per logical pixel (2 on a Retina display).
    fn dpi_scale(&self) -> f32;
    /// The framebuffer size in pixels.
    fn framebuffer_size(&self) -> (u32, u32);
    /// The window title.
    fn set_title(&mut self, title: &str);
    /// The mouse cursor shape.
    fn set_cursor_icon(&mut self, icon: CursorIcon);
    /// The cursor cell (framebuffer pixels: left, top, width, height), where
    /// an input method shows its candidates.
    fn set_ime_area(&mut self, x: i32, y: i32, w: u32, h: u32);
    /// Closes the window (after a [`PlatformEvent::QuitRequested`], or on its own).
    fn quit(&mut self);
    /// A waker for other threads.
    fn waker(&self) -> Waker;
    /// The clipboard.
    fn clipboard(&mut self) -> &mut dyn Clipboard;
    /// Opens a URL in the user's browser.
    fn open_url(&mut self, url: &str);
    /// Opens a local file or directory (an absolute path) with what the
    /// system uses for it; with `reveal`, shows it in the file manager
    /// instead, which never runs it.
    fn open_path(&mut self, path: &std::path::Path, reveal: bool);
    /// Resizes the window so its content is `width` × `height` framebuffer
    /// pixels (best effort; a resize event follows if it changed).
    fn set_content_size(&mut self, width: u32, height: u32);
}

/// The scale factor a new window will most likely have (the main screen's
/// on macOS; 1 elsewhere, where it is only known once the window exists).
pub fn initial_scale() -> f32 {
    #[cfg(target_os = "macos")]
    return macos::main_screen_scale();
    #[cfg(not(target_os = "macos"))]
    1.0
}

/// The user's locale from the system's settings, where the system has one
/// apart from the environment (macOS: `en_US`, `de_CH`): what a program
/// started from the Finder or the Dock, with no `LANG`, should run in.
pub fn system_locale() -> Option<String> {
    #[cfg(target_os = "macos")]
    return macos::system_locale();
    #[cfg(not(target_os = "macos"))]
    None
}

/// The application, driven by the platform.
pub trait App {
    /// An event. For [`PlatformEvent::Key`], true if the application used
    /// the key (the platform then drops the key's text and keeps it from
    /// input methods); ignored for other events.
    fn event(&mut self, ev: PlatformEvent, platform: &mut dyn Platform) -> bool;
    /// Draw a frame (after events, a wake, or every vsync in the
    /// non-blocking loop). Must always draw: the back buffer is not kept.
    fn draw(&mut self, platform: &mut dyn Platform);
}

/// Characters a key's text carries that are not text: control characters
/// (the key event covers them) and the private-use characters macOS gives
/// arrows and function keys.
pub(crate) fn is_function_key_char(ch: char) -> bool {
    ch.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&ch)
}

/// Opens `url` with the system's opener (`open`, `xdg-open`), without
/// waiting for it and without leaving a zombie. A URL starting with `-`
/// would be read as an option, so it is refused.
pub(crate) fn open_url_with(opener: &'static str, url: &str) {
    if url.starts_with('-') || url.is_empty() {
        return;
    }
    spawn_opener(opener, &[url.as_ref()]);
}

/// The opener's command line for a local path: the program and its
/// arguments. Revealing is `open -R` on macOS (selects it in the Finder)
/// and opening the directory it is in elsewhere. `None` for a path that is
/// not absolute (it could be read as an option) or has nothing to show.
pub(crate) fn path_opener(
    macos: bool,
    path: &std::path::Path,
    reveal: bool,
) -> Option<(&'static str, Vec<&std::ffi::OsStr>)> {
    if !path.is_absolute() {
        return None;
    }
    Some(match (macos, reveal) {
        (true, true) => ("open", vec!["-R".as_ref(), path.as_os_str()]),
        (true, false) => ("open", vec![path.as_os_str()]),
        (false, true) => ("xdg-open", vec![path.parent()?.as_os_str()]),
        (false, false) => ("xdg-open", vec![path.as_os_str()]),
    })
}

/// [`Platform::open_path`] for both backends.
pub(crate) fn open_path(path: &std::path::Path, reveal: bool) {
    if let Some((opener, args)) = path_opener(cfg!(target_os = "macos"), path, reveal) {
        spawn_opener(opener, &args);
    }
}

fn spawn_opener(opener: &'static str, args: &[&std::ffi::OsStr]) {
    let child = std::process::Command::new(opener)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        let _ = std::thread::Builder::new().name("patter-open".into()).spawn(move || child.wait());
    }
}

/// A clipboard that only lives in memory (where the system one is out of reach).
#[derive(Clone, Debug, Default)]
pub struct MemoryClipboard {
    clipboard: Option<String>,
    primary: Option<String>,
}

impl Clipboard for MemoryClipboard {
    fn set(&mut self, kind: ClipboardKind, text: &str) {
        match kind {
            ClipboardKind::Clipboard => self.clipboard = Some(text.to_string()),
            ClipboardKind::Primary => self.primary = Some(text.to_string()),
        }
    }

    fn get(&mut self, kind: ClipboardKind) -> Option<String> {
        match kind {
            ClipboardKind::Clipboard => self.clipboard.clone(),
            ClipboardKind::Primary => self.primary.clone(),
        }
    }

    fn has_primary(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Opening a path runs the opener on it; revealing never hands the
    /// file itself to something that opens it. Only absolute paths (a
    /// relative one could start with `-`).
    #[test]
    fn opener_command_lines() {
        let args = |mac, p: &'static str, reveal| {
            path_opener(mac, Path::new(p), reveal)
                .map(|(o, a)| (o, a.iter().map(|s| s.to_str().unwrap()).collect::<Vec<_>>()))
        };
        assert_eq!(args(true, "/tmp/a.txt", false), Some(("open", vec!["/tmp/a.txt"])));
        assert_eq!(args(true, "/tmp/x.command", true), Some(("open", vec!["-R", "/tmp/x.command"])));
        assert_eq!(args(false, "/tmp/a.txt", false), Some(("xdg-open", vec!["/tmp/a.txt"])));
        assert_eq!(args(false, "/tmp/x.desktop", true), Some(("xdg-open", vec!["/tmp"])));
        assert_eq!(args(false, "/", true), None);
        for mac in [true, false] {
            assert_eq!(args(mac, "-R", false), None);
            assert_eq!(args(mac, "relative/file", true), None);
        }
    }
}
