//! No allocation in steady state when building frames (M8 allocation audit):
//! output scrolls, a frame is built after each line, glyphs are all cached.
//! A counting global allocator needs `unsafe`, so this lives with the tools,
//! in its own test binary (the counter is global).

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use patter_font::{FontConfig, FontData, Fonts};
use patter_render::{FrameBuilder, FrameOptions, Overlays, Size};
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards to the system allocator unchanged; only counts calls.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[test]
fn steady_state_frames_do_not_allocate() {
    let fonts_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    let mut cfg = FontConfig::new(FontData::load(fonts_dir.join("DejaVuSansMono.ttf")).unwrap(), 14.0);
    cfg.bold = Some(FontData::load(fonts_dir.join("DejaVuSansMono-Bold.ttf")).unwrap());
    let mut fonts = Fonts::new(cfg);
    let (cols, rows) = (120u16, 40u16);
    let opts = TermOptions { scrollback_lines: 300, ..Default::default() };
    let mut term = Terminal::new(GridSize::new(cols, rows), opts);
    let m = fonts.metrics();
    let viewport = Size::new(cols as u32 * m.width, rows as u32 * m.height);
    let mut b = FrameBuilder::new(FrameOptions::default());
    let ov = Overlays::default();
    let lines: Vec<Vec<u8>> = (0..64)
        .map(|i| {
            // Clusters too: combining marks, a flag, a keycap.
            format!(
                "\x1b[3{}m{i:>5} text \x1b[1mbold\x1b[m 中文 e\u{301} \u{1F1FA}\u{1F1F8} 1\u{FE0F}\u{20E3} \x1b[4munder\x1b[m words\r\n",
                i % 8
            )
                .into_bytes()
        })
        .collect();
    let mut step = |n: usize| {
        let line = &lines[n % lines.len()];
        term.advance(line, &mut NoHost);
        let f = b.build(&term, &mut fonts, viewport, &ov);
        assert!(!f.glyphs.is_empty());
        let _ = fonts.take_atlas_updates();
    };
    // Warm up: scrollback full (rows recycled), glyphs rasterized, buffers grown.
    for n in 0..2000 {
        step(n);
    }
    let before = ALLOCS.load(Ordering::Relaxed);
    for n in 2000..4000 {
        step(n);
    }
    let allocs = ALLOCS.load(Ordering::Relaxed) - before;
    assert_eq!(allocs, 0, "{allocs} allocations in 2,000 scroll-and-frame steps");
}
