//! Review 2026-12-04: an atlas update whose region runs past a page's
//! edge, drawn by Metal and by the software renderer (the specification).
#![cfg(target_os = "macos")]

use patter_font::{AtlasFormat, AtlasUpdate, CellMetrics};
use patter_render::{Frame, GlyphInstance, Insets, Size, WindowRenderer, render};
use patter_render_metal::MetalRenderer;
use patter_render_soft::SoftRenderer;

/// An update over rows 60 to 67 of a 64-row page: Metal (and OpenGL) refuse
/// it whole (D-151: the region is checked against the page), the software
/// renderer writes the four rows that fit and stops. A glyph drawn from
/// rows 60 to 63 is then white in the software renderer and empty in
/// Metal. Nothing in patter makes such an update today (the atlas's own
/// regions fit), but "a GPU backend must reproduce `patter-render-soft`
/// exactly" (trap 8), and D-151 made the misuse cases agree on the data's
/// size, not on the region.
#[test]
fn an_update_past_the_page_edge_is_drawn_alike() {
    let mut gpu = match MetalRenderer::headless() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("no Metal here ({e}): skipped");
            return;
        }
    };
    let viewport = Size::new(8, 8);
    let cell = CellMetrics {
        width: 4,
        height: 4,
        baseline: 3,
        underline_y: 3,
        underline_thickness: 1,
        strike_y: 2,
        strike_thickness: 1,
    };
    let pages = [(0u8, AtlasFormat::R8, 64u32)];
    let updates = [AtlasUpdate { page: 0, x: 0, y: 60, w: 4, h: 8, data: vec![255; 32] }];
    let glyphs = [GlyphInstance {
        pos: [0, 0],
        size: [4, 4],
        uv: [0, 60],
        color: [255, 255, 255, 255],
        page: 0,
        kind: GlyphInstance::MASK,
        _pad: [0; 2],
    }];
    let frame = Frame {
        viewport,
        cell,
        padding: Insets::all(0),
        clear: [0, 0, 0, 255],
        cols: 2,
        rows: 2,
        bg: &[],
        glyphs: &glyphs,
        decorations: &[],
        new_pages: &pages,
        atlas_updates: &updates,
        font_gamma: 1.0,
        ui: None,
    };
    gpu.set_offscreen(Some(viewport));
    render(&frame, &mut gpu);
    let metal = gpu.read_offscreen().unwrap();
    let mut soft = SoftRenderer::new();
    render(&frame, &mut soft);
    let px = |p: &[u8]| p[..4].to_vec();
    assert_eq!(px(&metal), px(soft.pixels()), "the glyph's first pixel: Metal, then the software renderer");
}
