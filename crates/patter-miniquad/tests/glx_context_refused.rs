//! A GLX context that cannot be made once the window exists. GLX is
//! there, it has `GLX_ARB_create_context` and a configuration, the window
//! is made, and then the driver refuses the context: the copy asks for
//! OpenGL 2.1, and a driver may offer less. That was a panic, where
//! `GLXWithEGLFallback` could have gone on to EGL, or `try_start` could
//! have said why there is no window.
//!
//! Mesa is told to offer OpenGL 2.0 at most (`MESA_GL_VERSION_OVERRIDE`,
//! Mesa's own variable): GLX alone is then an error, and the window that
//! was made for it is gone; with the fallback the window opens on EGL
//! (OpenGL ES 2, which the variable leaves alone), and it is the only
//! window of its name. A driver that is not Mesa ignores the variable:
//! then GLX works and the test says it proves nothing.
//!
//! One test in this file: a process opens one miniquad window. It needs
//! an X server, EGL and `xwininfo`, and skips without them
//! (`xvfb-run -a cargo test -p patter-miniquad --test glx_context_refused`).
#![cfg(target_os = "linux")]

mod x11;

use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use miniquad::{EventHandler, window};

const TITLE: &str = "patter-miniquad refused GLX context test";

static MADE: AtomicBool = AtomicBool::new(false);
/// How many windows of the title the server had while the second ran.
static WINDOWS: AtomicUsize = AtomicUsize::new(0);

/// Counts the windows called `TITLE` (shown or not) and closes.
struct Count;

impl EventHandler for Count {
    fn update(&mut self) {
        MADE.store(true, Ordering::SeqCst);
        let tree = Command::new("xwininfo").args(["-root", "-tree"]).output().expect("xwininfo");
        let name = format!("\"{TITLE}\"");
        WINDOWS.store(String::from_utf8_lossy(&tree.stdout).matches(&name).count(), Ordering::SeqCst);
        window::order_quit();
    }
    fn draw(&mut self) {}
}

fn conf(gl: LinuxX11Gl) -> Conf {
    Conf {
        window_title: String::from(TITLE),
        window_width: 200,
        window_height: 100,
        platform: Platform { linux_backend: LinuxBackend::X11Only, linux_x11_gl: gl, ..Default::default() },
        ..Default::default()
    }
}

#[test]
fn a_glx_context_refused_after_the_window_is_an_error_and_egl_follows() {
    if !x11::usable() {
        return;
    }
    // SAFETY: the one test of this process, and no other thread of it is
    // running: nothing else reads the environment.
    unsafe { std::env::set_var("MESA_GL_VERSION_OVERRIDE", "2.0") };

    let glx_alone = std::panic::catch_unwind(|| miniquad::try_start(conf(LinuxX11Gl::GLXOnly), || Box::new(Count)));
    let Ok(glx_alone) = glx_alone else { panic!("a GLX context that cannot be made is a panic") };
    if glx_alone.is_ok() {
        eprintln!("proves nothing: the driver made an OpenGL 2.1 context all the same (not Mesa?)");
        return;
    }
    assert!(!MADE.load(Ordering::SeqCst), "the handler was made without a context");
    let message = glx_alone.unwrap_err().0;
    assert!(message.starts_with("X11: GLX:"), "{message}");

    let with_egl = miniquad::try_start(conf(LinuxX11Gl::GLXWithEGLFallback), || Box::new(Count));
    assert_eq!(with_egl, Ok(()), "the window on EGL");
    assert!(MADE.load(Ordering::SeqCst), "the window on EGL ran");
    assert_eq!(WINDOWS.load(Ordering::SeqCst), 1, "the window GLX could not use is gone");
}
