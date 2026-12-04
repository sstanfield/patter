//! Helpers shared by the screen snapshot tests.
#![allow(dead_code)]

use patter_vt::debug::snapshot;
use patter_vt::{ClipboardKind, GridSize, Host, TermOptions, Terminal};

/// A host that records everything.
#[derive(Default)]
pub struct Rec {
    pub replies: Vec<u8>,
    pub titles: Vec<String>,
    pub bells: usize,
    pub cwd: Vec<String>,
    pub clipboard: Vec<(ClipboardKind, Vec<u8>)>,
    pub clipboard_content: Option<Vec<u8>>,
    pub palette_changes: usize,
    pub px: Option<(u32, u32)>,
}

impl Rec {
    pub fn reply(&self) -> String {
        String::from_utf8_lossy(&self.replies).replace('\x1b', "^[")
    }
}

impl Host for Rec {
    fn write_to_pty(&mut self, bytes: &[u8]) {
        self.replies.extend_from_slice(bytes);
    }
    fn bell(&mut self) {
        self.bells += 1;
    }
    fn set_title(&mut self, title: &str) {
        self.titles.push(title.to_string());
    }
    fn set_cwd(&mut self, uri: &str) {
        self.cwd.push(uri.to_string());
    }
    fn clipboard_store(&mut self, kind: ClipboardKind, data: &[u8]) {
        self.clipboard.push((kind, data.to_vec()));
    }
    fn clipboard_load(&mut self, _kind: ClipboardKind, _end: &'static [u8]) -> Option<Vec<u8>> {
        self.clipboard_content.clone()
    }
    fn palette_changed(&mut self) {
        self.palette_changes += 1;
    }
    fn report_window_size_px(&mut self) -> Option<(u32, u32)> {
        self.px
    }
}

pub fn term(cols: u16, rows: u16) -> Terminal {
    Terminal::new(GridSize::new(cols, rows), TermOptions::default())
}

pub fn term_with(cols: u16, rows: u16, opts: TermOptions) -> Terminal {
    Terminal::new(GridSize::new(cols, rows), opts)
}

/// Feeds `input` to a fresh `cols`×`rows` terminal and returns the snapshot.
pub fn snap(input: &[u8], cols: u16, rows: u16) -> String {
    let mut t = term(cols, rows);
    t.advance(input, &mut Rec::default());
    snapshot(&t)
}

/// Feeds `input` and returns the replies the terminal sent (ESC shown as `^[`).
pub fn replies(input: &[u8]) -> String {
    let mut t = term(10, 4);
    let mut h = Rec::default();
    t.advance(input, &mut h);
    h.reply()
}

/// Compares with a readable diff on failure. Leading/trailing newlines of
/// `expected` are ignored, so expectations can be written as indented blocks.
#[track_caller]
pub fn check(actual: String, expected: &str) {
    let exp: String = expected.trim().lines().map(|l| l.trim_start()).collect::<Vec<_>>().join("\n") + "\n";
    if actual != exp {
        panic!("snapshot mismatch\n--- expected\n{exp}--- actual\n{actual}");
    }
}
