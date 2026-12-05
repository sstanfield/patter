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
/// The review of 2026-12-04: a leader pressed before the menu opened (here
/// before a right click) stayed pending after it closed, so the first key
/// typed then finished a leader sequence (`x` would close the pane).
#[test]
fn a_leader_pending_when_the_menu_opens_is_over_when_it_closes() {
    let (_srv, mut t) = start("menuleader");
    t.send(b"\x01");
    t.settle(Duration::from_millis(100));
    t.send(b"\x1b[<2;5;2M\x1b[<2;5;2m");
    wait_until(&mut t, "the menu", menu_open);
    t.send(b"\x1b");
    wait_until(&mut t, "the menu closed", |t| !menu_open(t));
    t.send(b"echo leaderless\r");
    wait_until(&mut t, "the shell's answer", |t| t.text().contains("\nleaderless"));
    assert!(t.text().contains("echo leaderless"), "the first key went to a leader sequence:\n{}", t.text());
}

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

/// Review (2026-12-04, pitter's menu). A mouse report's column comes from
/// the outer terminal and goes up to 65535 (`\e[<35;65536;4M`). With the
/// menu open it reaches `Menu::item_at`, which adds one to it in `u16`:
/// with overflow checks (the debug build these tests run, `cargo run -p
/// pitter`) the server's one thread panics and every session ends.
#[test]
fn a_mouse_report_at_the_last_column_with_the_menu_open() {
    let (srv, mut t) = start("menufar");
    t.send(b"\x01m");
    wait_until(&mut t, "the menu", menu_open);
    // The pointer moved (35: motion, no button) to column 65536, row 4.
    t.send(b"\x1b[<35;65536;4M");
    t.settle(Duration::from_millis(300));
    let (ok, ls) = srv.cmd(&["ls"]);
    assert!(ok && ls.contains("m: 1 window"), "the server is gone: {ls}");
}

/// Review (2026-12-04, pitter's menu). The menu is opened on a pane by a
/// right click; that pane closes while the menu is open (its program
/// ended; here a command from a shell); Close Pane is then chosen. It
/// closed the pane that is active now instead, one the user never chose:
/// here the session's last pane, ending the session. An entry for a pane
/// that is gone must not act on another one.
#[test]
fn close_pane_from_the_menu_never_closes_another_pane() {
    let (srv, mut t) = start("menustale");
    // Two panes side by side: %0 left, %1 right (active).
    t.send(b"\x01%");
    t.wait_for_row(0, &format!("{:<30}│$", "$"));
    // A right click on the left pane, %0: the menu acts on it.
    t.send(b"\x1b[<2;5;2M\x1b[<2;5;2m");
    wait_until(&mut t, "the menu", menu_open);
    // %0 goes away while the menu is open.
    assert!(srv.cmd(&["close-pane", "-t", "%0"]).0);
    let (_, ls) = srv.cmd(&["list-panes", "-t", "m"]);
    assert_eq!(ls.lines().count(), 1, "one pane left: {ls}");
    assert!(menu_open(&t), "still open:\n{}", t.text());
    // Close Pane: its row is the 12th (1-based) of the menu at row 2.
    t.send(b"\x1b[<0;12;12M\x1b[<0;12;12m");
    t.settle(Duration::from_millis(500));
    let (ok, ls) = srv.cmd(&["ls"]);
    assert!(ok && ls.contains("m: 1 window"), "the other pane was closed, and the session with it: {ls}");
}

/// Review (2026-12-04, pitter's menu). A program with the mouse is told
/// of a press; the menu is opened from the keyboard (leader m) while the
/// button is still down; the release comes while the menu is open and the
/// menu takes it. The program is never told the button went up (the
/// fourth review fixed the same for the status row: "a program never told
/// of the release"); it is left dragging.
#[test]
fn a_release_under_the_menu_still_reaches_the_program_that_had_the_press() {
    let (_srv, mut t) = start("menurel");
    t.send(b"clear; printf '\\033[?1002h\\033[?1006hRE''ADY\\n'; stty raw -echo; head -c 18 | od -An -c; stty sane\r");
    t.wait_for("READY");
    t.settle(Duration::from_millis(300)); // `stty` has run
    let squeezed = |t: &Tty| t.text().split_whitespace().collect::<String>();
    // Pressed in the pane: the program's.
    t.send(b"\x1b[<0;5;3M");
    t.settle(Duration::from_millis(200));
    // The menu from the keys, the button still down; let go; Escape.
    t.send(b"\x01m");
    wait_until(&mut t, "the menu", menu_open);
    t.send(b"\x1b[<0;5;3m");
    t.settle(Duration::from_millis(200));
    t.send(b"\x1b");
    wait_until(&mut t, "closed", |t| !menu_open(t));
    // The program read the press and the release (18 bytes).
    wait_until(&mut t, "the release to the program", |t| squeezed(t).contains("033[<0;5;3m"));
}

/// Review (2026-12-04, pitter's menu). The menu opened from the status
/// row of a tall terminal (row 30), then the terminal made 10 rows high
/// while it is open: it is placed above row 30, below the last row, and
/// not drawn at all, while it still takes every key (typing goes
/// nowhere, with nothing on the screen to say why).
#[test]
fn the_menu_stays_on_screen_when_the_terminal_shrinks() {
    let (_srv, mut t) = start("menushrink");
    t.send(b"\x1b[<2;3;30M\x1b[<2;3;30m");
    wait_until(&mut t, "the menu", menu_open);
    t.term.resize(patter_vt::GridSize::new(60, 10));
    t.pty.resize(patter_pty::WinSize::new(60, 10)).unwrap();
    // Drawn again inside the 10 rows (over the status row: the menu is as
    // tall as the terminal now), its bottom edge on the last row.
    wait_until(&mut t, "the menu inside 10 rows", |t| {
        menu_open(t) && rows(&t.text()).get(9).is_some_and(|r| r.contains("└ leader"))
    });
    // And it is the menu that takes the keys: Escape closes it, and then
    // the shell has them.
    t.send(b"\x1b");
    wait_until(&mut t, "the menu closed", |t| !menu_open(t));
    t.send(b"echo typed\r");
    wait_until(&mut t, "the shell's echo", |t| t.text().contains("typed"));
}

/// Review (2026-12-04, after the fifth): in a terminal smaller than 4 by
/// 3 the menu is not drawn, yet it stayed open and took every key: typing
/// went nowhere. It closes there, and the shell has the keys.
#[test]
fn a_menu_the_terminal_is_too_small_to_show_takes_no_keys() {
    let (_srv, mut t) = start("menutiny");
    t.send(b"\x01m");
    wait_until(&mut t, "the menu", menu_open);
    t.term.resize(patter_vt::GridSize::new(3, 2));
    t.pty.resize(patter_pty::WinSize::new(3, 2)).unwrap();
    t.settle(Duration::from_millis(300));
    // The key that closes it goes no further: `q` meant for the menu is
    // not typed into the shell.
    t.send(b"q");
    t.settle(Duration::from_millis(200));
    t.send(b"echo tiny\r");
    t.settle(Duration::from_millis(300));
    t.term.resize(patter_vt::GridSize::new(60, 30));
    t.pty.resize(patter_pty::WinSize::new(60, 30)).unwrap();
    wait_until(&mut t, "the shell's echo, no menu", |t| t.text().contains("tiny") && !menu_open(t));
    assert!(!t.text().contains("qecho"), "the closing key reached the shell:\n{}", t.text());
}
