//! The glyph atlas keeps to its limit of pages across frames.

use std::path::PathBuf;

use patter_font::{FontConfig, FontData, Fonts};
use patter_render::{FrameBuilder, FrameOptions, Overlays, Size};
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

fn font() -> FontData {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    FontData::load(dir.join("DejaVuSansMono.ttf")).unwrap()
}

/// The atlas has a limit of pages (`FontConfig::atlas_max_pages`: "pages
/// before the cache is cleared and rebuilt"; four in patter). It may grow
/// past it when *one screen* needs more glyphs than it holds (the M5
/// review's fix 19). But a clear is only ever noticed in the middle of a
/// build, so the builder took *every* clear for such a screen and doubled
/// the limit: an atlas that fills up over time (the ordinary case: glyphs
/// of text long scrolled away) went to 8 and then 16 pages for good, four
/// times the memory the limit promises (16 MiB of coverage and up to 64 MiB
/// of color pages at 1024², and as much again on the GPU).
///
/// Here every screen shows eight characters, which fit a page many times
/// over; only the history fills the page.
#[test]
fn an_atlas_filled_by_history_is_emptied_not_grown() {
    let mut cfg = FontConfig::new(font(), 16.0);
    cfg.atlas_page_size = 64;
    cfg.atlas_max_pages = 1;
    let mut f = Fonts::new(cfg);
    let mut t = Terminal::new(GridSize::new(8, 1), TermOptions::default());
    let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..Default::default() });
    let chars: Vec<char> = ('!'..='~').chain('À'..='ÿ').chain('Ā'..='ſ').collect();
    for screen in chars.chunks(8) {
        let text: String = screen.iter().collect();
        t.advance(format!("\x1b[H\x1b[2K{text}").as_bytes(), &mut NoHost);
        let frame = b.build(&t, &mut f, Size::new(400, 100), &Overlays::default());
        assert_eq!(frame.glyphs.len(), screen.len(), "every character of {text:?} is drawn");
    }
    assert!(f.evictions() >= 2, "the test needs the page to fill up more than once: {}", f.evictions());
    assert_eq!(
        (f.atlas_max_pages(), f.atlas().pages()),
        (1, 1),
        "no screen needed more than one page, yet the atlas grew past its limit ({} evictions)",
        f.evictions()
    );
}
