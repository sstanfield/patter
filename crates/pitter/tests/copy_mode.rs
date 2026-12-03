//! Copy mode with vi's keys (tmux's `mode-keys vi`; D-94): leader `[`,
//! moving, selecting, copying, searching, the history. Driven through the
//! outer terminal's bytes; what is expected is written by hand.

mod common;

use std::time::{Duration, Instant};

use common::*;

const SH: &str = "shell = \"/bin/sh\"\n";

fn clips(t: &Tty) -> Vec<String> {
    t.host.clips.iter().map(|c| String::from_utf8_lossy(c).into_owned()).collect()
}

fn wait_until(t: &mut Tty, what: &str, f: impl Fn(&Tty) -> bool) {
    let until = Instant::now() + TIMEOUT;
    while !f(t) {
        assert!(Instant::now() < until, "waiting for {what}; the screen:\n{}", t.text());
        t.pump(Duration::from_millis(20));
    }
}

/// `v`, a word, `y`: the word goes to the primary selection and the
/// clipboard, and copy mode ends. Keys in copy mode never reach the
/// program. `?` then Enter searches up; `V` takes the whole line.
#[test]
fn select_and_copy_with_keys() {
    let srv = Server::with_config("copykeys", SH);
    let mut t = srv.tty(&["new", "-s", "c"], (40, 8));
    t.wait_for("[c] 1:sh*");
    t.send(b"clear; printf 'alpha beta\\ngamma delta\\n'\r");
    t.wait_for_row(2, "$");
    t.send(b"\x01[");
    t.wait_for_row(0, &format!("{:<35}[0/0]", "alpha beta"));
    // From the prompt's line: up two, the next word, select to its end.
    t.send(b"kkwvex");
    t.settle(Duration::from_millis(100));
    assert_eq!(t.term.cursor().row, 0);
    assert_eq!(t.term.cursor().col, 9, "on the a of beta");
    t.send(b"y");
    wait_until(&mut t, "the copy", |t| clips(t) == ["beta", "beta"]);
    t.wait_for_row(0, "alpha beta");
    assert!(!t.text().contains("[0/0]"), "copy mode ended:\n{}", t.text());
    assert_eq!(rows(&t.text())[2], "$", "x never reached the shell");

    t.send(b"\x01[?gam");
    t.wait_for_row(7, &format!("{:<37}1/1", "search up: gam"));
    t.send(b"\rVy");
    wait_until(&mut t, "the line", |t| clips(t).len() == 4);
    assert_eq!(clips(&t)[3], "gamma delta");
}

/// The history: `g` goes to its top (the indicator says how far back the
/// view is), `G` and `ctrl+u` move back down, `q` leaves and the view
/// returns to the bottom.
#[test]
fn the_history() {
    let srv = Server::with_config("copyhist", SH);
    let mut t = srv.tty(&["new", "-s", "h"], (30, 6));
    t.wait_for("[h] 1:sh*");
    // 5 rows for the pane: seq's 30 lines and the prompt leave 26 in
    // the history.
    t.send(b"clear; seq 1 30\r");
    t.wait_for_row(3, "30");
    t.send(b"\x01[g");
    t.wait_for_row(0, &format!("{:<23}[26/26]", "1"));
    assert_eq!(rows(&t.text())[1..5], ["2", "3", "4", "5"]);
    assert_eq!((t.term.cursor().row, t.term.cursor().col), (0, 0));
    t.send(b"G");
    t.wait_for_row(0, &format!("{:<24}[0/26]", "27"));
    t.send(b"\x15");
    t.wait_for_row(0, &format!("{:<24}[2/26]", "25"));
    t.send(b"q");
    t.wait_for_row(0, "27");
    t.send(b"echo ok\r");
    t.wait_screen(&["29", "30", "$ echo ok", "ok", "$", "[h] 1:sh*"]);
}
