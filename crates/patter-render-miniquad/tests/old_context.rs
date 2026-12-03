//! On an OpenGL context without what it needs, the renderer says so and
//! does not draw a wrong picture (review of the copy of miniquad).
//! `MiniquadRenderer::new` asserts `info().features.instancing`, which the
//! GL layer takes from the version string: everything that does not begin
//! with "2" or "OpenGL ES 2" passes, OpenGL 3.0 to 3.2 included, where
//! instanced arrays (OpenGL 3.3, or ARB_instanced_arrays) need not exist.
//! The window asks GLX for "2.1 or later", so such a context is what an
//! older driver gives.
//!
//! Mesa is told to leave the extension out
//! (`MESA_EXTENSION_OVERRIDE=-GL_ARB_instanced_arrays`) and then offers
//! OpenGL 3.2. With another driver the variable does nothing and the test
//! is the plain check of one scene.
//!
//! One test in this file (one window a process). It needs an X server and
//! skips without one:
//! `xvfb-run -a -s "-screen 0 1600x1200x24" cargo test -p patter-render-miniquad --test old_context`.
#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use patter_platform::miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use patter_platform::miniquad::{self, EventHandler, window};
use patter_render::WindowRenderer;
use patter_render_miniquad::MiniquadRenderer;

include!("../../../tests/golden/scenes.rs");

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

/// What the window's context was, and if the renderer took it: the
/// renderer's picture of the first scene and the software renderer's.
type Outcome = (String, Option<(Vec<u8>, Vec<u8>)>);

#[test]
fn a_context_without_instanced_arrays_is_refused_or_drawn_right() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    // SAFETY: the only test of this process, before anything else runs.
    unsafe { std::env::set_var("MESA_EXTENSION_OVERRIDE", "-GL_ARB_instanced_arrays") };
    let conf = Conf {
        window_title: String::from("patter old context check"),
        window_width: 320,
        window_height: 120,
        platform: Platform {
            linux_backend: LinuxBackend::X11Only,
            linux_x11_gl: LinuxX11Gl::GLXOnly,
            ..Default::default()
        },
        ..Default::default()
    };
    let out: Rc<RefCell<Option<Outcome>>> = Rc::new(RefCell::new(None));
    let slot = out.clone();
    miniquad::start(conf, move || {
        let ctx = window::new_rendering_backend();
        let version = ctx.info().gl_version_string;
        // Refusing the context (the panic that names what patter needs) is
        // a right answer.
        let pictures = catch_unwind(AssertUnwindSafe(|| MiniquadRenderer::new(ctx))).ok().map(|mut gpu| {
            let scene = scenes().into_iter().find(|s| s.name == "ascii_styles").unwrap();
            let mut soft = patter_render_soft::SoftRenderer::new();
            let size = scene.render_with(&mut soft);
            gpu.set_offscreen(Some(size));
            scene.render_with(&mut gpu);
            (gpu.read_offscreen().unwrap(), soft.pixels().to_vec())
        });
        *slot.borrow_mut() = Some((version, pictures));
        Box::new(Stage)
    });
    let (version, pictures) = out.borrow_mut().take().expect("the window ran the check");
    if let Some((gl, soft)) = pictures {
        let differing = gl.as_chunks::<4>().0.iter().zip(soft.as_chunks::<4>().0).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "pixels of ascii_styles that differ from the software renderer on {version:?}");
    }
}
