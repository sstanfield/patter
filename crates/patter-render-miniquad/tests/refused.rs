//! What the renderer is handed that does not fit is refused, not a panic
//! (the review of the copy of miniquad, its Later list). A popup bitmap's
//! update of the wrong length went to `texture_update_part`, which panics
//! on it; the software renderer (the specification) ignores a short update
//! and takes the first bytes of a long one, and the OpenGL renderer now
//! does the same. A bitmap made from too few bytes is not made. And an
//! offscreen target OpenGL cannot draw into (no pixels) is no target:
//! `read_offscreen` has nothing to give.
//!
//! One test in this file (one window a process). It needs an X server and
//! skips without one:
//! `xvfb-run -a -s "-screen 0 1600x1200x24" cargo test -p patter-render-miniquad --test refused`.
#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use patter_platform::miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use patter_platform::miniquad::{self, EventHandler, window};
use patter_render::{CellMetrics, Frame, Insets, Size, UiBatch, UiBitmapOp, UiFrame, UiQuad, WindowRenderer, render};
use patter_render_miniquad::MiniquadRenderer;
use patter_render_soft::SoftRenderer;

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

const CELL: CellMetrics = CellMetrics {
    width: 8,
    height: 16,
    baseline: 12,
    underline_y: 13,
    underline_thickness: 1,
    strike_y: 8,
    strike_thickness: 1,
};
const SIZE: Size = Size::new(16, 16);

/// Premultiplied RGBA, `n` texels, by `seed`.
fn image(n: u32, seed: u32) -> Vec<u8> {
    (0..n)
        .flat_map(|i| [(i * 31 + seed) % 128, (i * 17 + seed * 3) % 128, (i * 5 + seed * 7) % 128, 200])
        .map(|v| v as u8)
        .collect()
}

/// Bitmap 1 (2 by 2) stretched over the frame, after `ops`.
fn ui(ops: Vec<UiBitmapOp>) -> UiFrame {
    let quad = UiQuad { dst: [0, 0, 16, 16], src: [0, 0, 2, 2], clip: [0, 0, 16, 16], color: [255; 4] };
    UiFrame { ops, quads: vec![quad], batches: vec![UiBatch { bitmap: 1, first: 0, count: 1 }] }
}

fn steps() -> Vec<(&'static str, UiFrame)> {
    vec![
        ("made", ui(vec![UiBitmapOp::Create { id: 1, w: 2, h: 2, data: image(4, 1) }])),
        ("updated", ui(vec![UiBitmapOp::Update { id: 1, data: image(4, 2) }])),
        ("a short update", ui(vec![UiBitmapOp::Update { id: 1, data: image(1, 3) }])),
        ("a long update", ui(vec![UiBitmapOp::Update { id: 1, data: image(5, 4) }])),
        ("an empty update", ui(vec![UiBitmapOp::Update { id: 1, data: vec![] }])),
        // Bitmap 2 from too few bytes, not drawn (the software renderer
        // would read past them).
        ("a short bitmap", ui(vec![UiBitmapOp::Create { id: 2, w: 2, h: 2, data: image(1, 5) }])),
        ("an update of the short bitmap", ui(vec![UiBitmapOp::Update { id: 2, data: image(4, 6) }])),
    ]
}

/// How many pixels of `got` are not the software renderer's.
fn differing(got: &[u8], want: &[u8]) -> usize {
    assert_eq!(got.len(), want.len());
    got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0).filter(|(a, b)| a != b).count()
}

#[test]
fn what_does_not_fit_is_refused() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let conf = Conf {
        window_title: String::from("patter refused check"),
        window_width: 64,
        window_height: 64,
        platform: Platform {
            linux_backend: LinuxBackend::X11Only,
            linux_x11_gl: LinuxX11Gl::GLXOnly,
            ..Default::default()
        },
        ..Default::default()
    };
    // (step, pixels that differ from the software renderer, or a panic).
    let out = Rc::new(RefCell::new(Vec::new()));
    let offscreen = Rc::new(RefCell::new(None));
    let (slot, offscreen_slot) = (out.clone(), offscreen.clone());
    miniquad::start(conf, move || {
        let mut gpu = MiniquadRenderer::new(window::new_rendering_backend());
        let mut soft = SoftRenderer::new();
        gpu.set_offscreen(Some(SIZE));
        for (name, ui) in steps() {
            let frame = Frame {
                viewport: SIZE,
                cell: CELL,
                padding: Insets::default(),
                clear: [10, 20, 30, 255],
                cols: 2,
                rows: 1,
                bg: &[],
                glyphs: &[],
                decorations: &[],
                new_pages: &[],
                atlas_updates: &[],
                font_gamma: 1.0,
                ui: Some(&ui),
            };
            render(&frame, &mut soft);
            let drawn = catch_unwind(AssertUnwindSafe(|| {
                render(&frame, &mut gpu);
                differing(&gpu.read_offscreen().unwrap(), soft.pixels())
            }));
            slot.borrow_mut().push((name, drawn.map_err(|_| "panicked")));
        }
        // A target with no pixels.
        let none = catch_unwind(AssertUnwindSafe(|| {
            gpu.set_offscreen(Some(Size::new(0, 0)));
            gpu.read_offscreen()
        }));
        *offscreen_slot.borrow_mut() = Some(none.map_err(|_| "panicked"));
        Box::new(Stage)
    });
    let all = out.borrow().clone();
    let want: Vec<_> = steps().iter().map(|(name, _)| (*name, Ok(0))).collect();
    assert_eq!(all, want, "(step, pixels unlike the software renderer's)");
    assert_eq!(*offscreen.borrow(), Some(Ok(None)), "a target with no pixels");
}
