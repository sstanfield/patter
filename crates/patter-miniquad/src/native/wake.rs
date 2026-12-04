//! Waking the event loop from any thread (patter's: tf-updates.md M-1 and
//! M-9; not in upstream miniquad).
//!
//! With `conf.platform.blocking_event_loop` the X11 and Wayland loops wait
//! for the window system when there is nothing to do. Upstream waited in
//! `XNextEvent` or in a `poll` of the display alone, so a
//! `window::schedule_update()` from another thread was noticed at the next
//! key or pointer event and no sooner. Here the loops wait on the display
//! and on a pipe; anything that wants the loop to turn writes a byte to it.
//!
//! Nothing here takes a lock: `schedule_update` used to take the display's
//! lock and send on a channel under it, while the loops read that lock with
//! `try_lock().unwrap()`, which panicked when the two met.

use std::os::raw::c_int;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// The pipe's ends; -1 until [`init`], and for good if no pipe can be made.
static READ: AtomicI32 = AtomicI32::new(-1);
static WRITE: AtomicI32 = AtomicI32::new(-1);
/// An update (a frame) was asked for and the loop has not taken it yet.
static UPDATE: AtomicBool = AtomicBool::new(false);

/// How long a wait lasts when there is no pipe to wake it (a frame at 60 Hz):
/// the loop then polls, as it did before it could block.
const NO_PIPE_MS: c_int = 16;

/// Makes the pipe, once; later calls do nothing. Called by the event loops
/// before they first wait.
pub(crate) fn init() {
    if READ.load(Ordering::Acquire) >= 0 {
        return;
    }
    let mut fds: [c_int; 2] = [-1, -1];
    // SAFETY: `fds` is the two-element array pipe2 writes the descriptors to.
    let made = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } == 0;
    if !made {
        return;
    }
    // The write end first: a wake that finds no read end yet loses nothing,
    // the flag it set is seen by `take_update` before the first wait.
    WRITE.store(fds[1], Ordering::Release);
    READ.store(fds[0], Ordering::Release);
}

/// Makes a waiting loop turn once (to look at its requests), without asking
/// for a frame. From any thread; never blocks.
pub(crate) fn nudge() {
    let fd = WRITE.load(Ordering::Acquire);
    if fd < 0 {
        return;
    }
    let byte = 1u8;
    // SAFETY: one byte is written from a live local; `fd` is the pipe's
    // write end, which is never closed. It does not block (O_NONBLOCK): a
    // full pipe means the loop has wakes enough waiting, and the error is
    // what is wanted then.
    unsafe {
        libc::write(fd, (&byte as *const u8).cast(), 1);
    }
}

/// Asks the loop for an update and a draw, and wakes it if it waits. From
/// any thread, also before the window exists (the first frame is drawn
/// anyway) and after it is gone (nothing happens).
pub(crate) fn request_update() {
    // One byte for any number of requests the loop has not taken yet.
    if !UPDATE.swap(true, Ordering::AcqRel) {
        nudge();
    }
}

/// Empties the pipe. The loop calls it first in every turn, before it
/// looks at anything a wake stands for (the quit flags, the requests, the
/// update flag): a wake that comes after leaves its byte behind and the
/// turn's wait returns at once. (Emptied later in the turn, it took the
/// byte of a request sent after the requests were looked at, and the loop
/// slept on it: the review of 2026-12-04.)
pub(crate) fn drain() {
    let fd = READ.load(Ordering::Acquire);
    if fd >= 0 {
        let mut buf = [0u8; 64];
        // SAFETY: reads into a live local buffer of the length given; the
        // descriptor is the pipe's read end, non-blocking, never closed.
        while unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } == buf.len() as isize {}
    }
}

/// True if an update was asked for since the last call (the pipe emptied
/// by [`drain`] before, in the same turn).
pub(crate) fn take_update() -> bool {
    UPDATE.swap(false, Ordering::AcqRel)
}

/// The pipe's read end for a loop that polls several descriptors itself
/// (Wayland), with the timeout to use for "wait until something happens":
/// forever with a pipe, a frame without one.
pub(crate) fn pollfd() -> (libc::pollfd, c_int) {
    let fd = READ.load(Ordering::Acquire);
    // poll ignores a negative descriptor.
    (libc::pollfd { fd, events: libc::POLLIN, revents: 0 }, if fd >= 0 { -1 } else { NO_PIPE_MS })
}

/// Waits until `fd` (the window system's connection) can be read or the
/// loop is woken. Returns on a signal too: the caller's loop comes round
/// again and finds nothing to do.
pub(crate) fn wait(fd: c_int) {
    let (wake, timeout) = pollfd();
    let mut fds = [libc::pollfd { fd, events: libc::POLLIN, revents: 0 }, wake];
    // SAFETY: `fds` is a live array of the two entries its length says.
    unsafe {
        libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts of the wake that need no window. One test: the pipe and
    /// the flag are the process's.
    #[test]
    fn a_request_is_taken_once_and_ends_a_wait() {
        // Before the pipe exists (the window is not open yet) a request is
        // kept, and nothing panics for want of a display: upstream's
        // `schedule_update` took the display's lock, which was not there.
        crate::window::schedule_update();
        assert!(take_update());
        assert!(!take_update());

        init();
        init(); // once only
        let (p, timeout) = pollfd();
        assert!(p.fd >= 0, "a pipe");
        assert_eq!(timeout, -1, "with a pipe a wait has no timeout");

        // A wait with nothing asked would last for ever: a thread asks.
        let t = std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            for _ in 0..1000 {
                crate::window::schedule_update();
            }
        });
        let before = std::time::Instant::now();
        wait(-1);
        assert!(before.elapsed() >= std::time::Duration::from_millis(40), "it waited: {:?}", before.elapsed());
        t.join().unwrap();
        // A thousand requests are one update, and their bytes are gone
        // with the turn's drain: the next wait would block again (asked
        // with no wait).
        drain();
        assert!(take_update());
        assert!(!take_update());
        let (mut p, _) = pollfd();
        // SAFETY: one live pollfd, length one, no waiting.
        let ready = unsafe { libc::poll(&mut p, 1, 0) };
        assert_eq!(ready, 0, "the pipe is empty after the update was taken");

        // A nudge ends a wait and asks for no frame.
        nudge();
        wait(-1);
        drain();
        assert!(!take_update());
    }
}
