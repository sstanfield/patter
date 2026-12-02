//! The threads besides the main one (`PLAN.md` 5.1): the PTY reader queues
//! what the child writes and the parser parses it into the shared terminal,
//! a writer sends everything to the child (so a
//! child that stops reading never blocks the window), and a timer thread
//! wakes the main thread at deadlines.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use patter_vt::{ClipboardKind, Host, Terminal};

/// Wakes the thread that shows the terminal (patter's main thread, the
/// pitter server's loop), from any thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What `advance` reported, for the main thread.
#[derive(Default)]
pub struct HostState {
    /// Replies for the child (flushed by the reader after each parse).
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

/// The lock, with a flag that makes the reader step aside when the main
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

    fn lock_reader(&self) -> MutexGuard<'_, Shared> {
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
/// is deferred to the timer thread, and the reader keeps parsing meanwhile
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

/// Sends bytes to the child from a thread of its own, in order.
#[derive(Clone)]
pub struct Writer {
    /// What to write, and whether it is a reply.
    tx: mpsc::Sender<(Vec<u8>, bool)>,
    /// Bytes of replies queued and not yet written.
    replies: Arc<AtomicU64>,
}

/// Replies are dropped while this much of them is waiting for a child that
/// does not read its input (a flood of queries would otherwise fill
/// memory). Only replies count: a large paste on its way does not make the
/// program's queries go unanswered.
pub const REPLY_LIMIT: u64 = 1 << 20;

impl Writer {
    /// Starts the writer thread.
    pub fn spawn(mut out: impl Write + Send + 'static) -> Writer {
        let (tx, rx) = mpsc::channel::<(Vec<u8>, bool)>();
        let replies = Arc::new(AtomicU64::new(0));
        let q = replies.clone();
        std::thread::Builder::new()
            .name("patter-writer".into())
            .spawn(move || {
                for (data, reply) in rx {
                    let ok = out.write_all(&data).is_ok();
                    if reply {
                        q.fetch_sub(data.len() as u64, Ordering::AcqRel);
                    }
                    if !ok {
                        break; // the child is gone; the reader reports it
                    }
                }
            })
            .expect("spawning the writer thread");
        Writer { tx, replies }
    }

    /// Queues input for the child (keys, pastes: never dropped).
    pub fn send(&self, data: Vec<u8>) {
        if !data.is_empty() {
            // If the writer thread ended (the child is gone) the data is dropped.
            let _ = self.tx.send((data, false));
        }
    }

    /// Queues a reply to the child's queries (device reports, colors, the
    /// clipboard for OSC 52); dropped (returns false) while more than
    /// [`REPLY_LIMIT`] bytes of replies wait to be written.
    pub fn send_reply(&self, data: Vec<u8>) -> bool {
        if self.replies.load(Ordering::Acquire) > REPLY_LIMIT {
            return false;
        }
        if !data.is_empty() {
            self.replies.fetch_add(data.len() as u64, Ordering::AcqRel);
            // As in `send`; nothing drains the count then, which is harmless.
            let _ = self.tx.send((data, true));
        }
        true
    }
}

/// Bytes read from the PTY and not yet parsed, at most: past it the reader
/// stops reading and the child waits (flow control, so Ctrl+C still acts
/// soon: this much parses in a few milliseconds).
const READ_AHEAD: usize = 1 << 20;

/// Starts the reader: one thread reads the PTY into a bounded queue, a second
/// parses from it under the lock, flushes replies and wakes the main thread.
/// Two threads because a macOS terminal buffers about 1 KiB: a thread that
/// parsed between reads left the child waiting on a full buffer for every
/// kilobyte parsed (CJK text, at 130 MB/s in the core, came through at 75).
/// `wake` is called after each parse and at the end (a [`FrameWaker`]'s
/// `wake` in a window).
pub fn spawn_reader(
    pty: impl Read + Send + 'static,
    shared: Arc<SharedLock>,
    writer: Writer,
    wake: impl Fn() + Send + 'static,
) {
    let queue = Arc::new(ReadQueue::default());
    let q = queue.clone();
    std::thread::Builder::new()
        .name("patter-reader".into())
        .spawn(move || q.fill(pty))
        .expect("spawning the reader thread");
    std::thread::Builder::new()
        .name("patter-parser".into())
        .spawn(move || {
            // A panic in the core must not leave a window that silently stops
            // updating: it ends the session like the end of output does.
            let run = std::panic::AssertUnwindSafe(|| {
                let mut buf = Vec::with_capacity(64 * 1024);
                while queue.take(&mut buf, 64 * 1024) {
                    let replies = {
                        let mut g = shared.lock_reader();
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
            queue.close();
            shared.lock_reader().eof = true;
            wake();
        })
        .expect("spawning the parser thread");
}

/// The bytes between the reader and the parser thread.
#[derive(Default)]
struct ReadQueue {
    state: Mutex<QueueState>,
    /// Signalled when bytes arrive, space frees up, or either side ends.
    changed: Condvar,
}

#[derive(Default)]
struct QueueState {
    bytes: std::collections::VecDeque<u8>,
    /// The output ended (or the parser stopped).
    done: bool,
}

impl ReadQueue {
    /// The reader thread: reads until the end of output, waiting while the
    /// queue is full.
    fn fill(&self, mut pty: impl Read) {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = match pty.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break, // EIO: the child closed the terminal
            };
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            while st.bytes.len() >= READ_AHEAD && !st.done {
                st = self.changed.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if st.done {
                return; // the parser stopped
            }
            st.bytes.extend(&buf[..n]);
            self.changed.notify_all();
        }
        self.close();
    }

    /// The parser thread: waits for bytes and moves up to `max` of them into
    /// `out` (replacing what it held); false at the end of output.
    fn take(&self, out: &mut Vec<u8>, max: usize) -> bool {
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
        self.changed.notify_all();
        n > 0
    }

    /// Either side ends.
    fn close(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        self.changed.notify_all();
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

    /// Output in many small reads (a macOS terminal's 1 KiB) reaches the
    /// terminal whole and in order, and the end of output is reported.
    #[test]
    fn the_reader_queues_everything_in_order() {
        struct Chunks(std::vec::IntoIter<Vec<u8>>);
        impl Read for Chunks {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some(c) = self.0.next() else { return Ok(0) };
                buf[..c.len()].copy_from_slice(&c);
                Ok(c.len())
            }
        }
        let mut chunks = Vec::new();
        for i in 0..3000 {
            chunks.push(format!("\r\nline {i} 中文").into_bytes());
        }
        let term = Terminal::new(patter_vt::GridSize::new(40, 5), patter_vt::TermOptions::default());
        let shared = Arc::new(SharedLock::new(Shared { term, host: HostState::default(), eof: false }));
        let waker = FrameWaker::new(Arc::new(|| {}), Duration::ZERO);
        spawn_reader(Chunks(chunks.into_iter()), shared.clone(), Writer::spawn(std::io::sink()), move || waker.wake());
        let start = Instant::now();
        while !shared.lock_main().eof {
            assert!(start.elapsed() < Duration::from_secs(10), "no end of output");
            std::thread::sleep(Duration::from_millis(5));
        }
        let g = shared.lock_main();
        let n = g.term.line_count();
        assert_eq!(g.term.line(n - 1).unwrap().to_text().trim_end(), "line 2999 中文");
        assert_eq!(g.term.line(n - 2).unwrap().to_text().trim_end(), "line 2998 中文");
        assert_eq!(
            shared.parsed.load(Ordering::Relaxed),
            (0..3000).map(|i| format!("\r\nline {i} 中文").len() as u64).sum()
        );
    }

    /// The reader stops reading once `READ_AHEAD` bytes wait for the parser.
    #[test]
    fn the_read_ahead_is_bounded() {
        let q = Arc::new(ReadQueue::default());
        let q2 = q.clone();
        let filler = std::thread::spawn(move || q2.fill(std::io::repeat(b'x').take(4 * READ_AHEAD as u64)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(q.state.lock().unwrap().bytes.len() <= READ_AHEAD + 64 * 1024);
        let (mut buf, mut total) = (Vec::new(), 0);
        while q.take(&mut buf, 64 * 1024) {
            total += buf.len();
        }
        filler.join().unwrap();
        assert_eq!(total, 4 * READ_AHEAD);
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

    /// A large paste waiting to be written does not make the program's
    /// queries go unanswered (replies were dropped while more than the
    /// limit was queued in all, the user's input included).
    #[test]
    fn a_paste_on_its_way_does_not_drop_replies() {
        struct Stuck(mpsc::Receiver<()>);
        impl Write for Stuck {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                let _ = self.0.recv(); // until the test ends
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (_hold, rx) = mpsc::channel();
        let w = Writer::spawn(Stuck(rx));
        w.send(vec![b'p'; 2 * REPLY_LIMIT as usize]);
        assert!(w.send_reply(b"\x1b[?62;22c".to_vec()), "a reply behind a 2 MiB paste");
    }

    /// A child that does not read: replies stop queueing at the limit,
    /// input does not, and everything flows again once it reads.
    #[test]
    fn replies_are_bounded_while_the_child_does_not_read() {
        struct Gate(Arc<(Mutex<bool>, Condvar)>, Arc<Mutex<u64>>);
        impl Write for Gate {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                let (open, cv) = &*self.0;
                let mut o = open.lock().unwrap();
                while !*o {
                    o = cv.wait(o).unwrap();
                }
                *self.1.lock().unwrap() += b.len() as u64;
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let written = Arc::new(Mutex::new(0u64));
        let w = Writer::spawn(Gate(gate.clone(), written.clone()));
        let reply = vec![b'r'; 4096];
        let mut sent = 0u64;
        for _ in 0..10_000 {
            if w.send_reply(reply.clone()) {
                sent += 4096;
            }
        }
        assert!(sent <= REPLY_LIMIT + 2 * 4096, "queued {sent} bytes of replies");
        assert!(sent >= REPLY_LIMIT, "replies below the limit are kept");
        w.send(vec![b'k'; 10]);
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let deadline = Instant::now() + Duration::from_secs(5);
        while *written.lock().unwrap() < sent + 10 {
            assert!(Instant::now() < deadline, "not drained");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(w.send_reply(reply), "below the limit again");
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
