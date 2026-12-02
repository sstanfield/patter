//! The miniquad backend: X11 and Wayland (OpenGL), and macOS as a fallback
//! (`PATTER_BACKEND=miniquad`).

use miniquad::conf::{Conf, LinuxBackend, Platform as MqConf};
use miniquad::{EventHandler, KeyCode as MqKey, KeyMods};

use crate::{
    App, Clipboard, ClipboardKind, CursorIcon, Gpu, KeyCode, MemoryClipboard, Mods, MouseButton, Platform,
    PlatformEvent, Waker, WindowConfig,
};

/// False once the window is closing: miniquad's request channel goes away
/// with its loop, and `schedule_update` would then panic in the waking
/// thread. A lock, not an atomic: checking and sending must not straddle
/// the loop's end.
static ALIVE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

fn set_alive(alive: bool) {
    *ALIVE.lock().unwrap_or_else(|e| e.into_inner()) = alive;
}

/// True if the blocking event loop can be woken from other threads here.
fn wake_works() -> bool {
    cfg!(target_os = "macos")
}

/// True if a wake from another thread calls miniquad's `schedule_update`:
/// only when its event loop blocks. `schedule_update` takes miniquad's
/// display lock, and miniquad's main loop reads that lock with
/// `try_lock().unwrap()` once per iteration and per event: a wake landing
/// in between panics the main thread (tf-updates.md M-9). Without a
/// blocking loop the call does nothing anyway (the loop draws every
/// iteration), so there the risk is not taken.
fn wake_schedules_update(blocking: bool) -> bool {
    blocking
}

/// miniquad's configuration for `cfg`.
fn mq_conf(cfg: &WindowConfig, blocking: bool) -> Conf {
    let platform = MqConf {
        blocking_event_loop: blocking,
        swap_interval: Some(1),
        linux_backend: if cfg.wayland {
            LinuxBackend::WaylandWithX11Fallback
        } else {
            LinuxBackend::X11WithWaylandFallback
        },
        apple_gfx_api: miniquad::conf::AppleGfxApi::OpenGl,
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
        platform,
        ..Default::default()
    }
}

/// Opens the window and runs until it closes. `make` builds the application
/// once the window and its context exist.
pub fn run(cfg: WindowConfig, make: impl FnOnce(&mut dyn Platform, Gpu) -> Box<dyn App> + 'static) {
    let blocking = cfg.blocking.unwrap_or_else(wake_works);
    let conf = mq_conf(&cfg, blocking);
    let text_first = x11_will_be_used(cfg.wayland);
    let mut make = Some(make);
    set_alive(true);
    miniquad::start(conf, move || {
        // X11: PRIMARY through a connection of patter's own.
        #[cfg(all(unix, not(target_os = "macos")))]
        let clipboard = SystemClipboard {
            primary: if text_first { crate::x11_primary::X11Primary::connect() } else { None },
            ..SystemClipboard::default()
        };
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        let clipboard = SystemClipboard::default();
        let mut plat = MqPlatform { clipboard, title: cfg.title, blocking };
        let gpu = Gpu::Gl(miniquad::window::new_rendering_backend());
        let app = (make.take().unwrap())(&mut plat, gpu);
        Box::new(Stage {
            app,
            plat,
            text_first,
            pending_text: None,
            drop_text: false,
            mods: Mods::default(),
            activated: false,
        })
    });
    set_alive(false);
}

struct MqPlatform {
    clipboard: SystemClipboard,
    title: String,
    /// miniquad's event loop blocks (it must be woken to draw).
    blocking: bool,
}

/// The system clipboard: miniquad's on X11 and Wayland; `pbcopy`/`pbpaste` on
/// macOS, where miniquad's is a stub (tf-updates.md M-5). The primary
/// selection is X11's PRIMARY (`x11_primary.rs`), else in memory. The last
/// text set is remembered, so paste inside patter works even if the system
/// clipboard fails.
#[derive(Default)]
struct SystemClipboard {
    memory: MemoryClipboard,
    #[cfg(all(unix, not(target_os = "macos")))]
    primary: Option<crate::x11_primary::X11Primary>,
    /// X11: the last primary selection was too big to offer to other
    /// programs and is only in `memory`.
    #[cfg(all(unix, not(target_os = "macos")))]
    primary_kept: bool,
    /// macOS: `pbcopy` runs on a thread of its own (it takes milliseconds,
    /// and applications can set the clipboard with OSC 52 at will).
    copier: Option<std::sync::mpsc::Sender<String>>,
}

/// What a middle click pastes on X11. `owner`: what PRIMARY's owner gave
/// (`None`: nobody owns it; `Some(None)`: an owner that gave nothing
/// usable). patter's own remembered selection is pasted only when it is
/// still the latest: too big to offer (`kept`), and nobody has selected
/// anything since. It used to be the fallback whenever the read failed: a
/// slow or large selection in another program pasted patter's older text
/// (a command line, say) instead of nothing.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn primary_text(owner: Option<Option<String>>, kept: bool, memory: impl FnOnce() -> Option<String>) -> Option<String> {
    match owner {
        Some(text) => text,
        None if kept => memory(),
        None => None,
    }
}

/// Starts a thread that hands texts to `sink`, skipping to the newest when
/// several are waiting.
fn spawn_copier(sink: impl Fn(&str) + Send + 'static) -> std::sync::mpsc::Sender<String> {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let _ = std::thread::Builder::new().name("patter-clipboard".into()).spawn(move || {
        while let Ok(mut text) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                text = newer;
            }
            sink(&text);
        }
    });
    tx
}

impl Clipboard for SystemClipboard {
    fn set(&mut self, kind: ClipboardKind, text: &str) {
        self.memory.set(kind, text);
        #[cfg(all(unix, not(target_os = "macos")))]
        if let (ClipboardKind::Primary, Some(p)) = (kind, &self.primary) {
            self.primary_kept = !p.set(text);
        }
        if kind == ClipboardKind::Clipboard {
            if cfg!(target_os = "macos") {
                let tx = self.copier.get_or_insert_with(|| spawn_copier(|t| pipe_to("pbcopy", t)));
                let _ = tx.send(text.to_string());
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
        #[cfg(all(unix, not(target_os = "macos")))]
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
        #[cfg(all(unix, not(target_os = "macos")))]
        return self.primary.is_some();
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        false
    }
}

/// Runs `program` with `text` on its standard input.
pub(crate) fn pipe_to(program: &str, text: &str) {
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

    fn set_ime_area(&mut self, x: i32, y: i32, _w: u32, h: u32) {
        // miniquad takes a point: the bottom of the cursor cell.
        miniquad::window::set_ime_position(x, y + h as i32);
    }

    fn quit(&mut self) {
        set_alive(false);
        miniquad::window::order_quit();
    }

    fn waker(&self) -> Waker {
        let schedule = wake_schedules_update(self.blocking);
        Waker::new(move || {
            let alive = ALIVE.lock().unwrap_or_else(|e| e.into_inner());
            if !*alive {
                return;
            }
            if schedule {
                miniquad::window::schedule_update();
            }
            #[cfg(target_os = "macos")]
            crate::apple::post_wake_event();
        })
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }

    fn set_content_size(&mut self, width: u32, height: u32) {
        #[cfg(target_os = "macos")]
        {
            let scale = f64::from(self.dpi_scale().max(0.01));
            crate::apple::set_content_size(f64::from(width) / scale, f64::from(height) / scale);
        }
        // X11 takes framebuffer pixels (its windows have no logical size).
        #[cfg(not(target_os = "macos"))]
        miniquad::window::set_window_size(width, height);
    }

    fn open_url(&mut self, url: &str) {
        crate::open_url_with(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }, url);
    }

    fn open_path(&mut self, path: &std::path::Path, reveal: bool) {
        crate::open_path(path, reveal);
    }
}

/// True if miniquad will use X11, which sends a key's text before the key
/// event (macOS and Wayland send it after). miniquad picks the backend the
/// same way: the preferred one if its display is reachable, else the other.
pub(crate) fn x11_will_be_used(prefer_wayland: bool) -> bool {
    if cfg!(any(target_os = "macos", target_os = "ios", target_os = "android", windows)) {
        return false;
    }
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if prefer_wayland { !set("WAYLAND_DISPLAY") } else { set("DISPLAY") || !set("WAYLAND_DISPLAY") }
}

struct Stage {
    app: Box<dyn App>,
    plat: MqPlatform,
    /// The backend sends text before its key event (X11): hold the text
    /// until the key event has been delivered, so the application always
    /// sees the key first and can claim the text that belongs to it. Also
    /// means X11's "minimized"/"restored" events are focus out/in.
    text_first: bool,
    pending_text: Option<PlatformEvent>,
    /// The application used the last key: its text is dropped.
    drop_text: bool,
    /// Modifiers held, from key events (miniquad's mouse events have none).
    mods: Mods,
    /// The window was brought to the front (on the first frame).
    activated: bool,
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
        if !self.activated {
            // Once the event loop runs (earlier, macOS undoes it).
            self.activated = true;
            #[cfg(target_os = "macos")]
            crate::apple::activate();
        }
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
        // In notches: X11 sends one per notch; Wayland about 10; miniquad on
        // macOS lines × 10 (wheels) or points (trackpads).
        let per_notch = if self.text_first { 1.0 } else { 10.0 };
        self.send(PlatformEvent::Wheel { dx: dx / per_notch, dy: dy / per_notch, mods: self.mods });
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

    fn key_up_event(&mut self, k: MqKey, m: KeyMods) {
        self.mods = held(k, m, false);
        self.drop_text = false;
        self.send(PlatformEvent::KeyUp { key: key(k), mods: mods(m) });
    }

    // miniquad calls these on X11 focus out / in, and on macOS when the
    // window resigns or becomes key and when it moves: not minimizing.
    // X11: focus. Elsewhere not reliable focus either (tf-updates.md M-3,
    // M-8): ignored.
    fn window_minimized_event(&mut self) {
        // Keys released in another window are never seen: forget them.
        self.mods = Mods::default();
        if self.text_first {
            self.send(PlatformEvent::Focus(false));
        }
    }

    fn window_restored_event(&mut self) {
        self.mods = Mods::default();
        if self.text_first {
            self.send(PlatformEvent::Focus(true));
        }
    }

    fn quit_requested_event(&mut self) {
        // The application decides (it may ask first); it calls `quit`.
        miniquad::window::cancel_quit();
        self.send(PlatformEvent::QuitRequested);
    }
}

#[cfg(test)]
mod tests {

    /// The window class is patter's, not miniquad's "miniquad-application":
    /// the desktop entry's `StartupWMClass=patter` and Wayland's app id
    /// depend on it; `-c` changes it (review, after M9).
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

    /// X11 and Wayland run miniquad's loop without blocking (it cannot be
    /// woken, tf-updates.md M-1): wakes from the parser and timer threads
    /// must not call `schedule_update` there (M-9: it can panic the main
    /// thread, and does nothing in that mode).
    #[test]
    fn wakes_leave_miniquads_lock_alone_unless_the_loop_blocks() {
        assert!(!wake_schedules_update(false));
        assert!(wake_schedules_update(true));
        if !cfg!(target_os = "macos") {
            assert!(!wake_schedules_update(wake_works()), "the default on X11 and Wayland");
        }
    }

    #[test]
    fn the_window_class_is_patters() {
        let cfg = WindowConfig::default();
        assert_eq!(mq_conf(&cfg, false).platform.linux_wm_class, "patter");
        let cfg = WindowConfig { class: "work".into(), ..WindowConfig::default() };
        assert_eq!(mq_conf(&cfg, false).platform.linux_wm_class, "work");
    }

    use super::*;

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
        let plat = MqPlatform { clipboard: SystemClipboard::default(), title: String::new(), blocking: false };
        let app = Box::new(Recorder(log.clone()));
        let stage = Stage {
            app,
            plat,
            text_first,
            pending_text: None,
            drop_text: false,
            mods: Mods::default(),
            activated: false,
        };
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

    /// Copies never wait for the copier, and a burst ends with the newest
    /// text (once `pbcopy` ran on the main thread, once per OSC 52).
    #[test]
    fn copies_are_off_the_main_thread_and_coalesced() {
        let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let g = got.clone();
        let tx = spawn_copier(move |t| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            g.lock().unwrap().push(t.to_string());
        });
        let start = std::time::Instant::now();
        for i in 0..50 {
            tx.send(format!("text {i}")).unwrap();
        }
        assert!(start.elapsed() < std::time::Duration::from_millis(15), "sending waited");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while got.lock().unwrap().last().map(String::as_str) != Some("text 49") {
            assert!(std::time::Instant::now() < deadline, "newest text never copied");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(got.lock().unwrap().len() < 10, "not coalesced: {}", got.lock().unwrap().len());
    }

    /// miniquad's "minimized" and "restored" are not about minimizing (X11:
    /// focus out and in; macOS: losing key status, and moving the window).
    /// patter once stopped drawing on them. On X11 they are focus; elsewhere
    /// they reach the application as nothing.
    #[test]
    fn minimized_and_restored_are_focus_on_x11_only() {
        let (mut s, log) = stage(false);
        s.window_minimized_event();
        s.window_restored_event();
        assert!(log.borrow().is_empty(), "{:?}", log.borrow());
        let (mut s, log) = stage(true);
        s.window_minimized_event();
        s.window_restored_event();
        assert_eq!(*log.borrow(), [PlatformEvent::Focus(false), PlatformEvent::Focus(true)]);
    }

    /// Every backend delivers a key event before its text (X11 sends the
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
        // macOS and Wayland: already key first.
        let (mut s, log) = stage(false);
        s.key_down_event(MqKey::Kp5, none, false);
        s.char_event('5', none, false);
        s.key_down_event(MqKey::A, none, false);
        s.char_event('a', none, false);
        assert_eq!(names(&log.borrow()), ["key KpDigit(5)", "key Char('a')", "text a"]);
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
        s.window_minimized_event();
        s.window_restored_event();
        s.mouse_button_down_event(miniquad::MouseButton::Left, 1.0, 1.0);
        let l = log.borrow();
        assert!(matches!(l.last(), Some(PlatformEvent::MouseDown { mods, .. }) if !mods.alt), "{l:?}");
    }

    /// Wheel events are in notches whatever the backend's units.
    #[test]
    fn wheel_is_in_notches() {
        let (mut x11, log) = stage(true);
        x11.mouse_wheel_event(0.0, 1.0);
        let (mut wl, log2) = stage(false);
        wl.mouse_wheel_event(0.0, 10.0);
        for l in [log, log2] {
            assert!(matches!(l.borrow()[0], PlatformEvent::Wheel { dy, .. } if dy == 1.0));
        }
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
