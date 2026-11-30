//! Differential test of the parser against the `vte` crate (`PLAN.md` 13.1).
//!
//! Both parsers see the same bytes; their action streams are normalised to a
//! common form and must be equal. The intentional differences (listed in
//! `design/decisions.md`, D-17) are handled here, each in one place:
//!
//! 1. DEL (0x7F) in the ground state: vte prints it, patter ignores it.
//! 2. Parameter limits: vte allows 32 values in total, patter 32 parameters of
//!    up to 8 values each. Sequences over either limit are not compared.
//! 3. DCS payload bytes 0x7F and >= 0x80: vte drops them (and treats 0x9C as
//!    ST), patter keeps them. Compared without those bytes.
//! 4. OSC with more than 16 parameters: vte drops the rest. Not compared.
//!
//! Two inputs are not generated because the streams cannot be normalised:
//! raw C1 bytes 0x80..=0x9F (vte executes them, patter prints U+FFFD) and
//! `ESC k` (patter's title string, vte's ESC dispatch followed by prints).

use patter_vt::parser::{Params, Parser, Perform};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ev {
    Print(char),
    Exec(u8),
    Csi(Vec<Vec<u16>>, Vec<u8>, u8),
    Esc(Vec<u8>, u8),
    Osc(Vec<u8>, bool),
    Dcs(Vec<Vec<u16>>, Vec<u8>, u8, Vec<u8>),
    /// A sequence over a limit on either side: not compared.
    Skipped,
}

fn dcs_data(data: &[u8]) -> Vec<u8> {
    data.iter().copied().filter(|b| *b < 0x7f).collect()
}

#[derive(Default)]
struct Ours(Vec<Ev>);

impl Perform for Ours {
    fn print(&mut self, c: char) {
        self.0.push(Ev::Print(c));
    }
    fn execute(&mut self, byte: u8) {
        self.0.push(Ev::Exec(byte));
    }
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8) {
        let p: Vec<Vec<u16>> = params.iter().map(|s| s.to_vec()).collect();
        if params.truncated() || p.iter().map(Vec::len).sum::<usize>() > 32 {
            self.0.push(Ev::Skipped);
        } else {
            self.0.push(Ev::Csi(p, intermediates.to_vec(), final_byte));
        }
    }
    fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8) {
        self.0.push(Ev::Esc(intermediates.to_vec(), final_byte));
    }
    fn osc_dispatch(&mut self, data: &[u8], bell: bool) {
        if data.iter().filter(|b| **b == b';').count() >= 16 {
            self.0.push(Ev::Skipped);
        } else {
            self.0.push(Ev::Osc(data.to_vec(), bell));
        }
    }
    fn dcs_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8, data: &[u8]) {
        let p: Vec<Vec<u16>> = params.iter().map(|s| s.to_vec()).collect();
        if params.truncated() || p.iter().map(Vec::len).sum::<usize>() > 32 {
            self.0.push(Ev::Skipped);
        } else {
            self.0.push(Ev::Dcs(p, intermediates.to_vec(), final_byte, dcs_data(data)));
        }
    }
}

/// A DCS being collected from vte's hook/put/unhook: params, intermediates,
/// final byte, ignore flag, data.
type PendingDcs = (Vec<Vec<u16>>, Vec<u8>, u8, bool, Vec<u8>);

#[derive(Default)]
struct Theirs {
    ev: Vec<Ev>,
    dcs: Option<PendingDcs>,
}

fn vte_params(params: &vte::Params) -> Vec<Vec<u16>> {
    params.iter().map(|s| s.to_vec()).collect()
}

impl vte::Perform for Theirs {
    fn print(&mut self, c: char) {
        if c != '\x7f' {
            self.ev.push(Ev::Print(c)); // difference 1
        }
    }
    fn execute(&mut self, byte: u8) {
        self.ev.push(Ev::Exec(byte));
    }
    fn csi_dispatch(&mut self, params: &vte::Params, intermediates: &[u8], ignore: bool, action: char) {
        let p = vte_params(params);
        if ignore || p.iter().any(|s| s.len() > 8) || p.len() > 32 {
            // vte's ignore flag also covers too many intermediates, which
            // patter does not dispatch at all; only parameter overflow
            // reaches both sides as Skipped.
            if ignore && intermediates.len() >= 2 && !params_full(&p) {
                return;
            }
            self.ev.push(Ev::Skipped);
            return;
        }
        self.ev.push(Ev::Csi(p, intermediates.to_vec(), action as u8));
    }
    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if !ignore {
            self.ev.push(Ev::Esc(intermediates.to_vec(), byte));
        }
    }
    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        if params.len() >= 16 {
            self.ev.push(Ev::Skipped);
            return;
        }
        self.ev.push(Ev::Osc(params.join(&b';'), bell_terminated));
    }
    fn hook(&mut self, params: &vte::Params, intermediates: &[u8], ignore: bool, action: char) {
        self.dcs = Some((vte_params(params), intermediates.to_vec(), action as u8, ignore, Vec::new()));
    }
    fn put(&mut self, byte: u8) {
        if let Some(d) = &mut self.dcs {
            d.4.push(byte);
        }
    }
    fn unhook(&mut self) {
        if let Some((p, inter, f, ignore, data)) = self.dcs.take() {
            if ignore && inter.len() >= 2 && !params_full(&p) {
                return;
            }
            if ignore || p.iter().any(|s| s.len() > 8) || p.len() > 32 {
                self.ev.push(Ev::Skipped);
            } else {
                self.ev.push(Ev::Dcs(p, inter, f, dcs_data(&data)));
            }
        }
    }
}

/// True if vte's parameter storage overflowed (32 values in total).
fn params_full(p: &[Vec<u16>]) -> bool {
    p.iter().map(Vec::len).sum::<usize>() >= 32
}

/// Runs both parsers (ours in `chunks`) and compares the normalised streams.
fn compare(name: &str, bytes: &[u8], chunks: &[usize]) -> Result<usize, String> {
    let mut ours = Ours::default();
    let mut p = Parser::default();
    let mut at = 0;
    for &c in chunks {
        let end = (at + c).min(bytes.len());
        p.advance(&bytes[at..end], &mut ours);
        at = end;
    }
    p.advance(&bytes[at..], &mut ours);

    let mut theirs = Theirs::default();
    let mut v = vte::Parser::new();
    v.advance(&mut theirs, bytes);

    let mut a = ours.0;
    let mut b = theirs.ev;
    // Skipped markers can differ in number (vte splits one overflow into
    // several ignores in some states); collapse runs.
    a.dedup_by(|x, y| *x == Ev::Skipped && *y == Ev::Skipped);
    b.dedup_by(|x, y| *x == Ev::Skipped && *y == Ev::Skipped);
    if a == b {
        return Ok(a.len());
    }
    let first = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let lo = first.saturating_sub(3);
    Err(format!(
        "{name}: first difference at event {first}\n  ours:   {:?}\n  theirs: {:?}\n  input: {:?}",
        &a[lo..(first + 3).min(a.len())],
        &b[lo..(first + 3).min(b.len())],
        String::from_utf8_lossy(bytes).chars().take(400).collect::<String>()
    ))
}

#[test]
fn corpus_matches_vte() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/corpus");
    let mut files = 0;
    let mut events = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "bin") {
            let data = std::fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            events += compare(&name, &data, &[]).unwrap();
            // Split into small chunks: state must carry across calls.
            events += compare(&name, &data, &[1, 2, 3, 5, 7, 11, 13, 17, 64, 1]).unwrap();
            files += 1;
        }
    }
    assert!(files >= 5, "corpus missing");
    assert!(events > 1000);
}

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

const PIECES: &[&[u8]] = &[
    b"\x1b",
    b"\x1b[",
    b"\x1b[?",
    b"\x1b]",
    b"\x1bP",
    b"\x1b\\",
    b"\x1b_",
    b"\x1b^",
    b"\x1bX",
    b"\x07",
    b";",
    b":",
    b"\x18",
    b"\x1a",
    b"\x7f",
    b"$",
    b" ",
    b"#",
    b"(",
    b"m",
    b"H",
    b"q",
    b"p",
    b"0123456789",
];

fn random_stream(r: &mut Rng, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        match r.below(10) {
            0..=3 => out.extend_from_slice(PIECES[r.below(PIECES.len() as u64) as usize]),
            4..=6 => out.push(r.below(0x80) as u8),
            7 => {
                // A valid non-ASCII character without a 0x9C byte (difference 3).
                let c = loop {
                    let cp = 0x80 + r.below(0x2_0000) as u32;
                    if let Some(c) = char::from_u32(cp) {
                        let mut b = [0; 4];
                        if !c.encode_utf8(&mut b).as_bytes().contains(&0x9c) {
                            break c;
                        }
                    }
                };
                let mut b = [0; 4];
                out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            }
            8 => out.push(0xa0 + r.below(0x60) as u8), // invalid UTF-8 (not C1)
            _ => out.extend((0..r.below(5)).map(|_| b'0' + r.below(10) as u8)),
        }
        // Never `ESC k` (not normalisable); controls may come between the
        // ESC and the `k`, so `k` is not generated at all.
        out.retain(|b| *b != b'k');
    }
    out
}

#[test]
fn random_streams_match_vte() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    let mut failures = Vec::new();
    for i in 0..3000 {
        let len = 1 + r.below(600) as usize;
        let s = random_stream(&mut r, len);
        let chunks: Vec<usize> = (0..8).map(|_| 1 + r.below(40) as usize).collect();
        if let Err(e) = compare(&format!("random #{i}"), &s, &chunks) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{} of 3000 differ; first:\n{}", failures.len(), failures[0]);
}
