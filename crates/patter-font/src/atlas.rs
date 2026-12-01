//! The glyph atlas: square pages of one byte per pixel (coverage), packed in
//! shelves (rows of similar height; glyphs in a terminal are nearly uniform,
//! so this beats anything cleverer). The CPU copy is kept; changed regions are
//! handed to the renderer with [`Atlas::take_updates`].

use alloc::vec;
use alloc::vec::Vec;

/// Pixel format of an atlas page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AtlasFormat {
    /// One byte per pixel: glyph coverage.
    R8,
    /// Four bytes per pixel, premultiplied (color glyphs, from M7).
    Rgba8,
}

impl AtlasFormat {
    /// Bytes per pixel.
    pub fn bytes(self) -> usize {
        match self {
            AtlasFormat::R8 => 1,
            AtlasFormat::Rgba8 => 4,
        }
    }
}

/// A changed region of a page, tightly packed rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasUpdate {
    /// Page index.
    pub page: u8,
    /// Region.
    pub x: u32,
    /// See `x`.
    pub y: u32,
    /// See `x`.
    pub w: u32,
    /// See `x`.
    pub h: u32,
    /// `w × h × bytes per pixel` bytes.
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
struct Shelf {
    y: u32,
    h: u32,
    x: u32,
}

#[derive(Clone, Debug)]
struct Page {
    data: Vec<u8>,
    shelves: Vec<Shelf>,
    /// Bottom of the last shelf.
    used_h: u32,
    /// Dirty rectangle: x0, y0, x1, y1 (empty if x0 >= x1).
    dirty: (u32, u32, u32, u32),
}

/// Glyphs are separated by this many pixels so sampling never bleeds.
const PAD: u32 = 1;

/// The atlas.
#[derive(Clone, Debug)]
pub struct Atlas {
    format: AtlasFormat,
    size: u32,
    max_pages: usize,
    pages: Vec<Page>,
}

impl Atlas {
    /// An empty atlas of `size × size` pages, at most `max_pages` of them.
    pub fn new(format: AtlasFormat, size: u32, max_pages: usize) -> Atlas {
        // Page indices are u8.
        Atlas { format, size, max_pages: max_pages.clamp(1, 256), pages: Vec::new() }
    }

    /// Pixel format.
    pub fn format(&self) -> AtlasFormat {
        self.format
    }

    /// Side of a page in pixels.
    pub fn page_size(&self) -> u32 {
        self.size
    }

    /// Number of pages in use.
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// The CPU copy of page `i` (`size × size × bytes` bytes).
    pub fn page_data(&self, i: usize) -> &[u8] {
        &self.pages[i].data
    }

    /// Fraction of the page area in use, for statistics.
    pub fn fill(&self) -> f32 {
        if self.pages.is_empty() {
            return 0.0;
        }
        let used: u32 = self.pages.iter().map(|p| p.used_h).sum();
        used as f32 / (self.size as f32 * self.max_pages as f32)
    }

    /// True if a `w × h` bitmap fits on an empty page.
    pub fn fits(&self, w: u32, h: u32) -> bool {
        w > 0 && h > 0 && w + PAD <= self.size && h + PAD <= self.size
    }

    /// Adds a `w × h` bitmap; returns (page, x, y), or `None` if it does not
    /// fit (the caller clears the atlas and tries again).
    pub fn insert(&mut self, w: u32, h: u32, data: &[u8]) -> Option<(u8, u16, u16)> {
        if w == 0 || h == 0 || w + PAD > self.size || h + PAD > self.size {
            return None;
        }
        let bpp = self.format.bytes();
        if data.len() < (w * h) as usize * bpp {
            return None;
        }
        let size = self.size;
        for (pi, page) in self.pages.iter_mut().enumerate() {
            if let Some((x, y)) = place(page, size, w, h) {
                blit(page, size, bpp, x, y, w, h, data);
                return Some((pi as u8, x as u16, y as u16));
            }
        }
        if self.pages.len() >= self.max_pages {
            return None;
        }
        let mut page = Page {
            data: vec![0; (size * size) as usize * bpp],
            shelves: Vec::new(),
            used_h: 0,
            dirty: (0, 0, size, size),
        };
        let (x, y) = place(&mut page, size, w, h)?;
        blit(&mut page, size, bpp, x, y, w, h, data);
        self.pages.push(page);
        Some(((self.pages.len() - 1) as u8, x as u16, y as u16))
    }

    /// Allows more pages (up to `limit`): a screen needed more glyphs than
    /// fit.
    pub fn grow(&mut self, limit: usize) {
        self.max_pages = (self.max_pages * 2).min(limit.clamp(1, 256)).max(self.max_pages);
    }

    /// The most pages it may have.
    pub fn max_pages(&self) -> usize {
        self.max_pages
    }

    /// Empties every page (the pages stay; their contents are cleared).
    pub fn clear(&mut self) {
        let size = self.size;
        for p in &mut self.pages {
            p.data.fill(0);
            p.shelves.clear();
            p.used_h = 0;
            p.dirty = (0, 0, size, size);
        }
    }

    /// Marks everything dirty (after the renderer lost its textures).
    pub fn mark_all_dirty(&mut self) {
        let size = self.size;
        for p in &mut self.pages {
            p.dirty = (0, 0, size, size);
        }
    }

    /// The changed regions since the last call.
    pub fn take_updates(&mut self) -> Vec<AtlasUpdate> {
        let bpp = self.format.bytes();
        let size = self.size as usize;
        let mut out = Vec::new();
        for (i, p) in self.pages.iter_mut().enumerate() {
            let (x0, y0, x1, y1) = p.dirty;
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
            let mut data = Vec::with_capacity(w * h * bpp);
            for row in y0 as usize..y1 as usize {
                let start = (row * size + x0 as usize) * bpp;
                data.extend_from_slice(&p.data[start..start + w * bpp]);
            }
            out.push(AtlasUpdate { page: i as u8, x: x0, y: y0, w: w as u32, h: h as u32, data });
            p.dirty = (0, 0, 0, 0);
        }
        out
    }
}

/// Finds room for `w × h` in a page: the first shelf of a similar height
/// with space left, else a new shelf below the others.
fn place(page: &mut Page, size: u32, w: u32, h: u32) -> Option<(u32, u32)> {
    let (pw, ph) = (w + PAD, h + PAD);
    for s in &mut page.shelves {
        if ph <= s.h && ph * 4 >= s.h * 3 && s.x + pw <= size {
            let pos = (s.x, s.y);
            s.x += pw;
            return Some(pos);
        }
    }
    if page.used_h + ph > size {
        return None;
    }
    // Shelves get a little headroom so slightly taller glyphs share them.
    let shelf_h = (ph + ph / 8).min(size - page.used_h);
    let shelf = Shelf { y: page.used_h, h: shelf_h, x: pw };
    page.used_h += shelf_h;
    page.shelves.push(shelf);
    Some((0, shelf.y))
}

#[allow(clippy::too_many_arguments)]
fn blit(page: &mut Page, size: u32, bpp: usize, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
    let row_bytes = w as usize * bpp;
    for row in 0..h as usize {
        let dst = ((y as usize + row) * size as usize + x as usize) * bpp;
        page.data[dst..dst + row_bytes].copy_from_slice(&data[row * row_bytes..(row + 1) * row_bytes]);
    }
    let d = &mut page.dirty;
    if d.0 >= d.2 || d.1 >= d.3 {
        *d = (x, y, x + w, y + h);
    } else {
        *d = (d.0.min(x), d.1.min(y), d.2.max(x + w), d.3.max(y + h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_in_shelves_and_reports_dirty_regions() {
        let mut a = Atlas::new(AtlasFormat::R8, 64, 2);
        let g = [7u8; 10 * 12];
        let p0 = a.insert(10, 12, &g).unwrap();
        let p1 = a.insert(10, 12, &g).unwrap();
        assert_eq!(p0, (0, 0, 0));
        assert_eq!(p1, (0, 11, 0), "same shelf, one pixel apart");
        let u = a.take_updates();
        assert_eq!(u.len(), 1);
        assert_eq!((u[0].w, u[0].h), (64, 64), "a new page is uploaded whole");
        assert!(a.take_updates().is_empty());
        let p2 = a.insert(4, 4, &[1; 16]).unwrap();
        assert_eq!(p2.2, 14, "a short glyph gets its own shelf (below one of 12 + 1 + 1 headroom)");
        let u = a.take_updates();
        assert_eq!((u[0].x, u[0].y, u[0].w, u[0].h), (0, 14, 4, 4));
        assert_eq!(u[0].data, [1; 16]);
    }

    #[test]
    fn fills_pages_then_refuses() {
        let mut a = Atlas::new(AtlasFormat::R8, 32, 2);
        let g = [1u8; 15 * 15];
        let placed: Vec<_> = (0..10).map_while(|_| a.insert(15, 15, &g)).collect();
        // 15 + 1 padding: two per shelf; one shelf (16 + 2 headroom) per 32 px page.
        assert_eq!(placed.len(), 4, "two per page, two pages");
        assert_eq!(a.pages(), 2);
        a.clear();
        assert!(a.insert(15, 15, &g).is_some());
        assert_eq!(a.insert(40, 1, &[0; 40]), None, "wider than a page");
    }
}
