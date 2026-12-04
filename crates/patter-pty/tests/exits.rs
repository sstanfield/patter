//! Children are watched for their exit by one thread for the whole process,
//! not one each (its own test binary: it counts the process's threads).

use std::io::Read;
use std::time::{Duration, Instant};

use patter_pty::{Pty, PtyConfig, WinSize};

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

#[test]
fn thirty_children_are_watched_by_one_thread() {
    // The watcher starts with the first child.
    let first = Pty::spawn(&PtyConfig::command("sleep", ["30"], WinSize::new(20, 5))).unwrap();
    let before = threads();
    let ptys: Vec<Pty> =
        (0..30).map(|_| Pty::spawn(&PtyConfig::command("sleep", ["30"], WinSize::new(20, 5))).unwrap()).collect();
    let after = threads();
    assert!(after < before + 5, "{before} threads, then {after} with thirty more children");
    drop(ptys);
    drop(first);
}

/// A child's exit still ends its reader while something it started keeps
/// the terminal open (the exit is heard by the shared watcher).
#[test]
fn an_exit_ends_the_reader_with_the_terminal_held_open() {
    let cfg = PtyConfig::command("sh", ["-c", "sleep 30 & echo started"], WinSize::new(20, 5));
    let pty = Pty::spawn(&cfg).unwrap();
    let mut r = pty.reader().unwrap();
    let start = Instant::now();
    let mut out = Vec::new();
    r.read_to_end(&mut out).unwrap();
    assert!(String::from_utf8_lossy(&out).contains("started"));
    assert!(start.elapsed() < Duration::from_secs(10), "ended after {:?}", start.elapsed());
}
