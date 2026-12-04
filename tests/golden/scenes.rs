// The golden scenes (`PLAN.md` 13.3), shared by `patter-render-soft`'s golden
// test (which compares the software renderer with `tests/golden/*.png`) and
// the GPU checks (`check.rs` next to this file: each GPU backend against the
// software renderer). Included with `include!`; needs `patter-vt`,
// `patter-font` (std) and `patter-render`.

#[allow(unused_imports)]
use patter_font::{FontConfig, FontData, Fonts};
#[allow(unused_imports)]
use patter_render::{
    FrameBuilder, FrameOptions, Insets, Overlays, Renderer, Size, Span, StatusLine, UiBatch, UiBitmapOp, UiFrame,
    UiQuad, render,
};
#[allow(unused_imports)]
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

fn test_font(name: &str) -> FontData {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    FontData::load(dir.join(name)).unwrap()
}

#[derive(Clone, Copy)]
enum Faces {
    /// Regular and bold files, the CJK fallback.
    Normal,
    /// Only the regular file: bold and italic are synthesized.
    RegularOnly,
    /// Regular and bold, with a CJK fallback of PostScript (CFF) outlines.
    CffFallback,
    /// Normal, plus a color emoji font (a file in `tests/fonts`).
    Emoji(&'static str),
    /// Every test font: the Unicode test page.
    Page,
    /// The regular file only, with 64-pixel atlas pages: one screen's
    /// glyphs spread over several pages.
    SmallPages,
    /// Fira Code, regular and bold (`fonts/` at the top of the tree): a
    /// font with ligatures for code.
    Ligatures,
}

fn test_fonts(faces: Faces, px: f32) -> Fonts {
    if let Faces::Ligatures = faces {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/FiraCode");
        let mut cfg = FontConfig::new(FontData::load(dir.join("FiraCode-Regular.ttf")).unwrap(), px);
        cfg.bold = Some(FontData::load(dir.join("FiraCode-Bold.ttf")).unwrap());
        return Fonts::new(cfg);
    }
    let mut cfg = FontConfig::new(test_font("DejaVuSansMono.ttf"), px);
    if let Faces::Normal | Faces::CffFallback | Faces::Emoji(_) | Faces::Page = faces {
        cfg.bold = Some(test_font("DejaVuSansMono-Bold.ttf"));
    }
    let cjk = if let Faces::CffFallback = faces { "TFTestCJK.otf" } else { "PatterTestCJK.ttf" };
    cfg.fallback.push(test_font(cjk).into());
    if let Faces::Emoji(name) = faces {
        cfg.fallback.push(test_font(name).into());
    }
    if let Faces::SmallPages = faces {
        cfg.atlas_page_size = 64;
        cfg.atlas_max_pages = 32;
    }
    if let Faces::Page = faces {
        for name in [
            "TFTestCJK.otf",
            "PatterTestDevanagari.ttf",
            "PatterTestSymbols.ttf",
            "PatterTestEmojiSeq.ttf",
            "TFTestEmojiCBDT.ttf",
        ] {
            cfg.fallback.push(test_font(name).into());
        }
    }
    Fonts::new(cfg)
}

struct Scene {
    name: &'static str,
    input: Vec<u8>,
    cols: u16,
    rows: u16,
    faces: Faces,
    px: f32,
    opts: FrameOptions,
    selection: Vec<Span>,
    search: Vec<Span>,
    search_current: Option<Span>,
    preedit: Option<&'static str>,
    /// A hovered link's cells (underlined).
    link: Vec<Span>,
    /// The status line (where the hovered link leads).
    status: Option<StatusLine<'static>>,
    /// UI quads drawn over the frame (Turbo Ferret's popups).
    ui: Option<fn() -> UiFrame>,
}

impl Scene {
    fn new(name: &'static str, input: impl Into<Vec<u8>>, cols: u16, rows: u16) -> Scene {
        let opts = FrameOptions { padding: Insets::all(4), cursor_on: false, ..FrameOptions::default() };
        Scene {
            name,
            input: input.into(),
            cols,
            rows,
            faces: Faces::Normal,
            px: 16.0,
            opts,
            selection: Vec::new(),
            search: Vec::new(),
            search_current: None,
            preedit: None,
            link: Vec::new(),
            status: None,
            ui: None,
        }
    }

    fn cursor(name: &'static str, input: &str, focused: bool) -> Scene {
        let mut s = Scene::new(name, input, 12, 2);
        s.opts.cursor_on = true;
        s.opts.focused = focused;
        s
    }

    /// Builds the frame and hands it to `r`; returns the viewport size.
    fn render_with(&self, r: &mut dyn Renderer) -> Size {
        let mut term = Terminal::new(GridSize::new(self.cols, self.rows), TermOptions::default());
        term.advance(&self.input, &mut NoHost);
        let mut fonts = test_fonts(self.faces, self.px);
        let m = fonts.metrics();
        let p = self.opts.padding;
        let viewport =
            Size::new(p.left + p.right + self.cols as u32 * m.width, p.top + p.bottom + self.rows as u32 * m.height);
        let overlays = Overlays {
            selection: &self.selection,
            search: &self.search,
            search_current: self.search_current,
            preedit: self.preedit,
            link: &self.link,
            status: self.status,
        };
        let ui = self.ui.map(|make| make());
        let mut builder = FrameBuilder::new(self.opts);
        let mut frame = builder.build(&term, &mut fonts, viewport, &overlays);
        frame.ui = ui.as_ref();
        render(&frame, r);
        viewport
    }
}

const SAMPLE: &str = "The quick brown fox jumps; 0O 1lI |{}[]()";

fn scenes() -> Vec<Scene> {
    let mut v = Vec::new();
    let styles = format!("{SAMPLE}\r\n\x1b[1m{SAMPLE}\x1b[m\r\n\x1b[3m{SAMPLE}\x1b[m\r\n\x1b[1;3m{SAMPLE}\x1b[m");
    v.push(Scene::new("ascii_styles", styles.as_bytes(), 42, 4));
    let mut s = Scene::new("synthetic_styles", styles.as_bytes(), 42, 4);
    s.faces = Faces::RegularOnly;
    v.push(s);
    // Coverage through a gamma curve (heavier text); light on dark and dark on light.
    let mut s = Scene::new("font_gamma", format!("{SAMPLE}\r\n\x1b[30;47m{SAMPLE}\x1b[m"), 42, 2);
    s.opts.font_gamma = 1.8;
    v.push(s);

    let text = "\x1b[4mSingle\x1b[24m \x1b[4:2mDouble\x1b[24m \x1b[4:3mCurly\x1b[24m \x1b[4:4mDotted\x1b[24m \x1b[4:5mDashed\x1b[m\r\n\
                \x1b[4;58;5;9mred line\x1b[m \x1b[4:3;58:2::0:200:255mcyan curl\x1b[m \x1b[31;4mfg color\x1b[m \x1b[4:2mdouble 中文\x1b[m\r\n\
                \x1b[9mstrike\x1b[29m \x1b[53moverline\x1b[55m \x1b[9;53;4mall three\x1b[m gy_pq";
    v.push(Scene::new("underlines", text, 44, 3));

    let mut text = String::new();
    for (i, cp) in (0x2500..=0x259Fu32).enumerate() {
        if i > 0 && i % 32 == 0 {
            text.push_str("\r\n");
        }
        text.push(char::from_u32(cp).unwrap());
    }
    text.push_str("\r\n\r\n┌──┬──┐ ╔══╦══╗ ╭──╮ ┏━━┓ ▗▄▖ ░▒▓█\r\n│ab│cd│ ║ab║cd║ │  │ ┃  ┃ ▐█▌ ╱╲╳\r\n├──┼──┤ ╠══╬══╣ ╰──╯ ┗━━┛ ▝▀▘ ┄┈╌\r\n└──┴──┘ ╚══╩══╝ ╒═╤═╕ ╓─╥─╖ ┍━┑");
    v.push(Scene::new("box_drawing", text, 40, 11));

    // Every procedural character on its own, large, for review by eye.
    let mut text = String::new();
    for (i, cp) in (0x2500..=0x259Fu32).chain(0xE0B0..=0xE0B3).enumerate() {
        if i > 0 && i % 16 == 0 {
            text.push_str("\r\n\r\n");
        }
        text.push(char::from_u32(cp).unwrap());
        text.push(' ');
    }
    let mut s = Scene::new("box_drawing_spaced", text, 32, 21);
    s.px = 24.0;
    v.push(s);

    let mut text = String::new();
    for (i, cp) in (0x2800..=0x28FFu32).enumerate() {
        if i > 0 && i % 32 == 0 {
            text.push_str("\r\n");
        }
        text.push(char::from_u32(cp).unwrap());
    }
    v.push(Scene::new("braille", text, 32, 8));

    let text = "\x1b[97;44m main \x1b[34;42m\u{E0B0}\x1b[30m src/lib.rs \x1b[32;49m\u{E0B0}\x1b[m \u{E0B1} \u{E0B3} \x1b[35m\u{E0B2}\x1b[97;45m 12:34 \x1b[m";
    v.push(Scene::new("powerline", text, 40, 1));

    let text = "ab中文cd|\r\n日本語 漢字 你好世界\r\n한국어 (not in the test fonts)\r\n\x1b[1m中文\x1b[3m字符\x1b[m 、。";
    v.push(Scene::new("wide_cjk", text, 30, 4));
    // Color emoji from each kind of color font (M7): on default and colored
    // backgrounds, inverse, bold italic (not synthesized), next to text; the
    // heart in its default text presentation, with VS15, and with VS16.
    let text = "\u{1F600} \u{2764}\u{FE0F} \u{1F44D} \u{1F980}|ab\r\n\u{2764} \u{2764}\u{FE0E} \x1b[44m\u{1F600}\x1b[m \x1b[7m\u{1F980}\x1b[m \x1b[1;3m\u{1F44D}\x1b[m \x1b[31m\u{2764}\x1b[m";
    for (name, font) in
        [("emoji_cbdt", "TFTestEmojiCBDT.ttf"), ("emoji_sbix", "TFTestEmojiSbix.ttf"), ("emoji_colr", "TFTestEmojiCOLR.ttf")]
    {
        let mut s = Scene::new(name, text, 20, 2);
        s.faces = Faces::Emoji(font);
        s.px = 24.0;
        v.push(s);
    }

    // Emoji sequences (M7) from a GSUB font: flags, keycap, skin tone, ZWJ
    // sequences, a tag flag. First in the default width mode, then in mode
    // 2027: both make each sequence one cluster of two cells (D-76; the
    // default mode used to split them where wcwidth adds up past two).
    let seqs = "\u{1F1FA}\u{1F1F8} \u{1F1EF}\u{1F1F5} 1\u{FE0F}\u{20E3} \u{1F44D}\u{1F3FD} \u{1F468}\u{200D}\u{2695}\u{FE0F} \u{2764}\u{FE0F}\u{200D}\u{1F525} \u{1F3F3}\u{FE0F}\u{200D}\u{1F308} \u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}|";
    let text = format!("{seqs}\r\n\x1b[?2027h{seqs}");
    let mut s = Scene::new("emoji_sequences", text, 34, 2);
    s.faces = Faces::Emoji("PatterTestEmojiSeq.ttf");
    s.px = 24.0;
    v.push(s);

    // Glyphs over several atlas pages, overlapping (synthesized oblique
    // overhangs), each in another color, the second row the first backwards
    // (its neighbours come from pages in decreasing order): every backend
    // must draw them in frame order (review 2026-12-01: GL drew page by page).
    let chars: Vec<char> = ('A'..='Z').chain('a'..='z').chain('0'..='9').collect();
    let mut text = String::new();
    for (i, ch) in chars.iter().chain(chars.iter().rev()).enumerate() {
        text.push_str(&format!("\x1b[1;3;3{}m{ch}", 1 + i % 6));
    }
    let mut s = Scene::new("glyph_order_pages", text, 62, 2);
    s.faces = Faces::SmallPages;
    s.px = 24.0;
    v.push(s);

    // A link under the pointer with the link modifier held (M9): underlined
    // in the foreground color, across a soft wrap, over colored text.
    let mut s = Scene::new("link_hover", "see \x1b[33mhttps://example.com/a\x1b[m/b now", 20, 2);
    s.link = vec![Span { row: 0, col0: 4, col1: 20 }, Span { row: 1, col0: 0, col1: 7 }];
    v.push(s);

    // The status line (D-81): where the hovered link leads, over the bottom
    // row in inverse colors, replacing what was there (colored text, the
    // cursor); and over the top row, too long for it (cut with `…`), over
    // a wide character that is cut in half by its end and over the link's
    // own underline.
    let text = "an \x1b]8;;https://evil.example/login\x1b\\innocent link\x1b]8;;\x1b\\ here\r\n\r\n\x1b[32mgreen text below\x1b[m";
    let mut s = Scene::new("link_status", text, 28, 3);
    s.opts.cursor_on = true;
    s.opts.focused = true;
    s.link = vec![Span { row: 0, col0: 3, col1: 16 }];
    s.status = Some(StatusLine { text: "https://evil.example/login", top: false });
    v.push(s);
    let text = "\x1b[1;23H中\x1b[1;1H\x1b[44mlink that fills the row\x1b[m\r\nrow two";
    let mut s = Scene::new("link_status_cut", text, 24, 2);
    s.link = vec![Span { row: 0, col0: 0, col1: 23 }];
    s.status = Some(StatusLine { text: "https://example.com/a/very/long/path/日本語/index.html", top: true });
    v.push(s);
    let mut s = Scene::new("link_status_short", "ab\r\ncd中文 after", 14, 2);
    s.status = Some(StatusLine { text: "x.y", top: false });
    v.push(s);

    // M7 acceptance: the Unicode test page (`tests/unicode/test-page.txt`),
    // in the default width mode and in mode 2027.
    let page = include_str!("../unicode/test-page.txt").replace('\n', "\r\n");
    for (name, prefix) in [("unicode_page", ""), ("unicode_page_2027", "\x1b[?2027h")] {
        let mut s = Scene::new(name, format!("{prefix}{}", page.trim_end()), 44, 10);
        s.faces = Faces::Page;
        v.push(s);
    }

    // The same kind of text from a CFF (.otf) fallback: cubic outlines,
    // kana and Hangul (the CFF test font has them), bold synthesized.
    let text = "ab中文cd|\r\n日本語 漢字 你好世界\r\nあいう アイウ 한국\r\n\x1b[1m中文\x1b[3m字符\x1b[m 、。";
    let mut s = Scene::new("cff_cjk", text, 30, 4);
    s.faces = Faces::CffFallback;
    v.push(s);

    let text = "e\u{301} a\u{308} n\u{303} c\u{327} o\u{302}\u{323} x\u{332}y\u{332} A\u{30a} |\r\n\x1b[1mé ä ñ\x1b[m \x1b[3mé ä ñ\x1b[m";
    v.push(Scene::new("combining", text, 26, 2));

    v.push(Scene::cursor("cursor_block", "prompt$ ls\x1b[1;9H", true));
    v.push(Scene::cursor("cursor_block_unfocused", "prompt$ ls\x1b[1;9H", false));
    v.push(Scene::cursor("cursor_underline", "prompt$ ls\x1b[4 q\x1b[1;9H", true));
    v.push(Scene::cursor("cursor_bar", "prompt$ ls\x1b[6 q\x1b[1;9H", true));
    // A bar on a whitespace mark a shade from its background (solarized's
    // `set list`): drawn in the default text color, not the mark's.
    v.push(Scene::cursor(
        "cursor_bar_on_dim",
        "\x1b[38;2;7;54;66;48;2;0;43;54m·¬  \x1b[38;2;131;148;150mok\x1b[6 q\x1b[1;2H",
        true,
    ));
    v.push(Scene::cursor("cursor_on_wide", "ab中文\x1b[1;5H", true));
    // Ligatures for code (D-149), in Fira Code: arrows, comparisons, a
    // comment's start, bold, colours changing inside a ligature; on the
    // last row the word under the cursor (a bar on the `>`) is plain and
    // the same word after it is not.
    let mut s = Scene::new(
        "ligatures",
        "a -> b => c != d === e\r\n<= >= <!-- --> www ||\r\n\x1b[1mx->y\x1b[m \x1b[31m!\x1b[32m=\x1b[m\r\nf->g f->g\x1b[6 q\x1b[4;3H",
        24,
        4,
    );
    s.faces = Faces::Ligatures;
    s.opts.ligatures = true;
    s.opts.cursor_on = true;
    v.push(s);
    // Input method text at the cursor, underlined, in place of the cursor
    // (a dead key's accent, a CJK composition); near the right edge it
    // shifts left to fit, over the text there.
    let mut s = Scene::cursor("preedit", "$ ab\x1b[1;5H", true);
    s.preedit = Some("é中x");
    v.push(s);
    let mut s = Scene::cursor("preedit_at_edge", "hello wor", true);
    s.preedit = Some("中文");
    v.push(s);

    let text = "The quick brown fox jumps\r\nover the lazy dog. The end.";
    let mut s = Scene::new("selection", text, 27, 2);
    s.selection = vec![Span { row: 0, col0: 4, col1: 27 }, Span { row: 1, col0: 0, col1: 8 }];
    v.push(s);
    let mut s = Scene::new("search", text, 27, 2);
    s.search = vec![Span { row: 0, col0: 0, col1: 3 }, Span { row: 1, col0: 19, col1: 22 }];
    s.search_current = Some(Span { row: 1, col0: 5, col1: 8 });
    v.push(s);

    let mut text = String::new();
    for i in 0..16 {
        text.push_str(&format!("\x1b[48;5;{i}m  "));
    }
    text.push_str("\x1b[m\r\n");
    for i in 0..16 {
        text.push_str(&format!("\x1b[38;5;{i}m{i:X} "));
    }
    text.push_str("\x1b[m\r\n\x1b[7minverse\x1b[m \x1b[2mdim\x1b[m \x1b[8mhidden\x1b[m \x1b[38;2;255;128;0mrgb\x1b[m \x1b[2;7mdim inverse\x1b[m");
    text.push_str("\r\n\x1b[38;5;196;48;5;21m fg+bg \x1b[m \x1b[5mblink\x1b[m");
    v.push(Scene::new("colors", text, 44, 4));

    // The UI layer: a translucent solid fill, a bitmap with alpha drawn 1:1,
    // scaled up, mirrored and scaled down, a tinted copy, and a clipped quad.
    let mut s = Scene::new("ui_quads", "terminal text under the UI", 28, 3);
    s.ui = Some(ui_test_frame);
    v.push(s);

    v.push(Scene::new("reverse_video", "\x1b[?5hreverse video\r\n\x1b[31mred\x1b[m \x1b[7minverse\x1b[m", 16, 2));
    v
}

/// A 4×4 bitmap (premultiplied: color channels never above alpha) and quads
/// using it every way the UI does.
fn ui_test_frame() -> UiFrame {
    let mut data = Vec::new();
    for y in 0..4u8 {
        for x in 0..4u8 {
            let a = 60 + 60 * x;
            data.extend_from_slice(&[a / (1 + y), a / 2, a.saturating_sub(40 * y), a]);
        }
    }
    let q = |dst: [i16; 4], src: [i16; 4], clip: [i16; 4], color: [u8; 4]| UiQuad { dst, src, clip, color };
    let all = [0, 0, 1000, 1000];
    let quads = vec![
        q([2, 2, 120, 30], [0, 0, 1, 1], all, [10, 40, 90, 128]),
        q([130, 4, 4, 4], [0, 0, 4, 4], all, [255; 4]),
        q([140, 4, 12, 12], [0, 0, 4, 4], all, [255; 4]),
        q([160, 4, 12, 12], [4, 0, -4, 4], all, [255; 4]),
        q([180, 4, 3, 3], [0, 0, 4, 4], all, [255; 4]),
        q([190, 4, 16, 16], [0, 0, 4, 4], all, [255, 128, 64, 200]),
        q([210, 4, 40, 40], [0, 0, 4, 4], [215, 10, 240, 30], [255; 4]),
    ];
    UiFrame {
        ops: vec![UiBitmapOp::Create { id: 1, w: 4, h: 4, data }],
        batches: vec![
            UiBatch { bitmap: UiFrame::WHITE, first: 0, count: 1 },
            UiBatch { bitmap: 1, first: 1, count: 6 },
        ],
        quads,
    }
}
