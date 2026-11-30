//! Replays every recording in `tests/corpus/` at 80×24 and compares the screen
//! with the checked-in `<name>.snap`. For full-screen programs the replay stops
//! just before they leave the alternate screen (the last `CSI ? 1049 l`, and a
//! clear right before it), so the snapshot shows what they drew. `BLESS=1` rewrites the snapshots; look at
//! every changed one before committing it.

use patter_vt::debug::snapshot;
use patter_vt::{GridSize, NoHost, TermOptions, Terminal};

#[test]
fn corpus_final_screens() {
    let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/corpus"));
    let bless = std::env::var_os("BLESS").is_some();
    let mut failures = Vec::new();
    let mut n = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        n += 1;
        let mut data = std::fs::read(&path).unwrap();
        let leave = b"\x1b[?1049l";
        if let Some(i) = data.windows(leave.len()).rposition(|w| w == leave) {
            data.truncate(i);
            // Programs often clear the screen just before leaving (tmux does).
            let clear = b"\x1b[2J";
            let from = i.saturating_sub(200);
            if let Some(j) = data[from..].windows(clear.len()).rposition(|w| w == clear) {
                data.truncate(from + j);
            }
        }
        let mut t = Terminal::new(GridSize::new(80, 24), TermOptions::default());
        for chunk in data.chunks(4096) {
            t.advance(chunk, &mut NoHost);
        }
        let got = snapshot(&t);
        let snap = path.with_extension("snap");
        if bless {
            std::fs::write(&snap, &got).unwrap();
            continue;
        }
        let want = std::fs::read_to_string(&snap).unwrap_or_default();
        if got != want {
            failures.push(format!("{}: differs from {} (BLESS=1 to rewrite)\n{got}", path.display(), snap.display()));
        }
    }
    assert!(n >= 5, "corpus missing");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `debug::ansi` round-trips: replaying its output into a fresh terminal gives
/// the same text and attributes for every corpus screen.
#[test]
fn ansi_rendering_round_trips() {
    use patter_vt::debug::{ansi, screen_text};
    let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/corpus"));
    let attrs = |s: &str| s.lines().filter(|l| l.starts_with("attrs")).map(String::from).collect::<Vec<_>>();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        let mut t = Terminal::new(GridSize::new(80, 24), TermOptions::default());
        t.advance(&std::fs::read(&path).unwrap(), &mut NoHost);
        let rendered = ansi(&t);
        let mut u = Terminal::new(GridSize::new(80, 24), TermOptions::default());
        u.advance(rendered.trim_end_matches('\n').replace('\n', "\r\n").as_bytes(), &mut NoHost);
        assert_eq!(screen_text(&u), screen_text(&t), "{}", path.display());
        assert_eq!(attrs(&snapshot(&u)), attrs(&snapshot(&t)), "{}", path.display());
    }
}
