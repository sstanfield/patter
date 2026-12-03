//! The harness of pitter's end-to-end tests: pitter runs on a
//! pseudo-terminal that feeds a `patter-vt` terminal (the "outer" terminal
//! a user would have), with a private server and configuration per test.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use patter_pty::{Pty, PtyConfig, PtyWriter, WinSize};
use patter_vt::{ClipboardKind, GridSize, Host, TermOptions, Terminal, debug};

pub const PITTER: &str = env!("CARGO_BIN_EXE_pitter");
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// What the outer terminal reported.
#[derive(Default)]
pub struct Rec {
    pub replies: Vec<u8>,
    pub title: String,
    pub bells: usize,
    pub clips: Vec<Vec<u8>>,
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
pub struct Tty {
    pub term: Terminal,
    pub pty: Pty,
    writer: PtyWriter,
    rx: Receiver<Vec<u8>>,
    pub eof: bool,
    pub host: Rec,
    /// While set, the terminal's output is not read (a slow terminal).
    pub paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Bytes the program wrote to the terminal, so far (measurements).
    pub received: usize,
}

impl Tty {
    pub fn run(program: &str, args: &[&str], size: (u16, u16), env: &[(&str, &str)]) -> Tty {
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
        Tty { term, pty, writer, rx, eof: false, host: Rec::default(), paused, received: 0 }
    }

    /// Processes output for up to `d`.
    pub fn pump(&mut self, d: Duration) {
        let until = Instant::now() + d;
        while !self.eof {
            match self.rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(chunk) => {
                    self.received += chunk.len();
                    self.term.advance(&chunk, &mut self.host);
                    let r = std::mem::take(&mut self.host.replies);
                    let _ = self.writer.write_all(&r);
                }
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => self.eof = true,
            }
        }
    }

    pub fn send(&mut self, b: &[u8]) {
        self.pump(Duration::ZERO);
        self.writer.write_all(b).unwrap();
        // Keys typed by a person come apart: an ESC is not glued to what
        // follows it into Alt+key.
        self.pump(Duration::from_millis(60));
    }

    /// Writes to the program without waiting (timings).
    pub fn write(&mut self, b: &[u8]) {
        self.writer.write_all(b).unwrap();
    }

    pub fn text(&self) -> String {
        debug::screen_text(&self.term)
    }

    pub fn wait_for(&mut self, text: &str) {
        let until = Instant::now() + TIMEOUT;
        while !self.text().contains(text) {
            assert!(!self.eof && Instant::now() < until, "waiting for {text:?}; the screen:\n{}", self.text());
            self.pump(Duration::from_millis(20));
        }
    }

    /// Processes output until none comes for `gap`.
    pub fn settle(&mut self, gap: Duration) {
        let until = Instant::now() + TIMEOUT;
        while !self.eof && Instant::now() < until {
            match self.rx.recv_timeout(gap) {
                Ok(chunk) => {
                    self.received += chunk.len();
                    self.term.advance(&chunk, &mut self.host);
                    let r = std::mem::take(&mut self.host.replies);
                    let _ = self.writer.write_all(&r);
                }
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => self.eof = true,
            }
        }
    }

    pub fn wait_end(&mut self) {
        let until = Instant::now() + TIMEOUT;
        while !self.eof {
            assert!(Instant::now() < until, "the program did not end; the screen:\n{}", self.text());
            self.pump(Duration::from_millis(20));
        }
    }
}

/// A private socket directory and the server on it, killed at the end.
pub struct Server {
    pub dir: PathBuf,
    pub socket: PathBuf,
    /// Its configuration file (never the user's own).
    pub config: PathBuf,
}

impl Server {
    pub fn new(name: &str) -> Server {
        // A socket's path has room for about 100 bytes: the temporary
        // directory if it is short (`TMPDIR`), else /tmp (macOS's own
        // temporary directory alone takes half).
        let tmp = std::env::temp_dir();
        let base = if tmp.as_os_str().len() <= 48 { tmp } else { PathBuf::from("/tmp") };
        let dir = base.join(format!("pitter-e2e-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        patter_mux::paths::ensure_private_dir(&dir).unwrap();
        let socket = dir.join("s");
        let config = dir.join("pitter.conf");
        std::fs::write(&config, "").unwrap();
        Server { dir, socket, config }
    }

    /// A server whose configuration is `text`.
    pub fn with_config(name: &str, text: &str) -> Server {
        let s = Server::new(name);
        std::fs::write(&s.config, text).unwrap();
        s
    }

    pub fn s(&self) -> &str {
        self.socket.to_str().unwrap()
    }

    /// `pitter -S socket args...` without a terminal: status and output.
    pub fn cmd(&self, args: &[&str]) -> (bool, String) {
        // The environment a server started here gives its panes.
        let o = std::process::Command::new(PITTER)
            .arg("-S")
            .arg(&self.socket)
            .arg("-f")
            .arg(&self.config)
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
    pub fn tty(&self, args: &[&str], size: (u16, u16)) -> Tty {
        let config = self.config.to_str().unwrap();
        let mut all = vec!["-S", self.s(), "-f", config];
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

pub const DETACH: &[u8] = b"\x01d";

pub fn installed(program: &str) -> bool {
    std::process::Command::new("sh")
        .args(["-c", &format!("command -v {program}")])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Lines of a screen's text (trailing blanks trimmed by the core).
pub fn rows(text: &str) -> Vec<String> {
    let mut v: Vec<String> = text.lines().map(str::to_string).collect();
    while v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v
}

impl Tty {
    /// Waits until row `r` reads `want` (trailing blanks trimmed).
    pub fn wait_for_row(&mut self, r: usize, want: &str) {
        let until = Instant::now() + TIMEOUT;
        loop {
            let got = rows(&self.text());
            if got.get(r).map(String::as_str).unwrap_or("") == want.trim_end() {
                return;
            }
            assert!(
                !self.eof && Instant::now() < until,
                "waiting for row {r} {want:?}; the screen:\n{}",
                got.join("\n")
            );
            self.pump(Duration::from_millis(20));
        }
    }

    /// Waits until the screen is `want` (rows; blank rows at the end may
    /// be left out), and fails showing both if it never is.
    pub fn wait_screen<S: AsRef<str>>(&mut self, want: &[S]) {
        let until = Instant::now() + TIMEOUT;
        let mut want: Vec<String> = want.iter().map(|r| r.as_ref().trim_end().to_string()).collect();
        while want.last().is_some_and(|l| l.is_empty()) {
            want.pop();
        }
        loop {
            let got = rows(&self.text());
            if got == want {
                return;
            }
            if self.eof || Instant::now() >= until {
                panic!("the screen:\n{}\nwanted:\n{}", got.join("\n"), want.join("\n"));
            }
            self.pump(Duration::from_millis(20));
        }
    }
}
