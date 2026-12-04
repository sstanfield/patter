//! A terminal costs one thread of its own, its parser: the reading,
//! writing and exit watching of every terminal share the process's I/O and
//! exit threads (D-128). Its own test binary: it counts the process's
//! threads.

use std::sync::Arc;

use patter_pty::{Pty, PtyConfig, WinSize};
use patter_session::io::{HostState, Shared, SharedLock, start};
use patter_vt::{GridSize, TermOptions, Terminal};

/// The process's threads now.
fn threads() -> usize {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/self/status").unwrap();
        s.lines().find_map(|l| l.strip_prefix("Threads:")).unwrap().trim().parse().unwrap()
    }
    #[cfg(not(target_os = "linux"))]
    {
        // `ps -M` lists one line per thread after a header.
        let out =
            std::process::Command::new("ps").args(["-M", "-p", &std::process::id().to_string()]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).lines().count() - 1
    }
}

fn terminal() -> (Pty, Arc<SharedLock>) {
    let pty = Pty::spawn(&PtyConfig::command("sleep", ["30"], WinSize::new(20, 5))).unwrap();
    let term = Terminal::new(GridSize::new(20, 5), TermOptions::default());
    let shared = Arc::new(SharedLock::new(Shared { term, host: HostState::default(), eof: false }));
    start(&pty, shared.clone(), || {}).unwrap();
    (pty, shared)
}

#[test]
fn a_terminal_costs_one_thread() {
    // The shared threads start with the first terminal.
    let first = terminal();
    let before = threads();
    let more: Vec<_> = (0..20).map(|_| terminal()).collect();
    let after = threads();
    assert!(after <= before + 20 + 2, "{before} threads, then {after} with twenty more terminals");
    drop(more);
    drop(first);
}
