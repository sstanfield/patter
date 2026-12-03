//! An X server without the GLX extension (review of the copy). The
//! window can run on EGL instead, and `LinuxX11Gl::GLXWithEGLFallback`,
//! the default, says it will. Upstream fell back only when libGL was
//! missing or the extension was; for everything else GLX can lack it
//! panicked, and when the second choice failed too it unwrapped: a panic
//! where `X11WithWaylandFallback` could have gone on to Wayland, or the
//! program could have said why it has no window. The EGL loop had not been
//! run at all.
//!
//! The test starts an X server of its own (`Xvfb -extension GLX`), so it
//! needs Xvfb and EGL, and skips without Xvfb. One test: a process opens
//! one miniquad window.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use miniquad::{EventHandler, NoWindow, window};

static RAN: AtomicBool = AtomicBool::new(false);

/// A window that closes at its first frame.
struct QuitAtOnce;

impl EventHandler for QuitAtOnce {
    fn update(&mut self) {
        RAN.store(true, Ordering::SeqCst);
        window::order_quit();
    }
    fn draw(&mut self) {}
}

fn conf(gl: LinuxX11Gl) -> Conf {
    Conf {
        window_width: 200,
        window_height: 100,
        platform: Platform { linux_backend: LinuxBackend::X11Only, linux_x11_gl: gl, ..Default::default() },
        ..Default::default()
    }
}

#[test]
fn without_glx_the_window_is_on_egl_and_glx_alone_is_an_error() {
    // The server writes its display's number to descriptor 1 when it is
    // ready.
    let server = Command::new("Xvfb")
        .args(["-displayfd", "1", "-extension", "GLX", "-screen", "0", "640x480x24", "-nolisten", "tcp"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut server) = server else {
        eprintln!("skipped: no Xvfb");
        return;
    };
    let mut number = String::new();
    let read = BufReader::new(server.stdout.take().unwrap()).read_line(&mut number);
    assert!(matches!(read, Ok(n) if n > 0), "Xvfb did not say which display it is");
    // SAFETY: the one test of this process, and no other thread of it is
    // running: nothing else reads the environment.
    unsafe { std::env::set_var("DISPLAY", format!(":{}", number.trim())) };

    let glx_alone = miniquad::try_start(conf(LinuxX11Gl::GLXOnly), || Box::new(QuitAtOnce));
    let ran_on_glx = RAN.load(Ordering::SeqCst);
    let with_egl = miniquad::try_start(conf(LinuxX11Gl::GLXWithEGLFallback), || Box::new(QuitAtOnce));

    // The child, by its handle.
    let _ = server.kill();
    let _ = server.wait();

    assert_eq!(glx_alone, Err(NoWindow(String::from("X11: GLX: GLX extension not found"))));
    assert!(!ran_on_glx);
    assert_eq!(with_egl, Ok(()), "the window on EGL");
    assert!(RAN.load(Ordering::SeqCst), "the window on EGL ran");
}
