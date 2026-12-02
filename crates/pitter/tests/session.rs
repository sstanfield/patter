//! pitter end to end (the multiplexer plan's P3 acceptance): the client
//! runs on a pseudo-terminal that feeds a `patter-vt` terminal (the
//! "outer" terminal a user would have), with a private server per test.
#![cfg(unix)]

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use patter_pty::{Pty, PtyConfig, PtyWriter, WinSize};
use patter_vt::{ClipboardKind, GridSize, Host, TermOptions, Terminal, debug};

const PITTER: &str = env!("CARGO_BIN_EXE_pitter");
const TIMEOUT: Duration = Duration::from_secs(15);

/// What the outer terminal reported.
#[derive(Default)]
struct Rec {
    replies: Vec<u8>,
    title: String,
    bells: usize,
    clips: Vec<Vec<u8>>,
}

impl Host for Rec {
    fn write_to_pty(&mut self, bytes: &[u8]) {
        self.replies.extend_from_slice(bytes);
    }
    fn set_title(&mut self, title: &str) {
        self.title = title.to_string();
    }
    fn bell(&mut self) {
        self.bells += 1;
    }
    fn clipboard_store(&mut self, _kind: ClipboardKind, data: &[u8]) {
        self.clips.push(data.to_vec());
    }
}

/// A program on a pseudo-terminal, shown by a `Terminal`.
struct Tty {
    term: Terminal,
    pty: Pty,
    writer: PtyWriter,
    rx: Receiver<Vec<u8>>,
    eof: bool,
    host: Rec,
    /// While set, the terminal's output is not read (a slow terminal).
    paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Tty {
    fn run(program: &str, args: &[&str], size: (u16, u16), env: &[(&str, &str)]) -> Tty {
        let ws = WinSize::new(size.0, size.1);
        let cfg = PtyConfig {
            env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..PtyConfig::command(program, args.iter().map(|a| a.to_string()), ws)
        };
        let pty = Pty::spawn(&cfg).expect("spawn");
        let mut reader = pty.reader().unwrap();
        let (tx, rx) = mpsc::channel();
        let paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let p = paused.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 65536];
            loop {
                while p.load(std::sync::atomic::Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let Ok(n) = reader.read(&mut buf) else { break };
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let writer = pty.writer().unwrap();
        let term = Terminal::new(GridSize::new(size.0, size.1), TermOptions::default());
        Tty { term, pty, writer, rx, eof: false, host: Rec::default(), paused }
    }

    /// Processes output for up to `d`.
    fn pump(&mut self, d: Duration) {
        let until = Instant::now() + d;
        while !self.eof {
            match self.rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(chunk) => {
                    self.term.advance(&chunk, &mut self.host);
                    let r = std::mem::take(&mut self.host.replies);
                    let _ = self.writer.write_all(&r);
                }
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => self.eof = true,
            }
        }
    }

    fn send(&mut self, b: &[u8]) {
        self.pump(Duration::ZERO);
        self.writer.write_all(b).unwrap();
        // Keys typed by a person come apart: an ESC is not glued to what
        // follows it into Alt+key.
        self.pump(Duration::from_millis(60));
    }

    fn text(&self) -> String {
        debug::screen_text(&self.term)
    }

    fn wait_for(&mut self, text: &str) {
        let until = Instant::now() + TIMEOUT;
        while !self.text().contains(text) {
            assert!(!self.eof && Instant::now() < until, "waiting for {text:?}; the screen:\n{}", self.text());
            self.pump(Duration::from_millis(20));
        }
    }

    /// Processes output until none comes for `gap`.
    fn settle(&mut self, gap: Duration) {
        let until = Instant::now() + TIMEOUT;
        while !self.eof && Instant::now() < until {
            match self.rx.recv_timeout(gap) {
                Ok(chunk) => {
                    self.term.advance(&chunk, &mut self.host);
                    let r = std::mem::take(&mut self.host.replies);
                    let _ = self.writer.write_all(&r);
                }
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => self.eof = true,
            }
        }
    }

    fn wait_end(&mut self) {
        let until = Instant::now() + TIMEOUT;
        while !self.eof {
            assert!(Instant::now() < until, "the program did not end; the screen:\n{}", self.text());
            self.pump(Duration::from_millis(20));
        }
    }
}

/// A private socket directory and the server on it, killed at the end.
struct Server {
    dir: PathBuf,
    socket: PathBuf,
}

impl Server {
    fn new(name: &str) -> Server {
        // A socket's path has room for about 100 bytes: the temporary
        // directory if it is short (`TMPDIR`), else /tmp (macOS's own
        // temporary directory alone takes half).
        let tmp = std::env::temp_dir();
        let base = if tmp.as_os_str().len() <= 48 { tmp } else { PathBuf::from("/tmp") };
        let dir = base.join(format!("pitter-e2e-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        patter_mux::paths::ensure_private_dir(&dir).unwrap();
        let socket = dir.join("s");
        Server { dir, socket }
    }

    fn s(&self) -> &str {
        self.socket.to_str().unwrap()
    }

    /// `pitter -S socket args...` without a terminal: status and output.
    fn cmd(&self, args: &[&str]) -> (bool, String) {
        // The environment a server started here gives its panes.
        let o = std::process::Command::new(PITTER)
            .arg("-S")
            .arg(&self.socket)
            .args(args)
            .env("PS1", "$ ")
            .env("ENV", "")
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&o.stderr));
        (o.status.success(), text)
    }

    /// pitter on a terminal of `size`.
    fn tty(&self, args: &[&str], size: (u16, u16)) -> Tty {
        let mut all = vec!["-S", self.s()];
        all.extend_from_slice(args);
        Tty::run(PITTER, &all, size, &[("PS1", "$ "), ("ENV", "")])
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.cmd(&["kill-server"]);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const DETACH: &[u8] = b"\x01d";

fn installed(program: &str) -> bool {
    std::process::Command::new("sh")
        .args(["-c", &format!("command -v {program}")])
        .output()
        .is_ok_and(|o| o.status.success())
}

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
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("work: 80x24\n")));

    let mut t = srv.tty(&["attach", "-t", "work"], (100, 30));
    t.wait_for("one-2");
    t.send(b"stty size\r");
    t.wait_for("30 100");
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("work: 100x30 (attached)\n")));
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

    // The editor alone at that size, with the TERM pitter gives its panes.
    let term = patter_session::terminfo::detect();
    let mut alone = Tty::run(editor[0], &editor[1..], (100, 30), &[("TERM", term)]);
    alone.wait_for("~");
    for k in keys {
        alone.send(k);
    }
    alone.settle(Duration::from_millis(500));
    // The text and the cursor (a blank the editor cleared and one pitter
    // never wrote look alike).
    assert_eq!(t.text(), alone.text());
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
    assert_eq!(srv.cmd(&["ls"]), (true, String::from("b: 100x24 (attached)\n")));
}
