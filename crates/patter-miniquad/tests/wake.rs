//! A window whose event loop waits (`blocking_event_loop`) is woken from
//! another thread, and is idle in between (patter's M-1 and M-9; upstream
//! noticed `schedule_update` from another thread only at the next key or
//! pointer event, and could panic when the two threads met on the
//! display's lock).
//!
//! One test in this file: a process opens one miniquad window. It needs
//! an X server and skips without `DISPLAY`; CI runs it under Xvfb
//! (`xvfb-run -a cargo test -p patter-miniquad --test wake`).
#![cfg(target_os = "linux")]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler};

static DRAWS: AtomicUsize = AtomicUsize::new(0);
static DONE: AtomicBool = AtomicBool::new(false);
/// Draws counted by the other thread: while idle, and for its wakes.
static IDLE: AtomicUsize = AtomicUsize::new(usize::MAX);
static WOKEN: AtomicUsize = AtomicUsize::new(0);

const WAKES: usize = 5;

struct Counter;

impl EventHandler for Counter {
    fn update(&mut self) {}
    fn draw(&mut self) {
        DRAWS.fetch_add(1, Ordering::SeqCst);
    }
}

/// Waits until `DRAWS` has not changed for `quiet`, at most `limit`.
fn settle(quiet: Duration, limit: Duration) -> usize {
    let end = Instant::now() + limit;
    let (mut last, mut since) = (DRAWS.load(Ordering::SeqCst), Instant::now());
    while Instant::now() < end && since.elapsed() < quiet {
        std::thread::sleep(Duration::from_millis(10));
        let now = DRAWS.load(Ordering::SeqCst);
        if now != last {
            (last, since) = (now, Instant::now());
        }
    }
    last
}

#[test]
fn another_thread_wakes_a_waiting_loop_and_idle_draws_nothing() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let controller = std::thread::spawn(|| {
        // The window opens and draws its first frames (mapping, exposure).
        let start = Instant::now();
        while DRAWS.load(Ordering::SeqCst) == 0 && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let before = settle(Duration::from_millis(500), Duration::from_secs(10));
        // Idle: a second with no event and no wake draws nothing.
        std::thread::sleep(Duration::from_secs(1));
        let idle = DRAWS.load(Ordering::SeqCst);
        IDLE.store(idle - before, Ordering::SeqCst);
        // Each wake from this thread is a frame, with no event to help it.
        for _ in 0..WAKES {
            let had = DRAWS.load(Ordering::SeqCst);
            window::schedule_update();
            let end = Instant::now() + Duration::from_secs(2);
            while DRAWS.load(Ordering::SeqCst) == had && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        WOKEN.store(DRAWS.load(Ordering::SeqCst) - idle, Ordering::SeqCst);
        // Wakes in a burst from several threads while the loop runs: they
        // must not panic it (they met its `try_lock` before).
        let burst: Vec<_> =
            (0..4).map(|_| std::thread::spawn(|| (0..2000).for_each(|_| window::schedule_update()))).collect();
        burst.into_iter().for_each(|t| t.join().unwrap());
        // And the loop, waiting again, sees a quit ordered from here.
        settle(Duration::from_millis(300), Duration::from_secs(5));
        DONE.store(true, Ordering::SeqCst);
        window::order_quit();
    });
    let conf = Conf {
        window_title: String::from("patter-miniquad wake test"),
        window_width: 200,
        window_height: 100,
        platform: Platform {
            blocking_event_loop: true,
            linux_backend: LinuxBackend::X11Only,
            swap_interval: Some(0),
            ..Default::default()
        },
        ..Default::default()
    };
    // Returns when the loop ends: the quit ordered by the other thread.
    miniquad::start(conf, || Box::new(Counter));
    controller.join().unwrap();
    assert!(DONE.load(Ordering::SeqCst), "the loop ended because it was told to");
    assert_eq!(IDLE.load(Ordering::SeqCst), 0, "frames drawn in an idle second");
    let woken = WOKEN.load(Ordering::SeqCst);
    assert!(woken >= WAKES, "{} frames for {} wakes from another thread", woken, WAKES);
}
