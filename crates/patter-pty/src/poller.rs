//! Waiting on many descriptors that are registered once (D-130): a wait
//! costs what is ready, not what is watched. `poll` hands the kernel every
//! descriptor on every call; with fifty idle panes (three descriptors
//! each) that cost a flood in one of them a third of its speed on macOS.
//!
//! - macOS and the BSDs: `kqueue` (a read and a write filter per
//!   descriptor; a terminal's master is watched correctly on macOS, tried
//!   on 15: data, room, the other side closed).
//! - Linux and Android: `epoll`.
//! - Elsewhere: `poll` over what is registered.
//!
//! Level-triggered everywhere: what stays ready is reported again, so a
//! descriptor that will stay ready for good (a pipe whose writer closed)
//! must be forgotten once seen. A descriptor must be forgotten before it
//! is closed: `epoll` would go on reporting its file under its token (the
//! file lives on in another descriptor), and its number may be reused.

use std::collections::HashMap;
use std::io;
use std::os::fd::RawFd;
use std::time::Duration;

/// Something [`Poller::wait`] reported. A hang-up or an error is
/// readable and may be writable too, as with [`crate::PollFd`]: the read or
/// write that follows sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready {
    /// The token the descriptor was watched with.
    pub token: u64,
    /// A read will not block (data, the end, or an error to read).
    pub readable: bool,
    /// A write will not block (room, or an error to see).
    pub writable: bool,
}

/// Descriptors watched for reading and writing, waited on together. Not
/// shared between threads: the thread that waits watches.
#[derive(Debug)]
pub struct Poller {
    /// What each descriptor is watched for: (token, read, write).
    watched: HashMap<RawFd, (u64, bool, bool)>,
    imp: imp::Queue,
}

impl Poller {
    /// A new, empty set.
    pub fn new() -> io::Result<Poller> {
        Ok(Poller { watched: HashMap::new(), imp: imp::Queue::new()? })
    }

    /// Watches `fd` for reading, writing, or both, reported with `token`
    /// (it replaces what `fd` was watched for). Neither: `fd` is forgotten,
    /// its hang-ups too. Does nothing when nothing changes.
    pub fn watch(&mut self, fd: RawFd, token: u64, read: bool, write: bool) -> io::Result<()> {
        let was = self.watched.get(&fd).copied();
        let want = (token, read, write);
        if was == Some(want) || (was.is_none() && !read && !write) {
            return Ok(());
        }
        self.imp.change(fd, was, want)?;
        if read || write {
            self.watched.insert(fd, want);
        } else {
            self.watched.remove(&fd);
        }
        Ok(())
    }

    /// Forgets `fd` (before it is closed).
    pub fn forget(&mut self, fd: RawFd) {
        let _ = self.watch(fd, 0, false, false);
    }

    /// Waits until something watched is ready or `timeout` passes (None:
    /// no limit), and puts what is ready in `out` (emptied first). One
    /// descriptor may be reported twice, for reading and for writing. An
    /// interrupted wait is resumed.
    pub fn wait(&mut self, out: &mut Vec<Ready>, timeout: Option<Duration>) -> io::Result<()> {
        out.clear();
        self.imp.wait(&self.watched, out, timeout)
    }
}

/// Milliseconds for `epoll_wait` and `poll`, rounded up (rounded down, a
/// deadline less than a millisecond away would be waited for by spinning).
#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)))]
fn millis(timeout: Option<Duration>) -> libc::c_int {
    timeout.map_or(-1, |t| {
        let ms = t.as_nanos().div_ceil(1_000_000);
        ms.min(libc::c_int::MAX as u128) as libc::c_int
    })
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
mod imp {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    #[derive(Debug)]
    pub(super) struct Queue {
        kq: OwnedFd,
        events: Vec<libc::kevent>,
    }

    // SAFETY: the only pointers in it are the events' `udata`, which carry a
    // token as a number and are never dereferenced; the queue's descriptor
    // may be used from any thread.
    unsafe impl Send for Queue {}

    /// A change of `fd`'s read filter (`read`) or write filter. Built from
    /// libc's constants, so each system's field types (they differ among
    /// the BSDs) need no casts.
    fn change(fd: RawFd, read: bool, add: bool, token: u64) -> libc::kevent {
        // SAFETY: an all-zero kevent is a valid value; its fields are set below.
        let mut ev: libc::kevent = unsafe { std::mem::zeroed() };
        ev.ident = fd as libc::uintptr_t;
        ev.filter = if read { libc::EVFILT_READ } else { libc::EVFILT_WRITE };
        ev.flags = if add { libc::EV_ADD } else { libc::EV_DELETE } | libc::EV_RECEIPT;
        ev.udata = token as usize as _;
        ev
    }

    impl Queue {
        pub(super) fn new() -> io::Result<Queue> {
            // SAFETY: kqueue takes no arguments and returns a new descriptor.
            let fd = crate::unix::cvt(unsafe { libc::kqueue() })?;
            // SAFETY: `fd` was just returned by kqueue and is owned by nothing else.
            let kq = unsafe { OwnedFd::from_raw_fd(fd) };
            // SAFETY: an all-zero kevent array is valid to be overwritten.
            let events = vec![unsafe { std::mem::zeroed() }; 64];
            Ok(Queue { kq, events })
        }

        pub(super) fn change(
            &mut self,
            fd: RawFd,
            was: Option<(u64, bool, bool)>,
            want: (u64, bool, bool),
        ) -> io::Result<()> {
            let (token, read, write) = want;
            let (was_token, was_read, was_write) = was.unwrap_or((token, false, false));
            let mut changes = Vec::with_capacity(2);
            // A filter added again replaces it (its token too).
            if read && (!was_read || was_token != token) {
                changes.push(change(fd, true, true, token));
            } else if !read && was_read {
                changes.push(change(fd, true, false, token));
            }
            if write && (!was_write || was_token != token) {
                changes.push(change(fd, false, true, token));
            } else if !write && was_write {
                changes.push(change(fd, false, false, token));
            }
            if changes.is_empty() {
                return Ok(());
            }
            // SAFETY: an all-zero kevent array is valid to be overwritten.
            let mut receipts: [libc::kevent; 2] = unsafe { std::mem::zeroed() };
            // (`as _`: NetBSD counts in `size_t`, the others in `int`.)
            let n = changes.len();
            // SAFETY: kevent reads `n` changes from `changes` and, with
            // EV_RECEIPT, writes at most `n` receipts into `receipts` (2).
            let r = unsafe {
                libc::kevent(
                    self.kq.as_raw_fd(),
                    changes.as_ptr(),
                    n as _,
                    receipts.as_mut_ptr(),
                    n as _,
                    std::ptr::null(),
                )
            };
            crate::unix::cvt(r)?;
            for rc in &receipts[..r as usize] {
                // A receipt's `data` is the change's error, 0 if none; a
                // filter that was gone already is no error to a delete.
                let err = rc.data as i32;
                if err != 0 && !(rc.flags & libc::EV_DELETE != 0 && err == libc::ENOENT) {
                    return Err(io::Error::from_raw_os_error(err));
                }
            }
            Ok(())
        }

        pub(super) fn wait(
            &mut self,
            _watched: &HashMap<RawFd, (u64, bool, bool)>,
            out: &mut Vec<Ready>,
            timeout: Option<Duration>,
        ) -> io::Result<()> {
            let ts = timeout.map(|t| libc::timespec {
                tv_sec: t.as_secs().min(libc::time_t::MAX as u64) as libc::time_t,
                tv_nsec: t.subsec_nanos() as _,
            });
            let tsp = ts.as_ref().map_or(std::ptr::null(), |t| t as *const libc::timespec);
            let n = loop {
                // SAFETY: kevent reads no changes and writes at most
                // `events.len()` events into `events`; `tsp` is null or
                // points at `ts`, which lives for the call.
                let r = unsafe {
                    libc::kevent(
                        self.kq.as_raw_fd(),
                        std::ptr::null(),
                        0,
                        self.events.as_mut_ptr(),
                        self.events.len() as _,
                        tsp,
                    )
                };
                match crate::unix::cvt(r) {
                    Ok(n) => break n as usize,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            };
            for ev in &self.events[..n] {
                let token = ev.udata as usize as u64;
                // An error on the descriptor is for its read or write to see.
                let error = ev.flags & libc::EV_ERROR != 0;
                let read = ev.filter == libc::EVFILT_READ;
                out.push(Ready { token, readable: read || error, writable: !read || error });
            }
            Ok(())
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod imp {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    #[derive(Debug)]
    pub(super) struct Queue {
        ep: OwnedFd,
        events: Vec<libc::epoll_event>,
    }

    impl Queue {
        pub(super) fn new() -> io::Result<Queue> {
            // SAFETY: epoll_create1 takes a flag and returns a new descriptor.
            let fd = crate::unix::cvt(unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) })?;
            // SAFETY: `fd` was just returned by epoll_create1 and is owned by nothing else.
            let ep = unsafe { OwnedFd::from_raw_fd(fd) };
            Ok(Queue { ep, events: vec![libc::epoll_event { events: 0, u64: 0 }; 64] })
        }

        pub(super) fn change(
            &mut self,
            fd: RawFd,
            was: Option<(u64, bool, bool)>,
            want: (u64, bool, bool),
        ) -> io::Result<()> {
            let (token, read, write) = want;
            let events = if read { libc::EPOLLIN } else { 0 } | if write { libc::EPOLLOUT } else { 0 };
            let op = match (was.is_some(), read || write) {
                (false, true) => libc::EPOLL_CTL_ADD,
                (true, true) => libc::EPOLL_CTL_MOD,
                (true, false) => libc::EPOLL_CTL_DEL,
                (false, false) => return Ok(()),
            };
            let mut ev = libc::epoll_event { events: events as u32, u64: token };
            // SAFETY: epoll_ctl reads one event from `ev`, which lives for the call.
            crate::unix::cvt(unsafe { libc::epoll_ctl(self.ep.as_raw_fd(), op, fd, &mut ev) })?;
            Ok(())
        }

        pub(super) fn wait(
            &mut self,
            _watched: &HashMap<RawFd, (u64, bool, bool)>,
            out: &mut Vec<Ready>,
            timeout: Option<Duration>,
        ) -> io::Result<()> {
            let ms = millis(timeout);
            let n = loop {
                // SAFETY: epoll_wait writes at most `events.len()` events
                // into `events`.
                let r = unsafe {
                    libc::epoll_wait(
                        self.ep.as_raw_fd(),
                        self.events.as_mut_ptr(),
                        self.events.len() as libc::c_int,
                        ms,
                    )
                };
                match crate::unix::cvt(r) {
                    Ok(n) => break n as usize,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            };
            for ev in &self.events[..n] {
                let e = ev.events as libc::c_int;
                let gone = e & (libc::EPOLLHUP | libc::EPOLLERR) != 0;
                out.push(Ready {
                    token: ev.u64,
                    readable: e & libc::EPOLLIN != 0 || gone,
                    writable: e & libc::EPOLLOUT != 0 || gone,
                });
            }
            Ok(())
        }
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly",
    target_os = "linux",
    target_os = "android"
)))]
mod imp {
    use super::*;

    /// `poll` over what is registered.
    #[derive(Debug)]
    pub(super) struct Queue {
        fds: Vec<libc::pollfd>,
    }

    impl Queue {
        pub(super) fn new() -> io::Result<Queue> {
            Ok(Queue { fds: Vec::new() })
        }

        pub(super) fn change(
            &mut self,
            _fd: RawFd,
            _was: Option<(u64, bool, bool)>,
            _want: (u64, bool, bool),
        ) -> io::Result<()> {
            Ok(())
        }

        pub(super) fn wait(
            &mut self,
            watched: &HashMap<RawFd, (u64, bool, bool)>,
            out: &mut Vec<Ready>,
            timeout: Option<Duration>,
        ) -> io::Result<()> {
            self.fds.clear();
            let mut tokens = Vec::with_capacity(watched.len());
            for (&fd, &(token, read, write)) in watched {
                let events = if read { libc::POLLIN } else { 0 } | if write { libc::POLLOUT } else { 0 };
                self.fds.push(libc::pollfd { fd, events, revents: 0 });
                tokens.push(token);
            }
            let ms = timeout.map(|_| Duration::from_millis(millis(timeout) as u64));
            crate::unix::poll(&mut self.fds, ms)?;
            for (p, token) in self.fds.iter().zip(tokens) {
                let r = p.revents;
                if r == 0 {
                    continue;
                }
                let gone = r & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0;
                out.push(Ready {
                    token,
                    readable: r & libc::POLLIN != 0 || gone,
                    writable: r & libc::POLLOUT != 0 || gone,
                });
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;

    fn merged(p: &mut Poller, timeout: Duration) -> HashMap<u64, (bool, bool)> {
        let mut out = Vec::new();
        p.wait(&mut out, Some(timeout)).unwrap();
        let mut m: HashMap<u64, (bool, bool)> = HashMap::new();
        for r in out {
            let e = m.entry(r.token).or_default();
            e.0 |= r.readable;
            e.1 |= r.writable;
        }
        m
    }

    /// Reading, writing, the token, a change of interest, forgetting, and a
    /// pipe whose writer closed (readable, reported again until forgotten).
    #[test]
    fn reports_what_is_ready() {
        let (mut r, mut w) = std::io::pipe().unwrap();
        let mut p = Poller::new().unwrap();
        let short = Duration::from_millis(50);
        p.watch(r.as_raw_fd(), 7, true, false).unwrap();
        assert!(merged(&mut p, short).is_empty(), "nothing to read");
        w.write_all(b"x").unwrap();
        assert_eq!(merged(&mut p, short).get(&7), Some(&(true, false)));
        assert_eq!(merged(&mut p, short).get(&7), Some(&(true, false)), "level-triggered");
        r.read_exact(&mut [0u8; 1]).unwrap();
        assert!(merged(&mut p, short).is_empty(), "read");
        // The write end: room to write.
        p.watch(w.as_raw_fd(), 9, false, true).unwrap();
        assert_eq!(merged(&mut p, short).get(&9), Some(&(false, true)));
        // Read and write on one: the token changes with it.
        p.watch(w.as_raw_fd(), 10, true, true).unwrap();
        let m = merged(&mut p, short);
        assert_eq!(m.get(&9), None);
        assert_eq!(m.get(&10).map(|e| e.1), Some(true));
        p.forget(w.as_raw_fd());
        p.forget(w.as_raw_fd()); // twice: nothing
        assert!(merged(&mut p, short).is_empty(), "forgotten");
        // The writer closed: readable (the end) until forgotten.
        // (A hang-up may be reported as writable too: on Linux it is.)
        drop(w);
        assert_eq!(merged(&mut p, short).get(&7).map(|e| e.0), Some(true));
        assert_eq!(merged(&mut p, short).get(&7).map(|e| e.0), Some(true));
        p.forget(r.as_raw_fd());
        assert!(merged(&mut p, short).is_empty());
    }

    /// A wait with nothing ready lasts its timeout, and a deadline under a
    /// millisecond away is waited for, not missed.
    #[test]
    fn waits_for_the_timeout() {
        let (r, _w) = std::io::pipe().unwrap();
        let mut p = Poller::new().unwrap();
        p.watch(r.as_raw_fd(), 1, true, false).unwrap();
        for wait in [Duration::from_micros(300), Duration::from_millis(30)] {
            let t = std::time::Instant::now();
            assert!(merged(&mut p, wait).is_empty());
            assert!(t.elapsed() >= wait, "{:?} for {wait:?}", t.elapsed());
        }
    }
}
