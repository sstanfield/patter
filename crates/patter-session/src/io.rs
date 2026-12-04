//! The threads besides the main one (`PLAN.md` 5.1, D-128): the process's
//! I/O thread reads every terminal's output into a queue and writes what is
//! sent to it (so a child that stops reading never blocks the window), a
//! parser thread per terminal parses its output into the shared terminal,
//! and a timer thread wakes the main thread at deadlines.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use patter_pty::{PollFd, Poller, Pty, PtyPort, PtyWriter, Ready};
use patter_vt::{ClipboardKind, Host, Terminal};

/// Wakes the thread that shows the terminal (patter's main thread, the
/// pitter server's loop), from any thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What `advance` reported, for the main thread.
#[derive(Default)]
pub struct HostState {
    /// Replies for the child (flushed by the parser thread after each parse).
    pub replies: Vec<u8>,
    /// The title changed.
    pub title: Option<String>,
    /// BEL arrived.
    pub bell: bool,
    /// OSC 52 stores.
    pub clipboard: Vec<(ClipboardKind, Vec<u8>)>,
    /// OSC 52 queries (only with `osc52 = "copy-paste"`), answered by the
    /// main thread, which has the clipboard.
    pub clipboard_queries: Vec<ClipboardKind>,
    /// OSC 7.
    pub cwd: Option<String>,
    /// The text area in pixels (for `CSI 14 t`), set by the main thread.
    pub size_px: Option<(u32, u32)>,
}

impl Host for HostState {
    fn write_to_pty(&mut self, bytes: &[u8]) {
        self.replies.extend_from_slice(bytes);
    }

    fn bell(&mut self) {
        self.bell = true;
    }

    fn set_title(&mut self, title: &str) {
        self.title = Some(title.to_string());
    }

    fn set_cwd(&mut self, uri: &str) {
        self.cwd = Some(uri.to_string());
    }

    fn clipboard_store(&mut self, kind: ClipboardKind, data: &[u8]) {
        // Bounded: a flood of OSC 52 between two frames keeps the last few.
        if self.clipboard.len() >= 8 {
            self.clipboard.remove(0);
        }
        self.clipboard.push((kind, data.to_vec()));
    }

    fn clipboard_load(&mut self, kind: ClipboardKind) -> Option<Vec<u8>> {
        // Answered later from the main thread (`patter_vt::osc52_reply`).
        if self.clipboard_queries.len() < 4 {
            self.clipboard_queries.push(kind);
        }
        None
    }

    fn report_window_size_px(&mut self) -> Option<(u32, u32)> {
        self.size_px
    }
}

/// The terminal and what goes with it, behind one lock.
pub struct Shared {
    /// The terminal.
    pub term: Terminal,
    /// Host side effects since the main thread last looked.
    pub host: HostState,
    /// The child's output ended (it exited, or the PTY failed).
    pub eof: bool,
}

/// The lock, with a flag that makes the parser step aside when the main
/// thread wants to draw (std's mutex is not fair).
pub struct SharedLock {
    inner: Mutex<Shared>,
    main_waiting: AtomicBool,
    /// Bytes parsed, for `--stats`.
    pub parsed: AtomicU64,
}

impl SharedLock {
    /// Wraps the state.
    pub fn new(shared: Shared) -> SharedLock {
        SharedLock { inner: Mutex::new(shared), main_waiting: AtomicBool::new(false), parsed: AtomicU64::new(0) }
    }

    /// For the main thread.
    pub fn lock_main(&self) -> MutexGuard<'_, Shared> {
        self.main_waiting.store(true, Ordering::Relaxed);
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.main_waiting.store(false, Ordering::Relaxed);
        g
    }

    fn lock_parser(&self) -> MutexGuard<'_, Shared> {
        // Let a waiting main thread go first (bounded: it holds the lock briefly).
        let start = Instant::now();
        while self.main_waiting.load(Ordering::Relaxed) && start.elapsed() < Duration::from_millis(5) {
            std::thread::yield_now();
        }
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Wakes the main thread at most once per frame, and not sooner than one
/// frame interval after the last frame started: a wake that comes too soon
/// is deferred to the timer thread, and the parser keeps parsing meanwhile
/// (`PLAN.md` 5.2: at most one frame per display refresh, even where the
/// swap does not wait for vsync, e.g. an occluded window on macOS).
#[derive(Clone)]
pub struct FrameWaker {
    inner: Arc<WakerInner>,
}

struct WakerInner {
    raw: Wake,
    pending: AtomicBool,
    base: Instant,
    /// When the last frame started, in nanoseconds since `base`.
    last_frame: AtomicU64,
    interval: Duration,
    timers: std::sync::OnceLock<Timers>,
}

impl FrameWaker {
    /// Wraps the platform's waker; frames at most every `interval`.
    pub fn new(raw: Wake, interval: Duration) -> FrameWaker {
        let inner = WakerInner {
            raw,
            pending: AtomicBool::new(false),
            base: Instant::now(),
            last_frame: AtomicU64::new(0),
            interval,
            timers: std::sync::OnceLock::new(),
        };
        FrameWaker { inner: Arc::new(inner) }
    }

    /// The platform's waker, unpaced (for the timer thread).
    pub fn raw(&self) -> Wake {
        self.inner.raw.clone()
    }

    /// Where deferred wakes go (set once, after the timer thread starts).
    pub fn set_timers(&self, timers: Timers) {
        let _ = self.inner.timers.set(timers);
    }

    /// Asks for a frame (no-op if one is already pending).
    pub fn wake(&self) {
        let i = &self.inner;
        if i.pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let next = i.base + Duration::from_nanos(i.last_frame.load(Ordering::Acquire)) + i.interval;
        match i.timers.get() {
            Some(t) if Instant::now() < next => t.at(next),
            _ => (i.raw)(),
        }
    }

    /// Called by the main thread when it starts a frame.
    pub fn frame_started(&self) {
        let i = &self.inner;
        i.last_frame.store(i.base.elapsed().as_nanos() as u64, Ordering::Release);
        i.pending.store(false, Ordering::Release);
    }
}

/// Sends bytes to the child, in order: written at once while nothing waits
/// before them and the terminal takes them (a key goes straight to the
/// child, D-130), else queued for the process's I/O thread, which writes
/// them as the terminal takes them (so a child that stops reading never
/// blocks the window or the server). Never blocks. From [`start`].
#[derive(Clone)]
pub struct Writer {
    link: Arc<Link>,
}

/// Replies are dropped while this much of them is waiting for a child that
/// does not read its input (a flood of queries would otherwise fill
/// memory). Only replies count: a large paste on its way does not make the
/// program's queries go unanswered.
pub const REPLY_LIMIT: u64 = 1 << 20;

impl Writer {
    /// Queues input for the child (keys, pastes: never dropped while the
    /// terminal lives).
    pub fn send(&self, data: Vec<u8>) {
        self.queue(data, false);
    }

    /// Queues a reply to the child's queries (device reports, colors, the
    /// clipboard for OSC 52); dropped (returns false) while more than
    /// [`REPLY_LIMIT`] bytes of replies wait to be written.
    pub fn send_reply(&self, data: Vec<u8>) -> bool {
        if self.link.replies.load(Ordering::Acquire) > REPLY_LIMIT {
            return false;
        }
        self.queue(data, true);
        true
    }

    fn queue(&self, data: Vec<u8>, reply: bool) {
        if data.is_empty() {
            return;
        }
        {
            let mut out = self.link.out.lock().unwrap_or_else(|e| e.into_inner());
            if out.closed {
                return; // the terminal is gone
            }
            // Nothing before it: written now, from this thread, as much as
            // the terminal takes (the master never blocks: `Pty::port`).
            // Under the lock, so input from several threads stays in order.
            let mut written = 0;
            if out.chunks.is_empty()
                && let Some(w) = out.direct.as_mut()
            {
                while written < data.len() {
                    match w.write(&data[written..]) {
                        Ok(k) => written += k,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            // The child is gone; the end of output says so.
                            out.closed = true;
                            out.direct = None;
                            return;
                        }
                    }
                }
                if written == data.len() {
                    return;
                }
                out.at = written;
            }
            if reply {
                self.link.replies.fetch_add(data.len() as u64, Ordering::AcqRel);
            }
            out.chunks.push_back((data, reply));
        }
        self.link.mark();
    }
}

/// Bytes read from the PTY and not yet parsed, at most: past it the I/O
/// thread stops reading that terminal and the child waits (flow control,
/// so Ctrl+C still acts soon: this much parses in a few milliseconds).
const READ_AHEAD: usize = 1 << 20;

/// Read from one terminal at a time before the I/O thread turns to the
/// next (a child refilling the terminal as fast as it is read would
/// otherwise keep it there).
const READ_TURN: usize = 64 * 1024;

/// After the child exited, how long output still on its way is waited for
/// before the end of output (as `patter-pty`'s reader).
const EXIT_GRACE: Duration = Duration::from_millis(30);

/// Starts a terminal's I/O (D-128): the process's one I/O thread reads
/// `pty`'s output into a bounded queue and writes what the returned
/// [`Writer`] is given; a thread of the terminal's own parses the output
/// into `shared` under the lock, flushes replies and calls `wake` after
/// each parse and at the end (a [`FrameWaker`]'s `wake` in a window).
///
/// Parsing has a thread per terminal so that a flood in one pane never
/// holds up another, or the keys (and panes parse in parallel); reading
/// is apart from parsing because a macOS terminal buffers about 1 KiB: a
/// thread that parsed between reads left the child waiting on a full
/// buffer for every kilobyte parsed (CJK text, at 130 MB/s in the core,
/// came through at 75).
pub fn start(pty: &Pty, shared: Arc<SharedLock>, wake: impl Fn() + Send + 'static) -> std::io::Result<Writer> {
    let hub = hub()?;
    let port = pty.port()?;
    // Another handle for writing from the senders' threads; non-blocking
    // as the port made the terminal (said again, to be sure of it).
    let direct = pty.writer()?;
    direct.set_nonblocking(true)?;
    let link = Arc::new(Link::default());
    link.out.lock().unwrap_or_else(|e| e.into_inner()).direct = Some(direct);
    let writer = Writer { link: link.clone() };
    let (l, w) = (link.clone(), writer.clone());
    std::thread::Builder::new().name("patter-parser".into()).spawn(move || parse(&l, &shared, &w, wake))?;
    hub.add(port, link);
    Ok(writer)
}

/// The parser thread: parses what the I/O thread read until the end.
fn parse(link: &Link, shared: &SharedLock, writer: &Writer, wake: impl Fn()) {
    // A panic in the core must not leave a window that silently stops
    // updating: it ends the session like the end of output does.
    let run = std::panic::AssertUnwindSafe(|| {
        let mut buf = Vec::with_capacity(READ_TURN);
        while let Some(unstalled) = link.queue.take(&mut buf, READ_TURN) {
            if unstalled {
                link.mark();
            }
            let replies = {
                let mut g = shared.lock_parser();
                let Shared { term, host, .. } = &mut *g;
                // 64 KiB parses in well under the 2 ms budget (PLAN.md 5.1).
                term.advance(&buf, host);
                std::mem::take(&mut host.replies)
            };
            shared.parsed.fetch_add(buf.len() as u64, Ordering::Relaxed);
            writer.send_reply(replies);
            wake();
        }
    });
    if std::panic::catch_unwind(run).is_err() {
        eprintln!("patter: the terminal core failed; closing (please report the output above)");
    }
    link.queue.close();
    link.mark(); // the I/O thread stops serving the terminal
    shared.lock_parser().eof = true;
    wake();
}

/// What a terminal's threads share: the output read, the input to write.
#[derive(Default)]
struct Link {
    queue: ReadQueue,
    out: Mutex<Out>,
    /// Bytes of replies queued and not yet written.
    replies: AtomicU64,
    /// What the I/O thread waits for here may have changed (input queued,
    /// room in the queue, the parser ended): it looks at this terminal
    /// again. Only marked terminals and those `poll` reported are looked
    /// at on a wake (an idle pane costs nothing: D-130).
    marked: AtomicBool,
    /// The I/O thread's turns at this terminal (tests: it does not spin).
    #[cfg(test)]
    turns: AtomicU64,
}

#[derive(Default)]
struct Out {
    /// The terminal, to write what nothing waits before (the I/O thread's
    /// own handle reads); dropped at the end.
    direct: Option<PtyWriter>,
    /// What to write, and whether it is a reply.
    chunks: VecDeque<(Vec<u8>, bool)>,
    /// Bytes of the first chunk already written.
    at: usize,
    /// The terminal is gone: nothing more is queued.
    closed: bool,
}

impl Link {
    /// Has the I/O thread look at this terminal again.
    fn mark(&self) {
        self.marked.store(true, Ordering::Release);
        if let Ok(hub) = hub() {
            hub.poke();
        }
    }
}

/// The bytes between the I/O thread and the parser thread.
#[derive(Default)]
struct ReadQueue {
    state: Mutex<QueueState>,
    /// Signalled when bytes arrive or either side ends.
    changed: Condvar,
}

#[derive(Default)]
struct QueueState {
    bytes: VecDeque<u8>,
    /// The output ended (or the parser stopped).
    done: bool,
    /// The I/O thread stopped reading this terminal on a full queue: the
    /// parser wakes it once there is room.
    stalled: bool,
}

impl ReadQueue {
    /// The I/O thread: true if there is room for more (else it is marked
    /// stalled, to be woken), false also once either side ended.
    fn room(&self) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.done {
            return false;
        }
        st.stalled = st.bytes.len() >= READ_AHEAD;
        !st.stalled
    }

    /// The I/O thread: bytes read.
    fn push(&self, bytes: &[u8]) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.bytes.extend(bytes);
        self.changed.notify_all();
    }

    /// The parser thread: waits for bytes and moves up to `max` of them into
    /// `out` (replacing what it held); `None` at the end of output, else
    /// whether this made room in a queue the I/O thread stopped reading (it
    /// is to be told).
    fn take(&self, out: &mut Vec<u8>, max: usize) -> Option<bool> {
        out.clear();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.bytes.is_empty() && !st.done {
            st = self.changed.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        let n = st.bytes.len().min(max);
        let (front, back) = st.bytes.as_slices();
        let f = front.len().min(n);
        out.extend_from_slice(&front[..f]);
        out.extend_from_slice(&back[..n - f]);
        st.bytes.drain(..n);
        let unstall = st.stalled && st.bytes.len() < READ_AHEAD;
        if unstall {
            st.stalled = false;
        }
        (n > 0).then_some(unstall)
    }

    /// Either side ends.
    fn close(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        self.changed.notify_all();
    }

    fn is_done(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).done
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

/// The I/O thread, started on first use.
fn hub() -> std::io::Result<&'static Hub> {
    static HUB: OnceLock<Option<Hub>> = OnceLock::new();
    HUB.get_or_init(|| {
        let (poke_r, poke_w) = std::io::pipe().ok()?;
        let mut poller = Poller::new().ok()?;
        poller.watch(poke_r.as_raw_fd(), POKED, true, false).ok()?;
        std::thread::Builder::new()
            .name("patter-io".into())
            .spawn(move || serve(hub().expect("set before its thread runs"), poke_r, poller))
            .ok()?;
        Some(Hub { new: Mutex::new(Vec::new()), poke_w, poked: AtomicBool::new(false) })
    })
    .as_ref()
    .ok_or_else(|| std::io::Error::other("cannot start the I/O thread"))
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

/// Wakes the main thread at deadlines (blink, bell, synchronized-output
/// timeout). The main thread decides what is due; this only wakes it.
#[derive(Clone)]
pub struct Timers {
    inner: Arc<(Mutex<Vec<Instant>>, Condvar)>,
}

impl Timers {
    /// Starts the timer thread; it calls `waker` at each deadline.
    pub fn spawn(waker: Wake) -> Timers {
        let t = Timers { inner: Arc::new((Mutex::new(Vec::new()), Condvar::new())) };
        let inner = t.inner.clone();
        std::thread::Builder::new()
            .name("patter-timers".into())
            .spawn(move || {
                let (lock, cv) = &*inner;
                let mut due = lock.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    let now = Instant::now();
                    let before = due.len();
                    due.retain(|t| *t > now);
                    if due.len() != before {
                        waker();
                    }
                    due = match due.iter().min().copied() {
                        Some(next) => cv.wait_timeout(due, next - now).unwrap_or_else(|e| e.into_inner()).0,
                        None => cv.wait(due).unwrap_or_else(|e| e.into_inner()),
                    };
                }
            })
            .expect("spawning the timer thread");
        t
    }

    /// Wakes the main thread at `at`.
    pub fn at(&self, at: Instant) {
        let (lock, cv) = &*self.inner;
        let mut due = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !due.contains(&at) {
            due.push(at);
            cv.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    #[test]
    fn frame_waker_coalesces() {
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let w = FrameWaker::new(
            Arc::new(move || {
                n2.fetch_add(1, Ordering::SeqCst);
            }),
            Duration::ZERO,
        );
        w.wake();
        w.wake();
        assert_eq!(n.load(Ordering::SeqCst), 1);
        w.frame_started();
        w.wake();
        assert_eq!(n.load(Ordering::SeqCst), 2);
    }

    /// A wake right after a frame waits for the interval (through the timer
    /// thread); a later one is immediate.
    #[test]
    fn frame_waker_paces() {
        let (tx, rx) = mpsc::channel();
        let w = FrameWaker::new(
            Arc::new(move || {
                let _ = tx.send(Instant::now());
            }),
            Duration::from_millis(50),
        );
        w.set_timers(Timers::spawn(w.raw()));
        w.frame_started();
        let asked = Instant::now();
        w.wake();
        let woke = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(woke >= asked + Duration::from_millis(45), "deferred: {:?}", woke - asked);
        w.frame_started();
        std::thread::sleep(Duration::from_millis(60));
        let asked = Instant::now();
        w.wake();
        let woke = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(woke - asked < Duration::from_millis(40), "immediate: {:?}", woke - asked);
    }

    #[test]
    fn timers_wake_at_deadlines() {
        let (tx, rx) = mpsc::channel();
        let t = Timers::spawn(Arc::new(move || {
            let _ = tx.send(Instant::now());
        }));
        let start = Instant::now();
        t.at(start + Duration::from_millis(60));
        t.at(start + Duration::from_millis(20));
        let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(first >= start + Duration::from_millis(20), "woke too early");
        // On a slow machine the thread may first run after both deadlines:
        // one wake then covers both (CI's macOS runner did this).
        if first < start + Duration::from_millis(60) {
            let second = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(second >= start + Duration::from_millis(60));
        }
        // A deadline added while the thread waits is still met.
        let later = Instant::now() + Duration::from_millis(30);
        t.at(later);
        let third = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(third >= later, "woke too early");
    }

    /// A terminal on `sh -c script`, its output parsed; its writer.
    fn run(script: &str, cols: u16, rows: u16) -> (patter_pty::Pty, Arc<SharedLock>, Writer) {
        let cfg = patter_pty::PtyConfig::command("sh", ["-c", script], patter_pty::WinSize::new(cols, rows));
        let pty = patter_pty::Pty::spawn(&cfg).unwrap();
        let term = Terminal::new(patter_vt::GridSize::new(cols, rows), patter_vt::TermOptions::default());
        let shared = Arc::new(SharedLock::new(Shared { term, host: HostState::default(), eof: false }));
        let w = start(&pty, shared.clone(), || {}).unwrap();
        (pty, shared, w)
    }

    /// Waits for the child's `ready` (its terminal is raw: input from now
    /// on is not cut at a line's limit).
    fn ready(shared: &SharedLock) {
        until("ready", || shared.lock_main().term.screen().rows().any(|r| r.to_text().contains("ready")));
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Output reaches the terminal whole and in order (a macOS terminal
    /// hands it over a kilobyte at a time), and the end of output is
    /// reported.
    #[test]
    fn the_output_reaches_the_terminal_in_order() {
        let (_pty, shared, _w) =
            run("i=0; while [ $i -lt 3000 ]; do printf '\\r\\nline %d 中文' $i; i=$((i+1)); done", 40, 5);
        until("the end of output", || shared.lock_main().eof);
        let g = shared.lock_main();
        let n = g.term.line_count();
        assert_eq!(g.term.line(n - 1).unwrap().to_text().trim_end(), "line 2999 中文");
        assert_eq!(g.term.line(n - 2).unwrap().to_text().trim_end(), "line 2998 中文");
        let bytes: u64 = (0..3000).map(|i| format!("\r\nline {i} 中文").len() as u64).sum();
        // The terminal sends `\r\n` as it was written (no ONLCR doubling of a `\n` after `\r`).
        assert!(shared.parsed.load(Ordering::Relaxed) >= bytes);
    }

    /// The I/O thread stops reading a terminal once `READ_AHEAD` bytes wait
    /// for its parser, and reads on once the parser takes them.
    #[test]
    fn the_read_ahead_is_bounded() {
        let (_pty, shared, w) = run("stty raw -echo; head -c 8000000 /dev/zero | tr '\\000' x; sleep 1", 80, 24);
        let held = shared.lock_main(); // the parser waits for the lock
        std::thread::sleep(Duration::from_millis(500));
        let queued = w.link.queue.state.lock().unwrap().bytes.len();
        assert!(queued >= READ_AHEAD / 2, "only {queued} bytes read ahead");
        assert!(queued <= READ_AHEAD + READ_TURN, "{queued} bytes read ahead");
        drop(held);
        until("every byte parsed", || shared.parsed.load(Ordering::Relaxed) >= 8_000_000);
    }

    /// A child that exited with its output waiting in a full queue does not
    /// make the I/O thread spin while the parser is held up (the grace
    /// after the exit once gave `poll` no timeout to wait for).
    #[test]
    fn a_full_queue_after_the_exit_is_waited_on() {
        // `abc` the parser takes before it waits for the lock, then exactly
        // the read-ahead: the queue is full, nothing waits in the terminal
        // (on macOS a child cannot exit before), and the child exits.
        let (_pty, shared, w) =
            run("echo ready; sleep 0.3; printf abc; sleep 0.3; head -c 1048576 /dev/zero | tr '\\000' x", 80, 24);
        ready(&shared);
        let held = shared.lock_main();
        std::thread::sleep(Duration::from_millis(1000)); // the child exits meanwhile
        let before = w.link.turns.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(300));
        let turns = w.link.turns.load(Ordering::Relaxed) - before;
        assert!(turns < 100, "{turns} turns with the parser held up");
        drop(held);
        until("the end of output", || shared.lock_main().eof);
        assert!(shared.parsed.load(Ordering::Relaxed) >= 1_048_576);
    }

    /// Input is written as the child reads it: more than the terminal holds,
    /// in order.
    #[test]
    fn input_reaches_the_child_in_order() {
        let (_pty, shared, w) = run("stty raw -echo; echo ready; head -c 300000 | tail -c 20", 40, 5);
        ready(&shared);
        let mut input = vec![b'a'; 299_990];
        input.extend_from_slice(b"0123456789");
        for piece in input.chunks(7000) {
            w.send(piece.to_vec());
        }
        until("the end of output", || shared.lock_main().eof);
        let g = shared.lock_main();
        let text: Vec<String> = g.term.screen().rows().map(|r| r.to_text()).collect();
        assert!(text.iter().any(|t| t.contains("aaaaaaaaaa0123456789")), "{text:?}");
    }

    /// A key with nothing queued before it is written by the thread that
    /// sends it, not handed to the I/O thread (D-130): nothing is left
    /// queued, and the child gets it.
    #[test]
    fn a_key_is_written_at_once() {
        let (_pty, shared, w) = run("stty raw -echo; echo ready; head -c 3 | od -An -c", 40, 5);
        ready(&shared);
        for key in [b"x", b"y", b"z"] {
            w.send(key.to_vec());
            assert!(w.link.out.lock().unwrap().chunks.is_empty(), "queued for the I/O thread");
        }
        until("the keys", || shared.lock_main().term.screen().rows().any(|r| r.to_text().contains("x   y   z")));
    }

    /// Terminals with nothing to do are not looked at while another floods
    /// (D-130): each wake of the I/O thread used to look at every terminal.
    #[test]
    fn idle_terminals_are_left_alone() {
        let idle: Vec<_> = (0..8).map(|_| run("echo ready; sleep 30", 20, 3)).collect();
        for (_, shared, _) in &idle {
            ready(shared);
        }
        std::thread::sleep(Duration::from_millis(100));
        let before: Vec<u64> = idle.iter().map(|(_, _, w)| w.link.turns.load(Ordering::Relaxed)).collect();
        let (_pty, shared, _w) = run("i=0; while [ $i -lt 2000 ]; do echo line $i; i=$((i+1)); done", 40, 5);
        until("the end of output", || shared.lock_main().eof);
        for (k, (_, _, w)) in idle.iter().enumerate() {
            let turns = w.link.turns.load(Ordering::Relaxed) - before[k];
            assert!(turns == 0, "an idle terminal had {turns} turns during the flood");
        }
    }

    /// Input sent from several threads at once is all written, to a child
    /// that prints nothing (so only a poke wakes the I/O thread). A poke
    /// lost in a race once left it waiting with keys queued.
    #[test]
    fn input_from_many_threads_is_all_written() {
        let (_pty, shared, w) = run("stty raw -echo; echo ready; exec cat > /dev/null", 40, 5);
        ready(&shared);
        let senders: Vec<_> = (0..4)
            .map(|_| {
                let w = w.clone();
                std::thread::spawn(move || {
                    for _ in 0..20_000 {
                        w.send(vec![b'k']);
                    }
                })
            })
            .collect();
        for s in senders {
            s.join().unwrap();
        }
        until("the input written", || w.link.out.lock().unwrap().chunks.is_empty());
    }

    /// A large paste waiting to be written does not make the program's
    /// queries go unanswered (replies were dropped while more than the
    /// limit was queued in all, the user's input included).
    #[test]
    fn a_paste_on_its_way_does_not_drop_replies() {
        let (_pty, _shared, w) = run("stty raw -echo; echo ready; sleep 30", 40, 5);
        ready(&_shared);
        w.send(vec![b'p'; 2 * REPLY_LIMIT as usize]);
        assert!(w.send_reply(b"\x1b[?62;22c".to_vec()), "a reply behind a 2 MiB paste");
    }

    /// A child that does not read: replies stop queueing at the limit,
    /// input does not, and everything flows again once it reads.
    #[test]
    fn replies_are_bounded_while_the_child_does_not_read() {
        let (_pty, _shared, w) = run("stty raw -echo; echo ready; sleep 2; cat > /dev/null", 40, 5);
        ready(&_shared);
        let reply = vec![b'r'; 4096];
        let mut sent = 0u64;
        for _ in 0..10_000 {
            if w.send_reply(reply.clone()) {
                sent += 4096;
            }
        }
        // What waits in the queue is bounded; the terminal's own buffer took
        // some before the child stopped reading (16 KiB on Linux).
        let waiting = w.link.replies.load(Ordering::Acquire);
        assert!(waiting <= REPLY_LIMIT + 4096, "{waiting} bytes of replies waiting");
        assert!(sent <= REPLY_LIMIT + 256 * 1024, "sent {sent} bytes of replies");
        assert!(sent >= REPLY_LIMIT / 2, "replies below the limit are kept");
        w.send(vec![b'k'; 10]);
        until("the replies written", || w.link.replies.load(Ordering::Acquire) == 0);
        until("the input written", || w.link.out.lock().unwrap().chunks.is_empty());
        assert!(w.send_reply(reply), "below the limit again");
    }

    /// The end of output comes when the child exits even if something it
    /// started keeps the terminal open, and input for it is then dropped.
    #[test]
    fn the_child_exiting_ends_the_output() {
        let (_pty, shared, w) = run("sleep 30 & echo started", 40, 5);
        until("the end of output", || shared.lock_main().eof);
        assert!(shared.lock_main().term.screen().row(0).to_text().contains("started"));
        until("the terminal let go", || w.link.out.lock().unwrap().closed);
        w.send(b"ignored".to_vec());
        assert!(w.link.out.lock().unwrap().chunks.is_empty());
    }

    #[test]
    fn host_state_collects() {
        let mut h = HostState::default();
        let mut t = Terminal::new(patter_vt::GridSize::new(10, 2), Default::default());
        t.advance(b"\x1b]2;hello\x07\x07\x1b[c", &mut h);
        assert_eq!(h.title.as_deref(), Some("hello"));
        assert!(h.bell);
        assert!(!h.replies.is_empty(), "DA reply queued");
    }
}
