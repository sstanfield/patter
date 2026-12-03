//! The frame builder and the software renderer at the edges the
//! golden scenes and `cache_fuzz` do not reach: tiny and huge fonts, a
//! viewport of nothing or far wider than the grid, grids of one cell and of
//! hundreds of columns, large padding, random status lines and preedits.
//! Nothing may panic (run with `--profile fuzz` for overflow checks), and a
//! long-lived pipeline must draw what a fresh one draws.
//! `EXTREME_STEPS` for a long run.

use patter_font::{FontConfig, FontData, Fonts};
use patter_render::{FrameBuilder, FrameOptions, Insets, Overlays, Size, Span, StatusLine, render};
use patter_render_soft::SoftRenderer;
use patter_vt::{GridSize, NoHost, ScrollDelta, TermOptions, Terminal};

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
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

const PIECES: &[&str] = &[
    "\r\n",
    "\n",
    "\r",
    "\t",
    "\x1bM",
    "\x1bc",
    "\x1b[?1049h",
    "\x1b[?1049l",
    "\x1b[H",
    "\x1b[2J",
    "\x1b[K",
    "\x1b[3@",
    "\x1b[2P",
    "\x1b[5b",
    "\x1b[999b",
    "\x1b[A",
    "\x1b[5C",
    "\x1b[999C",
    "\x1b[m",
    "\x1b[1m",
    "\x1b[3m",
    "\x1b[4m",
    "\x1b[4:3m",
    "\x1b[4:5m",
    "\x1b[7m",
    "\x1b[9m",
    "\x1b[53m",
    "\x1b[31m",
    "\x1b[42m",
    "\x1b[?5h",
    "\x1b[?5l",
    "\x1b[?25l",
    "\x1b[?25h",
    "\x1b[3 q",
    "\x1b[5 q",
    "\x1b[1 q",
    "中",
    "文字",
    "é",
    "\u{301}",
    "\u{fe0f}",
    "👨",
    "🇩",
    "🇪",
    "🏽",
    "😀",
    "👍",
    "─",
    "│",
    "█",
    "\u{2801}",
    "\u{e0b0}",
    "abcdefghij",
    "0123456789",
    " ",
    "W",
    "gjpqy",
];

const TEXTS: &[&str] = &[
    "",
    "x",
    "https://example.com/a/long/path/中文/x",
    "中",
    "中文中文中文中文中文中文中文中文中文中文中文中文中文中文",
    "\u{301}",
    "e\u{301}\u{302}\u{303}",
    "👨\u{200d}👩\u{200d}👧 family",
    "🇩🇪",
    "a\u{fe0f}b",
    "\u{200b}\u{200b}",
    "に",
    "にほんごにほんごにほんごにほんごにほんごにほんごにほんごにほんご",
];

fn font(name: &str) -> FontData {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    FontData::load(dir.join(name)).unwrap()
}

fn config(faces: &[FontData], px: f32, lh: f32, adjust: i32) -> FontConfig {
    let mut cfg = FontConfig::new(faces[0].clone(), px);
    cfg.bold = Some(faces[1].clone());
    for f in &faces[2..] {
        cfg.fallback.push(f.clone().into());
    }
    cfg.line_height = lh;
    cfg.cell_width_adjust = adjust;
    cfg
}

fn spans(r: &mut Rng, n: u64) -> Vec<Span> {
    (0..r.below(n + 1))
        .map(|_| {
            let c0 = *r.pick(&[0u16, 1, 5, 79, 80, 300, 65535]);
            let c1 = c0.saturating_add(*r.pick(&[0u16, 1, 2, 40, 65535]));
            Span { row: *r.pick(&[0u16, 1, 2, 23, 24, 200, 65535]), col0: c0, col1: c1 }
        })
        .collect()
}

fn run(seed: u64, steps: usize) {
    let faces = [
        font("DejaVuSansMono.ttf"),
        font("DejaVuSansMono-Bold.ttf"),
        font("PatterTestCJK.ttf"),
        font("PatterTestEmojiSeq.ttf"),
        font("TFTestEmojiCBDT.ttf"),
    ];
    let mut r = Rng(seed);
    let (mut px, mut lh, mut adjust) = (16.0f32, 1.0f32, 0i32);
    let mut t = Terminal::new(GridSize::new(20, 6), TermOptions::default());
    let mut f1 = Fonts::new(config(&faces, px, lh, adjust));
    let mut opts = FrameOptions::default();
    let mut b1 = FrameBuilder::new(opts);
    let mut r1 = SoftRenderer::new();
    let mut viewport = Size::new(210, 120);
    let mut log: Vec<String> = Vec::new();
    for step in 0..steps {
        match r.below(24) {
            0 | 1 => {
                let c = *r.pick(&[1u16, 2, 3, 4, 5, 20, 81, 500]);
                let l = *r.pick(&[1u16, 2, 3, 7, 24, 120]);
                t.resize(GridSize::new(c, l));
                log.push(format!("resize {c}x{l}"));
            }
            2 => {
                let d = r.below(7) as isize - 3;
                t.scroll_display(ScrollDelta::Lines(d));
                log.push(format!("scroll {d}"));
            }
            3 => {
                opts.focused = !opts.focused;
                opts.cursor_on = r.below(4) != 0;
            }
            4 | 5 => {
                // Small images (the software renderer allocates them), but
                // of every shape: nothing, one pixel, a sliver far wider or
                // taller than any window.
                viewport = match r.below(8) {
                    0 => Size::new(0, 0),
                    1 => Size::new(1, 1),
                    2 => Size::new(0, 50),
                    3 => Size::new(70_000, 3),
                    4 => Size::new(3, 70_000),
                    5 => Size::new(33_000, 20),
                    _ => Size::new(r.below(900) as u32, r.below(500) as u32),
                };
                log.push(format!("viewport {viewport:?}"));
            }
            6 => {
                opts.padding = match r.below(4) {
                    0 => Insets::all(0),
                    1 => Insets::all(600),
                    2 => Insets { left: 40_000, top: 0, right: 0, bottom: 40_000 },
                    _ => Insets::all(r.below(9) as u32),
                };
                opts.dim = *r.pick(&[0.0, 0.66, 1.0]);
                log.push(format!("padding {:?} dim {}", opts.padding, opts.dim));
            }
            7 if r.below(2) == 0 => {
                px = *r.pick(&[1.0, 4.0, 5.0, 9.0, 16.0, 40.0, 200.0, 512.0, 2000.0]);
                lh = *r.pick(&[0.5, 1.0, 1.0, 3.0]);
                adjust = *r.pick(&[-20, 0, 0, 50]);
                f1 = Fonts::new(config(&faces, px, lh, adjust));
                log.push(format!("font {px} line height {lh} adjust {adjust}: {:?}", f1.metrics()));
            }
            _ => {
                let mut s = String::new();
                for _ in 0..1 + r.below(6) {
                    s.push_str(r.pick(PIECES));
                }
                t.advance(s.as_bytes(), &mut NoHost);
                log.push(format!("{s:?}"));
            }
        }
        let (sel, search, link) = (spans(&mut r, 2), spans(&mut r, 2), spans(&mut r, 2));
        let current = (r.below(4) == 0).then(|| spans(&mut r, 1).pop()).flatten();
        let preedit = (r.below(4) == 0).then(|| *r.pick(TEXTS));
        let status = (r.below(3) == 0).then(|| StatusLine { text: r.pick(TEXTS), top: r.below(2) == 0 });
        let ov = Overlays { selection: &sel, search: &search, search_current: current, preedit, link: &link, status };
        b1.set_options(opts);
        let frame = b1.build(&t, &mut f1, viewport, &ov);
        let m = frame.cell;
        // Nothing the builder emits lies outside what an i16 position and
        // the viewport allow by more than one glyph.
        for g in frame.glyphs {
            assert!(
                (g.pos[0] as i64) < viewport.w as i64 + 4 * m.width as i64 || g.size == [0, 0],
                "seed {seed} step {step}: a glyph far right of the viewport: {g:?} in {viewport:?}, cell {m:?}\n{:#?}",
                &log[log.len().saturating_sub(8)..]
            );
        }
        render(&frame, &mut r1);

        let mut f2 = Fonts::new(config(&faces, px, lh, adjust));
        let mut b2 = FrameBuilder::new(opts);
        let mut r2 = SoftRenderer::new();
        let frame = b2.build(&t, &mut f2, viewport, &ov);
        render(&frame, &mut r2);
        if r1.pixels() != r2.pixels() {
            let n = r1.pixels().chunks(4).zip(r2.pixels().chunks(4)).filter(|(a, b)| a != b).count();
            let tail = &log[log.len().saturating_sub(12)..];
            panic!(
                "seed {seed} step {step}: {n} pixels differ between the long-lived and the fresh pipeline\n\
                 viewport {viewport:?} options {opts:?}\n\
                 overlays: sel {sel:?} search {search:?} current {current:?} link {link:?} preedit {preedit:?} \
                 status {status:?}\nlast steps: {tail:#?}"
            );
        }
    }
}

#[test]
fn extreme_fonts_viewports_and_grids_neither_panic_nor_go_stale() {
    let steps = std::env::var("EXTREME_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    for seed in 1..=4u64 {
        run(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15), steps);
    }
}
