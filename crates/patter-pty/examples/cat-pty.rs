//! Runs a command on a pseudo-terminal and copies its raw output to stdout,
//! proving the PTY works without a window.
//!
//! ```text
//! cargo run -p patter-pty --example cat-pty -- ls --color
//! cargo run -p patter-pty --example cat-pty -- -v ls --color    # escapes shown as text
//! ```
//!
//! Options before the command: `-v` shows control bytes visibly (`^[` for
//! ESC, `\r`, `\n` kept as line breaks), `-s COLSxROWS` sets the size
//! (default 80x24). The exit status goes to stderr.

use std::io::{Read, Write};
use std::process::ExitCode;

use patter_pty::{Pty, PtyConfig, WinSize};

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut visible = false;
    let mut size = WinSize::new(80, 24);
    while let Some(a) = args.first().cloned() {
        match a.as_str() {
            "-v" => visible = true,
            "-s" if args.len() > 1 => {
                let s = args.remove(1);
                let Some((c, r)) = s.split_once('x').and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?))) else {
                    eprintln!("cat-pty: bad size {s:?}, want COLSxROWS");
                    return ExitCode::from(2);
                };
                size = WinSize::new(c, r);
            }
            _ => break,
        }
        args.remove(0);
    }
    if args.is_empty() {
        eprintln!("usage: cat-pty [-v] [-s COLSxROWS] COMMAND [ARGS...]");
        return ExitCode::from(2);
    }
    let cfg = PtyConfig::command(&args[0], args[1..].iter().cloned(), size);
    let pty = match Pty::spawn(&cfg) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cat-pty: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut reader = pty.reader().expect("reader");
    let mut out = std::io::stdout().lock();
    let mut buf = [0u8; 65536];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                eprintln!("cat-pty: read: {e}");
                break;
            }
        };
        if visible {
            for &b in &buf[..n] {
                let _ = match b {
                    b'\n' => out.write_all(b"\\n\n"),
                    b'\r' => out.write_all(b"\\r"),
                    0x1b => out.write_all(b"^["),
                    0x00..=0x1f | 0x7f => write!(out, "^{}", (b ^ 0x40) as char),
                    _ => out.write_all(&[b]),
                };
            }
        } else {
            let _ = out.write_all(&buf[..n]);
        }
    }
    let _ = out.flush();
    match pty.wait() {
        Ok(status) => {
            eprintln!("cat-pty: {status}");
            if status.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(e) => {
            eprintln!("cat-pty: wait: {e}");
            ExitCode::FAILURE
        }
    }
}
