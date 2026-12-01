//! `vtreplay`: feeds recorded byte streams to `patter-vt`.
//!
//! ```text
//! vtreplay [options] FILE...             print the final screen of each file
//! vtreplay --bench [options] FILE...     parse throughput in MB/s
//! vtreplay --bench --synthetic ascii     built-in corpora: ascii, sgr, unicode
//! vtreplay --bench-resize FILE...        time of a resize (reflow) with full scrollback
//!
//! options: --cols N (80) --rows N (24) --scrollback N (10000) --chunk N (65536)
//!          --secs S (bench time per input, 2) --stats (ignored-sequence counts)
//! ```
//!
//! Recordings are raw output streams, e.g. from `script -q out.bin cmd` (macOS)
//! or `script -q -c cmd out.bin` (Linux). `tests/corpus/` has small ones.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use patter_vt::{GridSize, NoHost, TermOptions, Terminal, debug};

struct Opts {
    cols: u16,
    rows: u16,
    scrollback: usize,
    chunk: usize,
    secs: f64,
    bench: bool,
    bench_resize: bool,
    stats: bool,
    synthetic: Vec<String>,
    files: Vec<String>,
}

fn parse_args() -> Result<Opts, String> {
    let mut o = Opts {
        cols: 80,
        rows: 24,
        scrollback: 10_000,
        chunk: 65536,
        secs: 2.0,
        bench: false,
        bench_resize: false,
        stats: false,
        synthetic: Vec::new(),
        files: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut num = |name: &str| -> Result<f64, String> {
            it.next().and_then(|v| v.parse().ok()).ok_or_else(|| format!("{name} needs a number"))
        };
        match a.as_str() {
            "--cols" => o.cols = num("--cols")? as u16,
            "--rows" => o.rows = num("--rows")? as u16,
            "--scrollback" => o.scrollback = num("--scrollback")? as usize,
            "--chunk" => o.chunk = (num("--chunk")? as usize).max(1),
            "--secs" => o.secs = num("--secs")?,
            "--bench" => o.bench = true,
            "--bench-resize" => o.bench_resize = true,
            "--stats" => o.stats = true,
            "--synthetic" => o.synthetic.push(it.next().ok_or("--synthetic needs a name")?),
            "-h" | "--help" => {
                println!(
                    "usage: vtreplay [--bench] [--synthetic ascii|sgr|unicode] [--cols N] [--rows N] [--scrollback N] [--chunk N] [--secs S] [--stats] FILE..."
                );
                std::process::exit(0);
            }
            f if !f.starts_with("--") => o.files.push(f.to_string()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    if o.files.is_empty() && o.synthetic.is_empty() {
        return Err("no input (give files or --synthetic NAME)".into());
    }
    Ok(o)
}

fn main() -> ExitCode {
    let o = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("vtreplay: {e}");
            return ExitCode::from(2);
        }
    };
    let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
    for name in &o.synthetic {
        match synthetic(name) {
            Some(data) => inputs.push((format!("synthetic:{name}"), data)),
            None => {
                eprintln!("vtreplay: unknown synthetic corpus {name} (ascii, sgr, unicode)");
                return ExitCode::from(2);
            }
        }
    }
    for f in &o.files {
        match std::fs::read(f) {
            Ok(d) => inputs.push((f.clone(), d)),
            Err(e) => {
                eprintln!("vtreplay: {f}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    for (name, data) in &inputs {
        if o.bench_resize {
            bench_resize(&o, name, data);
        } else if o.bench {
            bench(&o, name, data);
        } else {
            replay(&o, name, data);
        }
    }
    ExitCode::SUCCESS
}

fn new_term(o: &Opts) -> Terminal {
    let opts = TermOptions { scrollback_lines: o.scrollback, ..Default::default() };
    Terminal::new(GridSize::new(o.cols, o.rows), opts)
}

fn replay(o: &Opts, name: &str, data: &[u8]) {
    let mut t = new_term(o);
    for chunk in data.chunks(o.chunk) {
        t.advance(chunk, &mut NoHost);
    }
    println!("== {name} ({} bytes)", data.len());
    print!("{}", debug::snapshot(&t));
    if o.stats {
        print_stats(&t);
    }
}

fn print_stats(t: &Terminal) {
    let s = t.stats();
    println!("ignored sequences: {}", s.ignored);
    for (k, v) in &s.ignored_kinds {
        println!("  {v:>8}  {k}");
    }
}

fn bench(o: &Opts, name: &str, data: &[u8]) {
    let mut t = new_term(o);
    // Warm up (fills scrollback so steady state includes row recycling).
    for chunk in data.chunks(o.chunk) {
        t.advance(chunk, &mut NoHost);
    }
    let budget = Duration::from_secs_f64(o.secs);
    let start = Instant::now();
    let mut bytes = 0usize;
    while start.elapsed() < budget {
        for chunk in data.chunks(o.chunk) {
            t.advance(chunk, &mut NoHost);
        }
        bytes += data.len();
    }
    let secs = start.elapsed().as_secs_f64();
    println!(
        "{name:<32} {:>9.1} MB/s  ({} bytes x {} passes, {}x{}, scrollback {})",
        bytes as f64 / secs / 1e6,
        data.len(),
        bytes / data.len().max(1),
        o.cols,
        o.rows,
        o.scrollback
    );
    if o.stats {
        print_stats(&t);
    }
}

/// Fills the terminal (and its scrollback, repeating the input), then
/// resizes back and forth by a few columns, as a window drag does: each
/// resize reflows every row (M8).
fn bench_resize(o: &Opts, name: &str, data: &[u8]) {
    let mut t = new_term(o);
    while t.primary_screen().scrollback().len() < o.scrollback && !data.is_empty() {
        let before = t.primary_screen().scrollback().len();
        t.advance(data, &mut NoHost);
        if t.primary_screen().scrollback().len() == before {
            break;
        }
    }
    let rows = t.primary_screen().scrollback().len() + o.rows as usize;
    let budget = Duration::from_secs_f64(o.secs);
    let start = Instant::now();
    let (mut n, mut worst) = (0u32, Duration::ZERO);
    while start.elapsed() < budget {
        let w = o.cols - (n % 7) as u16 - 1;
        let t0 = Instant::now();
        t.resize(GridSize::new(w.max(2), o.rows));
        worst = worst.max(t0.elapsed());
        n += 1;
    }
    let per = start.elapsed().as_secs_f64() / n.max(1) as f64;
    println!(
        "{name:<32} {:>7.2} ms per resize, worst {:.2} ms  ({n} resizes, {rows} rows, {}x{})",
        per * 1e3,
        worst.as_secs_f64() * 1e3,
        o.cols,
        o.rows
    );
}

/// A small deterministic generator, so corpora are the same on every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const SIZE: usize = 16 << 20;

/// Built-in corpora of about 16 MB.
fn synthetic(name: &str) -> Option<Vec<u8>> {
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    let mut out = Vec::with_capacity(SIZE + 256);
    match name {
        // Plain text lines like `cat` of source code: 0 to 100 printable
        // characters, then CR LF (what the tty's onlcr makes of LF).
        "ascii" => {
            while out.len() < SIZE {
                let n = r.below(101);
                for _ in 0..n {
                    out.push(b' ' + r.below(95) as u8);
                }
                out.extend_from_slice(b"\r\n");
            }
        }
        // Syntax-highlighted text: a color change every few characters.
        "sgr" => {
            while out.len() < SIZE {
                let words = r.below(12);
                for _ in 0..words {
                    match r.below(6) {
                        0 => out.extend_from_slice(b"\x1b[0m"),
                        1 => out.extend_from_slice(format!("\x1b[38;5;{}m", r.below(256)).as_bytes()),
                        2 => out.extend_from_slice(format!("\x1b[1;{}m", 30 + r.below(8)).as_bytes()),
                        3 => out.extend_from_slice(
                            format!("\x1b[38;2;{};{};{}m", r.below(256), r.below(256), r.below(256)).as_bytes(),
                        ),
                        _ => {}
                    }
                    for _ in 0..1 + r.below(8) {
                        out.push(b'a' + r.below(26) as u8);
                    }
                    out.push(b' ');
                }
                out.extend_from_slice(b"\x1b[m\r\n");
            }
        }
        // Mixed scripts: CJK, accents, emoji, box drawing.
        "unicode" => {
            const WORDS: &[&str] = &[
                "中文字符",
                "naïve",
                "e\u{301}te\u{301}",
                "😀👍🏽",
                "🇩🇪",
                "─┼─│",
                "Ελληνικά",
                "Кириллица",
                "ascii",
                "한국어",
            ];
            while out.len() < SIZE {
                for _ in 0..r.below(8) {
                    out.extend_from_slice(WORDS[r.below(WORDS.len() as u64) as usize].as_bytes());
                    out.push(b' ');
                }
                out.extend_from_slice(b"\r\n");
            }
        }
        _ => return None,
    }
    Some(out)
}
