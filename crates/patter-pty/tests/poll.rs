//! Review (2026-12-04, system calls): `patter_pty::poll`, the safe `poll`
//! for many descriptors (D-128).

#![cfg(unix)]

use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use patter_pty::{PollFd, poll};

/// What is wrong: `poll` says it waits "until one of `fds` is ready or
/// `timeout` passes", but it rounds the timeout down to milliseconds
/// (`as_millis`), so a deadline under a millisecond away is not waited for
/// at all and a caller waiting for it spins (`Poller::wait` rounds up for
/// exactly this reason, and tests it: `waits_for_the_timeout`). Fails on
/// main: the wait returns at once.
#[test]
fn poll_waits_for_a_timeout_under_a_millisecond() {
    let (r, _w) = std::io::pipe().unwrap();
    for wait in [Duration::from_micros(300), Duration::from_micros(900), Duration::from_micros(1500)] {
        let mut fds = [PollFd::new(r.as_raw_fd(), true, false)];
        let t = Instant::now();
        assert_eq!(poll(&mut fds, Some(wait)).unwrap(), 0);
        assert!(t.elapsed() >= wait, "waited {:?} for {wait:?}", t.elapsed());
    }
}
