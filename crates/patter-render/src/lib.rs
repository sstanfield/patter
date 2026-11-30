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

pub use builder::{FrameBuilder, FrameOptions, FrameStats, Overlays, Span};
pub use patter_font::{AtlasFormat, AtlasUpdate, CellMetrics};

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
    /// Draws backgrounds, glyphs and decorations, in that order.
    fn draw_grid(&mut self, frame: &Frame<'_>);
    /// Ends the frame (presents).
    fn end_frame(&mut self);
    /// True if the backend lost its textures (call
    /// [`FrameBuilder::renderer_lost`] and draw again).
    fn context_lost(&mut self) -> bool {
        false
    }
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
    r.draw_grid(frame);
    r.end_frame();
}

const _: () = assert!(core::mem::size_of::<GlyphInstance>() == 20);
const _: () = assert!(core::mem::size_of::<BgInstance>() == 12);
const _: () = assert!(core::mem::size_of::<RectInstance>() == 16);
