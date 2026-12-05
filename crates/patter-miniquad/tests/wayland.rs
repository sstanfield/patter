//! The Wayland backend under a real compositor (review of the copy). The
//! review's own tests play a compositor over a socket pair; this one runs
//! sway, headless, and drives the window as a person would: keys through a
//! virtual keyboard (`wtype`), the clipboard through another program
//! (`wl-copy`, `wl-paste`), the monitor's scale and the window's place
//! through `swaymsg`.
//!
//! What it checks, in one window: typed text; a dead key and the compose
//! key (F9: none on Wayland before); a paste of another program's text and
//! a copy another program reads (F3, F4, F7); a scale changed under the
//! window and an odd size at scale 2 (F10: a protocol error that ended the
//! connection); the wheel, turned on a virtual pointer over the window
//! (`wire`: no tool scrolls on sway); an input method's composition and
//! text (text-input v3, with an input method spoken over `wire`: none is
//! installed); a size asked for
//! (`window::set_window_size`), not taken
//! while the window is tiled and taken once it floats; and, last, the
//! window hidden on another workspace, asked
//! for a frame and then closed (F12: the loop waited in `eglSwapBuffers`
//! for a frame the compositor never asks of a window it does not show, and
//! the close was not heard until the window was shown again).
//!
//! Each loop is tried, the waiting one and the one that draws every frame
//! (`PATTER_BLOCKING`, D-105), each in a process of its own: one window to
//! a process. Needs sway, swaymsg, wtype, wl-copy and wl-paste, and skips
//! without any of them (`cargo test -p patter-miniquad --test wayland`; no
//! display is needed, and none is used). sway draws on the processor and
//! the window's EGL is Mesa's software one, as on a machine with no GPU
//! (CI runs it so); patter itself was also tried by hand on the GPU. The
//! compose part needs libX11's Compose file for en_US.UTF-8, and is left
//! out without it.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{EventHandler, KeyMods, window};

mod wire;
use wire::{Arg, Wire};

const APP_ID: &str = "patter-miniquad-wayland-test";
/// Set in the child, which opens the window: whether its loop waits.
const CHILD: &str = "PATTER_MQ_WAYLAND_CHILD";
const COMPOSE: &str = "/usr/share/X11/locale/en_US.UTF-8/Compose";

/// What was typed into the window, but for the two commands below.
static TYPED: Mutex<String> = Mutex::new(String::new());
/// What a paste gave (`[` asks for one).
static PASTED: Mutex<Option<Option<String>>> = Mutex::new(None);
static DRAWS: AtomicUsize = AtomicUsize::new(0);
/// The wheel's motion told so far.
static WHEEL: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);
/// The compositions an input method showed, in order, and the text it typed.
static PREEDITS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static COMMITTED: Mutex<String> = Mutex::new(String::new());

/// Counts its frames, keeps what is typed; `[` pastes, `]` copies.
struct Window;

impl EventHandler for Window {
    fn update(&mut self) {}
    fn draw(&mut self) {
        DRAWS.fetch_add(1, Ordering::SeqCst);
    }
    fn mouse_wheel_event(&mut self, x: f32, y: f32) {
        let mut w = WHEEL.lock().unwrap();
        *w = (w.0 + x, w.1 + y);
    }
    fn ime_preedit_event(&mut self, text: &str) {
        PREEDITS.lock().unwrap().push(text.to_string());
    }
    fn ime_commit_event(&mut self, text: &str) {
        COMMITTED.lock().unwrap().push_str(text);
    }
    fn char_event(&mut self, character: char, _: KeyMods, _: bool) {
        match character {
            '[' => *PASTED.lock().unwrap() = Some(window::clipboard_get()),
            ']' => window::clipboard_set("copied by the window"),
            c => TYPED.lock().unwrap().push(c),
        }
    }
}

/// Runs `program` with `args`; its standard output, or why not.
fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("{}: {}", program, e))?;
    if !out.status.success() {
        return Err(format!("{} {:?}: {}", program, args, out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Waits up to `limit` for `done`.
fn until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

fn swaymsg(command: &str) -> Result<(), String> {
    run("swaymsg", &[command]).map(|_| ())
}

/// The size sway gives the window whose app id is `app_id` (its `rect`
/// in `get_tree`), read without a JSON parser: the window's object has its
/// rectangles before its app id, and nothing else in between that has a
/// `rect`.
fn sway_rect(app_id: &str) -> Option<(i64, i64)> {
    let tree: String = run("swaymsg", &["-t", "get_tree", "-r"]).ok()?.split_whitespace().collect();
    let before = &tree[..tree.find(&format!("\"app_id\":\"{}\"", app_id))?];
    let rect = &before[before.rfind("\"rect\":{")?..];
    let number = |key: &str| -> Option<i64> {
        let from = &rect[rect.find(&format!("\"{}\":", key))? + key.len() + 3..];
        from[..from.find([',', '}'])?].parse().ok()
    };
    Some((number("width")?, number("height")?))
}

fn typed() -> String {
    TYPED.lock().unwrap().clone()
}

/// The window's side: what the person does, and what the window should
/// have seen. Ends with the window closed by the compositor while hidden.
fn control() -> Result<(), String> {
    let second = Duration::from_secs(1);
    let frame_after = |what: &str| {
        let before = DRAWS.load(Ordering::SeqCst);
        window::schedule_update();
        if until(2 * second, || DRAWS.load(Ordering::SeqCst) > before) {
            Ok(())
        } else {
            Err(format!("no frame drawn {}", what))
        }
    };
    if !until(5 * second, || DRAWS.load(Ordering::SeqCst) > 0) {
        return Err(String::from("the window drew no first frame"));
    }

    // Tiled, the window's size is the compositor's: a size asked for is
    // not taken. The whole output (no borders), once sway has tiled it: a
    // loop that draws every frame draws its first before that configure.
    let tiled = (1280.0, 800.0);
    if !until(2 * second, || window::screen_size() == tiled) {
        return Err(format!("not tiled to the output: {:?}", window::screen_size()));
    }
    window::set_window_size(640, 480);
    std::thread::sleep(Duration::from_millis(300));
    frame_after("after a size was asked for while tiled")?;
    if window::screen_size() != tiled {
        return Err(format!("tiled at {:?}, asked for 640 by 480: now {:?}", tiled, window::screen_size()));
    }

    run("wtype", &["abc"])?;
    if !until(2 * second, || typed() == "abc") {
        return Err(format!("typed abc, the window has {:?}", typed()));
    }
    if Path::new(COMPOSE).exists() {
        run("wtype", &["-k", "dead_acute", "-k", "e"])?;
        run("wtype", &["-k", "Multi_key", "-k", "o", "-k", "c"])?;
        if !until(2 * second, || typed() == "abcé©") {
            return Err(format!("dead_acute e and Multi_key o c: the window has {:?}", typed()));
        }
    }

    wheel()?;
    input_method()?;

    // wl-copy stays to serve its text, until the window's copy replaces it.
    run("wl-copy", &["from wl-copy"])?;
    run("wtype", &["["])?;
    if !until(2 * second, || PASTED.lock().unwrap().is_some()) {
        return Err(String::from("the paste did not come back"));
    }
    let pasted = PASTED.lock().unwrap().clone().flatten();
    if pasted.as_deref() != Some("from wl-copy") {
        return Err(format!("pasted {:?}", pasted));
    }
    run("wtype", &["]"])?;
    let mut read = String::new();
    if !until(2 * second, || {
        read = run("wl-paste", &["-n"]).unwrap_or_default();
        read == "copied by the window"
    }) {
        return Err(format!("wl-paste read {:?} after the window's copy", read));
    }

    swaymsg("output HEADLESS-1 scale 2")?;
    if !until(2 * second, || window::dpi_scale() == 2.0) {
        return Err(format!("the output at scale 2, the window at {}", window::dpi_scale()));
    }
    frame_after("at scale 2")?;
    let me = format!("[app_id=\"{}\"]", APP_ID);
    swaymsg(&format!("{} floating enable", me))?;
    swaymsg(&format!("{} resize set width 401 px height 301 px", me))?;
    if !until(2 * second, || window::screen_size() == (802.0, 602.0)) {
        return Err(format!("401 by 301 at scale 2, the window is {:?}", window::screen_size()));
    }
    frame_after("at an odd size")?;
    std::thread::sleep(Duration::from_millis(200));
    frame_after("with the connection still there after the odd size")?;

    // Floating, the window takes the size it asks for, in the pixels
    // `screen_size` counts: at scale 2, 1001 by 701 is 501 by 351 of the
    // compositor's (rounded up: the buffer is a whole number of them), and
    // the compositor shows it at that size.
    window::set_window_size(1001, 701);
    if !until(2 * second, || window::screen_size() == (1002.0, 702.0)) {
        return Err(format!("asked for 1001 by 701 at scale 2, the window is {:?}", window::screen_size()));
    }
    frame_after("at the size asked for")?;
    let mut shown = None;
    if !until(2 * second, || {
        shown = sway_rect(APP_ID);
        shown == Some((501, 351))
    }) {
        return Err(format!("asked for 501 by 351, sway shows the window at {:?}", shown));
    }
    std::thread::sleep(Duration::from_millis(200));
    frame_after("with the connection still there after the size asked for")?;

    swaymsg("workspace 2")?;
    std::thread::sleep(Duration::from_millis(300));
    frame_after("while hidden (the loop stays in EGL)")?;
    // The last: the loop ends when the close is heard.
    swaymsg(&format!("{} kill", me))
}

/// A virtual pointer moved over the middle of the window (tiled over the
/// whole output) turns the wheel a notch down, then two to the right: the
/// window is told each, in notches (`wl_pointer.axis_value120` at seat
/// version 8, sway's way; the review's played compositor checked each
/// way, no real one had).
fn wheel() -> Result<(), String> {
    let mut w = Wire::connect()?;
    let seat = w.bind("wl_seat", 1)?;
    let manager = w.bind("zwlr_virtual_pointer_manager_v1", 1)?;
    let pointer = w.new_id();
    w.request(manager, 0, &[Arg::Object(seat), Arg::Object(pointer)])?; // create_virtual_pointer
    w.roundtrip()?;
    // The window binds the pointer the seat now has, and then hears it enter.
    std::thread::sleep(Duration::from_millis(300));
    let (motion_absolute, frame, axis_source, axis_discrete) = (1, 4, 5, 7);
    let (wheel_source, vertical, horizontal) = (0, 0, 1);
    w.request(
        pointer,
        motion_absolute,
        &[Arg::Uint(1), Arg::Uint(640), Arg::Uint(400), Arg::Uint(1280), Arg::Uint(800)],
    )?;
    w.request(pointer, frame, &[])?;
    w.roundtrip()?;
    std::thread::sleep(Duration::from_millis(100));
    let notches = |w: &mut Wire, axis: u32, n: i32| -> Result<(), String> {
        w.request(pointer, axis_source, &[Arg::Uint(wheel_source)])?;
        let args = [Arg::Uint(2), Arg::Uint(axis), Arg::Fixed(15.0 * f64::from(n)), Arg::Int(n)];
        w.request(pointer, axis_discrete, &args)?;
        w.request(pointer, frame, &[])?;
        w.roundtrip()
    };
    notches(&mut w, vertical, 1)?;
    let second = Duration::from_secs(1);
    if !until(2 * second, || *WHEEL.lock().unwrap() == (0.0, -1.0)) {
        return Err(format!("a notch down, the window was told {:?}", *WHEEL.lock().unwrap()));
    }
    notches(&mut w, horizontal, 2)?;
    if !until(2 * second, || *WHEEL.lock().unwrap() == (-2.0, -1.0)) {
        return Err(format!("then two to the right, the window was told {:?}", *WHEEL.lock().unwrap()));
    }
    // Out of the way: the pointer goes with the connection.
    Ok(())
}

/// An input method (`zwp_input_method_v2`, as fcitx5 or IBus would be)
/// on the window's seat: sway hands it the window's text input, which the
/// window turns on as a terminal's. The method shows a composition, then
/// types the text chosen; the window is told each. When the method goes
/// (its connection with it), the composition the window shows ends.
fn input_method() -> Result<(), String> {
    let (activate, content_type, done) = (0, 4, 5);
    let (commit_string, set_preedit_string, commit) = (0, 1, 3);
    let mut w = Wire::connect()?;
    let seat = w.bind("wl_seat", 1)?;
    let manager = w.bind("zwp_input_method_manager_v2", 1)?;
    let method = w.new_id();
    w.request(manager, 0, &[Arg::Object(seat), Arg::Object(method)])?; // get_input_method
    // The method's events until it is turned on (`activate`, then `done`).
    let mut events = Vec::new();
    let start = Instant::now();
    while !events.iter().any(|(op, _)| *op == done) || !events.iter().any(|(op, _)| *op == activate) {
        if start.elapsed() > Duration::from_secs(3) {
            return Err(format!("the input method was not turned on: it heard {:?}", events));
        }
        w.roundtrip()?;
        events.extend(w.events_for(method).into_iter().map(|e| (e.opcode, e.body)));
        std::thread::sleep(Duration::from_millis(20));
    }
    let word = |b: &[u8], n: usize| u32::from_ne_bytes(b[4 * n..4 * n + 4].try_into().unwrap());
    let purpose = events.iter().rev().find(|(op, _)| *op == content_type).map(|(_, b)| word(b, 1));
    if purpose != Some(13) {
        return Err(format!("the window's text input did not say it is a terminal: purpose {:?}", purpose));
    }
    let serial = events.iter().filter(|(op, _)| *op == done).count() as u32;

    w.request(method, set_preedit_string, &[Arg::Str("ka"), Arg::Int(2), Arg::Int(2)])?;
    w.request(method, commit, &[Arg::Uint(serial)])?;
    w.roundtrip()?;
    let second = Duration::from_secs(1);
    if !until(2 * second, || PREEDITS.lock().unwrap().last().map(String::as_str) == Some("ka")) {
        return Err(format!("composing ka, the window was told {:?}", PREEDITS.lock().unwrap()));
    }
    w.request(method, commit_string, &[Arg::Str("か")])?;
    w.request(method, commit, &[Arg::Uint(serial)])?;
    w.roundtrip()?;
    if !until(2 * second, || *COMMITTED.lock().unwrap() == "か") {
        return Err(format!("typing か, the window was told {:?}", COMMITTED.lock().unwrap()));
    }
    if PREEDITS.lock().unwrap().last().map(String::as_str) != Some("") {
        return Err(format!("typed, and the window was told {:?}", PREEDITS.lock().unwrap()));
    }
    w.request(method, set_preedit_string, &[Arg::Str("n"), Arg::Int(1), Arg::Int(1)])?;
    w.request(method, commit, &[Arg::Uint(serial)])?;
    w.roundtrip()?;
    if !until(2 * second, || PREEDITS.lock().unwrap().last().map(String::as_str) == Some("n")) {
        return Err(format!("composing n, the window was told {:?}", PREEDITS.lock().unwrap()));
    }
    drop(w);
    if !until(2 * second, || PREEDITS.lock().unwrap().last().map(String::as_str) == Some("")) {
        return Err(format!("the method gone, the window was told {:?}", PREEDITS.lock().unwrap()));
    }
    Ok(())
}

/// The child: the window, and the person beside it.
fn child(waits: bool) {
    let controller = std::thread::spawn(|| {
        if let Err(problem) = control() {
            *PROBLEM.lock().unwrap() = Some(problem);
            window::order_quit();
        }
    });
    let conf = Conf {
        window_title: String::from("patter-miniquad wayland test"),
        // As patter: drawn at the monitor's scale.
        high_dpi: true,
        platform: Platform {
            linux_backend: LinuxBackend::WaylandOnly,
            linux_wm_class: APP_ID,
            blocking_event_loop: waits,
            wayland_blocking_event_loop: Some(waits),
            ..Default::default()
        },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Window));
    controller.join().unwrap();
    assert_eq!(*PROBLEM.lock().unwrap(), None);
}

/// A headless sway with a runtime directory of its own, and a keyboard on
/// its seat for the test's length (without one a `wtype` brings a keyboard
/// and takes it away with its keys, before the window has bound it).
struct Sway {
    dir: PathBuf,
    socket: String,
    sway: Child,
    keyboard: Option<Child>,
}

impl Sway {
    fn start() -> Option<Sway> {
        let dir = std::env::temp_dir().join(format!("patter-mq-wayland-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok()?;
        let config = dir.join("sway.conf");
        std::fs::write(&config, "output HEADLESS-1 resolution 1280x800 scale 1\ndefault_border none\n").ok()?;
        let sway = Command::new("sway")
            .arg("-c")
            .arg(&config)
            .env("XDG_RUNTIME_DIR", &dir)
            .env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            // Drawn on the processor, as on a machine with no GPU (CI):
            // the same test everywhere. The window's EGL is software too
            // (`LIBGL_ALWAYS_SOFTWARE`, for the child).
            .env("WLR_RENDERER", "pixman")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut me = Sway { dir, socket: String::new(), sway, keyboard: None };
        let found = until(Duration::from_secs(5), || {
            let names = std::fs::read_dir(&me.dir).into_iter().flatten().flatten();
            match names.map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| is_socket_name(n)) {
                Some(name) => {
                    me.socket = name;
                    true
                }
                None => false,
            }
        });
        if !found || !until(Duration::from_secs(5), || me.ipc().is_some()) {
            eprintln!("skipped: sway did not start");
            return None;
        }
        me.keyboard = me.command("wtype").args(["-s", "600000", "-k", "Shift_L"]).spawn().ok();
        Some(me)
    }

    fn ipc(&self) -> Option<PathBuf> {
        let names = std::fs::read_dir(&self.dir).ok()?.flatten();
        names.map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("sway-ipc.")))
    }

    /// `program`, talking to this compositor only.
    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env("XDG_RUNTIME_DIR", &self.dir)
            .env("WAYLAND_DISPLAY", &self.socket)
            .env("SWAYSOCK", self.ipc().unwrap_or_default())
            .env_remove("DISPLAY")
            .stdin(Stdio::null());
        c
    }
}

impl Drop for Sway {
    fn drop(&mut self) {
        // The children, by their handles.
        if let Some(keyboard) = self.keyboard.as_mut() {
            let _ = keyboard.kill();
            let _ = keyboard.wait();
        }
        let _ = self.sway.kill();
        let _ = self.sway.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// "wayland-1", not "wayland-1.lock".
fn is_socket_name(name: &str) -> bool {
    name.strip_prefix("wayland-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[test]
fn the_window_on_a_real_compositor() {
    if let Ok(waits) = std::env::var(CHILD) {
        child(waits == "1");
        return;
    }
    for tool in ["sway", "swaymsg", "wtype", "wl-copy", "wl-paste"] {
        if run("sh", &["-c", &format!("command -v {}", tool)]).is_err() {
            eprintln!("skipped: no {}", tool);
            return;
        }
    }
    let Some(sway) = Sway::start() else { return };
    for waits in [true, false] {
        let mut window = sway
            .command(&std::env::current_exe().unwrap().to_string_lossy())
            .args(["--exact", "the_window_on_a_real_compositor", "--nocapture", "--test-threads=1"])
            .env(CHILD, if waits { "1" } else { "0" })
            .env("LC_ALL", "en_US.UTF-8")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .spawn()
            .expect("the test's own binary");
        let ended = until(Duration::from_secs(40), || matches!(window.try_wait(), Ok(Some(_))));
        if !ended {
            // The child, by its handle.
            let _ = window.kill();
        }
        let status = window.wait().unwrap();
        assert!(ended, "the window (loop waits: {}) was still open: the close while hidden was not heard", waits);
        assert!(status.success(), "the window (loop waits: {}): {}", waits, status);
        // Back to how the next window starts.
        let ws1 = sway.command("swaymsg").arg("workspace 1").output();
        let scale1 = sway.command("swaymsg").arg("output HEADLESS-1 scale 1").output();
        assert!(ws1.is_ok() && scale1.is_ok());
    }
}
