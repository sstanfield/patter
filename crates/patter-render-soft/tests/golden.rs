//! Golden images (`PLAN.md` 13.3): terminal screens rendered by the frame
//! builder and the software renderer with the test fonts, compared with
//! `tests/golden/*.png`. `BLESS=1` rewrites them; look at every changed image.

use std::path::PathBuf;

use patter_font::{FontConfig, FontData, Fonts};
use patter_render::{FrameBuilder, FrameOptions, Insets, Overlays, Size, Span, render};
use patter_render_soft::SoftRenderer;
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

fn font(name: &str) -> FontData {
    FontData::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts").join(name)).unwrap()
}

#[derive(Clone, Copy)]
enum Faces {
    /// Regular and bold files, the CJK fallback.
    Normal,
    /// Only the regular file: bold and italic are synthesized.
    RegularOnly,
}

fn fonts(faces: Faces, px: f32) -> Fonts {
    let mut cfg = FontConfig::new(font("DejaVuSansMono.ttf"), px);
    if let Faces::Normal = faces {
        cfg.bold = Some(font("DejaVuSansMono-Bold.ttf"));
    }
    cfg.fallback.push(font("PatterTestCJK.ttf"));
    Fonts::new(cfg)
}

struct Scene<'a> {
    input: &'a [u8],
    cols: u16,
    rows: u16,
    faces: Faces,
    px: f32,
    opts: FrameOptions,
    overlays: Overlays<'a>,
}

impl<'a> Scene<'a> {
    fn new(input: &'a [u8], cols: u16, rows: u16) -> Scene<'a> {
        let opts = FrameOptions { padding: Insets::all(4), cursor_on: false, ..FrameOptions::default() };
        Scene { input, cols, rows, faces: Faces::Normal, px: 16.0, opts, overlays: Overlays::default() }
    }
}

fn render_scene(s: &Scene<'_>) -> (Size, Vec<u8>) {
    let mut term = Terminal::new(GridSize::new(s.cols, s.rows), TermOptions::default());
    term.advance(s.input, &mut NoHost);
    let mut fonts = fonts(s.faces, s.px);
    let m = fonts.metrics();
    let p = s.opts.padding;
    let viewport = Size::new(p.left + p.right + s.cols as u32 * m.width, p.top + p.bottom + s.rows as u32 * m.height);
    let mut builder = FrameBuilder::new(s.opts);
    let mut r = SoftRenderer::new();
    let frame = builder.build(&term, &mut fonts, viewport, &s.overlays);
    render(&frame, &mut r);
    (r.size(), r.pixels().to_vec())
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden")
}

fn write_png(path: &std::path::Path, size: Size, rgba: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size.w, size.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

fn read_png(path: &std::path::Path) -> Option<(Size, Vec<u8>)> {
    let dec = png::Decoder::new(std::fs::File::open(path).ok()?);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    Some((Size::new(info.width, info.height), buf))
}

fn check(name: &str, scene: &Scene<'_>) {
    let (size, pixels) = render_scene(scene);
    let path = golden_dir().join(format!("{name}.png"));
    if std::env::var_os("BLESS").is_some() {
        write_png(&path, size, &pixels);
        return;
    }
    let Some((want_size, want)) = read_png(&path) else {
        panic!("{} missing (BLESS=1 to create it, then look at it)", path.display());
    };
    if want_size != size || want != pixels {
        let actual = std::env::temp_dir().join(format!("patter-golden-{name}.png"));
        write_png(&actual, size, &pixels);
        panic!("{name} differs from {}; this run's image is {}", path.display(), actual.display());
    }
}

const SAMPLE: &str = "The quick brown fox jumps; 0O 1lI |{}[]()";

#[test]
fn ascii_in_four_styles() {
    let text = format!("{SAMPLE}\r\n\x1b[1m{SAMPLE}\x1b[m\r\n\x1b[3m{SAMPLE}\x1b[m\r\n\x1b[1;3m{SAMPLE}\x1b[m");
    check("ascii_styles", &Scene::new(text.as_bytes(), 42, 4));
}

#[test]
fn synthetic_bold_and_oblique() {
    let text = format!("{SAMPLE}\r\n\x1b[1m{SAMPLE}\x1b[m\r\n\x1b[3m{SAMPLE}\x1b[m\r\n\x1b[1;3m{SAMPLE}\x1b[m");
    let mut s = Scene::new(text.as_bytes(), 42, 4);
    s.faces = Faces::RegularOnly;
    check("synthetic_styles", &s);
}

#[test]
fn underlines() {
    let text = "\x1b[4mSingle\x1b[24m \x1b[4:2mDouble\x1b[24m \x1b[4:3mCurly\x1b[24m \x1b[4:4mDotted\x1b[24m \x1b[4:5mDashed\x1b[m\r\n\
                \x1b[4;58;5;9mred line\x1b[m \x1b[4:3;58:2::0:200:255mcyan curl\x1b[m \x1b[31;4mfg color\x1b[m \x1b[4:2mdouble 中文\x1b[m\r\n\
                \x1b[9mstrike\x1b[29m \x1b[53moverline\x1b[55m \x1b[9;53;4mall three\x1b[m gy_pq";
    check("underlines", &Scene::new(text.as_bytes(), 44, 3));
}

#[test]
fn box_drawing_and_blocks() {
    let mut text = String::new();
    for (i, cp) in (0x2500..=0x259Fu32).enumerate() {
        if i > 0 && i % 32 == 0 {
            text.push_str("\r\n");
        }
        text.push(char::from_u32(cp).unwrap());
    }
    text.push_str("\r\n\r\n┌──┬──┐ ╔══╦══╗ ╭──╮ ┏━━┓ ▗▄▖ ░▒▓█\r\n│ab│cd│ ║ab║cd║ │  │ ┃  ┃ ▐█▌ ╱╲╳\r\n├──┼──┤ ╠══╬══╣ ╰──╯ ┗━━┛ ▝▀▘ ┄┈╌\r\n└──┴──┘ ╚══╩══╝ ╒═╤═╕ ╓─╥─╖ ┍━┑");
    check("box_drawing", &Scene::new(text.as_bytes(), 40, 11));
}

/// Every procedural character on its own, large, for review by eye.
#[test]
fn box_drawing_spaced() {
    let mut text = String::new();
    for (i, cp) in (0x2500..=0x259Fu32).chain(0xE0B0..=0xE0B3).enumerate() {
        if i > 0 && i % 16 == 0 {
            text.push_str("\r\n\r\n");
        }
        text.push(char::from_u32(cp).unwrap());
        text.push(' ');
    }
    let mut s = Scene::new(text.as_bytes(), 32, 21);
    s.px = 24.0;
    check("box_drawing_spaced", &s);
}

#[test]
fn braille() {
    let mut text = String::new();
    for (i, cp) in (0x2800..=0x28FFu32).enumerate() {
        if i > 0 && i % 32 == 0 {
            text.push_str("\r\n");
        }
        text.push(char::from_u32(cp).unwrap());
    }
    check("braille", &Scene::new(text.as_bytes(), 32, 8));
}

#[test]
fn powerline() {
    let text = "\x1b[97;44m main \x1b[34;42m\u{E0B0}\x1b[30m src/lib.rs \x1b[32;49m\u{E0B0}\x1b[m \u{E0B1} \u{E0B3} \x1b[35m\u{E0B2}\x1b[97;45m 12:34 \x1b[m";
    check("powerline", &Scene::new(text.as_bytes(), 40, 1));
}

#[test]
fn wide_cjk_and_missing_glyphs() {
    let text =
        "ab中文cd|\r\n日本語 漢字 你好世界\r\n한국어 (not in the test fonts)\r\n\x1b[1m中文\x1b[3m字符\x1b[m 、。";
    check("wide_cjk", &Scene::new(text.as_bytes(), 30, 4));
}

#[test]
fn combining_marks() {
    let text = "e\u{301} a\u{308} n\u{303} c\u{327} o\u{302}\u{323} x\u{332}y\u{332} A\u{30a} |\r\n\x1b[1mé ä ñ\x1b[m \x1b[3mé ä ñ\x1b[m";
    check("combining", &Scene::new(text.as_bytes(), 26, 2));
}

fn cursor_scene(seq: &[u8], focused: bool) -> Scene<'_> {
    let mut s = Scene::new(seq, 12, 2);
    s.opts.cursor_on = true;
    s.opts.focused = focused;
    s
}

#[test]
fn cursor_shapes() {
    check("cursor_block", &cursor_scene(b"prompt$ ls\x1b[1;9H", true));
    check("cursor_block_unfocused", &cursor_scene(b"prompt$ ls\x1b[1;9H", false));
    check("cursor_underline", &cursor_scene(b"prompt$ ls\x1b[4 q\x1b[1;9H", true));
    check("cursor_bar", &cursor_scene(b"prompt$ ls\x1b[6 q\x1b[1;9H", true));
    check("cursor_on_wide", &cursor_scene("ab中文\x1b[1;5H".as_bytes(), true));
}

#[test]
fn selection_and_search() {
    let text = b"The quick brown fox jumps\r\nover the lazy dog. The end.";
    let mut s = Scene::new(text, 27, 2);
    let selection = [Span { row: 0, col0: 4, col1: 27 }, Span { row: 1, col0: 0, col1: 8 }];
    s.overlays.selection = &selection;
    check("selection", &s);
    let mut s = Scene::new(text, 27, 2);
    let search = [Span { row: 0, col0: 0, col1: 3 }, Span { row: 1, col0: 19, col1: 22 }];
    s.overlays.search = &search;
    s.overlays.search_current = Some(Span { row: 1, col0: 5, col1: 8 });
    check("search", &s);
}

#[test]
fn colors_inverse_dim_hidden() {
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
    check("colors", &Scene::new(text.as_bytes(), 44, 4));
}

#[test]
fn reverse_video() {
    check("reverse_video", &Scene::new(b"\x1b[?5hreverse video\r\n\x1b[31mred\x1b[m \x1b[7minverse\x1b[m", 16, 2));
}
