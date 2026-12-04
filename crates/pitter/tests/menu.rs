//! The menu, the Help and About (D-129): drawn with characters into the
//! outer terminal, driven with its keys and mouse reports as a user's
//! terminal sends them. What is expected is written by hand.

mod common;

use std::time::{Duration, Instant};

use common::*;
use patter_vt::Color;

const SH: &str = "shell = \"/bin/sh\"\n";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Pumps until `f` holds.
fn wait_until(t: &mut Tty, what: &str, f: impl Fn(&Tty) -> bool) {
    let until = Instant::now() + TIMEOUT;
    while !f(t) {
        assert!(Instant::now() < until, "waiting for {what}; the screen:\n{}", t.text());
        t.pump(Duration::from_millis(20));
    }
}

/// The menu's rows as they are drawn with its top left corner at column
/// `x`: 35 columns inside (the longest label, three blanks, the longest
/// keys), the leader in its bottom edge.
fn menu_rows(x: usize) -> Vec<String> {
    let pad = " ".repeat(x);
    let entry = |label: &str, keys: &str| format!("{pad}│ {label:<w$}{keys} │", w = 35 - keys.len());
    let sep = format!("{pad}├{}┤", "─".repeat(37));
    vec![
        format!("{pad}┌ pitter {}┐", "─".repeat(29)),
        entry("Copy", "Ctrl+A y"),
        entry("Paste Selection", ""),
        entry("Select All", "Ctrl+Shift+A"),
        entry("Find…", "Ctrl+A /"),
        entry("Copy Mode", "Ctrl+A ["),
        sep.clone(),
        entry("Split Right", "Ctrl+A %"),
        entry("Split Down", "Ctrl+A \""),
        entry("Zoom Pane", "Ctrl+A z"),
        entry("Close Pane", "Ctrl+A x"),
        sep.clone(),
        entry("New Window", "Ctrl+A c"),
        entry("Next Window", "Ctrl+A n"),
        entry("Previous Window", "Ctrl+A p"),
        sep.clone(),
        entry("Clear Scrollback", ""),
        entry("Reset Terminal", ""),
        entry("Reload Configuration", "Ctrl+A r"),
        entry("Detach", "Ctrl+A d"),
        sep,
        entry("Help", "Ctrl+A ?"),
        entry("About pitter", ""),
        format!("{pad}└ leader Ctrl+A {}┘", "─".repeat(22)),
    ]
}

fn start(name: &str) -> (Server, Tty) {
    let srv = Server::with_config(name, SH);
    let mut t = srv.tty(&["new", "-s", "m"], (60, 30));
    t.wait_for("[m] 1:sh*");
    t.send(b"clear\r");
    t.wait_for_row(0, "$");
    (srv, t)
}

fn menu_open(t: &Tty) -> bool {
    t.text().contains("┌ pitter ─")
}

/// A right click opens the menu at the pointer, every entry with its keys
/// as bound; letting the button go where it was pressed chooses nothing; a
/// click on an entry runs it and closes the menu.
#[test]
fn a_right_click_opens_the_menu_and_a_click_runs_an_entry() {
    let (_srv, mut t) = start("menuclick");
    // Pressed at column 5, row 2 (1-based): the corner there.
    t.send(b"\x1b[<2;5;2M\x1b[<2;5;2m");
    wait_until(&mut t, "the menu", menu_open);
    let want = menu_rows(4);
    let got = rows(&t.text());
    for (i, w) in want.iter().enumerate() {
        assert_eq!(got[1 + i].trim_end(), w.trim_end(), "row {}; the screen:\n{}", 1 + i, t.text());
    }
    // Copy and Paste Selection cannot be done (nothing selected): dim.
    let row = t.term.display_row(2);
    assert_eq!(row.cell(6).fg, Color::indexed(8), "Copy is dim");
    // A click on Split Right (row 9, 1-based).
    t.send(b"\x1b[<0;12;9M\x1b[<0;12;9m");
    t.wait_for_row(0, &format!("{:<30}│$", "$"));
    assert!(!menu_open(&t), "closed:\n{}", t.text());
}

/// `leader m` opens the menu in the middle; the arrows move over what can
/// be done, the selection in the status row's colours; Enter runs it;
/// Escape closes the menu with nothing done.
#[test]
fn the_menu_from_the_keyboard() {
    let (_srv, mut t) = start("menukeys");
    t.send(b"\x01m");
    wait_until(&mut t, "the menu", menu_open);
    // Centred: (60 - 39) / 2 = 10 columns in, (30 - 24) / 2 = 3 rows down.
    assert_eq!(rows(&t.text())[3], menu_rows(10)[0]);
    // Down five times: Select All, Find, Copy Mode, Split Right, Split Down
    // (Copy and Paste Selection are passed over).
    for _ in 0..5 {
        t.send(b"\x1b[B");
    }
    wait_until(&mut t, "Split Down selected", |t| t.term.display_row(11).cell(12).bg == Color::indexed(2));
    t.send(b"\r");
    t.wait_for_row(14, &"─".repeat(60));
    assert!(!menu_open(&t));
    // Escape: nothing.
    t.send(b"\x01m");
    wait_until(&mut t, "the menu", menu_open);
    t.send(b"\x1b");
    wait_until(&mut t, "the menu closed", |t| !menu_open(t));
    t.wait_for_row(14, &"─".repeat(60));
}

/// `leader ?`: the Help fills the terminal and scrolls a page with PgDn;
/// q closes it.
#[test]
fn the_help_fills_the_terminal_and_scrolls() {
    let (_srv, mut t) = start("menuhelp");
    t.send(b"\x01?");
    t.wait_for("q: close");
    let got = rows(&t.text());
    let title = format!("┌ pitter {VERSION} help ");
    assert!(got[0].starts_with(&title), "{}", got[0]);
    // Wider than the terminal: it goes on below, at a blank.
    assert_eq!(got[1], format!("│ {:<56} │", "The leader is Ctrl+A: press it, let go, then the next"));
    assert_eq!(got[2], format!("│ {:<56} │", "  key."));
    assert!(got[29].contains("q: close  1–28 of "), "{}", got[29]);
    t.send(b"\x1b[6~"); // PageDown
    t.wait_for("29–56 of ");
    t.send(b"q");
    t.wait_for_row(29, "[m] 1:sh*");
    assert!(!t.text().contains("q: close"));
}

/// About: a box with the version, the server and this terminal; any key
/// closes it. Chosen from the menu (End: its last entry).
#[test]
fn about_from_the_menu() {
    let (srv, mut t) = start("menuabout");
    t.send(b"\x01m");
    wait_until(&mut t, "the menu", menu_open);
    t.send(b"\x1b[F"); // End
    t.send(b"\r");
    t.wait_for(&format!("pitter {VERSION}"));
    let text = t.text();
    assert!(text.contains("┌ About pitter "), "{text}");
    // The box's rows, a value that went on below joined to its row (a
    // long path wraps).
    let mut about: Vec<String> = Vec::new();
    for r in rows(&text) {
        let Some(inner) = r.trim().strip_prefix("│ ").and_then(|r| r.strip_suffix(" │")) else { continue };
        let inner = inner.trim_end();
        match (inner.strip_prefix(&" ".repeat(15)), about.last_mut()) {
            (Some(more), Some(last)) => last.push_str(more),
            _ => about.push(inner.to_string()),
        }
    }
    let row = |label: &str| about.iter().find(|r| r.starts_with(label)).cloned().unwrap_or_default();
    let socket = srv.socket.display().to_string();
    let home = std::env::var("HOME").unwrap_or_default();
    let socket = match socket.strip_prefix(&home) {
        Some(rest) if !home.is_empty() && rest.starts_with('/') => format!("~{rest}"),
        _ => socket,
    };
    assert_eq!(row("Socket"), format!("Socket         {socket}"), "{text}");
    assert_eq!(row("Sessions"), "Sessions       1: 1 window, 1 pane", "{text}");
    assert!(row("This terminal").starts_with("This terminal  60 x 30, "), "{text}");
    t.send(b"x");
    wait_until(&mut t, "About closed", |t| !t.text().contains("About pitter"));
    t.wait_for_row(0, "$");
}

/// A program that has the mouse gets the right button; Shift+right click
/// opens the menu over it (as in patter). A right click on the status row
/// opens it too.
#[test]
fn a_program_with_the_mouse_keeps_the_right_button() {
    let (_srv, mut t) = start("menuprog");
    t.send(b"clear; printf '\\033[?1000h\\033[?1006hRE''ADY\\n'; stty raw -echo; head -c 9 | od -An -c; stty sane\r");
    t.wait_for("READY");
    t.settle(Duration::from_millis(300)); // `stty` has run
    let squeezed = |t: &Tty| t.text().split_whitespace().collect::<String>();
    t.send(b"\x1b[<2;5;3M");
    wait_until(&mut t, "the press to the program", |t| squeezed(t).contains("033[<2;5;3M"));
    assert!(!menu_open(&t));
    t.send(b"\x1b[<2;5;3m");
    // Shift (4) with the right button (2).
    t.send(b"\x1b[<6;5;3M\x1b[<6;5;3m");
    wait_until(&mut t, "the menu over the program", menu_open);
    t.send(b"\x1b");
    wait_until(&mut t, "closed", |t| !menu_open(t));
    // The status row (row 30): the menu, above the pointer.
    t.send(b"\x1b[<2;3;30M\x1b[<2;3;30m");
    wait_until(&mut t, "the menu from the status row", menu_open);
    assert_eq!(rows(&t.text())[6], menu_rows(2)[0], "its bottom edge on the pointer's row:\n{}", t.text());
}

/// Ctrl+click opens the menu too (macOS's secondary click, which patter
/// and other Mac terminals report as the left button with Ctrl): at the
/// pointer, with nothing selected; held, moved onto an entry and let go,
/// it runs the entry.
#[test]
fn ctrl_click_opens_the_menu() {
    let (_srv, mut t) = start("menuctrl");
    // Left (0) with Ctrl (16), pressed and let go at column 5, row 2.
    t.send(b"\x1b[<16;5;2M\x1b[<16;5;2m");
    wait_until(&mut t, "the menu", menu_open);
    assert_eq!(rows(&t.text())[1], menu_rows(4)[0]);
    t.send(b"\x1b");
    wait_until(&mut t, "closed", |t| !menu_open(t));
    // Held: onto Split Right (row 9), let go there.
    t.send(b"\x1b[<16;5;2M\x1b[<48;12;9M\x1b[<16;12;9m");
    t.wait_for_row(0, &format!("{:<30}│$", "$"));
    assert!(!menu_open(&t));
}

/// The menu in a terminal smaller than it (D-129's Later list: never
/// tried): 24 columns by 10 rows. It fits inside, keys cut only when
/// they do not fit; ▼ says there is more; End scrolls to the last entry
/// (▲ then), and Enter runs it.
#[test]
fn the_menu_in_a_small_terminal() {
    let srv = Server::with_config("menusmall", SH);
    let mut t = srv.tty(&["new", "-s", "m"], (24, 10));
    t.wait_for("[m] 1:sh*");
    t.send(b"\x01m");
    wait_until(&mut t, "the menu", |t| t.text().contains("┌ pitter"));
    let got = rows(&t.text());
    assert_eq!(got[0], format!("┌ pitter {}┐", "─".repeat(14)), "{}", t.text());
    assert_eq!(got[1], "│ Copy        Ctrl+A y │");
    assert_eq!(got[3], "│ Select All Ctrl+Shi… │", "cut, one blank before");
    assert_eq!(got[7], "│ Split Right Ctrl+A % │", "fits with one blank");
    assert_eq!(got[9], format!("└ leader Ctrl+A {}▼┘", "─".repeat(6)));
    t.send(b"\x1b[F"); // End: About pitter
    wait_until(&mut t, "scrolled", |t| rows(&t.text())[0].ends_with("▲┐"));
    let got = rows(&t.text());
    assert_eq!(got[8], "│ About pitter         │", "{}", t.text());
    t.send(b"\r");
    wait_until(&mut t, "About", |t| t.text().contains("┌ About pitter"));
}
