//! Golden images (`PLAN.md` 13.3): terminal screens rendered by the frame
//! builder and the software renderer with the test fonts, compared with
//! `tests/golden/*.png`. `BLESS=1` rewrites them; look at every changed image.
//! The scenes are in `tests/golden/scenes.rs`, shared with the GPU check
//! (`patter-render-miniquad`'s `check` example).

use std::path::PathBuf;

use patter_render_soft::SoftRenderer;

include!("../../../tests/golden/scenes.rs");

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

fn check(name: &str) {
    let scene = scenes().into_iter().find(|s| s.name == name).unwrap();
    let mut r = SoftRenderer::new();
    scene.render_with(&mut r);
    let (size, pixels) = (r.size(), r.pixels());
    let path = golden_dir().join(format!("{name}.png"));
    if std::env::var_os("BLESS").is_some() {
        write_png(&path, size, pixels);
        return;
    }
    let Some((want_size, want)) = read_png(&path) else {
        panic!("{} missing (BLESS=1 to create it, then look at it)", path.display());
    };
    if want_size != size || want != pixels {
        let actual = std::env::temp_dir().join(format!("patter-golden-{name}.png"));
        write_png(&actual, size, pixels);
        panic!("{name} differs from {}; this run's image is {}", path.display(), actual.display());
    }
}

/// Every scene has a test below and every image a scene.
#[test]
fn every_scene_is_tested_and_has_an_image() {
    let names: Vec<_> = scenes().iter().map(|s| s.name).collect();
    let src = include_str!("golden.rs");
    for n in &names {
        assert!(src.contains(&format!("check(\"{n}\")")), "scene {n} has no test");
    }
    for e in std::fs::read_dir(golden_dir()).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "png") {
            let stem = p.file_stem().unwrap().to_str().unwrap().to_string();
            assert!(names.contains(&stem.as_str()), "{} has no scene", p.display());
        }
    }
}

#[test]
fn ascii_in_four_styles() {
    check("ascii_styles");
}

#[test]
fn synthetic_bold_and_oblique() {
    check("synthetic_styles");
}

#[test]
fn font_gamma() {
    check("font_gamma");
}

#[test]
fn underlines() {
    check("underlines");
}

#[test]
fn box_drawing_and_blocks() {
    check("box_drawing");
    check("box_drawing_spaced");
}

#[test]
fn braille() {
    check("braille");
}

#[test]
fn powerline() {
    check("powerline");
}

#[test]
fn wide_cjk_and_missing_glyphs() {
    check("wide_cjk");
}

/// Color emoji (M7) from sbix, CBDT and COLR fonts.
#[test]
fn color_emoji() {
    check("emoji_cbdt");
    check("emoji_sbix");
    check("emoji_colr");
}

/// Emoji sequences (flags, keycaps, skin tones, ZWJ, tags) in both width
/// modes.
#[test]
fn emoji_sequences() {
    check("emoji_sequences");
}

/// A hovered link, underlined (M9).
#[test]
fn link_hover() {
    check("link_hover");
}

#[test]
fn link_status() {
    check("link_status");
    check("link_status_cut");
    check("link_status_short");
}

/// Glyphs spread over several atlas pages, drawn in frame order.
#[test]
fn glyph_order_over_pages() {
    check("glyph_order_pages");
}

/// M7 acceptance: the Unicode test page, both width modes.
#[test]
fn unicode_test_page() {
    check("unicode_page");
    check("unicode_page_2027");
}

/// A fallback font with PostScript (CFF) outlines (`.otf`), cubic curves.
#[test]
fn cjk_from_a_cff_font() {
    check("cff_cjk");
}

#[test]
fn combining_marks() {
    check("combining");
}

#[test]
fn cursor_shapes() {
    check("cursor_block");
    check("cursor_block_unfocused");
    check("cursor_underline");
    check("cursor_bar");
    check("cursor_bar_on_dim");
    check("cursor_on_wide");
}

#[test]
fn ligatures() {
    check("ligatures");
}

#[test]
fn ui_layer() {
    check("ui_quads");
}

#[test]
fn input_method_text() {
    check("preedit");
    check("preedit_at_edge");
}

#[test]
fn selection_and_search() {
    check("selection");
    check("search");
}

#[test]
fn colors_inverse_dim_hidden() {
    check("colors");
}

#[test]
fn reverse_video() {
    check("reverse_video");
}
