//! A long-lived Metal renderer (with a long-lived builder and
//! fonts: row caches, atlas pages emptied and refilled, uploads in pieces,
//! instance buffers reused) against a fresh software renderer, pixel for
//! pixel, at every step of a random session. The golden scenes only compare
//! fresh pipelines. `METAL_FUZZ_STEPS` for a long run.
#![cfg(target_os = "macos")]

use patter_font::{FontConfig, FontData, Fonts};
use patter_render::{FrameBuilder, FrameOptions, Insets, Overlays, Size, Span, StatusLine, WindowRenderer, render};
use patter_render_metal::MetalRenderer;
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
    "\x1b#8",
    "\x1b[?1049h",
    "\x1b[?1049l",
    "\x1b[2;5r",
    "\x1b[r",
    "\x1b[9S",
    "\x1b[2L",
    "\x1b[H",
    "\x1b[3;1H",
    "\x1b[5;5H",
    "\x1b[2J",
    "\x1b[K",
    "\x1b[3@",
    "\x1b[2P",
    "\x1b[5b",
    "\x1b[A",
    "\x1b[5C",
    "\x1b[m",
    "\x1b[1m",
    "\x1b[2m",
    "\x1b[3m",
    "\x1b[4m",
    "\x1b[4:2m",
    "\x1b[4:3m",
    "\x1b[4:4m",
    "\x1b[4:5m",
    "\x1b[7m",
    "\x1b[8m",
    "\x1b[9m",
    "\x1b[53m",
    "\x1b[31m",
    "\x1b[42m",
    "\x1b[38;5;200m",
    "\x1b[48;2;1;2;3m",
    "\x1b[58;5;9m",
    "\x1b[?5h",
    "\x1b[?5l",
    "\x1b[?25l",
    "\x1b[?25h",
    "\x1b[1 q",
    "\x1b[3 q",
    "\x1b[5 q",
    "\x1b]4;1;#123456\x07",
    "\x1b]10;#ff0000\x07",
    "\x1b]11;#001100\x07",
    "\x1b]12;#00ffff\x07",
    "\x1b]104\x07",
    "\x1b]110\x07",
    "\x1b]111\x07",
    "中",
    "文字",
    "é",
    "\u{301}",
    "\u{fe0f}",
    "👨",
    "🇩",
    "🇪",
    "🏽",
    "\u{2764}",
    "😀",
    "👍",
    "\u{1F980}",
    "─",
    "│",
    "┼",
    "█",
    "\u{2801}",
    "\u{e0b0}",
    "α",
    "abcdefghij",
    "0123456789",
    " ",
    "W",
    "gjpqy",
    "|||",
    "___",
    "ЖЩЫ",
    "ŁŃŚ",
    "ΩΨΦ",
];

fn font(name: &str) -> FontData {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    FontData::load(dir.join(name)).unwrap()
}

fn config(faces: &[FontData], px: f32, small_pages: bool) -> FontConfig {
    let mut cfg = FontConfig::new(faces[0].clone(), px);
    cfg.bold = Some(faces[1].clone());
    for f in &faces[2..] {
        cfg.fallback.push(f.clone().into());
    }
    if small_pages {
        cfg.atlas_page_size = 64;
        cfg.atlas_max_pages = 2;
    }
    cfg
}

fn spans(r: &mut Rng, n: u64) -> Vec<Span> {
    (0..r.below(n + 1))
        .map(|_| {
            let c0 = r.below(30) as u16;
            Span { row: r.below(10) as u16, col0: c0, col1: c0 + r.below(12) as u16 }
        })
        .collect()
}

fn run(gpu: &mut MetalRenderer, seed: u64, steps: usize, small_pages: bool) {
    let faces = [
        font("DejaVuSansMono.ttf"),
        font("DejaVuSansMono-Bold.ttf"),
        font("PatterTestCJK.ttf"),
        font("PatterTestEmojiSeq.ttf"),
        font("TFTestEmojiCBDT.ttf"),
    ];
    let mut r = Rng(seed);
    let mut px = 16.0;
    let mut t = Terminal::new(GridSize::new(20, 6), TermOptions::default());
    let mut fonts = Fonts::new(config(&faces, px, small_pages));
    let mut opts = FrameOptions::default();
    let mut builder = FrameBuilder::new(opts);
    let mut viewport = Size::new(210, 120);
    let mut log: Vec<String> = Vec::new();
    for step in 0..steps {
        match r.below(40) {
            0 => {
                let (c, l) = (1 + r.below(30) as u16, 1 + r.below(9) as u16);
                t.resize(GridSize::new(c, l));
                log.push(format!("resize {c}x{l}"));
            }
            1 => {
                let d = r.below(7) as isize - 3;
                t.scroll_display(ScrollDelta::Lines(d));
                log.push(format!("scroll {d}"));
            }
            2 => {
                opts.focused = !opts.focused;
                log.push("focus".into());
            }
            3 => {
                opts.cursor_on = !opts.cursor_on;
                log.push("blink".into());
            }
            4 => {
                viewport = Size::new(1 + r.below(400) as u32, 1 + r.below(250) as u32);
                log.push(format!("viewport {viewport:?}"));
            }
            5 => {
                opts.padding = Insets::all(r.below(4) as u32 * 3);
                opts.bold_is_bright = r.below(2) == 0;
                opts.font_gamma = *r.pick(&[1.0, 1.18, 1.8]);
                log.push(format!("options {:?} {} {}", opts.padding, opts.bold_is_bright, opts.font_gamma));
            }
            6 if r.below(4) == 0 => {
                px = *r.pick(&[9.0, 16.0, 23.0]);
                fonts = Fonts::new(config(&faces, px, small_pages));
                log.push(format!("font {px}"));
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
        let (sel, search, link) = (spans(&mut r, 2), spans(&mut r, 2), spans(&mut r, 1));
        let current = (r.below(4) == 0).then(|| spans(&mut r, 1).pop()).flatten();
        let preedit = match r.below(8) {
            0 => Some("にほん"),
            1 => Some("e\u{301}x"),
            _ => None,
        };
        let status = match r.below(8) {
            0 => Some(StatusLine { text: "https://example.com/a/long/path/中文/x", top: true }),
            1 => Some(StatusLine { text: "x.y", top: false }),
            _ => None,
        };
        let ov = Overlays { selection: &sel, search: &search, search_current: current, preedit, link: &link, status };
        builder.set_options(opts);
        gpu.set_offscreen(Some(viewport));
        let frame = builder.build(&t, &mut fonts, viewport, &ov);
        render(&frame, gpu);
        let got = gpu.read_offscreen().unwrap();

        let mut f2 = Fonts::new(config(&faces, px, small_pages));
        let mut b2 = FrameBuilder::new(opts);
        let mut soft = SoftRenderer::new();
        let frame = b2.build(&t, &mut f2, viewport, &ov);
        render(&frame, &mut soft);
        let check = |got: &[u8], what: &str| {
            if got != soft.pixels() {
                let n = got.chunks(4).zip(soft.pixels().chunks(4)).filter(|(a, b)| a != b).count();
                let first = got.chunks(4).zip(soft.pixels().chunks(4)).position(|(a, b)| a != b).unwrap();
                let (x, y) = (first as u32 % viewport.w, first as u32 / viewport.w);
                let tail = &log[log.len().saturating_sub(12)..];
                panic!(
                    "seed {seed} step {step} ({what}): {n} pixels differ between Metal (long-lived) and the software \
                     renderer; first at ({x}, {y}): metal {:?} soft {:?}\n\
                     viewport {viewport:?} overlays: sel {sel:?} search {search:?} current {current:?} link {link:?} \
                     preedit {preedit:?} status {status:?}\nlast steps: {tail:#?}",
                    &got[first * 4..first * 4 + 4],
                    &soft.pixels()[first * 4..first * 4 + 4],
                );
            }
        };
        check(&got, "frame");
        // The same frame drawn again from what the renderer kept.
        if r.below(4) == 0 {
            gpu.redraw_last();
            let again = gpu.read_offscreen().unwrap();
            check(&again, "redraw_last");
        }
    }
}

#[test]
fn a_long_lived_metal_renderer_draws_what_the_software_renderer_draws() {
    let mut gpu = match MetalRenderer::headless() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("no Metal here ({e}): skipped");
            return;
        }
    };
    let steps = std::env::var("METAL_FUZZ_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    for seed in 1..=3u64 {
        run(&mut gpu, seed.wrapping_mul(0x9e37_79b9_7f4a_7c15), steps, false);
        run(&mut gpu, seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) + 1, steps, true);
    }
}
