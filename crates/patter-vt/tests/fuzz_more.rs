//! More fuzzing than `fuzz.rs` (from the third review, 2026-12-01), run on
//! demand like its long test:
//!
//! ```sh
//! FUZZ_SECS=120 cargo test --profile fuzz -p patter-vt --test fuzz_more -- --ignored --nocapture
//! ```
//!
//! - `fuzz_ext`: the cell invariants, plus the readers (search, links,
//!   selection) on random screens, the `used` promise of rows (seen through
//!   the ASCII fast path), pending wrap only in the last column, scrollback
//!   rows of the right width and within the limit.
//! - `fuzz_split`: a stream fed whole, in chunks and byte by byte gives the
//!   same screen, replies and titles (the app's reads end anywhere).
//! - `fuzz_reflow_text`: every resize keeps the primary screen's text and
//!   the cursor's place in it.

mod common;
use common::*;
use patter_vt::links::link_at;
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

const PIECES: &[&[u8]] = &[
    b"\x1b[",
    b"\x1b[?",
    b"\x1b]",
    b"\x1bP",
    b"\x1b\\",
    b"\x07",
    b"\x1b",
    b";",
    b":",
    b"\r\n",
    b"\n",
    b"\r",
    b"\t",
    b"\x08",
    b"\x0e",
    b"\x0f",
    b"\x18",
    b"\x1a",
    b"\x1b7",
    b"\x1b8",
    b"\x1bD",
    b"\x1bM",
    b"\x1bE",
    b"\x1bc",
    b"\x1b#8",
    b"\x1b(0",
    b"\x1b(B",
    b"\x1b)0",
    b"\x1b[?1049h",
    b"\x1b[?1049l",
    b"\x1b[?47h",
    b"\x1b[?47l",
    b"\x1b[?1047h",
    b"\x1b[?1047l",
    b"\x1b[?1048h",
    b"\x1b[?1048l",
    b"\x1b[?6h",
    b"\x1b[?6l",
    b"\x1b[?7l",
    b"\x1b[?7h",
    b"\x1b[4h",
    b"\x1b[4l",
    b"\x1b[?2027h",
    b"\x1b[?2027l",
    b"\x1b[20h",
    b"\x1b[20l",
    b"\x1b[r",
    b"\x1b[2;5r",
    b"\x1b[1;2r",
    b"\x1b[1;6r",
    b"\x1b[1;99r",
    b"\x1b[4;99r",
    b"\x1b[9S",
    b"\x1b[9T",
    b"\x1b[9L",
    b"\x1b[9M",
    b"\x1b[s",
    b"\x1b[u",
    b"\x1b[?6n",
    b"\x1b[3;1H",
    b"\x1b[3;2r",
    b"\x1b[H",
    b"\x1b[5;5H",
    b"\x1b[99;99H",
    b"\x1b[2J",
    b"\x1b[3J",
    b"\x1b[1J",
    b"\x1b[J",
    b"\x1b[K",
    b"\x1b[1K",
    b"\x1b[2K",
    b"\x1b[3@",
    b"\x1b[@",
    b"\x1b[2P",
    b"\x1b[P",
    b"\x1b[4X",
    b"\x1b[2L",
    b"\x1b[3M",
    b"\x1b[2S",
    b"\x1b[2T",
    b"\x1b[5b",
    b"\x1b[65535b",
    b"\x1b[g",
    b"\x1b[3g",
    b"\x1bH",
    b"\x1b[2I",
    b"\x1b[2Z",
    b"\x1b[1;31;4:3;38:2::1:2:3;58;5;9m",
    b"\x1b[m",
    b"\x1b[7m",
    b"\x1b[41m",
    b"\x1b[49m",
    b"\x1b[58:2::1:2:3m",
    b"\x1b[59m",
    b"\x1b]8;;http://x\x07",
    b"\x1b]8;id=a;http://y\x07",
    b"\x1b]8;;\x07",
    b"\x1b]2;title\x07",
    b"\x1b]4;1;?\x07",
    b"\x1b]52;c;aGk=\x07",
    b"\x1b]133;A\x07",
    b"\x1b]133;B\x07",
    b"\x1b]133;C\x07",
    b"\x1b]133;D\x07",
    b"\x1bP$qm\x1b\\",
    b"\x1bP+q544E\x1b\\",
    b"\x1b[6n",
    b"\x1b[c",
    b"\x1b[!p",
    b"\x1b[22t",
    b"\x1b[23t",
    b"\x1b[5 q",
    b"\x1b[>1u",
    b"\x1b[>31u",
    b"\x1b[<u",
    b"\x1b[<9u",
    b"\x1b[=5;2u",
    b"\x1b[?u",
    b"\x1b[A",
    b"\x1b[B",
    b"\x1b[C",
    b"\x1b[D",
    b"\x1b[3C",
    b"\x1b[3D",
    b"\x1b[G",
    b"\x1b[4G",
    b"\x1b[d",
    b"\x1b[2d",
    b"\x1b[E",
    b"\x1b[F",
    b"\x1bkT\x1b\\",
    "中".as_bytes(),
    "文字".as_bytes(),
    "é".as_bytes(),
    "\u{301}".as_bytes(),
    "\u{200d}".as_bytes(),
    "\u{fe0f}".as_bytes(),
    "\u{fe0e}".as_bytes(),
    "👨".as_bytes(),
    "👍".as_bytes(),
    "🇩".as_bytes(),
    "🇪".as_bytes(),
    "🏽".as_bytes(),
    "\u{261d}".as_bytes(),
    "\u{2764}".as_bytes(),
    "\u{915}\u{94d}".as_bytes(),
    "\u{93e}".as_bytes(),
    "\u{600}".as_bytes(),
    "\u{1100}\u{1161}".as_bytes(),
    "\u{11a8}".as_bytes(),
    "α".as_bytes(),
    b"\xff",
    b"\xe4\xb8",
    b"\xc2\x9b",
    b"abcdefghij",
    b"0123456789",
    b" ",
    b"x",
    b"https://a.b/c)",
    b"(",
    b")",
];

fn random_bytes(rng: &mut Rng, buf: &mut Vec<u8>, n: u64) {
    for _ in 0..1 + rng.below(n) {
        match rng.below(6) {
            0 => buf.push(rng.below(256) as u8),
            1 => buf.extend((0..rng.below(4)).map(|_| b'0' + rng.below(10) as u8)),
            _ => buf.extend_from_slice(PIECES[rng.below(PIECES.len() as u64) as usize]),
        }
    }
}

fn check_row(row: patter_vt::Row<'_>, step: &str, r: usize) {
    use patter_vt::CellText;
    let cells = row.cells();
    for (i, cell) in cells.iter().enumerate() {
        if cell.is_wide() {
            assert!(i + 1 < cells.len() && cells[i + 1].is_spacer(), "{step}: row {r} col {i}: wide without spacer");
            assert!(!cell.is_spacer(), "{step}: row {r} col {i}: wide and spacer");
            assert!(!cell.ch.is_empty(), "{step}: row {r} col {i}: empty wide");
        }
        if cell.is_spacer() {
            assert!(i > 0 && cells[i - 1].is_wide(), "{step}: row {r} col {i}: spacer without wide");
            assert!(cell.ch.is_empty(), "{step}: row {r} col {i}: spacer with text");
        }
        if cell.attrs.has(patter_vt::Attrs::WRAP_PAD) {
            assert!(cell.ch.is_empty(), "{step}: row {r} col {i}: pad with text");
        }
        if !cell.ch.is_empty() && cell.ch.as_char().is_none() {
            let CellText::Cluster(s) = row.text(i) else { panic!("{step}: row {r} col {i}: dangling cluster") };
            assert!(s.chars().count() >= 2, "{step}: row {r} col {i}: cluster {s:?}");
        }
        if cell.extra != 0 {
            assert!(row.extra(cell).is_some(), "{step}: row {r} col {i}: dangling extra");
        }
    }
}

fn check_all(t: &Terminal, step: &str) {
    let size = t.size();
    let (cols, lines) = (size.cols as usize, size.rows as usize);
    let c = t.cursor();
    assert!(c.row < lines && c.col < cols, "{step}: cursor {c:?} out of {cols}x{lines}");
    assert!(!c.wrap_pending || c.col == cols - 1, "{step}: pending wrap at col {} of {cols}", c.col);
    let (top, bottom) = t.scroll_region();
    assert!(top < bottom || lines == 1, "{step}: region {top}..{bottom}");
    assert!(bottom < lines, "{step}: region bottom {bottom} >= {lines}");
    if let Err(e) = t.check_rows() {
        panic!("{step}: {e}");
    }
    for screen in [t.screen(), t.primary_screen()] {
        assert_eq!(screen.lines(), lines, "{step}: lines");
        assert!(screen.scrollback().len() <= screen.scrollback().limit(), "{step}: scrollback over its limit");
        for (r, row) in screen.rows().enumerate() {
            assert!(row.len() <= cols, "{step}: row {r} stores {} cells, wider than {cols}", row.len());
            check_row(row, step, r);
        }
        for (r, row) in screen.scrollback().iter().enumerate() {
            assert!(row.len() <= cols, "{step}: scrollback row {r} stores {} cells, wider than {cols}", row.len());
            check_row(row, step, 10_000 + r);
        }
    }
}

fn poke_readers(t: &Terminal, rng: &mut Rng) {
    use patter_vt::{Anchor, Selection, SelectionKind};
    let cols = t.size().cols as usize;
    let n = t.line_count();
    for needle in ["a", "x", "中", "é", "ab", " "] {
        for m in patter_vt::search::find_all(t, needle, 50) {
            assert!(m.start <= m.end && m.end.0 < n && m.end.1 <= cols, "match {m:?}");
        }
    }
    for line in 0..n {
        for col in 0..cols {
            if let Some(l) = link_at(t, line, col) {
                assert!(l.range.start <= l.range.end && l.range.end.1 <= cols, "link {l:?}");
            }
        }
    }
    for l in patter_vt::links::text_links(t, 0, n.saturating_sub(1)) {
        assert!(l.range.start <= l.range.end && l.range.end.0 < n && l.range.end.1 <= cols, "text link {l:?}");
    }
    for kind in [SelectionKind::Cells, SelectionKind::Words, SelectionKind::Lines, SelectionKind::Block] {
        let a = (rng.below(n as u64) as usize, rng.below(cols as u64 + 1) as usize);
        let b = (rng.below(n as u64) as usize, rng.below(cols as u64 + 1) as usize);
        let id = |l: usize| t.line(l).unwrap().id();
        let mut s = Selection::new(kind, Anchor { row: id(a.0), col: a.1 });
        s.extend(Anchor { row: id(b.0), col: b.1 });
        if let Some(r) = s.resolve(t, patter_vt::DEFAULT_WORD_SEPARATORS) {
            assert!(r.start.0 <= r.end.0 && r.end.0 < n, "resolved {r:?}");
            assert!(r.end.1 <= cols + 1, "{kind:?} {a:?} {b:?} resolved {r:?} beyond {cols}");
        }
        let _ = s.text(t, patter_vt::DEFAULT_WORD_SEPARATORS);
        let _ = s.still_valid(t, patter_vt::DEFAULT_WORD_SEPARATORS);
    }
}

/// After anything, plain text printed with the default pen must leave
/// default cells (the ASCII fast path trusts `Row::used`).
fn check_fresh_path(t: &mut Terminal, step: &str) {
    let (cols, lines) = (t.size().cols as usize, t.size().rows as usize);
    t.advance(b"\x18\x1b[!p\x1b[m\x1b]8;;\x07\x1b[59m\x1b[4l\x1b(B\x0f\x1b[?7l\x1b[?6l\x1b[r", &mut NoHost);
    for r in 0..lines {
        t.advance(format!("\x1b[{};1H", r + 1).as_bytes(), &mut NoHost);
        t.advance(&vec![b'q'; cols], &mut NoHost);
        for (i, c) in t.screen().row(r).cells().iter().enumerate() {
            let want = patter_vt::Cell { ch: patter_vt::CellChar::from_char('q'), ..patter_vt::Cell::DEFAULT };
            assert_eq!(*c, want, "{step}: row {r} col {i} after plain text");
        }
    }
    t.advance(b"\x1b[?7h", &mut NoHost);
}

fn run_ext(seed: u64, steps: usize) {
    let mut rng = Rng(seed | 1);
    let opts = TermOptions {
        scrollback_lines: rng.below(50) as usize,
        ambiguous_wide: rng.below(2) == 0,
        ..Default::default()
    };
    let mut t = Terminal::new(GridSize::new(1 + rng.below(12) as u16, 1 + rng.below(8) as u16), opts);
    let mut buf = Vec::new();
    // A search kept across every step finds what a fresh one does (seam 7).
    let mut kept = patter_vt::search::Search::new(50);
    kept.set_text("a");
    for step in 0..steps {
        let what = rng.below(100);
        let desc = if what < 85 {
            buf.clear();
            random_bytes(&mut rng, &mut buf, 16);
            t.advance(&buf, &mut NoHost);
            format!("step {step} seed {seed:#x}: advance {:?}", String::from_utf8_lossy(&buf))
        } else if what < 93 {
            let size = GridSize::new(1 + rng.below(14) as u16, 1 + rng.below(9) as u16);
            t.resize(size);
            format!("step {step} seed {seed:#x}: resize {size:?}")
        } else if what < 99 {
            poke_readers(&t, &mut rng);
            format!("step {step} seed {seed:#x}: readers")
        } else {
            let d = format!("step {step} seed {seed:#x}: fresh path");
            check_fresh_path(&mut t, &d);
            d
        };
        check_all(&t, &desc);
        kept.update(&t);
        assert_eq!(kept.matches(), patter_vt::search::find_all(&t, "a", 50), "{desc}: the kept search");
    }
}

/// The primary screen's logical lines as text: soft-wrapped rows joined,
/// spacers and wrap padding left out, each line right-trimmed, trailing
/// empty lines dropped.
fn logical_text(t: &Terminal) -> Vec<String> {
    use patter_vt::CellText;
    let s = t.primary_screen();
    // A row is as wide as the screen, whatever it stores.
    let n = s.cols();
    let mut lines = vec![String::new()];
    for row in s.scrollback().iter().chain(s.rows()) {
        let line = lines.last_mut().unwrap();
        for (i, cell) in (0..n).map(|i| (i, row.cell(i))) {
            let pad = row.wrapped() && i + 1 == n && cell.attrs.has(patter_vt::Attrs::WRAP_PAD);
            if cell.is_spacer() || pad {
                continue;
            }
            match row.text(i) {
                CellText::Empty => line.push(' '),
                CellText::Char(c) => line.push(c),
                CellText::Cluster(c) => line.push_str(c),
            }
        }
        if !row.wrapped() {
            let l = line.trim_end_matches(' ').len();
            line.truncate(l);
            lines.push(String::new());
        }
    }
    while lines.last().is_some_and(|l| l.trim_end_matches(' ').is_empty()) {
        lines.pop();
    }
    if let Some(line) = lines.last_mut() {
        let l = line.trim_end_matches(' ').len();
        line.truncate(l);
    }
    lines
}

/// The text of the cursor's logical line before the cursor and the text of
/// the cell under it (None if that cell is empty or a spacer, or a wrap is
/// pending).
fn cursor_context(t: &Terminal) -> Option<(String, String)> {
    use patter_vt::CellText;
    let c = t.cursor();
    let abs = t.screen().scrollback().len() + c.row;
    let row = t.line(abs)?;
    let under = match row.text(c.col) {
        CellText::Empty => return None,
        CellText::Char(ch) => ch.to_string(),
        CellText::Cluster(s) => s.to_string(),
    };
    if c.wrap_pending {
        return None;
    }
    let mut first = abs;
    while first > 0 && t.line(first - 1).is_some_and(|r| r.wrapped()) {
        first -= 1;
    }
    let mut before = String::new();
    for l in first..=abs {
        let row = t.line(l)?;
        let cols = t.size().cols as usize;
        let end = if l == abs { c.col } else { cols };
        for i in 0..end {
            let cell = row.cell(i);
            let pad = row.wrapped() && i + 1 == cols && cell.attrs.has(patter_vt::Attrs::WRAP_PAD);
            if cell.is_spacer() || pad {
                continue;
            }
            match row.text(i) {
                CellText::Empty => before.push(' '),
                CellText::Char(ch) => before.push(ch),
                CellText::Cluster(s) => before.push_str(s),
            }
        }
    }
    Some((before, under))
}

/// A resize keeps the primary screen's text (rows below a cursor held at
/// the top may be dropped: then what is left is a prefix).
#[test]
#[ignore = "long: FUZZ_SECS seconds each (default 5)"]
fn fuzz_reflow_text() {
    let secs: u64 = std::env::var("FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    let start = Instant::now();
    let mut seed: u64 = std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    while start.elapsed().as_secs() < secs {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut rng = Rng(seed | 1);
        let opts = TermOptions { scrollback_lines: 100_000, ..Default::default() };
        let mut t = Terminal::new(GridSize::new(2 + rng.below(12) as u16, 1 + rng.below(8) as u16), opts);
        let mut buf = Vec::new();
        for step in 0..400 {
            buf.clear();
            random_bytes(&mut rng, &mut buf, 16);
            t.advance(&buf, &mut NoHost);
            if rng.below(4) == 0 {
                let before = logical_text(&t);
                let old = t.size();
                let size = GridSize::new(2 + rng.below(14) as u16, 1 + rng.below(9) as u16);
                let snap_before = patter_vt::debug::snapshot(&t);
                let alt = t.modes().alt_screen;
                let ctx = if alt { None } else { cursor_context(&t) };
                t.resize(size);
                if let Some(ctx) = ctx {
                    let now = cursor_context(&t);
                    assert!(
                        now.as_ref() == Some(&ctx),
                        "seed {seed:#x} step {step}: {old:?} -> {size:?} moved the cursor in the text\nbefore {ctx:?}\nafter  {now:?}\n{snap_before}\n{}",
                        patter_vt::debug::snapshot(&t)
                    );
                }
                let after = logical_text(&t);
                let ok = if alt { after == before } else { before.join("\n").starts_with(&after.join("\n")) };
                assert!(
                    ok,
                    "seed {seed:#x} step {step}: {old:?} -> {size:?} (alt {alt}) changed the text\nbefore {before:?}\nafter  {after:?}\n{snap_before}"
                );
            }
        }
    }
}

#[test]
#[ignore = "long: FUZZ_SECS seconds each (default 5)"]
fn fuzz_ext() {
    let secs: u64 = std::env::var("FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    let start = Instant::now();
    let mut seed: u64 = std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    while start.elapsed().as_secs() < secs {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        run_ext(seed, 3000);
    }
}

/// Feeding a stream whole, in random chunks and byte by byte gives the same
/// screen, replies and titles.
#[test]
#[ignore = "long: FUZZ_SECS seconds each (default 5)"]
fn fuzz_split() {
    let secs: u64 = std::env::var("FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    let start = Instant::now();
    let mut seed: u64 = 77;
    while start.elapsed().as_secs() < secs {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut rng = Rng(seed | 1);
        let size = GridSize::new(1 + rng.below(12) as u16, 1 + rng.below(8) as u16);
        let mut buf = Vec::new();
        random_bytes(&mut rng, &mut buf, 200);
        let run = |chunks: &mut dyn Iterator<Item = &[u8]>| {
            let mut t = Terminal::new(size, TermOptions { scrollback_lines: 20, ..Default::default() });
            let mut h = Rec::default();
            for c in chunks {
                t.advance(c, &mut h);
            }
            (
                patter_vt::debug::ansi(&t),
                patter_vt::debug::snapshot(&t),
                patter_vt::debug::scrollback_text(&t),
                h.replies,
                h.titles,
                h.bells,
            )
        };
        let whole = run(&mut std::iter::once(&buf[..]));
        let bytes = run(&mut buf.chunks(1));
        assert!(whole == bytes, "seed {seed:#x}: byte by byte differs for {:?}", String::from_utf8_lossy(&buf));
        let k = 1 + rng.below(9) as usize;
        let chunks = run(&mut buf.chunks(k));
        assert!(whole == chunks, "seed {seed:#x}: chunks of {k} differ for {:?}", String::from_utf8_lossy(&buf));
    }
}
