//! No allocation per byte or per cell in steady state (`PLAN.md` 3.8).
//!
//! A counting global allocator needs `unsafe`, which `patter-vt` forbids, so
//! this test lives with the tools.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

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

fn corpus() -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..20_000u32 {
        // Plain text, SGR colors (indexed, RGB, underline color), wide characters,
        // a combining mark, cursor motion, erase, and a scroll region.
        out.extend_from_slice(format!("line {i} plain text that is fairly ordinary\r\n").as_bytes());
        out.extend_from_slice(
            format!("\x1b[1;38;5;{}m{i}\x1b[m \x1b[38;2;1;2;3mrgb\x1b[4;58;5;1m ul \x1b[m", i % 256).as_bytes(),
        );
        out.extend_from_slice("中文 e\u{301} \x1b[K\r\n".as_bytes());
        if i % 50 == 0 {
            out.extend_from_slice(b"\x1b[2;10r\x1b[5;1H\x1b[2L\x1b[r\x1b[24;1H");
        }
    }
    out
}

// One test function: the counter is global, parallel tests would disturb it.
#[test]
fn steady_state_output_does_not_allocate() {
    // Plain and colored text, wide characters: no allocation at all.
    let mut data = Vec::new();
    for i in 0..20_000u32 {
        data.extend_from_slice(format!("\x1b[3{}m{i} text \x1b[1mbold\x1b[m 中文\r\n", i % 8).as_bytes());
    }
    let mut t = Terminal::new(GridSize::new(80, 24), TermOptions { scrollback_lines: 500, ..Default::default() });
    t.advance(&data, &mut NoHost);
    let before = ALLOCS.load(Ordering::Relaxed);
    t.advance(&data, &mut NoHost);
    assert_eq!(ALLOCS.load(Ordering::Relaxed) - before, 0, "plain and colored text");

    // Everything else: only a multi-code-point cluster allocates (its string).
    let data = corpus();
    let opts = TermOptions { scrollback_lines: 1000, ..Default::default() };
    let mut t = Terminal::new(GridSize::new(80, 24), opts);
    for _ in 0..2 {
        t.advance(&data, &mut NoHost);
    }
    let before = ALLOCS.load(Ordering::Relaxed);
    for chunk in data.chunks(4096) {
        t.advance(chunk, &mut NoHost);
    }
    let allocs = ALLOCS.load(Ordering::Relaxed) - before;
    let clusters = 20_000;
    assert!(allocs <= clusters + 10, "{allocs} allocations for {} bytes", data.len());
}
