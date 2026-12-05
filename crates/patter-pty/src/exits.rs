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

/// The process's watcher, started on first use; None if it cannot start
/// now. A start that failed (no descriptor left at that moment) is tried
/// again by the next child: kept, it gave every later child a thread of its
/// own (the review of 2026-12-04, as the I/O thread's start in
/// `patter-session`).
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn watcher() -> Option<&'static Watcher> {
    static W: OnceLock<Watcher> = OnceLock::new();
    static STARTING: Mutex<()> = Mutex::new(());
    if let Some(w) = W.get() {
        return Some(w);
    }
    let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = W.get() {
        return Some(w);
    }
    let (w, go) = Watcher::start().ok()?;
    let w = W.get_or_init(|| w);
    // Its thread starts serving it now that it is the process's.
    let _ = go.send(w);
    Some(w)
}

/// What a watcher's thread is handed once the watcher is kept.
#[cfg(any(target_os = "macos", target_os = "linux"))]
type Go = std::sync::mpsc::SyncSender<&'static Watcher>;

#[cfg(target_os = "macos")]
struct Watcher {
    kq: OwnedFd,
    /// Children watched, by pid, with the number of their watch (in the
    /// event's `udata`): dropping the entry closes its pipe. An exit is
    /// taken for the entry of its own watch only: between the event and
    /// its handling the child may be reaped and its pid given to a new
    /// child, whose entry it is then (the review of 2026-12-04).
    children: Mutex<std::collections::HashMap<libc::pid_t, (usize, OwnedFd)>>,
    /// Watches started so far.
    watches: std::sync::atomic::AtomicUsize,
}

#[cfg(target_os = "macos")]
impl Watcher {
    fn start() -> io::Result<(Watcher, Go)> {
        // SAFETY: kqueue takes no arguments and returns a new descriptor.
        let kq = crate::unix::cvt(unsafe { libc::kqueue() })?;
        // SAFETY: a new descriptor nothing else owns.
        let kq = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(kq) };
        crate::unix::set_cloexec(kq.as_raw_fd())?;
        let fd = kq.as_raw_fd();
        let (go, gone) = std::sync::mpsc::sync_channel::<&'static Watcher>(1);
        std::thread::Builder::new().name("patter-pty-exits".into()).spawn(move || {
            let Ok(w) = gone.recv() else { return };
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
                    let pid = e.ident as libc::pid_t;
                    if children.get(&pid).is_some_and(|(watch, _)| *watch == e.udata as usize) {
                        children.remove(&pid);
                    }
                }
            }
        })?;
        let watches = std::sync::atomic::AtomicUsize::new(0);
        Ok((Watcher { kq, children: Mutex::new(Default::default()), watches }, go))
    }

    /// Watches `pid`; gives `exit_w` back if it cannot.
    fn add(&self, pid: libc::pid_t, exit_w: OwnedFd) -> Result<(), OwnedFd> {
        let mut children = self.children.lock().unwrap_or_else(|e| e.into_inner());
        let watch = self.watches.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: an all-zero kevent is a valid value; its fields are set below.
        let mut ev: libc::kevent = unsafe { std::mem::zeroed() };
        ev.ident = pid as libc::uintptr_t;
        ev.udata = watch as *mut libc::c_void;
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
            children.insert(pid, (watch, exit_w));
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
    fn start() -> io::Result<(Watcher, Go)> {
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
        let (go, gone) = std::sync::mpsc::sync_channel::<&'static Watcher>(1);
        std::thread::Builder::new().name("patter-pty-exits".into()).spawn(move || {
            let Ok(w) = gone.recv() else { return };
            let mut fds: Vec<libc::pollfd> = Vec::new();
            let mut buf = [0u8; 64];
            loop {
                fds.clear();
                fds.push(libc::pollfd { fd: wake_r.as_raw_fd(), events: libc::POLLIN, revents: 0 });
                {
                    let children = w.children.lock().unwrap_or_else(|e| e.into_inner());
                    for (_, pidfd, _) in children.iter() {
                        fds.push(libc::pollfd { fd: pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 });
                    }
                }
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
                // By pidfd, not pid: only this thread removes entries, so the
                // pidfds polled are still open and no other entry has one
                // of their numbers; a new child given an exited one's pid
                // (reaped meanwhile) has a pidfd of its own (the review of
                // 2026-12-04: it was removed by pid with the old one).
                let ended: Vec<libc::c_int> = fds[1..].iter().filter(|f| f.revents != 0).map(|f| f.fd).collect();
                if !ended.is_empty() {
                    let mut children = w.children.lock().unwrap_or_else(|e| e.into_inner());
                    children.retain(|(_, pidfd, _)| !ended.contains(&pidfd.as_raw_fd()));
                }
            }
        })?;
        Ok((Watcher { children: Mutex::new(Vec::new()), poke }, go))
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

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    /// Run by the test below in a process of its own (the watcher is the
    /// process's), under a low descriptor limit.
    #[test]
    fn watcher_start_helper() {
        if std::env::var_os("PATTER_EXITS_START").is_none() {
            return;
        }
        let mut filler = Vec::new();
        while let Ok(f) = std::fs::File::open("/dev/null") {
            filler.push(f);
            assert!(filler.len() < 100_000, "the descriptor limit was not lowered");
        }
        println!("FIRST {}", if super::watcher().is_some() { "started" } else { "failed" });
        drop(filler);
        println!("LATER {}", if super::watcher().is_some() { "started" } else { "failed" });
    }

    /// The review of 2026-12-04: a first start of the watcher that failed
    /// (no descriptor free for its kqueue or pipe at that moment) was kept
    /// for good, and every later child had a thread of its own.
    #[test]
    fn a_watcher_that_could_not_start_is_started_later() {
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new("sh")
            .args(["-c", "ulimit -n 64 && exec \"$0\" \"$@\""])
            .arg(exe)
            .args(["--exact", "exits::tests::watcher_start_helper", "--nocapture", "--test-threads=1"])
            .env("PATTER_EXITS_START", "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("FIRST failed"), "no descriptor for the first start:\n{stdout}");
        assert!(stdout.contains("LATER started"), "{stdout}");
    }
}
