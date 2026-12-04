//! Review (2026-12-04, system calls): the process's I/O thread is started
//! on first use, in a `OnceLock<Option<Hub>>` (`io/hub.rs`, `hub()`). The
//! check runs in a process of its own (this binary again, under a low
//! descriptor limit): nothing else may have started the thread first.

#![cfg(unix)]

use std::sync::Arc;

use patter_pty::{Pty, PtyConfig, WinSize};
use patter_session::io::{HostState, Shared, SharedLock, start};
use patter_vt::{GridSize, TermOptions, Terminal};

fn shared() -> Arc<SharedLock> {
    let term = Terminal::new(GridSize::new(20, 5), TermOptions::default());
    Arc::new(SharedLock::new(Shared { term, host: HostState::default(), eof: false }))
}

fn child() -> Pty {
    Pty::spawn(&PtyConfig::command("sleep", ["30"], WinSize::new(20, 5))).unwrap()
}

/// Run by the test below with a soft limit of 128 descriptors: the first
/// terminal starts while none is free, the next once some are.
#[test]
fn hub_start_helper() {
    if std::env::var_os("PATTER_REVIEW_HUB_START").is_none() {
        return;
    }
    let first = child();
    // Use up every descriptor (the child is already running).
    let mut filler = Vec::new();
    while let Ok(f) = std::fs::File::open("/dev/null") {
        filler.push(f);
        assert!(filler.len() < 100_000, "the descriptor limit was not lowered");
    }
    let r = start(&first, shared(), || {});
    println!("FIRST {}", if r.is_ok() { "started" } else { "failed" });
    // The shortage is over.
    drop(filler);
    let later = child();
    match start(&later, shared(), || {}) {
        Ok(_) => println!("LATER started"),
        Err(e) => println!("LATER failed: {e}"),
    }
}

/// What is wrong: if the first terminal of the process cannot start the I/O
/// thread (no descriptor free for its pipe or its kqueue/epoll for a
/// moment, or no thread: EMFILE, EAGAIN), the failure is kept for good
/// (`get_or_init(|| ... .ok()?)` stores `None`), and every terminal started
/// later fails with "cannot start the I/O thread" though the shortage is
/// long over: in pitter, every new pane and window of every session until
/// the server is restarted; in patter, every new window. Fails on main.
#[test]
fn a_moment_without_descriptors_does_not_stop_every_later_terminal() {
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new("sh")
        .args(["-c", "ulimit -n 128 && exec \"$0\" \"$@\""])
        .arg(exe)
        .args(["--exact", "hub_start_helper", "--nocapture", "--test-threads=1"])
        .env("PATTER_REVIEW_HUB_START", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("FIRST failed"), "the first terminal had no descriptor to start with:\n{stdout}");
    assert!(stdout.contains("LATER started"), "{stdout}");
}
