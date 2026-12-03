//! pitter's boundaries: the socket and its file, the descriptors a server
//! keeps and may open, a client's terminal when the client is ended, what a
//! stalled client costs the server, names that read as targets. From the
//! review of 2026-12-02 (`design/decisions.md`), one test per finding. End
//! to end, with the harness of the other tests (a private server per test).
#![cfg(unix)]

mod common;

use std::io::Read;
use std::time::{Duration, Instant};

use common::*;

/// Every pane runs `/bin/sh` (not the user's shell).
const SH: &str = "shell = \"/bin/sh\"\n";

/// The server answers `ls` (it is alive and its loop turns).
fn alive(srv: &Server) -> bool {
    let (ok, text) = srv.cmd(&["ls"]);
    ok && !text.contains("no server")
}

/// Two terminals of different sizes on one session, the bigger one active:
/// the smaller one sees the top-left part (model.rs). A link (or a
/// selection, or a search match) in the part the smaller terminal does not
/// show must not be drawn into its frame: the overlays index the frame
/// without clipping, and the server panics (every session is lost).
#[test]
fn a_link_outside_a_smaller_clients_view_does_not_kill_the_server() {
    let srv = Server::with_config("small", SH);
    let mut big = srv.tty(&["new", "-s", "two"], (100, 40));
    big.wait_for("$");
    // Links on every row of the big terminal.
    big.send(b"i=0; while [ $i -lt 60 ]; do echo https://example.com/$i; i=$((i+1)); done\r");
    big.wait_for("https://example.com/59");
    // A smaller terminal attaches (the session takes its size) ...
    let mut small = srv.tty(&["attach", "-t", "two"], (60, 12));
    small.wait_for("[two]");
    // ... and the big one is used again: the session is 100x40 again, and
    // the small one is drawn the top-left 60x12 of it.
    big.send(b"echo again\r");
    big.wait_for("again");
    small.pump(Duration::from_millis(500));
    big.pump(Duration::from_millis(100));
    assert!(alive(&srv), "the server died; the big terminal:\n{}", big.text());
    assert!(!big.text().contains("[lost server]"), "{}", big.text());
    assert!(!small.text().contains("[lost server]"), "{}", small.text());
    big.send(DETACH);
    big.wait_for("[detached");
}

/// What the terminal sends that is not typing (the answer to pitter's own
/// XTVERSION query, a mouse report) may arrive in two pieces with a pause
/// longer than `escape_time` between them (a slow or lossy ssh
/// connection). The pause decides only whether a lone ESC is the Escape
/// key; the rest of a sequence that was begun must not be typed into the
/// pane's program. (The first piece was dropped after 20 ms and the second
/// came through as keys: "ter 0.3.1" and "5M" at the shell's prompt.)
#[test]
fn a_reply_that_arrives_in_two_pieces_is_not_typed_into_the_pane() {
    let srv = Server::with_config("split-reply", SH);
    let mut t = srv.tty(&["new", "-s", "r"], (60, 10));
    t.wait_for("$");
    t.settle(Duration::from_millis(200));
    // XTVERSION's answer, `DCS > | name ST`.
    t.write(b"\x1bP>|pat");
    t.pump(Duration::from_millis(250));
    t.write(b"ter 0.3.1\x1b\\");
    t.pump(Duration::from_millis(250));
    // A mouse report (motion with no button, column 10, row 5).
    t.write(b"\x1b[<35;10;");
    t.pump(Duration::from_millis(250));
    t.write(b"5M");
    t.pump(Duration::from_millis(250));
    t.send(b"echo ok\r");
    t.wait_for("ok\n");
    assert_eq!(rows(&t.text())[0], "$ echo ok", "the screen:\n{}", t.text());
}

/// The server a client starts keeps none of the client's descriptors
/// (tmux closes everything from 3 up when it becomes a daemon): only its
/// own. A descriptor the client inherited (here 9, a copy of the pipe the
/// test reads; in life a lock file of the script that ran `pitter new -d`,
/// a pipe to its caller) stayed open in the server for as long as it
/// lived: the reader of the pipe never saw its end.
#[test]
fn the_server_keeps_no_descriptor_of_the_client_that_started_it() {
    let srv = Server::new("inherit");
    let line = format!("{PITTER} -S {} -f {} new -d -s leak -- sleep 60 9>&1", srv.s(), srv.config.display());
    let mut child = std::process::Command::new("sh")
        .args(["-c", &line])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        let _ = tx.send(text);
    });
    assert!(child.wait().unwrap().success());
    // The client is gone; the session's server runs on.
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("leak: 1 window (80x24)\n")));
    let text = rx.recv_timeout(Duration::from_secs(3));
    assert_eq!(text.as_deref(), Ok("leak\n"), "the pipe is still open somewhere: in the server");
}

/// `-S` with a relative path names a socket relative to where pitter is
/// run. The server changes to `/` before it binds, so it looked for the
/// socket's directory there and did not start.
#[test]
fn a_relative_socket_path_is_relative_to_the_clients_directory() {
    let srv = Server::new("relative");
    let run = |args: &[&str]| {
        let o = std::process::Command::new(PITTER)
            .current_dir(srv.dir.parent().unwrap())
            .arg("-S")
            .arg(format!("{}/rel", srv.dir.file_name().unwrap().to_str().unwrap()))
            .arg("-f")
            .arg(&srv.config)
            .args(args)
            .output()
            .unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
    };
    let made = run(&["new", "-d", "-s", "rel", "--", "sleep", "60"]);
    let listed = run(&["ls"]);
    let _ = run(&["kill-server"]);
    assert_eq!(made, (true, String::from("rel\n")));
    assert_eq!(listed, (true, String::from("rel: 1 window (80x24)\n")));
}

/// A client ended with SIGTERM (`kill`, a logout, a shutdown) leaves the
/// terminal as it found it, as a detach does: the main screen, no mouse
/// reports, no bracketed paste, the kitty flags popped, key pass-through
/// off. (It died where it stood: the shell that ran it got its prompt on
/// the alternate screen, with every mouse movement typed at it.)
#[test]
fn a_terminated_client_restores_its_terminal() {
    let srv = Server::with_config("sigterm", SH);
    let mut t = srv.tty(&["new", "-s", "term"], (80, 24));
    t.wait_for("[term]");
    t.settle(Duration::from_millis(200));
    assert!(t.term.modes().alt_screen && t.term.modes().bracketed_paste, "attached");
    let pid = t.pty.pid().to_string();
    assert!(std::process::Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
    t.wait_end();
    let m = t.term.modes();
    assert!(!m.alt_screen, "still on the alternate screen");
    assert_eq!(m.mouse, patter_vt::MouseTracking::None, "the mouse is still reported");
    assert!(!m.bracketed_paste, "bracketed paste is still on");
    assert!(!m.focus_reporting, "focus reports are still on");
    assert_eq!(m.kitty_keyboard, 0, "the kitty flags were not popped");
    assert!(!m.key_passthrough, "key pass-through is still on");
    // The session is still there.
    let (ok, ls) = srv.cmd(&["ls"]);
    assert!(ok && ls.starts_with("term: 1 window"), "{ls:?}");
}

/// The server allows itself 2000 panes (`MAX_PANES`), and a pane takes
/// about seven descriptors. With the soft limit a login shell has on macOS
/// (256) that is some 35 panes, then "Too many open files" for every
/// split, and no descriptor left to accept a second client with. A server
/// raises its soft limit to the hard one when it starts (tmux does). Here
/// the soft limit is 64, the hard one whatever the test runs under: 20
/// windows must fit.
#[test]
fn the_server_raises_its_descriptor_limit() {
    let srv = Server::with_config("nofile", SH);
    let line = format!(
        "ulimit -S -n 64 && exec {PITTER} -S {} -f {} new -d -s fd -- sleep 300",
        srv.s(),
        srv.config.display()
    );
    let o = std::process::Command::new("sh").args(["-c", &line]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut failed = None;
    for n in 2..=21 {
        let (ok, text) = srv.cmd(&["new-window", "-t", "fd"]);
        if !ok {
            failed = Some((n, text));
            break;
        }
    }
    // Whatever happened, the server still answers.
    let (ok, windows) = srv.cmd(&["list-windows", "-t", "fd"]);
    assert!(ok, "the server no longer answers: {windows:?}");
    assert_eq!(failed, None, "window number and error; {} windows were made", windows.lines().count());
    assert_eq!(windows.lines().count(), 21);
}

/// `pitter new` where standard input is not a terminal (a script, cron,
/// `ssh host pitter` without `-t`) fails, and must fail before it asks the
/// server for anything: the session was made first, so every such run left
/// a session with a shell behind that nobody knew of.
#[test]
fn new_without_a_terminal_leaves_no_session_behind() {
    let srv = Server::new("notty");
    // A session of our own keeps the server there to be asked.
    assert_eq!(srv.cmd(&["new", "-d", "-s", "keep", "--", "sleep", "60"]), (true, String::from("keep\n")));
    let (ok, text) = srv.cmd(&["new", "-s", "orphan", "--", "sleep", "60"]);
    assert!(!ok, "attached without a terminal? {text:?}");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("keep: 1 window (80x24)\n")), "after {text:?}");
}

/// A target is a session's name, `name:window` or `%pane`: a session's
/// name that reads as one of the other two (`a:1`, `%0`) cannot be told
/// from them, and `kill -t a:1` ended session `a`. Such names are refused
/// when a session is made or renamed.
#[test]
fn a_session_name_cannot_read_as_another_target() {
    let srv = Server::new("names");
    assert_eq!(srv.cmd(&["new", "-d", "-s", "a", "--", "sleep", "60"]), (true, String::from("a\n")));
    for name in ["a:1", "%0"] {
        let (ok, text) = srv.cmd(&["new", "-d", "-s", name, "--", "sleep", "60"]);
        assert!(!ok && text.contains("bad session name"), "{name}: {ok} {text:?}");
        let (ok, text) = srv.cmd(&["rename-session", "-t", "a", name]);
        assert!(!ok, "renamed to {name}: {text:?}");
    }
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("a: 1 window (80x24)\n")));
}

/// The same flood, measured: while the client is stalled the server keeps
/// the last few stores (`HostState` keeps 8 between two looks), not all
/// of them. 100 stores of 700 kB each (70 MB) stayed in `Client::pending`
/// until the client read again; a program that never stops takes all the
/// memory there is, and every session with it.
#[test]
fn clipboard_stores_for_a_stalled_client_are_bounded_in_the_server() {
    let srv = Server::new("clipmem");
    let done = srv.dir.join("done");
    let script = format!(
        "printf 'ready\\n'; sleep 0.5; b=$(head -c 700000 /dev/zero | tr '\\0' A); i=0; \
         while [ $i -lt 100 ]; do printf '\\033]52;c;%s\\007' \"$b\"; i=$((i+1)); done; \
         echo \"$PITTER\" > {}; sleep 30",
        done.display()
    );
    let mut t = srv.tty(&["new", "-s", "m", "--", "sh", "-c", &script], (80, 24));
    t.wait_for("ready");
    t.paused.store(true, std::sync::atomic::Ordering::Release);
    let until = Instant::now() + Duration::from_secs(60);
    while !done.exists() {
        assert!(Instant::now() < until, "the program did not finish");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));
    // PITTER is socket,server pid,session,pane.
    let var = std::fs::read_to_string(&done).unwrap();
    let pid = var.trim().rsplit(',').nth(2).unwrap().to_string();
    let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid]).output().unwrap();
    let rss_kb: u64 = String::from_utf8_lossy(&o.stdout).trim().parse().expect("the server's memory");
    t.paused.store(false, std::sync::atomic::Ordering::Release);
    assert!(rss_kb < 40 * 1024, "the server holds {} MB after 70 MB of clipboard stores", rss_kb / 1024);
}

/// A program that stores to the clipboard again and again (OSC 52, up to
/// 1 MiB each) while the client's terminal is not read (a stalled ssh
/// connection, flow control): what waits for the client stays bounded and
/// what is sent later is a message the client accepts. The stores piled up
/// in `Client::pending` without limit (the server's memory), and went out
/// as one `Output` frame larger than `MAX_FRAME`, which the client takes
/// for a broken server and leaves ("[lost server]").
#[test]
fn clipboard_stores_for_a_stalled_client_do_not_cost_it_the_session() {
    let srv = Server::new("clips");
    let script = "printf 'ready\\n'; sleep 0.5; b=$(head -c 700000 /dev/zero | tr '\\0' A); i=0; \
                  while [ $i -lt 40 ]; do printf '\\033]52;c;%s\\007' \"$b\"; i=$((i+1)); done; \
                  echo finished-$((40+2)); sleep 30";
    let mut t = srv.tty(&["new", "-s", "c", "--", "sh", "-c", script], (80, 24));
    t.wait_for("ready");
    t.paused.store(true, std::sync::atomic::Ordering::Release);
    // The program is done long before this (28 MB through a terminal).
    std::thread::sleep(Duration::from_secs(6));
    t.paused.store(false, std::sync::atomic::Ordering::Release);
    let until = Instant::now() + TIMEOUT;
    while !t.text().contains("finished-42") && !t.eof && Instant::now() < until {
        t.pump(Duration::from_millis(20));
    }
    let (ok, ls) = srv.cmd(&["ls"]);
    assert!(ok && ls.starts_with("c: 1 window (80x24)"), "the server: {ls:?}");
    assert!(!t.text().contains("[lost server]"), "the server lives ({ls:?}) but the client left: {}", t.text());
    assert!(t.text().contains("finished-42"), "{}", t.text());
    assert_eq!(ls, "c: 1 window (80x24) (attached)\n");
}
