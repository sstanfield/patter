//! Randomised testing of the core without cargo-fuzz (`PLAN.md` 13.1).
//!
//! `advance` on random bytes (biased towards real escape sequences),
//! interleaved with `resize`, `scroll_display` and `take_damage`. After every
//! step the invariants must hold: cursor and scroll region in bounds, every
//! screen row exactly `cols` wide, no wide character without its spacer and no
//! spacer without its wide character, every cluster handle resolves, the view
//! offset within scrollback.
//!
//! The quick run is part of `cargo test`; the long one is ignored:
//!
//! ```sh
//! FUZZ_SECS=1800 cargo test --profile fuzz -p patter-vt --test fuzz -- --ignored --nocapture
//! ```
//!
//! (The `fuzz` profile is release with overflow checks and debug assertions.)

use patter_vt::{CellText, GridSize, Host, NoHost, Osc52, ScrollDelta, TermOptions, Terminal, debug, input};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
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
    b"\x1b[?1047l",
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
    b"\x1b[K",
    b"\x1b[1K",
    b"\x1b[2K",
    b"\x1b[3@",
    b"\x1b[2P",
    b"\x1b[4X",
    b"\x1b[2L",
    b"\x1b[3M",
    b"\x1b[2S",
    b"\x1b[2T",
    b"\x1b[5b",
    b"\x1b[g",
    b"\x1b[3g",
    b"\x1bH",
    b"\x1b[2I",
    b"\x1b[2Z",
    b"\x1b[1;31;4:3;38:2::1:2:3;58;5;9m",
    b"\x1b[m",
    b"\x1b[7m",
    b"\x1b]8;;http://x\x07",
    b"\x1b]8;;\x07",
    b"\x1b]2;title\x07",
    b"\x1b]4;1;?\x07",
    b"\x1b]52;c;aGk=\x07",
    b"\x1b]52;c;?\x07",
    b"\x1bP$qm\x1b\\",
    b"\x1bP+q544E\x1b\\",
    b"\x1b[6n",
    b"\x1b[?2026$p",
    b"\x1b[c",
    b"\x1b[>c",
    b"\x1b[>q",
    b"\x1b[!p",
    b"\x1b[22t",
    b"\x1b[23t",
    b"\x1b[18t",
    b"\x1b[5 q",
    "中".as_bytes(),
    "文字".as_bytes(),
    "é".as_bytes(),
    "\u{301}".as_bytes(),
    "\u{200d}".as_bytes(),
    "\u{fe0f}".as_bytes(),
    "\u{fe0e}".as_bytes(),
    "👨".as_bytes(),
    "🇩".as_bytes(),
    "🇪".as_bytes(),
    "🏽".as_bytes(),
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
];

/// A host that answers everything, so reply paths run too.
struct Answering;
impl Host for Answering {
    fn clipboard_load(&mut self, _: patter_vt::ClipboardKind, _: &'static [u8]) -> Option<Vec<u8>> {
        Some(b"clip".to_vec())
    }
    fn report_window_size_px(&mut self) -> Option<(u32, u32)> {
        Some((640, 480))
    }
}

fn check_invariants(t: &Terminal, step: &str) {
    let size = t.size();
    let (cols, lines) = (size.cols as usize, size.rows as usize);
    let c = t.cursor();
    assert!(c.row < lines && c.col < cols, "{step}: cursor {c:?} out of {cols}x{lines}");
    let (top, bottom) = t.scroll_region();
    assert!(top < bottom || lines == 1, "{step}: region {top}..{bottom}");
    assert!(bottom < lines, "{step}: region bottom {bottom} >= {lines}");
    assert_eq!(t.tab_stops().len(), cols, "{step}: tab stops");
    assert!(t.display_offset() <= t.screen().scrollback().len(), "{step}: display offset");
    if let Err(e) = t.check_rows() {
        panic!("{step}: {e}");
    }
    for screen in [t.screen(), t.primary_screen()] {
        assert_eq!(screen.lines(), lines, "{step}: lines");
        for (r, row) in screen.rows().enumerate() {
            assert!(row.len() <= cols, "{step}: row {r} stores {} cells, wider than {cols}", row.len());
            check_row(row, step, r);
        }
        for (r, row) in screen.scrollback().iter().enumerate() {
            check_row(row, step, 10_000 + r);
        }
    }
    for i in 0..lines {
        let _ = t.display_row(i);
    }
}

fn check_row(row: patter_vt::Row<'_>, step: &str, r: usize) {
    let cells = row.cells();
    for (i, cell) in cells.iter().enumerate() {
        if cell.is_wide() {
            assert!(i + 1 < cells.len() && cells[i + 1].is_spacer(), "{step}: row {r} col {i}: wide without spacer");
        }
        if cell.is_spacer() {
            assert!(i > 0 && cells[i - 1].is_wide(), "{step}: row {r} col {i}: spacer without wide");
        }
        if !cell.ch.is_empty() && cell.ch.as_char().is_none() {
            assert!(matches!(row.text(i), CellText::Cluster(_)), "{step}: row {r} col {i}: dangling cluster");
        }
        if cell.extra != 0 {
            assert!(row.extra(cell).is_some(), "{step}: row {r} col {i}: dangling extra");
        }
    }
}

fn run(seed: u64, steps: usize) {
    let mut rng = Rng(seed | 1);
    let opts = TermOptions {
        scrollback_lines: rng.below(50) as usize,
        osc52: Osc52::CopyPaste,
        ambiguous_wide: rng.below(2) == 0,
        ..Default::default()
    };
    let mut t = Terminal::new(GridSize::new(1 + rng.below(12) as u16, 1 + rng.below(8) as u16), opts);
    let mut buf = Vec::new();
    for step in 0..steps {
        let what = rng.below(100);
        let desc = if what < 85 {
            buf.clear();
            for _ in 0..1 + rng.below(16) {
                match rng.below(4) {
                    0 => buf.push(rng.below(256) as u8),
                    1 => buf.extend((0..rng.below(4)).map(|_| b'0' + rng.below(10) as u8)),
                    _ => buf.extend_from_slice(PIECES[rng.below(PIECES.len() as u64) as usize]),
                }
            }
            // Split the chunk at a random point: state must carry over.
            let cut = rng.below(buf.len() as u64 + 1) as usize;
            t.advance(&buf[..cut], &mut Answering);
            t.advance(&buf[cut..], &mut NoHost);
            format!("step {step} seed {seed:#x}: advance {:?}", String::from_utf8_lossy(&buf))
        } else if what < 92 {
            let size = GridSize::new(1 + rng.below(14) as u16, 1 + rng.below(9) as u16);
            t.resize(size);
            format!("step {step} seed {seed:#x}: resize {size:?}")
        } else if what < 96 {
            let n = rng.below(7) as isize - 3;
            let d = *rng.pick(&[
                ScrollDelta::Lines(n),
                ScrollDelta::PageUp,
                ScrollDelta::PageDown,
                ScrollDelta::Top,
                ScrollDelta::Bottom,
            ]);
            t.scroll_display(d);
            format!("step {step} seed {seed:#x}: scroll {d:?}")
        } else {
            let _ = t.take_damage();
            let _ = debug::snapshot(&t);
            let mut out = Vec::new();
            input::encode_key(input::Key::Up, input::Mods::CTRL, t.modes(), &mut out);
            input::encode_paste("a\x1b[201~b\n", t.modes(), true, &mut out);
            format!("step {step} seed {seed:#x}: damage/snapshot")
        };
        check_invariants(&t, &desc);
    }
}

#[test]
fn quick_fuzz() {
    for seed in 1..=40u64 {
        run(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15), 1500);
    }
}

#[test]
#[ignore]
fn long_fuzz() {
    let secs: u64 = std::env::var("FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    let start = std::time::Instant::now();
    let mut seed: u64 = std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64
    });
    let mut runs = 0u64;
    while start.elapsed().as_secs() < secs {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        run(seed, 5000);
        runs += 1;
    }
    eprintln!("long_fuzz: {runs} runs of 5000 steps in {secs} s, no failure");
}
