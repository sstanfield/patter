//! pitter as a multiplexer (the plan's P4 acceptance): scripted sessions
//! with screens written by hand from the layout rules. Splits halve the
//! space left after a one-cell divider; the status row is the last row
//! (`[session] 1:name*`); a window is named by its program.
#![cfg(unix)]

mod common;

use common::*;
use std::time::{Duration, Instant};

/// Every pane runs `/bin/sh` (not the user's shell), whatever the server.
const SH: &str = "shell = \"/bin/sh\"\n";

/// A row of a 41-column screen split down the middle: 20 columns, the
/// divider, 20 columns.
fn row(left: &str, right: &str) -> String {
    format!("{left:<20}│{right}")
}

/// The divider row of the right half split in two.
fn junction() -> String {
    format!("{:20}├{}", "", "─".repeat(20))
}

/// Splits, windows, zoom and closing, by the leader's keys and the
/// command line, in a 41x12 terminal.
#[test]
fn splits_windows_and_zoom() {
    let srv = Server::with_config("splits", SH);
    let mut t = srv.tty(&["new", "-s", "t"], (41, 12));
    t.wait_screen(&["$", "", "", "", "", "", "", "", "", "", "", "[t] 1:sh*"]);

    // ctrl+a %: a pane to the right, active.
    t.send(b"\x01%");
    t.send(b"echo right\r");
    let split = |status: &str| {
        vec![
            row("$", "$ echo right"),
            row("", "right"),
            row("", "$"),
            row("", ""),
            row("", ""),
            junction(),
            row("", "$"),
            row("", ""),
            row("", ""),
            row("", ""),
            row("", ""),
            status.to_string(),
        ]
    };
    t.wait_screen(&[
        row("$", "$ echo right"),
        row("", "right"),
        row("", "$"),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        "[t] 1:sh*".into(),
    ]);
    // ctrl+a ": the right pane split, the new one below.
    t.send(b"\x01\"");
    t.wait_screen(&split("[t] 1:sh*"));

    // ctrl+a c: a new window; ctrl+a 1: back.
    t.send(b"\x01c");
    t.wait_screen(&["$", "", "", "", "", "", "", "", "", "", "", "[t] 1:sh- 2:sh*"]);
    t.send(b"\x011");
    t.wait_screen(&split("[t] 1:sh* 2:sh-"));

    // ctrl+a z: the active pane (bottom right) fills the window, and back.
    t.send(b"\x01z");
    t.wait_screen(&["$", "", "", "", "", "", "", "", "", "", "", "[t] 1:sh*Z 2:sh-"]);
    t.send(b"\x01z");
    t.wait_screen(&split("[t] 1:sh* 2:sh-"));

    // ctrl+a o: the next pane, round to the first.
    t.send(b"\x01o");
    t.send(b"echo left\r");
    let mut s = split("[t] 1:sh* 2:sh-");
    s[0] = row("$ echo left", "$ echo right");
    s[1] = row("left", "right");
    s[2] = row("$", "$");
    t.wait_screen(&s);
    assert_eq!(
        srv.cmd(&["list-panes", "-t", "t"]),
        (true, String::from("%0: [20x11] at 0,0 (active)\n%1: [20x5] at 21,0\n%2: [20x5] at 21,6\n"))
    );
    assert_eq!(
        srv.cmd(&["list-windows", "-t", "t"]),
        (true, String::from("1: sh* (3 panes) [41x11]\n2: sh- (1 pane) [41x11]\n"))
    );

    // The command line closes a pane: the one below takes its place.
    assert_eq!(srv.cmd(&["close-pane", "-t", "%1"]), (true, String::new()));
    t.wait_screen(&[
        row("$ echo left", "$"),
        row("left", ""),
        row("$", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        "[t] 1:sh* 2:sh-".into(),
    ]);

    // Programs ending close their panes, then their windows; the last
    // ends the session.
    t.send(b"exit\r");
    t.wait_screen(&["$", "", "", "", "", "", "", "", "", "", "", "[t] 1:sh* 2:sh-"]);
    t.send(b"exit\r");
    t.wait_screen(&["$", "", "", "", "", "", "", "", "", "", "", "[t] 2:sh*"]);
    t.send(b"exit\r");
    t.wait_for("[exited]");
    t.wait_end();
}

/// Two terminals of different sizes on one session: it takes the size of
/// the one used last; a bigger one sees dots where the session ends, a
/// smaller one its top-left part. Each has its own status row.
#[test]
fn two_clients_of_different_sizes() {
    let srv = Server::with_config("two", SH);
    let mut a = srv.tty(&["new", "-s", "s"], (40, 12));
    a.wait_for("[s] 1:sh*");
    let mut b = srv.tty(&["attach", "-t", "s"], (30, 8));
    b.wait_screen(&["$", "", "", "", "", "", "", "[s] 1:sh*"]);
    let dots = ".".repeat(10);
    let mut big = vec![format!("{:<30}{dots}", "$")];
    big.extend((1..7).map(|_| format!("{:30}{dots}", "")));
    big.extend((7..11).map(|_| ".".repeat(40)));
    big.push("[s] 1:sh*".into());
    a.wait_screen(&big);
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("s: 1 window (30x8) (attached)\n")));

    // Typing in the big one gives the session its size back.
    a.send(b"echo a\r");
    a.wait_screen(&["$ echo a", "a", "$", "", "", "", "", "", "", "", "", "[s] 1:sh*"]);
    b.wait_screen(&["$ echo a", "a", "$", "", "", "", "", "[s] 1:sh*"]);
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("s: 1 window (40x12) (attached)\n")));

    // The small one leaves; the big one goes on.
    b.send(DETACH);
    b.wait_for("[detached (from session s)]");
    b.wait_end();
    a.send(b"exit\r");
    a.wait_for("[exited]");
    a.wait_end();
}

/// `wheel_lines`: a notch of the wheel scrolls a pane that many lines (it
/// was always 3).
#[test]
fn the_wheel_scrolls_as_set() {
    let srv = Server::with_config("wheel5", &format!("{SH}wheel_lines = 5\n"));
    let mut t = srv.tty(&["new", "-s", "w"], (20, 8));
    t.wait_for("[w] 1:sh*");
    t.send(b"clear; seq 1 30\r");
    let mut s: Vec<String> = (25..=30).map(|n| n.to_string()).collect();
    s.push("$".into());
    s.push("[w] 1:sh*".into());
    t.wait_screen(&s);
    t.send(b"\x1b[<64;5;5M");
    let mut back: Vec<String> = (20..=26).map(|n| n.to_string()).collect();
    back.push("[w] 1:sh*".into());
    t.wait_screen(&back);
    t.send(b"exit\r");
}

/// The mouse: a click focuses a pane, a drag moves a divider, the wheel
/// scrolls a pane's history, a click in the status row picks a window.
/// (SGR reports, 1-based: `ESC [ < button ; col ; row M`.)
#[test]
fn the_mouse() {
    let srv = Server::with_config("mouse", SH);
    let mut t = srv.tty(&["new", "-s", "m"], (41, 12));
    t.wait_for("[m] 1:sh*");
    t.send(b"\x01%");
    t.wait_screen(&[
        row("$", "$"),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        "[m] 1:sh*".into(),
    ]);
    // pitter asked the terminal for presses and drags, SGR encoded.
    assert_eq!(t.term.modes().mouse, patter_vt::MouseTracking::ButtonMotion);

    // A click in the left pane makes it the one keys go to.
    t.send(b"\x1b[<0;6;6M\x1b[<0;6;6m");
    t.send(b"echo L\r");
    t.wait_for("L");
    t.wait_screen(&[
        row("$ echo L", "$"),
        row("L", ""),
        row("$", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        row("", ""),
        "[m] 1:sh*".into(),
    ]);

    // The divider (column 21, 1-based) dragged to column 31.
    t.send(b"\x1b[<0;21;3M\x1b[<32;26;3M\x1b[<32;31;3M\x1b[<0;31;3m");
    let wide = |l: &str, r: &str| format!("{l:<30}│{r}");
    let mut s: Vec<String> = vec![wide("$ echo L", "$"), wide("L", ""), wide("$", "")];
    s.extend((3..11).map(|_| wide("", "")));
    s.push("[m] 1:sh*".into());
    t.wait_screen(&s);
    assert_eq!(
        srv.cmd(&["list-panes", "-t", "m"]),
        (true, String::from("%0: [30x11] at 0,0 (active)\n%1: [10x11] at 31,0\n"))
    );

    // Thirty lines, then the wheel up one notch: three lines back.
    t.send(b"clear; seq 1 30\r");
    let mut s: Vec<String> = (21..=30).map(|n| wide(&n.to_string(), if n == 21 { "$" } else { "" })).collect();
    s.push(wide("$", ""));
    s.push("[m] 1:sh*".into());
    t.wait_screen(&s);
    t.send(b"\x1b[<64;5;5M");
    let mut back: Vec<String> = (18..=28).map(|n| wide(&n.to_string(), if n == 18 { "$" } else { "" })).collect();
    back.push("[m] 1:sh*".into());
    t.wait_screen(&back);
    // A key returns to the live screen (ctrl+u: nothing to see in sh).
    t.send(b"\x15");
    t.wait_screen(&s);

    // A click on a window's name in the status row.
    t.send(b"\x01c");
    t.wait_for("[m] 1:sh- 2:sh*");
    t.send(b"\x1b[<0;6;12M\x1b[<0;6;12m");
    s[11] = "[m] 1:sh* 2:sh-".into();
    t.wait_screen(&s);
    t.send(b"\x01&");
    t.wait_for("[m] 2:sh*");
    t.send(b"exit\r");
    t.wait_for("[exited]");
}

/// The keys that tell themselves apart only with the kitty protocol, which
/// pitter turns on in the terminal (flag 1): ctrl+shift+d splits,
/// ctrl+shift+t makes a window, ctrl+shift+] moves on.
#[test]
fn direct_chords() {
    let srv = Server::with_config("chords", SH);
    let mut t = srv.tty(&["new", "-s", "k"], (41, 12));
    t.wait_for("[k] 1:sh*");
    assert_eq!(t.term.modes().kitty_keyboard, 1, "pitter asked for keys told apart");
    t.send(b"\x1b[100;6u");
    t.wait_for(&row("$", "$"));
    t.send(b"\x1b[93;6u");
    t.send(b"echo first\r");
    t.wait_for(&row("first", ""));
    t.send(b"\x1b[116;6u");
    t.wait_for("[k] 1:sh- 2:sh*");
    // Kitty-encoded keys reach a program that never asked for them as the
    // bytes it expects: Escape, ctrl+c and text.
    t.send(b"cat -v\r");
    t.send(b"\x1b[27u");
    t.send(b"a\r");
    t.wait_for("^[a");
    t.send(b"\x1b[99;5u");
    t.wait_for("$");
    t.send(b"\x01&");
    t.wait_for("[k] 1:sh*");
    t.send(b"\x01&");
    t.wait_for("[exited]");
}

/// Commands from a program in a pane act on that pane; `pitter.conf`
/// chooses the leader and the status row, and is read again on request.
#[test]
fn commands_and_configuration() {
    let srv = Server::with_config("conf", "shell = \"/bin/sh\"\nleader = \"ctrl+b\"\nstatus = \"top\"\n");
    let mut t = srv.tty(&["new", "-s", "c"], (41, 12));
    t.wait_screen(&["[c] 1:sh*", "$"]);
    // ctrl+b, not ctrl+a: ctrl+a reaches the shell.
    t.send(b"\x02%");
    let mut s = vec!["[c] 1:sh*".to_string(), row("$", "$")];
    s.extend((2..12).map(|_| row("", "")));
    t.wait_screen(&s);

    // In the right pane: a command naming no server and no target goes to
    // the server the pane is in (not the default one), for the pane it
    // runs in.
    t.send(format!("P='{PITTER}'; clear\r").as_bytes());
    t.send(b"$P split-down; $P rename-window logs; clear\r");
    t.wait_for("[c] 1:logs*");
    assert_eq!(
        srv.cmd(&["list-panes", "-t", "c"]),
        (true, String::from("%0: [20x11] at 0,1\n%1: [20x5] at 21,1\n%2: [20x5] at 21,7 (active)\n"))
    );

    // The leader typed twice goes to the program.
    t.send(b"cat -v\r");
    t.send(b"\x02\x02\r");
    t.wait_for("^B");
    t.send(b"\x03");

    // Read again: the status row moves, the leader is ctrl+a again.
    std::fs::write(&srv.config, SH).unwrap();
    let (ok, text) = srv.cmd(&["reload-config"]);
    assert!(ok && text.starts_with("read "), "{text:?}");
    t.wait_for_row(11, "[c] 1:logs*");
    t.send(b"\x01c");
    t.wait_for_row(11, "[c] 1:logs- 2:sh*");

    // A mistake is reported, and the rest still applies.
    std::fs::write(&srv.config, "shell = \"/bin/sh\"\nstatus = \"middle\"\n").unwrap();
    let (ok, text) = srv.cmd(&["reload-config"]);
    assert!(!ok && text.contains("pitter.conf:2:10: expected one of"), "{text:?}");
    let (ok, text) = srv.cmd(&["select-window", "-t", "c", "7"]);
    assert!(!ok && text.contains("no window 7"), "{text:?}");
    let (ok, text) = srv.cmd(&["fly"]);
    assert!(!ok && text.contains("unknown command"), "{text:?}");
    assert_eq!(srv.cmd(&["kill-session", "-t", "c"]), (true, String::new()));
    t.wait_for("[killed]");
}

/// Steve's report (2026-12-02): leaving pitter in one terminal also ended
/// it in another. Every way of leaving, with a second terminal on the
/// same session and a third on another: only the session whose program
/// ended goes.
#[test]
fn leaving_one_terminal_leaves_the_others() {
    let srv = Server::with_config("leave", SH);
    // The first terminal starts the server (it is its parent).
    let mut a = srv.tty(&["new", "-s", "one"], (40, 12));
    a.wait_for("[one] 1:sh*");
    let mut b = srv.tty(&["attach", "-t", "one"], (40, 12));
    b.wait_for("[one] 1:sh*");
    let mut c = srv.tty(&["new", "-s", "two"], (40, 12));
    c.wait_for("[two] 1:sh*");

    // The first terminal is closed under its client (a window closed: the
    // client is hung up): the server it started, and the others, go on.
    drop(a);
    std::thread::sleep(std::time::Duration::from_millis(300));
    b.send(b"echo still-b\r");
    b.wait_for("still-b");

    // Another attaches and detaches.
    let mut a2 = srv.tty(&["attach", "-t", "one"], (40, 12));
    a2.wait_for("[one] 1:sh*");
    a2.send(DETACH);
    a2.wait_end();
    b.send(b"echo again-b\r");
    b.wait_for("again-b");

    // The session's program ends: both its terminals end, the other
    // session's stays.
    b.send(b"exit\r");
    b.wait_for("[exited]");
    c.send(b"echo still-c\r");
    c.wait_for("still-c");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("two: 1 window (40x12) (attached)\n")));
    c.send(b"exit\r");
    c.wait_for("[exited]");
}

/// The server keeps nothing of the terminal that started it: its standard
/// error was a pipe to that client, closed once the server answered, and
/// a message written there later (a configuration that is not UTF-8)
/// panicked the server and ended every session.
#[test]
fn the_server_outlives_its_standard_error() {
    let srv = Server::with_config("stderr", SH);
    let mut t = srv.tty(&["new", "-s", "e"], (40, 12));
    t.wait_for("[e] 1:sh*");
    std::fs::write(&srv.config, b"shell = \"/bin/sh\"\n# \xff\n").unwrap();
    let (ok, text) = srv.cmd(&["reload-config"]);
    assert!(ok, "{text:?}");
    t.send(b"echo alive\r");
    t.wait_for("alive");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("e: 1 window (40x12) (attached)\n")));
    t.send(b"exit\r");
    t.wait_for("[exited]");
}

/// Keys typed faster than the frame interval (16 ms; a key held down)
/// still show at once: input lets the next frames be drawn without
/// waiting (P7 measurements: each echo had waited out the interval, 11 ms
/// a key).
#[test]
fn fast_keys_echo_at_once() {
    let srv = Server::with_config("fastkeys", SH);
    let mut t = srv.tty(&["new", "-s", "k"], (40, 6));
    t.wait_for("[k] 1:sh*");
    t.send(b"stty -icanon -echo; cat\r");
    t.settle(Duration::from_millis(300));
    let mut times = Vec::new();
    for i in 0..30 {
        let c = (b'a' + i as u8 % 26) as char;
        let before = t.text().matches(c).count();
        let start = Instant::now();
        t.write(c.to_string().as_bytes());
        while t.text().matches(c).count() == before {
            assert!(start.elapsed() < TIMEOUT, "{}", t.text());
            t.pump(Duration::from_micros(200));
        }
        times.push(start.elapsed());
        std::thread::sleep(Duration::from_millis(2));
    }
    times.sort();
    // Without the fix every key but the first waits out the interval less
    // the 2 ms gap, at least 13 ms. The fastest quarter is asked for, not
    // the median: a slow machine (CI's) only makes keys slower, so it can
    // fail this only by slowing three keys in four past 10 ms, and never
    // pass it without the fix.
    assert!(times[times.len() / 4] < Duration::from_millis(10), "{times:?}");
}
