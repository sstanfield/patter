//! The process's I/O thread on Unix (D-128, D-130): every terminal's
//! reading and writing, waited on in one [`Poller`]. What it shares with a
//! terminal's parser thread and its [`Writer`](super::Writer) is the
//! terminal's [`Link`]; the queues and the parser live in `io.rs`, the
//! same on every system.

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use patter_pty::{PollFd, Poller, Pty, PtyPort, Ready};

use super::{Link, READ_TURN};

/// After the child exited, how long output still on its way is waited for
/// before the end of output (as `patter-pty`'s reader).
const EXIT_GRACE: Duration = Duration::from_millis(30);

/// The terminal for the I/O thread: made before the terminal's parser
/// thread starts, so a failure leaves nothing running.
pub(super) fn port(pty: &Pty) -> std::io::Result<PtyPort> {
    hub()?;
    pty.port()
}

/// Has the I/O thread serve a terminal.
pub(super) fn add(port: PtyPort, link: Arc<Link>) {
    if let Ok(hub) = hub() {
        hub.add(port, link);
    }
}

/// Wakes the I/O thread: it looks at the marked terminals.
pub(super) fn poke() {
    if let Ok(hub) = hub() {
        hub.poke();
    }
}

/// The process's I/O thread: reads and writes every terminal's PTY, waiting
/// on all of them in one `poll` (D-128; it was a reader and a writer thread
/// per terminal: pitter's fifty panes had a hundred).
struct Hub {
    /// Terminals to start serving.
    new: Mutex<Vec<(PtyPort, Arc<Link>)>>,
    /// Wakes the thread from its `poll`: one byte while `poked`.
    poke_w: std::io::PipeWriter,
    poked: AtomicBool,
}

impl Hub {
    /// Wakes the thread: it looks at the terminals marked and those added
    /// ([`Link::mark`]).
    fn poke(&self) {
        if !self.poked.swap(true, Ordering::AcqRel) {
            let _ = (&self.poke_w).write(&[0]);
        }
    }

    fn add(&self, port: PtyPort, link: Arc<Link>) {
        self.new.lock().unwrap_or_else(|e| e.into_inner()).push((port, link));
        self.poke();
    }
}

/// The I/O thread, started on first use. A start that fails (no
/// descriptor or thread to be had at that moment) is tried again by the
/// next terminal: it was kept, and every later terminal of the process
/// failed (in pitter every pane, until the server restarted).
fn hub() -> std::io::Result<&'static Hub> {
    static HUB: OnceLock<Hub> = OnceLock::new();
    static STARTING: Mutex<()> = Mutex::new(());
    if let Some(h) = HUB.get() {
        return Ok(h);
    }
    let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = HUB.get() {
        return Ok(h);
    }
    let fail = |e: std::io::Error| std::io::Error::other(format!("cannot start the I/O thread: {e}"));
    let (poke_r, poke_w) = std::io::pipe().map_err(fail)?;
    let mut poller = Poller::new().map_err(fail)?;
    poller.watch(poke_r.as_raw_fd(), POKED, true, false).map_err(fail)?;
    // The thread is told where the hub is once it is set: it is set only
    // when the thread runs.
    let (tx, rx) = std::sync::mpsc::sync_channel::<&'static Hub>(1);
    std::thread::Builder::new()
        .name("patter-io".into())
        .spawn(move || {
            if let Ok(hub) = rx.recv() {
                serve(hub, poke_r, poller);
            }
        })
        .map_err(fail)?;
    let hub = HUB.get_or_init(|| Hub { new: Mutex::new(Vec::new()), poke_w, poked: AtomicBool::new(false) });
    let _ = tx.send(hub);
    Ok(hub)
}

/// The token of the pipe that wakes the I/O thread; a terminal's are its
/// slot times four, plus 0 for the terminal, 1 for the `Pty` dropped, 2
/// for the child's exit.
const POKED: u64 = u64::MAX;

/// A terminal the I/O thread serves.
struct Served {
    port: PtyPort,
    link: Arc<Link>,
    fds: [RawFd; 3],
    /// It reads (the queue had room when last looked at).
    reading: bool,
    /// Since when no output came after the child exited.
    quiet_since: Option<Instant>,
    /// It has a turn after the next wait even if nothing is reported (it
    /// was marked, or is new).
    look: bool,
    /// What it waits for is worked out again before the next wait (it had
    /// its turn, or is marked).
    refresh: bool,
    /// What the last wait reported for it.
    seen: Seen,
}

/// What a wait reported for a terminal.
#[derive(Clone, Copy, Default)]
struct Seen {
    readable: bool,
    writable: bool,
    /// The `Pty` was dropped.
    dropped: bool,
    /// The child exited.
    exited: bool,
}

impl Seen {
    fn any(self) -> bool {
        self.readable || self.writable || self.dropped || self.exited
    }
}

impl Served {
    /// Watches what to wait for: the terminal (to read while the queue has
    /// room, to write while input waits; neither, not at all, or a hung-up
    /// terminal would be reported again and again while its queue is
    /// full), the `Pty` dropped, the child's exit (until seen: then it is
    /// readable for good).
    fn wait_for(&mut self, poller: &mut Poller, slot: usize) -> std::io::Result<()> {
        self.reading = self.link.queue.room();
        let writing = !self.link.out.lock().unwrap_or_else(|e| e.into_inner()).chunks.is_empty();
        let token = slot as u64 * 4;
        poller.watch(self.fds[0], token, self.reading, writing)?;
        poller.watch(self.fds[1], token + 1, true, false)?;
        poller.watch(self.fds[2], token + 2, self.quiet_since.is_none(), false)
    }

    /// No longer watched (before its descriptors close).
    fn forget(&self, poller: &mut Poller) {
        for fd in self.fds {
            poller.forget(fd);
        }
    }

    /// The child exited, nothing came since for the grace, and it reads
    /// (with a full queue a timeout past the grace would spin until the
    /// parser makes room, which marks it).
    fn grace_left(&self, now: Instant) -> Option<Duration> {
        let q = self.quiet_since.filter(|_| self.reading)?;
        Some((q + EXIT_GRACE).saturating_duration_since(now))
    }

    /// The end: the parser and the senders are told.
    fn end(&self) {
        self.link.queue.close();
        let mut out = self.link.out.lock().unwrap_or_else(|e| e.into_inner());
        out.closed = true;
        out.chunks.clear();
        out.direct = None;
    }
}

/// The I/O thread's loop. The terminals are watched in a [`Poller`],
/// registered once, so a wait costs what is ready rather than what is
/// served; only a terminal that had its turn or was marked has what it
/// waits for worked out again, and only one that was marked, reported or
/// is due has a turn. Fifty idle panes cost a flood in another nothing
/// (D-130: with `poll` over every terminal's three descriptors, and every
/// terminal looked at on every wake, they cost it a third of its speed).
fn serve(hub: &Hub, mut poke_r: std::io::PipeReader, mut poller: Poller) {
    let mut slots: Vec<Option<Served>> = Vec::new();
    let mut ready: Vec<Ready> = Vec::new();
    let mut buf = vec![0u8; READ_TURN];
    loop {
        for (port, link) in hub.new.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let fds = port.fds();
            let s = Served {
                port,
                link,
                fds,
                reading: false,
                quiet_since: None,
                look: true,
                refresh: true,
                seen: Seen::default(),
            };
            match slots.iter().position(Option::is_none) {
                Some(i) => slots[i] = Some(s),
                None => slots.push(Some(s)),
            }
        }
        let now = Instant::now();
        let mut timeout: Option<Duration> = None;
        for (slot, entry) in slots.iter_mut().enumerate() {
            let Some(s) = entry else { continue };
            // Cleared after the pipe was read (in the last round), so a
            // mark from then on is seen here or wakes the wait.
            // Read first: a swap writes, and most are not marked.
            if s.link.marked.load(Ordering::Acquire) && s.link.marked.swap(false, Ordering::AcqRel) {
                s.look = true;
                s.refresh = true;
            }
            if s.refresh {
                s.refresh = false;
                if s.wait_for(&mut poller, slot).is_err() {
                    // Not watched: it cannot be served (the end of output
                    // says so rather than a pane that never shows anything).
                    s.forget(&mut poller);
                    s.end();
                    *entry = None;
                    continue;
                }
            }
            if s.look {
                timeout = Some(Duration::ZERO);
            } else if let Some(left) = s.grace_left(now) {
                timeout = Some(timeout.map_or(left, |t| t.min(left)));
            }
        }
        if poller.wait(&mut ready, timeout).is_err() {
            // Out of resources: try again in a moment.
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        for r in &ready {
            if r.token == POKED {
                // Read, then cleared: a poke from then on writes a byte
                // that wakes the next wait. (Cleared first, a byte written
                // in between was read with the old one, and the flag stayed
                // set with nothing in the pipe: no poke woke the thread
                // again, and keys waited for the pane's next output.) The
                // marks are looked at after this, so what a poke announced
                // is seen.
                let _ = poke_r.read(&mut [0u8; 64]);
                hub.poked.store(false, Ordering::Release);
                continue;
            }
            let Some(Some(s)) = slots.get_mut((r.token / 4) as usize) else { continue };
            match r.token % 4 {
                0 => {
                    s.seen.readable |= r.readable;
                    s.seen.writable |= r.writable;
                }
                1 => s.seen.dropped = true,
                _ => s.seen.exited = true,
            }
        }
        let now = Instant::now();
        for entry in &mut slots {
            let Some(s) = entry else { continue };
            let seen = std::mem::take(&mut s.seen);
            let due = s.grace_left(now).is_some_and(|left| left.is_zero());
            if !(std::mem::take(&mut s.look) || seen.any() || due) {
                continue;
            }
            s.refresh = true;
            if turn(s, seen, &mut buf, now) {
                s.forget(&mut poller);
                s.end();
                *entry = None;
            }
        }
    }
}

/// One terminal's turn after a wait (`seen`: what it reported); true if
/// its output ended.
fn turn(s: &mut Served, seen: Seen, buf: &mut [u8], now: Instant) -> bool {
    #[cfg(test)]
    s.link.turns.fetch_add(1, Ordering::Relaxed);
    if seen.dropped || s.link.queue.is_done() {
        return true; // the Pty was dropped, or the parser stopped
    }
    if seen.exited && s.quiet_since.is_none() {
        s.quiet_since = Some(now);
    }
    if s.reading && seen.readable {
        let mut n = 0;
        let mut end = false;
        while n < buf.len() {
            match s.port.read(&mut buf[n..]) {
                Ok(0) => {
                    end = true;
                    break;
                }
                Ok(k) => {
                    n += k;
                    if !readable_now(s.fds[0]) {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    end = true;
                    break;
                }
            }
        }
        if n > 0 {
            s.link.queue.push(&buf[..n]);
            if s.quiet_since.is_some() {
                s.quiet_since = Some(now);
            }
        }
        if end {
            return true;
        }
    }
    if seen.writable {
        write_out(s);
    }
    // The child exited and nothing came for a moment: the end, even if
    // something it started keeps the terminal open (on Linux a background
    // job does; the window would never close).
    s.grace_left(now).is_some_and(|left| left.is_zero())
}

/// True if the terminal has more to read now. Asked after each read
/// rather than reading until it would block: a macOS terminal holds about
/// 1 KiB, and the moment this takes is about what the child needs to fill
/// it again, so a flood is read in runs of a dozen reads per wait. (Reading
/// on at once found it empty every time, and each kilobyte cost a wait in
/// `poll`: 130 MB/s instead of 190.)
fn readable_now(fd: RawFd) -> bool {
    let mut f = [PollFd::new(fd, true, false)];
    patter_pty::poll(&mut f, Some(Duration::ZERO)).is_ok_and(|n| n > 0) && f[0].readable()
}

/// Writes what is queued for the child until the terminal takes no more.
fn write_out(s: &mut Served) {
    let mut out = s.link.out.lock().unwrap_or_else(|e| e.into_inner());
    while let Some((data, reply)) = out.chunks.front() {
        let (len, reply) = (data.len(), *reply);
        match s.port.write(&data[out.at..]) {
            Ok(k) => {
                out.at += k;
                if out.at == len {
                    out.at = 0;
                    out.chunks.pop_front();
                    if reply {
                        s.link.replies.fetch_sub(len as u64, Ordering::AcqRel);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(_) => {
                // The child is gone; the end of output says so.
                out.chunks.clear();
                out.closed = true;
                out.direct = None;
                break;
            }
        }
    }
}
