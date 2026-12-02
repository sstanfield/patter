//! The backend-independent part of rendering (`PLAN.md` section 14): the
//! [`FrameBuilder`] turns the terminal (plus cursor, selection and search
//! overlays) into flat instance lists, and a [`Renderer`] backend uploads and
//! draws them. All the thinking happens here, so a backend is small.
//!
//! Instances are in whole pixels (monospace text needs no subpixel positions,
//! and it keeps the text crisp and the caching exact). Per display row the
//! instances are cached by `(RowId, seq)`: unchanged rows are copied, and
//! after a scroll every row but the new one is a cache hit. Cursor, selection
//! and search highlight are applied per frame on top, so moving them never
//! invalidates a row.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

mod builder;
mod ui;

pub use builder::{FrameBuilder, FrameOptions, FrameStats, Overlays, Span, StatusLine};
pub use patter_font::{AtlasFormat, AtlasUpdate, CellMetrics};
pub use ui::{UiBatch, UiBitmapOp, UiFrame, UiLayer, UiQuad, blend_over, mul255, ui_texel};

/// A size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Size {
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

impl Size {
    /// A size.
    pub const fn new(w: u32, h: u32) -> Size {
        Size { w, h }
    }
}

/// Space around the grid, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Insets {
    /// Left.
    pub left: u32,
    /// Top.
    pub top: u32,
    /// Right.
    pub right: u32,
    /// Bottom.
    pub bottom: u32,
}

impl Insets {
    /// The same on all sides.
    pub const fn all(p: u32) -> Insets {
        Insets { left: p, top: p, right: p, bottom: p }
    }
}

/// An opaque color, `[r, g, b, a]`.
pub type Rgba = [u8; 4];

/// A cell background (run): `span` cells from (`col`, `row`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct BgInstance {
    /// First column.
    pub col: u16,
    /// Row.
    pub row: u16,
    /// Number of cells.
    pub span: u16,
    /// [`BgInstance::EXTEND_RIGHT`], [`BgInstance::EXTEND_DOWN`].
    pub flags: u16,
    /// Color.
    pub color: Rgba,
}

impl BgInstance {
    /// The run reaches the last column: also paint the padding to its right.
    pub const EXTEND_RIGHT: u16 = 1;
    /// The run is on the last row: also paint the padding below.
    pub const EXTEND_DOWN: u16 = 2;
}

/// A glyph: an atlas region drawn at a pixel position, tinted by `color`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct GlyphInstance {
    /// Top-left corner in the viewport.
    pub pos: [i16; 2],
    /// Size (also of the atlas region).
    pub size: [u16; 2],
    /// Atlas position of the region.
    pub uv: [u16; 2],
    /// Text color.
    pub color: Rgba,
    /// Atlas page.
    pub page: u8,
    /// [`GlyphInstance::MASK`] (coverage tinted by `color`) or
    /// [`GlyphInstance::COLOR`] (an RGBA image).
    pub kind: u8,
    /// Padding.
    pub _pad: [u8; 2],
}

impl GlyphInstance {
    /// Coverage from an R8 page, multiplied by `color`.
    pub const MASK: u8 = 0;
    /// Premultiplied RGBA from an RGBA page (color emoji, from M7).
    pub const COLOR: u8 = 1;
}

/// A filled rectangle with a line pattern: underlines (all styles),
/// strikethrough, overline, non-block cursors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct RectInstance {
    /// Top-left corner in the viewport.
    pub pos: [i16; 2],
    /// Size.
    pub size: [u16; 2],
    /// Color.
    pub color: Rgba,
    /// One of the `RectInstance` style constants.
    pub style: u8,
    /// Padding.
    pub _pad: [u8; 3],
}

impl RectInstance {
    /// Filled.
    pub const SOLID: u8 = 0;
    /// Two lines: the top and bottom thirds of the rectangle.
    pub const DOUBLE: u8 = 1;
    /// A zigzag of thickness `h / 3` filling the rectangle's height, period
    /// `4 × thickness`, phase from the absolute x.
    pub const CURLY: u8 = 2;
    /// Squares of side `h`, `h` apart, phase from the absolute x.
    pub const DOTTED: u8 = 3;
    /// Dashes of `3 × max(h, 2)` with gaps of `2 × max(h, 2)`, phase from x.
    pub const DASHED: u8 = 4;
}

/// What a backend draws. Built by [`FrameBuilder::build`].
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// The window's drawable size.
    pub viewport: Size,
    /// Cell size.
    pub cell: CellMetrics,
    /// Space around the grid.
    pub padding: Insets,
    /// The default background (fills everything first).
    pub clear: Rgba,
    /// Columns and rows of the grid.
    pub cols: u16,
    /// See `cols`.
    pub rows: u16,
    /// Cell backgrounds, drawn first.
    pub bg: &'a [BgInstance],
    /// Glyphs, drawn second.
    pub glyphs: &'a [GlyphInstance],
    /// Decorations, drawn last.
    pub decorations: &'a [RectInstance],
    /// Atlas pages the backend must have before drawing: (index, format, side).
    pub new_pages: &'a [(u8, AtlasFormat, u32)],
    /// Atlas regions to upload before drawing.
    pub atlas_updates: &'a [AtlasUpdate],
    /// Coverage gamma: displayed coverage is `coverage ^ (1 / gamma)`.
    pub font_gamma: f32,
    /// The UI (popups), drawn last; `None` when none is shown. Set by the
    /// application after building (the builder leaves it `None`).
    pub ui: Option<&'a UiFrame>,
}

/// A backend. The frame builder decides everything; a backend uploads and
/// draws (`PLAN.md` 14.1).
pub trait Renderer {
    /// Starts a frame; everything is cleared to `clear`.
    fn begin_frame(&mut self, viewport: Size, clear: Rgba);
    /// Creates atlas page `page` (pages are numbered by the frame builder).
    fn create_atlas_page(&mut self, page: u8, format: AtlasFormat, size: u32);
    /// Replaces a region of a page with tightly packed pixels.
    fn update_atlas(&mut self, update: &AtlasUpdate);
    /// Draws backgrounds, glyphs, decorations and the UI, in that order.
    fn draw_grid(&mut self, frame: &Frame<'_>);
    /// Applies a change to a UI bitmap (before `draw_grid`; in order). Every
    /// backend also keeps bitmap [`UiFrame::WHITE`], 1×1 white.
    fn ui_bitmap(&mut self, op: &UiBitmapOp);
    /// Ends the frame (presents).
    fn end_frame(&mut self);
    /// True if the backend lost its textures (call
    /// [`FrameBuilder::renderer_lost`] and draw again).
    fn context_lost(&mut self) -> bool {
        false
    }
}

/// The visual bell's color as it is blended: premultiplied by its alpha in
/// whole bytes, then over every pixel of the frame with [`blend_over`]
/// (the arithmetic of UI quads and glyphs, which every GPU matches; the
/// frame stays opaque).
pub fn flash_premultiplied(color: Rgba) -> Rgba {
    let m = |k: usize| mul255(u32::from(color[k]), u32::from(color[3])) as u8;
    [m(0), m(1), m(2), color[3]]
}

/// What the application needs from a GPU backend beyond [`Renderer`]: the
/// window's back buffer is not kept between frames, the visual bell, and
/// offscreen drawing (screenshots, the GPU-versus-software checks).
pub trait WindowRenderer: Renderer {
    /// The graphics API and device, for `--stats` and the checks.
    fn info(&self) -> alloc::string::String;
    /// Draws the last frame again without new data (nothing changed, or
    /// synchronized output holds the screen).
    fn redraw_last(&mut self);
    /// The visual bell: `Some(color)` (with alpha) is drawn over every
    /// frame until `None`.
    fn set_flash(&mut self, color: Option<Rgba>);
    /// Draws into an offscreen image of `size` instead of the window;
    /// `None` draws to the window again.
    fn set_offscreen(&mut self, size: Option<Size>);
    /// The offscreen image (RGBA, top row first), after a frame was drawn
    /// with [`set_offscreen`](Self::set_offscreen).
    fn read_offscreen(&mut self) -> Option<alloc::vec::Vec<u8>>;
}

/// Draws a frame with a backend: begin, create pages, upload, draw, end.
pub fn render(frame: &Frame<'_>, r: &mut dyn Renderer) {
    r.begin_frame(frame.viewport, frame.clear);
    for &(page, format, size) in frame.new_pages {
        r.create_atlas_page(page, format, size);
    }
    for u in frame.atlas_updates {
        r.update_atlas(u);
    }
    if let Some(ui) = frame.ui {
        for op in &ui.ops {
            r.ui_bitmap(op);
        }
    }
    r.draw_grid(frame);
    r.end_frame();
}

const _: () = assert!(core::mem::size_of::<GlyphInstance>() == 20);
const _: () = assert!(core::mem::size_of::<BgInstance>() == 12);
const _: () = assert!(core::mem::size_of::<RectInstance>() == 16);

/// Glyph coverage through the `font_gamma` curve: `table[c]` is
/// `round(255 · (c/255)^(1/gamma))`. The soft renderer applies it; GPU
/// backends upload the same table, so both use identical values.
pub fn gamma_table(gamma: f32) -> [u8; 256] {
    let inv = if gamma.is_finite() && gamma > 0.0 { 1.0 / gamma } else { 1.0 };
    let mut t = [0u8; 256];
    for (i, v) in t.iter_mut().enumerate() {
        *v = (powf(i as f32 / 255.0, inv) * 255.0 + 0.5) as u8;
    }
    t
}

/// `x^y` for `x` in [0, 1] (no libm in no_std): exp(y · ln x) by series.
fn powf(x: f32, y: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if y == 1.0 || x >= 1.0 {
        return x.min(1.0);
    }
    // x = m · 2^-e with m in [0.5, 1), so the series below converges fast
    // (|z| <= 1/3; near 0 it would need thousands of terms).
    let (mut m, mut e) = (x, 0);
    while m < 0.5 {
        m *= 2.0;
        e += 1;
    }
    // ln m via atanh series: ln m = 2 atanh((m - 1) / (m + 1)).
    let z = (m - 1.0) / (m + 1.0);
    let (z2, mut term, mut ln) = (z * z, z, 0.0f32);
    for k in 0..12 {
        ln += term / (2 * k + 1) as f32;
        term *= z2;
    }
    let ln = 2.0 * ln - e as f32 * core::f32::consts::LN_2;
    let t = ln * y;
    // exp(t) for t <= 0: exp(t) = exp(r) · 2^-n with r in (-ln 2, 0], so the
    // series neither cancels nor needs many terms.
    let mut n = 0;
    let mut r = t;
    while r <= -core::f32::consts::LN_2 && n < 150 {
        r += core::f32::consts::LN_2;
        n += 1;
    }
    let (mut sum, mut term) = (1.0f32, 1.0f32);
    for k in 1..12 {
        term *= r / k as f32;
        sum += term;
    }
    for _ in 0..n {
        sum *= 0.5;
    }
    sum.clamp(0.0, 1.0)
}

#[cfg(test)]
mod gamma_tests {
    use super::*;

    #[test]
    fn gamma_curve() {
        assert!((powf(0.25, 0.5) - 0.5).abs() < 1e-4);
        assert!((powf(0.5, 1.0 / 1.4) - 0.6095).abs() < 1e-3);
        // Every coverage value, against the platform's pow (the GPU's), for
        // the gammas people use. The series once diverged near 0.
        extern crate std;
        for g in [0.5f32, 1.0, 1.4, 1.8, 2.2, 3.0] {
            for i in 0..=255 {
                let x = i as f32 / 255.0;
                let (got, want) = (powf(x, 1.0 / g), std::primitive::f32::powf(x, 1.0 / g));
                assert!((got - want).abs() < 2e-6, "{x}^(1/{g}): {got} vs {want}");
            }
        }
        assert!(gamma_table(1.0).iter().enumerate().all(|(i, v)| *v as usize == i));
        assert_eq!(gamma_table(f32::NAN), gamma_table(1.0));
    }
}
