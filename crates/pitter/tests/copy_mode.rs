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

/// Review (2026-12-04). D-133: a paste ends copy mode ("it is for the
/// program, shown live"). Pasting pitter's selection does not: the new
/// `paste_selection` (the menu's Paste Selection, a binding, a command)
/// and the middle click type it into the program with copy mode still on
/// (the keys that follow, Enter to run what was pasted, are copy mode's).
#[test]
fn pasting_the_selection_ends_copy_mode() {
    let srv = Server::with_config("cpastesel", SH);
    let mut t = srv.tty(&["new", "-s", "c"], (40, 8));
    t.wait_for("[c] 1:sh*");
    t.send(b"clear; echo hello\r");
    t.wait_for_row(1, "$");
    // A double click on hello: pitter's selection.
    t.send(b"\x1b[<0;2;1M\x1b[<0;2;1m\x1b[<0;2;1M\x1b[<0;2;1m");
    wait_until(&mut t, "the selection", |t| clips(t).iter().any(|c| c == "hello"));
    t.send(b"\x01[");
    t.wait_for_row(0, &format!("{:<35}[0/0]", "hello"));
    assert!(srv.cmd(&["paste_selection", "-t", "c"]).0);
    wait_until(&mut t, "copy mode ended and the paste shown", |t| {
        !t.text().contains("[0/0]") && rows(&t.text()).get(1).is_some_and(|r| r == "$ hello")
    });
}

/// Fourth review's Later list: in copy mode on the alternate screen the
/// wheel went to the program as arrows (under the copy cursor) and a
/// paste was typed into it with copy mode still on. Now the wheel is copy
/// mode's (nothing to scroll there) and a paste ends copy mode, then
/// reaches the program.
#[test]
fn the_wheel_and_a_paste_in_copy_mode_on_the_alternate_screen() {
    let srv = Server::with_config("cwheel", "shell = \"/bin/sh\"\n");
    let mut t = srv.tty(&["new", "-s", "c"], (40, 8));
    t.wait_for("[c] 1:sh*");
    t.send(b"clear; printf '\\033[?1049hRE''ADY'; stty raw -echo; x=$(head -c 2 | od -An -c); stty sane; printf '\\033[?1049l'; echo \"got$x\"\r");
    t.wait_for("READY");
    t.settle(Duration::from_millis(300)); // `stty` has run
    t.send(b"\x01[");
    t.wait_for_row(0, &format!("{:<35}[0/0]", "READY"));
    t.send(b"\x1b[<64;5;3M\x1b[<65;5;3M");
    t.settle(Duration::from_millis(200));
    t.send(b"\x1b[200~xy\x1b[201~");
    let squeezed = |t: &Tty| t.text().split_whitespace().collect::<String>();
    let until = Instant::now() + TIMEOUT;
    while !squeezed(&t).contains("gotxy") {
        assert!(Instant::now() < until, "the program's two bytes:\n{}", t.text());
        t.pump(Duration::from_millis(20));
    }
}
