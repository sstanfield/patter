//! The OpenGL renderer drawing into the window, compared with the software
//! renderer (review of the copy of miniquad). `examples/check.rs` draws
//! every scene offscreen; a window's frame goes through
//! `begin_default_pass` and `commit_frame`, which empties the GL layer's
//! binding cache, and an idle window is drawn with `redraw_last`. Here two
//! scenes are drawn into the window's back buffer, each then drawn again
//! with `redraw_last`, and read back before the buffers are swapped.
//!
//! One test in this file (one window a process). It needs an X server and
//! skips without one:
//! `xvfb-run -a -s "-screen 0 1600x1200x24" cargo test -p patter-render-miniquad --test window`.
#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::rc::Rc;

use patter_platform::miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use patter_platform::miniquad::gl::{GL_RGBA, GL_UNSIGNED_BYTE, glReadPixels};
use patter_platform::miniquad::{self, EventHandler, window};
use patter_render::WindowRenderer;
use patter_render_miniquad::MiniquadRenderer;

include!("../../../tests/golden/scenes.rs");

/// The window: as large as the largest of the scenes drawn.
const WIDTH: u32 = 448;
const HEIGHT: u32 = 84;

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

/// The frame of `size` in the window's back buffer (RGBA, top row first).
/// The renderer's viewport starts at OpenGL's origin, the window's bottom
/// left corner, so a frame smaller than the window lies there.
fn back_buffer(size: Size) -> Vec<u8> {
    let mut data = vec![0u8; (size.w * size.h * 4) as usize];
    // SAFETY: the window's context is current and its framebuffer is the
    // bound one after a frame; `data` holds `size.w * size.h` RGBA pixels,
    // whose rows of 4 bytes a pixel need no padding.
    unsafe { glReadPixels(0, 0, size.w as i32, size.h as i32, GL_RGBA, GL_UNSIGNED_BYTE, data.as_mut_ptr().cast()) };
    let row = (size.w * 4) as usize;
    let mut flipped = Vec::with_capacity(data.len());
    for r in (0..size.h as usize).rev() {
        flipped.extend_from_slice(&data[r * row..(r + 1) * row]);
    }
    flipped
}

/// How many pixels of `got` are not the software renderer's.
fn differing(got: &[u8], want: &[u8]) -> usize {
    assert_eq!(got.len(), want.len());
    got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0).filter(|(a, b)| a != b).count()
}

#[test]
fn frames_in_the_window_match_the_software_renderer() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let conf = Conf {
        window_title: String::from("patter window check"),
        window_width: WIDTH as i32,
        window_height: HEIGHT as i32,
        platform: Platform {
            linux_backend: LinuxBackend::X11Only,
            linux_x11_gl: LinuxX11Gl::GLXOnly,
            ..Default::default()
        },
        ..Default::default()
    };
    let out = Rc::new(RefCell::new(Vec::new()));
    let slot = out.clone();
    miniquad::start(conf, move || {
        let (w, h) = window::screen_size();
        assert_eq!((w as u32, h as u32), (WIDTH, HEIGHT), "the window's size (a window manager changed it?)");
        let mut gpu = MiniquadRenderer::new(window::new_rendering_backend());
        // Text and colors; then the popups' quads, with their own bitmaps;
        // then the first again, after a frame that used other textures.
        for name in ["colors", "ui_quads", "colors"] {
            let scene = scenes().into_iter().find(|s| s.name == name).unwrap();
            let mut soft = patter_render_soft::SoftRenderer::new();
            let size = scene.render_with(&mut soft);
            assert!(size.w <= WIDTH && size.h <= HEIGHT, "{name} is {size:?}");
            scene.render_with(&mut gpu);
            let drawn = differing(&back_buffer(size), soft.pixels());
            gpu.redraw_last();
            let again = differing(&back_buffer(size), soft.pixels());
            slot.borrow_mut().push((name, drawn, again));
        }
        Box::new(Stage)
    });
    let results = out.borrow().clone();
    assert_eq!(
        results,
        [("colors", 0, 0), ("ui_quads", 0, 0), ("colors", 0, 0)],
        "(scene, pixels that differ when drawn, when drawn again with redraw_last)"
    );
}
