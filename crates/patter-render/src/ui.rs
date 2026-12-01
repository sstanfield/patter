//! Turbo Ferret's UI drawn by patter's own backends (`PLAN.md` 11.3).
//!
//! [`UiLayer`] implements Turbo Ferret's `Renderer`: it records the bitmaps
//! Turbo Ferret creates, updates and destroys ([`UiBitmapOp`], applied by the
//! backend in order before drawing) and its quads ([`UiQuad`], each with its
//! clip rectangle, in [`UiBatch`]es of one bitmap). A [`Frame`](crate::Frame)
//! carries the result as its fourth stream, drawn after the decorations.
//!
//! How a backend draws a quad is specified by `patter-render-soft` (the same
//! arithmetic as `turbo-ferret-soft`): destination pixel `i` samples texel
//! `floor(src_x + (i + 0.5) · src_w / dst_w)` clamped to the bitmap, the texel
//! is multiplied by the color per channel with `round(t · c / 255)`, and the
//! result (premultiplied) is blended over the frame with
//! `s + round(d · (255 − s_a) / 255)`. A solid fill is a textured quad on a
//! 1×1 white bitmap ([`UiFrame::WHITE`]), which gives the same result.

use alloc::vec::Vec;

use turbo_ferret::geom::{Rect, Size};
use turbo_ferret::render::{BitmapId, Quad, Renderer as TfRenderer};

/// A change to a UI bitmap (RGBA8, premultiplied, row-major).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiBitmapOp {
    /// A new bitmap.
    Create {
        /// Its id (reused after `Destroy`).
        id: u32,
        /// Width in texels.
        w: u32,
        /// Height in texels.
        h: u32,
        /// `w × h × 4` bytes.
        data: Vec<u8>,
    },
    /// New contents for a bitmap (same size).
    Update {
        /// Which.
        id: u32,
        /// `w × h × 4` bytes.
        data: Vec<u8>,
    },
    /// The bitmap is no longer used.
    Destroy {
        /// Which.
        id: u32,
    },
}

/// One UI rectangle, as the shaders read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(C)]
pub struct UiQuad {
    /// Destination: x, y, w, h in framebuffer pixels.
    pub dst: [i16; 4],
    /// Source texels: x, y, w, h (a negative w or h mirrors; x or y is then
    /// the right or bottom edge).
    pub src: [i16; 4],
    /// Clip: x0, y0, x1, y1 (pixels outside are not drawn).
    pub clip: [i16; 4],
    /// Premultiplied color, multiplied into the texel.
    pub color: [u8; 4],
}

/// Consecutive quads drawn with one bitmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiBatch {
    /// The bitmap ([`UiFrame::WHITE`] for solid fills).
    pub bitmap: u32,
    /// First quad in [`UiFrame::quads`].
    pub first: u32,
    /// Number of quads.
    pub count: u32,
}

/// What the UI drew in a frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiFrame {
    /// Bitmap changes since the last frame, to apply in order.
    pub ops: Vec<UiBitmapOp>,
    /// The quads, in drawing order.
    pub quads: Vec<UiQuad>,
    /// The quads grouped by bitmap.
    pub batches: Vec<UiBatch>,
}

impl UiFrame {
    /// The bitmap id of the 1×1 white bitmap every backend keeps for solid
    /// fills (Turbo Ferret's own ids start after it).
    pub const WHITE: u32 = 0;

    /// True if there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }
}

/// Records Turbo Ferret's drawing for patter's backends (see the module docs).
#[derive(Debug, Default)]
pub struct UiLayer {
    frame: UiFrame,
    /// Slot table for ids: `true` if live. Index 0 is the white bitmap.
    live: Vec<bool>,
}

fn clamp16(v: i32) -> i16 {
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

impl UiLayer {
    /// An empty layer.
    pub fn new() -> UiLayer {
        UiLayer { frame: UiFrame::default(), live: alloc::vec![true] }
    }

    /// What was drawn since [`begin_frame`](TfRenderer::begin_frame), and the
    /// bitmap changes not yet handed to a backend.
    pub fn frame(&self) -> &UiFrame {
        &self.frame
    }

    /// The bitmap changes were applied by the backend: forget them (the
    /// quads stay, for drawing the frame again).
    pub fn ops_applied(&mut self) {
        self.frame.ops.clear();
    }

    /// Drops the quads (nothing of the UI is shown).
    pub fn clear_quads(&mut self) {
        self.frame.quads.clear();
        self.frame.batches.clear();
    }
}

impl TfRenderer for UiLayer {
    fn begin_frame(&mut self, _viewport: Size) {
        self.clear_quads();
    }

    fn create_bitmap(&mut self, size: Size, rgba: &[u8]) -> Option<BitmapId> {
        let (w, h) = (u32::try_from(size.w).ok()?, u32::try_from(size.h).ok()?);
        let n = w as usize * h as usize * 4;
        if w == 0 || h == 0 || rgba.len() < n || w > 8192 || h > 8192 {
            return None;
        }
        let id = match self.live.iter().position(|l| !l) {
            Some(i) => i,
            None => {
                self.live.push(false);
                self.live.len() - 1
            }
        };
        self.live[id] = true;
        let id = u32::try_from(id).ok()?;
        self.frame.ops.push(UiBitmapOp::Create { id, w, h, data: rgba[..n].to_vec() });
        Some(BitmapId(id))
    }

    fn update_bitmap(&mut self, bitmap: BitmapId, rgba: &[u8]) {
        if bitmap.0 != UiFrame::WHITE && self.live.get(bitmap.0 as usize) == Some(&true) {
            self.frame.ops.push(UiBitmapOp::Update { id: bitmap.0, data: rgba.to_vec() });
        }
    }

    fn destroy_bitmap(&mut self, bitmap: BitmapId) {
        if bitmap.0 != UiFrame::WHITE
            && let Some(l @ true) = self.live.get_mut(bitmap.0 as usize)
        {
            *l = false;
            self.frame.ops.push(UiBitmapOp::Destroy { id: bitmap.0 });
        }
    }

    fn draw(&mut self, bitmap: Option<BitmapId>, clip: Rect, quads: &[Quad]) {
        let bitmap = bitmap.map_or(UiFrame::WHITE, |b| b.0);
        let clip = [clamp16(clip.x), clamp16(clip.y), clamp16(clip.x + clip.w), clamp16(clip.y + clip.h)];
        let first = self.frame.quads.len() as u32;
        for q in quads {
            if q.dst.w <= 0 || q.dst.h <= 0 || q.color.a == 0 && q.color.r == 0 && q.color.g == 0 && q.color.b == 0 {
                continue;
            }
            self.frame.quads.push(UiQuad {
                dst: [clamp16(q.dst.x), clamp16(q.dst.y), clamp16(q.dst.w), clamp16(q.dst.h)],
                src: [clamp16(q.src.x), clamp16(q.src.y), clamp16(q.src.w), clamp16(q.src.h)],
                clip,
                color: [q.color.r, q.color.g, q.color.b, q.color.a],
            });
        }
        let count = self.frame.quads.len() as u32 - first;
        if count == 0 {
            return;
        }
        match self.frame.batches.last_mut() {
            Some(b) if b.bitmap == bitmap && b.first + b.count == first => b.count += count,
            _ => self.frame.batches.push(UiBatch { bitmap, first, count }),
        }
    }
}

/// The texel for destination pixel `i` of a quad (relative to the quad):
/// `floor((2·src_x·dst_w + (2i + 1)·src_w) / (2·dst_w))`, clamped to
/// `0..size`. Shared by every backend's specification.
pub fn ui_texel(i: i32, src_x: i32, src_w: i32, dst_w: i32, size: i32) -> i32 {
    let num = 2 * src_x as i64 * dst_w as i64 + (2 * i as i64 + 1) * src_w as i64;
    let t = num.div_euclid(2 * dst_w.max(1) as i64);
    t.clamp(0, (size - 1).max(0) as i64) as i32
}

/// `round(a · b / 255)` for bytes (exact, ties up).
pub fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

/// Premultiplied `s` over `d` (bytes): `s + round(d · (255 − s_a) / 255)`.
pub fn blend_over(d: &mut [u8], s: [u32; 4]) {
    let inv = 255 - s[3].min(255);
    for c in 0..4 {
        d[c] = (s[c] + mul255(d[c] as u32, inv)).min(255) as u8;
    }
}

const _: () = assert!(core::mem::size_of::<UiQuad>() == 28);

#[cfg(test)]
mod tests {
    use super::*;
    use turbo_ferret::geom::Color;

    #[test]
    fn records_bitmaps_and_batches() {
        let mut l = UiLayer::new();
        l.begin_frame(Size::new(10, 10));
        let a = l.create_bitmap(Size::new(1, 1), &[1, 2, 3, 4]).unwrap();
        assert_eq!(a, BitmapId(1), "0 is the white bitmap");
        let q = Quad { dst: Rect::new(0, 0, 2, 2), src: Rect::new(0, 0, 1, 1), color: Color::rgba(9, 9, 9, 9) };
        l.draw(Some(a), Rect::new(0, 0, 10, 10), &[q, q]);
        l.draw(Some(a), Rect::new(0, 0, 10, 10), &[q]);
        l.draw(None, Rect::new(1, 1, 3, 3), &[q]);
        let f = l.frame();
        assert_eq!(f.quads.len(), 4);
        assert_eq!(f.batches, [UiBatch { bitmap: 1, first: 0, count: 3 }, UiBatch { bitmap: 0, first: 3, count: 1 }]);
        assert_eq!(f.quads[3].clip, [1, 1, 4, 4]);
        l.destroy_bitmap(a);
        assert_eq!(l.create_bitmap(Size::new(1, 1), &[0; 4]), Some(BitmapId(1)), "ids are reused");
        assert_eq!(l.frame().ops.len(), 3);
        l.ops_applied();
        l.begin_frame(Size::new(10, 10));
        assert!(l.frame().is_empty() && l.frame().ops.is_empty());
    }

    #[test]
    fn texel_mapping_and_rounding() {
        assert_eq!((0..4).map(|i| ui_texel(i, 0, 4, 4, 4)).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!((0..4).map(|i| ui_texel(i, 4, -4, 4, 4)).collect::<Vec<_>>(), [3, 2, 1, 0]);
        assert_eq!((0..8).map(|i| ui_texel(i, 0, 4, 8, 4)).collect::<Vec<_>>(), [0, 0, 1, 1, 2, 2, 3, 3]);
        for a in 0..=255u32 {
            for b in 0..=255u32 {
                assert_eq!(mul255(a, b), (a * b * 2 + 255) / 510);
            }
        }
    }
}
