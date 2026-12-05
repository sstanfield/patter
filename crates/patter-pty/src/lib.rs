//! Pseudo-terminal and child process for patter.
//!
//! [`Pty::spawn`] starts a program on a new pseudo-terminal; the terminal
//! reads its output through a [`PtyReader`] (usually on its own thread) and
//! writes input through a [`PtyWriter`]. Unix only for now: on other targets
//! `spawn` returns [`io::ErrorKind::Unsupported`]. Nothing Unix-specific is in
//! the public API except `AsRawFd` (behind `cfg(unix)`), so a ConPTY backend can
//! come later without changing users (`PLAN.md` section 4).
//!
//! ```no_run
//! use std::io::Read;
//! use patter_pty::{Pty, PtyConfig, WinSize};
//!
//! let cfg = PtyConfig::command("ls", ["-l"], WinSize::new(80, 24));
//! let pty = Pty::spawn(&cfg)?;
//! let mut out = Vec::new();
//! pty.reader()?.read_to_end(&mut out)?;   // until the child closes the terminal
//! let status = pty.wait()?;
//! # Ok::<(), std::io::Error>(())
//! ```

#![warn(missing_docs)]
// The rule for this crate: every `unsafe` block says why it is sound.
#![deny(clippy::undocumented_unsafe_blocks)]

use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

mod map;
pub use map::MappedFile;
#[cfg(unix)]
mod exits;
#[cfg(unix)]
mod poller;
#[cfg(unix)]
pub use poller::{Poller, Ready};
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;

#[cfg(not(unix))]
mod unsupported;
#[cfg(not(unix))]
use unsupported as imp;

/// Calls `f`, on a thread of its own, each time the process receives
/// SIGUSR1 (st's "reload the configuration" convention; `PLAN.md` 11.2).
/// The handler only writes to a pipe; `f` runs outside it. Once per
/// process. Unsupported off Unix.
pub fn on_sigusr1(f: impl Fn() + Send + 'static) -> io::Result<()> {
    imp::on_sigusr1(Box::new(f))
}

/// Calls `f`, on a thread of its own, each time the terminal this process
/// runs in changes size (SIGWINCH). Once per process. Unsupported off Unix.
pub fn on_sigwinch(f: impl Fn() + Send + 'static) -> io::Result<()> {
    imp::on_sigwinch(Box::new(f))
}

/// Calls `f`, on a thread of its own, when the process is asked to end
/// (SIGTERM) or its terminal goes away (SIGHUP), instead of dying where it
/// stands: a program that changed its terminal (pitter's client) can put
/// it back first. Once per process. Unsupported off Unix.
pub fn on_end(f: impl Fn() + Send + 'static) -> io::Result<()> {
    imp::on_end(Box::new(f))
}

/// Raises this process's soft limit on open descriptors towards the hard
/// one (a server with many panes: each takes several) and returns the new
/// limit. Children started with [`Pty::spawn`] afterwards get the limit of
/// before, not the raised one.
#[cfg(unix)]
pub fn raise_fd_limit() -> io::Result<u64> {
    unix::raise_fd_limit()
}

/// Has `cmd`'s program start with no descriptor above standard error but
/// what `cmd` itself gives it: for a process that keeps running after the
/// one that started it (a server), so that it holds nothing of its
/// starter's open (a lock file, a pipe somebody waits on). Done in the
/// child before it runs the program, where nothing else owns a descriptor
/// (the server closing them itself, as before the review of 2026-12-04,
/// was a safe function closing what anything in the process might own).
#[cfg(unix)]
pub fn keep_no_descriptors(cmd: &mut std::process::Command) {
    unix::keep_no_descriptors(cmd);
}

/// Standard input's terminal in raw mode (no echo, no line editing, no
/// signals from keys, bytes as typed) until this is dropped: what a program
/// that passes the terminal on needs (pitter's client).
#[cfg(unix)]
pub struct RawMode {
    _inner: unix::RawMode,
}

#[cfg(unix)]
impl RawMode {
    /// Puts standard input's terminal in raw mode; fails if it is not a
    /// terminal.
    pub fn enter_stdin() -> io::Result<RawMode> {
        Ok(RawMode { _inner: unix::RawMode::enter_stdin()? })
    }
}

#[cfg(unix)]
impl std::fmt::Debug for RawMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RawMode")
    }
}

/// The size of standard input's terminal.
#[cfg(unix)]
pub fn stdin_size() -> io::Result<WinSize> {
    unix::stdin_size()
}

/// This process's real user id.
#[cfg(unix)]
pub fn uid() -> u32 {
    unix::uid()
}

/// Starts a new session with no controlling terminal (`setsid`): a server
/// started from a terminal no longer gets its hangup. Fails in a process
/// group leader.
#[cfg(unix)]
pub fn new_session() -> io::Result<()> {
    unix::new_session()
}

/// Points standard error at `/dev/null`: for a server whose standard error
/// was a pipe to the process that started it, closed once it is up (a
/// write there would fail, and Rust's `eprintln!` panics when it does).
#[cfg(unix)]
pub fn stderr_to_null() -> io::Result<()> {
    unix::stderr_to_null()
}

/// The user id of the process at the other end of a Unix socket.
#[cfg(unix)]
pub fn peer_uid(stream: &std::os::unix::net::UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    unix::peer_uid(stream.as_raw_fd())
}

/// The `TERM` value set when [`PtyConfig::env`] does not set one.
pub const DEFAULT_TERM: &str = "xterm-256color";

/// Terminal size in cells and pixels (pixels may be 0 when unknown).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct WinSize {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
    /// Width of the text area in pixels.
    pub px_w: u16,
    /// Height of the text area in pixels.
    pub px_h: u16,
}

impl WinSize {
    /// A size in cells, pixels unknown.
    pub const fn new(cols: u16, rows: u16) -> WinSize {
        WinSize { cols, rows, px_w: 0, px_h: 0 }
    }
}

/// What to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PtyConfig {
    /// The program: a path, or a name looked up in `PATH`.
    pub program: String,
    /// Arguments (without the program name).
    pub args: Vec<String>,
    /// Start as a login shell: `argv[0]` is `-` + the program's file name
    /// (the convention for terminals on macOS).
    pub login: bool,
    /// Environment variables to set on top of the inherited environment
    /// (and the defaults: `TERM`, `COLORTERM=truecolor`, `TERM_PROGRAM=patter`,
    /// `TERM_PROGRAM_VERSION`). `LINES` and `COLUMNS` are always removed.
    pub env: Vec<(String, String)>,
    /// Working directory; the current one if `None` (or if it does not exist).
    pub cwd: Option<PathBuf>,
    /// Initial size.
    pub size: WinSize,
}

impl PtyConfig {
    /// Runs `program` with `args`.
    pub fn command<I, S>(program: &str, args: I, size: WinSize) -> PtyConfig
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        PtyConfig {
            program: program.to_string(),
            args: args.into_iter().map(Into::into).collect(),
            login: false,
            env: Vec::new(),
            cwd: None,
            size,
        }
    }

    /// The user's shell ([`default_shell`]); a login shell on macOS, as
    /// macOS terminals do, not on other systems (as st does).
    pub fn shell(size: WinSize) -> PtyConfig {
        PtyConfig {
            login: cfg!(target_os = "macos"),
            ..PtyConfig::command(&default_shell(), Vec::<String>::new(), size)
        }
    }
}

/// The user's shell: `$SHELL`, else the passwd entry, else `/bin/sh`.
pub fn default_shell() -> String {
    if let Some(s) = std::env::var_os("SHELL").and_then(|s| s.into_string().ok())
        && !s.is_empty()
    {
        return s;
    }
    imp::passwd_shell().unwrap_or_else(|| String::from("/bin/sh"))
}

/// This machine's host name (`gethostname`), to tell a `file://host/path`
/// URI of this machine from one of another.
pub fn hostname() -> Option<String> {
    imp::hostname()
}

/// A child process on a pseudo-terminal. `Send + Sync`: share it with the
/// reader thread through an `Arc` if useful; `child_exited` never blocks, even
/// while another thread is in `wait`.
///
/// Dropping it hangs up the child's process group and the foreground job
/// (SIGHUP), makes every [`PtyReader`] return end-of-output, and reaps the
/// child in the background. The terminal itself closes (and a child that
/// ignored SIGHUP sees it hang up) once the readers and writers are dropped
/// too.
///
/// Do not ignore SIGCHLD or reap this child elsewhere (`waitpid(-1)`): its
/// exit could then not be observed.
#[derive(Debug)]
pub struct Pty {
    inner: imp::Pty,
}

impl Pty {
    /// Starts `cfg.program` on a new pseudo-terminal. Fails if the program
    /// cannot be found or executed.
    pub fn spawn(cfg: &PtyConfig) -> io::Result<Pty> {
        Ok(Pty { inner: imp::Pty::spawn(cfg)? })
    }

    /// A reader of the child's output (a new handle each call). At the end of
    /// the output (the child and everything it started closed the terminal)
    /// reads return 0.
    pub fn reader(&self) -> io::Result<PtyReader> {
        Ok(PtyReader { inner: self.inner.reader()? })
    }

    /// A writer for the child's input (a new handle each call).
    pub fn writer(&self) -> io::Result<PtyWriter> {
        Ok(PtyWriter { inner: self.inner.writer()? })
    }

    /// The terminal for a thread that serves many with [`poll`] (patter's
    /// and pitter's I/O thread): reads and writes never block. This makes
    /// the terminal non-blocking for every handle (readers keep working,
    /// writers return [`io::ErrorKind::WouldBlock`]).
    #[cfg(unix)]
    pub fn port(&self) -> io::Result<PtyPort> {
        Ok(PtyPort { inner: self.inner.port()? })
    }

    /// Tells the child the new size (it gets SIGWINCH).
    pub fn resize(&self, size: WinSize) -> io::Result<()> {
        self.inner.resize(size)
    }

    /// The child's exit status if it has exited; never blocks.
    pub fn child_exited(&self) -> Option<ExitStatus> {
        self.inner.child_exited()
    }

    /// Waits for the child to exit.
    ///
    /// Keep reading its output meanwhile: on macOS a process cannot finish
    /// exiting while output it wrote to the terminal is unread.
    pub fn wait(&self) -> io::Result<ExitStatus> {
        self.inner.wait()
    }

    /// The child's process id.
    pub fn pid(&self) -> u32 {
        self.inner.pid()
    }

    /// True if a process other than the child (the shell) is in the
    /// foreground of the terminal: closing the window would interrupt it.
    pub fn has_foreground_process(&self) -> bool {
        self.inner.has_foreground_process()
    }

    /// The working directory of the terminal's foreground process, best effort.
    pub fn foreground_cwd(&self) -> Option<PathBuf> {
        self.inner.foreground_cwd()
    }
}

#[cfg(unix)]
impl std::os::fd::AsRawFd for Pty {
    fn as_raw_fd(&self) -> std::os::fd::RawFd {
        self.inner.as_raw_fd()
    }
}

/// Reads the child's output. See [`Pty::reader`].
#[derive(Debug)]
pub struct PtyReader {
    inner: imp::Reader,
}

impl io::Read for PtyReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

/// The terminal, without blocking. See [`Pty::port`].
#[cfg(unix)]
#[derive(Debug)]
pub struct PtyPort {
    inner: imp::Port,
}

#[cfg(unix)]
impl PtyPort {
    /// Reads the child's output: [`io::ErrorKind::WouldBlock`] when there
    /// is none, 0 at its end.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }

    /// Writes the child's input: [`io::ErrorKind::WouldBlock`] when the
    /// terminal takes none now.
    pub fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    /// What to [`poll`]: the terminal (to read and write), then two that
    /// become readable once, for good: when the [`Pty`] is dropped (the end
    /// of output), and when the child exits (the end of output once
    /// nothing is left to read, even if something it started keeps the
    /// terminal open; give output on its way a moment).
    pub fn fds(&self) -> [std::os::fd::RawFd; 3] {
        self.inner.fds()
    }
}

/// One descriptor for [`poll`], by number.
#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
#[repr(transparent)]
pub struct PollFd(libc::pollfd);

#[cfg(unix)]
impl PollFd {
    /// Waits on `fd` for reading, writing, either or neither (then only
    /// its hang-up and errors are reported).
    pub fn new(fd: std::os::fd::RawFd, read: bool, write: bool) -> PollFd {
        let events = if read { libc::POLLIN } else { 0 } | if write { libc::POLLOUT } else { 0 };
        PollFd(libc::pollfd { fd, events, revents: 0 })
    }

    /// Something was reported.
    pub fn ready(&self) -> bool {
        self.0.revents != 0
    }

    /// A read will not block (data, the end, or an error to read).
    pub fn readable(&self) -> bool {
        self.0.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
    }

    /// A write will not block (room, or an error to see).
    pub fn writable(&self) -> bool {
        self.0.revents & (libc::POLLOUT | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
    }
}

/// Waits until one of `fds` is ready or `timeout` passes (None: no limit);
/// how many are ready. An interrupted wait is resumed.
#[cfg(unix)]
pub fn poll(fds: &mut [PollFd], timeout: Option<std::time::Duration>) -> io::Result<usize> {
    // `PollFd` is a transparent `pollfd`.
    let raw: &mut [libc::pollfd] = {
        let len = fds.len();
        let ptr = fds.as_mut_ptr().cast::<libc::pollfd>();
        // SAFETY: `PollFd` is `repr(transparent)` over `libc::pollfd`, so
        // the slice is `len` valid pollfd values, borrowed for this call.
        unsafe { std::slice::from_raw_parts_mut(ptr, len) }
    };
    imp::poll(raw, timeout)
}

/// Writes the child's input. See [`Pty::writer`].
#[derive(Debug)]
pub struct PtyWriter {
    inner: imp::Writer,
}

impl PtyWriter {
    /// Makes writes return [`io::ErrorKind::WouldBlock`] instead of blocking
    /// when the child is not reading (for queued large pastes, `PLAN.md` 5.1).
    /// This changes the terminal's shared file status: readers keep working
    /// (they wait with `poll`), other writers become non-blocking too.
    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.inner.set_nonblocking(on)
    }
}

impl io::Write for PtyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(all(test, unix))]
mod tests {
    /// The machine has a name, without control characters (it is compared
    /// with the host of `file://` URIs).
    #[test]
    fn the_host_has_a_name() {
        let name = super::hostname().expect("gethostname");
        assert!(!name.is_empty() && !name.chars().any(char::is_control), "{name:?}");
    }
}
