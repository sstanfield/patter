//! The OpenGL renderer on OpenGL ES 3, compared with the software renderer
//! on every golden scene (review of the copy of miniquad). A Wayland
//! session draws through EGL, which gives the renderer OpenGL ES (a
//! version 2 context is asked for and Mesa answers with 3.x), where
//! `examples/check.rs` runs on GLX and desktop OpenGL. Here the same check
//! runs on EGL in an X11 window, which needs no compositor.
//!
//! One test in this file (one window a process). It needs an X server and
//! skips without one:
//! `xvfb-run -a -s "-screen 0 1600x1200x24" cargo test -p patter-render-miniquad --test gles`.
#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::rc::Rc;

use patter_platform::miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use patter_platform::miniquad::{self, EventHandler, window};
use patter_render::WindowRenderer;
use patter_render_miniquad::MiniquadRenderer;

include!("../../../tests/golden/scenes.rs");
include!("../../../tests/golden/check.rs");

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

#[test]
fn the_renderer_on_opengl_es_matches_the_software_renderer() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let conf = Conf {
        window_title: String::from("patter GLES check"),
        window_width: 320,
        window_height: 120,
        platform: Platform {
            linux_backend: LinuxBackend::X11Only,
            linux_x11_gl: LinuxX11Gl::EGLOnly,
            ..Default::default()
        },
        ..Default::default()
    };
    let out = Rc::new(RefCell::new(None));
    let slot = out.clone();
    miniquad::start(conf, move || {
        let mut gpu = MiniquadRenderer::new(window::new_rendering_backend());
        let info = gpu.info();
        println!("{info}");
        let failed = check_gpu(&mut gpu, 0, "gles");
        *slot.borrow_mut() = Some((info, failed));
        Box::new(Stage)
    });
    let (info, failed) = out.borrow_mut().take().expect("the window ran the check");
    assert!(info.contains("OpenGL ES"), "EGL gave {info}, not OpenGL ES");
    assert_eq!(failed, 0, "scenes that differ from the software renderer on {info}");
}
