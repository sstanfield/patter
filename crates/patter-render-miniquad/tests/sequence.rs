//! A run of frames through one renderer, each compared with the software
//! renderer given the same frames (review of the copy of miniquad).
//! `examples/check.rs` draws scenes that each start from nothing; the
//! renderer's own state is what a session changes: atlas pages emptied,
//! replaced by another size or format (since D-110 the old texture is
//! deleted and OpenGL hands its name to the next), instance buffers that
//! outgrow themselves in the middle of a frame (deleted and made again),
//! popup bitmaps updated, destroyed and made again under the same id, the
//! offscreen target replaced. After every frame `redraw_last` must give
//! the same picture.
//!
//! The frames are made by hand (no fonts): patterns for glyphs, so that a
//! texel from the wrong place or the wrong texture shows.
//!
//! One test in this file (one window a process). It needs an X server and
//! skips without one:
//! `xvfb-run -a -s "-screen 0 1600x1200x24" cargo test -p patter-render-miniquad --test sequence`.
#![cfg(target_os = "linux")]

use std::cell::RefCell;
use std::rc::Rc;

use patter_platform::miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use patter_platform::miniquad::{self, EventHandler, window};
use patter_render::{
    AtlasFormat, AtlasUpdate, BgInstance, CellMetrics, Frame, GlyphInstance, Insets, RectInstance, Size, UiBatch,
    UiBitmapOp, UiFrame, UiQuad, WindowRenderer, render,
};
use patter_render_miniquad::MiniquadRenderer;
use patter_render_soft::SoftRenderer;

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

/// One frame's content.
#[derive(Default)]
struct Step {
    name: &'static str,
    /// The viewport (and the offscreen target).
    size: Size,
    bg: Vec<BgInstance>,
    glyphs: Vec<GlyphInstance>,
    rects: Vec<RectInstance>,
    pages: Vec<(u8, AtlasFormat, u32)>,
    updates: Vec<AtlasUpdate>,
    ui: Option<UiFrame>,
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
const SIZE: Size = Size::new(64, 32);

/// Coverage for a `w` by `h` region: every byte different from its
/// neighbors, by `seed`.
fn coverage(w: u32, h: u32, seed: u32) -> Vec<u8> {
    (0..w * h).map(|i| ((i * 37 + seed * 101 + 13) % 256) as u8).collect()
}

/// Premultiplied RGBA for a `w` by `h` region.
fn image(w: u32, h: u32, seed: u32) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| {
            let a = 128 + (i * 7 + seed) % 128;
            [(i * 31 + seed) % (a + 1), (i * 17 + seed * 3) % (a + 1), (i * 5 + seed * 7) % (a + 1), a].map(|v| v as u8)
        })
        .collect()
}

fn update(page: u8, format: AtlasFormat, at: (u32, u32, u32, u32), seed: u32) -> AtlasUpdate {
    let (x, y, w, h) = at;
    let data = match format {
        AtlasFormat::R8 => coverage(w, h, seed),
        AtlasFormat::Rgba8 => image(w, h, seed),
    };
    AtlasUpdate { page, x, y, w, h, data }
}

fn glyph(page: u8, kind: u8, pos: (i16, i16), at: (u32, u32, u32, u32), color: [u8; 4]) -> GlyphInstance {
    let (x, y, w, h) = at;
    GlyphInstance {
        pos: [pos.0, pos.1],
        size: [w as u16, h as u16],
        uv: [x as u16, y as u16],
        color,
        page,
        kind,
        _pad: [0; 2],
    }
}

fn bg(col: u16, row: u16, span: u16, color: [u8; 4]) -> BgInstance {
    BgInstance { col, row, span, flags: 0, color }
}

fn quad(dst: [i16; 4], src: [i16; 4], color: [u8; 4]) -> UiQuad {
    UiQuad { dst, src, clip: [0, 0, SIZE.w as i16, SIZE.h as i16], color }
}

/// A UI frame: the bitmap changes, and quads as (bitmap, quad), batched
/// by runs of one bitmap.
fn ui(ops: Vec<UiBitmapOp>, quads: &[(u32, UiQuad)]) -> UiFrame {
    let mut batches: Vec<UiBatch> = Vec::new();
    for (i, (bitmap, _)) in quads.iter().enumerate() {
        match batches.last_mut() {
            Some(b) if b.bitmap == *bitmap => b.count += 1,
            _ => batches.push(UiBatch { bitmap: *bitmap, first: i as u32, count: 1 }),
        }
    }
    UiFrame { ops, quads: quads.iter().map(|(_, q)| *q).collect(), batches }
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const MASK: u8 = GlyphInstance::MASK;
const COLOR: u8 = GlyphInstance::COLOR;

fn steps() -> Vec<Step> {
    use AtlasFormat::{R8, Rgba8};
    let mut v = Vec::new();

    // A page, a region 7 wide (rows that are no multiple of 4 bytes).
    let first = (3, 5, 7, 9);
    v.push(Step {
        name: "first",
        bg: vec![bg(0, 0, 3, [40, 0, 0, 255]), bg(4, 1, 2, [0, 40, 0, 255])],
        glyphs: vec![
            glyph(0, MASK, (1, 2), first, WHITE),
            glyph(0, MASK, (20, 10), first, [255, 200, 0, 255]),
            glyph(0, MASK, (-3, 20), first, [0, 200, 255, 255]),
        ],
        pages: vec![(0, R8, 64)],
        updates: vec![update(0, R8, first, 1)],
        ..Step::default()
    });

    // The same page announced again (an emptied atlas): what was there is
    // gone, a new region is filled.
    let second = (20, 20, 5, 5);
    v.push(Step {
        name: "page emptied",
        glyphs: vec![glyph(0, MASK, (1, 2), first, WHITE), glyph(0, MASK, (30, 3), second, WHITE)],
        pages: vec![(0, R8, 64)],
        updates: vec![update(0, R8, second, 2)],
        ..Step::default()
    });

    // The page at another size (the old texture goes), and a color page.
    let third = (100, 100, 11, 3);
    let picture = (1, 1, 6, 6);
    v.push(Step {
        name: "page of another size, a color page",
        glyphs: vec![
            glyph(0, MASK, (2, 2), third, WHITE),
            glyph(1, COLOR, (40, 4), picture, WHITE),
            glyph(0, MASK, (30, 20), second, WHITE),
        ],
        pages: vec![(0, R8, 128), (1, Rgba8, 64)],
        updates: vec![update(0, R8, third, 3), update(1, Rgba8, picture, 4)],
        ..Step::default()
    });

    // The two pages change format: each texture is deleted and the other
    // format's is made, likely under the name just freed.
    let fourth = (9, 9, 6, 7);
    v.push(Step {
        name: "pages change format",
        glyphs: vec![glyph(1, MASK, (2, 2), fourth, WHITE), glyph(0, COLOR, (40, 4), picture, WHITE)],
        pages: vec![(0, Rgba8, 64), (1, R8, 64)],
        updates: vec![update(1, R8, fourth, 5), update(0, Rgba8, picture, 6)],
        ..Step::default()
    });

    // More of everything than the buffers hold: backgrounds, decorations,
    // one long run of glyphs after forty short ones over two pages.
    let fifth = (30, 2, 3, 4);
    let mut glyphs = Vec::new();
    for i in 0..40i16 {
        let (page, at) = if i % 2 == 0 { (1, fourth) } else { (2, fifth) };
        glyphs.push(glyph(page, MASK, ((i * 5) % 60, (i * 3) % 24), at, [255, (i * 6) as u8, 80, 255]));
    }
    for i in 0..30i16 {
        glyphs.push(glyph(1, MASK, ((i * 7) % 58, (i * 11) % 25), fourth, [90, 255, (i * 8) as u8, 255]));
    }
    v.push(Step {
        name: "buffers outgrown",
        bg: (0..1500u16).map(|i| bg(i % 8, (i / 8) % 2, 1, [(i % 251) as u8, (i % 13 * 19) as u8, 60, 255])).collect(),
        glyphs,
        rects: (0..1100i16)
            .map(|i| RectInstance {
                pos: [(i * 3) % 60, (i * 7) % 30],
                size: [5, 2],
                color: [(i % 256) as u8, 255, (i % 7 * 36) as u8, 255],
                style: (i % 5) as u8,
                _pad: [0; 3],
            })
            .collect(),
        pages: vec![(2, R8, 64)],
        updates: vec![update(2, R8, fifth, 7)],
        ..Step::default()
    });

    // The popups: a bitmap, a solid fill.
    let fill = quad([2, 2, 20, 10], [0, 0, 1, 1], [0, 0, 120, 200]);
    let whole = |w: i16, h: i16, dst: [i16; 4]| quad(dst, [0, 0, w, h], WHITE);
    v.push(Step {
        name: "a popup bitmap",
        glyphs: vec![glyph(1, MASK, (2, 2), fourth, WHITE)],
        ui: Some(ui(
            vec![UiBitmapOp::Create { id: 1, w: 4, h: 4, data: image(4, 4, 8) }],
            &[(UiFrame::WHITE, fill), (1, whole(4, 4, [10, 4, 4, 4])), (1, whole(4, 4, [30, 10, 12, 8]))],
        )),
        ..Step::default()
    });
    v.push(Step {
        name: "the bitmap updated",
        glyphs: vec![glyph(1, MASK, (2, 2), fourth, WHITE)],
        ui: Some(ui(vec![UiBitmapOp::Update { id: 1, data: image(4, 4, 9) }], &[(1, whole(4, 4, [10, 4, 4, 4]))])),
        ..Step::default()
    });
    v.push(Step {
        name: "the bitmap destroyed and made again, and a second",
        glyphs: vec![glyph(1, MASK, (2, 2), fourth, WHITE)],
        ui: Some(ui(
            vec![
                UiBitmapOp::Destroy { id: 1 },
                UiBitmapOp::Create { id: 1, w: 3, h: 5, data: image(3, 5, 10) },
                UiBitmapOp::Create { id: 2, w: 2, h: 2, data: image(2, 2, 11) },
            ],
            &[(1, whole(3, 5, [10, 4, 3, 5])), (2, whole(2, 2, [40, 20, 8, 8])), (UiFrame::WHITE, fill)],
        )),
        ..Step::default()
    });

    // A popup bitmap goes and an atlas page is replaced in the same frame.
    let sixth = (50, 60, 9, 5);
    v.push(Step {
        name: "a bitmap destroyed, a page made",
        glyphs: vec![glyph(2, MASK, (5, 5), sixth, WHITE), glyph(1, MASK, (30, 2), fourth, WHITE)],
        pages: vec![(2, R8, 128)],
        updates: vec![update(2, R8, sixth, 12)],
        ui: Some(ui(vec![UiBitmapOp::Destroy { id: 2 }], &[(1, whole(3, 5, [20, 20, 6, 10]))])),
        ..Step::default()
    });

    // Another viewport: the offscreen target is replaced (its pass and its
    // texture deleted).
    v.push(Step {
        name: "another viewport",
        size: Size::new(48, 32),
        bg: vec![bg(1, 1, 4, [0, 0, 90, 255])],
        glyphs: vec![glyph(2, MASK, (5, 5), sixth, WHITE), glyph(0, COLOR, (30, 4), picture, WHITE)],
        ..Step::default()
    });
    v.push(Step {
        name: "the first viewport again",
        bg: vec![bg(1, 1, 4, [0, 0, 90, 255])],
        glyphs: vec![glyph(2, MASK, (5, 5), sixth, WHITE), glyph(0, COLOR, (30, 4), picture, WHITE)],
        ..Step::default()
    });
    v
}

/// How many pixels of `got` are not the software renderer's.
fn differing(got: &[u8], want: &[u8]) -> usize {
    assert_eq!(got.len(), want.len());
    got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0).filter(|(a, b)| a != b).count()
}

#[test]
fn a_run_of_frames_matches_the_software_renderer() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let conf = Conf {
        window_title: String::from("patter sequence check"),
        window_width: 64,
        window_height: 64,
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
        let mut gpu = MiniquadRenderer::new(window::new_rendering_backend());
        let mut soft = SoftRenderer::new();
        for step in steps() {
            let size = if step.size == Size::default() { SIZE } else { step.size };
            let frame = Frame {
                viewport: size,
                cell: CELL,
                padding: Insets::default(),
                clear: [10, 20, 30, 255],
                cols: (size.w / CELL.width) as u16,
                rows: (size.h / CELL.height) as u16,
                bg: &step.bg,
                glyphs: &step.glyphs,
                decorations: &step.rects,
                new_pages: &step.pages,
                atlas_updates: &step.updates,
                font_gamma: 1.0,
                ui: step.ui.as_ref(),
            };
            render(&frame, &mut soft);
            gpu.set_offscreen(Some(size));
            render(&frame, &mut gpu);
            let drawn = differing(&gpu.read_offscreen().unwrap(), soft.pixels());
            gpu.redraw_last();
            let again = differing(&gpu.read_offscreen().unwrap(), soft.pixels());
            slot.borrow_mut().push((step.name, drawn, again));
        }
        Box::new(Stage)
    });
    // (frame, pixels that differ when drawn, when drawn again).
    let all: Vec<(&str, usize, usize)> = out.borrow().clone();
    assert_eq!(all.len(), steps().len(), "every frame was drawn");
    let wrong: Vec<_> = all.iter().filter(|(_, drawn, again)| *drawn + *again > 0).collect();
    assert!(wrong.is_empty(), "frames that differ from the software renderer: {wrong:?}");
}
