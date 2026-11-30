//! The threads besides the main one (`PLAN.md` 5.1): the PTY reader parses
//! into the shared terminal, a writer sends everything to the child (so a
//! child that stops reading never blocks the window), and a timer thread
//! wakes the main thread at deadlines.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use patter_platform::Waker;
use patter_vt::{ClipboardKind, Host, Terminal};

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
    raw: Waker,
    pending: AtomicBool,
    base: Instant,
    /// When the last frame started, in nanoseconds since `base`.
    last_frame: AtomicU64,
    interval: Duration,
    timers: std::sync::OnceLock<Timers>,
}

impl FrameWaker {
    /// Wraps the platform's waker; frames at most every `interval`.
    pub fn new(raw: Waker, interval: Duration) -> FrameWaker {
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
    pub fn raw(&self) -> Waker {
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
            _ => i.raw.wake(),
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
    tx: mpsc::Sender<Vec<u8>>,
}

impl Writer {
    /// Starts the writer thread.
    pub fn spawn(mut pty: patter_pty::PtyWriter) -> Writer {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::Builder::new()
            .name("patter-writer".into())
            .spawn(move || {
                for data in rx {
                    if pty.write_all(&data).is_err() {
                        break; // the child is gone; the reader reports it
                    }
                }
            })
            .expect("spawning the writer thread");
        Writer { tx }
    }

    /// Queues bytes for the child.
    pub fn send(&self, data: Vec<u8>) {
        if !data.is_empty() {
            let _ = self.tx.send(data);
        }
    }
}

/// Starts the reader thread: read, parse under the lock, flush replies, wake.
pub fn spawn_reader(mut pty: patter_pty::PtyReader, shared: Arc<SharedLock>, writer: Writer, waker: FrameWaker) {
    std::thread::Builder::new()
        .name("patter-reader".into())
        .spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = match pty.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break, // EIO: the child closed the terminal
                };
                let replies = {
                    let mut g = shared.lock_reader();
                    let Shared { term, host, .. } = &mut *g;
                    // 64 KiB parses in well under the 2 ms budget (PLAN.md 5.1).
                    term.advance(&buf[..n], host);
                    std::mem::take(&mut host.replies)
                };
                shared.parsed.fetch_add(n as u64, Ordering::Relaxed);
                writer.send(replies);
                waker.wake();
            }
            shared.lock_reader().eof = true;
            waker.wake();
        })
        .expect("spawning the reader thread");
}

/// Wakes the main thread at deadlines (blink, bell, synchronized-output
/// timeout). The main thread decides what is due; this only wakes it.
#[derive(Clone)]
pub struct Timers {
    inner: Arc<(Mutex<Vec<Instant>>, Condvar)>,
}

impl Timers {
    /// Starts the timer thread; it calls `waker` at each deadline.
    pub fn spawn(waker: Waker) -> Timers {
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
                        waker.wake();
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
            Waker::new(move || {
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
            Waker::new(move || {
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
        let t = Timers::spawn(Waker::new(move || {
            let _ = tx.send(Instant::now());
        }));
        let start = Instant::now();
        t.at(start + Duration::from_millis(60));
        t.at(start + Duration::from_millis(20));
        let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(first >= start + Duration::from_millis(20), "woke too early");
        let second = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(second >= start + Duration::from_millis(60));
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
