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
use std::sync::Mutex;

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

fn cvt(r: libc::c_int) -> io::Result<libc::c_int> {
    if r == -1 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

#[derive(Debug)]
pub(crate) struct Pty {
    master: OwnedFd,
    pid: libc::pid_t,
    status: Mutex<Option<ExitStatus>>,
}

#[derive(Debug)]
pub(crate) struct Reader(File);

#[derive(Debug)]
pub(crate) struct Writer(File);

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.0.read(buf) {
                // Linux reports the closed slave side as EIO: that is the end.
                Err(e) if e.raw_os_error() == Some(libc::EIO) => return Ok(0),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                r => return r,
            }
        }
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
fn resolve_program(program: &str, path: Option<&OsStr>) -> io::Result<PathBuf> {
    if program.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty program name"));
    }
    if program.contains('/') {
        return Ok(PathBuf::from(program));
    }
    let path = path.map(OsStr::as_bytes).unwrap_or(b"/usr/bin:/bin");
    for dir in path.split(|&b| b == b':') {
        let dir = if dir.is_empty() { Path::new(".") } else { Path::new(OsStr::from_bytes(dir)) };
        let candidate = dir.join(program);
        if let Ok(meta) = std::fs::metadata(&candidate)
            && meta.is_file()
            && meta.permissions().mode() & 0o111 != 0
        {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, format!("{program}: not found in PATH")))
}

/// The child's environment: inherited, minus `LINES`/`COLUMNS`, plus the
/// terminal defaults, plus `cfg.env`.
fn environment(cfg: &PtyConfig) -> BTreeMap<OsString, OsString> {
    let mut env: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    env.remove(OsStr::new("LINES"));
    env.remove(OsStr::new("COLUMNS"));
    env.insert("TERM".into(), DEFAULT_TERM.into());
    env.insert("COLORTERM".into(), "truecolor".into());
    env.insert("TERM_PROGRAM".into(), "patter".into());
    env.insert("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into());
    for (k, v) in &cfg.env {
        env.insert(k.into(), v.into());
    }
    env
}

fn set_cloexec(fd: RawFd) -> io::Result<()> {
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
    // SAFETY: posix_openpt returns a new descriptor or -1.
    let master = cvt(unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) })?;
    // SAFETY: `master` is a valid descriptor that nothing else owns.
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    set_cloexec(master.as_raw_fd())?;
    // SAFETY: grantpt and unlockpt take a master descriptor.
    unsafe {
        cvt(libc::grantpt(master.as_raw_fd()))?;
        cvt(libc::unlockpt(master.as_raw_fd()))?;
    }
    let name = slave_name(master.as_raw_fd())?;
    // SAFETY: `name` is a valid NUL-terminated path.
    let slave = cvt(unsafe { libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) })?;
    // SAFETY: `slave` is a valid descriptor that nothing else owns.
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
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
        let env = environment(cfg);
        let path = resolve_program(&cfg.program, env.get(OsStr::new("PATH")).map(OsString::as_os_str))?;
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
        let cwd = match &cfg.cwd {
            Some(d) => Some(cstring(d.as_os_str().as_bytes())?),
            None => None,
        };

        let (master, slave) = open_pair(cfg.size)?;

        // A close-on-exec pipe: the child writes errno to it if exec fails;
        // a successful exec closes it, and the parent reads 0 bytes.
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: pipe writes two descriptors into `fds`.
        cvt(unsafe { libc::pipe(fds.as_mut_ptr()) })?;
        // SAFETY: both are new descriptors nothing else owns.
        let (err_r, err_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        set_cloexec(err_r.as_raw_fd())?;
        set_cloexec(err_w.as_raw_fd())?;

        let (master_fd, slave_fd, err_fd) = (master.as_raw_fd(), slave.as_raw_fd(), err_w.as_raw_fd());
        // SAFETY: fork has no arguments; the child below only makes
        // async-signal-safe calls with data prepared before the fork.
        let pid = cvt(unsafe { libc::fork() })?;
        if pid == 0 {
            // SAFETY: the child. Only syscalls, on descriptors and buffers that
            // were valid at fork time; it ends in execve or _exit.
            unsafe { child(slave_fd, master_fd, err_fd, cwd.as_deref(), &path_c, &argv, &envp) }
        }
        drop(slave);
        drop(err_w);

        let mut err = [0u8; 4];
        let mut got = 0;
        let mut reader = File::from(err_r);
        while got < 4 {
            match reader.read(&mut err[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        let pty = Pty { master, pid, status: Mutex::new(None) };
        if got == 4 {
            let _ = pty.wait();
            let errno = i32::from_ne_bytes(err);
            let e = io::Error::from_raw_os_error(errno);
            return Err(io::Error::new(e.kind(), format!("{}: {e}", path.display())));
        }
        Ok(pty)
    }

    pub(crate) fn reader(&self) -> io::Result<Reader> {
        Ok(Reader(File::from(self.master.try_clone()?)))
    }

    pub(crate) fn writer(&self) -> io::Result<Writer> {
        Ok(Writer(File::from(self.master.try_clone()?)))
    }

    pub(crate) fn resize(&self, size: WinSize) -> io::Result<()> {
        let ws = winsize(size);
        // SAFETY: TIOCSWINSZ reads a `winsize` that lives for the call.
        cvt(unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &ws) })?;
        Ok(())
    }

    fn reap(&self, flags: libc::c_int) -> io::Result<Option<ExitStatus>> {
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = *status {
            return Ok(Some(s));
        }
        let mut raw = 0;
        loop {
            // SAFETY: waitpid writes the status into `raw`.
            let r = unsafe { libc::waitpid(self.pid, &mut raw, flags) };
            if r == -1 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if r == 0 {
                return Ok(None);
            }
            let s = ExitStatus::from_raw(raw);
            *status = Some(s);
            return Ok(Some(s));
        }
    }

    pub(crate) fn child_exited(&self) -> Option<ExitStatus> {
        self.reap(libc::WNOHANG).ok().flatten()
    }

    pub(crate) fn wait(&self) -> io::Result<ExitStatus> {
        self.reap(0)?.ok_or_else(|| io::Error::other("waitpid returned no status"))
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
        // Hang up the child's process group (the master closes when the
        // last handle does, which a reader thread may still hold), then reap
        // it without blocking the caller.
        // SAFETY: kill only sends a signal.
        unsafe { libc::kill(-self.pid, libc::SIGHUP) };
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
            let e = *errno_location();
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
        // Signal dispositions and the mask are inherited across exec; the
        // parent may ignore SIGPIPE (Rust does) or block signals.
        for sig in 1..=MAX_SIGNAL {
            libc::signal(sig, libc::SIG_DFL);
        }
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
        if let Some(dir) = cwd {
            // A missing directory is not fatal: the shell starts where we are.
            libc::chdir(dir.as_ptr());
        }
        libc::execve(path.as_ptr(), argv.ptrs.as_ptr(), envp.ptrs.as_ptr());
        fail(err)
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "dragonfly"))]
unsafe fn errno_location() -> *mut libc::c_int {
    // SAFETY: returns the thread's errno location.
    unsafe { libc::__error() }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "dragonfly")))]
unsafe fn errno_location() -> *mut libc::c_int {
    // SAFETY: returns the thread's errno location.
    unsafe { libc::__errno_location() }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_programs_in_path() {
        assert_eq!(resolve_program("/bin/sh", None).unwrap(), PathBuf::from("/bin/sh"));
        let p = resolve_program("sh", Some(OsStr::new("/nonexistent:/bin"))).unwrap();
        assert_eq!(p, PathBuf::from("/bin/sh"));
        assert_eq!(resolve_program("no-such-program-xyz", None).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(resolve_program("", None).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn environment_defaults_and_overrides() {
        let cfg = PtyConfig {
            env: vec![("TERM".into(), "patter".into()), ("X_PATTER_TEST".into(), "1".into())],
            ..PtyConfig::command("sh", Vec::<String>::new(), WinSize::new(80, 24))
        };
        let env = environment(&cfg);
        assert_eq!(env.get(OsStr::new("TERM")).unwrap(), "patter");
        assert_eq!(env.get(OsStr::new("COLORTERM")).unwrap(), "truecolor");
        assert_eq!(env.get(OsStr::new("TERM_PROGRAM")).unwrap(), "patter");
        assert_eq!(env.get(OsStr::new("X_PATTER_TEST")).unwrap(), "1");
        assert!(!env.contains_key(OsStr::new("LINES")) && !env.contains_key(OsStr::new("COLUMNS")));
    }
}
