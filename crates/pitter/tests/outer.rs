//! What reaches the outer terminal: nothing a pane's program (or a name it
//! goes by) says may act there as a sequence of its own.
#![cfg(unix)]

mod common;

use common::*;

/// The outer terminal's title is the active pane's: its program's title,
/// else the program's name. The name went out as it was, and a file may be
/// called anything: one with an ESC in it ended the title's string and
/// gave the terminal a sequence.
#[test]
fn a_programs_name_is_no_sequence() {
    let srv = Server::new("progname");
    // A program under a name that holds a title sequence of its own: the
    // shell, run on a command, so that it reads no settings and sets no
    // title itself. (Not `cat` under that name: where the system's tools
    // are one program that looks at its name, as on Ubuntu, a `cat` called
    // anything else exits at once.)
    let odd = srv.dir.join("p\x1b]2;evil\x07x");
    std::os::unix::fs::symlink("/bin/sh", &odd).unwrap();
    let mut t = srv.tty(&["new", "--", odd.to_str().unwrap(), "-c", "read a; read b"], (60, 6));
    t.wait_for_row(5, "[0] 1:p]2;evilx*");
    t.send(b"ready\r");
    t.wait_for("ready");
    assert_eq!(t.host.title, "p]2;evilx");
    // And nothing of it was written as text (with the title cut short at
    // the BEL, the `x` after it was printed where the cursor stood).
    assert!(!t.text().lines().any(|l| l.starts_with('x')), "{}", t.text());
}

/// While attached, the outer terminal does not wrap at its right edge
/// (every cell is placed; a character it draws wider than pitter counts
/// would otherwise wrap into the next row). The client puts wrapping back
/// when it leaves: a shell without it writes a long line into its last
/// column.
#[test]
fn wrapping_is_off_while_attached_and_back_after() {
    let srv = Server::new("wrap");
    let mut t = srv.tty(&["new", "--", "sh"], (40, 6));
    t.wait_for("$");
    assert!(!t.term.modes().autowrap, "off while pitter draws");
    t.send(DETACH);
    t.wait_for("[detached");
    assert!(t.term.modes().autowrap, "on again for the shell");
}
