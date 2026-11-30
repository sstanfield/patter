//! The platform layer (`PLAN.md` section 9): one trait the application talks
//! to, one implementation per windowing backend. v1 has one, on miniquad
//! (X11, Wayland, macOS). The application never names miniquad except to hand
//! the [`Gpu`] context to `patter-render-miniquad`.
//!
//! Gaps in miniquad that patter works around here, and the changes that would
//! remove the workarounds, are listed in `tf-updates.md` (M-1 to M-4).

#![warn(missing_docs)]
// The rule for this crate: every `unsafe` block says why it is sound.
#![deny(clippy::undocumented_unsafe_blocks)]

#[cfg(target_os = "macos")]
mod apple;
mod backend;

use std::sync::Arc;

pub use backend::{Gpu, WindowConfig, run};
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlatformEvent {
    /// The framebuffer size changed (also when the scale factor changes).
    Resize {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// A key went down (or repeats).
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
    /// Text typed (one character).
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
    },
    /// A mouse button went up.
    MouseUp {
        /// Which.
        button: MouseButton,
        /// Position.
        x: f32,
        /// See `x`.
        y: f32,
    },
    /// The pointer moved.
    MouseMove {
        /// Position.
        x: f32,
        /// See `x`.
        y: f32,
    },
    /// The wheel or trackpad scrolled (positive y: away from the user).
    Wheel {
        /// Horizontal.
        dx: f32,
        /// Vertical.
        dy: f32,
    },
    /// The window was minimized (true) or restored.
    Minimized(bool),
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
    /// Where an input method should show its window.
    fn set_ime_position(&mut self, x: i32, y: i32);
    /// Closes the window (after a [`PlatformEvent::QuitRequested`], or on its own).
    fn quit(&mut self);
    /// A waker for other threads.
    fn waker(&self) -> Waker;
    /// The clipboard.
    fn clipboard(&mut self) -> &mut dyn Clipboard;
    /// Opens a URL in the user's browser.
    fn open_url(&mut self, url: &str);
    /// Resizes the window so its content is `width` × `height` framebuffer
    /// pixels (best effort; a resize event follows if it changed).
    fn set_content_size(&mut self, width: u32, height: u32);
}

/// The scale factor a new window will most likely have (the main screen's
/// on macOS; 1 elsewhere, where it is only known once the window exists).
pub fn initial_scale() -> f32 {
    #[cfg(target_os = "macos")]
    return apple::main_screen_scale();
    #[cfg(not(target_os = "macos"))]
    1.0
}

/// The application, driven by the platform.
pub trait App {
    /// An event.
    fn event(&mut self, ev: PlatformEvent, platform: &mut dyn Platform);
    /// Draw a frame (after events, a wake, or every vsync in the
    /// non-blocking loop). Must always draw: the back buffer is not kept.
    fn draw(&mut self, platform: &mut dyn Platform);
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
