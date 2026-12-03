#![allow(dead_code)]

use std::sync::mpsc;

#[derive(Default)]
pub(crate) struct DroppedFiles {
    pub paths: Vec<std::path::PathBuf>,
    pub bytes: Vec<Vec<u8>>,
}
pub(crate) struct NativeDisplayData {
    pub screen_width: i32,
    pub screen_height: i32,
    pub screen_position: (u32, u32),
    pub dpi_scale: f32,
    pub high_dpi: bool,
    pub quit_requested: bool,
    pub quit_ordered: bool,
    pub native_requests: mpsc::Sender<Request>,
    pub clipboard: Box<dyn Clipboard>,
    pub dropped_files: DroppedFiles,
    pub blocking_event_loop: bool,
}

impl NativeDisplayData {
    pub fn new(
        screen_width: i32,
        screen_height: i32,
        native_requests: mpsc::Sender<Request>,
        clipboard: Box<dyn Clipboard>,
    ) -> NativeDisplayData {
        NativeDisplayData {
            screen_width,
            screen_height,
            screen_position: (0, 0),
            dpi_scale: 1.,
            high_dpi: false,
            quit_requested: false,
            quit_ordered: false,
            native_requests,
            clipboard,
            dropped_files: Default::default(),
            blocking_event_loop: false,
        }
    }
}

#[derive(Debug)]
pub(crate) enum Request {
    ShowMouse(bool),
    SetMouseCursor(crate::CursorIcon),
    SetWindowSize { new_width: u32, new_height: u32 },
    SetWindowPosition { new_x: u32, new_y: u32 },
    SetFullscreen(bool),
    SetWindowTitle(String),
    SetImePosition { x: i32, y: i32 },
    SetImeEnabled(bool),
}

pub trait Clipboard: Send + Sync {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, string: &str);
}

pub mod module;

pub mod linux_x11;

pub mod linux_wayland;

pub mod egl;

pub(crate) mod wake;

/// The keyboard focus as the application was last told: it hears of
/// changes only (`EventHandler::window_focus_event`).
#[derive(Default)]
pub(crate) struct Focus(Option<bool>);

impl Focus {
    /// The window system says the window has the focus (or not): the value
    /// to pass on, if it is news.
    pub(crate) fn set(&mut self, focused: bool) -> Option<bool> {
        if self.0 == Some(focused) {
            return None;
        }
        self.0 = Some(focused);
        Some(focused)
    }
}

#[cfg(test)]
mod focus_tests {
    use super::Focus;

    #[test]
    fn only_changes_of_focus_are_passed_on() {
        let mut f = Focus::default();
        // The first word is news, whichever it is.
        assert_eq!(f.set(false), Some(false));
        assert_eq!(f.set(false), None);
        assert_eq!(f.set(true), Some(true));
        assert_eq!(f.set(true), None);
        assert_eq!(f.set(false), Some(false));
        assert_eq!(Focus::default().set(true), Some(true));
    }
}

pub mod gl;
