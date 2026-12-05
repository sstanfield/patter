//! Memory a program's output cannot grow without bound (D-141): the OSC 8
//! links a terminal holds, and what a reflow of one very long line takes
//! beside the rows themselves.
//!
//! A global allocator that tracks the bytes live and their peak needs
//! `unsafe`, which `patter-vt` forbids, so this test lives with the tools.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

struct Tracking;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grew(n: usize) {
    let now = LIVE.fetch_add(n, Ordering::Relaxed) + n;
    PEAK.fetch_max(now, Ordering::Relaxed);
}

// SAFETY: forwards to the system allocator unchanged; only counts bytes.
unsafe impl GlobalAlloc for Tracking {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grew(layout.size());
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // Counted as both at once, as a moving realloc holds both.
        grew(new_size);
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Tracking = Tracking;

const MB: usize = 1 << 20;

/// What `f` adds to the peak over what was live before it, in bytes.
fn peak_during(f: impl FnOnce()) -> usize {
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    f();
    PEAK.load(Ordering::Relaxed) - before
}

/// The counters are global: one test at a time.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn links_take_at_most_their_budget() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // OSC 8: every cell its own link of 4 KiB. They were all kept (48 MB
    // here, and without end in a longer stream); now the links alive take
    // at most the budget (32 MiB), and the text past it is plain.
    let mut t = Terminal::new(GridSize::new(300, 24), TermOptions { scrollback_lines: 20_000, ..Default::default() });
    let link = |i: usize| format!("\x1b]8;;https://example.com/{i}/{}\x07a", "x".repeat(4000));
    let mut flood = String::new();
    for i in 0..12_000 {
        flood.push_str(&link(i));
    }
    flood.push_str("\x1b]8;;\x07");
    let before = LIVE.load(Ordering::Relaxed);
    t.advance(flood.as_bytes(), &mut NoHost);
    let held = LIVE.load(Ordering::Relaxed) - before;
    assert!(held < 40 * MB, "the links take {} MB", held / MB);
    // The cell at the cursor's place in the numbering of `line_count`.
    let at_cursor = |t: &Terminal| {
        let c = t.cursor();
        let abs = t.line_count() - 24 + c.row;
        patter_vt::links::link_at(t, abs, c.col).map(|l| l.uri)
    };
    let first = patter_vt::links::link_at(&t, 0, 0).map(|l| l.uri);
    assert!(first.is_some_and(|u| u.starts_with("https://example.com/0/")), "the first cell is linked");
    // (12,000 cells end a row: the cursor is on the last, its wrap pending.)
    assert_eq!(at_cursor(&t), None, "the links past the budget are text");
    // Gone with their rows, links are made again (once a quarter of the
    // budget has been refused since the last count).
    t.clear_scrollback();
    t.advance(b"\x1b[2J\x1b[H", &mut NoHost);
    let mut more = String::new();
    for i in 0..2_200 {
        more.push_str(&link(i));
    }
    more.push_str("\x1b]8;;\x07");
    t.advance(more.as_bytes(), &mut NoHost);
    t.advance(b"\x08", &mut NoHost);
    let uri = at_cursor(&t);
    assert!(uri.as_ref().is_some_and(|u| u.starts_with("https://example.com/2199/")), "links are made again: {uri:?}");
}

#[test]
fn a_reflow_reads_a_long_line_as_it_goes() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());

    // Reflow of a line as long as the scrollback (6 million cells, 96 MB
    // of rows): it copied every cell first (24 bytes each), and built the
    // new rows beside the old (+240 MB); now it reads and gives back as it
    // goes.
    let (cols, rows) = (300, 20_000);
    let mut t = Terminal::new(GridSize::new(cols, 24), TermOptions { scrollback_lines: rows, ..Default::default() });
    t.advance(&vec![b'x'; cols as usize * rows], &mut NoHost);
    let added = peak_during(|| t.resize(GridSize::new(cols - 1, 24)));
    assert!(added < 24 * MB, "the reflow took +{} MB", added / MB);
    assert_eq!(t.cursor().col, (cols as usize * rows) % (cols as usize - 1));
}

/// Review 2026-12-04: with `font_ligatures` on, `Fonts` keeps every word it
/// shaped (D-149), up to 16,384 of them, each with its key (the word, up
/// to 512 characters) and, when a ligature changed it, a `Shaped` per
/// character (4 bytes each). Output decides what the words are: minified
/// JavaScript or a log in a 300-column window (the size `bench_frame`
/// measures) is a stream of distinct words of 300 characters with `=>` or
/// `->` in them. Here 16,384 such words: some 25 MB held for good (42 MB
/// at 512 characters), beside an atlas of 16 MiB at most.
#[test]
fn the_ligature_word_cache_holds_a_bounded_amount() {
    use patter_font::{FontConfig, FontData, Fonts, Style};
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/FiraCode/FiraCode-Regular.ttf");
    let mut fonts = Fonts::new(FontConfig::new(FontData::load(path).unwrap(), 16.0));
    let mut out = Vec::new();
    // A word first, so the shaper's own tables are read before counting.
    assert!(fonts.ligatures(&['-', '>'], Style::Regular, false, false, &mut out));
    let before = LIVE.load(Ordering::Relaxed);
    for i in 0..16_000 {
        let word: Vec<char> = format!("f{i:06}=>x").chars().chain(std::iter::repeat_n('a', 290)).collect();
        assert!(fonts.ligatures(&word, Style::Regular, true, true, &mut out));
    }
    let held = LIVE.load(Ordering::Relaxed).saturating_sub(before);
    assert!(held < 8 * MB, "the ligature cache holds {} MB", held / MB);
}

#[test]
fn a_search_over_one_long_line_takes_little_beside_it() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // One line wrapped over 10,000 rows of 300 (no newline), "ab" over
    // and over: 1.5 million matches. A search read the line whole into a
    // character and a position per cell (some 30 bytes each: 85 MB) and
    // kept every match (48 MB); it matches as it reads now, and keeps a
    // line's newest `limit`.
    let mut t = Terminal::new(GridSize::new(300, 24), TermOptions { scrollback_lines: 10_000, ..Default::default() });
    t.advance("ab".repeat(150 * 10_020).as_bytes(), &mut NoHost);
    let mut found = Vec::new();
    let peak = peak_during(|| found = patter_vt::search::find_all(&t, "ab", 1000));
    assert_eq!(found.len(), 1000);
    let last = found.last().unwrap();
    assert_eq!((last.end.0, last.end.1), (t.line_count() - 1, 300), "the newest match ends the line");
    assert!(peak < 2 * MB, "the search took {} KB", peak / 1024);
}
