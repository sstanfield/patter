//! Seamless in patter, and nesting (the multiplexer plan's P6, D-91): pitter
//! asks its terminal for the session's chords (key pass-through, mode 7288)
//! and for Shift with the mouse (XTSHIFTESCAPE), and gives the same to a
//! pane whose program asks; `toggle_inner` keeps the keys here. Driven
//! through the outer terminal's bytes, as patter sends them under the mode;
//! what is expected is written by hand.

mod common;

use common::*;

const SH: &str = "shell = \"/bin/sh\"\n";

/// cmd+d, cmd+k and ctrl+shift+o as patter sends them under key
/// pass-through (kitty's `CSI u`, Super = 8).
const CMD_D: &[u8] = b"\x1b[100;9u";
const CMD_K: &[u8] = b"\x1b[107;9u";
const TOGGLE: &[u8] = b"\x1b[111;6u";

/// The screen with every run of blanks removed (`od -c` spaces its
/// columns differently on each system).
fn squeezed(t: &Tty) -> String {
    t.text().split_whitespace().collect()
}

/// Waits until the squeezed screen holds `want` (what `od -c` showed).
fn wait_squeezed(t: &mut Tty, want: &str) {
    let until = std::time::Instant::now() + TIMEOUT;
    while !squeezed(t).contains(want) {
        assert!(std::time::Instant::now() < until, "waiting for {want:?}; the screen:\n{}", t.text());
        t.pump(std::time::Duration::from_millis(20));
    }
}

/// In the active pane: a program that asks for the keys (or the mouse
/// modes in `modes`), says READY, and shows the next `n` bytes it reads.
fn reader(t: &mut Tty, modes: &str, n: usize) {
    let cmd = format!("clear; printf '{modes}RE''ADY\\n'; stty raw -echo; head -c {n} | od -An -c; stty sane\r");
    t.send(cmd.as_bytes());
    t.wait_for("READY\n");
}

/// On attach the outer terminal is asked for both modes; leaving gives
/// them back.
#[test]
fn the_outer_terminal_is_asked_for_both_modes() {
    let srv = Server::with_config("modes", SH);
    let mut t = srv.tty(&["new", "-s", "m"], (40, 6));
    t.wait_for("[m] 1:sh*");
    let m = t.term.modes();
    assert!(m.key_passthrough && m.shift_escape, "{m:?}");
    t.send(DETACH);
    t.wait_end();
    let m = t.term.modes();
    assert!(!m.key_passthrough && !m.shift_escape, "{m:?}");
}

/// A program in a pane that asks for the keys gets pitter's own chords
/// (cmd+d, bound to split_right) and Cmd chords bound to nothing (cmd+k),
/// in kitty's form; the status row says so. `toggle_inner` keeps them
/// here: cmd+d splits again.
#[test]
fn chords_go_to_a_program_that_asks() {
    let srv = Server::with_config("asks", SH);
    let mut t = srv.tty(&["new", "-s", "a"], (60, 8));
    t.wait_for("[a] 1:sh*");
    reader(&mut t, "\\033[?7288h", 16);
    t.wait_for("keys: inner");
    t.send(CMD_D);
    t.send(CMD_K);
    wait_squeezed(&mut t, "033[100;9u033[107;9u");
    assert!(!t.text().contains('│'), "no split:\n{}", t.text());

    // The program still asks (the shell keeps the mode), but the keys are
    // kept here now.
    t.send(TOGGLE);
    t.wait_for("keys: this pitter");
    t.send(CMD_D);
    t.wait_for("│");
    // The new pane's program asks for nothing: Cmd chords bound to
    // nothing are dropped, as without the mode.
    t.send(CMD_K);
    t.send(b"echo ok\r");
    t.wait_for("│ok");
}

/// A pitter in a pitter's pane: cmd+d reaches the inner one (its own
/// status row stays whole, the divider is above it); after `toggle_inner`
/// the outer one splits (the divider crosses the inner status row too).
#[test]
fn a_pitter_inside_a_pitter() {
    let srv = Server::with_config("outer", SH);
    let inner = Server::with_config("inner", SH);
    let (cols, rows) = (60usize, 10usize);
    let mut t = srv.tty(&["new", "-s", "o"], (cols as u16, rows as u16));
    t.wait_for("[o] 1:sh*");
    let config = inner.config.to_str().unwrap();
    t.send(format!("exec {PITTER} -S {} -f {config} new -s in\r", inner.s()).as_bytes());
    t.wait_for("[in] 1:sh*");
    t.wait_for("keys: inner");
    let inner_status = |t: &Tty| rows_of(t)[rows - 2].clone();

    t.send(CMD_D);
    t.wait_for("│");
    assert!(inner_status(&t).starts_with("[in] 1:sh*"), "{}", t.text());
    assert!(!inner_status(&t).contains('│'), "the inner pitter split:\n{}", t.text());

    t.send(TOGGLE);
    t.wait_for("keys: this pitter");
    t.send(CMD_D);
    let until = std::time::Instant::now() + TIMEOUT;
    while !inner_status(&t).contains('│') {
        assert!(std::time::Instant::now() < until, "the outer pitter did not split:\n{}", t.text());
        t.pump(std::time::Duration::from_millis(20));
    }
}

fn rows_of(t: &Tty) -> Vec<String> {
    rows(&t.text())
}

/// XTSHIFTESCAPE in a pane: a program that asked for Shift gets
/// Shift+click as a report with Shift, instead of pitter taking the mouse
/// back to select.
#[test]
fn shift_with_the_mouse_for_a_program_that_asks() {
    let srv = Server::with_config("shift", SH);
    let mut t = srv.tty(&["new", "-s", "s"], (40, 8));
    t.wait_for("[s] 1:sh*");
    reader(&mut t, "\\033[?1002h\\033[?1006h\\033[>1s", 9);
    t.send(b"\x1b[<4;3;2M");
    wait_squeezed(&mut t, "033[<4;3;2M");
    assert!(t.host.clips.is_empty(), "nothing was selected");
}
