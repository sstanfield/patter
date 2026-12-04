//! Frame builder timings (`PLAN.md` M3): a full-damage frame for 300×80
//! cells (< 1 ms), a one-row change (< 50 µs), and a scroll by one line.
//! With `--ligatures`: the same in Fira Code with its ligatures drawn
//! (D-149), and what shaping a word costs the first time it is seen.
//!
//! ```text
//! cargo run --release -p patter-render --example bench_frame
//! cargo run --release -p patter-render --example bench_frame -- --ligatures
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use patter_font::{FontConfig, FontData, Fonts, Style};
use patter_render::{FrameBuilder, FrameOptions, Overlays, Size};
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

fn main() {
    let ligatures = std::env::args().any(|a| a == "--ligatures");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (dir, regular, bold) = if ligatures {
        (root.join("fonts/FiraCode"), "FiraCode-Regular.ttf", "FiraCode-Bold.ttf")
    } else {
        (root.join("tests/fonts"), "DejaVuSansMono.ttf", "DejaVuSansMono-Bold.ttf")
    };
    let mut cfg = FontConfig::new(FontData::load(dir.join(regular)).unwrap(), 14.0);
    cfg.bold = Some(FontData::load(dir.join(bold)).unwrap());
    let mut fonts = Fonts::new(cfg);
    let (cols, rows) = (300u16, 80u16);
    let mut term = Terminal::new(GridSize::new(cols, rows), TermOptions::default());
    // A full screen of text: words in a few colors and styles, like source code.
    let words = [
        "fn",
        "let",
        "mut",
        "self",
        "match",
        "impl",
        "Some(x)",
        "=>",
        "{",
        "}",
        "0x1F",
        "// comment",
        "return",
        "a->b",
        "x!=y",
        "===",
    ];
    let mut s = String::new();
    let mut seed = 1u32;
    for _ in 0..rows {
        let mut line = 0;
        while line < cols as usize - 12 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let w = words[(seed >> 16) as usize % words.len()];
            let color = 31 + (seed >> 8) % 7;
            s.push_str(&format!("\x1b[{}{}m{w}\x1b[m ", color, if seed & 64 != 0 { ";1" } else { "" }));
            line += w.len() + 1;
        }
        s.push_str("\r\n");
    }
    term.advance(s.as_bytes(), &mut NoHost);
    let m = fonts.metrics();
    let viewport = Size::new(cols as u32 * m.width, rows as u32 * m.height);
    let mut opts = FrameOptions { ligatures, ..FrameOptions::default() };
    let mut b = FrameBuilder::new(opts);
    let ov = Overlays::default();
    // Warm up: glyphs rasterized, buffers grown.
    let glyphs = b.build(&term, &mut fonts, viewport, &ov).glyphs.len();

    let time = |name: &str, n: u32, f: &mut dyn FnMut()| {
        let start = Instant::now();
        for _ in 0..n {
            f();
        }
        let per = start.elapsed() / n;
        println!("{name:<28} {:>9.1} µs", per.as_secs_f64() * 1e6);
        per
    };

    let full = time("full-damage frame", 200, &mut || {
        // Changing an option rows depend on invalidates every row (gamma
        // once did; it is applied per frame now, so it measured cache hits).
        opts.dim = if opts.dim == 0.66 { 0.6601 } else { 0.66 };
        b.set_options(opts);
        let f = b.build(&term, &mut fonts, viewport, &ov);
        assert!(f.glyphs.len() > 10_000);
    });
    let mut i = 0u32;
    let one = time("one-row change", 2000, &mut || {
        i += 1;
        let ch = b'a' + (i % 26) as u8;
        term.advance(&[b'\x1b', b'[', b'4', b'0', b';', b'1', b'0', b'H', ch], &mut NoHost);
        let f = b.build(&term, &mut fonts, viewport, &ov);
        assert!(f.glyphs.len() > 10_000);
    });
    let mut j = 0u32;
    let scroll = time("scroll by one line", 2000, &mut || {
        j += 1;
        let line = format!("\x1b[{rows};1H\r\n\x1b[32mnew line {j}\x1b[m");
        term.advance(line.as_bytes(), &mut NoHost);
        let f = b.build(&term, &mut fonts, viewport, &ov);
        assert!(f.glyphs.len() > 100);
    });
    if ligatures {
        // Words never seen before (as in the output of `ls` or a log).
        let mut out = Vec::new();
        let mut k = 0u32;
        time("shaping a new word", 20_000, &mut || {
            k += 1;
            let w: Vec<char> = format!("v{k}->next!=x").chars().collect();
            fonts.ligatures(&w, Style::Regular, true, true, &mut out);
        });
    }
    println!("({cols}x{rows} cells, {glyphs} glyph instances, cell {}x{} px)", m.width, m.height);
    let ok = |d: Duration, limit: Duration| if d < limit { "ok" } else { "OVER" };
    println!(
        "targets: full < 1 ms: {}; one row < 50 µs: {}; scroll: {:?}",
        ok(full, Duration::from_millis(1)),
        ok(one, Duration::from_micros(50)),
        scroll
    );
}
