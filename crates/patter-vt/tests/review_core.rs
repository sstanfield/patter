//! Findings of the review of the core after D-127 (rows in chunks) to
//! D-147: each test fails on the code as it was reviewed.

mod common;

use common::*;
use patter_vt::TermOptions;
use patter_vt::input::decode::{Decoder, Input};

/// Cells in one chunk of the store (`store.rs`'s `CHUNK`).
const CHUNK: usize = 16 * 1024;

/// Output that fills the newest chunk with nothing that lives: rows 1 and 2
/// take turns being written in the last column, each time away from the
/// head (so it moves there with room for the whole width) and then cut
/// back to 79 cells at the head (`EL` in the last column). Every move
/// leaves 79 dead cells behind; some 210 moves fill a chunk. About 2.6 KB.
fn filler() -> Vec<u8> {
    b"\x1b[1;80Hx\x1b[K\x1b[2;80Hx\x1b[K".repeat(110)
}

/// A chunk is freed only when every row in it is gone, and nothing ever
/// moves a scrollback row out of a chunk that is otherwise dead (`unpin`
/// looks at the visible rows only). So one row of one cell can keep a
/// whole chunk (16,384 cells, 256 KiB) alive for as long as it stays in
/// the scrollback: output that fills a chunk with dead cells and then
/// scrolls one row into the scrollback, over and over, makes every
/// scrollback row hold its own chunk.
///
/// Here 200 rows of scrollback, 80 columns: the rows hold at most
/// (200 + 24) × 80 = 17,920 cells, and the store should take that plus a
/// few chunks (the newest two and a free one). It takes 200 chunks
/// instead, 3.3 million cells (52 MB) from 1 MB of output; at the default
/// 10,000 rows it is 2.6 GB from 26 MB of output, per terminal (pitter
/// holds one per pane). D-127 and D-141 say what output can make the core
/// hold is bounded by what the rows hold.
#[test]
fn a_scrollback_row_does_not_keep_a_whole_chunk_alive() {
    let (cols, lines, sb) = (80, 24, 200);
    let mut t = term_with(cols as u16, lines as u16, TermOptions { scrollback_lines: sb, ..Default::default() });
    let mut rec = Rec::default();
    let mut out = filler();
    // One row into the scrollback (the screen's top one) and a short row
    // at the bottom.
    out.extend_from_slice(b"\x1b[24;1H\nZ");
    for _ in 0..2 * sb {
        t.advance(&out, &mut rec);
    }
    assert_eq!(t.screen().scrollback().len(), sb);
    t.check_rows().unwrap();
    let held = t.stored_cells();
    let bound = (sb + lines) * cols + 4 * CHUNK;
    assert!(held.cells <= bound, "{held:?}: more than {bound} cells for {} rows of {cols}", sb + lines);
}

/// The same on a screen that does not scroll: `unpin` runs only when the
/// screen scrolls, so each visible row can keep a chunk of its own alive.
/// On the alternate screen, 24 rows of 80 should take about two
/// screenfuls (D-127's test `the_alternate_screen_reuses_its_rows`: its
/// first chunk, 3,840 cells); 22 rows written once each between fillers
/// hold 22 chunks, 360,448 cells (5.6 MB), from 60 KB of output. (Bounded
/// by the rows on screen, so less than the scrollback's case: pitter with
/// 50 panes of 50 rows could be made to hold 640 MB.)
#[test]
fn rows_on_a_screen_that_does_not_scroll_do_not_each_keep_a_chunk() {
    let mut t = term(80, 24);
    let mut rec = Rec::default();
    t.advance(b"\x1b[?1049h", &mut rec);
    let filler = filler();
    for row in 3..=24 {
        t.advance(&filler, &mut rec);
        // Row `row` is written once, at the head of the newest chunk.
        t.advance(format!("\x1b[{row};80Hx").as_bytes(), &mut rec);
    }
    t.check_rows().unwrap();
    let held = t.stored_cells();
    assert!(held.cells <= 4 * CHUNK, "{held:?}: more than {} cells for 24 rows of 80", 4 * CHUNK);
}

/// The input decoder (pitter's, of the outer terminal's input) drops a
/// control sequence longer than 256 bytes whole, its tail included when a
/// read cuts it (`skipping`): "what follows up to its final byte is not
/// typing". With an ESC before it (Alt and a sequence, `ESC ESC [`) the
/// sequence is decoded by an inner decoder whose `skipping` is thrown
/// away (only its `paste` is carried over), so the tail that the next read
/// brings is typed into the pane: here `;`, `2` and `A`. Without the ESC
/// in front nothing is typed (checked first).
#[test]
fn an_over_long_sequence_after_esc_is_dropped_whole_across_reads() {
    let long = |alt: bool| {
        let mut b = if alt { b"\x1b\x1b[".to_vec() } else { b"\x1b[".to_vec() };
        b.extend(std::iter::repeat_n(b'1', 300));
        b
    };
    for alt in [false, true] {
        let mut d = Decoder::new();
        let mut out = Vec::new();
        d.feed(&long(alt), &mut out);
        d.feed(b";2A", &mut out);
        d.flush(&mut out);
        let typed: Vec<&Input> = out.iter().filter(|e| matches!(e, Input::Key(_))).collect();
        assert!(typed.is_empty(), "alt {alt}: the tail of a dropped sequence was typed: {typed:?}");
    }
}
