//! The Unix implementation: `posix_openpt`, `fork`, `execve`.
//!
//! Everything the child needs (program path, argv, envp, working directory) is
//! prepared before `fork`: between `fork` and `execve` the child of a
//! multi-threaded process may only make async-signal-safe calls, so it does
//! no allocation, no locking and no Rust I/O there.

use std::collections::BTreeMap;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::{Arc, Condvar, Mutex};

use crate::{DEFAULT_TERM, PtyConfig, WinSize};

#[cfg(target_os = "macos")]
const TIOCSCTTY: libc::c_ulong = 0x2000_7461; // _IO('t', 97); missing from libc for Apple
#[cfg(not(target_os = "macos"))]
use libc::TIOCSCTTY;

/// The highest signal number to reset in the child.
#[cfg(target_os = "linux")]
const MAX_SIGNAL: libc::c_int = 64;
#[cfg(not(target_os = "linux"))]
const MAX_SIGNAL: libc::c_int = 31;

/// The terminal driver's flag for UTF-8 input (Backspace erases a whole
/// character), where the system has one; elsewhere 0, and not set.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
const IUTF8: libc::tcflag_t = libc::IUTF8;
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
const IUTF8: libc::tcflag_t = 0;

pub(crate) fn cvt(r: libc::c_int) -> io::Result<libc::c_int> {
    if r == -1 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

#[derive(Debug)]
pub(crate) struct Pty {
    master: OwnedFd,
    pid: libc::pid_t,
    /// The exit status once reaped; `exited` is notified when it is set.
    status: Mutex<Option<ExitStatus>>,
    exited: Condvar,
    /// Readers poll the read end of this pipe; dropping the `Pty` closes the
    /// write end, which wakes them with end-of-output even if the child (or
    /// something it started) keeps the terminal open.
    wake_r: Arc<OwnedFd>,
    _wake_w: OwnedFd,
    /// Readers also poll this pipe: its write end is closed when the child
    /// exits (`exits::watch`: one thread watches every child).
    exit_r: Arc<OwnedFd>,
}

#[derive(Debug)]
pub(crate) struct Reader {
    file: File,
    wake: Arc<OwnedFd>,
    exit: Arc<OwnedFd>,
}

/// After the child exited, how long output still on its way is waited for
/// before the reader reports the end.
const EXIT_GRACE_MS: libc::c_int = 30;

#[derive(Debug)]
pub(crate) struct Writer(File);

/// The terminal for one thread serving many (`Pty::port`): non-blocking.
#[derive(Debug)]
pub(crate) struct Port {
    file: File,
    wake: Arc<OwnedFd>,
    exit: Arc<OwnedFd>,
}

impl Port {
    pub(crate) fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.file.read(buf) {
            // Linux reports the closed slave side as EIO: that is the end.
            Err(e) if e.raw_os_error() == Some(libc::EIO) => Ok(0),
            r => r,
        }
    }

    pub(crate) fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.write(buf)
    }

    pub(crate) fn fds(&self) -> [RawFd; 3] {
        [self.file.as_raw_fd(), self.wake.as_raw_fd(), self.exit.as_raw_fd()]
    }
}

/// `poll` on descriptors given by number: a closed or reused one is no
/// danger to memory (it reports `POLLNVAL`, or another file's readiness).
pub(crate) fn poll(fds: &mut [libc::pollfd], timeout: Option<std::time::Duration>) -> io::Result<usize> {
    // Rounded up, as `Poller` does: a wait under a millisecond is one, not
    // none (a caller waiting for a near deadline spun).
    let ms = timeout.map_or(-1, |t| t.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as libc::c_int);
    loop {
        // SAFETY: poll reads and writes `fds`, `fds.len()` valid pollfd entries.
        let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
        if r >= 0 {
            return Ok(r as usize);
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut fds = [
                libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.exit.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: poll reads and writes `fds`, three valid pollfd entries.
            let r = unsafe { libc::poll(fds.as_mut_ptr(), 3, -1) };
            if r == -1 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if fds[1].revents != 0 {
                return Ok(0); // the Pty was dropped
            }
            if fds[0].revents == 0 {
                // The child exited and nothing is left to read: the end,
                // even if something it started keeps the terminal open (on
                // Linux a background job does; the window would never
                // close). Output still on its way gets a moment.
                if fds[2].revents != 0 && !self.readable(EXIT_GRACE_MS) {
                    return Ok(0);
                }
                continue;
            }
            let n = match self.file.read(buf) {
                // Linux reports the closed slave side as EIO: that is the end.
                Err(e) if e.raw_os_error() == Some(libc::EIO) => return Ok(0),
                // The master may be non-blocking (see `Writer::set_nonblocking`).
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) => continue,
                Err(e) => return Err(e),
                Ok(n) => n,
            };
            return Ok(n + self.drain(&mut buf[n..]));
        }
    }
}

impl Reader {
    /// True if the terminal has output to read within `timeout_ms`.
    fn readable(&self, timeout_ms: libc::c_int) -> bool {
        let mut fd = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: poll reads and writes `fd`, one valid pollfd entry.
        let r = unsafe { libc::poll(&mut fd, 1, timeout_ms) };
        r == 1 && fd.revents & libc::POLLIN != 0
    }

    /// After a read, what else is ready, without waiting. A macOS terminal
    /// holds about 1 KiB and hands over at most that per read; during a
    /// flood the child refills it while we read, and taking those bytes now
    /// halves the queueing per byte (64 MB of ASCII: 0.62 s to 0.47 s).
    /// Errors and the end of output end the drain; the next `read` reports
    /// them.
    fn drain(&mut self, buf: &mut [u8]) -> usize {
        let mut got = 0;
        while got < buf.len() {
            if !self.readable(0) {
                break;
            }
            match self.file.read(&mut buf[got..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
        got
    }
}

impl Writer {
    pub(crate) fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        let fd = self.0.as_raw_fd();
        // SAFETY: fcntl on a descriptor we own; no memory is passed.
        unsafe {
            let flags = cvt(libc::fcntl(fd, libc::F_GETFL))?;
            let flags = if on { flags | libc::O_NONBLOCK } else { flags & !libc::O_NONBLOCK };
            cvt(libc::fcntl(fd, libc::F_SETFL, flags))?;
        }
        Ok(())
    }
}

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// `CString`s and the null-terminated pointer array `execve` wants. The
/// pointers point into `strings`, which must outlive their use.
struct CStrArray {
    /// Owns the strings `ptrs` points into.
    _strings: Vec<CString>,
    ptrs: Vec<*const libc::c_char>,
}

impl CStrArray {
    fn new(strings: Vec<CString>) -> CStrArray {
        let mut ptrs: Vec<*const libc::c_char> = strings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        CStrArray { _strings: strings, ptrs }
    }
}

fn cstring(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul byte in argument or environment"))
}

/// Finds `program` in `path` (colon separated) unless it contains a `/`.
/// Relative paths (the program, or a `PATH` entry) are relative to `base`,
/// the directory the child will run in, and the result is absolute.
fn resolve_program(program: &str, path: Option<&OsStr>, base: &Path) -> io::Result<PathBuf> {
    if program.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty program name"));
    }
    if program.contains('/') {
        return Ok(base.join(program));
    }
    let path = path.map(OsStr::as_bytes).unwrap_or(b"/usr/bin:/bin");
    for dir in path.split(|&b| b == b':') {
        let dir = if dir.is_empty() { Path::new(".") } else { Path::new(OsStr::from_bytes(dir)) };
        let candidate = base.join(dir).join(program);
        if let Ok(meta) = std::fs::metadata(&candidate)
            && meta.is_file()
            && meta.permissions().mode() & 0o111 != 0
        {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, format!("{program}: not found in PATH")))
}

/// Variables that describe the terminal (or multiplexer pane) this process
/// was started from: wrong for the child, which is in a new terminal.
/// `TMUX` makes tmux refuse to start "nested" (`PITTER`, pitter's own
/// variable, is set again for its panes), `WINDOWID` names another
/// window, the rest identify another terminal to programs that look.
const STALE_VARS: [&str; 18] = [
    "LINES",
    "COLUMNS",
    "WINDOWID",
    "TERMCAP",
    "COLORFGBG",
    "TERM_SESSION_ID",
    "TERM_FEATURES",
    "LC_TERMINAL",
    "LC_TERMINAL_VERSION",
    "VTE_VERSION",
    "XTERM_VERSION",
    "XTERM_LOCALE",
    "XTERM_SHELL",
    "WT_SESSION",
    "TMUX",
    "TMUX_PANE",
    "STY",
    "PITTER",
];

/// Prefixes of such variables.
const STALE_PREFIXES: [&str; 7] =
    ["ITERM_", "KITTY_", "KONSOLE_", "WEZTERM_", "ALACRITTY_", "GHOSTTY_", "GNOME_TERMINAL_"];

/// The child's environment: `inherited` minus what describes another
/// terminal, plus the terminal defaults, plus `cfg.env`.
fn environment(cfg: &PtyConfig, inherited: impl Iterator<Item = (OsString, OsString)>) -> BTreeMap<OsString, OsString> {
    let stale = |k: &OsStr| {
        k.to_str().is_some_and(|k| STALE_VARS.contains(&k) || STALE_PREFIXES.iter().any(|p| k.starts_with(p)))
    };
    let mut env: BTreeMap<OsString, OsString> = inherited.filter(|(k, _)| !stale(k)).collect();
    env.insert("TERM".into(), DEFAULT_TERM.into());
    env.insert("COLORTERM".into(), "truecolor".into());
    env.insert("TERM_PROGRAM".into(), "patter".into());
    env.insert("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into());
    for (k, v) in &cfg.env {
        env.insert(k.into(), v.into());
    }
    env
}

/// Where relative program paths are resolved, and the directory the child
/// changes to (`None`: it stays in this process's). `cwd` if it is a
/// directory (D-27), else where this process is; and when that no longer
/// exists (deleted under a running patter, whose New Window must still get
/// a shell), `home` if it is a directory, else `/`.
fn start_dirs(cwd: Option<&Path>, current: Option<PathBuf>, home: Option<PathBuf>) -> (PathBuf, Option<PathBuf>) {
    match (cwd, current) {
        (Some(d), _) if d.is_dir() => (d.to_path_buf(), Some(d.to_path_buf())),
        (_, Some(c)) => (c, None),
        (_, None) => {
            let f = home.filter(|h| h.is_dir()).unwrap_or_else(|| PathBuf::from("/"));
            (f.clone(), Some(f))
        }
    }
}

/// Moves a descriptor out of 0..=2 (if the parent runs with stdin, stdout or
/// stderr closed, new descriptors land there, and the child's `dup2`s onto
/// 0..=2 would clobber them). The result is close-on-exec.
fn above_stdio(fd: OwnedFd) -> io::Result<OwnedFd> {
    if fd.as_raw_fd() > 2 {
        return Ok(fd);
    }
    // SAFETY: F_DUPFD_CLOEXEC returns a new descriptor >= 3 or -1.
    let new = cvt(unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) })?;
    // SAFETY: `new` is a valid descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(new) })
}

/// A close-on-exec pipe (read end, write end), both above 2.
pub(crate) fn cloexec_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
    // SAFETY: pipe2 writes two descriptors into `fds`.
    cvt(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) })?;
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "freebsd")))]
    // SAFETY: pipe writes two descriptors into `fds`. (No pipe2 here: another
    // thread forking in between could inherit them, as with Rust's std.)
    cvt(unsafe { libc::pipe(fds.as_mut_ptr()) })?;
    // SAFETY: both are new descriptors nothing else owns.
    let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    set_cloexec(r.as_raw_fd())?;
    set_cloexec(w.as_raw_fd())?;
    Ok((above_stdio(r)?, above_stdio(w)?))
}

pub(crate) fn set_cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: fcntl on a descriptor we own; no memory is passed.
    unsafe {
        let flags = cvt(libc::fcntl(fd, libc::F_GETFD))?;
        cvt(libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC))?;
    }
    Ok(())
}

fn winsize(size: WinSize) -> libc::winsize {
    libc::winsize { ws_row: size.rows, ws_col: size.cols, ws_xpixel: size.px_w, ws_ypixel: size.px_h }
}

/// Opens a pseudo-terminal pair: (master, slave). Both close-on-exec.
fn open_pair(size: WinSize) -> io::Result<(OwnedFd, OwnedFd)> {
    // Close-on-exec atomically where posix_openpt accepts O_CLOEXEC (Linux,
    // macOS); otherwise retry without and set it right after.
    // SAFETY: posix_openpt returns a new descriptor or -1.
    let master = match cvt(unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) }) {
        Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {
            // SAFETY: as above.
            cvt(unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) })?
        }
        r => r?,
    };
    // SAFETY: `master` is a valid descriptor that nothing else owns.
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    set_cloexec(master.as_raw_fd())?;
    let master = above_stdio(master)?;
    // SAFETY: grantpt and unlockpt take a master descriptor.
    unsafe {
        cvt(libc::grantpt(master.as_raw_fd()))?;
        cvt(libc::unlockpt(master.as_raw_fd()))?;
    }
    let name = slave_name(master.as_raw_fd())?;
    // SAFETY: `name` is a valid NUL-terminated path.
    let slave = cvt(unsafe { libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) })?;
    // SAFETY: `slave` is a valid descriptor that nothing else owns.
    let slave = above_stdio(unsafe { OwnedFd::from_raw_fd(slave) })?;
    // The terminal's input is UTF-8: Backspace in a line read by the
    // terminal driver (cat, a password prompt) must erase a whole
    // character, not one byte of it.
    if IUTF8 != 0 {
        // SAFETY: an all-zero termios is a valid value to be overwritten;
        // tcgetattr and tcsetattr read and write it for a descriptor we own.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            cvt(libc::tcgetattr(slave.as_raw_fd(), &mut t))?;
            t.c_iflag |= IUTF8;
            cvt(libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &t))?;
        }
    }
    let ws = winsize(size);
    // SAFETY: TIOCSWINSZ reads a `winsize` that lives for the call.
    cvt(unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &ws) })?;
    Ok((master, slave))
}

#[cfg(target_os = "linux")]
fn slave_name(master: RawFd) -> io::Result<CString> {
    let mut buf = [0 as libc::c_char; 128];
    // SAFETY: ptsname_r writes at most `buf.len()` bytes into `buf`.
    let r = unsafe { libc::ptsname_r(master, buf.as_mut_ptr(), buf.len()) };
    if r != 0 {
        return Err(io::Error::from_raw_os_error(r));
    }
    // SAFETY: on success `buf` holds a NUL-terminated string.
    Ok(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_owned())
}

#[cfg(not(target_os = "linux"))]
fn slave_name(master: RawFd) -> io::Result<CString> {
    // ptsname uses a static buffer: serialise and copy the result out.
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: ptsname returns NULL or a pointer to a static NUL-terminated
    // string, valid until the next call (which the lock prevents).
    let p = unsafe { libc::ptsname(master) };
    if p.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: see above.
    Ok(unsafe { CStr::from_ptr(p) }.to_owned())
}

/// Closes every descriptor from 3 up except `keep`. Async-signal-safe.
fn close_fds_from_3(keep: RawFd) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: close_range only closes descriptors (this is the child).
        let ok = unsafe {
            libc::close_range(3, (keep - 1) as libc::c_uint, 0) == 0
                && libc::close_range((keep + 1) as libc::c_uint, libc::c_uint::MAX, 0) == 0
        };
        if ok {
            return;
        }
    }
    // SAFETY: getdtablesize and close have no memory arguments.
    let max = unsafe { libc::getdtablesize() }.clamp(256, 65536);
    for fd in 3..max {
        if fd != keep {
            // SAFETY: closing a descriptor in the child; errors (EBADF) are fine.
            unsafe { libc::close(fd) };
        }
    }
}

impl Pty {
    pub(crate) fn spawn(cfg: &PtyConfig) -> io::Result<Pty> {
        // Everything the child uses is prepared here, before fork.
        let env = environment(cfg, std::env::vars_os());
        // The child runs in cfg.cwd if it is a directory (D-27), so relative
        // program paths are resolved there.
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let (base, child_cwd) = start_dirs(cfg.cwd.as_deref(), std::env::current_dir().ok(), home);
        let path = resolve_program(&cfg.program, env.get(OsStr::new("PATH")).map(OsString::as_os_str), &base)?;
        let path_c = cstring(path.as_os_str().as_bytes())?;
        let mut argv = Vec::with_capacity(cfg.args.len() + 1);
        let name = cfg.program.rsplit('/').next().unwrap_or(&cfg.program);
        argv.push(cstring(if cfg.login { format!("-{name}") } else { cfg.program.clone() }.as_bytes())?);
        for a in &cfg.args {
            argv.push(cstring(a.as_bytes())?);
        }
        let argv = CStrArray::new(argv);
        let envp = CStrArray::new(
            env.iter()
                .map(|(k, v)| {
                    let mut kv = k.clone().into_vec();
                    kv.push(b'=');
                    kv.extend_from_slice(v.as_bytes());
                    cstring(&kv)
                })
                .collect::<io::Result<_>>()?,
        );
        let cwd = match &child_cwd {
            Some(d) => Some(cstring(d.as_os_str().as_bytes())?),
            None => None,
        };

        let (master, slave) = open_pair(cfg.size)?;
        let (wake_r, wake_w) = cloexec_pipe()?;
        let (exit_r, exit_w) = cloexec_pipe()?;

        // A close-on-exec pipe: the child writes errno to it if exec fails;
        // a successful exec closes it, and the parent reads 0 bytes.
        let (err_r, err_w) = cloexec_pipe()?;

        let (master_fd, slave_fd, err_fd) = (master.as_raw_fd(), slave.as_raw_fd(), err_w.as_raw_fd());
        // Block all signals around fork, so no handler of the parent runs in
        // the child before it has reset them (it unblocks after the reset).
        // SAFETY: sigfillset/pthread_sigmask write the sets we pass.
        let old_mask = unsafe {
            let mut all: libc::sigset_t = std::mem::zeroed();
            let mut old: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&mut all);
            libc::pthread_sigmask(libc::SIG_SETMASK, &all, &mut old);
            old
        };
        // SAFETY: fork has no arguments; the child below only makes
        // async-signal-safe calls with data prepared before the fork.
        let forked = cvt(unsafe { libc::fork() });
        if let Ok(0) = forked {
            // SAFETY: the child. Only syscalls, on descriptors and buffers that
            // were valid at fork time; it ends in execve or _exit.
            unsafe { child(slave_fd, master_fd, err_fd, cwd.as_deref(), &path_c, &argv, &envp) }
        }
        // SAFETY: restores the mask saved above.
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &old_mask, std::ptr::null_mut()) };
        let pid = forked?;
        drop(slave);
        drop(err_w);

        let pty = Pty {
            master,
            pid,
            status: Mutex::new(None),
            exited: Condvar::new(),
            wake_r: Arc::new(wake_r),
            _wake_w: wake_w,
            exit_r: Arc::new(exit_r),
        };
        crate::exits::watch(pid, exit_w);
        let mut err = [0u8; 4];
        let mut got = 0;
        let mut reader = File::from(err_r);
        while got < 4 {
            match reader.read(&mut err[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    // Do not leave the child behind.
                    // SAFETY: kill only sends a signal to our child.
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                    let _ = pty.wait();
                    return Err(e);
                }
            }
        }
        if got == 4 {
            let _ = pty.wait();
            let errno = i32::from_ne_bytes(err);
            let e = io::Error::from_raw_os_error(errno);
            return Err(io::Error::new(e.kind(), format!("{}: {e}", path.display())));
        }
        Ok(pty)
    }

    pub(crate) fn reader(&self) -> io::Result<Reader> {
        Ok(Reader {
            file: File::from(self.master.try_clone()?),
            wake: Arc::clone(&self.wake_r),
            exit: Arc::clone(&self.exit_r),
        })
    }

    pub(crate) fn writer(&self) -> io::Result<Writer> {
        Ok(Writer(File::from(self.master.try_clone()?)))
    }

    pub(crate) fn port(&self) -> io::Result<Port> {
        let port = Port {
            file: File::from(self.master.try_clone()?),
            wake: Arc::clone(&self.wake_r),
            exit: Arc::clone(&self.exit_r),
        };
        Writer(port.file.try_clone()?).set_nonblocking(true)?;
        Ok(port)
    }

    pub(crate) fn resize(&self, size: WinSize) -> io::Result<()> {
        let ws = winsize(size);
        // SAFETY: TIOCSWINSZ reads a `winsize` that lives for the call.
        cvt(unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &ws) })?;
        Ok(())
    }

    fn store(&self, raw: libc::c_int) -> ExitStatus {
        let s = ExitStatus::from_raw(raw);
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        self.exited.notify_all();
        s
    }

    fn cached(&self) -> Option<ExitStatus> {
        *self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn child_exited(&self) -> Option<ExitStatus> {
        if let Some(s) = self.cached() {
            return Some(s);
        }
        let mut raw = 0;
        loop {
            // SAFETY: waitpid writes the status into `raw`; WNOHANG never blocks.
            let r = unsafe { libc::waitpid(self.pid, &mut raw, libc::WNOHANG) };
            if r == self.pid {
                return Some(self.store(raw));
            }
            // 0: still running. ECHILD: another thread in `wait` reaped it and
            // is about to store the status (seen on the next call).
            if r == -1 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return self.cached();
        }
    }

    pub(crate) fn wait(&self) -> io::Result<ExitStatus> {
        // The lock is not held while blocked in waitpid, so `child_exited`
        // on other threads never waits for us.
        loop {
            if let Some(s) = self.cached() {
                return Ok(s);
            }
            let mut raw = 0;
            // SAFETY: waitpid writes the status into `raw`.
            let r = unsafe { libc::waitpid(self.pid, &mut raw, 0) };
            if r == self.pid {
                return Ok(self.store(raw));
            }
            let e = io::Error::last_os_error();
            match e.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ECHILD) => {
                    // Another thread reaped it: wait for it to store the status.
                    let guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
                    let guard = self
                        .exited
                        .wait_timeout_while(guard, std::time::Duration::from_secs(5), |s| s.is_none())
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                    return guard.ok_or(e);
                }
                _ => return Err(e),
            }
        }
    }

    pub(crate) fn pid(&self) -> u32 {
        self.pid as u32
    }

    fn foreground_pgrp(&self) -> Option<libc::pid_t> {
        // SAFETY: tcgetpgrp on our master descriptor.
        let pg = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        (pg > 0).then_some(pg)
    }

    pub(crate) fn has_foreground_process(&self) -> bool {
        // The child is a session leader and its own process group; another
        // group in the foreground is a job it started.
        self.child_exited().is_none() && self.foreground_pgrp().is_some_and(|pg| pg != self.pid)
    }

    pub(crate) fn foreground_cwd(&self) -> Option<PathBuf> {
        process_cwd(self.foreground_pgrp().unwrap_or(self.pid))
    }

    pub(crate) fn as_raw_fd(&self) -> RawFd {
        self.master.as_raw_fd()
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if self.child_exited().is_some() {
            return;
        }
        // Hang up the child's process group and the foreground job (the
        // master only closes when the last handle does; readers are woken by
        // the wake pipe closing when this struct's fields drop), then reap the
        // child without blocking the caller.
        let fg = self.foreground_pgrp();
        // SAFETY: kill only sends signals.
        unsafe {
            libc::kill(-self.pid, libc::SIGHUP);
            if let Some(pg) = fg.filter(|pg| *pg != self.pid) {
                libc::kill(-pg, libc::SIGHUP);
            }
        }
        let pid = self.pid;
        let _ = std::thread::Builder::new().name("patter-pty-reaper".into()).spawn(move || {
            let mut raw = 0;
            // SAFETY: waitpid writes the status into `raw`.
            while unsafe { libc::waitpid(pid, &mut raw, 0) } == -1
                && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
            {}
        });
    }
}

/// The child side of `fork`.
///
/// # Safety
///
/// Must be called only in the child right after `fork`. Makes only
/// async-signal-safe calls; never returns.
unsafe fn child(
    slave: RawFd,
    master: RawFd,
    err: RawFd,
    cwd: Option<&CStr>,
    path: &CStr,
    argv: &CStrArray,
    envp: &CStrArray,
) -> ! {
    // SAFETY: all calls below are async-signal-safe syscalls on descriptors
    // and NUL-terminated buffers prepared before fork.
    unsafe {
        let fail = |err: RawFd| -> ! {
            // Reads errno; constructing an OS error does not allocate.
            let e = io::Error::last_os_error().raw_os_error().unwrap_or(0);
            let bytes = e.to_ne_bytes();
            libc::write(err, bytes.as_ptr().cast(), 4);
            libc::_exit(127)
        };
        // A new session; the slave becomes its controlling terminal.
        if libc::setsid() == -1 || libc::ioctl(slave, TIOCSCTTY, 0) == -1 {
            fail(err);
        }
        for fd in 0..3 {
            if libc::dup2(slave, fd) == -1 {
                fail(err);
            }
        }
        if slave > 2 {
            libc::close(slave);
        }
        libc::close(master);
        close_fds_from_3(err);
        // The limit on descriptors as it was before this process raised
        // its own (`raise_fd_limit`): the program is not the server.
        // (getrlimit and setrlimit are async-signal-safe.)
        let before = FD_LIMIT_BEFORE.load(std::sync::atomic::Ordering::Relaxed);
        if before != 0 {
            let mut lim: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 {
                lim.rlim_cur = before as libc::rlim_t;
                libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
            }
        }
        // Signal dispositions and the mask are inherited across exec; the
        // parent may ignore SIGPIPE (Rust does), and `spawn` blocked all
        // signals around fork. Reset the dispositions first, then unblock.
        // sigaction (async-signal-safe; signal() is not on POSIX's list).
        let mut dfl: libc::sigaction = std::mem::zeroed();
        dfl.sa_sigaction = libc::SIG_DFL;
        for sig in 1..=MAX_SIGNAL {
            libc::sigaction(sig, &dfl, std::ptr::null_mut());
        }
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
        if let Some(dir) = cwd {
            // A directory gone since it was checked is not fatal: the shell
            // starts where we are.
            libc::chdir(dir.as_ptr());
        }
        libc::execve(path.as_ptr(), argv.ptrs.as_ptr(), envp.ptrs.as_ptr());
        fail(err)
    }
}

pub(crate) fn hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most `buf.len() - 1` bytes here; the
    // last byte stays 0, so the name is NUL-terminated even if truncated.
    let r = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
    if r != 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0)?;
    let name = std::str::from_utf8(&buf[..len]).ok()?;
    (!name.is_empty()).then(|| name.to_string())
}

/// The login shell from the passwd database.
pub(crate) fn passwd_shell() -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 4096];
    // SAFETY: an all-zero passwd is a valid value to be overwritten.
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: getpwuid_r writes into `pw` and `buf` (within `buf.len()`).
    let r = unsafe { libc::getpwuid_r(libc::getuid(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut result) };
    if r != 0 || result.is_null() || pw.pw_shell.is_null() {
        return None;
    }
    // SAFETY: on success pw_shell points to a NUL-terminated string in `buf`.
    let shell = unsafe { CStr::from_ptr(pw.pw_shell) }.to_str().ok()?.to_string();
    (!shell.is_empty()).then_some(shell)
}

#[cfg(target_os = "linux")]
fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(target_os = "macos")]
fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    // SAFETY: an all-zero proc_vnodepathinfo is a valid value to be overwritten.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: proc_pidinfo writes at most `size` bytes into `info`.
    let r = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast(),
            size,
        )
    };
    if r != size {
        return None;
    }
    let raw: Vec<u8> = info.pvi_cdir.vip_path.iter().flatten().map(|&c| c as u8).take_while(|&b| b != 0).collect();
    (!raw.is_empty()).then(|| PathBuf::from(OsString::from_vec(raw)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn process_cwd(_pid: libc::pid_t) -> Option<PathBuf> {
    None
}

// ----- Signals to a thread: SIGUSR1 (configuration reload, `PLAN.md`
// 11.2) and SIGWINCH (pitter's client: its terminal's size changed) -----

/// The write end of each signal's pipe (-1 before it is handled).
static USR1_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static WINCH_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static END_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

extern "C" fn signal_to_pipe(sig: libc::c_int) {
    let slot = match sig {
        libc::SIGUSR1 => &USR1_PIPE,
        libc::SIGWINCH => &WINCH_PIPE,
        libc::SIGTERM | libc::SIGHUP => &END_PIPE,
        _ => return,
    };
    let fd = slot.load(std::sync::atomic::Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: write is async-signal-safe; a one-byte buffer that lives
        // for the call. A full pipe drops the byte: one is pending anyway.
        // errno is saved and restored around it.
        unsafe {
            let saved = *errno_location();
            libc::write(fd, b"r".as_ptr().cast(), 1);
            *errno_location() = saved;
        }
    }
}

// Where the thread's errno is: each C library names it its own way.
#[cfg(any(target_os = "illumos", target_os = "solaris"))]
use libc::___errno as errno_location;
#[cfg(any(target_os = "android", target_os = "netbsd", target_os = "openbsd"))]
use libc::__errno as errno_location;
#[cfg(any(target_os = "linux", target_os = "dragonfly"))]
use libc::__errno_location as errno_location;
#[cfg(any(target_vendor = "apple", target_os = "freebsd"))]
use libc::__error as errno_location;

/// Calls `f` on a thread named `name` each time `sig` arrives (the
/// handler only writes to a pipe). Once per signal.
fn on_signal(
    sigs: &[libc::c_int],
    slot: &'static std::sync::atomic::AtomicI32,
    name: &str,
    f: Box<dyn Fn() + Send>,
) -> io::Result<()> {
    let (r, w) = cloexec_pipe()?;
    // SAFETY: nonblocking, so the handler never blocks on a full pipe.
    let flags = cvt(unsafe { libc::fcntl(w.as_raw_fd(), libc::F_GETFL) })?;
    // SAFETY: as above.
    cvt(unsafe { libc::fcntl(w.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) })?;
    // The write end lives as long as the process (the handler uses it).
    let ordering = std::sync::atomic::Ordering::Relaxed;
    if slot.compare_exchange(-1, w.as_raw_fd(), ordering, ordering).is_err() {
        return Err(io::Error::other("the signal is already handled"));
    }
    std::mem::forget(w);
    // SAFETY: a plain sigaction installing an async-signal-safe handler;
    // SA_RESTART so other threads' system calls are not interrupted.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = signal_to_pipe as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        for sig in sigs {
            cvt(libc::sigaction(*sig, &sa, std::ptr::null_mut()))?;
        }
    }
    std::thread::Builder::new().name(name.into()).spawn(move || {
        let mut file = std::fs::File::from(r);
        let mut buf = [0u8; 16];
        while let Ok(n) = std::io::Read::read(&mut file, &mut buf) {
            if n == 0 {
                break;
            }
            f();
        }
    })?;
    Ok(())
}

pub(crate) fn on_sigusr1(f: Box<dyn Fn() + Send>) -> io::Result<()> {
    on_signal(&[libc::SIGUSR1], &USR1_PIPE, "patter-sigusr1", f)
}

pub(crate) fn on_sigwinch(f: Box<dyn Fn() + Send>) -> io::Result<()> {
    on_signal(&[libc::SIGWINCH], &WINCH_PIPE, "patter-sigwinch", f)
}

pub(crate) fn on_end(f: Box<dyn Fn() + Send>) -> io::Result<()> {
    on_signal(&[libc::SIGTERM, libc::SIGHUP], &END_PIPE, "patter-sigterm", f)
}

/// The soft limit on open descriptors before [`raise_fd_limit`] raised it
/// (0: not raised), given back to every child before it runs its program.
static FD_LIMIT_BEFORE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn raise_fd_limit() -> io::Result<u64> {
    // SAFETY: rlimit is plain data; getrlimit fills it or fails.
    let mut lim: libc::rlimit = unsafe { std::mem::zeroed() };
    // SAFETY: a valid rlimit to fill.
    cvt(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) })?;
    // macOS refuses more than OPEN_MAX whatever the hard limit says; the
    // other bound keeps programs that walk every possible descriptor quick.
    let most: libc::rlim_t = if cfg!(target_os = "macos") { 10_240 } else { 65_536 };
    let want = lim.rlim_max.min(most);
    if want <= lim.rlim_cur {
        return Ok(lim.rlim_cur as u64);
    }
    let before = lim.rlim_cur;
    lim.rlim_cur = want;
    // SAFETY: a valid rlimit, the soft limit at most the hard one.
    cvt(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &lim) })?;
    FD_LIMIT_BEFORE.store(before as u64, std::sync::atomic::Ordering::Relaxed);
    Ok(want as u64)
}

pub(crate) fn keep_no_descriptors(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    // Found before the fork: getdtablesize is not async-signal-safe.
    // SAFETY: getdtablesize has no arguments.
    let max = unsafe { libc::getdtablesize() }.clamp(256, 65536);
    // SAFETY: the closure runs in the child between fork and exec, after
    // its standard descriptors are set up: it allocates nothing and makes
    // only async-signal-safe calls (close_range, fcntl). It closes nothing
    // itself: every descriptor from 3 up is marked close-on-exec, so the
    // program starts without them, and std's own pipe for an exec that
    // failed (close-on-exec already) still reports one.
    unsafe {
        cmd.pre_exec(move || {
            #[cfg(target_os = "linux")]
            if libc::syscall(libc::SYS_close_range, 3u32, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC) == 0 {
                return Ok(());
            }
            for fd in 3..max {
                let flags = libc::fcntl(fd, libc::F_GETFD);
                if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
                    libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
                }
            }
            Ok(())
        });
    }
}

// ----- The user's side of a terminal, and the server's (pitter) -----

/// Standard input's terminal settings, restored on drop.
pub(crate) struct RawMode {
    saved: libc::termios,
}

impl RawMode {
    pub(crate) fn enter_stdin() -> io::Result<RawMode> {
        // SAFETY: termios is plain data; tcgetattr fills it or fails.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: fd 0 and a valid termios to fill.
        cvt(unsafe { libc::tcgetattr(0, &mut t) })?;
        let saved = t;
        // SAFETY: cfmakeraw only changes the struct it is given.
        unsafe { libc::cfmakeraw(&mut t) };
        // SAFETY: fd 0 and a valid termios.
        cvt(unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) })?;
        Ok(RawMode { saved })
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        // SAFETY: fd 0 and the settings read from it. TCSADRAIN: what was
        // written in raw mode is out before the settings change.
        unsafe { libc::tcsetattr(0, libc::TCSADRAIN, &self.saved) };
    }
}

pub(crate) fn stdin_size() -> io::Result<WinSize> {
    // SAFETY: winsize is plain data.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: TIOCGWINSZ fills a winsize; fd 0 may not be a terminal (then
    // it fails with ENOTTY).
    cvt(unsafe { libc::ioctl(0, libc::TIOCGWINSZ, &mut ws) })?;
    Ok(WinSize { cols: ws.ws_col, rows: ws.ws_row, px_w: ws.ws_xpixel, px_h: ws.ws_ypixel })
}

pub(crate) fn uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

pub(crate) fn new_session() -> io::Result<()> {
    // SAFETY: no arguments; fails (EPERM) for a process group leader.
    cvt(unsafe { libc::setsid() }).map(|_| ())
}

pub(crate) fn stderr_to_null() -> io::Result<()> {
    let null = std::fs::OpenOptions::new().write(true).open("/dev/null")?;
    // SAFETY: both descriptors are open; dup2 replaces descriptor 2 in one
    // step (a write from another thread goes to the old or the new file).
    cvt(unsafe { libc::dup2(null.as_raw_fd(), libc::STDERR_FILENO) }).map(|_| ())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn peer_uid(fd: RawFd) -> io::Result<u32> {
    // SAFETY: ucred is plain data.
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED fills a ucred of `len` bytes.
    cvt(unsafe {
        libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len)
    })?;
    Ok(cred.uid)
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "illumos", target_os = "solaris")))]
pub(crate) fn peer_uid(fd: RawFd) -> io::Result<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: getpeereid fills two ids for a connected Unix socket.
    cvt(unsafe { libc::getpeereid(fd, &mut uid, &mut gid) })?;
    Ok(uid)
}

#[cfg(any(target_os = "illumos", target_os = "solaris"))]
pub(crate) fn peer_uid(fd: RawFd) -> io::Result<u32> {
    let mut cred: *mut libc::ucred_t = std::ptr::null_mut();
    // SAFETY: getpeerucred allocates a ucred for a connected socket and
    // stores its address in `cred`.
    cvt(unsafe { libc::getpeerucred(fd, &mut cred) })?;
    // SAFETY: `cred` is the ucred just returned, read then freed once.
    let uid = unsafe { libc::ucred_geteuid(cred) };
    // SAFETY: as above; not used after.
    unsafe { libc::ucred_free(cred) };
    Ok(uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The child is in a new terminal: what described the one patter was
    /// started from (another terminal's identity, a tmux pane, an X11
    /// window id) does not reach it; everything else does.
    #[test]
    fn the_environment_does_not_describe_another_terminal() {
        let stale = [
            "LINES",
            "COLUMNS",
            "WINDOWID",
            "TERMCAP",
            "TMUX",
            "TMUX_PANE",
            "STY",
            "PITTER",
            "ITERM_SESSION_ID",
            "ITERM_PROFILE",
            "LC_TERMINAL",
            "LC_TERMINAL_VERSION",
            "TERM_SESSION_ID",
            "TERM_FEATURES",
            "KITTY_WINDOW_ID",
            "VTE_VERSION",
            "KONSOLE_DBUS_SESSION",
            "WEZTERM_PANE",
            "ALACRITTY_SOCKET",
        ];
        let kept = [("HOME", "/home/s"), ("LANG", "de_DE.UTF-8"), ("TERMINFO", "/t"), ("ITERMX", "1"), ("LC_ALL", "C")];
        let inherited = stale
            .iter()
            .map(|k| (OsString::from(k), OsString::from("x")))
            .chain(kept.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))))
            .chain([(OsString::from("TERM"), OsString::from("screen")), (OsString::from("PATTER_X"), "old".into())]);
        let cfg = PtyConfig {
            env: vec![("PATTER_X".into(), "new".into())],
            ..PtyConfig::command("sh", Vec::<String>::new(), WinSize::new(80, 24))
        };
        let env = environment(&cfg, inherited);
        let get = |k: &str| env.get(OsStr::new(k)).map(|v| v.to_string_lossy().into_owned());
        for k in stale {
            assert_eq!(get(k), None, "{k}");
        }
        for (k, v) in kept {
            assert_eq!(get(k).as_deref(), Some(v), "{k}");
        }
        assert_eq!(get("TERM").as_deref(), Some(DEFAULT_TERM));
        assert_eq!(get("TERM_PROGRAM").as_deref(), Some("patter"));
        assert_eq!(get("PATTER_X").as_deref(), Some("new"), "the configuration's wins");
    }

    /// The other end of a socket pair is this process: same user.
    #[test]
    fn a_peer_has_our_user_id() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert_eq!(peer_uid(a.as_raw_fd()).unwrap(), uid());
    }

    /// SIGWINCH reaches the function on its thread.
    #[test]
    fn sigwinch_calls_the_function() {
        let (tx, rx) = std::sync::mpsc::channel();
        on_sigwinch(Box::new(move || {
            let _ = tx.send(());
        }))
        .unwrap();
        // SAFETY: a signal to this process, which handles it.
        unsafe { libc::kill(libc::getpid(), libc::SIGWINCH) };
        rx.recv_timeout(std::time::Duration::from_secs(5)).expect("no call");
    }

    /// Where the child starts: the configured directory, else ours; when
    /// ours was deleted (spawn used to fail with "No such file or
    /// directory"), the home directory or `/`.
    #[test]
    fn a_deleted_working_directory_falls_back_to_home() {
        let p = |s: &str| Some(PathBuf::from(s));
        let tmp = std::env::temp_dir();
        let missing = Path::new("/no/such/dir");
        assert_eq!(start_dirs(Some(&tmp), p("/"), p("/")), (tmp.clone(), Some(tmp.clone())));
        assert_eq!(start_dirs(Some(&tmp), None, None), (tmp.clone(), Some(tmp.clone())));
        assert_eq!(start_dirs(None, p("/usr"), p("/")), (PathBuf::from("/usr"), None));
        assert_eq!(start_dirs(Some(missing), p("/usr"), p("/")), (PathBuf::from("/usr"), None));
        assert_eq!(start_dirs(None, None, Some(tmp.clone())), (tmp.clone(), Some(tmp.clone())));
        assert_eq!(start_dirs(Some(missing), None, Some(tmp.clone())), (tmp.clone(), Some(tmp)));
        assert_eq!(start_dirs(None, None, p("/no/such/home")), (PathBuf::from("/"), p("/")));
        assert_eq!(start_dirs(None, None, None), (PathBuf::from("/"), p("/")));
    }

    #[test]
    fn resolves_programs_in_path() {
        let base = Path::new("/tmp");
        assert_eq!(resolve_program("/bin/sh", None, base).unwrap(), PathBuf::from("/bin/sh"));
        let p = resolve_program("sh", Some(OsStr::new("/nonexistent:/bin")), base).unwrap();
        assert_eq!(p, PathBuf::from("/bin/sh"));
        assert_eq!(resolve_program("./x", None, base).unwrap(), PathBuf::from("/tmp/./x"));
        assert_eq!(resolve_program("no-such-program-xyz", None, base).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(resolve_program("", None, base).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn environment_defaults_and_overrides() {
        let cfg = PtyConfig {
            env: vec![("TERM".into(), "patter".into()), ("X_PATTER_TEST".into(), "1".into())],
            ..PtyConfig::command("sh", Vec::<String>::new(), WinSize::new(80, 24))
        };
        let env = environment(&cfg, std::env::vars_os());
        assert_eq!(env.get(OsStr::new("TERM")).unwrap(), "patter");
        assert_eq!(env.get(OsStr::new("COLORTERM")).unwrap(), "truecolor");
        assert_eq!(env.get(OsStr::new("TERM_PROGRAM")).unwrap(), "patter");
        assert_eq!(env.get(OsStr::new("X_PATTER_TEST")).unwrap(), "1");
        assert!(!env.contains_key(OsStr::new("LINES")) && !env.contains_key(OsStr::new("COLUMNS")));
    }
}
