//! Review (2026-12-04, system calls): `MappedFile` (D-139) promises "the
//! file's bytes as they were when it was opened", from a safe `open`, and
//! its module docs say font files are never cut short in place. `cp` does
//! exactly that: BSD's and GNU's `cp` open an existing destination with
//! `O_TRUNC` and write it again, so `cp Newer.ttf ~/Library/Fonts/Font.ttf`
//! (or `~/.local/share/fonts/`) while patter runs cuts the mapped file to
//! nothing first and then rewrites it.
//!
//! Both tests fail on Linux (and pass on macOS, whose private mappings keep
//! a page as it was when the file changes under it: XNU's copy-delay
//! objects push the old page into the mapping's shadow first, and a
//! truncation leaves the pages already shadowed readable). Linux's
//! `mmap(2)`: a private mapping shows changes made to the file after the
//! call to pages not yet copied, and "SIGBUS: attempted access to a page
//! of the buffer that lies beyond the end of the mapped file". Not run on
//! Linux by the reviewer (as asked); `cargo test -p patter-pty --test map`
//! there.

#![cfg(unix)]

use std::io::{Seek, Write};
use std::os::unix::process::ExitStatusExt;

use patter_pty::MappedFile;

fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("patter-review-map-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Run by `a_file_cut_short_in_place_does_not_kill_the_process` in a child
/// process: maps a file, cuts it short as `cp` over it does (opened with
/// `O_TRUNC`), and reads the mapped bytes, as the font code does when it
/// next rasterizes a glyph from that face.
#[test]
fn map_truncate_helper() {
    let Some(path) = std::env::var_os("PATTER_REVIEW_MAP_TRUNCATE") else { return };
    let m = MappedFile::open(&path).unwrap();
    // Mapped on macOS (whose mappings keep the bytes opened); read into
    // memory on Linux, where the file is writable by this process.
    assert_eq!(m.is_mapped(), cfg!(target_os = "macos"));
    // `cp` over the file: opened for writing with O_TRUNC, rewritten.
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(b"short").unwrap();
    drop(f);
    // A glyph's outline near the end of the old file.
    let sum: u64 = m.bytes().iter().map(|&b| u64::from(b)).sum();
    println!("MAP-SURVIVED {sum}");
}

/// What is wrong: a mapped file cut short by another process makes any
/// read of a page past its new end raise SIGBUS, and the process (patter,
/// every window) dies. The SAFETY comment on `bytes` ("a live mapping of
/// `len` readable bytes until `self` is dropped") does not hold then, and
/// `open` is a safe function: memmap2 makes the same call `unsafe` for this
/// reason.
#[test]
fn a_file_cut_short_in_place_does_not_kill_the_process() {
    let path = temp("cut", &vec![7u8; 256 * 1024]);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "map_truncate_helper", "--nocapture", "--test-threads=1"])
        .env("PATTER_REVIEW_MAP_TRUNCATE", &path)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.signal().is_none() && stdout.contains("MAP-SURVIVED"),
        "the reader died ({:?}, signal {:?}) when the mapped file was cut short:\n{stdout}",
        out.status,
        out.status.signal(),
    );
}

/// What is wrong: `bytes` says "the file's bytes as they were when it was
/// opened", but a private mapping shows what another process writes into
/// the file in place (any page this process has not written, which is
/// every page: the mapping is read-only). A font rewritten in place (`cp`
/// of another version over it) changes under a parsed `FontData` whose
/// table offsets were checked against the old bytes; and a `&[u8]` whose
/// contents change behind it is not something safe Rust may hand out.
#[test]
fn the_bytes_stay_as_they_were_when_opened() {
    let old: Vec<u8> = (0..64 * 1024u32).map(|i| (i % 251) as u8).collect();
    let path = temp("rewrite", &old);
    let m = MappedFile::open(&path).unwrap();
    // Mapped on macOS (whose mappings keep the bytes opened); read into
    // memory on Linux, where the file is writable by this process.
    assert_eq!(m.is_mapped(), cfg!(target_os = "macos"));
    // Rewritten in place, the same length (no truncation, so no SIGBUS).
    let mut f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    f.seek(std::io::SeekFrom::Start(0)).unwrap();
    f.write_all(&vec![0xAAu8; old.len()]).unwrap();
    f.sync_all().unwrap();
    drop(f);
    let same = m.bytes() == &old[..];
    let _ = std::fs::remove_file(&path);
    assert!(same, "the mapped bytes changed when another writer rewrote the file in place");
}
