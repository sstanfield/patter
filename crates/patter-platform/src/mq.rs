//! The miniquad backend: X11 and Wayland, drawing with OpenGL. Linux only
//! (macOS has its own backend, `macos.rs`).

use miniquad::conf::{Conf, LinuxBackend, Platform as MqConf};
use miniquad::{EventHandler, KeyCode as MqKey, KeyMods};

use crate::{
    App, Clipboard, ClipboardKind, CursorIcon, Gpu, KeyCode, MemoryClipboard, Mods, MouseButton, Platform,
    PlatformEvent, Waker, WindowConfig, WindowIcon,
};

/// Whether the event loop waits for events and wakes, unless told
/// (`WindowConfig::blocking`, `PATTER_BLOCKING=1` or `0`): it does, on X11
/// and on Wayland, so that an idle patter uses no CPU. patter's miniquad
/// can be woken from other threads (`patter-miniquad`'s `native/wake.rs`,
/// D-105); Wayland drew every vsync by default until the waiting loop had
/// been run under a compositor (sway, `tests/wayland.rs`), and its frames
/// now wait for the compositor in either loop (D-119).
const WAITS_BY_DEFAULT: bool = true;

/// miniquad's configuration for `cfg`.
/// Which of X11 and Wayland the window lands on is only known once it is
/// open (one is the fallback of the other), so the configuration says
/// whether the loop waits for each.
fn mq_conf(cfg: &WindowConfig) -> Conf {
    let platform = MqConf {
        blocking_event_loop: cfg.blocking.unwrap_or(WAITS_BY_DEFAULT),
        wayland_blocking_event_loop: Some(cfg.blocking.unwrap_or(WAITS_BY_DEFAULT)),
        swap_interval: Some(1),
        linux_backend: if cfg.wayland {
            LinuxBackend::WaylandWithX11Fallback
        } else {
            LinuxBackend::X11WithWaylandFallback
        },
        // miniquad wants it for the program's life (one window, once).
        linux_wm_class: Box::leak(cfg.class.clone().into_boxed_str()),
        ..Default::default()
    };
    Conf {
        window_title: cfg.title.clone(),
        window_width: cfg.width as i32,
        window_height: cfg.height as i32,
        high_dpi: true,
        window_resizable: true,
        icon: cfg.icon.as_ref().and_then(mq_icon),
        platform,
        ..Default::default()
    }
}

/// miniquad's icon for `icon`; `None` if a size has the wrong number of
/// bytes (no icon rather than a panic).
fn mq_icon(icon: &WindowIcon) -> Option<miniquad::conf::Icon> {
    Some(miniquad::conf::Icon {
        small: icon.small.try_into().ok()?,
        medium: icon.medium.try_into().ok()?,
        big: icon.big.try_into().ok()?,
    })
}

/// Opens the window and runs until it closes. `make` builds the application
/// once the window and its context exist.
pub fn run(cfg: WindowConfig, make: impl FnOnce(&mut dyn Platform, Gpu) -> Box<dyn App> + 'static) {
    let conf = mq_conf(&cfg);
    let guess = x11_will_be_used(cfg.wayland);
    let mut make = Some(make);
    let ran = miniquad::try_start(conf, move || {
        // The window is open: miniquad knows which system it is on. (The
        // guess from the environment is wrong when a display is named and
        // not there; it used to decide the order of key and text, the
        // wheel's unit and whether PRIMARY is connected.)
        let text_first = match miniquad::window::window_system() {
            Some(system) => system == miniquad::WindowSystem::X11,
            None => guess,
        };
        // X11: PRIMARY through a connection of patter's own.
        let clipboard = SystemClipboard {
            primary: if text_first { crate::x11_primary::X11Primary::connect() } else { None },
            ..SystemClipboard::default()
        };
        let mut plat = MqPlatform { clipboard, title: cfg.title };
        let gpu = Gpu::Gl(miniquad::window::new_rendering_backend());
        let app = (make.take().unwrap())(&mut plat, gpu);
        Box::new(Stage { app, plat, text_first, pending_text: None, drop_text: false, mods: Mods::default() })
    });
    if let Err(e) = ran {
        // No display to reach (ssh without forwarding, a console): say so
        // and fail, as any program does. (It used to be a panic's text.)
        eprintln!("patter: {e}");
        std::process::exit(1);
    }
}

struct MqPlatform {
    clipboard: SystemClipboard,
    title: String,
}

/// The system clipboard: miniquad's, on X11 and Wayland. The primary
/// selection is X11's PRIMARY (`x11_primary.rs`), else in memory. The last
/// text set is remembered, so paste inside patter works even if the system
/// clipboard fails.
#[derive(Default)]
struct SystemClipboard {
    memory: MemoryClipboard,
    /// X11: patter's own connection for PRIMARY (`None` on Wayland, and
    /// where libX11 or the display is out of reach).
    primary: Option<crate::x11_primary::X11Primary>,
    /// X11: the last primary selection was too big to offer to other
    /// programs and is only in `memory`.
    primary_kept: bool,
}

/// What a middle click pastes on X11. `owner`: what PRIMARY's owner gave
/// (`None`: nobody owns it; `Some(None)`: an owner that gave nothing
/// usable). patter's own remembered selection is pasted only when it is
/// still the latest: too big to offer (`kept`), and nobody has selected
/// anything since. It used to be the fallback whenever the read failed: a
/// slow or large selection in another program pasted patter's older text
/// (a command line, say) instead of nothing.
fn primary_text(owner: Option<Option<String>>, kept: bool, memory: impl FnOnce() -> Option<String>) -> Option<String> {
    match owner {
        Some(text) => text,
        None if kept => memory(),
        None => None,
    }
}

impl Clipboard for SystemClipboard {
    fn set(&mut self, kind: ClipboardKind, text: &str) {
        self.memory.set(kind, text);
        if let (ClipboardKind::Primary, Some(p)) = (kind, &self.primary) {
            self.primary_kept = !p.set(text);
        }
        if kind == ClipboardKind::Clipboard {
            miniquad::window::clipboard_set(text);
        }
    }

    fn get(&mut self, kind: ClipboardKind) -> Option<String> {
        if kind == ClipboardKind::Clipboard {
            // What the system's clipboard holds, or nothing. patter's own
            // remembered copy is no fallback: when the read gives nothing,
            // somebody else owns the clipboard (with something that is no
            // text, or too slowly), and what patter copied before that is
            // older than it. It used to be pasted then: a command line
            // from an hour ago in place of nothing.
            return miniquad::window::clipboard_get();
        }
        if let (ClipboardKind::Primary, Some(p)) = (kind, &self.primary) {
            use crate::x11_primary::Primary;
            return primary_text(
                match p.get() {
                    Primary::Text(t) => Some(Some(t)),
                    Primary::NoOwner => None,
                    Primary::Failed => Some(None),
                },
                self.primary_kept,
                || self.memory.get(kind),
            );
        }
        self.memory.get(kind)
    }

    fn has_primary(&self) -> bool {
        self.primary.is_some()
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
        miniquad::window::set_window_title(title);
    }

    fn set_cursor_icon(&mut self, icon: CursorIcon) {
        miniquad::window::set_mouse_cursor(match icon {
            CursorIcon::Default => miniquad::CursorIcon::Default,
            CursorIcon::Text => miniquad::CursorIcon::Text,
            CursorIcon::Pointer => miniquad::CursorIcon::Pointer,
        });
    }

    fn set_ime_area(&mut self, x: i32, y: i32, w: u32, h: u32) {
        // Wayland's input method is told the cursor's cell; X11 has none.
        miniquad::window::set_ime_area(x, y, w as i32, h as i32);
    }

    fn quit(&mut self) {
        miniquad::window::order_quit();
    }

    fn waker(&self) -> Waker {
        // Takes no lock and needs no window: safe from any thread, before
        // the loop runs and after it ended (it used to send on a channel
        // under the display's lock, which could panic either side: M-9).
        Waker::new(miniquad::window::schedule_update)
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }

    fn set_content_size(&mut self, width: u32, height: u32) {
        // X11 takes framebuffer pixels (its windows have no logical size).
        miniquad::window::set_window_size(width, height);
    }

    fn open_url(&mut self, url: &str) {
        crate::open_url_with("xdg-open", url);
    }

    fn open_path(&mut self, path: &std::path::Path, reveal: bool) {
        crate::open_path(path, reveal);
    }

    fn window_system(&self) -> &'static str {
        match miniquad::window::window_system() {
            Some(miniquad::WindowSystem::X11) => "X11",
            Some(miniquad::WindowSystem::Wayland) => "Wayland",
            // (Not once a window is open: a backend says when it has
            // reached its display.)
            None => "unknown",
        }
    }
}

/// True if miniquad will probably use X11: a guess from the environment,
/// for when miniquad does not say. miniquad picks the preferred backend if
/// its display is reachable, else the other, and says which it was in
/// `window::window_system` once the window is open.
pub(crate) fn x11_will_be_used(prefer_wayland: bool) -> bool {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if prefer_wayland { !set("WAYLAND_DISPLAY") } else { set("DISPLAY") || !set("WAYLAND_DISPLAY") }
}

struct Stage {
    app: Box<dyn App>,
    plat: MqPlatform,
    /// The backend sends text before its key event (X11): hold the text
    /// until the key event has been delivered, so the application always
    /// sees the key first and can claim the text that belongs to it.
    text_first: bool,
    pending_text: Option<PlatformEvent>,
    /// The application used the last key: its text is dropped.
    drop_text: bool,
    /// Modifiers held, from key events (miniquad's mouse events have none).
    mods: Mods,
}

fn mods(m: KeyMods) -> Mods {
    // miniquad does not say which Alt key: `left_alt`/`right_alt` unknown.
    Mods { shift: m.shift, ctrl: m.ctrl, alt: m.alt, logo: m.logo, ..Mods::default() }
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
        K::KpBegin => KeyCode::Begin,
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

/// The modifiers held after a key event: the event's own, corrected for a
/// modifier key itself (backends differ in whether its state is already
/// included).
fn held(k: MqKey, m: KeyMods, down: bool) -> Mods {
    let mut out = mods(m);
    match k {
        MqKey::LeftShift | MqKey::RightShift => out.shift = down,
        MqKey::LeftControl | MqKey::RightControl => out.ctrl = down,
        MqKey::LeftAlt | MqKey::RightAlt => out.alt = down,
        MqKey::LeftSuper | MqKey::RightSuper => out.logo = down,
        _ => {}
    }
    out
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
        // Text held back with no key event after it (not expected from X11,
        // which sends both together) goes out before anything else.
        if let Some(t) = self.pending_text.take() {
            self.app.event(t, &mut self.plat);
        }
        self.app.event(ev, &mut self.plat);
    }
}

impl EventHandler for Stage {
    fn update(&mut self) {}

    fn draw(&mut self) {
        if let Some(t) = self.pending_text.take() {
            self.app.event(t, &mut self.plat);
        }
        self.app.draw(&mut self.plat);
    }

    fn resize_event(&mut self, width: f32, height: f32) {
        self.send(PlatformEvent::Resize { width: width.max(1.0) as u32, height: height.max(1.0) as u32 });
    }

    fn mouse_motion_event(&mut self, x: f32, y: f32) {
        self.send(PlatformEvent::MouseMove { x, y, mods: self.mods });
    }

    fn mouse_wheel_event(&mut self, dx: f32, dy: f32) {
        // In notches on both systems: X11 sends one a notch, and the copy's
        // Wayland counts them (a touchpad's smooth scrolling in parts).
        self.send(PlatformEvent::Wheel { dx, dy, mods: self.mods });
    }

    fn mouse_button_down_event(&mut self, b: miniquad::MouseButton, x: f32, y: f32) {
        self.send(PlatformEvent::MouseDown { button: button(b), x, y, mods: self.mods });
    }

    fn mouse_button_up_event(&mut self, b: miniquad::MouseButton, x: f32, y: f32) {
        self.send(PlatformEvent::MouseUp { button: button(b), x, y, mods: self.mods });
    }

    fn char_event(&mut self, ch: char, m: KeyMods, _repeat: bool) {
        if crate::is_function_key_char(ch) {
            return;
        }
        let ev = PlatformEvent::Text { ch, mods: mods(m) };
        if self.text_first {
            if let Some(t) = self.pending_text.replace(ev) {
                self.app.event(t, &mut self.plat);
            }
        } else if !std::mem::take(&mut self.drop_text) {
            // One text event per key: the flag is used up here, so text from
            // a key miniquad has no key code for is not dropped by a stale one.
            self.send(ev);
        }
    }

    fn key_down_event(&mut self, k: MqKey, m: KeyMods, repeat: bool) {
        self.mods = held(k, m, true);
        let text = self.pending_text.take();
        let used = self.app.event(PlatformEvent::Key { key: key(k), mods: mods(m), repeat }, &mut self.plat);
        self.drop_text = used;
        if let Some(t) = text
            && !used
        {
            self.app.event(t, &mut self.plat);
        }
    }

    // An input method's composition and text (Wayland's text-input v3).
    // Its text comes with no key, so no key's verdict drops it.
    fn ime_preedit_event(&mut self, text: &str) {
        self.send(PlatformEvent::Preedit(text.to_string()));
    }

    fn ime_commit_event(&mut self, text: &str) {
        for ch in text.chars().filter(|c| !crate::is_function_key_char(*c)) {
            self.send(PlatformEvent::Text { ch, mods: Mods::default() });
        }
    }

    fn key_up_event(&mut self, k: MqKey, m: KeyMods) {
        self.mods = held(k, m, false);
        self.drop_text = false;
        self.send(PlatformEvent::KeyUp { key: key(k), mods: mods(m) });
    }

    // The keyboard focus, when it changes (patter's copy of miniquad says
    // so itself now, on X11 and Wayland: D-108).
    fn window_focus_event(&mut self, focused: bool) {
        // Keys released in another window are never seen: forget them.
        self.mods = Mods::default();
        self.send(PlatformEvent::Focus(focused));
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

    /// A middle click on X11 pastes what PRIMARY's owner gives, or nothing:
    /// patter's own older selection only when it was too big to offer and
    /// nobody has selected anything since.
    #[test]
    fn a_failed_primary_read_pastes_nothing_older() {
        let old = || Some(String::from("rm -rf build"));
        let text = |s: &str| Some(Some(s.to_string()));
        assert_eq!(primary_text(text("new"), false, old).as_deref(), Some("new"));
        assert_eq!(primary_text(text("new"), true, old).as_deref(), Some("new"));
        // The owner did not answer in time, or sends it in pieces.
        assert_eq!(primary_text(Some(None), false, old), None);
        assert_eq!(primary_text(Some(None), true, old), None);
        // Nobody owns PRIMARY.
        assert_eq!(primary_text(None, false, old), None);
        assert_eq!(primary_text(None, true, old).as_deref(), Some("rm -rf build"), "patter's own, too big to offer");
    }

    /// On X11 the loop waits by default (idle is idle: M-1), and a wake
    /// needs neither a window nor a lock: it can come from the parser and
    /// timer threads at any time, also after the window closed. (With
    /// upstream's `schedule_update` this panicked: no display to lock.)
    #[test]
    fn the_loop_waits_and_a_wake_needs_no_window() {
        let platform = mq_conf(&WindowConfig::default()).platform;
        assert!(platform.blocking_event_loop);
        assert_eq!(platform.wayland_blocking_event_loop, Some(true), "Wayland waits too (D-120)");
        // PATTER_BLOCKING decides for both.
        for asked in [true, false] {
            let platform = mq_conf(&WindowConfig { blocking: Some(asked), ..WindowConfig::default() }).platform;
            assert_eq!(platform.blocking_event_loop, asked);
            assert_eq!(platform.wayland_blocking_event_loop, Some(asked));
        }
        let plat = MqPlatform { clipboard: SystemClipboard::default(), title: String::new() };
        let waker = plat.waker();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let w = waker.clone();
                std::thread::spawn(move || (0..1000).for_each(|_| w.wake()))
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
    }

    /// The window class is patter's, not miniquad's "miniquad-application":
    /// the desktop entry's `StartupWMClass=patter` and Wayland's app id
    /// depend on it; `-c` changes it (review, after M9).
    #[test]
    fn the_window_class_is_patters() {
        let cfg = WindowConfig::default();
        assert_eq!(mq_conf(&cfg).platform.linux_wm_class, "patter");
        let cfg = WindowConfig { class: "work".into(), ..WindowConfig::default() };
        assert_eq!(mq_conf(&cfg).platform.linux_wm_class, "work");
    }

    /// The window's icon reaches miniquad (it set none: D-107); one of the
    /// wrong size is no icon, not a panic.
    #[test]
    fn the_window_icon_is_passed_on() {
        static SMALL: [u8; 16 * 16 * 4] = [1; 16 * 16 * 4];
        static MEDIUM: [u8; 32 * 32 * 4] = [2; 32 * 32 * 4];
        static BIG: [u8; 64 * 64 * 4] = [3; 64 * 64 * 4];
        assert!(mq_conf(&WindowConfig::default()).icon.is_none());
        let icon = WindowIcon { small: &SMALL, medium: &MEDIUM, big: &BIG };
        let conf = mq_conf(&WindowConfig { icon: Some(icon), ..WindowConfig::default() });
        let got = conf.icon.expect("an icon");
        assert_eq!((got.small[0], got.medium[0], got.big[0]), (1, 2, 3));
        let short = WindowIcon { big: &MEDIUM, ..icon };
        assert!(mq_conf(&WindowConfig { icon: Some(short), ..WindowConfig::default() }).icon.is_none());
    }

    /// Records events; uses keypad keys (as the terminal does in keypad
    /// mode) and nothing else.
    struct Recorder(std::rc::Rc<std::cell::RefCell<Vec<PlatformEvent>>>);

    impl App for Recorder {
        fn event(&mut self, ev: PlatformEvent, _: &mut dyn Platform) -> bool {
            let used = matches!(ev, PlatformEvent::Key { key: KeyCode::KpDigit(_), .. });
            self.0.borrow_mut().push(ev);
            used
        }
        fn draw(&mut self, _: &mut dyn Platform) {}
    }

    fn stage(text_first: bool) -> (Stage, std::rc::Rc<std::cell::RefCell<Vec<PlatformEvent>>>) {
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let plat = MqPlatform { clipboard: SystemClipboard::default(), title: String::new() };
        let app = Box::new(Recorder(log.clone()));
        let stage = Stage { app, plat, text_first, pending_text: None, drop_text: false, mods: Mods::default() };
        (stage, log)
    }

    fn names(log: &[PlatformEvent]) -> Vec<String> {
        log.iter()
            .map(|e| match e {
                PlatformEvent::Key { key, .. } => format!("key {key:?}"),
                PlatformEvent::Text { ch, .. } => format!("text {ch}"),
                e => format!("{e:?}"),
            })
            .collect()
    }

    /// The window's focus reaches the application on X11 and on Wayland
    /// (on Wayland it once reached it as nothing: the window always looked
    /// focused and DEC mode 1004 reported nothing).
    #[test]
    fn focus_reaches_the_application_on_x11_and_wayland() {
        for x11 in [false, true] {
            let (mut s, log) = stage(x11);
            s.window_focus_event(false);
            s.window_focus_event(true);
            assert_eq!(*log.borrow(), [PlatformEvent::Focus(false), PlatformEvent::Focus(true)]);
        }
    }

    /// The application gets a key event before its text (X11 sends the
    /// text first; it is held back), and the text of a key the application
    /// used is dropped: keypad 5 must not type "55".
    #[test]
    fn keys_come_before_their_text_and_used_keys_lose_it() {
        let none = KeyMods { shift: false, ctrl: false, alt: false, logo: false };
        // X11: text, key; text, key (auto-repeat keeps that order).
        let (mut s, log) = stage(true);
        for _ in 0..2 {
            s.char_event('5', none, false);
            s.key_down_event(MqKey::Kp5, none, false);
        }
        s.key_down_event(MqKey::Up, none, false);
        s.char_event('a', none, false);
        s.key_down_event(MqKey::A, none, false);
        let want = ["key KpDigit(5)", "key KpDigit(5)", "key Up", "key Char('a')", "text a"];
        assert_eq!(names(&log.borrow()), want);
        // Wayland: already key first.
        let (mut s, log) = stage(false);
        s.key_down_event(MqKey::Kp5, none, false);
        s.char_event('5', none, false);
        s.key_down_event(MqKey::A, none, false);
        s.char_event('a', none, false);
        assert_eq!(names(&log.borrow()), ["key KpDigit(5)", "key Char('a')", "text a"]);
    }

    /// An input method's composition reaches the application, and so does
    /// its text, which comes with no key: the verdict of the key before it
    /// does not drop it (miniquad's default sends it as a key's text, and
    /// after a key the application used the first character was lost).
    #[test]
    fn an_input_methods_text_is_not_a_keys() {
        let none = KeyMods { shift: false, ctrl: false, alt: false, logo: false };
        let (mut s, log) = stage(false);
        s.key_down_event(MqKey::Kp5, none, false);
        s.ime_preedit_event("ka");
        s.ime_commit_event("かな");
        s.ime_preedit_event("");
        let want = ["key KpDigit(5)", "Preedit(\"ka\")", "text か", "text な", "Preedit(\"\")"];
        assert_eq!(names(&log.borrow()), want);
    }

    /// Mouse events carry the modifiers held, tracked from key events (a
    /// Shift press reports Shift whether or not the backend counted it).
    #[test]
    fn mouse_events_carry_modifiers_from_key_events() {
        let none = KeyMods { shift: false, ctrl: false, alt: false, logo: false };
        let (mut s, log) = stage(true);
        s.key_down_event(MqKey::LeftShift, none, false);
        s.mouse_button_down_event(miniquad::MouseButton::Left, 1.0, 2.0);
        s.key_up_event(MqKey::LeftShift, KeyMods { shift: true, ..none });
        s.mouse_motion_event(3.0, 4.0);
        let l = log.borrow();
        assert!(matches!(&l[1], PlatformEvent::MouseDown { mods, .. } if mods.shift), "{l:?}");
        assert!(matches!(&l[3], PlatformEvent::MouseMove { mods, .. } if !mods.shift), "{l:?}");
    }

    /// The flag that drops a used key's text is used up by that text: text
    /// from a key miniquad sends no key event for (ISO §) still types.
    #[test]
    fn a_used_key_drops_only_its_own_text() {
        let none = KeyMods { shift: false, ctrl: false, alt: false, logo: false };
        let (mut s, log) = stage(false);
        s.key_down_event(MqKey::Kp5, none, false); // used by the recorder
        s.char_event('5', none, false);
        s.char_event('§', none, false); // no key event of its own
        assert_eq!(names(&log.borrow()), ["key KpDigit(5)", "text §"]);
    }

    /// Modifiers released in another window are forgotten on focus changes
    /// (Alt+Tab away once left Alt stuck: drags became block selections).
    #[test]
    fn focus_changes_reset_modifiers() {
        let none = KeyMods { shift: false, ctrl: false, alt: false, logo: false };
        let (mut s, log) = stage(true);
        s.key_down_event(MqKey::LeftAlt, none, false);
        s.window_focus_event(false);
        s.window_focus_event(true);
        s.mouse_button_down_event(miniquad::MouseButton::Left, 1.0, 1.0);
        let l = log.borrow();
        assert!(matches!(l.last(), Some(PlatformEvent::MouseDown { mods, .. }) if !mods.alt), "{l:?}");
    }

    /// Wheel events are in notches, which the copy tells on both systems
    /// (Wayland's counted from the compositor's notches; it told the axis
    /// value, taken here at 10 a notch, where compositors send 10 or 15).
    #[test]
    fn wheel_is_in_notches() {
        let (mut x11, log) = stage(true);
        x11.mouse_wheel_event(0.0, 1.0);
        let (mut wl, log2) = stage(false);
        wl.mouse_wheel_event(0.0, 1.0);
        for l in [log, log2] {
            assert!(matches!(l.borrow()[0], PlatformEvent::Wheel { dy, .. } if dy == 1.0));
        }
        let (mut touchpad, log) = stage(false);
        touchpad.mouse_wheel_event(0.3, -0.25);
        assert!(matches!(log.borrow()[0], PlatformEvent::Wheel { dx, dy, .. } if dx == 0.3 && dy == -0.25));
    }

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
