//! The frame builder: terminal state to instance lists (`PLAN.md` 14.1, 14.2).

use alloc::vec::Vec;

use patter_font::{AtlasFormat, AtlasUpdate, CellMetrics, Fonts, Shaped, Style};
use patter_vt::{
    Attrs, Cell, CellText, Color, ColorKind, CursorShape, Palette, Rgb, Row, RowId, Terminal, UnderlineStyle,
};

use crate::{BgInstance, Frame, GlyphInstance, Insets, RectInstance, Rgba, Size};

/// Cells `[col0, col1)` of display row `row` (for selection and search).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    /// Display row (0 = top of the window).
    pub row: u16,
    /// First column.
    pub col0: u16,
    /// One past the last column.
    pub col1: u16,
}

/// Per-frame overlays, drawn over the cached rows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Overlays<'a> {
    /// The selection.
    pub selection: &'a [Span],
    /// Search matches.
    pub search: &'a [Span],
    /// The current search match (drawn over `search`).
    pub search_current: Option<Span>,
    /// Text an input method is composing: drawn at the cursor, underlined,
    /// in place of the cursor (shifted left if it would not fit).
    pub preedit: Option<&'a str>,
    /// A link under the pointer with the link modifier held: underlined in
    /// the foreground color.
    pub link: &'a [Span],
    /// A line of text over the top or bottom row (where a link leads,
    /// while the pointer is on it).
    pub status: Option<StatusLine<'a>>,
}

/// A line of text shown over a row of the grid in inverse colors (the
/// default foreground as background), from the left, with a blank cell on
/// each side; text longer than the row is cut and ends with `…`. It
/// replaces what the row shows there, the cursor included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusLine<'a> {
    /// The text (one line).
    pub text: &'a str,
    /// Over the top row; else the bottom row.
    pub top: bool,
}

/// How frames look; changing any of it rebuilds every row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameOptions {
    /// Space around the grid.
    pub padding: Insets,
    /// Selection background.
    pub selection_bg: Rgb,
    /// Search match background.
    pub search_bg: Rgb,
    /// Current search match background.
    pub search_current_bg: Rgb,
    /// Bold text in colors 0 to 7 uses 8 to 15.
    pub bold_is_bright: bool,
    /// Dim text: how much of the foreground remains (the rest is background).
    pub dim: f32,
    /// The window has the keyboard focus (block cursor filled, else hollow).
    pub focused: bool,
    /// Draw the cursor (false during the off phase of blinking).
    pub cursor_on: bool,
    /// Coverage gamma for the backend.
    pub font_gamma: f32,
    /// Draw the font's ligatures for code (`->`, `!=`), except in the word
    /// under the cursor (D-149).
    pub ligatures: bool,
}

impl Default for FrameOptions {
    fn default() -> Self {
        FrameOptions {
            padding: Insets::all(0),
            selection_bg: Rgb::new(0x44, 0x5a, 0x80),
            search_bg: Rgb::new(0x80, 0x6a, 0x20),
            search_current_bg: Rgb::new(0xd0, 0x90, 0x20),
            bold_is_bright: false,
            dim: 0.66,
            focused: true,
            cursor_on: true,
            font_gamma: 1.0,
            ligatures: false,
        }
    }
}

/// What the last build did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct FrameStats {
    /// Rows built from the terminal.
    pub rows_rebuilt: u32,
    /// Rows copied from the cache.
    pub rows_cached: u32,
    /// Glyph instances.
    pub glyphs: u32,
    /// Everything was rebuilt (options, palette, fonts or size changed, or the
    /// atlas was cleared).
    pub full: bool,
}

/// What invalidates every cached row.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    /// Which terminal (row ids are a terminal's own: another's rows with
    /// the same ids are other rows; the review of 2026-12-04).
    terminal: u32,
    /// Which `Fonts` (a new one has new atlas positions) and its generation.
    fonts: (u32, u32),
    metrics: CellMetrics,
    palette: Palette,
    reverse: bool,
    /// The options rows depend on (not the cursor, focus, gamma or overlay
    /// colors: those are applied per frame).
    padding: Insets,
    bold_is_bright: bool,
    dim: u32,
    ligatures: bool,
    cols: usize,
    /// Columns drawn (the rest is outside the viewport).
    vis_cols: usize,
}

#[derive(Clone, Debug, Default)]
struct RowCache {
    /// The row, its contents' sequence number, the cursor's column if it
    /// is on the row and ligatures are drawn (the word under it is drawn
    /// plain), else `u16::MAX`, and the columns an overlay covers on the
    /// row when ligatures are drawn (a word it cuts is drawn plain), else
    /// `(0, 0)`.
    key: Option<(RowId, u32, u16, (u16, u16))>,
    bg: Vec<BgInstance>,
    /// Positions with y relative to the row's top.
    glyphs: Vec<GlyphInstance>,
    deco: Vec<RectInstance>,
}

/// Builds [`Frame`]s, keeping per-row caches between frames.
#[derive(Debug, Default)]
pub struct FrameBuilder {
    opts: FrameOptions,
    key: Option<Key>,
    rows: Vec<RowCache>,
    bg: Vec<BgInstance>,
    glyphs: Vec<GlyphInstance>,
    deco: Vec<RectInstance>,
    /// Per display row, where its glyphs and decorations start in `glyphs`
    /// and `deco` (overlays blank cells they cover: `clear_cells`).
    row_starts: Vec<(usize, usize)>,
    /// Pages announced so far: coverage pages, color pages.
    pages_announced: [usize; 2],
    fonts_id: u32,
    new_pages: Vec<(u8, AtlasFormat, u32)>,
    updates: Vec<AtlasUpdate>,
    stats: FrameStats,
    /// Scratch for matching caches to rows, kept so a frame allocates
    /// nothing in steady state (M8).
    scratch: Scratch,
}

#[derive(Debug, Default)]
struct Scratch {
    by_id: Vec<(RowId, usize)>,
    taken: Vec<bool>,
    want: Vec<Option<usize>>,
    spare: Vec<RowCache>,
    /// The previous frame's row list, reused for the next one.
    rows: Vec<RowCache>,
    /// Ligatures: what each cell of the row being built draws, and a word.
    shaped: Vec<Shaped>,
    word_shaped: Vec<Shaped>,
    word: Vec<char>,
}

fn rgba(c: Rgb) -> Rgba {
    [c.r, c.g, c.b, 255]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |x: u8, y: u8| (x as f32 * t + y as f32 * (1.0 - t) + 0.5) as u8;
    Rgb::new(f(a.r, b.r), f(a.g, b.g), f(a.b, b.b))
}

/// Relative luminance, gamma taken as 2 (`no_std` has no `powf`; close
/// enough to tell colors apart).
fn luminance(c: Rgb) -> f32 {
    let f = |x: u8| {
        let v = x as f32 / 255.0;
        v * v
    };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

/// WCAG's contrast ratio of two colors (1 to 21).
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The color of a cursor drawn beside the text (a bar, an underline, a
/// hollow block) over a cell of background `bg`: `want` (the cell's text
/// color) if it stands out from `bg`, else the first of `others` that
/// does, else the one that stands out most. A bar in the color of a
/// whitespace mark that a color scheme draws a shade from its background
/// (solarized's `set list`) could not be seen.
fn standing_out(want: Rgb, bg: Rgb, others: [Rgb; 4]) -> Rgb {
    const ENOUGH: f32 = 3.0;
    if contrast(want, bg) >= ENOUGH {
        return want;
    }
    others.into_iter().find(|&c| contrast(c, bg) >= ENOUGH).unwrap_or_else(|| {
        others.into_iter().fold(want, |best, c| if contrast(c, bg) > contrast(best, bg) { c } else { best })
    })
}

/// Resolved colors of a cell: foreground, background (`None` = the default,
/// not drawn), and whether the text is hidden.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Colors {
    fg: Rgb,
    bg: Option<Rgb>,
    hidden: bool,
}

struct Ctx<'a> {
    palette: &'a Palette,
    /// Default foreground and background after reverse video.
    default_fg: Rgb,
    default_bg: Rgb,
    opts: &'a FrameOptions,
}

impl Ctx<'_> {
    fn resolve(&self, c: Color, fg: bool) -> Option<Rgb> {
        match c.kind() {
            ColorKind::Default => None,
            ColorKind::Indexed(i) => Some(self.palette.colors[i as usize]),
            ColorKind::Rgb(r, g, b) => Some(Rgb::new(r, g, b)),
        }
        .or(if fg { Some(self.default_fg) } else { None })
    }

    fn colors(&self, cell: &Cell) -> Colors {
        let a = cell.attrs;
        let mut fg_c = cell.fg;
        if self.opts.bold_is_bright
            && a.has(Attrs::BOLD)
            && let ColorKind::Indexed(i) = fg_c.kind()
            && i < 8
        {
            fg_c = Color::indexed(i + 8);
        }
        let mut fg = self.resolve(fg_c, true).unwrap_or(self.default_fg);
        let mut bg = self.resolve(cell.bg, false);
        if a.has(Attrs::INVERSE) {
            let old_fg = fg;
            fg = bg.unwrap_or(self.default_bg);
            bg = Some(old_fg);
        }
        if a.has(Attrs::DIM) {
            fg = mix(fg, bg.unwrap_or(self.default_bg), self.opts.dim);
        }
        Colors { fg, bg, hidden: a.has(Attrs::HIDDEN) }
    }
}

impl FrameBuilder {
    /// A builder with these options.
    pub fn new(opts: FrameOptions) -> FrameBuilder {
        FrameBuilder { opts, ..Default::default() }
    }

    /// The options.
    pub fn options(&self) -> &FrameOptions {
        &self.opts
    }

    /// Changes the options. Rows are rebuilt on the next frame only if an
    /// option they depend on changed (padding, bold-is-bright, dim); the
    /// cursor, focus, gamma and overlay colors apply per frame.
    pub fn set_options(&mut self, opts: FrameOptions) {
        self.opts = opts;
    }

    /// What the last build did.
    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// The backend lost its textures: pages are announced and uploaded again.
    pub fn renderer_lost(&mut self, fonts: &mut Fonts) {
        self.pages_announced = [0; 2];
        fonts.mark_atlas_dirty();
    }

    /// The grid size that fits a viewport.
    pub fn grid_size(&self, viewport: Size, cell: CellMetrics) -> (u16, u16) {
        let p = self.opts.padding;
        let w = viewport.w.saturating_sub(p.left + p.right);
        let h = viewport.h.saturating_sub(p.top + p.bottom);
        (
            ((w / cell.width.max(1)).max(1)).min(u16::MAX as u32) as u16,
            ((h / cell.height.max(1)).max(1)).min(u16::MAX as u32) as u16,
        )
    }

    /// Builds a frame of the terminal's current view.
    pub fn build<'a>(
        &'a mut self,
        term: &Terminal,
        fonts: &mut Fonts,
        viewport: Size,
        overlays: &Overlays<'_>,
    ) -> Frame<'a> {
        let size = term.size();
        let (cols, lines) = (size.cols as usize, size.rows as usize);
        let m = fonts.metrics();
        let palette = term.palette();
        let reverse = term.modes().reverse_video;
        let (default_fg, default_bg) =
            if reverse { (palette.background, palette.foreground) } else { (palette.foreground, palette.background) };
        self.stats = FrameStats::default();
        if fonts.id() != self.fonts_id {
            // Other fonts, another atlas: its pages are announced afresh.
            self.fonts_id = fonts.id();
            self.pages_announced = [0; 2];
        }
        // Rows and columns outside the viewport are not drawn (positions are
        // i16: also stop well before they could wrap).
        let pad = self.opts.padding;
        let limit_y = (viewport.h as i64).min(i16::MAX as i64 - 2 * m.height as i64);
        let limit_x = (viewport.w as i64).min(i16::MAX as i64 - 4 * m.width as i64);
        let vis_lines = (0..lines).take_while(|&i| (pad.top as i64 + (i as i64) * m.height as i64) < limit_y).count();
        let vis_cols = (0..cols).take_while(|&c| (pad.left as i64 + (c as i64) * m.width as i64) < limit_x).count();

        for attempt in 0..2 {
            let key = Key {
                terminal: term.instance(),
                fonts: (fonts.id(), fonts.generation()),
                metrics: m,
                palette: palette.clone(),
                reverse,
                padding: self.opts.padding,
                bold_is_bright: self.opts.bold_is_bright,
                dim: self.opts.dim.to_bits(),
                ligatures: self.opts.ligatures,
                cols,
                vis_cols,
            };
            if self.key.as_ref() != Some(&key) {
                for r in &mut self.rows {
                    r.key = None;
                }
                self.key = Some(key);
                self.stats.full = true;
            }
            // Caches follow their rows: after a scroll a row found at another
            // display index is still a hit. Unclaimed caches are reused as
            // buffers for rows that need building.
            let mut prev = core::mem::take(&mut self.rows);
            let sc = &mut self.scratch;
            sc.by_id.clear();
            sc.by_id.extend(prev.iter().enumerate().filter_map(|(j, c)| c.key.map(|(id, ..)| (id, j))));
            sc.by_id.sort_unstable();
            sc.taken.clear();
            sc.taken.resize(prev.len(), false);
            sc.want.clear();
            for i in 0..lines {
                let id = term.display_row(i).id();
                let hit = sc.by_id.binary_search_by_key(&id, |&(rid, _)| rid).ok().map(|k| sc.by_id[k].1);
                let hit = hit.filter(|&j| !sc.taken[j]);
                if let Some(j) = hit {
                    sc.taken[j] = true;
                }
                sc.want.push(hit);
            }
            sc.spare.clear();
            for (c, _) in prev.iter_mut().zip(&sc.taken).filter(|(_, t)| !**t) {
                sc.spare.push(core::mem::take(c));
            }
            let mut rows = core::mem::take(&mut sc.rows);
            rows.clear();
            for &hit in &sc.want {
                rows.push(match hit {
                    Some(j) => core::mem::take(&mut prev[j]),
                    None => {
                        let mut c = sc.spare.pop().unwrap_or_default();
                        c.key = None;
                        c
                    }
                });
            }
            self.rows = rows;
            prev.clear();
            sc.rows = prev;
            self.bg.clear();
            self.glyphs.clear();
            self.deco.clear();
            self.row_starts.clear();
            let generation = fonts.generation();
            let opts = self.opts;
            let ctx = Ctx { palette, default_fg, default_bg, opts: &opts };
            // The cursor's display row and column, when ligatures are drawn.
            let c = term.cursor();
            let cursor_at = (opts.ligatures && c.visible).then(|| (c.row + term.display_offset(), c.col));
            // What the status line and composed text will cover, when
            // ligatures are drawn: a word they cut is drawn plain, so its
            // cells outside stay drawn (a ligature is one glyph over all its
            // cells; the review of 2026-12-04).
            let mut cuts: [Option<(usize, usize, usize)>; 2] = [None; 2];
            if opts.ligatures {
                cuts[0] = overlays
                    .status
                    .and_then(|st| status_layout(term, st, vis_cols, vis_lines))
                    .map(|l| (l.drow, 0, l.end));
                cuts[1] = overlays
                    .preedit
                    .filter(|t| !t.is_empty())
                    .and_then(|t| preedit_layout(term, t, vis_cols, vis_lines))
                    .map(|l| (l.drow, l.col0, l.col0 + l.total));
            }
            for i in 0..vis_lines {
                let row = term.display_row(i);
                let cache = &mut self.rows[i];
                // Only a cursor on a character that may take part matters (one
                // on a blank, where typing goes on, changes no word).
                let cursor_col = cursor_at
                    .filter(|&(r, _)| r == i)
                    .map(|(_, col)| col)
                    .filter(|&col| ligature_cell(fonts, row, &row.cell(col)).is_some());
                // (Both on one row: the composition is at the cursor, the
                // status line at the row's start; one span over both.)
                let cut = cuts.iter().flatten().filter(|&&(r, ..)| r == i).fold(None, |acc, &(_, a, b)| match acc {
                    None => Some((a, b)),
                    Some((x, y)) => Some((a.min(x), b.max(y))),
                });
                let cut_key =
                    cut.map_or((0, 0), |(a, b)| (a.min(u16::MAX as usize) as u16, b.min(u16::MAX as usize) as u16));
                let rk = Some((
                    row.id(),
                    row.seq(),
                    cursor_col.map_or(u16::MAX, |c| c.min(u16::MAX as usize - 1) as u16),
                    cut_key,
                ));
                if cache.key != rk {
                    if opts.ligatures {
                        shape_row(&mut self.scratch, row, vis_cols, fonts, cursor_col, cut);
                    } else {
                        self.scratch.shaped.clear();
                    }
                    build_row(cache, row, cols, vis_cols, &ctx, fonts, m, pad.left as i32, &self.scratch.shaped);
                    cache.key = rk;
                    self.stats.rows_rebuilt += 1;
                } else {
                    self.stats.rows_cached += 1;
                }
                let y = (pad.top + i as u32 * m.height) as i16;
                self.row_starts.push((self.glyphs.len(), self.deco.len()));
                self.bg.extend(cache.bg.iter().map(|b| {
                    let mut b = *b;
                    b.row = i as u16;
                    if i + 1 == lines {
                        b.flags |= BgInstance::EXTEND_DOWN;
                    } else {
                        b.flags &= !BgInstance::EXTEND_DOWN;
                    }
                    b
                }));
                self.glyphs.extend(cache.glyphs.iter().map(|g| {
                    let mut g = *g;
                    g.pos[1] = g.pos[1].wrapping_add(y);
                    g
                }));
                self.deco.extend(cache.deco.iter().map(|d| {
                    let mut d = *d;
                    d.pos[1] = d.pos[1].wrapping_add(y);
                    d
                }));
            }
            // Where the rows' own glyphs and decorations end: what the
            // overlays add after is not the last row's (`clear_cells` for a
            // preedit there cut link underlines of other rows).
            self.row_starts.push((self.glyphs.len(), self.deco.len()));
            self.overlays(term, fonts, overlays, &ctx, m, vis_cols, vis_lines);
            if fonts.generation() == generation || attempt == 1 {
                break;
            }
            // The atlas was cleared while building: slots used earlier in this
            // frame are stale. Rebuild everything once, into the atlas just
            // emptied and without emptying it again: if this screen alone
            // does not fit, the atlas grows as far as that needs (`Fonts`'
            // `store_in`), and a glyph that still does not fit is left out
            // (clearing again would leave stale slots in this frame and
            // make every later one rebuild). Not grown here: every clear
            // happens during some build, mostly for glyphs long scrolled
            // away, and growing at each took the atlas to four times its
            // limit for good.
            fonts.set_evict(false);
        }
        fonts.set_evict(true);
        self.stats.glyphs = self.glyphs.len() as u32;

        self.new_pages.clear();
        for (k, (atlas, base)) in
            [(fonts.atlas(), 0), (fonts.color_atlas(), patter_font::COLOR_PAGE_BASE)].into_iter().enumerate()
        {
            while self.pages_announced[k] < atlas.pages() {
                self.new_pages.push((base + self.pages_announced[k] as u8, atlas.format(), atlas.page_size()));
                self.pages_announced[k] += 1;
            }
        }
        self.updates = fonts.take_atlas_updates();

        Frame {
            viewport,
            cell: m,
            padding: self.opts.padding,
            clear: rgba(default_bg),
            cols: cols as u16,
            rows: lines as u16,
            bg: &self.bg,
            glyphs: &self.glyphs,
            decorations: &self.deco,
            new_pages: &self.new_pages,
            atlas_updates: &self.updates,
            font_gamma: self.opts.font_gamma,
            ui: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn overlays(
        &mut self,
        term: &Terminal,
        fonts: &mut Fonts,
        ov: &Overlays<'_>,
        ctx: &Ctx<'_>,
        m: CellMetrics,
        cols: usize,
        lines: usize,
    ) {
        let span_bg = |s: &Span, color: Rgb, out: &mut Vec<BgInstance>| {
            let (c0, c1) = (s.col0 as usize, (s.col1 as usize).min(cols));
            if (s.row as usize) < lines && c0 < c1 {
                let mut flags = 0;
                if c1 == cols {
                    flags |= BgInstance::EXTEND_RIGHT;
                }
                if s.row as usize + 1 == lines {
                    flags |= BgInstance::EXTEND_DOWN;
                }
                out.push(BgInstance { col: c0 as u16, row: s.row, span: (c1 - c0) as u16, flags, color: rgba(color) });
            }
        };
        for s in ov.selection {
            span_bg(s, self.opts.selection_bg, &mut self.bg);
        }
        for s in ov.search {
            span_bg(s, self.opts.search_bg, &mut self.bg);
        }
        if let Some(s) = &ov.search_current {
            span_bg(s, self.opts.search_current_bg, &mut self.bg);
        }
        let pad = self.opts.padding;
        // The status line first: what it covers gets no underline and no cursor.
        let covered = ov.status.and_then(|s| self.status(term, fonts, s, ctx, m, cols, lines));
        let under_status = |row: usize, col: usize| covered.is_some_and(|(r, end)| r == row && col < end);
        for s in ov.link {
            let (mut c0, c1) = (s.col0 as usize, (s.col1 as usize).min(cols));
            if let Some((r, end)) = covered
                && r == s.row as usize
            {
                c0 = c0.max(end);
            }
            if (s.row as usize) < lines && c0 < c1 {
                let x = pad.left as i32 + c0 as i32 * m.width as i32;
                let y = pad.top as i32 + s.row as i32 * m.height as i32 + m.underline_y as i32;
                let w = ((c1 - c0) as u32 * m.width) as u16;
                push_deco(&mut self.deco, x, y, w, m.underline_thickness as u16, ctx.default_fg, RectInstance::SOLID);
            }
        }
        if let Some(text) = ov.preedit.filter(|t| !t.is_empty())
            && self.preedit(term, fonts, text, ctx, m, cols, lines)
        {
            return;
        }

        // The cursor.
        let c = term.cursor();
        if !c.visible || !self.opts.cursor_on {
            return;
        }
        let drow = c.row + term.display_offset();
        if drow >= lines {
            return;
        }
        if c.col >= cols || under_status(drow, c.col) {
            return; // outside the viewport, or under the status line
        }
        let row = term.screen().row(c.row);
        let mut col = c.col;
        if row.cell(col).is_spacer() && col > 0 {
            col -= 1;
        }
        let cell = row.cell(col);
        let span = if cell.is_wide() { 2 } else { 1 };
        let colors = ctx.colors(&cell);
        let text = colors.bg.unwrap_or(ctx.default_bg);
        let beside = !(self.opts.focused && c.shape == CursorShape::Block);
        let cursor = match ctx.palette.cursor {
            Some(set) => set,
            // A block fills the cell and its character takes the cell's
            // background: the text color always shows. Beside the text it
            // must stand out from the background itself.
            None if beside => standing_out(
                colors.fg,
                text,
                [ctx.default_fg, ctx.default_bg, Rgb::new(255, 255, 255), Rgb::new(0, 0, 0)],
            ),
            None => colors.fg,
        };
        let pad = self.opts.padding;
        let (x, y) = ((pad.left + col as u32 * m.width) as i16, (pad.top + drow as u32 * m.height) as i16);
        let w = (m.width * span).min(u16::MAX as u32) as u16;
        let h = m.height.min(u16::MAX as u32) as u16;
        // Thick enough to see, but never more than the cell.
        let t = (m.underline_thickness.max(2) as u16).min(h).min(w);
        // The bar a touch wider than that, a third more and at least a
        // pixel (Steve: 2 pixels "would be OK", a touch wider better):
        // 3 where the underline is 2.
        let bar = (t + (t / 3).max(1)).min(w);
        let rect = |x: i16, y: i16, w: u16, h: u16| RectInstance {
            pos: [x, y],
            size: [w, h],
            color: rgba(cursor),
            style: RectInstance::SOLID,
            _pad: [0; 3],
        };
        match (c.shape, self.opts.focused) {
            (CursorShape::Block, true) => {
                self.bg.push(BgInstance {
                    col: col as u16,
                    row: drow as u16,
                    span: span as u16,
                    flags: 0,
                    color: rgba(cursor),
                });
                // The character under the cursor, in the cell's background,
                // instead of (not over) the row's copy: drawn over it, the
                // edges kept some of the text color when the cursor color
                // differs from it.
                self.clear_cells(drow, x as i32, x as i32 + w as i32, false);
                if !colors.hidden
                    && let Some(slot) = glyph(fonts, row, &cell, span as u8)
                {
                    self.glyphs.push(GlyphInstance {
                        pos: [x.saturating_add(slot.left), y.saturating_add(slot.top)],
                        size: [slot.w, slot.h],
                        uv: [slot.x, slot.y],
                        color: rgba(text),
                        page: slot.page,
                        kind: kind(&slot),
                        _pad: [0; 2],
                    });
                }
            }
            (CursorShape::Block, false) => {
                // Hollow when unfocused.
                self.deco.push(rect(x, y, w, 1));
                self.deco.push(rect(x, y.saturating_add(h as i16 - 1), w, 1));
                self.deco.push(rect(x, y, 1, h));
                self.deco.push(rect(x.saturating_add(w as i16 - 1), y, 1, h));
            }
            (CursorShape::Underline, _) => self.deco.push(rect(x, y.saturating_add((h - t) as i16), w, t)),
            (CursorShape::Bar, _) => self.deco.push(rect(x, y, bar, h)),
        }
    }
}

impl FrameBuilder {
    /// Blanks pixel columns `[x0, x1)` of display row `drow`: its glyphs whose
    /// middle lies there are emptied, and (with `decorations`) its
    /// decorations are cut around them. For overlays drawn in place of the
    /// row's content.
    fn clear_cells(&mut self, drow: usize, x0: i32, x1: i32, decorations: bool) {
        let Some(&(g0, d0)) = self.row_starts.get(drow) else { return };
        let (g1, d1) = self.row_starts.get(drow + 1).copied().unwrap_or((self.glyphs.len(), self.deco.len()));
        let (g1, d1) = (g1.min(self.glyphs.len()), d1.min(self.deco.len()));
        for g in &mut self.glyphs[g0..g1] {
            let mid = g.pos[0] as i32 + g.size[0] as i32 / 2;
            if (x0..x1).contains(&mid) {
                g.size = [0, 0];
            }
        }
        if !decorations {
            return;
        }
        let mut right_parts = Vec::new();
        for d in &mut self.deco[d0..d1] {
            let (dx0, dx1) = (d.pos[0] as i32, d.pos[0] as i32 + d.size[0] as i32);
            if dx1 <= x0 || dx0 >= x1 {
                continue;
            }
            if dx1 > x1 {
                // The part right of the area, phase kept (patterns use the
                // absolute x).
                let mut r = *d;
                r.pos[0] = x1 as i16;
                r.size[0] = (dx1 - x1) as u16;
                right_parts.push(r);
            }
            d.size[0] = (x0 - dx0).max(0) as u16;
        }
        self.deco.extend(right_parts);
    }

    /// Draws input method text at the cursor (see [`Overlays::preedit`]).
    /// False if the cursor is not on screen (the text is not drawn).
    #[allow(clippy::too_many_arguments)]
    fn preedit(
        &mut self,
        term: &Terminal,
        fonts: &mut Fonts,
        text: &str,
        ctx: &Ctx<'_>,
        m: CellMetrics,
        cols: usize,
        lines: usize,
    ) -> bool {
        let Some(PreeditLayout { clusters, total, drow, col0 }) = preedit_layout(term, text, cols, lines) else {
            return false;
        };
        let pad = self.opts.padding;
        let y = (pad.top + drow as u32 * m.height) as i16;
        // The row's own text and decorations under it go: the composition
        // replaces them (a background alone let them show through).
        let x0 = (pad.left + col0 as u32 * m.width) as i32;
        self.clear_cells(drow, x0, x0 + (total as u32 * m.width) as i32, true);
        let mut flags = 0;
        if col0 + total == cols {
            flags |= BgInstance::EXTEND_RIGHT;
        }
        if drow + 1 == lines {
            flags |= BgInstance::EXTEND_DOWN;
        }
        self.bg.push(BgInstance {
            col: col0 as u16,
            row: drow as u16,
            span: total as u16,
            flags,
            color: rgba(ctx.default_bg),
        });
        self.push_text(fonts, &clusters, col0, drow, ctx.default_fg, m);
        let t = m.underline_thickness.max(1);
        self.deco.push(RectInstance {
            pos: [(pad.left + col0 as u32 * m.width) as i16, y.saturating_add(m.underline_y.min(m.height - t) as i16)],
            size: [(total as u32 * m.width).min(u16::MAX as u32) as u16, t as u16],
            color: rgba(ctx.default_fg),
            style: RectInstance::SOLID,
            _pad: [0; 3],
        });
        true
    }
}

impl FrameBuilder {
    /// The glyphs of `clusters` (each with its width in cells) from column
    /// `col0` of display row `drow`, in `color`, regular style.
    fn push_text(
        &mut self,
        fonts: &mut Fonts,
        clusters: &[(&str, usize)],
        col0: usize,
        drow: usize,
        color: Rgb,
        m: CellMetrics,
    ) {
        let pad = self.opts.padding;
        let y = (pad.top + drow as u32 * m.height) as i16;
        let mut col = col0;
        for &(cl, w) in clusters {
            let mut chars = cl.chars();
            let slot = match (chars.next(), chars.next()) {
                (Some(ch), None) => fonts.glyph_char(ch, Style::Regular, w as u8),
                _ => fonts.glyph_cluster(cl, Style::Regular, w as u8),
            };
            if let Some(slot) = slot {
                let x = (pad.left + col as u32 * m.width) as i16;
                self.glyphs.push(GlyphInstance {
                    pos: [x.saturating_add(slot.left), y.saturating_add(slot.top)],
                    size: [slot.w, slot.h],
                    uv: [slot.x, slot.y],
                    color: rgba(color),
                    page: slot.page,
                    kind: kind(&slot),
                    _pad: [0; 2],
                });
            }
            col += w;
        }
    }

    /// Draws the status line (see [`StatusLine`]). Returns its row and the
    /// column where it ends, or `None` if nothing was drawn.
    #[allow(clippy::too_many_arguments)]
    fn status(
        &mut self,
        term: &Terminal,
        fonts: &mut Fonts,
        status: StatusLine<'_>,
        ctx: &Ctx<'_>,
        m: CellMetrics,
        cols: usize,
        lines: usize,
    ) -> Option<(usize, usize)> {
        let StatusLayout { clusters, margin, drow, end } = status_layout(term, status, cols, lines)?;
        let pad = self.opts.padding;
        let x0 = pad.left as i32;
        self.clear_cells(drow, x0, x0 + (end as u32 * m.width) as i32, true);
        let mut flags = 0;
        if end == cols {
            flags |= BgInstance::EXTEND_RIGHT;
        }
        if drow + 1 == lines {
            flags |= BgInstance::EXTEND_DOWN;
        }
        self.bg.push(BgInstance { col: 0, row: drow as u16, span: end as u16, flags, color: rgba(ctx.default_fg) });
        self.push_text(fonts, &clusters, margin, drow, ctx.default_bg, m);
        Some((drow, end))
    }
}

/// Where the status line goes and what it draws.
struct StatusLayout<'t> {
    /// Its grapheme clusters with their widths.
    clusters: Vec<(&'t str, usize)>,
    /// The blank cells before its text.
    margin: usize,
    drow: usize,
    /// The column where it ends (it starts at 0).
    end: usize,
}

/// The status line's layout (see [`StatusLine`]), or `None` if nothing is
/// drawn.
fn status_layout<'t>(term: &Terminal, status: StatusLine<'t>, cols: usize, lines: usize) -> Option<StatusLayout<'t>> {
    // A blank cell on each side, where the row has room for them.
    let margin = if cols >= 4 { 1 } else { 0 };
    let room = cols.checked_sub(2 * margin).filter(|r| *r > 0 && lines > 0)?;
    let ambiguous = term.ambiguous_wide();
    let (mut clusters, mut total, cut) = clusters_that_fit(status.text, room, ambiguous);
    if cut {
        // Room for the mark that says there is more.
        while total + 1 > room {
            let Some((_, w)) = clusters.pop() else { break };
            total -= w;
        }
        clusters.push(("…", 1));
        total += 1;
    }
    if total == 0 {
        return None;
    }
    let drow = if status.top { 0 } else { lines - 1 };
    let mut end = total + 2 * margin;
    // Not through the middle of a wide character: its second half goes too.
    if end < cols && term.display_row(drow).cell(end).is_spacer() {
        end += 1;
    }
    Some(StatusLayout { clusters, margin, drow, end })
}

/// Where composed text goes and what it draws.
struct PreeditLayout<'t> {
    clusters: Vec<(&'t str, usize)>,
    /// Its width in cells.
    total: usize,
    drow: usize,
    /// Its first column: the cursor's, or left of it where it would not fit.
    col0: usize,
}

/// The layout of input method text at the cursor (see
/// [`Overlays::preedit`]), or `None` if it is not drawn (the cursor is off
/// screen, or not one character fits).
fn preedit_layout<'t>(term: &Terminal, text: &'t str, cols: usize, lines: usize) -> Option<PreeditLayout<'t>> {
    let c = term.cursor();
    let drow = c.row + term.display_offset();
    if drow >= lines || c.col >= cols || cols == 0 {
        return None;
    }
    // Grapheme clusters and their widths, as many as fit in a row.
    let (clusters, total, _) = clusters_that_fit(text, cols, term.ambiguous_wide());
    if total == 0 {
        return None; // not even one character fits: the cursor stays
    }
    let col0 = c.col.min(cols - total);
    Some(PreeditLayout { clusters, total, drow, col0 })
}

/// The grapheme clusters of `text` with their widths in cells (1 or 2), as
/// many as fit in `max` cells; their total width; and whether text was
/// left over.
fn clusters_that_fit(text: &str, max: usize, ambiguous_wide: bool) -> (Vec<(&str, usize)>, usize, bool) {
    let mut clusters: Vec<(&str, usize)> = Vec::new();
    let mut seg = patter_unicode::GraphemeSegmenter::new();
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if seg.feed(ch) && i > 0 {
            clusters.push((&text[start..i], 0));
            start = i;
        }
    }
    if start < text.len() {
        clusters.push((&text[start..], 0));
    }
    let mut total = 0;
    let mut fit = 0;
    for cl in &mut clusters {
        let wide =
            cl.0.contains('\u{FE0F}') || cl.0.chars().any(|ch| patter_unicode::width(ch).cells(ambiguous_wide) == 2);
        cl.1 = if wide { 2 } else { 1 };
        if total + cl.1 > max {
            break;
        }
        total += cl.1;
        fit += 1;
    }
    let cut = fit < clusters.len();
    clusters.truncate(fit);
    (clusters, total, cut)
}

/// A color glyph is drawn as it is; a coverage glyph tinted.
fn kind(slot: &patter_font::GlyphSlot) -> u8 {
    if slot.color { GlyphInstance::COLOR } else { GlyphInstance::MASK }
}

fn style_of(cell: &Cell) -> Style {
    Style::from_flags(cell.attrs.has(Attrs::BOLD), cell.attrs.has(Attrs::ITALIC))
}

fn glyph(fonts: &mut Fonts, row: Row<'_>, cell: &Cell, span: u8) -> Option<patter_font::GlyphSlot> {
    match row.text_of(cell.ch) {
        CellText::Empty => None,
        CellText::Char(c) => fonts.glyph_char(c, style_of(cell), span),
        CellText::Cluster(s) => fonts.glyph_cluster(s, style_of(cell), span),
    }
}

/// The character a cell draws if it may take part in ligatures (one cell
/// wide, one code point, the style's own face), with its style.
fn ligature_cell(fonts: &mut Fonts, row: Row<'_>, cell: &Cell) -> Option<(char, Style)> {
    if cell.is_wide() || cell.is_spacer() || cell.attrs.has(Attrs::HIDDEN) {
        return None;
    }
    let CellText::Char(c) = row.text_of(cell.ch) else { return None };
    let style = style_of(cell);
    fonts.ligature_char(c, style).then_some((c, style))
}

/// Fills `sc.shaped` with what each cell of the row draws under the font's
/// ligatures: words (runs of cells that take part, of one style) shaped
/// one at a time, a space on either side seen as context. The word under
/// the cursor is drawn plain, so what is being typed stays readable, and
/// so is a word an overlay covers part of (`cut`, columns `[a, b)`): the
/// overlay empties the glyphs under it, and a ligature is one glyph over
/// all its cells.
fn shape_row(
    sc: &mut Scratch,
    row: Row<'_>,
    vis_cols: usize,
    fonts: &mut Fonts,
    cursor: Option<usize>,
    cut: Option<(usize, usize)>,
) {
    sc.shaped.clear();
    sc.shaped.resize(vis_cols, Shaped::Same);
    let cells = row.cells();
    let cell_at = |col: usize| cells.get(col).copied().unwrap_or(Cell::DEFAULT);
    let is_space = |col: usize| matches!(row.text_of(cell_at(col).ch), CellText::Char(' ') | CellText::Empty);
    let mut col = 0;
    while col < vis_cols {
        let Some((c, style)) = ligature_cell(fonts, row, &cell_at(col)) else {
            col += 1;
            continue;
        };
        let start = col;
        sc.word.clear();
        sc.word.push(c);
        col += 1;
        while col < vis_cols {
            match ligature_cell(fonts, row, &cell_at(col)) {
                Some((c, s)) if s == style => sc.word.push(c),
                _ => break,
            }
            col += 1;
        }
        if cursor.is_some_and(|k| (start..col).contains(&k)) || sc.word.len() < 2 {
            continue;
        }
        if cut.is_some_and(|(a, b)| start < b && a < col) {
            continue;
        }
        let before = start > 0 && is_space(start - 1);
        let after = col < vis_cols && is_space(col);
        if fonts.ligatures(&sc.word, style, before, after, &mut sc.word_shaped) {
            sc.shaped[start..col].copy_from_slice(&sc.word_shaped);
        }
    }
}

/// Builds one row's instances, with y relative to the row's top. `shaped`:
/// what each cell draws under ligatures (empty: none).
#[allow(clippy::too_many_arguments)]
fn build_row(
    cache: &mut RowCache,
    row: Row<'_>,
    cols: usize,
    vis_cols: usize,
    ctx: &Ctx<'_>,
    fonts: &mut Fonts,
    m: CellMetrics,
    x0: i32,
    shaped: &[Shaped],
) {
    cache.bg.clear();
    cache.glyphs.clear();
    cache.deco.clear();
    let (cw, ch) = (m.width as i32, m.height as i32);
    // Background run: (first column, end column, color).
    let mut run: Option<(usize, usize, Rgb)> = None;
    let mut last: Option<(Cell, Colors)> = None;
    let flush_bg = |run: &mut Option<(usize, usize, Rgb)>, out: &mut Vec<BgInstance>| {
        if let Some((c0, c1, color)) = run.take() {
            let flags = if c1 >= cols { BgInstance::EXTEND_RIGHT } else { 0 };
            out.push(BgInstance { col: c0 as u16, row: 0, span: (c1 - c0) as u16, flags, color: rgba(color) });
        }
    };
    let cells = row.cells();
    for col in 0..vis_cols {
        let cell = cells.get(col).copied().unwrap_or(Cell::DEFAULT);
        if cell.is_spacer() {
            continue;
        }
        // A wide character in the last column (a scrollback row written
        // before the terminal got narrower) is drawn in one cell.
        let span = if cell.is_wide() && col + 2 <= cols { 2 } else { 1 };
        // Most cells share their neighbour's colors.
        let colors = match last {
            Some((l, c)) if l.fg == cell.fg && l.bg == cell.bg && l.attrs == cell.attrs => c,
            _ => {
                let c = ctx.colors(&cell);
                last = Some((cell, c));
                c
            }
        };
        match colors.bg {
            Some(bg) => match &mut run {
                Some((_, end, color)) if *end == col && *color == bg => *end = (col + span).min(cols),
                _ => {
                    flush_bg(&mut run, &mut cache.bg);
                    run = Some((col, (col + span).min(cols), bg));
                }
            },
            None => flush_bg(&mut run, &mut cache.bg),
        }
        if colors.hidden {
            continue;
        }
        let x = x0 + col as i32 * cw;
        let slot = match shaped.get(col) {
            Some(Shaped::Glyph(g)) => fonts.glyph_id(*g, style_of(&cell)),
            Some(Shaped::Nothing) => None,
            _ if cell.ch.is_empty() => None,
            _ => glyph(fonts, row, &cell, span as u8),
        };
        if let Some(slot) = slot {
            cache.glyphs.push(GlyphInstance {
                pos: [(x + slot.left as i32) as i16, slot.top],
                size: [slot.w, slot.h],
                uv: [slot.x, slot.y],
                color: rgba(colors.fg),
                page: slot.page,
                kind: kind(&slot),
                _pad: [0; 2],
            });
        }
        // Decorations, merged with the previous cell's when they continue.
        let a = cell.attrs;
        let w = (cw * span as i32) as u16;
        let ul = a.underline();
        if ul != UnderlineStyle::None {
            let color = row
                .extra(&cell)
                .map(|e| e.underline_color)
                .filter(|c| !c.is_default())
                .and_then(|c| ctx.resolve(c, true))
                .unwrap_or(colors.fg);
            let t = m.underline_thickness as i32;
            let (style, h) = match ul {
                UnderlineStyle::Double => (RectInstance::DOUBLE, 3 * t),
                UnderlineStyle::Curly => (RectInstance::CURLY, 3 * t.max(1)),
                UnderlineStyle::Dotted => (RectInstance::DOTTED, t),
                UnderlineStyle::Dashed => (RectInstance::DASHED, t),
                _ => (RectInstance::SOLID, t),
            };
            let y = (m.underline_y as i32).min(ch - h).max(0);
            push_deco(&mut cache.deco, x, y, w, h as u16, color, style);
        }
        if a.has(Attrs::STRIKE) {
            push_deco(
                &mut cache.deco,
                x,
                m.strike_y as i32,
                w,
                m.strike_thickness as u16,
                colors.fg,
                RectInstance::SOLID,
            );
        }
        if a.has(Attrs::OVERLINE) {
            push_deco(&mut cache.deco, x, 0, w, m.underline_thickness as u16, colors.fg, RectInstance::SOLID);
        }
    }
    flush_bg(&mut run, &mut cache.bg);
}

fn push_deco(out: &mut Vec<RectInstance>, x: i32, y: i32, w: u16, h: u16, color: Rgb, style: u8) {
    let color = rgba(color);
    // Continue the previous rectangle if it ends where this one starts.
    for d in out.iter_mut().rev().take(3) {
        if d.style == style
            && d.color == color
            && d.pos[1] as i32 == y
            && d.size[1] == h
            && d.pos[0] as i32 + d.size[0] as i32 == x
        {
            d.size[0] = d.size[0].saturating_add(w);
            return;
        }
    }
    out.push(RectInstance { pos: [x as i16, y as i16], size: [w, h], color, style, _pad: [0; 3] });
}
