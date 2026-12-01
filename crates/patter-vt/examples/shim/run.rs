//! The shim's runner: a program on a pseudo-terminal feeding a `Terminal`,
//! driven by a script of steps. Shared by `examples/shim/main.rs` and
//! `tests/shim.rs`.

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use patter_pty::{Pty, PtyConfig, PtyWriter, WinSize};
use patter_vt::{GridSize, Host, TermOptions, Terminal, debug};

/// One step of the script, run in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Write bytes to the program.
    Send(Vec<u8>),
    /// Keep processing output for this long.
    Sleep(Duration),
    /// Process output until the screen contains this text.
    WaitFor(String),
    /// Process output until none has arrived for this long (the program
    /// has finished drawing, whatever order it drew in).
    Quiet(Duration),
    /// Resize the terminal and tell the program.
    Resize(u16, u16),
    /// Record the screen now.
    Dump,
}

/// What to run and how.
#[derive(Clone, Debug)]
pub struct Options {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<std::path::PathBuf>,
    pub cols: u16,
    pub rows: u16,
    pub steps: Vec<Step>,
    /// Limit for each `WaitFor` and for the program to finish after the steps.
    pub timeout: Duration,
    /// Dumps as ANSI text instead of the snapshot format.
    pub ansi: bool,
    /// Also dump the screen after the program has finished.
    pub final_dump: bool,
}

impl Options {
    pub fn new(program: &str, args: &[&str]) -> Options {
        Options {
            program: program.to_string(),
            args: args.iter().map(|s| s.to_string()).collect(),
            env: Vec::new(),
            cwd: None,
            cols: 80,
            rows: 24,
            steps: Vec::new(),
            timeout: Duration::from_secs(10),
            ansi: false,
            final_dump: true,
        }
    }
}

/// What happened.
#[derive(Debug)]
pub struct Outcome {
    /// The screens recorded by `Dump` steps and the final dump, in order.
    pub dumps: Vec<String>,
    /// The kitty keyboard flags at each dump.
    pub kitty_flags: Vec<u8>,
    /// The exit code, or 128 + signal; `None` if the program had to be killed.
    pub exit: Option<i32>,
    /// A step or the end timed out (the message says which).
    pub timed_out: Option<String>,
}

/// Replies from the terminal (DA, DSR, ...) go straight back to the program.
struct Replies<'a> {
    writer: &'a mut PtyWriter,
}

impl Host for Replies<'_> {
    fn write_to_pty(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
    }
}

struct Session {
    term: Terminal,
    pty: Pty,
    writer: PtyWriter,
    rx: Receiver<Vec<u8>>,
    eof: bool,
    ansi: bool,
}

impl Session {
    /// Processes output for up to `d` (less if the output ends).
    fn pump(&mut self, d: Duration) {
        let deadline = Instant::now() + d;
        while !self.eof {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(chunk) => {
                    let mut host = Replies { writer: &mut self.writer };
                    self.term.advance(&chunk, &mut host);
                }
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => self.eof = true,
            }
        }
    }

    /// Processes output until none arrives for `gap`; false if `deadline`
    /// passed first.
    fn settle(&mut self, gap: Duration, deadline: Instant) -> bool {
        while !self.eof {
            if Instant::now() >= deadline {
                return false;
            }
            match self.rx.recv_timeout(gap) {
                Ok(chunk) => {
                    let mut host = Replies { writer: &mut self.writer };
                    self.term.advance(&chunk, &mut host);
                }
                Err(RecvTimeoutError::Timeout) => return true,
                Err(RecvTimeoutError::Disconnected) => self.eof = true,
            }
        }
        true
    }

    fn contains(&self, text: &str) -> bool {
        debug::screen_text(&self.term).contains(text)
    }

    fn dump(&self) -> String {
        if self.ansi { debug::ansi(&self.term) } else { debug::snapshot(&self.term) }
    }
}

pub fn run(opts: &Options) -> io::Result<Outcome> {
    let size = WinSize::new(opts.cols, opts.rows);
    let cfg = PtyConfig {
        env: opts.env.clone(),
        cwd: opts.cwd.clone(),
        ..PtyConfig::command(&opts.program, opts.args.iter().cloned(), size)
    };
    let pty = Pty::spawn(&cfg)?;
    let mut reader = pty.reader()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 65536];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let writer = pty.writer()?;
    let term = Terminal::new(GridSize::new(opts.cols, opts.rows), TermOptions::default());
    let mut s = Session { term, pty, writer, rx, eof: false, ansi: opts.ansi };
    let mut out = Outcome { dumps: Vec::new(), kitty_flags: Vec::new(), exit: None, timed_out: None };

    for step in &opts.steps {
        match step {
            Step::Send(bytes) => {
                s.pump(Duration::ZERO);
                s.writer.write_all(bytes)?;
            }
            Step::Sleep(d) => s.pump(*d),
            Step::WaitFor(text) => {
                let deadline = Instant::now() + opts.timeout;
                while !s.contains(text) {
                    if s.eof || Instant::now() >= deadline {
                        out.timed_out = Some(format!("waiting for {text:?}"));
                        break;
                    }
                    s.pump(Duration::from_millis(20));
                }
            }
            Step::Quiet(gap) => {
                if !s.settle(*gap, Instant::now() + opts.timeout) {
                    out.timed_out = Some(format!("waiting for {gap:?} without output"));
                }
            }
            Step::Resize(cols, rows) => {
                s.pump(Duration::ZERO);
                s.term.resize(GridSize::new(*cols, *rows));
                s.pty.resize(WinSize::new(*cols, *rows))?;
            }
            Step::Dump => {
                s.pump(Duration::ZERO);
                out.dumps.push(s.dump());
                out.kitty_flags.push(s.term.modes().kitty_keyboard);
            }
        }
        if out.timed_out.is_some() {
            break;
        }
    }

    // Let the program finish; the output ends when it closes the terminal.
    let deadline = Instant::now() + opts.timeout;
    while !s.eof && Instant::now() < deadline && out.timed_out.is_none() {
        s.pump(Duration::from_millis(50));
    }
    if !s.eof && out.timed_out.is_none() {
        out.timed_out = Some(String::from("waiting for the program to finish"));
    }
    if s.eof {
        // The output can end before the program does (it may close its
        // terminal and keep running): wait for it within the timeout too.
        use std::os::unix::process::ExitStatusExt;
        let deadline = Instant::now() + opts.timeout;
        while s.pty.child_exited().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        match s.pty.child_exited() {
            Some(status) => out.exit = status.code().or(status.signal().map(|sig| 128 + sig)),
            None => out.timed_out = Some(String::from("waiting for the program to exit")),
        }
    }
    if opts.final_dump {
        out.dumps.push(s.dump());
        out.kitty_flags.push(s.term.modes().kitty_keyboard);
    }
    Ok(out)
}

/// Parses `\r`, `\n`, `\t`, `\e`, `\\` and `\xHH` in a `--send` argument.
pub fn unescape(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut it = s.bytes();
    while let Some(b) = it.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match it.next() {
            Some(b'r') => out.push(b'\r'),
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'e') => out.push(0x1b),
            Some(b'\\') => out.push(b'\\'),
            Some(b'x') => {
                let h: Vec<u8> = it.by_ref().take(2).collect();
                let v = std::str::from_utf8(&h).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                out.push(v.ok_or_else(|| format!("bad \\x escape in {s:?}"))?);
            }
            other => return Err(format!("unknown escape \\{} in {s:?}", other.map(|b| b as char).unwrap_or(' '))),
        }
    }
    Ok(out)
}
