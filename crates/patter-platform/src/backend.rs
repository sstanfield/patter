//! The miniquad implementation of the platform.

use miniquad::conf::{Conf, LinuxBackend, Platform as MqConf};
use miniquad::{EventHandler, KeyCode as MqKey, KeyMods, RenderingBackend};

use crate::{
    App, Clipboard, ClipboardKind, CursorIcon, KeyCode, MemoryClipboard, Mods, MouseButton, Platform, PlatformEvent,
    Waker,
};

/// The rendering context, for `patter-render-miniquad`.
pub struct Gpu {
    /// miniquad's backend (OpenGL here; Metal later).
    pub backend: Box<dyn RenderingBackend>,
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
    /// Wait for events instead of drawing every vsync. `None`: where waking
    /// from another thread works (macOS now; see tf-updates.md M-1).
    pub blocking: Option<bool>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        WindowConfig { title: String::from("patter"), width: 800, height: 600, wayland: false, blocking: None }
    }
}

/// True if the blocking event loop can be woken from other threads here.
fn wake_works() -> bool {
    cfg!(target_os = "macos")
}

/// Opens the window and runs until it closes. `make` builds the application
/// once the window and its context exist.
pub fn run(cfg: WindowConfig, make: impl FnOnce(&mut dyn Platform, Gpu) -> Box<dyn App> + 'static) {
    let blocking = cfg.blocking.unwrap_or_else(wake_works);
    let platform = MqConf {
        blocking_event_loop: blocking,
        swap_interval: Some(1),
        linux_backend: if cfg.wayland {
            LinuxBackend::WaylandWithX11Fallback
        } else {
            LinuxBackend::X11WithWaylandFallback
        },
        apple_gfx_api: miniquad::conf::AppleGfxApi::OpenGl,
        ..Default::default()
    };
    let conf = Conf {
        window_title: cfg.title.clone(),
        window_width: cfg.width as i32,
        window_height: cfg.height as i32,
        high_dpi: true,
        window_resizable: true,
        platform,
        ..Default::default()
    };
    let mut make = Some(make);
    miniquad::start(conf, move || {
        let mut plat = MqPlatform { clipboard: SystemClipboard::default(), title: cfg.title };
        let gpu = Gpu { backend: miniquad::window::new_rendering_backend() };
        let app = (make.take().unwrap())(&mut plat, gpu);
        Box::new(Stage { app, plat })
    });
}

struct MqPlatform {
    clipboard: SystemClipboard,
    title: String,
}

/// The system clipboard: miniquad's on X11 and Wayland; `pbcopy`/`pbpaste` on
/// macOS, where miniquad's is a stub (tf-updates.md M-5). The primary
/// selection lives in memory until M5. The last text set is remembered, so
/// paste inside patter works even if the system clipboard fails.
#[derive(Default)]
struct SystemClipboard {
    memory: MemoryClipboard,
}

impl Clipboard for SystemClipboard {
    fn set(&mut self, kind: ClipboardKind, text: &str) {
        self.memory.set(kind, text);
        if kind == ClipboardKind::Clipboard {
            if cfg!(target_os = "macos") {
                pipe_to("pbcopy", text);
            } else {
                miniquad::window::clipboard_set(text);
            }
        }
    }

    fn get(&mut self, kind: ClipboardKind) -> Option<String> {
        if kind == ClipboardKind::Clipboard {
            let system = if cfg!(target_os = "macos") {
                std::process::Command::new("pbpaste")
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| String::from_utf8(o.stdout).ok())
            } else {
                miniquad::window::clipboard_get()
            };
            if system.is_some() {
                return system;
            }
        }
        self.memory.get(kind)
    }

    fn has_primary(&self) -> bool {
        false
    }
}

/// Runs `program` with `text` on its standard input.
fn pipe_to(program: &str, text: &str) {
    use std::io::Write;
    let child = std::process::Command::new(program)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

impl Platform for MqPlatform {
    fn dpi_scale(&self) -> f32 {
        miniquad::window::dpi_scale()
    }

    fn framebuffer_size(&self) -> (u32, u32) {
        let (w, h) = miniquad::window::screen_size();
        (w.max(1.0) as u32, h.max(1.0) as u32)
    }

    fn set_title(&mut self, title: &str) {
        if title == self.title {
            return;
        }
        self.title = title.to_string();
        // miniquad cannot change the title (tf-updates.md M-2): macOS only for now.
        #[cfg(target_os = "macos")]
        crate::apple::set_title(title);
    }

    fn set_cursor_icon(&mut self, icon: CursorIcon) {
        miniquad::window::set_mouse_cursor(match icon {
            CursorIcon::Default => miniquad::CursorIcon::Default,
            CursorIcon::Text => miniquad::CursorIcon::Text,
            CursorIcon::Pointer => miniquad::CursorIcon::Pointer,
        });
    }

    fn set_ime_position(&mut self, x: i32, y: i32) {
        miniquad::window::set_ime_position(x, y);
    }

    fn quit(&mut self) {
        miniquad::window::order_quit();
    }

    fn waker(&self) -> Waker {
        Waker::new(|| {
            miniquad::window::schedule_update();
            #[cfg(target_os = "macos")]
            crate::apple::post_wake_event();
        })
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }

    fn open_url(&mut self, url: &str) {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = std::process::Command::new(opener)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

struct Stage {
    app: Box<dyn App>,
    plat: MqPlatform,
}

fn mods(m: KeyMods) -> Mods {
    Mods { shift: m.shift, ctrl: m.ctrl, alt: m.alt, logo: m.logo }
}

/// A platform-neutral key for a miniquad key code (X11 keysyms: printable
/// keys are their ASCII code).
pub(crate) fn key(k: MqKey) -> KeyCode {
    use MqKey as K;
    match k {
        K::Enter => KeyCode::Enter,
        K::Tab => KeyCode::Tab,
        K::Backspace => KeyCode::Backspace,
        K::Escape => KeyCode::Escape,
        K::Up => KeyCode::Up,
        K::Down => KeyCode::Down,
        K::Left => KeyCode::Left,
        K::Right => KeyCode::Right,
        K::Home => KeyCode::Home,
        K::End => KeyCode::End,
        K::PageUp => KeyCode::PageUp,
        K::PageDown => KeyCode::PageDown,
        K::Insert => KeyCode::Insert,
        K::Delete => KeyCode::Delete,
        K::F1 => KeyCode::F(1),
        K::F2 => KeyCode::F(2),
        K::F3 => KeyCode::F(3),
        K::F4 => KeyCode::F(4),
        K::F5 => KeyCode::F(5),
        K::F6 => KeyCode::F(6),
        K::F7 => KeyCode::F(7),
        K::F8 => KeyCode::F(8),
        K::F9 => KeyCode::F(9),
        K::F10 => KeyCode::F(10),
        K::F11 => KeyCode::F(11),
        K::F12 => KeyCode::F(12),
        K::Kp0 => KeyCode::KpDigit(0),
        K::Kp1 => KeyCode::KpDigit(1),
        K::Kp2 => KeyCode::KpDigit(2),
        K::Kp3 => KeyCode::KpDigit(3),
        K::Kp4 => KeyCode::KpDigit(4),
        K::Kp5 => KeyCode::KpDigit(5),
        K::Kp6 => KeyCode::KpDigit(6),
        K::Kp7 => KeyCode::KpDigit(7),
        K::Kp8 => KeyCode::KpDigit(8),
        K::Kp9 => KeyCode::KpDigit(9),
        K::KpDecimal => KeyCode::KpDecimal,
        K::KpDivide => KeyCode::KpDivide,
        K::KpMultiply => KeyCode::KpMultiply,
        K::KpSubtract => KeyCode::KpSubtract,
        K::KpAdd => KeyCode::KpAdd,
        K::KpEnter => KeyCode::KpEnter,
        K::KpEqual => KeyCode::KpEqual,
        K::LeftShift
        | K::RightShift
        | K::LeftControl
        | K::RightControl
        | K::LeftAlt
        | K::RightAlt
        | K::LeftSuper
        | K::RightSuper => KeyCode::Modifier,
        k => {
            let v = k as u16;
            if (0x20..0x7f).contains(&v) {
                KeyCode::Char((v as u8 as char).to_ascii_lowercase())
            } else {
                KeyCode::Other
            }
        }
    }
}

fn button(b: miniquad::MouseButton) -> MouseButton {
    match b {
        miniquad::MouseButton::Left => MouseButton::Left,
        miniquad::MouseButton::Middle => MouseButton::Middle,
        miniquad::MouseButton::Right => MouseButton::Right,
        _ => MouseButton::Other,
    }
}

impl Stage {
    fn send(&mut self, ev: PlatformEvent) {
        self.app.event(ev, &mut self.plat);
    }
}

impl EventHandler for Stage {
    fn update(&mut self) {}

    fn draw(&mut self) {
        self.app.draw(&mut self.plat);
    }

    fn resize_event(&mut self, width: f32, height: f32) {
        self.send(PlatformEvent::Resize { width: width.max(1.0) as u32, height: height.max(1.0) as u32 });
    }

    fn mouse_motion_event(&mut self, x: f32, y: f32) {
        self.send(PlatformEvent::MouseMove { x, y });
    }

    fn mouse_wheel_event(&mut self, dx: f32, dy: f32) {
        self.send(PlatformEvent::Wheel { dx, dy });
    }

    fn mouse_button_down_event(&mut self, b: miniquad::MouseButton, x: f32, y: f32) {
        self.send(PlatformEvent::MouseDown { button: button(b), x, y });
    }

    fn mouse_button_up_event(&mut self, b: miniquad::MouseButton, x: f32, y: f32) {
        self.send(PlatformEvent::MouseUp { button: button(b), x, y });
    }

    fn char_event(&mut self, ch: char, m: KeyMods, _repeat: bool) {
        // Control characters arrive as key events too, and macOS sends arrows
        // and function keys in the private use area.
        if ch.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&ch) {
            return;
        }
        self.send(PlatformEvent::Text { ch, mods: mods(m) });
    }

    fn key_down_event(&mut self, k: MqKey, m: KeyMods, repeat: bool) {
        self.send(PlatformEvent::Key { key: key(k), mods: mods(m), repeat });
    }

    fn key_up_event(&mut self, k: MqKey, m: KeyMods) {
        self.send(PlatformEvent::KeyUp { key: key(k), mods: mods(m) });
    }

    fn window_minimized_event(&mut self) {
        self.send(PlatformEvent::Minimized(true));
    }

    fn window_restored_event(&mut self) {
        self.send(PlatformEvent::Minimized(false));
    }

    fn quit_requested_event(&mut self) {
        // The application decides (it may ask first); it calls `quit`.
        miniquad::window::cancel_quit();
        self.send(PlatformEvent::QuitRequested);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_keys_are_lower_case_characters() {
        assert_eq!(key(MqKey::A), KeyCode::Char('a'));
        assert_eq!(key(MqKey::Key1), KeyCode::Char('1'));
        assert_eq!(key(MqKey::Space), KeyCode::Char(' '));
        assert_eq!(key(MqKey::LeftBracket), KeyCode::Char('['));
        assert_eq!(key(MqKey::Equal), KeyCode::Char('='));
        assert_eq!(key(MqKey::F5), KeyCode::F(5));
        assert_eq!(key(MqKey::LeftControl), KeyCode::Modifier);
        assert_eq!(key(MqKey::Kp7), KeyCode::KpDigit(7));
    }
}
