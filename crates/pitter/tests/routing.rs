//! Where events go: what the server does with clients of different sizes,
//! the mouse, focus, bindings and copy mode. From the review of 2026-12-02
//! (`design/decisions.md`; each test failed on f07e363); what is expected
//! is written by hand from the manual's section 11.
#![cfg(unix)]

mod common;

use std::time::{Duration, Instant};

use common::*;

const SH: &str = "shell = \"/bin/sh\"\n";

fn wait_until(t: &mut Tty, what: &str, f: impl Fn(&Tty) -> bool) {
    let until = Instant::now() + TIMEOUT;
    while !f(t) {
        assert!(!t.eof && Instant::now() < until, "waiting for {what}; the screen:\n{}", t.text());
        t.pump(Duration::from_millis(20));
    }
}

fn clips(t: &Tty) -> Vec<String> {
    t.host.clips.iter().map(|c| String::from_utf8_lossy(c).into_owned()).collect()
}

/// Review R9 (crash). Two terminals on one session, the smaller one not
/// the one the session is sized for (the manual's 11.7: "in a smaller
/// terminal it shows the top-left part"). A selection (or a URL, or a find
/// match) on a row the smaller terminal has no room for is drawn into its
/// frame without a check: the server panics and every session ends.
#[test]
fn a_smaller_terminal_and_a_selection_beyond_it() {
    let srv = Server::with_config("rsmall", SH);
    let mut a = srv.tty(&["new", "-s", "s"], (30, 8));
    a.wait_for("[s] 1:sh*");
    let mut b = srv.tty(&["attach", "-t", "s"], (40, 16));
    b.wait_for("[s] 1:sh*");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("s: 1 window (40x16) (attached)\n")));
    // Select all (ctrl+shift+a) in the big terminal: 15 rows are selected,
    // the small one shows the first 7 of them.
    b.send(b"\x1b[97;6u");
    b.pump(Duration::from_millis(300));
    a.pump(Duration::from_millis(300));
    let (ok, text) = srv.cmd(&["ls"]);
    assert!(ok, "the server is gone: {text:?}\nthe small terminal:\n{}\nthe big one:\n{}", a.text(), b.text());
    assert_eq!(text, "s: 1 window (40x16) (attached)\n");
    assert!(!a.eof && !b.eof);
    a.wait_for_row(7, "[s] 1:sh*");
}

/// Review R9, the columns: a session wider than a terminal showing it.
/// Selected cells beyond the terminal's last column must not be drawn
/// into its next row.
#[test]
fn a_narrower_terminal_and_a_selection_beyond_it() {
    let srv = Server::with_config("rnarrow", SH);
    let mut a = srv.tty(&["new", "-s", "s"], (20, 8));
    a.wait_for("[s] 1:sh*");
    let mut b = srv.tty(&["attach", "-t", "s"], (40, 8));
    b.wait_for("[s] 1:sh*");
    b.send(b"clear; echo 0123456789012345678901234567890123456789; echo next\r");
    b.wait_for_row(1, "next");
    a.wait_for_row(1, "next");
    // In the big terminal: drag over columns 26 to 30 of the first row
    // (1-based), which the small terminal does not show.
    b.send(b"\x1b[<0;26;1M\x1b[<32;30;1M\x1b[<0;30;1m");
    wait_until(&mut b, "the selection", |t| clips(t) == ["56789"]);
    a.settle(Duration::from_millis(200));
    let (ok, text) = srv.cmd(&["ls"]);
    assert!(ok, "the server is gone: {text:?}");
    let inverse = |t: &Tty, r: usize| {
        let row = t.term.display_row(r);
        (0..20).filter(|c| row.cell(*c).attrs.has(patter_vt::Attrs::INVERSE)).collect::<Vec<_>>()
    };
    assert_eq!(inverse(&a, 0), Vec::<usize>::new(), "row 0 of the small terminal");
    assert_eq!(inverse(&a, 1), Vec::<usize>::new(), "the selection wrapped into the small terminal's next row");
}

/// Review R10. A drag that selects ends with the pointer on the status
/// row (the row under the pane: an easy overshoot). The release is
/// dropped: the selection never reaches the primary selection (11.5: "on
/// release it goes to your terminal's primary selection"), and the drag
/// is still on for the pane.
#[test]
fn a_selection_released_on_the_status_row() {
    let srv = Server::with_config("rrelease", SH);
    let mut t = srv.tty(&["new", "-s", "x"], (40, 8));
    t.wait_for("[x] 1:sh*");
    t.send(b"clear; echo hello world\r");
    t.wait_screen(&["hello world", "$", "", "", "", "", "", "[x] 1:sh*"]);
    // Press on "h", drag to "o", release on the status row (row 8).
    t.send(b"\x1b[<0;1;1M\x1b[<32;5;1M\x1b[<0;5;8m");
    wait_until(&mut t, "the primary selection", |t| clips(t) == ["hello"]);
}

/// Review R10, a divider: dragged, the button released on the status
/// row. The drag must be over: a later drag in a pane selects text and
/// leaves the divider where it was put.
#[test]
fn a_divider_released_on_the_status_row() {
    let srv = Server::with_config("rdivider", SH);
    let mut t = srv.tty(&["new", "-s", "d"], (41, 8));
    t.wait_for("[d] 1:sh*");
    t.send(b"\x01%");
    t.wait_for_row(0, &format!("{:<20}│$", "$"));
    // The divider (column 21, 1-based) to column 26; released on row 8.
    t.send(b"\x1b[<0;21;3M\x1b[<32;26;3M\x1b[<0;26;8m");
    let panes = "%0: [25x7] at 0,0\n%1: [15x7] at 26,0 (active)\n";
    assert_eq!(srv.cmd(&["list-panes", "-t", "d"]), (true, panes.to_string()));
    // A drag in the left pane, over its prompt and beyond.
    t.send(b"\x1b[<0;1;1M\x1b[<32;4;1M\x1b[<0;4;1m");
    t.settle(Duration::from_millis(200));
    let moved = srv.cmd(&["list-panes", "-t", "d"]).1.replace(" (active)", "");
    assert_eq!(moved, panes.replace(" (active)", ""), "the drag moved the divider again");
    wait_until(&mut t, "the selection", |t| clips(t) == ["$"]);
}

/// Review R11. The active pane closes: the pane that becomes active has
/// the focus, and a program that asked for focus reports (mode 1004: vim,
/// a pitter inside) must be told, as it is when the focus moves any other
/// way.
#[test]
fn closing_the_active_pane_tells_the_next_it_has_the_focus() {
    let srv = Server::with_config("rfocus", SH);
    let mut t = srv.tty(&["new", "-s", "f"], (41, 8));
    t.wait_for("[f] 1:sh*");
    t.send(b"clear; printf '\\033[?1004h'; cat -v\r");
    t.settle(Duration::from_millis(200));
    // A pane to the right takes the focus: the left one is told it lost it
    // (the terminal's echo shows the report).
    t.send(b"\x01%");
    t.wait_for("^[[O");
    // It closes: the left pane is active again.
    t.send(b"\x01x");
    t.wait_for_row(7, "[f] 1:sh*");
    t.wait_for("^[[O^[[I");
}

/// Review R11, a window: the current window closes, another becomes
/// current; its active pane is told it has the focus.
#[test]
fn closing_the_current_window_tells_the_next_it_has_the_focus() {
    let srv = Server::with_config("rfocusw", SH);
    let mut t = srv.tty(&["new", "-s", "f"], (41, 8));
    t.wait_for("[f] 1:sh*");
    t.send(b"clear; printf '\\033[?1004h'; cat -v\r");
    t.settle(Duration::from_millis(200));
    t.send(b"\x01c");
    t.wait_for("[f] 1:sh- 2:sh*");
    t.send(b"exit\r");
    t.wait_for_row(7, "[f] 1:sh*");
    t.wait_for("^[[O^[[I");
}

/// Review R12. `"keys" = "none"` removes a default binding: the key is
/// then an ordinary key and goes to the program (`Command::None`'s own
/// description; the manual's 11.3 and 11.4). It is swallowed instead.
#[test]
fn a_binding_removed_gives_the_key_to_the_program() {
    let srv = Server::with_config("rnone", "shell = \"/bin/sh\"\n[keybindings]\n\"shift+pageup\" = \"none\"\n");
    let mut t = srv.tty(&["new", "-s", "n"], (40, 8));
    t.wait_for("[n] 1:sh*");
    t.send(b"clear; seq 1 20; cat -v\r");
    t.wait_for_row(5, "20");
    // A key pitter never bound (Alt+PageUp, as xterm sends it) reaches cat:
    // the terminal's echo shows it.
    t.send(b"\x1b[5;3~");
    t.wait_for("^[[5;3~");
    // Shift+PageUp: no longer pitter's, so cat reads it too, and the pane
    // does not scroll.
    t.send(b"\x1b[5;2~");
    t.wait_for("^[[5;3~^[[5;2~");
    assert_eq!(rows(&t.text())[5], "20", "the pane scrolled");
}

/// Review R13. Copy mode while the program writes: the cursor and a
/// selection being made stay on their text (D-94; tmux holds the pane's
/// view). Here the frame after the output moves the cursor to the top of
/// the view, and `y` copies lines that were never selected.
#[test]
fn output_in_copy_mode_leaves_the_selection_alone() {
    let srv = Server::with_config("rcopyout", SH);
    let mut t = srv.tty(&["new", "-s", "c"], (40, 8));
    t.wait_for("[c] 1:sh*");
    t.send(b"clear; echo MARK; sleep 2; seq 101 110\r");
    t.wait_for_row(0, "MARK");
    // While sleep runs: copy mode, up to MARK's line, select the line.
    t.send(b"\x01[");
    t.wait_for("[0/0]");
    t.send(b"kV");
    wait_until(&mut t, "the line selected", |t| t.term.display_row(0).cell(0).attrs.has(patter_vt::Attrs::INVERSE));
    // sleep ends: seq's ten lines push MARK into the history (whether the
    // view follows them or is held is not this test's business).
    t.pump(Duration::from_millis(3000));
    t.send(b"y");
    wait_until(&mut t, "the copy", |t| !clips(t).is_empty());
    assert_eq!(clips(&t)[0], "MARK");
}

/// Review R14. While the find prompt covers the status row, a click on
/// the row must not choose the window whose name was there before.
#[test]
fn a_click_on_the_find_prompt_is_not_a_click_on_a_window() {
    let srv = Server::with_config("rfindclick", SH);
    let mut t = srv.tty(&["new", "-s", "w"], (40, 8));
    t.wait_for("[w] 1:sh*");
    t.send(b"\x01c");
    t.wait_for_row(7, "[w] 1:sh- 2:sh*");
    t.send(b"\x01/");
    t.wait_for_row(7, "find:");
    // Where "1:sh-" was (columns 5 to 9, 1-based).
    t.send(b"\x1b[<0;6;8M\x1b[<0;6;8m");
    t.settle(Duration::from_millis(200));
    t.send(b"\x1b");
    t.wait_for("[w] 1:sh");
    assert_eq!(rows(&t.text())[7], "[w] 1:sh- 2:sh*", "the click on the prompt changed the window");
}

/// Review R15. `mouse = false`: the active pane's program has the mouse
/// (11.4). A button pressed in the pane and released outside it (on
/// another pane) must still be reported as released, at the pane's edge
/// (`Server::mouse_to`'s `clamp`, which no caller sets), or the program
/// believes the button is held.
#[test]
fn mouse_off_a_release_outside_the_pane_reaches_the_program() {
    let srv = Server::with_config("rmouseoff", "shell = \"/bin/sh\"\nmouse = false\n");
    let mut t = srv.tty(&["new", "-s", "m"], (101, 8));
    t.wait_for("[m] 1:sh*");
    t.send(b"\x01%");
    t.wait_for_row(0, &format!("{:<50}│$", "$"));
    // In the right pane (columns 52 to 101, 1-based): a program that asks
    // for presses and releases (SGR) and shows the 9 bytes of a report,
    // twice.
    t.send(b"clear; printf '\\033[?1000h\\033[?1006hRE''ADY\\n'; stty raw -echo; ");
    t.send(b"head -c 9 | od -An -c; head -c 9 | od -An -c; stty sane\r");
    t.wait_for("READY");
    wait_until(&mut t, "the mouse asked for", |t| t.term.modes().mouse == patter_vt::MouseTracking::Press);
    // (Without blanks and the divider: in raw mode od's lines run on and wrap.)
    let squeezed = |t: &Tty| t.text().split_whitespace().collect::<String>().replace('│', "");
    // Pressed in the right pane (its column 5, row 3): ESC [ < 0 ; 5 ; 3 M.
    t.send(b"\x1b[<0;56;3M");
    wait_until(&mut t, "the press in the pane's cells", |t| squeezed(t).contains("033[<0;5;3M"));
    // Released over the left pane: reported at the right pane's first column.
    t.send(b"\x1b[<0;5;3m");
    wait_until(&mut t, "the release at the pane's edge", |t| squeezed(t).contains("033[<0;1;3m"));
}

/// Review R17. A key pitter takes (a binding's, copy mode's) is not the
/// program's, and neither is its release (D-91: "no release follows, as
/// for any key a binding took"; the find prompt drops releases). A program
/// that asked for releases (kitty flag 2) gets the release of the leader
/// and of every key typed in copy mode.
#[test]
fn releases_of_keys_pitter_took_do_not_reach_the_program() {
    let srv = Server::with_config("rrelkeys", SH);
    let mut t = srv.tty(&["new", "-s", "k"], (40, 8));
    t.wait_for("[k] 1:sh*");
    t.send(b"clear; printf '\\033[>3u'; cat -v\r");
    wait_until(&mut t, "the pane's flags in the terminal", |t| t.term.modes().kitty_keyboard == 3);
    // A key that is the program's: press and release both reach it (the
    // terminal's echo shows the release).
    t.send(b"\x1b[120;1:1u\x1b[120;1:3u");
    t.wait_for("x^[[120;1:3u");
    // The leader (ctrl+a) pressed and released, then `[`: copy mode.
    t.send(b"\x1b[97;5u\x1b[97;5:3u");
    t.send(b"\x1b[91;1:1u\x1b[91;1:3u");
    t.wait_for("[0/0]");
    // In copy mode: `k` pressed and released, then `q` leaves.
    t.send(b"\x1b[107;1:1u\x1b[107;1:3u");
    t.send(b"\x1b[113;1:1u\x1b[113;1:3u");
    wait_until(&mut t, "copy mode left", |t| !t.text().contains("[0/0]"));
    t.settle(Duration::from_millis(200));
    assert_eq!(rows(&t.text())[0], "x^[[120;1:3u", "releases of pitter's keys reached the program");
}

/// Review R1 (crash), end to end: the leader mistyped as a blank, and the
/// configuration read again. The server must answer with the mistake and
/// keep its sessions; it panics (`default_bindings`' `expect`).
#[test]
fn a_blank_leader_on_reload_does_not_end_the_server() {
    let srv = Server::with_config("rleader", SH);
    let mut t = srv.tty(&["new", "-s", "l"], (40, 8));
    t.wait_for("[l] 1:sh*");
    std::fs::write(&srv.config, "shell = \"/bin/sh\"\nleader = \"ctrl+ \"\n").unwrap();
    let (ok, text) = srv.cmd(&["reload-config"]);
    assert!(!ok && text.contains("pitter.conf:2:"), "{text:?}");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("l: 1 window (40x8) (attached)\n")));
    assert!(!t.eof);
}

/// Review R18. A divider is dragged while the session's current window
/// changes (a key of the other hand, another terminal on the session, a
/// program ending). The drag is kept as a path into "the current window's
/// layout": the next motion moves a divider of the window now shown, one
/// the pointer never touched (here a horizontal one, placed by the
/// pointer's column).
#[test]
fn a_divider_drag_does_not_follow_into_another_window() {
    let srv = Server::with_config("rstale", SH);
    let mut t = srv.tty(&["new", "-s", "d"], (41, 12));
    t.wait_for("[d] 1:sh*");
    // Window 1: left and right. Window 2: top and bottom.
    t.send(b"\x01%");
    t.wait_for_row(0, &format!("{:<20}│$", "$"));
    t.send(b"\x01c");
    t.wait_for("[d] 1:sh- 2:sh*");
    t.send(b"\x01\"");
    t.wait_for_row(5, &"─".repeat(41));
    let two = "%2: [41x5] at 0,0\n%3: [41x5] at 0,6 (active)\n";
    assert_eq!(srv.cmd(&["list-panes", "-t", "d:2"]), (true, two.to_string()));
    // Back in window 1: the button goes down on its divider (column 21).
    t.send(b"\x011");
    t.wait_for("[d] 1:sh* 2:sh-");
    t.send(b"\x1b[<0;21;3M");
    // Window 2 becomes current; the pointer moves on, the button comes up.
    t.send(b"\x012");
    t.wait_for("[d] 1:sh- 2:sh*");
    t.send(b"\x1b[<32;31;3M");
    t.send(b"\x1b[<0;31;3m");
    t.settle(Duration::from_millis(200));
    assert_eq!(srv.cmd(&["list-panes", "-t", "d:2"]), (true, two.to_string()), "window 2's divider moved");
}

/// Review R19. `pitter -f file` with a relative name (the usual way to
/// try a configuration: `pitter -f pitter.conf`). The name is handed to
/// the server as written, and the server reads it after going to `/`: the
/// file is "not found", every setting is the default, and the status row
/// shows `pitter.conf: No such file or directory`.
#[test]
fn a_relative_configuration_file_is_the_one_named() {
    let srv = Server::new("rrelconf");
    std::fs::write(&srv.config, "shell = \"/bin/sh\"\nstatus = \"top\"\n").unwrap();
    let o = std::process::Command::new(PITTER)
        .current_dir(&srv.dir)
        .args(["-S", srv.s(), "-f", "pitter.conf", "new", "-d", "-s", "r"])
        .env("PS1", "$ ")
        .env("ENV", "")
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
    let mut t = srv.tty(&["attach", "-t", "r"], (40, 8));
    t.wait_for("[r] 1:");
    t.settle(Duration::from_millis(200));
    let screen = rows(&t.text());
    assert!(!t.text().contains("No such file"), "the file named was not read:\n{}", t.text());
    assert_eq!(screen[0], "[r] 1:sh*", "status = \"top\" of the file named:\n{}", t.text());
}

/// Alt+] then a key reaches the program at once (it was held as the start
/// of a string until BEL or ST); a paste whose end never comes is given
/// up after a few seconds with nothing read, and typing reaches the
/// program again (it was swallowed for good).
#[test]
fn held_input_is_not_held_for_good() {
    let srv = Server::with_config("rheld", SH);
    let mut t = srv.tty(&["new", "-s", "s"], (60, 10));
    t.wait_for("[s] 1:sh*");
    t.send(b"clear; printf 'RE''ADY\\n'; stty raw -echo; head -c 6 | od -An -c; stty sane\r");
    t.wait_for("READY");
    t.settle(Duration::from_millis(300)); // `stty` has run
    let squeezed = |t: &Tty| t.text().split_whitespace().collect::<String>();
    // Alt+] and a: ESC ] a to the program, without waiting.
    t.send(b"\x1b]a");
    // A paste that does not end: given up after 5 s with nothing read,
    // "hi" pasted; then z is typed.
    t.send(b"\x1b[200~hi");
    t.settle(Duration::from_millis(5600));
    t.send(b"z");
    wait_until(&mut t, "the program's six bytes", |t| squeezed(t).contains("033]ahiz"));
}

/// Fourth review's Later list: the find prompt closes when its pane is no
/// longer shown (another window made current from outside); it stayed
/// open, searching a pane that could not be seen, and took the keys.
#[test]
fn the_find_prompt_closes_with_its_window() {
    let srv = Server::with_config("rfindwin", SH);
    let mut t = srv.tty(&["new", "-s", "w"], (40, 8));
    t.wait_for("[w] 1:sh*");
    t.send(b"\x01c");
    t.wait_for_row(7, "[w] 1:sh- 2:sh*");
    t.send(b"\x01/");
    t.wait_for_row(7, "find:");
    assert!(srv.cmd(&["select-window", "-t", "w", "1"]).0);
    t.wait_for_row(7, "[w] 1:sh* 2:sh-");
    // Keys reach the shell again.
    t.send(b"echo ok\r");
    t.wait_for("ok");
}
