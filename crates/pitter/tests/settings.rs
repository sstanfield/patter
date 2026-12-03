//! Settings a tmux user brings (D-93): colors for everything pitter draws
//! and for the panes, the terminal's colors found out by asking it
//! (XTVERSION), Alt and Ctrl chords bound to window commands, swapping and
//! renumbering windows. Driven through the outer terminal's bytes; what is
//! expected is written by hand.

mod common;

use std::time::{Duration, Instant};

use common::*;
use patter_vt::Color;

const SH: &str = "shell = \"/bin/sh\"\n";

/// Steve's tmux colors (Solarized dark), as `[colors]`.
const SOLARIZED: &str = "[colors]
status_foreground = \"#b58900\"
status_background = \"#073642\"
window_foreground = \"#839496\"
current_window_foreground = \"#cb4b16\"
divider_foreground = \"#073642\"
divider_background = \"#002b36\"
active_divider_foreground = \"#586e75\"
active_divider_background = \"#002b36\"
foreground = \"#839496\"
background = \"#002b36\"
";

fn rgb(hex: u32) -> Color {
    Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// pitter on a terminal that says it is a 256-color xterm and does not
/// say `COLORTERM` (as over ssh).
fn plain_xterm(srv: &Server, args: &[&str], size: (u16, u16)) -> Tty {
    let config = srv.config.to_str().unwrap();
    let mut all = vec!["-S", srv.s(), "-f", config];
    all.extend_from_slice(args);
    let env = [("PS1", "$ "), ("ENV", ""), ("TERM", "xterm-256color"), ("COLORTERM", "")];
    Tty::run(PITTER, &all, size, &env)
}

fn wait_until(t: &mut Tty, what: &str, f: impl Fn(&Tty) -> bool) {
    let until = Instant::now() + TIMEOUT;
    while !f(t) {
        assert!(Instant::now() < until, "waiting for {what}; the screen:\n{}", t.text());
        t.pump(Duration::from_millis(20));
    }
}

fn cell(t: &Tty, row: usize, col: usize) -> patter_vt::Cell {
    t.term.display_row(row).cell(col)
}

/// The colors of `[colors]`, exactly: the terminal said only
/// `xterm-256color`, but it answered XTVERSION as patter, which has 24-bit
/// colors. The status row, the current window's label, a pane's blank
/// cells, the dividers (the active one apart).
#[test]
fn colors_and_the_terminals_answer() {
    let srv = Server::with_config("colors", &format!("{SH}{SOLARIZED}"));
    let mut t = plain_xterm(&srv, &["new", "-s", "c"], (41, 6));
    t.wait_for("[c] 1:sh*");
    wait_until(&mut t, "the status row in 24-bit color", |t| cell(t, 5, 0).bg == rgb(0x073642));
    assert_eq!(cell(&t, 5, 0).fg, rgb(0xb58900), "[c]");
    assert_eq!(cell(&t, 5, 4).fg, rgb(0xcb4b16), "1:sh*, the current window");
    assert!(cell(&t, 5, 4).attrs.has(patter_vt::Attrs::BOLD));
    assert_eq!((cell(&t, 2, 30).fg, cell(&t, 2, 30).bg), (rgb(0x839496), rgb(0x002b36)), "a pane's blank cell");
    t.send(b"\x01%");
    t.wait_for("│");
    let col = rows(&t.text())[0].chars().position(|c| c == '│').unwrap();
    // The right pane is active: its left edge is the active divider.
    assert_eq!((cell(&t, 0, col).fg, cell(&t, 0, col).bg), (rgb(0x586e75), rgb(0x002b36)));
    t.send(b"\x01h");
    wait_until(&mut t, "the active divider follows", |t| cell(t, 0, col).fg == rgb(0x586e75));
    t.send(b"\x01c");
    t.wait_for("2:sh*");
    // 1:sh- is another window's label: the windows' color.
    assert_eq!(cell(&t, 5, 4).fg, rgb(0x839496));
}

/// `terminal_colors = "256"` (tmux's `Tc` the other way round): the answer
/// is not taken, and colors are the nearest of 256.
#[test]
fn terminal_colors_overrides_the_answer() {
    let srv = Server::with_config("colors256", &format!("{SH}terminal_colors = \"256\"\n{SOLARIZED}"));
    let mut t = plain_xterm(&srv, &["new", "-s", "c"], (40, 6));
    t.wait_for("[c] 1:sh*");
    t.settle(Duration::from_millis(300));
    let bg = cell(&t, 5, 0).bg;
    assert!(matches!(bg.kind(), patter_vt::ColorKind::Indexed(_)), "{bg:?}");
}

/// A pane's program asking for the background (OSC 11, as vim does to
/// pick `background=dark`) is told the configured one.
#[test]
fn a_pane_answers_with_its_colors() {
    let srv = Server::with_config("osc11", &format!("{SH}{SOLARIZED}"));
    let mut t = srv.tty(&["new", "-s", "o"], (80, 12));
    t.wait_for("[o] 1:sh*");
    t.send(b"clear; stty raw -echo; printf '\\033]11;?\\033\\\\'; head -c 25 | od -An -c; stty sane\r");
    wait_until(&mut t, "the answer", |t| {
        t.text().split_whitespace().collect::<String>().contains("033]11;rgb:0000/2b2b/3636033\\")
    });
}

/// Steve's tmux keys, as bindings: `ctrl+t` a window, `alt+h` / `alt+l`
/// the window before / after, `alt+0` window 10, the leader then
/// `alt+right` swaps; with `renumber_windows` the windows are 1, 2 ...
/// again after one closes.
#[test]
fn tmux_keys_swapping_and_renumbering() {
    let conf = format!(
        "{SH}renumber_windows = true\n[keybindings]\n\"ctrl+t\" = \"new_window\"\n\"alt+h\" = \"previous_window\"\n\
         \"alt+l\" = \"next_window\"\n\"alt+0\" = \"select_window 10\"\n\"leader alt+right\" = \"swap_window_right\"\n"
    );
    let srv = Server::with_config("tmuxkeys", &conf);
    let mut t = srv.tty(&["new", "-s", "k"], (60, 6));
    t.wait_for("[k] 1:sh*");
    t.send(b"\x14");
    t.wait_for("2:sh*");
    t.send(b"\x14");
    t.wait_for("3:sh*");
    assert!(srv.cmd(&["rename-window", "-t", "k:1", "one"]).0);
    assert!(srv.cmd(&["rename-window", "-t", "k:2", "two"]).0);
    t.send(b"\x1bh");
    t.wait_for_row(5, "[k] 1:one 2:two* 3:sh-");
    t.send(b"\x1bl");
    t.wait_for_row(5, "[k] 1:one 2:two- 3:sh*");
    t.send(b"\x1bh\x1bh");
    t.wait_for_row(5, "[k] 1:one* 2:two- 3:sh");
    t.send(b"\x01\x1b[1;3C");
    t.wait_for_row(5, "[k] 1:two- 2:one* 3:sh");
    t.send(b"\x1b0");
    t.wait_for("no window 10");
    assert!(srv.cmd(&["kill-window", "-t", "k:1"]).0);
    t.wait_for_row(5, "[k] 1:one* 2:sh");
}
