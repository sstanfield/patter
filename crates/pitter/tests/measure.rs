//! Measurements for P7 (the multiplexer plan's section 13): throughput,
//! the delay of a typed key, and what the server holds per pane (memory,
//! threads, CPU while idle), for pitter, tmux and no multiplexer at all,
//! each on a pty read by a `patter-vt` terminal. Not tests: run them in
//! release, one at a time,
//!
//! ```sh
//! cargo test --release -p pitter --test measure -- --ignored --nocapture --test-threads 1
//! ```
//!
//! Results: "P7 measurements" in `design/decisions.md`.

mod common;

use std::process::Command;
use std::time::{Duration, Instant};

use common::*;

const SIZE: (u16, u16) = (120, 40);
const SH: &str = "shell = \"/bin/sh\"\n";

fn env() -> Vec<(&'static str, &'static str)> {
    vec![("PS1", "$ "), ("ENV", ""), ("SHELL", "/bin/sh"), ("TERM", "xterm-256color")]
}

/// What is measured: a shell at its prompt in one of three set-ups.
enum Under {
    Nothing,
    Pitter(Server),
    Tmux(String),
}

impl Under {
    fn name(&self) -> &'static str {
        match self {
            Under::Nothing => "direct",
            Under::Pitter(_) => "pitter",
            Under::Tmux(_) => "tmux",
        }
    }

    fn all(tag: &str) -> Vec<Under> {
        let mut v = vec![Under::Nothing, Under::Pitter(Server::with_config(tag, SH))];
        if installed("tmux") {
            v.push(Under::Tmux(format!("pitter-measure-{}-{tag}", std::process::id())));
        }
        v
    }

    fn start(&self) -> Tty {
        let mut t = match self {
            Under::Nothing => Tty::run("/bin/sh", &[], SIZE, &env()),
            Under::Pitter(srv) => {
                let config = srv.config.to_str().unwrap();
                Tty::run(PITTER, &["-S", srv.s(), "-f", config, "new"], SIZE, &env())
            }
            Under::Tmux(name) => Tty::run("tmux", &["-L", name, "-f", "/dev/null", "new-session"], SIZE, &env()),
        };
        t.wait_for("$");
        t.settle(Duration::from_millis(300));
        t
    }

    /// The server's process id.
    fn server_pid(&self) -> Option<u32> {
        let o = match self {
            Under::Nothing => return None,
            Under::Pitter(srv) => Command::new("pgrep").args(["-f", &format!("{} .*__server", srv.s())]).output(),
            Under::Tmux(name) => Command::new("tmux").args(["-L", name, "display", "-p", "#{pid}"]).output(),
        };
        String::from_utf8_lossy(&o.ok()?.stdout).lines().find_map(|l| l.trim().parse().ok())
    }

    /// `n` more windows, each with a shell.
    fn windows(&self, n: usize) {
        for _ in 0..n {
            match self {
                Under::Nothing => {}
                Under::Pitter(srv) => assert!(srv.cmd(&["new-window", "-t", "0"]).0),
                Under::Tmux(name) => {
                    let ok = Command::new("tmux").args(["-L", name, "new-window", "-d"]).envs(env()).status();
                    assert!(ok.is_ok_and(|s| s.success()));
                }
            }
        }
    }
}

impl Drop for Under {
    fn drop(&mut self) {
        if let Under::Tmux(name) = self {
            let _ = Command::new("tmux").args(["-L", name, "kill-server"]).status();
        }
    }
}

/// Resident memory (KiB), thread count and CPU time (seconds) of `pid`.
fn usage(pid: u32) -> (u64, usize, f64) {
    let ps = |field: &str| {
        let o = Command::new("ps").args(["-o", field, "-p", &pid.to_string()]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    let rss = ps("rss=").parse().unwrap_or(0);
    let time = ps("time=");
    // [[dd-]hh:]mm:ss[.cc]
    let cpu = time.rsplit(':').zip([1.0, 60.0, 3600.0]).map(|(p, m)| p.parse::<f64>().unwrap_or(0.0) * m).sum();
    let threads = if cfg!(target_os = "linux") {
        std::fs::read_dir(format!("/proc/{pid}/task")).map_or(0, |d| d.count())
    } else {
        let o = Command::new("ps").args(["-M", "-p", &pid.to_string()]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).lines().count().saturating_sub(1)
    };
    (rss, threads, cpu)
}

/// A file of `lines` lines in `dir`: plain numbered text, or with an SGR
/// colour change every few words.
fn make_file(dir: &std::path::Path, name: &str, lines: usize, sgr: bool) -> (String, usize) {
    let mut s = String::new();
    for i in 0..lines {
        if sgr {
            s.push_str(&format!(
                "\x1b[3{}m{i:>8} \x1b[1;4{}mthe quick\x1b[0m brown \x1b[38;5;{}mfox jumps\x1b[m over\n",
                i % 8,
                (i + 3) % 8,
                i % 256
            ));
        } else {
            s.push_str(&format!("{i:>8} the quick brown fox jumps over the lazy dog 0123456789 abcdefghij\n"));
        }
    }
    let path = dir.join(name);
    std::fs::write(&path, &s).unwrap();
    (path.to_str().unwrap().to_string(), s.len())
}

#[test]
#[ignore]
fn throughput() {
    let dir = std::env::temp_dir().join(format!("pitter-measure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = [make_file(&dir, "ascii", 400_000, false), make_file(&dir, "sgr", 300_000, true)];
    for under in Under::all("tput") {
        for (path, len) in &files {
            let mut t = under.start();
            let mut best = f64::MAX;
            let mut sent = usize::MAX;
            for round in 0..3 {
                let mark = format!("@@END{round}@@");
                t.send(b"clear\r");
                t.settle(Duration::from_millis(200));
                let start = Instant::now();
                let before = t.received;
                t.write(format!("cat {path}; echo @@EN''D{round}@@\r").as_bytes());
                while !t.text().contains(&mark) {
                    assert!(start.elapsed() < Duration::from_secs(120), "{}", t.text());
                    t.pump(Duration::from_millis(5));
                }
                best = best.min(start.elapsed().as_secs_f64());
                sent = sent.min(t.received - before);
            }
            let name = path.rsplit('/').next().unwrap();
            println!(
                "{:<7} {name:<6} {:>5.1} MB in {best:.2} s: {:.0} MB/s; the terminal got {:.2} MB",
                under.name(),
                *len as f64 / 1e6,
                *len as f64 / 1e6 / best,
                sent as f64 / 1e6
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Between keys: `KEY_GAP_MS` (default 5, a key held down repeats about
/// every 30).
fn gap() -> Duration {
    Duration::from_millis(std::env::var("KEY_GAP_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(5))
}

#[test]
#[ignore]
fn key_delay() {
    for under in Under::all("keys") {
        let mut t = under.start();
        t.send(b"stty -icanon; cat\r");
        t.settle(Duration::from_millis(300));
        let mut times = Vec::new();
        let received = t.received;
        for i in 0..200 {
            let c = (b'a' + (i % 26) as u8) as char;
            let want = c.to_string();
            let before = t.text().matches(c).count();
            let start = Instant::now();
            t.write(want.as_bytes());
            while t.text().matches(c).count() == before {
                assert!(start.elapsed() < Duration::from_secs(5));
                t.pump(Duration::from_micros(200));
            }
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            if i % 40 == 39 {
                t.write(b"\r");
                t.settle(Duration::from_millis(50));
            }
            std::thread::sleep(gap());
        }
        times.sort_by(f64::total_cmp);
        let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
        t.settle(Duration::from_millis(100));
        println!(
            "{:<7} key to screen, {:?} apart: median {:.2} ms, p90 {:.2} ms, max {:.2} ms; {} bytes a key",
            under.name(),
            gap(),
            at(0.5),
            at(0.9),
            at(1.0),
            (t.received - received) / 205
        );
    }
}

#[test]
#[ignore]
fn per_pane_cost() {
    for under in Under::all("cost") {
        if matches!(under, Under::Nothing) {
            continue;
        }
        let mut t = under.start();
        let pid = under.server_pid().expect("the server's pid");
        let report = |t: &mut Tty, panes: usize| {
            t.settle(Duration::from_millis(500));
            let (rss, threads, cpu0) = usage(pid);
            // Idle: nothing changes on screen for 10 s.
            std::thread::sleep(Duration::from_secs(10));
            t.pump(Duration::ZERO);
            let (_, _, cpu1) = usage(pid);
            println!(
                "{:<7} {panes:>3} panes: {:>6} KiB resident, {threads:>3} threads, idle CPU {:.2} %",
                under.name(),
                rss,
                (cpu1 - cpu0) / 10.0 * 100.0
            );
        };
        report(&mut t, 1);
        under.windows(9);
        report(&mut t, 10);
        under.windows(40);
        report(&mut t, 50);
        // Full scrollback in one pane (10,000 lines each, the default).
        t.send(b"seq 1 20000\r");
        t.wait_for("20000");
        report(&mut t, 50);
    }
}
