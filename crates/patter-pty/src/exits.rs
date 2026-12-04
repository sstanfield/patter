//! Watching children for their exit: one thread for every child of the
//! process, not one each (a pitter server with fifty panes had fifty).
//!
//! A child's watch ends by closing a pipe's write end (`exit_w`): readers
//! poll the read end, and take the end of output once nothing is left to
//! read (`Reader::read`, the I/O hub in `patter-session`). The child is only
//! watched, never reaped: `Pty::wait`, `child_exited` and `Drop` do that.
//!
//! - macOS: one `kqueue`, an `EVFILT_PROC`/`NOTE_EXIT` event per child.
//! - Linux: a `pidfd` per child (Linux 5.3), all polled by the thread, with
//!   a pipe to hear of new ones.
//! - Elsewhere, or if those fail (an older kernel): a thread for the child
//!   waiting in `waitid` with `WNOWAIT`, as before.
//!
//! No signal handler: a `SIGCHLD` handler would make system calls on any
//! thread of the process fail with `EINTR` whenever a child exits.

use std::io;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::{Mutex, OnceLock};

/// Closes `exit_w` when child `pid` exits.
pub(crate) fn watch(pid: libc::pid_t, exit_w: OwnedFd) {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let exit_w = match watcher() {
        Some(w) => match w.add(pid, exit_w) {
            Ok(()) => return,
            Err(exit_w) => exit_w,
        },
        None => exit_w,
    };
    thread_per_child(pid, exit_w);
}

/// True if `pid` (our child) has exited, without reaping it.
#[cfg(target_os = "macos")]
fn has_exited(pid: libc::pid_t) -> bool {
    loop {
        // SAFETY: an all-zero siginfo_t is a valid value to be overwritten.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: waitid writes `info`; WNOWAIT leaves the child to be reaped,
        // WNOHANG returns at once.
        let r = unsafe {
            libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT | libc::WNOHANG)
        };
        if r == 0 {
            // Nothing to report leaves `info` as it was (zero).
            return info.si_signo != 0;
        }
        match io::Error::last_os_error().kind() {
            io::ErrorKind::Interrupted => continue,
            // ECHILD: reaped already.
            _ => return true,
        }
    }
}

/// The fallback: a thread waiting for this one child.
fn thread_per_child(pid: libc::pid_t, exit_w: OwnedFd) {
    let _ = std::thread::Builder::new().name("patter-pty-exit".into()).spawn(move || {
        loop {
            // SAFETY: an all-zero siginfo_t is a valid value to be overwritten.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: waitid writes `info`; WNOWAIT leaves the child to be reaped.
            let r = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) };
            // 0: it exited. ECHILD: already reaped. Anything but EINTR ends the watch.
            if r == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
        drop(exit_w);
    });
}

/// The process's watcher, started on first use; None if it cannot start.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn watcher() -> Option<&'static Watcher> {
    static W: OnceLock<Option<Watcher>> = OnceLock::new();
    W.get_or_init(|| Watcher::start().ok()).as_ref()
}

#[cfg(target_os = "macos")]
struct Watcher {
    kq: OwnedFd,
    /// Children watched, by pid: dropping the entry closes its pipe.
    children: Mutex<std::collections::HashMap<libc::pid_t, OwnedFd>>,
}

#[cfg(target_os = "macos")]
impl Watcher {
    fn start() -> io::Result<Watcher> {
        // SAFETY: kqueue takes no arguments and returns a new descriptor.
        let kq = crate::unix::cvt(unsafe { libc::kqueue() })?;
        // SAFETY: a new descriptor nothing else owns.
        let kq = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(kq) };
        crate::unix::set_cloexec(kq.as_raw_fd())?;
        let fd = kq.as_raw_fd();
        std::thread::Builder::new().name("patter-pty-exits".into()).spawn(move || {
            let w = watcher().expect("the watcher is set before its thread runs");
            // SAFETY: an all-zero kevent array is valid to be overwritten.
            let mut events: [libc::kevent; 16] = unsafe { std::mem::zeroed() };
            loop {
                // SAFETY: kevent reads no changes and writes at most 16
                // events into `events`; a null timeout waits.
                let n = unsafe { libc::kevent(fd, std::ptr::null(), 0, events.as_mut_ptr(), 16, std::ptr::null()) };
                if n < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return; // the watcher is broken; children already watched end at their next output pause
                }
                let mut children = w.children.lock().unwrap_or_else(|e| e.into_inner());
                for e in &events[..n as usize] {
                    children.remove(&(e.ident as libc::pid_t));
                }
            }
        })?;
        Ok(Watcher { kq, children: Mutex::new(Default::default()) })
    }

    /// Watches `pid`; gives `exit_w` back if it cannot.
    fn add(&self, pid: libc::pid_t, exit_w: OwnedFd) -> Result<(), OwnedFd> {
        let mut children = self.children.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: an all-zero kevent is a valid value; its fields are set below.
        let mut ev: libc::kevent = unsafe { std::mem::zeroed() };
        ev.ident = pid as libc::uintptr_t;
        ev.filter = libc::EVFILT_PROC;
        ev.flags = libc::EV_ADD | libc::EV_ONESHOT;
        ev.fflags = libc::NOTE_EXIT;
        // SAFETY: kevent reads one change from `ev` and writes no events.
        let r = unsafe { libc::kevent(self.kq.as_raw_fd(), &ev, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if r < 0 {
            // ESRCH: it is gone already (closing the pipe says so).
            if io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
                return Ok(());
            }
            return Err(exit_w);
        }
        // An exit before the event was added is not reported: look once.
        if !has_exited(pid) {
            children.insert(pid, exit_w);
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
struct Watcher {
    /// Children watched: their pidfd, and the pipe end that closes with the
    /// entry.
    children: Mutex<Vec<(libc::pid_t, OwnedFd, OwnedFd)>>,
    /// Written to when a child is added, to have the thread poll it too.
    poke: OwnedFd,
}

#[cfg(target_os = "linux")]
impl Watcher {
    fn start() -> io::Result<Watcher> {
        // A pidfd for ourselves, only to learn whether the kernel has them.
        // SAFETY: pidfd_open takes a pid and flags and returns a descriptor.
        let probe = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::getpid(), 0) };
        if probe < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new descriptor nothing else owns; dropping it closes it.
        drop(unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(probe as libc::c_int) });
        let (wake_r, poke) = crate::unix::cloexec_pipe()?;
        // Never blocks the caller: a full pipe already wakes the thread.
        // SAFETY: fcntl on a descriptor we own; no memory is passed.
        unsafe {
            let flags = crate::unix::cvt(libc::fcntl(poke.as_raw_fd(), libc::F_GETFL))?;
            crate::unix::cvt(libc::fcntl(poke.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK))?;
        }
        std::thread::Builder::new().name("patter-pty-exits".into()).spawn(move || {
            let w = watcher().expect("the watcher is set before its thread runs");
            let mut fds: Vec<libc::pollfd> = Vec::new();
            let mut buf = [0u8; 64];
            loop {
                fds.clear();
                fds.push(libc::pollfd { fd: wake_r.as_raw_fd(), events: libc::POLLIN, revents: 0 });
                let pids: Vec<libc::pid_t> = {
                    let children = w.children.lock().unwrap_or_else(|e| e.into_inner());
                    for (_, pidfd, _) in children.iter() {
                        fds.push(libc::pollfd { fd: pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 });
                    }
                    children.iter().map(|c| c.0).collect()
                };
                // SAFETY: poll reads and writes `fds`, valid pollfd entries
                // (a descriptor closed meanwhile only reports POLLNVAL).
                let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
                if r < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return;
                }
                if fds[0].revents != 0 {
                    // SAFETY: read writes at most 64 bytes into `buf`.
                    let _ = unsafe { libc::read(wake_r.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                }
                let gone: Vec<libc::pid_t> =
                    fds[1..].iter().zip(&pids).filter(|(f, _)| f.revents != 0).map(|(_, p)| *p).collect();
                if !gone.is_empty() {
                    let mut children = w.children.lock().unwrap_or_else(|e| e.into_inner());
                    children.retain(|(pid, _, _)| !gone.contains(pid));
                }
            }
        })?;
        Ok(Watcher { children: Mutex::new(Vec::new()), poke })
    }

    /// Watches `pid`; gives `exit_w` back if it cannot.
    fn add(&self, pid: libc::pid_t, exit_w: OwnedFd) -> Result<(), OwnedFd> {
        // SAFETY: pidfd_open takes a pid and flags and returns a descriptor.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd < 0 {
            // ESRCH: it is gone already (closing the pipe says so).
            return if io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(exit_w) };
        }
        // SAFETY: a new descriptor nothing else owns (close-on-exec, as
        // every pidfd).
        let pidfd = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fd as libc::c_int) };
        self.children.lock().unwrap_or_else(|e| e.into_inner()).push((pid, pidfd, exit_w));
        // SAFETY: write reads one byte from a live buffer. A full pipe
        // (pokes the thread has not read yet) loses nothing.
        let _ = unsafe { libc::write(self.poke.as_raw_fd(), [0u8].as_ptr().cast(), 1) };
        Ok(())
    }
}
