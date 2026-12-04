//! Throughput of a terminal's I/O and parsing, as patter and pitter run
//! them: `cat` of a file through a real PTY into a terminal, the MB/s parsed
//! (D-128's measurement).
//!
//! ```sh
//! head -c 30000000 /dev/urandom | base64 | head -c 30000000 > /tmp/flood.txt
//! cargo run --release -p patter-session --example flood -- /tmp/flood.txt
//! ```

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use patter_pty::{Pty, PtyConfig, WinSize};
use patter_session::io::{HostState, Shared, SharedLock, start};
use patter_vt::{GridSize, TermOptions, Terminal};

fn main() {
    let Some(file) = std::env::args().nth(1) else {
        eprintln!("usage: flood FILE");
        std::process::exit(2);
    };
    let pty = Pty::spawn(&PtyConfig::command("cat", [file.as_str()], WinSize::new(80, 24))).expect("cat in a terminal");
    let term = Terminal::new(GridSize::new(80, 24), TermOptions::default());
    let shared = Arc::new(SharedLock::new(Shared { term, host: HostState::default(), eof: false }));
    let t = Instant::now();
    let _writer = start(&pty, shared.clone(), || {}).expect("the terminal's I/O");
    while !shared.lock_main().eof {
        std::thread::sleep(Duration::from_micros(200));
    }
    let n = shared.parsed.load(Ordering::Relaxed);
    println!(
        "{:.1} MB in {:.2} s: {:.0} MB/s",
        n as f64 / 1e6,
        t.elapsed().as_secs_f64(),
        n as f64 / t.elapsed().as_secs_f64() / 1e6
    );
}
