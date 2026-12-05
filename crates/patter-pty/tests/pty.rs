//! Integration tests: real child processes on real pseudo-terminals
//! (`PLAN.md` 13.4). Unix only.
#![cfg(unix)]

use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use patter_pty::{Pty, PtyConfig, WinSize};

fn sh(script: &str) -> PtyConfig {
    PtyConfig::command("/bin/sh", ["-c", script], WinSize::new(80, 24))
}

/// Reads until EOF (with a timeout so a broken test fails instead of hanging).
fn read_all(pty: &Pty) -> String {
    let mut r = pty.reader().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = r.read_to_end(&mut out);
        let _ = tx.send(out);
    });
    let out = rx.recv_timeout(Duration::from_secs(10)).expect("child output did not end");
    String::from_utf8_lossy(&out).into_owned()
}

/// Keeps reading the child's output in the background. On macOS a child
/// cannot finish exiting while output it wrote is unread, so tests that wait
/// for the child must drain it.
fn drain(mut r: impl Read + Send + 'static) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while matches!(r.read(&mut buf), Ok(n) if n > 0) {}
    });
}

/// Reads until `needle` appears (or panics after 10 s); returns everything read.
fn read_until(r: &mut impl Read, needle: &str) -> String {
    let start = Instant::now();
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while !String::from_utf8_lossy(&out).contains(needle) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {needle:?}; got {:?}",
            String::from_utf8_lossy(&out)
        );
        let n = r.read(&mut buf).unwrap();
        assert!(n > 0, "EOF while waiting for {needle:?}; got {:?}", String::from_utf8_lossy(&out));
        out.extend_from_slice(&buf[..n]);
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn output_and_exit_status() {
    let pty = Pty::spawn(&sh(r#"printf "\033[31mhi"; exit 3"#)).unwrap();
    assert_eq!(read_all(&pty), "\x1b[31mhi");
    assert_eq!(pty.wait().unwrap().code(), Some(3));
    assert_eq!(pty.child_exited().unwrap().code(), Some(3));
}

#[test]
fn newlines_become_crlf() {
    let pty = Pty::spawn(&sh("echo a; echo b")).unwrap();
    assert_eq!(read_all(&pty), "a\r\nb\r\n");
}

#[test]
fn initial_size_and_resize() {
    let cfg = PtyConfig { size: WinSize::new(30, 10), ..sh("stty size; read x; stty size") };
    let pty = Pty::spawn(&cfg).unwrap();
    let mut r = pty.reader().unwrap();
    assert!(read_until(&mut r, "10 30").contains("10 30"));
    pty.resize(WinSize::new(50, 20)).unwrap();
    pty.writer().unwrap().write_all(b"\n").unwrap();
    read_until(&mut r, "20 50");
}

#[test]
fn input_reaches_the_child() {
    let pty = Pty::spawn(&sh("read line; echo \"got:$line\"")).unwrap();
    let mut r = pty.reader().unwrap();
    pty.writer().unwrap().write_all(b"hello\r").unwrap();
    read_until(&mut r, "got:hello");
}

#[test]
fn environment() {
    let cfg = PtyConfig {
        env: vec![("PATTER_TEST_VAR".into(), "yes".into())],
        ..sh(r#"echo "[$TERM|$COLORTERM|$TERM_PROGRAM|$PATTER_TEST_VAR|${LINES-unset}|${COLUMNS-unset}]""#)
    };
    // Even if the parent has LINES/COLUMNS, the child must not inherit them.
    let out = read_all(&Pty::spawn(&cfg).unwrap());
    assert!(out.contains("[xterm-256color|truecolor|patter|yes|unset|unset]"), "{out}");
}

#[test]
fn working_directory() {
    let dir = std::env::temp_dir().canonicalize().unwrap();
    let cfg = PtyConfig { cwd: Some(dir.clone()), ..sh("pwd -P") };
    let out = read_all(&Pty::spawn(&cfg).unwrap());
    assert_eq!(out.trim_end(), dir.to_str().unwrap());
}

#[test]
fn login_shell_argv0() {
    let cfg = PtyConfig { login: true, ..sh("echo \"$0\"") };
    let out = read_all(&Pty::spawn(&cfg).unwrap());
    assert_eq!(out.trim_end(), "-sh");
}

#[test]
fn missing_program_is_an_error() {
    let e = Pty::spawn(&PtyConfig::command("no-such-program-patter", Vec::<String>::new(), WinSize::new(80, 24)))
        .unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
    let e = Pty::spawn(&PtyConfig::command("/etc/passwd", Vec::<String>::new(), WinSize::new(80, 24))).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}");
}

#[test]
fn signals_are_reset_in_the_child() {
    // The test process ignores SIGPIPE (Rust does); the child must not.
    let pty = Pty::spawn(&sh("kill -PIPE $$; echo survived")).unwrap();
    let out = read_all(&pty);
    assert!(!out.contains("survived"), "{out}");
    assert_eq!(pty.wait().unwrap().signal(), Some(libc_sigpipe()));
}

fn libc_sigpipe() -> i32 {
    13
}

/// When run as the child of `only_the_terminal_descriptors_are_inherited`,
/// lists the open descriptors above 2 (with fcntl, which opens nothing).
#[test]
fn fd_probe_helper() {
    if std::env::var_os("PATTER_FD_PROBE").is_none() {
        return;
    }
    let open: Vec<i32> = (3..1024)
        // SAFETY: F_GETFD only queries the descriptor.
        .filter(|&fd| unsafe { libc::fcntl(fd, libc::F_GETFD) } != -1)
        .collect();
    println!("fds:{open:?}");
}

#[test]
fn only_the_terminal_descriptors_are_inherited() {
    // A descriptor without close-on-exec in the parent (std opens everything
    // with it, so make one with dup) must still not reach the child.
    let file = std::fs::File::open("/dev/null").unwrap();
    // SAFETY: dup on a valid descriptor; the copy is closed below.
    let leaky = unsafe { libc::dup(std::os::fd::AsRawFd::as_raw_fd(&file)) };
    assert!(leaky > 2);
    let exe = std::env::current_exe().unwrap();
    let cfg = PtyConfig {
        env: vec![("PATTER_FD_PROBE".into(), "1".into())],
        ..PtyConfig::command(
            exe.to_str().unwrap(),
            ["--exact", "fd_probe_helper", "--nocapture", "--test-threads=1"],
            WinSize::new(200, 24),
        )
    };
    let out = read_all(&Pty::spawn(&cfg).unwrap());
    // SAFETY: closes the descriptor made above.
    unsafe { libc::close(leaky) };
    assert!(out.contains("fds:[]"), "the child had descriptors open (parent leaked fd {leaky}):\n{out}");
}

#[test]
fn child_is_session_leader_with_a_controlling_terminal() {
    // `tty` succeeds only with a terminal on stdin; `ps -o tty=` would differ
    // by platform, so check that /dev/tty can be opened (it needs a
    // controlling terminal).
    let out = read_all(&Pty::spawn(&sh("tty >/dev/null && echo tty-ok; : < /dev/tty && echo ctty-ok")).unwrap());
    assert!(out.contains("tty-ok") && out.contains("ctty-ok"), "{out}");
}

#[test]
fn child_exited_is_none_while_running() {
    let pty = Pty::spawn(&sh("read x")).unwrap();
    drain(pty.reader().unwrap());
    assert!(pty.child_exited().is_none());
    pty.writer().unwrap().write_all(b"\r").unwrap();
    let status = pty.wait().unwrap();
    assert!(status.success());
    assert!(pty.child_exited().is_some());
}

#[test]
fn foreground_process_detection() {
    // An interactive shell with job control puts a command into its own
    // process group in the foreground.
    let pty = Pty::spawn(&PtyConfig::command("/bin/sh", ["-i"], WinSize::new(80, 24))).unwrap();
    let mut r = pty.reader().unwrap();
    let mut w = pty.writer().unwrap();
    w.write_all(b"echo ready\r").unwrap();
    read_until(&mut r, "ready\r\n");
    assert!(!pty.has_foreground_process(), "only the shell is running");
    w.write_all(b"sleep 5\r").unwrap();
    let start = Instant::now();
    while !pty.has_foreground_process() {
        assert!(start.elapsed() < Duration::from_secs(5), "sleep never became the foreground process");
        std::thread::sleep(Duration::from_millis(20));
    }
    w.write_all(b"\x03exit\r").unwrap();
    drain(r);
    let _ = pty.wait();
}

#[test]
fn foreground_cwd_follows_the_shell() {
    let dir = std::env::temp_dir().canonicalize().unwrap();
    let pty = Pty::spawn(&PtyConfig { cwd: Some(dir.clone()), ..sh("read x") }).unwrap();
    drain(pty.reader().unwrap());
    let start = Instant::now();
    loop {
        if let Some(cwd) = pty.foreground_cwd() {
            assert_eq!(cwd.canonicalize().unwrap(), dir);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "no cwd");
        std::thread::sleep(Duration::from_millis(20));
    }
    pty.writer().unwrap().write_all(b"\r").unwrap();
    let _ = pty.wait();
}

#[test]
fn dropping_the_pty_hangs_up_the_child() {
    let pty = Pty::spawn(&sh("sleep 30")).unwrap();
    let pid = pty.pid();
    drop(pty);
    let start = Instant::now();
    // The reaper thread collects it; then the pid no longer exists.
    while std::process::Command::new("kill").args(["-0", &pid.to_string()]).status().unwrap().success() {
        assert!(start.elapsed() < Duration::from_secs(5), "child {pid} still alive after drop");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn large_output_is_read_completely() {
    let pty = Pty::spawn(&sh("i=0; while [ $i -lt 2000 ]; do echo line $i; i=$((i+1)); done")).unwrap();
    let out = read_all(&pty);
    assert_eq!(out.lines().count(), 2000);
    assert!(out.ends_with("line 1999\r\n"));
}

/// Run in a subprocess by `works_with_stdin_and_stderr_closed`: with 0 and 2
/// closed, new descriptors land there; the child must still get a terminal.
#[test]
fn low_fd_helper() {
    if std::env::var_os("PATTER_LOW_FD").is_none() {
        return;
    }
    // SAFETY: closes stdin and stderr of this helper process.
    unsafe {
        libc::close(0);
        libc::close(2);
    }
    let pty = Pty::spawn(&sh("read x; echo \"got:$x\"")).unwrap();
    let mut r = pty.reader().unwrap();
    pty.writer().unwrap().write_all(b"abc\r").unwrap();
    read_until(&mut r, "got:abc");
    drain(r);
    assert!(pty.wait().unwrap().success());
    println!("LOWFD-OK");
}

#[test]
fn works_with_stdin_and_stderr_closed() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "low_fd_helper", "--nocapture", "--test-threads=1"])
        .env("PATTER_LOW_FD", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("LOWFD-OK"), "{stdout}");
}

#[test]
fn dropping_the_pty_ends_readers_even_if_the_child_ignores_sighup() {
    let pty = Pty::spawn(&sh("trap '' HUP; sleep 30")).unwrap();
    let pid = pty.pid();
    let mut r = pty.reader().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        let n = r.read(&mut buf);
        let _ = tx.send(n.map_err(|e| e.to_string()));
    });
    std::thread::sleep(Duration::from_millis(100));
    drop(pty);
    let got = rx.recv_timeout(Duration::from_secs(3)).expect("reader still blocked after drop");
    assert_eq!(got, Ok(0));
    let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
}

#[test]
fn child_exited_does_not_wait_for_another_thread_in_wait() {
    // Blocking would last until the child exits, seconds later: room for a
    // slow machine (CI's) to take its time over the two calls.
    let pty = std::sync::Arc::new(Pty::spawn(&sh("sleep 3")).unwrap());
    drain(pty.reader().unwrap());
    let waiter = {
        let pty = std::sync::Arc::clone(&pty);
        std::thread::spawn(move || pty.wait().unwrap())
    };
    std::thread::sleep(Duration::from_millis(100));
    let start = Instant::now();
    assert!(pty.child_exited().is_none());
    assert!(!pty.has_foreground_process());
    assert!(start.elapsed() < Duration::from_millis(1500), "blocked for {:?}", start.elapsed());
    let status = waiter.join().unwrap();
    assert!(status.success());
    // Both see the same status afterwards.
    assert_eq!(pty.child_exited(), Some(status));
    assert_eq!(pty.wait().unwrap(), status);
}

#[test]
fn readers_work_with_a_non_blocking_master() {
    let pty = Pty::spawn(&sh("sleep 0.2; i=0; while [ $i -lt 500 ]; do echo line $i; i=$((i+1)); done")).unwrap();
    pty.writer().unwrap().set_nonblocking(true).unwrap();
    let out = read_all(&pty);
    assert_eq!(out.lines().count(), 500);
}

#[test]
fn relative_programs_are_found_in_the_working_directory() {
    let dir = std::env::temp_dir().join(format!("patter-pty-rel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("hello.sh");
    std::fs::write(&script, "#!/bin/sh\necho hello from script\n").unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let cfg = PtyConfig {
        cwd: Some(dir.clone()),
        ..PtyConfig::command("./hello.sh", Vec::<String>::new(), WinSize::new(80, 24))
    };
    let out = read_all(&Pty::spawn(&cfg).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out, "hello from script\r\n");
}

/// The terminal knows its input is UTF-8 (IUTF8): Backspace in a line the
/// terminal driver reads (cat, `read`, a password prompt) erases the whole
/// character. It erased one byte of `é`, leaving 0xC3 in the line.
#[test]
fn backspace_erases_a_whole_utf8_character() {
    let script = r#"IFS= read -r line; echo "[$(printf '%s' "$line" | od -An -tx1 | tr -d ' \n')]"; echo done"#;
    let pty = Pty::spawn(&sh(script)).unwrap();
    let mut r = pty.reader().unwrap();
    pty.writer().unwrap().write_all("é\x7fok\n".as_bytes()).unwrap();
    let out = read_until(&mut r, "done");
    assert!(out.contains("[6f6b]"), "the line read after é, Backspace, ok: {out:?}");
}

/// The shell exiting ends the output, even when a job it started keeps the
/// terminal open: the window must close (`PLAN.md` 5.1). On Linux the
/// terminal is not hung up then, and readers used to wait for the job.
#[test]
fn the_child_exiting_ends_the_output_even_if_a_job_holds_the_terminal() {
    let pty = Pty::spawn(&sh("echo last; sleep 5 & exit 0")).unwrap();
    let start = Instant::now();
    assert!(read_all(&pty).contains("last"), "what the shell wrote before it exited is read");
    assert!(start.elapsed() < Duration::from_secs(3), "the output ended {:?} after the start", start.elapsed());
    assert_eq!(pty.wait().unwrap().code(), Some(0));
}
