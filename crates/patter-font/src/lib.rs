//! Fonts for patter: faces and fallback, cell metrics, glyph rasterization,
//! a glyph cache in a single-channel atlas, and box drawing drawn
//! procedurally.
//!
//! Fonts are parsed and rasterized by `turbo-ferret-ttf` (TrueType `glyf` and
//! PostScript `CFF ` outlines, any face of a `.ttc` collection; no hinting),
//! which also reads the `OS/2`, `post` and `name` tables. This crate adds the
//! terminal layer on top (`PLAN.md` section 8): cell metrics, a face per style with synthetic bold and oblique when a face is missing, a
//! fallback chain per code point, glyphs scaled to fit their cells, combining
//! marks drawn over their base, and box drawing, block elements, braille and
//! Powerline symbols drawn to the exact cell size so they join.
//!
//! `no_std` + `alloc`; the `std` feature (default) adds loading files and
//! finding fonts by family name ([`discovery`]).
//!
//! ```no_run
//! # #[cfg(feature = "std")] {
//! use patter_font::{FontConfig, FontData, Fonts, Style};
//! let regular = FontData::load("DejaVuSansMono.ttf").unwrap();
//! let mut fonts = Fonts::new(FontConfig::new(regular, 16.0));
//! let m = fonts.metrics();
//! let slot = fonts.glyph_char('A', Style::Regular, 1);
//! # }
//! ```

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod atlas;
mod boxdraw;
mod color;
#[cfg(feature = "std")]
pub mod discovery;
mod seq;
mod shape;
pub use shape::Shaped;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use turbo_ferret::math::{ceil, floor, round};
use turbo_ferret_ttf::{Font, Os2, OutlineSink, Post, Raster, SharedBytes};

pub use atlas::{Atlas, AtlasFormat, AtlasUpdate};
pub use color::wants_emoji;

/// Color glyph pages are numbered from here (coverage pages from 0).
pub const COLOR_PAGE_BASE: u8 = 128;

/// Why a font file cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontError {
    /// The file could not be read.
    Io(String),
    /// Not a TrueType or OpenType font (or no such face in a collection), or
    /// a required table is missing or malformed.
    Invalid,
}

impl core::fmt::Display for FontError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            FontError::Io(e) => write!(f, "cannot read the font file: {e}"),
            FontError::Invalid => write!(f, "not a TrueType or OpenType font, or damaged"),
        }
    }
}

/// A parsed font (one face of a file) with the tables patter needs.
#[derive(Clone, Debug)]
pub struct FontData {
    font: Arc<Font>,
    os2: Option<Os2>,
    post: Option<Post>,
    family: String,
    style: String,
    index: u32,
}

impl FontData {
    /// Parses a font file (the first face of a `.ttc` collection).
    pub fn parse(bytes: Vec<u8>) -> Result<FontData, FontError> {
        FontData::parse_index(bytes, 0)
    }

    /// Parses face `index` of a font file (0 for a single font; see
    /// [`collection_len`](Self::collection_len)).
    pub fn parse_index(bytes: Vec<u8>, index: u32) -> Result<FontData, FontError> {
        FontData::parse_shared(Arc::new(bytes), index)
    }

    /// Parses face `index` of a font file whose bytes are shared, not
    /// copied: a mapping of the file, or one buffer for every face of a
    /// collection.
    pub fn parse_shared(bytes: SharedBytes, index: u32) -> Result<FontData, FontError> {
        let font = Font::parse_shared(bytes, index as usize).ok_or(FontError::Invalid)?;
        Ok(FontData {
            os2: font.os2(),
            post: font.post(),
            family: font.family_name().unwrap_or_default(),
            style: font.subfamily_name().unwrap_or_else(|| String::from("Regular")),
            font: Arc::new(font),
            index,
        })
    }

    /// How many faces a font file holds: the number in a `.ttc` collection,
    /// 1 for a single font, 0 if it is not a font.
    pub fn collection_len(bytes: &[u8]) -> usize {
        Font::collection_len(bytes)
    }

    /// Reads and parses a font file (its first face).
    #[cfg(feature = "std")]
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<FontData, FontError> {
        FontData::load_index(path, 0)
    }

    /// Maps a font file and parses its face `index`. The file is not read
    /// into memory: its pages are read as glyphs need them (D-139; Apple
    /// Color Emoji is 188 MB).
    #[cfg(feature = "std")]
    pub fn load_index(path: impl AsRef<std::path::Path>, index: u32) -> Result<FontData, FontError> {
        FontData::parse_shared(FontData::map(path)?, index)
    }

    /// A font file's bytes, mapped (see [`load_index`](Self::load_index)),
    /// to parse several of its faces from.
    #[cfg(feature = "std")]
    pub fn map(path: impl AsRef<std::path::Path>) -> Result<SharedBytes, FontError> {
        let file = patter_pty::MappedFile::open(path).map_err(|e| FontError::Io(alloc::format!("{e}")))?;
        Ok(Arc::new(file))
    }

    /// The parsed font, for a toolkit that draws with it too (the popups:
    /// Turbo Ferret's backend takes it, sharing its bytes).
    pub fn ttf(&self) -> &Font {
        &self.font
    }

    /// Which face of its file this is (0 unless the file is a collection).
    pub fn index(&self) -> u32 {
        self.index
    }

    /// The whole font file (every face of a collection).
    pub fn file_bytes(&self) -> &[u8] {
        self.font.data()
    }

    /// usWeightClass (400 regular, 700 bold), else 700 or 400 from `head`'s
    /// macStyle.
    pub fn weight(&self) -> u16 {
        self.os2.map_or(if self.font.mac_style() & 1 != 0 { 700 } else { 400 }, |o| o.weight_class)
    }

    /// Italic or oblique, by `OS/2`, `head` or the style name.
    pub fn is_italic(&self) -> bool {
        let style = self.style.to_ascii_lowercase();
        self.os2.is_some_and(|o| o.is_italic() || o.is_oblique())
            || self.font.mac_style() & 2 != 0
            || style.contains("italic")
            || style.contains("oblique")
    }

    /// False for a font of color bitmaps only (an emoji font): it cannot draw
    /// text, and is skipped when looking for a glyph.
    pub fn has_outlines(&self) -> bool {
        self.font.has_outlines()
    }

    /// True if the font has color glyphs (`sbix`, `CBDT`, `COLR`).
    pub fn has_color_glyphs(&self) -> bool {
        self.font.has_color_glyphs()
    }

    /// True for PostScript (CFF) outlines.
    pub fn has_cff_outlines(&self) -> bool {
        self.font.has_cff_outlines()
    }

    /// The family name (`name` table).
    pub fn family(&self) -> &str {
        &self.family
    }

    /// The style name (`name` table), e.g. "Bold".
    pub fn style(&self) -> &str {
        &self.style
    }

    /// True if the font says it is monospaced (`post`).
    pub fn is_fixed_pitch(&self) -> bool {
        self.post.is_some_and(|p| p.is_fixed_pitch)
    }

    /// True if the font can draw `c` (it has outlines and a glyph for it).
    pub fn has_glyph(&self, c: char) -> bool {
        self.glyph(c).is_some()
    }

    /// True if the font can draw `c` as text or, being a color font, as an
    /// image (an emoji font of bitmaps only has no outlines).
    pub fn can_draw(&self, c: char) -> bool {
        self.has_glyph(c) || (self.has_color_glyphs() && self.font.glyph_index(c).is_some())
    }

    fn glyph(&self, c: char) -> Option<u16> {
        if self.font.has_outlines() { self.font.glyph_index(c) } else { None }
    }

    fn scale(&self, px: f32) -> f32 {
        px / self.font.units_per_em() as f32
    }

    /// (ascent, descent (positive), line gap) in font units.
    fn line_metrics(&self) -> (f32, f32, f32) {
        if let Some(o) = self.os2
            && o.use_typo_metrics()
            && let (Some(a), Some(d), Some(g)) = (o.typo_ascender, o.typo_descender, o.typo_line_gap)
        {
            return (a as f32, -(d as f32), g.max(0) as f32);
        }
        let f = &self.font;
        (f.ascent() as f32, -(f.descent() as f32), f.line_gap().max(0) as f32)
    }
}

/// A fallback face that is loaded the first time a lookup reaches it: a
/// system's fallback fonts are tens of megabytes each (CJK, emoji), most of
/// them never needed. The loader is called by every [`Fonts`] that reaches
/// it (each font size makes a new one), so it should keep what it loaded.
#[derive(Clone)]
pub struct LazyFace {
    load: Arc<dyn Fn() -> Option<FontData> + Send + Sync>,
    color: bool,
}

impl LazyFace {
    /// A face made by `load` when first needed (`None`: unusable, skipped).
    pub fn new(load: impl Fn() -> Option<FontData> + Send + Sync + 'static) -> LazyFace {
        LazyFace { load: Arc::new(load), color: false }
    }

    /// Says whether the face has color glyphs (an emoji font), known
    /// before loading it (from the font index): emoji lookups load only
    /// color fonts, text lookups pass over them.
    pub fn with_color(mut self, color: bool) -> LazyFace {
        self.color = color;
        self
    }

    fn load(&self) -> Option<FontData> {
        (self.load)()
    }
}

impl core::fmt::Debug for LazyFace {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("LazyFace")
    }
}

/// A face in the fallback chain.
#[derive(Clone, Debug)]
pub enum Fallback {
    /// Loaded already.
    Face(FontData),
    /// Loaded when first needed.
    Lazy(LazyFace),
}

impl Fallback {
    /// The face (loading it if it is lazy); `None` if it cannot be loaded.
    pub fn get(&self) -> Option<FontData> {
        match self {
            Fallback::Face(f) => Some(f.clone()),
            Fallback::Lazy(l) => l.load(),
        }
    }
}

impl From<FontData> for Fallback {
    fn from(f: FontData) -> Fallback {
        Fallback::Face(f)
    }
}

/// The four styles a terminal cell can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Style {
    /// Regular.
    Regular = 0,
    /// Bold (SGR 1).
    Bold = 1,
    /// Italic (SGR 3).
    Italic = 2,
    /// Bold and italic.
    BoldItalic = 3,
}

impl Style {
    /// The style for the bold and italic attributes.
    pub fn from_flags(bold: bool, italic: bool) -> Style {
        match (bold, italic) {
            (false, false) => Style::Regular,
            (true, false) => Style::Bold,
            (false, true) => Style::Italic,
            (true, true) => Style::BoldItalic,
        }
    }

    fn bold(self) -> bool {
        matches!(self, Style::Bold | Style::BoldItalic)
    }

    fn italic(self) -> bool {
        matches!(self, Style::Italic | Style::BoldItalic)
    }
}

/// What [`Fonts`] is made from.
#[derive(Clone, Debug)]
pub struct FontConfig {
    /// The regular face; the others are synthesized from it if missing.
    pub regular: FontData,
    /// Bold face.
    pub bold: Option<FontData>,
    /// Italic face.
    pub italic: Option<FontData>,
    /// Bold italic face.
    pub bold_italic: Option<FontData>,
    /// Faces tried in order for code points the styled face lacks.
    pub fallback: Vec<Fallback>,
    /// Em size in pixels (`font_size_pt × dpi_scale × 96 / 72`).
    pub size_px: f32,
    /// Line height multiplier (1.0 = the font's own).
    pub line_height: f32,
    /// Pixels added to (or taken from) the cell width.
    pub cell_width_adjust: i32,
    /// Side of an atlas page in pixels.
    pub atlas_page_size: u32,
    /// Atlas pages before the cache is cleared and rebuilt.
    pub atlas_max_pages: usize,
}

impl FontConfig {
    /// A configuration with only a regular face.
    pub fn new(regular: FontData, size_px: f32) -> FontConfig {
        FontConfig {
            regular,
            bold: None,
            italic: None,
            bold_italic: None,
            fallback: Vec::new(),
            size_px,
            line_height: 1.0,
            cell_width_adjust: 0,
            atlas_page_size: 1024,
            atlas_max_pages: 4,
        }
    }
}

/// Cell geometry in whole pixels (`PLAN.md` 8.2). Vertical positions are from
/// the top of the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellMetrics {
    /// Cell width.
    pub width: u32,
    /// Cell height.
    pub height: u32,
    /// The baseline.
    pub baseline: u32,
    /// Top of the underline.
    pub underline_y: u32,
    /// Underline thickness (at least 1).
    pub underline_thickness: u32,
    /// Top of the strikethrough line.
    pub strike_y: u32,
    /// Strikethrough thickness.
    pub strike_thickness: u32,
}

/// A rasterized glyph in the atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphSlot {
    /// Atlas page.
    pub page: u8,
    /// Position and size in the page.
    pub x: u16,
    /// See `x`.
    pub y: u16,
    /// Width in pixels.
    pub w: u16,
    /// Height in pixels.
    pub h: u16,
    /// Offset of the bitmap from the cell's top-left corner.
    pub left: i16,
    /// See `left`.
    pub top: i16,
    /// A color image (premultiplied RGBA on a page from
    /// [`COLOR_PAGE_BASE`]), drawn as it is; else coverage, tinted.
    pub color: bool,
}

const OBLIQUE_SHEAR: f32 = 0.2126; // tan(12°)

/// What became of a color glyph.
enum Color {
    Drawn(GlyphSlot),
    /// The glyph has no color image (fall back to its outline).
    NoImage,
    /// The color atlas has no room for it.
    NoRoom,
}

/// A place in the fallback chain.
#[derive(Debug)]
enum Slot {
    /// In `Fonts::faces` at this index.
    Loaded(u16),
    /// Not loaded yet.
    Lazy(LazyFace),
    /// Could not be loaded.
    Failed,
}

#[derive(Clone, Copy, Debug)]
struct FaceRef {
    /// Index in `Fonts::faces`.
    face: u16,
    synth_bold: bool,
    synth_oblique: bool,
    /// Draw the glyph's color image (the face is a color font).
    color: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GlyphKey {
    Char(char, u8, u8),
    Cluster(String, u8, u8),
    /// A glyph of a style's face by its id (a ligature's piece), style.
    Id(u16, u8),
}

/// Characters a word may have for its ligatures to be looked up (a run of
/// a row is about as long as the row).
const MAX_WORD: usize = 512;

/// How far the atlas may grow when one screen needs more than it holds
/// (pages of the configured size: 16 MiB at the default 1024²).
pub const MAX_GROWN_PAGES: usize = 16;

/// The font stack: faces, metrics, the glyph cache and its atlas.
#[derive(Debug)]
pub struct Fonts {
    /// The style faces there are, then the fallbacks loaded so far.
    faces: Vec<FontData>,
    /// Face used for each style (possibly the regular face, synthesized).
    styles: [FaceRef; 4],
    /// How many of `faces` are style faces (the rest are fallbacks).
    style_faces: usize,
    /// The fallback chain, in order.
    fallback: Vec<Slot>,
    size_px: f32,
    metrics: CellMetrics,
    atlas: Atlas,
    /// Color glyphs (premultiplied RGBA), pages from [`COLOR_PAGE_BASE`].
    color_atlas: Atlas,
    cache: BTreeMap<GlyphKey, Option<GlyphSlot>>,
    /// Clusters, keyed by their text so a lookup borrows it (no allocation
    /// per cell): a slot per style and span (`cluster_index`).
    clusters: BTreeMap<String, [Option<Option<GlyphSlot>>; 8]>,
    /// ASCII fast path: [style][byte] for span 1.
    ascii: [[Option<Option<GlyphSlot>>; 128]; 4],
    /// Which face (and glyph) draws a code point in a style, as text or as
    /// emoji (the key's bit 2).
    resolved: BTreeMap<(char, u8), Option<(FaceRef, u16)>>,
    raster: Raster,
    coverage: Vec<u8>,
    generation: u32,
    evictions: u32,
    /// A full atlas is emptied to make room (else the glyph is not drawn).
    evict: bool,
    id: u32,
    /// Each style face's ligature lookups, read when first needed.
    shapers: Vec<Option<Option<shape::Shaper>>>,
    /// Ligatures by word (the key's first character says the style and the
    /// spaces beside it): what each character's cell draws, `None` if
    /// nothing changes.
    words: BTreeMap<String, Option<alloc::boxed::Box<[Shaped]>>>,
    /// About what `words` holds, in bytes (emptied past [`WORDS_BYTES`]).
    words_bytes: usize,
    /// The key being looked up (a lookup allocates nothing).
    word_key: String,
    /// Whether an ASCII character takes part in ligatures, by style.
    ligature_ascii: [[Option<bool>; 128]; 4],
}

/// Source of [`Fonts::id`].
static NEXT_ID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);

impl Fonts {
    /// Builds the stack and computes the cell metrics from the regular face.
    pub fn new(cfg: FontConfig) -> Fonts {
        let size_px = if cfg.size_px.is_finite() { cfg.size_px.clamp(4.0, 512.0) } else { 16.0 };
        let metrics = compute_metrics(&cfg.regular, size_px, cfg.line_height, cfg.cell_width_adjust);
        let mut faces = Vec::new();
        faces.push(cfg.regular.clone());
        let mut face_of = |f: Option<FontData>| {
            f.map(|f| {
                faces.push(f);
                (faces.len() - 1) as u16
            })
        };
        let bold = face_of(cfg.bold);
        let italic = face_of(cfg.italic);
        let bold_italic = face_of(cfg.bold_italic);
        let r = |face, synth_bold, synth_oblique| FaceRef { face, synth_bold, synth_oblique, color: false };
        let styles = [
            r(0, false, false),
            bold.map_or(r(0, true, false), |b| r(b, false, false)),
            italic.map_or(r(0, false, true), |i| r(i, false, false)),
            match (bold_italic, bold, italic) {
                (Some(bi), _, _) => r(bi, false, false),
                (None, Some(b), _) => r(b, false, true),
                (None, None, Some(i)) => r(i, true, false),
                (None, None, None) => r(0, true, true),
            },
        ];
        let style_faces = faces.len();
        let (side, max_pages) = (page_side(cfg.atlas_page_size, metrics), cfg.atlas_max_pages.clamp(1, 64));
        let mut fallback = Vec::new();
        for f in cfg.fallback {
            fallback.push(match f {
                Fallback::Face(f) => {
                    faces.push(f);
                    Slot::Loaded((faces.len() - 1) as u16)
                }
                Fallback::Lazy(l) => Slot::Lazy(l),
            });
        }
        Fonts {
            faces,
            styles,
            style_faces,
            fallback,
            size_px,
            metrics,
            // Pages are at least large enough for a two-cell glyph.
            atlas: Atlas::new(AtlasFormat::R8, side, max_pages),
            color_atlas: Atlas::new(AtlasFormat::Rgba8, side, max_pages),
            cache: BTreeMap::new(),
            clusters: BTreeMap::new(),
            ascii: [[None; 128]; 4],
            resolved: BTreeMap::new(),
            raster: Raster::new(1, 1),
            coverage: Vec::new(),
            generation: 0,
            evictions: 0,
            evict: true,
            id: NEXT_ID.fetch_add(1, core::sync::atomic::Ordering::Relaxed),
            shapers: Vec::new(),
            words: BTreeMap::new(),
            words_bytes: 0,
            word_key: String::new(),
            ligature_ascii: [[None; 128]; 4],
        }
    }

    /// Unique per `Fonts` value: a frame builder seeing a new id drops every
    /// cached row and announces the (new) atlas pages again.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The cell metrics.
    pub fn metrics(&self) -> CellMetrics {
        self.metrics
    }

    /// The em size in pixels.
    pub fn size_px(&self) -> f32 {
        self.size_px
    }

    /// The atlas holding the glyphs' coverage (pages from 0).
    pub fn atlas(&self) -> &Atlas {
        &self.atlas
    }

    /// The atlas holding color glyphs (pages from [`COLOR_PAGE_BASE`]).
    pub fn color_atlas(&self) -> &Atlas {
        &self.color_atlas
    }

    /// The regions of both atlases changed since the last call, for upload
    /// (color pages numbered from [`COLOR_PAGE_BASE`]).
    pub fn take_atlas_updates(&mut self) -> Vec<AtlasUpdate> {
        let mut updates = self.atlas.take_updates();
        updates.extend(self.color_atlas.take_updates().into_iter().map(|mut u| {
            u.page += COLOR_PAGE_BASE;
            u
        }));
        updates
    }

    /// Marks both atlases for upload again (the renderer lost its textures).
    pub fn mark_atlas_dirty(&mut self) {
        self.atlas.mark_all_dirty();
        self.color_atlas.mark_all_dirty();
    }

    /// Bumped whenever the atlas is cleared to make room: every slot handed
    /// out before is invalid.
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// How often the atlas was cleared.
    pub fn evictions(&self) -> u32 {
        self.evictions
    }

    /// Whether a full atlas may be emptied to make room. While it is false
    /// (a frame being rebuilt after the atlas was emptied under it) a full
    /// atlas grows instead, page by page as far as that one screen needs
    /// and up to [`MAX_GROWN_PAGES`]; at the limit, glyphs that do not fit
    /// are left out. Emptying it again would make the frame use stale
    /// slots and every later frame rebuild everything.
    pub fn set_evict(&mut self, evict: bool) {
        self.evict = evict;
    }

    /// The most atlas pages it may use now.
    pub fn atlas_max_pages(&self) -> usize {
        self.atlas.max_pages()
    }

    /// The glyph for one code point spanning `span` cells (1 or 2), rasterized
    /// on first use. `None` for blanks (space and the like).
    pub fn glyph_char(&mut self, c: char, style: Style, span: u8) -> Option<GlyphSlot> {
        if span == 1 && (c as u32) < 128 {
            if let Some(s) = self.ascii[style as usize][c as usize] {
                return s;
            }
            let s = self.glyph_uncached(GlyphKey::Char(c, style as u8, 1));
            self.ascii[style as usize][c as usize] = Some(s);
            return s;
        }
        let key = GlyphKey::Char(c, style as u8, span);
        if let Some(s) = self.cache.get(&key) {
            return *s;
        }
        self.glyph_uncached(key)
    }

    /// The glyph for a grapheme cluster (a base and combining marks drawn
    /// together), rasterized on first use.
    pub fn glyph_cluster(&mut self, cluster: &str, style: Style, span: u8) -> Option<GlyphSlot> {
        let mut chars = cluster.chars();
        match (chars.next(), chars.next()) {
            (None, _) => None,
            (Some(c), None) => self.glyph_char(c, style, span),
            _ => {
                let i = cluster_index(style, span);
                if let Some(Some(s)) = self.clusters.get(cluster).map(|e| e[i]) {
                    return s;
                }
                // A clear while rasterizing empties the map: the slot, taken
                // after it, goes into the new one.
                let slot = self.rasterize(&GlyphKey::Cluster(String::from(cluster), style as u8, span));
                if self.clusters.len() >= CACHE_CAP {
                    // Clusters that draw nothing take no atlas room, so the
                    // atlas filling up never drops them (a program printing
                    // distinct ones grew the map without limit): they go
                    // first; if that is not enough, everything (a dropped
                    // glyph is drawn again when it is next needed).
                    self.clusters.retain(|_, e| e.iter().any(|s| matches!(s, Some(Some(_)))));
                    if self.clusters.len() >= CACHE_CAP / 2 {
                        self.clusters.clear();
                    }
                }
                match self.clusters.get_mut(cluster) {
                    Some(e) => e[i] = Some(slot),
                    None => {
                        let mut e = [None; 8];
                        e[i] = Some(slot);
                        self.clusters.insert(String::from(cluster), e);
                    }
                }
                slot
            }
        }
    }

    /// Whether `c` in `style` may take part in the font's ligatures: a
    /// character the style's own face draws from its outlines (not a
    /// blank, not box drawing, not an emoji, not a fallback's).
    pub fn ligature_char(&mut self, c: char, style: Style) -> bool {
        if (c as u32) < 128
            && let Some(b) = self.ligature_ascii[style as usize][c as usize]
        {
            return b;
        }
        let b = !c.is_whitespace()
            && !c.is_control()
            && !boxdraw::is_procedural(c)
            && !color::wants_emoji(c.encode_utf8(&mut [0; 4]))
            && self
                .resolve(c, style, false)
                .is_some_and(|(r, _)| r.face == self.styles[style as usize].face && !r.color);
        if (c as u32) < 128 {
            self.ligature_ascii[style as usize][c as usize] = Some(b);
        }
        b
    }

    /// What the style face's ligatures (`calt`, `liga`, `clig`) make of
    /// `word`, characters for which [`ligature_char`](Self::ligature_char)
    /// holds: `out` gets one [`Shaped`] per character and the result says
    /// whether any changed. `space_before` and `space_after` say whether a
    /// space is next to the word (rules may look at it). Cached by word.
    pub fn ligatures(
        &mut self,
        word: &[char],
        style: Style,
        space_before: bool,
        space_after: bool,
        out: &mut Vec<Shaped>,
    ) -> bool {
        out.clear();
        if word.is_empty() || word.len() > MAX_WORD {
            return false;
        }
        self.word_key.clear();
        self.word_key.push(char::from(b'a' + (style as u8 | (space_before as u8) << 2 | (space_after as u8) << 3)));
        self.word_key.extend(word);
        if let Some(found) = self.words.get(self.word_key.as_str()) {
            return match found {
                Some(cells) => {
                    out.extend_from_slice(cells);
                    true
                }
                None => false,
            };
        }
        let found = self.shape_word(word, style, space_before, space_after);
        // An entry's bytes: its key, its cells, the map's own share.
        let bytes = self.word_key.len() + found.as_ref().map_or(0, |c| core::mem::size_of_val(&**c)) + 64;
        if self.words.len() >= CACHE_CAP || self.words_bytes + bytes > WORDS_BYTES {
            self.words.clear();
            self.words_bytes = 0;
        }
        self.words_bytes += bytes;
        let changed = found.is_some();
        if let Some(cells) = &found {
            out.extend_from_slice(cells);
        }
        self.words.insert(self.word_key.clone(), found);
        changed
    }

    fn shape_word(
        &mut self,
        word: &[char],
        style: Style,
        space_before: bool,
        space_after: bool,
    ) -> Option<alloc::boxed::Box<[Shaped]>> {
        let face = self.styles[style as usize].face as usize;
        if self.shapers.len() < self.style_faces {
            self.shapers.resize(self.style_faces, None);
        }
        let f = &self.faces[face];
        let gsub = seq::table(f.file_bytes(), f.index(), b"GSUB")?;
        let shaper = self.shapers[face].get_or_insert_with(|| shape::Shaper::new(gsub)).as_ref()?;
        let gdef = seq::table(f.file_bytes(), f.index(), b"GDEF");
        // The word's glyphs, with a space on either side if there is one.
        let space = f.glyph(' ');
        let before = usize::from(space_before && space.is_some());
        let after = usize::from(space_after && space.is_some());
        let mut original = Vec::with_capacity(word.len() + 2);
        if before == 1 {
            original.push(space?);
        }
        for &c in word {
            original.push(f.glyph(c)?);
        }
        if after == 1 {
            original.push(space?);
        }
        let mut run: Vec<shape::Glyph> =
            original.iter().enumerate().map(|(i, &id)| shape::Glyph { id, cell: i as u16, span: 1 }).collect();
        shape::shape(shaper, gsub, gdef, &mut run)?;
        let mut cells = Vec::new();
        shape::per_cell(&run, &original, &mut cells)?;
        // The spaces only look on: a rule that changed them is not applied.
        let n = cells.len();
        if cells[..before].iter().chain(&cells[n - after..]).any(|c| *c != Shaped::Same) {
            return None;
        }
        let cells = &cells[before..n - after];
        cells.iter().any(|c| *c != Shaped::Same).then(|| cells.into())
    }

    /// Glyph `glyph` of the style's face (a ligature's piece), in one cell,
    /// rasterized on first use.
    pub fn glyph_id(&mut self, glyph: u16, style: Style) -> Option<GlyphSlot> {
        let key = GlyphKey::Id(glyph, style as u8);
        if let Some(s) = self.cache.get(&key) {
            return *s;
        }
        self.glyph_uncached(key)
    }

    fn glyph_uncached(&mut self, key: GlyphKey) -> Option<GlyphSlot> {
        // If the atlas was cleared while adding this glyph, the slot was
        // taken after the clear (valid) and the caches were reset.
        let slot = self.rasterize(&key);
        if self.cache.len() >= CACHE_CAP {
            // As for clusters: characters that draw nothing first.
            self.cache.retain(|_, s| s.is_some());
            if self.cache.len() >= CACHE_CAP / 2 {
                self.cache.clear();
            }
        }
        self.cache.insert(key, slot);
        slot
    }

    /// The face and glyph that draw `c` in `style`, following the fallback
    /// chain; `None` if no face has it. As emoji: the color fallbacks first.
    /// As text: the styled face, the fallbacks without color glyphs, and the
    /// color ones last (an emoji font as the only one with a character).
    fn resolve(&mut self, c: char, style: Style, emoji: bool) -> Option<(FaceRef, u16)> {
        let key = (c, style as u8 | (emoji as u8) << 2);
        if let Some(r) = self.resolved.get(&key) {
            return *r;
        }
        let found = self.resolve_uncached(c, style, emoji);
        self.remember_resolved(key, found);
        found
    }

    /// Remembers which face draws a character (a pure cache: emptied when
    /// it gets large; every character in every style would be some 100 MB).
    fn remember_resolved(&mut self, key: (char, u8), found: Option<(FaceRef, u16)>) {
        if self.resolved.len() >= CACHE_CAP {
            self.resolved.clear();
        }
        self.resolved.insert(key, found);
    }

    /// The face and glyph that draw `c` from outlines only (a color font's
    /// glyph had no image: some exist only as parts of sequences).
    fn resolve_outline(&mut self, c: char, style: Style) -> Option<(FaceRef, u16)> {
        let key = (c, style as u8 | 8);
        if let Some(r) = self.resolved.get(&key) {
            return *r;
        }
        let styled = self.styles[style as usize];
        let face = &self.faces[styled.face as usize];
        let mut found = if face.has_color_glyphs() { None } else { face.glyph(c).map(|g| (styled, g)) };
        if found.is_none() {
            found = self.resolve_fallback(c, style, false, true);
        }
        self.remember_resolved(key, found);
        found
    }

    fn resolve_uncached(&mut self, c: char, style: Style, emoji: bool) -> Option<(FaceRef, u16)> {
        let mut found = None;
        if emoji {
            found = self.resolve_fallback(c, style, true, true);
        }
        if found.is_none() {
            let styled = self.styles[style as usize];
            let face = &self.faces[styled.face as usize];
            if !face.has_color_glyphs() {
                found = face.glyph(c).map(|g| (styled, g));
            }
        }
        if found.is_none() {
            found = self.resolve_fallback(c, style, false, true);
        }
        // Text no other font has: a color font. One is loaded for it only
        // if the character is an emoji or pictograph (🛠 and ⏺ are text by
        // default, and often only the emoji font has them: they were boxes
        // until some emoji had loaded the font, and stayed boxes after).
        // Anything else takes a color font only if it is loaded already
        // (Apple's emoji font is 188 MB; a Nerd icon with no Nerd font
        // must not read it), and no color font has those anyway.
        if found.is_none() && !emoji {
            let p = patter_unicode::props(c);
            found = self.resolve_fallback(c, style, true, p.is_emoji() || p.is_extended_pictographic());
        }
        found
    }

    /// The first fallback that has `c`, among the color fonts or the others;
    /// lazy faces are loaded only if `load`.
    fn resolve_fallback(&mut self, c: char, style: Style, color: bool, load: bool) -> Option<(FaceRef, u16)> {
        for slot in 0..self.fallback.len() {
            // A lazy face is loaded only if it is of the kind looked for.
            if let Slot::Lazy(l) = &self.fallback[slot]
                && (l.color != color || !load)
            {
                continue;
            }
            let Some(face) = self.fallback_face(slot) else { continue };
            let f = &self.faces[face as usize];
            if f.has_color_glyphs() != color {
                continue;
            }
            // A color font is asked for its glyph even without outlines.
            let g = if color { f.font.glyph_index(c) } else { f.glyph(c) };
            if let Some(g) = g {
                let (synth_bold, synth_oblique) = if color { (false, false) } else { (style.bold(), style.italic()) };
                return Some((FaceRef { face, synth_bold, synth_oblique, color }, g));
            }
        }
        None
    }

    /// The face of fallback `slot`, loading it on first use. A lookup that
    /// found nothing has loaded every fallback that could have the
    /// character (`resolve_uncached`), so no cached miss is made wrong by a
    /// later load.
    fn fallback_face(&mut self, slot: usize) -> Option<u16> {
        match &self.fallback[slot] {
            Slot::Loaded(i) => Some(*i),
            Slot::Failed => None,
            Slot::Lazy(l) => {
                let face = l.load().filter(|_| self.faces.len() < u16::MAX as usize);
                self.fallback[slot] = match face {
                    Some(f) => {
                        self.faces.push(f);
                        Slot::Loaded((self.faces.len() - 1) as u16)
                    }
                    None => Slot::Failed,
                };
                self.fallback_face(slot)
            }
        }
    }

    /// How many fallback faces are loaded (tests, `--stats`).
    pub fn loaded_fallbacks(&self) -> usize {
        self.faces.len() - self.style_faces
    }

    fn rasterize(&mut self, key: &GlyphKey) -> Option<GlyphSlot> {
        let (text_first, style, span) = match key {
            GlyphKey::Char(c, s, span) => (*c, *s, *span),
            GlyphKey::Cluster(t, s, span) => (t.chars().next()?, *s, *span),
            GlyphKey::Id(g, s) => {
                // The style's own face, in one cell, as its characters are;
                // stretched across by the cell's width over the face's
                // cell advance. A ligature's piece is made for a cell of its
                // advance and reaches back over whole advances (Fira Code's
                // `->` is one piece in the `>` cell, reaching one advance
                // left): where a cell is wider or narrower (its rounding,
                // `cell_width_adjust`) it missed its cells by the difference
                // for each (the review of 2026-12-04). 1 when they agree.
                // The face's own cell advance, not the piece's: a glyph
                // that is itself n cells wide (a font that merges `->` into
                // one, drawn from the first cell) stays n cells wide, and a
                // piece with a tiny advance is not blown up (the review of
                // 2026-12-04, after D-162).
                let r = self.styles[*s as usize & 3];
                let f = &self.faces[r.face as usize];
                let adv = nominal_advance(f) * f.scale(self.size_px);
                let stretch = if adv > 0.0 { self.metrics.width as f32 / adv } else { 1.0 };
                return self.rasterize_outlines(&[(r, *g, 'x')], 1, stretch);
            }
        };
        let style = [Style::Regular, Style::Bold, Style::Italic, Style::BoldItalic][style as usize & 3];
        let m = self.metrics;
        if let Some(bitmap) = boxdraw::draw(text_first, m.width * span.max(1) as u32, m.height, m.underline_thickness) {
            return self.store(bitmap.w, bitmap.h, 0, 0, &bitmap.data);
        }
        let emoji = match key {
            GlyphKey::Char(c, _, _) => color::wants_emoji(c.encode_utf8(&mut [0; 4])),
            GlyphKey::Cluster(t, _, _) => color::wants_emoji(t),
            GlyphKey::Id(..) => false,
        };
        let text: String = match key {
            GlyphKey::Char(c, _, _) => String::from(*c),
            GlyphKey::Cluster(t, _, _) => t.clone(),
            GlyphKey::Id(..) => return None,
        };
        let mut parts = self.parts(&text, style, Some(emoji));
        let (base_ref, base_glyph, _) = *parts.first()?;
        if base_ref.color {
            // An emoji is one image: the sequence's ligature if the font
            // has one (a flag, a skin tone, a ZWJ sequence, a keycap), else
            // the base's.
            let glyph = match key {
                GlyphKey::Cluster(t, _, _) => {
                    let f = &self.faces[base_ref.face as usize];
                    seq::ligature(&f.font, f.index, t).unwrap_or(base_glyph)
                }
                _ => base_glyph,
            };
            match self.rasterize_color(base_ref.face, glyph, span) {
                Color::Drawn(slot) => return Some(slot),
                // The atlas is full (growth limit while a frame is rebuilt):
                // left out like any glyph that does not fit, not drawn as
                // text (review 2026-12-01: it became a cached .notdef box).
                Color::NoRoom => return None,
                // No color image for this glyph: the text from outline fonts.
                Color::NoImage => parts = self.parts(&text, style, None),
            }
        }
        self.rasterize_outlines(&parts, span, 1.0)
    }

    /// Draws the outlines of a cluster's parts into `span` cells, `stretch`
    /// times as wide (1 but for a ligature's piece).
    fn rasterize_outlines(&mut self, parts: &[(FaceRef, u16, char)], span: u8, stretch: f32) -> Option<GlyphSlot> {
        let m = self.metrics;
        let (base_ref, _, _) = *parts.first()?;
        let room = (m.width * span.max(1) as u32) as f32;
        // Where each part's origin goes (pixels, before fitting), and the
        // cluster's advance: spacing glyphs one after another; a mark with
        // no advance (a proportional font's) at the pen after its base; a
        // mark with one (a monospace font's, drawn over its cell) at its
        // base's origin. No reordering or conjuncts: that needs shaping.
        let mut origins = Vec::with_capacity(parts.len());
        let (mut pen, mut base_x, mut spacing) = (0.0f32, 0.0f32, 0usize);
        for (i, &(r, g, c)) in parts.iter().enumerate() {
            let f = &self.faces[r.face as usize];
            let adv = f.font.advance_width(g) as f32 * f.scale(self.size_px);
            let mark = i > 0 && patter_unicode::grapheme_break(c) == patter_unicode::GraphemeBreak::Extend;
            if mark && adv > 0.0 {
                origins.push(base_x);
            } else if mark || (i > 0 && adv == 0.0) {
                origins.push(pen);
            } else {
                base_x = pen;
                origins.push(pen);
                pen += adv;
                spacing += 1;
            }
        }
        let advance = pen;
        // Glyphs from a fallback face, wide ones and runs of several spacing
        // glyphs are centred in their cells.
        let is_fallback = base_ref.face as usize >= self.style_faces;
        let centred = is_fallback || span > 1 || spacing > 1;
        // A fallback glyph or a run too wide for its cells is scaled down
        // (never up). A primary face's single glyph is not: the cell is its
        // advance, rounded.
        let fit = if (is_fallback || spacing > 1) && advance > room * 1.05 { room / advance } else { 1.0 };
        let x_off = if centred { (room - advance * fit) / 2.0 } else { 0.0 };
        let shear = if base_ref.synth_oblique { OBLIQUE_SHEAR } else { 0.0 };
        let embolden = if base_ref.synth_bold { (self.size_px / 14.0).max(1.0) } else { 0.0 };

        // Pixel bounds of all parts (from the glyph headers, transformed).
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (&(r, g, _), &ox) in parts.iter().zip(&origins) {
            let f = &self.faces[r.face as usize];
            let s = f.scale(self.size_px) * fit;
            let Some(b) = f.font.glyph_bounds(g) else { continue };
            for (x, y) in [(b.x_min, b.y_min), (b.x_min, b.y_max), (b.x_max, b.y_min), (b.x_max, b.y_max)] {
                let (x, y) = (x as f32, y as f32);
                let px = (x + shear * y) * s * stretch + x_off + ox * fit;
                let py = -y * s;
                x0 = x0.min(px);
                x1 = x1.max(px + embolden);
                y0 = y0.min(py);
                y1 = y1.max(py);
            }
        }
        if x0 > x1 {
            return None; // nothing to draw (a space)
        }
        let (bx0, by0) = (floor(x0) as i32, floor(y0) as i32);
        let (w, h) = ((ceil(x1) as i32 - bx0).max(1) as usize, (ceil(y1) as i32 - by0).max(1) as usize);
        // Absurd bounds from a damaged font, or a bitmap no atlas page can
        // hold: not rasterized (the raster keeps its size: a damaged font
        // once left a gigabyte allocated, review 2026-12-01).
        if w > 4 * room as usize + 64 || h > 4 * m.height as usize + 64 || !self.atlas.fits(w as u32, h as u32) {
            return None;
        }
        self.raster.reset(w, h);
        let passes: &[f32] = if embolden > 0.0 { &[0.0, embolden] } else { &[0.0] };
        for &dx in passes {
            for (&(r, g, _), &ox) in parts.iter().zip(&origins) {
                let f = &self.faces[r.face as usize];
                let s = f.scale(self.size_px) * fit;
                let dx = x_off + ox * fit + dx - bx0 as f32;
                let mut sink = Sink { raster: &mut self.raster, scale: s, stretch, shear, dx, dy: -(by0 as f32) };
                f.font.outline(g, &mut sink);
            }
        }
        let mut coverage = core::mem::take(&mut self.coverage);
        self.raster.coverage(&mut coverage);
        let top = m.baseline as i32 + by0;
        let slot = self.store(w as u32, h as u32, bx0, top, &coverage);
        self.coverage = coverage;
        slot
    }

    /// The visible parts of a cluster: each code point's face and glyph,
    /// looked up as emoji or text (`Some`), or in outline fonts only
    /// (`None`). Joiners and variation selectors have no glyph; a code point
    /// no face has is left out, except the base, which becomes the styled
    /// face's missing-glyph box.
    fn parts(&mut self, text: &str, style: Style, emoji: Option<bool>) -> Vec<(FaceRef, u16, char)> {
        let mut parts = Vec::new();
        for c in text.chars().filter(|c| !matches!(c, '\u{200D}' | '\u{FE00}'..='\u{FE0F}')) {
            let found = match emoji {
                Some(e) => self.resolve(c, style, e),
                None => self.resolve_outline(c, style),
            };
            match found {
                Some((r, g)) => parts.push((r, g, c)),
                None if parts.is_empty() => parts.push((self.styles[style as usize], 0, c)),
                None => {}
            }
        }
        parts
    }

    /// The color image of `glyph` scaled into `span` cells: its natural size
    /// (the em size over the strike's), made smaller if it is too large for
    /// the cells (never larger), centred across them, its baseline offset
    /// kept but the image inside the cell.
    fn rasterize_color(&mut self, face: u16, glyph: u16, span: u8) -> Color {
        let m = self.metrics;
        let ppem = (ceil(self.size_px) as i32).clamp(1, u16::MAX as i32) as u16;
        let Some(img) = self.faces[face as usize].font.color_glyph(glyph, ppem) else { return Color::NoImage };
        if img.width == 0 || img.height == 0 || img.width > 4096 || img.height > 4096 {
            return Color::NoImage;
        }
        let (room_w, room_h) = ((m.width * span.max(1) as u32) as f32, m.height as f32);
        let natural = self.size_px / img.ppem.max(1) as f32;
        let (iw, ih) = (img.width as f32, img.height as f32);
        let scale = natural.min(room_w / iw).min(room_h / ih);
        let w = (round(iw * scale) as u32).clamp(1, room_w as u32);
        let h = (round(ih * scale) as u32).clamp(1, room_h as u32);
        let data = color::resample(&img.rgba, img.width, img.height, w, h);
        let left = (room_w as i32 - w as i32) / 2;
        let top = (m.baseline as i32 - round(img.top as f32 * scale) as i32).clamp(0, m.height as i32 - h as i32);
        match self.store_in(true, w, h, left, top, &data) {
            Some(slot) => Color::Drawn(slot),
            None => Color::NoRoom,
        }
    }

    /// Puts a coverage bitmap in the atlas (see [`store_in`](Self::store_in)).
    fn store(&mut self, w: u32, h: u32, left: i32, top: i32, data: &[u8]) -> Option<GlyphSlot> {
        self.store_in(false, w, h, left, top, data)
    }

    /// Puts a bitmap in the coverage or the color atlas, clearing both (and
    /// every cache) if it is full.
    fn store_in(&mut self, color: bool, w: u32, h: u32, left: i32, top: i32, data: &[u8]) -> Option<GlyphSlot> {
        // A bitmap that can never fit is dropped; clearing for it would
        // only throw the other glyphs away (on every frame).
        let atlas = if color { &mut self.color_atlas } else { &mut self.atlas };
        if !atlas.fits(w, h) {
            return None;
        }
        let pos = match atlas.insert(w, h, data) {
            Some(p) => p,
            // While a frame is rebuilt after an overflow: grow (up to the
            // limit) rather than empty the atlas again.
            None if !self.evict => loop {
                let before = atlas.max_pages();
                atlas.grow(MAX_GROWN_PAGES);
                if atlas.max_pages() == before {
                    return None;
                }
                if let Some(p) = atlas.insert(w, h, data) {
                    break p;
                }
            },
            None => {
                self.atlas.clear();
                self.color_atlas.clear();
                self.cache.clear();
                self.clusters.clear();
                self.ascii = [[None; 128]; 4];
                self.generation = self.generation.wrapping_add(1);
                self.evictions += 1;
                let atlas = if color { &mut self.color_atlas } else { &mut self.atlas };
                atlas.insert(w, h, data)?
            }
        };
        Some(GlyphSlot {
            color,
            page: pos.0 + if color { COLOR_PAGE_BASE } else { 0 },
            x: pos.1,
            y: pos.2,
            w: w as u16,
            h: h as u16,
            left: left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            top: top.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        })
    }
}

/// Entries a glyph cache holds before it is thinned out (`glyph_cluster`,
/// `glyph_uncached`, `remember_resolved`).
const CACHE_CAP: usize = 16 * 1024;

/// What the ligature word cache may hold, in bytes: words are as long as
/// a row (up to [`MAX_WORD`]), and output chooses them (minified code: a
/// row a word, none alike). Counted by entries alone it held 25 to 42 MB
/// (the review of 2026-12-04); a screen of code's words is some 100 KB.
const WORDS_BYTES: usize = 4 << 20;

/// The slot of a cluster's glyph for a style and a span (1 or 2) in
/// `Fonts::clusters`.
fn cluster_index(style: Style, span: u8) -> usize {
    style as usize * 2 + (span.clamp(1, 2) as usize - 1)
}

/// Side of an atlas page: the configured one, at least large enough for a
/// two-cell glyph.
fn page_side(configured: u32, m: CellMetrics) -> u32 {
    configured.max((2 * m.width + 2).next_power_of_two()).max((m.height + 2).next_power_of_two()).clamp(64, 8192)
}

/// Scales (and shears) an outline into the rasterizer.
struct Sink<'a> {
    raster: &'a mut Raster,
    scale: f32,
    /// Horizontal scale on top of `scale`.
    stretch: f32,
    shear: f32,
    dx: f32,
    dy: f32,
}

impl Sink<'_> {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        ((x + self.shear * y) * self.scale * self.stretch + self.dx, -y * self.scale + self.dy)
    }
}

impl OutlineSink for Sink<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.raster.move_to(p.0, p.1);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.raster.line_to(p.0, p.1);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let c = self.p(cx, cy);
        let p = self.p(x, y);
        self.raster.quad_to(c.0, c.1, p.0, p.1);
    }
    // CFF outlines: the transform (scale, shear, shift) is affine, so the
    // transformed control points give the transformed cubic.
    fn cubic_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) -> bool {
        let (c1, c2, p) = (self.p(c1x, c1y), self.p(c2x, c2y), self.p(x, y));
        self.raster.cubic_to(c1.0, c1.1, c2.0, c2.1, p.0, p.1);
        true
    }
    fn close(&mut self) {
        self.raster.close();
    }
}

/// Cell metrics from a face at a size (`PLAN.md` 8.2).
/// A face's cell advance in font units, before rounding: what the cell's
/// width is made from (`0`'s advance in a fixed-pitch font, else the widest
/// printable ASCII character's).
fn nominal_advance(f: &FontData) -> f32 {
    let font = &f.font;
    match font.glyph_index('0') {
        Some(g) if f.is_fixed_pitch() || f.post.is_none() => font.advance_width(g) as f32,
        _ => (' '..='~').filter_map(|c| font.glyph_index(c)).map(|g| font.advance_width(g)).max().unwrap_or(0) as f32,
    }
}

fn compute_metrics(f: &FontData, px: f32, line_height: f32, width_adjust: i32) -> CellMetrics {
    let scale = f.scale(px);
    let font = &f.font;
    let advance = nominal_advance(f);
    let width = (round(advance * scale) as i32 + width_adjust).clamp(1, 4096) as u32;
    let (asc, desc, gap) = f.line_metrics();
    let natural = (asc + desc + gap) * scale;
    let line_height = if line_height.is_finite() { line_height.clamp(0.5, 4.0) } else { 1.0 };
    let height = (ceil(natural * line_height) as i32).clamp(1, 8192) as u32;
    let extra = height as f32 - natural;
    let baseline = (round(asc * scale + gap * scale / 2.0 + extra / 2.0) as i32).clamp(0, height as i32 - 1) as u32;
    let thick = |units: f32| (round(units * scale) as i32).max(1) as u32;
    let (ul_pos, ul_thick) = match f.post {
        Some(p) if p.underline_thickness > 0 => (p.underline_position as f32, p.underline_thickness as f32),
        _ => (-(desc / 2.0), font.units_per_em() as f32 / 14.0),
    };
    let underline_thickness = thick(ul_thick).min(height);
    // post's position is the top of the underline (above the baseline: positive).
    // Below the baseline if there is room, inside the cell in any case (a
    // damaged font can make the cell too small for both).
    let ul_max = height as i32 - underline_thickness as i32;
    let underline_y =
        (baseline as i32 - round(ul_pos * scale) as i32).max(baseline as i32 + 1).min(ul_max).max(0) as u32;
    let (st_pos, st_thick) = match f.os2 {
        Some(o) if o.strikeout_size > 0 => (o.strikeout_position as f32, o.strikeout_size as f32),
        _ => (asc / 3.0, ul_thick),
    };
    let strike_thickness = thick(st_thick).min(height);
    let strike_y = (baseline as i32 - round(st_pos * scale) as i32 - strike_thickness as i32 / 2)
        .clamp(0, height as i32 - strike_thickness as i32) as u32;
    CellMetrics { width, height, baseline, underline_y, underline_thickness, strike_y, strike_thickness }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dejavu() -> FontData {
        FontData::parse(include_bytes!("../../../tests/fonts/DejaVuSansMono.ttf").to_vec()).unwrap()
    }

    #[test]
    fn dejavu_metrics_at_several_sizes() {
        // DejaVu Sans Mono: advance 1233, hhea 1901/-483/0, upem 2048.
        for (px, w, h, base) in [(10.0, 6, 12, 9), (13.0, 8, 16, 13), (16.0, 10, 19, 15), (24.0, 14, 28, 22)] {
            let m = compute_metrics(&dejavu(), px, 1.0, 0);
            assert_eq!((m.width, m.height, m.baseline), (w, h, base), "{px} px: {m:?}");
            assert!(m.underline_y > m.baseline && m.underline_y + m.underline_thickness <= m.height, "{m:?}");
            assert!(m.strike_y < m.baseline, "{m:?}");
        }
        let m = compute_metrics(&dejavu(), 16.0, 1.5, 2);
        assert_eq!((m.width, m.height), (12, 28));
        // Extra line height is shared above and below.
        assert_eq!(m.baseline, 15 + 5);
    }

    #[test]
    fn garbage_is_refused() {
        assert_eq!(FontData::parse(b"OTTO\0\0\0\0".to_vec()).unwrap_err(), FontError::Invalid);
        assert_eq!(FontData::parse(b"nonsense".to_vec()).unwrap_err(), FontError::Invalid);
        assert_eq!(
            FontData::parse_index(include_bytes!("../../../tests/fonts/DejaVuSansMono.ttf").to_vec(), 1).unwrap_err(),
            FontError::Invalid
        );
    }

    /// PostScript (CFF) fonts are read (they were refused before Turbo
    /// Ferret's T-4) and their cubic outlines drawn.
    #[test]
    fn cff_fonts_load_and_draw() {
        let cff = FontData::parse(include_bytes!("../../../tests/fonts/TFTestCJK.otf").to_vec()).unwrap();
        assert!(cff.has_cff_outlines() && cff.has_outlines());
        assert_eq!((cff.family(), cff.style()), ("TF Test CJK", "Regular"));
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback.push(cff.into());
        let mut f = Fonts::new(cfg);
        let g = f.glyph_char('あ', Style::Regular, 2).unwrap();
        let m = f.metrics();
        assert!(g.w as u32 > m.width / 2 && g.h as u32 > m.height / 3, "a real glyph: {g:?}");
        assert!(g.left >= 0 && (g.left as u32 + g.w as u32) <= 2 * m.width, "centred in two cells: {g:?}");
    }

    /// A font of color bitmaps only (an emoji font) parses and draws its
    /// glyphs in color; text lookups pass over it to the outline fonts.
    #[test]
    fn bitmap_only_fonts_draw_only_in_color() {
        let emoji = FontData::parse(include_bytes!("../../../tests/fonts/TFTestEmojiCBDT.ttf").to_vec()).unwrap();
        assert!(!emoji.has_outlines() && emoji.has_color_glyphs());
        assert!(!emoji.has_glyph('\u{1F600}'));
        let cjk = FontData::parse(include_bytes!("../../../tests/fonts/PatterTestCJK.ttf").to_vec()).unwrap();
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback = alloc::vec![emoji.into(), cjk.into()];
        let mut f = Fonts::new(cfg);
        let (face, _) = f.resolve('中', Style::Regular, false).unwrap();
        assert_eq!(face.face, 2, "the CJK font after the emoji font");
        assert!(!face.color);
        let (face, _) = f.resolve('\u{1F600}', Style::Regular, true).unwrap();
        assert!(face.color && face.face == 1);
    }

    /// Lazy fallbacks load when a lookup first reaches them, in order, and
    /// only then: Latin text loads none, a CJK character the first that has
    /// it. One that cannot be loaded is skipped.
    #[test]
    fn lazy_fallbacks_load_when_first_needed() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static LOADS: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];
        let cjk = || FontData::parse(include_bytes!("../../../tests/fonts/PatterTestCJK.ttf").to_vec()).ok();
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback = alloc::vec![
            Fallback::Lazy(LazyFace::new(|| {
                LOADS[0].fetch_add(1, Ordering::Relaxed);
                None
            })),
            Fallback::Lazy(LazyFace::new(move || {
                LOADS[1].fetch_add(1, Ordering::Relaxed);
                cjk()
            })),
            Fallback::Lazy(LazyFace::new(|| {
                LOADS[2].fetch_add(1, Ordering::Relaxed);
                None
            })),
        ];
        let mut f = Fonts::new(cfg);
        let loads = || LOADS.each_ref().map(|l| l.load(Ordering::Relaxed));
        f.glyph_char('A', Style::Regular, 1);
        f.glyph_cluster("e\u{301}", Style::Regular, 1);
        assert_eq!(loads(), [0, 0, 0], "the main font has these");
        let g = f.glyph_char('中', Style::Regular, 2).unwrap();
        assert_eq!(loads(), [1, 1, 0], "up to the first that has it");
        assert_eq!(f.loaded_fallbacks(), 1);
        assert!(g.w as u32 > f.metrics().width, "drawn from the CJK font: {g:?}");
        f.glyph_char('字', Style::Bold, 2);
        f.glyph_char('\u{10FFFD}', Style::Regular, 1);
        assert_eq!(loads(), [1, 1, 1], "each loaded once; a miss tries them all");
    }

    fn emoji_font(name: &str) -> FontData {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fonts/");
        FontData::load(alloc::format!("{dir}{name}")).unwrap()
    }

    fn with_emoji(name: &str) -> Fonts {
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback.push(emoji_font(name).into());
        Fonts::new(cfg)
    }

    /// M7: emoji come from the color font as color images (sbix, CBDT and
    /// COLR alike), inside their two cells, on the color pages.
    #[test]
    fn emoji_are_color_images_in_their_cells() {
        for name in ["TFTestEmojiCBDT.ttf", "TFTestEmojiSbix.ttf", "TFTestEmojiCOLR.ttf"] {
            let mut f = with_emoji(name);
            let m = f.metrics();
            for e in ["\u{1F600}", "\u{1F980}", "\u{2764}\u{FE0F}", "\u{1F44D}"] {
                let g = f.glyph_cluster(e, Style::Regular, 2).unwrap_or_else(|| panic!("{name} {e:?}"));
                assert!(g.color && g.page >= COLOR_PAGE_BASE, "{name} {e:?}: {g:?}");
                assert!(g.w as u32 >= m.width && g.w as u32 <= 2 * m.width, "{name} {e:?}: {g:?}");
                assert!(g.left >= 0 && g.top >= 0 && g.top as u32 + g.h as u32 <= m.height, "{name} {e:?}: {g:?}");
            }
            assert_eq!(f.color_atlas().pages(), 1, "{name}");
            let updates = f.take_atlas_updates();
            assert!(updates.iter().any(|u| u.page == COLOR_PAGE_BASE && u.data.len() == (u.w * u.h * 4) as usize));
            // Bold or italic emoji are the same image (no synthesis).
            assert_eq!(
                f.glyph_char('\u{1F600}', Style::BoldItalic, 2).map(|g| (g.w, g.h)),
                f.glyph_char('\u{1F600}', Style::Regular, 2).map(|g| (g.w, g.h))
            );
        }
    }

    /// Text presentation stays text: U+2764 alone (its default) and with
    /// VS15 comes from an outline font, with VS16 from the color font.
    #[test]
    fn text_presentation_comes_from_outline_fonts() {
        let mut f = with_emoji("TFTestEmojiCBDT.ttf");
        assert!(dejavu().has_glyph('\u{2764}'), "the test needs DejaVu's heart");
        let text = f.glyph_char('\u{2764}', Style::Regular, 1).unwrap();
        assert!(!text.color && text.page < COLOR_PAGE_BASE);
        assert!(!f.glyph_cluster("\u{2764}\u{FE0E}", Style::Regular, 1).unwrap().color);
        assert!(f.glyph_cluster("\u{2764}\u{FE0F}", Style::Regular, 2).unwrap().color);
        // A character only the emoji font has is drawn from it, in color,
        // even in text presentation (a last resort, better than a box).
        let mut cfg = FontConfig::new(
            FontData::parse(include_bytes!("../../../tests/fonts/PatterTestCJK.ttf").to_vec()).unwrap(),
            16.0,
        );
        cfg.fallback.push(emoji_font("TFTestEmojiCBDT.ttf").into());
        let mut f = Fonts::new(cfg);
        assert!(f.glyph_cluster("\u{2764}\u{FE0E}", Style::Regular, 1).unwrap().color);
    }

    /// Clusters that draw nothing (a space with marks no font has) take no
    /// atlas room, so nothing emptied the cache of them: a program printing
    /// distinct ones grew it without limit (43 MB for 2.5 MB of output).
    #[test]
    fn the_cluster_cache_is_bounded_for_clusters_that_draw_nothing() {
        let mut f = Fonts::new(FontConfig::new(dejavu(), 16.0));
        let mut drawn = 0;
        for i in 0..60_000u32 {
            let a = char::from_u32(0xE0100 + i % 240).unwrap();
            let b = char::from_u32(0xE0100 + (i / 240) % 240).unwrap();
            let cluster: String = [' ', a, b].iter().collect();
            drawn += f.glyph_cluster(&cluster, Style::Regular, 1).is_some() as u32;
        }
        assert_eq!(drawn, 0, "these clusters draw nothing");
        assert_eq!(f.evictions(), 0, "and take no atlas room, so the atlas never empties the cache");
        assert!(f.clusters.len() <= CACHE_CAP, "{} clusters cached", f.clusters.len());
        // Single characters that draw nothing, and the face lookups, too.
        for i in 0..60_000u32 {
            let c = char::from_u32(0xF0000 + i).unwrap();
            let _ = f.glyph_char(c, Style::Regular, 1);
        }
        assert!(f.cache.len() <= CACHE_CAP && f.resolved.len() <= CACHE_CAP);
        // What is drawn after the caches were thinned is still right.
        let x = f.glyph_char('é', Style::Regular, 1).unwrap();
        assert_eq!(f.glyph_char('é', Style::Regular, 1), Some(x));
    }

    /// A pictograph that is text by default and that only the (lazily
    /// loaded) emoji font has is drawn from it whatever was shown before:
    /// it was a missing-glyph box until an emoji had loaded the font, and
    /// the cached miss kept it a box afterwards.
    #[test]
    fn a_text_pictograph_of_the_emoji_font_draws_the_same_whatever_came_first() {
        let cjk = || FontData::parse(include_bytes!("../../../tests/fonts/PatterTestCJK.ttf").to_vec()).unwrap();
        let fonts = || {
            let mut cfg = FontConfig::new(cjk(), 16.0);
            cfg.fallback =
                alloc::vec![Fallback::Lazy(LazyFace::new(|| Some(emoji_font("TFTestEmojiSbix.ttf"))).with_color(true))];
            Fonts::new(cfg)
        };
        assert!(!cjk().has_glyph('\u{2764}') && emoji_font("TFTestEmojiSbix.ttf").can_draw('\u{2764}'));
        let mut a = fonts(); // an emoji first, then the heart
        assert!(a.glyph_char('\u{1F600}', Style::Regular, 2).unwrap().color);
        assert!(a.glyph_char('\u{2764}', Style::Regular, 1).unwrap().color);
        let mut b = fonts(); // the heart first
        assert_eq!(b.loaded_fallbacks(), 0);
        assert!(b.glyph_char('\u{2764}', Style::Regular, 1).unwrap().color, "false: a missing-glyph box");
        // A character that is no pictograph does not load the emoji font.
        let mut c = fonts();
        let _ = c.glyph_char('\u{E0A0}', Style::Regular, 1);
        assert_eq!(c.loaded_fallbacks(), 0, "a Nerd icon must not read the emoji font");
    }

    /// A color font's glyph without an image (Apple Color Emoji maps
    /// U+2695 to a glyph used only inside sequences) is drawn from the
    /// outline fonts, not as a missing-glyph box. macOS only (the font
    /// cannot be checked in).
    #[test]
    fn imageless_color_glyphs_fall_back_to_text() {
        extern crate std;
        let Ok(apple) = FontData::load("/System/Library/Fonts/Apple Color Emoji.ttc") else { return };
        assert!(dejavu().has_glyph('\u{2695}'), "the test needs DejaVu's U+2695");
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback.push(apple.into());
        let mut f = Fonts::new(cfg);
        let text = f.glyph_char('\u{2695}', Style::Regular, 2).unwrap();
        let emoji = f.glyph_cluster("\u{2695}\u{FE0F}", Style::Regular, 2).unwrap();
        assert!(!emoji.color);
        assert_eq!((emoji.w, emoji.h, emoji.top), (text.w, text.h, text.top), "DejaVu's, not the .notdef box");
    }

    /// A cluster's spacing glyphs are laid out one after another, a
    /// zero-advance mark at the pen after its base (Devanagari from a
    /// proportional font), and the whole fitted into its cells; marks with an
    /// advance (DejaVu's) still sit on their base.
    #[test]
    fn cluster_parts_are_laid_out_with_a_pen() {
        let deva = FontData::parse(include_bytes!("../../../tests/fonts/PatterTestDevanagari.ttf").to_vec()).unwrap();
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback.push(deva.into());
        let mut f = Fonts::new(cfg);
        let m = f.metrics();
        let sa = f.glyph_char('स', Style::Regular, 2).unwrap();
        // स ् त े: two consonants side by side (once drawn on top of each other).
        let conjunct = f.glyph_cluster("स\u{94D}त\u{947}", Style::Regular, 2).unwrap();
        assert!(conjunct.w as u32 > sa.w as u32 * 3 / 2, "{conjunct:?} vs {sa:?}");
        assert!(conjunct.left >= 0 && (conjunct.left as u32 + conjunct.w as u32) <= 2 * m.width + 1, "{conjunct:?}");
        // In one cell it is scaled down to fit.
        let narrow = f.glyph_cluster("स\u{94D}त\u{947}", Style::Regular, 1).unwrap();
        assert!(narrow.w as u32 <= m.width + 1, "{narrow:?}");
        // e + combining acute from DejaVu: the mark over the e, one cell.
        let e = f.glyph_char('e', Style::Regular, 1).unwrap();
        let e_acute = f.glyph_cluster("e\u{301}", Style::Regular, 1).unwrap();
        assert!(e_acute.w as u32 <= m.width && e_acute.left >= e.left - 1, "{e_acute:?} vs {e:?}");
    }

    /// Lazy fallbacks marked as color fonts are loaded only by emoji
    /// lookups, others only by text lookups (an emoji font is 188 MB on
    /// macOS; a CJK lookup must not load it).
    #[test]
    fn lazy_color_fonts_load_only_for_emoji() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static TEXT: AtomicUsize = AtomicUsize::new(0);
        static COLOR: AtomicUsize = AtomicUsize::new(0);
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback = alloc::vec![
            Fallback::Lazy(
                LazyFace::new(|| {
                    COLOR.fetch_add(1, Ordering::Relaxed);
                    Some(emoji_font("TFTestEmojiSbix.ttf"))
                })
                .with_color(true)
            ),
            Fallback::Lazy(LazyFace::new(|| {
                TEXT.fetch_add(1, Ordering::Relaxed);
                FontData::parse(include_bytes!("../../../tests/fonts/PatterTestCJK.ttf").to_vec()).ok()
            })),
        ];
        let mut f = Fonts::new(cfg);
        let counts = || (TEXT.load(Ordering::Relaxed), COLOR.load(Ordering::Relaxed));
        f.glyph_char('中', Style::Regular, 2);
        assert_eq!(counts(), (1, 0), "CJK loads the text font only");
        assert!(f.glyph_char('\u{1F600}', Style::Regular, 2).unwrap().color);
        assert_eq!(counts(), (1, 1));
    }

    #[test]
    fn styles_synthesize_missing_faces() {
        let f = Fonts::new(FontConfig::new(dejavu(), 16.0));
        assert!(!f.styles[0].synth_bold && !f.styles[0].synth_oblique);
        assert!(f.styles[1].synth_bold && !f.styles[1].synth_oblique);
        assert!(!f.styles[2].synth_bold && f.styles[2].synth_oblique);
        assert!(f.styles[3].synth_bold && f.styles[3].synth_oblique);
    }

    #[test]
    fn glyphs_are_cached_and_spaces_are_blank() {
        let mut f = Fonts::new(FontConfig::new(dejavu(), 16.0));
        let a = f.glyph_char('A', Style::Regular, 1).unwrap();
        assert_eq!(f.glyph_char('A', Style::Regular, 1), Some(a));
        assert_eq!(f.glyph_char(' ', Style::Regular, 1), None);
        let b = f.glyph_char('A', Style::Bold, 1).unwrap();
        assert!(b.w > a.w, "synthetic bold is wider");
        // A cap sits on the baseline.
        assert_eq!(a.top as i32 + a.h as i32, f.metrics().baseline as i32);
    }

    #[test]
    fn huge_cells_get_big_enough_pages_and_never_thrash() {
        // 512 px with double line height: cells far larger than the default page.
        let mut cfg = FontConfig::new(dejavu(), 512.0);
        cfg.line_height = 2.0;
        let mut f = Fonts::new(cfg);
        for _ in 0..3 {
            for c in ['A', '│', '─', '┼', 'B'] {
                assert!(f.glyph_char(c, Style::Regular, 1).is_some(), "{c}");
            }
        }
        assert_eq!((f.evictions(), f.generation()), (0, 0));
        assert!(f.atlas().page_size() >= f.metrics().height + 2);
    }

    #[test]
    fn the_primary_face_is_never_scaled_to_the_cell() {
        // 10.667 px (8 pt): advance 6.42 px, cell 6; and a narrower cell by
        // configuration. The glyph bitmap stays the same.
        for (px, adjust) in [(10.667, 0), (16.0, -2)] {
            let mut narrow = FontConfig::new(dejavu(), px);
            narrow.cell_width_adjust = adjust;
            let mut wide = FontConfig::new(dejavu(), px);
            wide.cell_width_adjust = 3;
            let a = Fonts::new(narrow).glyph_char('M', Style::Regular, 1).unwrap();
            let b = Fonts::new(wide).glyph_char('M', Style::Regular, 1).unwrap();
            assert_eq!((a.w, a.h, a.left, a.top), (b.w, b.h, b.left, b.top), "{px} px, adjust {adjust}");
        }
    }

    #[test]
    fn missing_glyphs_use_the_notdef_box() {
        let mut f = Fonts::new(FontConfig::new(dejavu(), 16.0));
        assert!(f.glyph_char('中', Style::Regular, 2).is_some());
    }

    #[test]
    fn fallback_and_fit() {
        let cjk = FontData::parse(include_bytes!("../../../tests/fonts/PatterTestCJK.ttf").to_vec()).unwrap();
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback.push(cjk.into());
        let mut f = Fonts::new(cfg);
        let g = f.glyph_char('中', Style::Regular, 2).unwrap();
        let m = f.metrics();
        assert!(g.left >= 0 && (g.left as u32 + g.w as u32) <= 2 * m.width, "centred in two cells: {g:?}");
        // In one cell it is scaled down to fit.
        let narrow = f.glyph_char('中', Style::Regular, 1).unwrap();
        assert!(narrow.w as u32 <= m.width + 1, "{narrow:?}");
    }

    /// Review (2026-12-01): a damaged font (tiny unitsPerEm, huge line metrics and
    /// advance, a glyph header with huge bounds) must not make the
    /// rasterizer allocate far more than an atlas page can ever hold.
    #[test]
    fn damaged_bounds_do_not_allocate_gigabytes() {
        let mut d = include_bytes!("../../../tests/fonts/DejaVuSansMono.ttf").to_vec();
        let font = Font::parse(d.clone()).unwrap();
        let t = |tag: &[u8; 4]| {
            let tb = seq::table(&d, 0, tag).unwrap();
            tb.as_ptr() as usize - d.as_ptr() as usize
        };
        let (head, hhea, hmtx, glyf, loca) = (t(b"head"), t(b"hhea"), t(b"hmtx"), t(b"glyf"), t(b"loca"));
        let put = |d: &mut Vec<u8>, o: usize, v: u16| d[o..o + 2].copy_from_slice(&v.to_be_bytes());
        let long_loca = d[head + 50..head + 52] == [0, 1];
        put(&mut d, head + 18, 16); // unitsPerEm
        put(&mut d, hhea + 4, 0x7FFF); // ascender
        put(&mut d, hhea + 6, 0x8000); // descender
        let zero = font.glyph_index('0').unwrap() as usize;
        let n_hmetrics = u16::from_be_bytes([d[hhea + 34], d[hhea + 35]]) as usize;
        put(&mut d, hmtx + 4 * zero.min(n_hmetrics - 1), 0xFFFF); // advance of '0'
        let g = font.glyph_index('.').unwrap() as usize;
        let off = if long_loca {
            u32::from_be_bytes(d[loca + 4 * g..loca + 4 * g + 4].try_into().unwrap()) as usize
        } else {
            2 * u16::from_be_bytes(d[loca + 2 * g..loca + 2 * g + 2].try_into().unwrap()) as usize
        };
        let gh = glyf + off;
        put(&mut d, gh + 2, 0); // xMin
        put(&mut d, gh + 4, (-8000i16) as u16); // yMin
        put(&mut d, gh + 6, 16000); // xMax
        put(&mut d, gh + 8, 8000); // yMax
        let mut f = Fonts::new(FontConfig::new(FontData::parse(d).unwrap(), 16.0));
        let page = f.atlas().page_size() as usize;
        let _ = f.glyph_char('.', Style::Regular, 1);
        let (w, h) = (f.raster.width(), f.raster.height());
        assert!(w < page && h < page, "rasterized {w}x{h} for a page of {page} (kept: {} MB)", ((w + 2) * h * 4) >> 20);
    }

    /// Review (2026-12-01): when the color atlas cannot take an emoji (at the growth
    /// limit while the frame builder has eviction off), the emoji must be
    /// left out, not drawn as a coverage glyph (the .notdef box) and cached.
    #[test]
    fn emoji_that_do_not_fit_are_not_drawn_as_text() {
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback.push(emoji_font("TFTestEmojiCBDT.ttf").into());
        cfg.atlas_page_size = 64;
        cfg.atlas_max_pages = 1;
        let mut f = Fonts::new(cfg);
        f.set_evict(false);
        let mut wrong = None;
        for n in 0..2000 {
            // Distinct cache keys for the same emoji image.
            let mut e = String::from("\u{1F600}");
            for _ in 0..n {
                e.push('\u{FE0F}');
            }
            match f.glyph_cluster(&e, Style::Regular, 2) {
                Some(g) if g.color => {}
                other => {
                    wrong = Some((n, other));
                    break;
                }
            }
        }
        let (n, got) = wrong.expect("the color atlas never filled");
        assert_eq!(got, None, "emoji #{n} after the color atlas filled ({} pages)", f.color_atlas().pages());
    }

    /// Review (2026-12-01): D-66 says a text lookup never loads an emoji font. A text
    /// character no font has (a private-use icon without a Nerd font, say)
    /// loads the lazy color font all the same.
    #[test]
    fn text_misses_do_not_load_the_emoji_font() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static COLOR: AtomicUsize = AtomicUsize::new(0);
        let mut cfg = FontConfig::new(dejavu(), 16.0);
        cfg.fallback = alloc::vec![Fallback::Lazy(
            LazyFace::new(|| {
                COLOR.fetch_add(1, Ordering::Relaxed);
                Some(emoji_font("TFTestEmojiSbix.ttf"))
            })
            .with_color(true)
        )];
        let mut f = Fonts::new(cfg);
        f.glyph_char('\u{E0A0}', Style::Regular, 1); // Powerline branch symbol
        assert_eq!(COLOR.load(Ordering::Relaxed), 0, "a text lookup loaded the emoji font");
    }
}
