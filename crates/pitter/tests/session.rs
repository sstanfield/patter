//! pitter end to end (the multiplexer plan's P3 acceptance): the client
//! runs on a pseudo-terminal that feeds a `patter-vt` terminal (the
//! "outer" terminal a user would have), with a private server per test.
#![cfg(unix)]

mod common;

use std::time::{Duration, Instant};

use common::*;

/// Detach, then attach from a terminal of another size: the session is
/// still there, at the new size.
#[test]
fn a_session_outlives_its_terminal() {
    let srv = Server::new("outlive");
    let mut t = srv.tty(&["new", "-s", "work", "--", "sh"], (80, 24));
    t.wait_for("$");
    t.send(b"echo one-$((1+1))\r");
    t.wait_for("one-2");
    t.send(DETACH);
    t.wait_for("[detached (from session work)]");
    t.wait_end();
    // The terminal is back as it was: main screen, no mouse, no kitty flags.
    assert!(!t.term.modes().alt_screen);
    assert!(!t.term.modes().bracketed_paste);
    assert_eq!(t.term.modes().kitty_keyboard, 0);
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("work: 1 window (80x24)\n")));

    let mut t = srv.tty(&["attach", "-t", "work"], (100, 30));
    t.wait_for("one-2");
    // The status row takes the last row.
    t.send(b"stty size\r");
    t.wait_for("29 100");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("work: 1 window (100x30) (attached)\n")));
    t.send(b"exit\r");
    t.wait_for("[exited]");
    t.wait_end();
}

/// An editor in pitter, detached and attached again at another size,
/// shows what it shows alone at that size.
fn editor_after_attaching_at_another_size(name: &str, editor: &[&str]) {
    if !installed(editor[0]) {
        eprintln!("{} is not installed: skipped", editor[0]);
        return;
    }
    let keys: &[&[u8]] = &[b"ihello pitter", b"\x1b", b"o", b"second line \xe4\xb8\xad\xe6\x96\x87", b"\x1b"];
    let srv = Server::new(name);
    let mut args = vec!["new", "--"];
    args.extend(editor);
    let mut t = srv.tty(&args, (80, 24));
    t.wait_for("~");
    for k in keys {
        t.send(k);
    }
    t.settle(Duration::from_millis(300));
    t.send(DETACH);
    t.wait_for("[detached");
    t.wait_end();
    let mut t = srv.tty(&["attach"], (100, 30));
    t.wait_for("second line");
    t.settle(Duration::from_millis(500));

    // The editor alone at that size less the status row, with the TERM
    // pitter gives its panes.
    let term = patter_session::terminfo::detect();
    let mut alone = Tty::run(editor[0], &editor[1..], (100, 29), &[("TERM", term)]);
    alone.wait_for("~");
    for k in keys {
        alone.send(k);
    }
    alone.settle(Duration::from_millis(500));
    // The text and the cursor (a blank the editor cleared and one pitter
    // never wrote look alike).
    let text = t.text();
    let rows: Vec<&str> = text.lines().collect();
    let alone_text = alone.text();
    let alone_rows: Vec<&str> = alone_text.lines().collect();
    assert_eq!(rows[..29], alone_rows[..]);
    assert_eq!(rows[29], format!("[0] 1:{}*", editor[0]));
    let (a, b) = (t.term.cursor(), alone.term.cursor());
    assert_eq!((a.col, a.row, a.visible), (b.col, b.row, b.visible));

    t.send(b":q!\r");
    t.wait_for("[exited]");
    t.wait_end();
}

// Both editors: a short wait after ESC (without a configuration they wait
// up to a second to see whether it starts a key's sequence), no pending
// keys shown, no swap file (they run in this directory, and the copy run
// alone is hung up at the end), no history file.

#[test]
fn vim_after_attaching_at_another_size_is_vim() {
    let vim = ["vim", "-u", "NONE", "-N", "-n", "-i", "NONE", "-c", "set ttimeout ttimeoutlen=10 noshowcmd"];
    editor_after_attaching_at_another_size("vim", &vim);
}

#[test]
fn nvim_after_attaching_at_another_size_is_nvim() {
    let nvim = ["nvim", "--clean", "-n", "-i", "NONE", "-c", "set ttimeoutlen=10 noshowcmd"];
    editor_after_attaching_at_another_size("nvim", &nvim);
}

/// A session that ends while its client is behind still shows the
/// client the end: the server, leaving with its last session, waits for
/// the client's last messages to go out (it left without them: "[lost
/// server]"). The client is made slow by not reading its terminal.
#[test]
fn the_last_session_ending_is_reported() {
    let srv = Server::new("last");
    // Ten screens of 20,000 characters, each its own frame: more than the
    // socket and the client hold while the terminal is not read.
    let fill = "for c in a b c d e f g h i j; do head -c 20000 /dev/zero | tr '\\0' $c; sleep 0.05; done";
    let mut t = srv.tty(&["new", "--", "sh", "-c", &format!("echo ready; sleep 0.3; {fill}")], (250, 80));
    t.wait_for("ready");
    t.paused.store(true, std::sync::atomic::Ordering::Release);
    std::thread::sleep(Duration::from_millis(1200));
    t.paused.store(false, std::sync::atomic::Ordering::Release);
    t.wait_end();
    assert!(t.text().contains("[exited]"), "{}", t.text());
}

/// A client killed with SIGKILL (its terminal gone without a word) leaves
/// the session running for the next.
#[test]
fn a_killed_client_leaves_the_session() {
    let srv = Server::new("killed");
    let mut t = srv.tty(&["new", "-s", "k", "--", "sh"], (80, 24));
    t.wait_for("$");
    t.send(b"echo marker-$((6*7))\r");
    t.wait_for("marker-42");
    let pid = t.pty.pid().to_string();
    assert!(std::process::Command::new("kill").args(["-9", &pid]).status().unwrap().success());
    t.wait_end();
    let until = Instant::now() + TIMEOUT;
    while srv.cmd(&["ls"]).1.contains("attached") {
        assert!(Instant::now() < until, "still attached: {:?}", srv.cmd(&["ls"]));
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut t = srv.tty(&["attach", "-t", "k"], (80, 24));
    t.wait_for("marker-42");
    t.send(b"exit\r");
    t.wait_for("[exited]");
}

/// `sleep 300 & exit` ends the session (D-80): a job left holding the
/// terminal does not keep it, and with the last session the server goes.
#[test]
fn a_job_left_behind_does_not_keep_the_session() {
    let srv = Server::new("job");
    let mut t = srv.tty(&["new", "--", "sh"], (80, 24));
    t.wait_for("$");
    t.send(b"sleep 300 & exit\r");
    t.wait_for("[exited]");
    t.wait_end();
    let until = Instant::now() + TIMEOUT;
    loop {
        let (ok, text) = srv.cmd(&["ls"]);
        if !ok && text.contains("no server running") {
            break;
        }
        assert!(Instant::now() < until, "the server is still there: {ok} {text:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!srv.socket.exists(), "the socket is removed");
}

/// A pane's program inherits no descriptor of the server's (its socket,
/// clients, another pane's terminal): only standard input, output, error.
#[test]
fn no_descriptors_leak_into_panes() {
    let srv = Server::new("fds");
    assert_eq!(srv.cmd(&["new", "-d", "-s", "other", "--", "sleep", "60"]), (true, String::from("other\n")));
    let script = "ls /dev/fd/ | tr '\\n' ' '; echo END; sleep 1";
    let mut t = srv.tty(&["new", "--", "sh", "-c", script], (80, 24));
    t.wait_for("END");
    let line = |t: &Tty| t.text().lines().find(|l| l.contains("END")).unwrap().trim_end().to_string();
    // The same, started directly: ls's own descriptors (3, and 4 on macOS).
    let mut alone = Tty::run("sh", &["-c", script], (80, 24), &[]);
    alone.wait_for("END");
    assert_eq!(line(&t), line(&alone));
    assert!(line(&alone).starts_with("0 1 2 3 "), "{:?}", line(&alone));
    t.wait_for("[exited]");
}

/// The title, the bell, OSC 52 stores and the kitty keyboard flags a
/// pane's program sets reach the outer terminal.
#[test]
fn title_bell_clipboard_and_kitty_flags_pass_through() {
    let srv = Server::new("pass");
    let mut t = srv.tty(&["new", "--", "sh"], (80, 24));
    t.wait_for("$");
    t.send(b"printf '\\033]2;my title\\007\\007\\033]52;c;aGVsbG8=\\007\\033[>1u'; echo done\r");
    t.wait_for("done");
    t.settle(Duration::from_millis(200));
    assert_eq!(t.host.title, "my title");
    assert!(t.host.bells >= 1);
    assert_eq!(t.host.clips, vec![b"hello".to_vec()]);
    assert_eq!(t.term.modes().kitty_keyboard, 1, "the pane's flags, mirrored");
    // Keys still reach the shell, encoded for its flags (it reads them as
    // text: plain characters are text with flag 1).
    t.send(b"\x1b[=0;1uecho back\r");
    t.wait_for("back");
    t.send(DETACH);
    t.wait_for("[detached");
    assert_eq!(t.term.modes().kitty_keyboard, 0, "popped on leaving");
}

/// A paste reaches the pane checked again: no control characters.
#[test]
fn a_paste_is_checked_for_the_pane() {
    let srv = Server::new("paste");
    let mut t = srv.tty(&["new", "--", "sh"], (80, 24));
    t.wait_for("$");
    t.send(b"\x1b[200~echo pa\x03sted\x1b[201~");
    t.send(b"\r");
    t.wait_for("pasted");
    t.send(b"exit\r");
    t.wait_for("[exited]");
}

/// Mistakes are refused with a message: a session that does not exist, a
/// name taken, attaching to the session one is in.
#[test]
fn refusals() {
    let srv = Server::new("refuse");
    let (ok, text) = srv.cmd(&["attach", "-t", "x"]);
    assert!(!ok && text.contains("no server running"), "{text:?}");
    assert_eq!(srv.cmd(&["new", "-d", "-s", "a", "--", "sleep", "60"]), (true, String::from("a\n")));
    let (ok, text) = srv.cmd(&["new", "-d", "-s", "a", "--", "sleep", "60"]);
    assert!(!ok && text.contains("duplicate session: a"), "{text:?}");
    let mut t = srv.tty(&["attach", "-t", "nosuch"], (80, 24));
    t.wait_for("can't find session: nosuch");
    t.wait_end();
    let line = format!("{PITTER} -S {} attach -t a; echo rc=$?\r", srv.s());
    let mut t = srv.tty(&["new", "-s", "b", "--", "sh"], (100, 24));
    t.wait_for("$");
    t.send(line.as_bytes());
    t.wait_for("rc=1");
    assert!(t.text().contains("already in a pitter session"), "{}", t.text());
    let (ok, text) = srv.cmd(&["kill", "-t", "a"]);
    assert!(ok, "{text:?}");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("b: 1 window (100x24) (attached)\n")));
}
