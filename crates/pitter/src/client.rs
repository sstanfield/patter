//! The client: a pump between the terminal it runs in and the server. It
//! puts the terminal in raw mode and passes bytes both ways and size
//! changes to the server; all the thinking is the server's.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use patter_mux::proto::{Hello, Msg, read_msg, write_msg};

/// What the client sends its terminal on leaving, whatever the server set:
/// the end of a synchronized update, mouse and focus reports, bracketed
/// paste off, the kitty flags of before (pop), no link, plain colors, the
/// cursor back, the main screen, lines that wrap again (the renderer turns
/// wrapping off: `patter-render-vt`) and the saved title.
const TEARDOWN: &[u8] =
    b"\x1b[?7288l\x1b[>0s\x1b[?2026l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1006l\x1b[?1004l\x1b[?2004l\x1b[<u\
\x1b]8;;\x1b\\\x1b[0m\x1b[?25h\x1b[0 q\x1b[?1049l\x1b[?7h\x1b[23;0t";

/// How to start a server if none answers.
pub struct Start {
    /// Its configuration file (`-f`).
    pub config: Option<std::path::PathBuf>,
}

/// Connects to the server at `socket`; if none answers and `start` says
/// how, starts one first.
pub fn connect(socket: &Path, start: Option<&Start>) -> Result<UnixStream, String> {
    if let Some(dir) = socket.parent() {
        patter_mux::paths::check_private_dir(dir).map_err(|e| e.to_string())?;
    }
    match UnixStream::connect(socket) {
        Ok(s) => return Ok(s),
        // A path too long for a socket: say so, a server would fail alike.
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => return Err(format!("{}: {e}", socket.display())),
        Err(_) if start.is_some() => {}
        Err(_) => return Err(format!("no server running on {}", socket.display())),
    }
    let config = start.and_then(|s| s.config.as_ref());
    let exe = std::env::current_exe().map_err(|e| format!("cannot find pitter's own program: {e}"))?;
    // Its standard error is read only if it fails to start; once it is up
    // the pipe is closed here, so later writes fail rather than block.
    let mut cmd = Command::new(exe);
    // It keeps nothing of this client's open (tmux closes everything from
    // 3 up when it becomes a daemon).
    patter_pty::keep_no_descriptors(&mut cmd);
    cmd.arg("-S").arg(socket);
    if let Some(f) = config {
        cmd.arg("-f").arg(f);
    }
    let mut child = cmd
        .arg("__server")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start the server: {e}"))?;
    let mut errors = child.stderr.take();
    let until = Instant::now() + Duration::from_secs(5);
    let result = loop {
        match UnixStream::connect(socket) {
            Ok(s) => break Ok(s),
            Err(e) => {
                if let Ok(Some(_)) = child.try_wait() {
                    let mut text = String::new();
                    if let Some(mut err) = errors.take() {
                        let _ = err.read_to_string(&mut text);
                    }
                    // Another client may have started one at the same time.
                    if let Ok(s) = UnixStream::connect(socket) {
                        break Ok(s);
                    }
                    let text = text.trim().trim_start_matches("pitter: ");
                    break Err(format!(
                        "the server did not start: {}",
                        if text.is_empty() { e.to_string() } else { text.to_string() }
                    ));
                }
                if Instant::now() >= until {
                    break Err(format!("the server did not start: {e}"));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    drop(errors);
    // Reaped when it ends (it may outlive this client by far).
    std::thread::spawn(move || child.wait());
    result
}

/// Sends a command, returns the server's status and text.
pub fn command(socket: &Path, hello: Hello, args: Vec<String>, start: Option<&Start>) -> Result<(u8, String), String> {
    let mut s = connect(socket, start)?;
    write_msg(&mut s, &Msg::Hello(hello)).map_err(|e| e.to_string())?;
    write_msg(&mut s, &Msg::Command(args)).map_err(|e| e.to_string())?;
    loop {
        match read_msg(&mut s) {
            Ok(Some(Msg::Reply { status, text })) => return Ok((status, text)),
            Ok(Some(Msg::Refuse { reason })) => return Err(reason),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return Err(String::from("lost server")),
        }
    }
}

/// Why the client is leaving on its own account (not the server's word).
const RUNNING: u8 = 0;
const TERMINATED: u8 = 1;
const NO_INPUT: u8 = 2;

/// Puts the terminal back when dropped: [`TEARDOWN`], then the settings of
/// before (the raw mode's own drop). Dropped on every way out of
/// [`attach`], a panic included.
struct Restore {
    _raw: patter_pty::RawMode,
}

impl Drop for Restore {
    fn drop(&mut self) {
        let mut out = io::stdout().lock();
        let _ = out.write_all(TEARDOWN);
        let _ = out.flush();
    }
}

/// Attaches this terminal to a session until it detaches or the session
/// ends; returns what to tell the user (`[detached (from session 0)]`).
pub fn attach(socket: &Path, hello: Hello, start: Option<&Start>) -> Result<String, String> {
    use std::io::IsTerminal;
    use std::sync::atomic::{AtomicU8, Ordering};
    let stream = connect(socket, start)?;
    // Before the server is asked for a session: the hello makes it, and
    // one made for a client that then cannot show it (run from a script,
    // cron, `ssh host pitter` without -t) was left behind, a shell running
    // in it, at every such run. (After connecting: with no server, that is
    // what the user is told.)
    if !io::stdin().is_terminal() {
        return Err(String::from("standard input is not a terminal (to start a session without one: pitter new -d)"));
    }
    let mut reader = io::BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let ender = stream.try_clone().map_err(|e| e.to_string())?;
    let writer = Arc::new(Mutex::new(stream));
    write_msg(&mut *writer.lock().unwrap_or_else(|e| e.into_inner()), &Msg::Hello(hello)).map_err(|e| e.to_string())?;
    match read_msg(&mut reader) {
        Ok(Some(Msg::Welcome { .. })) => {}
        Ok(Some(Msg::Refuse { reason })) => return Err(reason),
        _ => return Err(String::from("lost server")),
    }
    let raw = patter_pty::RawMode::enter_stdin().map_err(|e| format!("the terminal: {e}"))?;
    let restore = Restore { _raw: raw };
    // Asked to end (SIGTERM: kill, a logout, a shutdown) or the terminal
    // gone (SIGHUP): the connection is shut, so the loop below ends and the
    // terminal is put back, as after a detach. (The client died where it
    // stood: its terminal stayed on the alternate screen, in raw mode, with
    // the mouse typed at the shell.)
    let leaving = Arc::new(AtomicU8::new(RUNNING));
    let end = {
        let (leaving, ender) = (leaving.clone(), Arc::new(ender));
        move |why: u8| {
            let _ = leaving.compare_exchange(RUNNING, why, Ordering::AcqRel, Ordering::Acquire);
            let _ = ender.shutdown(std::net::Shutdown::Both);
        }
    };
    let on_signal = end.clone();
    let _ = patter_pty::on_end(move || on_signal(TERMINATED));
    // The size, whenever it changes.
    let w = writer.clone();
    let _ = patter_pty::on_sigwinch(move || {
        if let Ok(ws) = patter_pty::stdin_size() {
            let msg = Msg::Resize { cols: ws.cols, rows: ws.rows };
            let _ = write_msg(&mut *w.lock().unwrap_or_else(|e| e.into_inner()), &msg);
        }
    });
    // The keyboard, as it comes. Its end is the client's: nothing more can
    // be typed, so staying attached would only hold the session's size.
    let w = writer.clone();
    std::thread::spawn(move || {
        let mut stdin = io::stdin();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            if write_msg(&mut *w.lock().unwrap_or_else(|e| e.into_inner()), &Msg::Input(buf[..n].to_vec())).is_err() {
                return;
            }
        }
        end(NO_INPUT);
    });
    let reason = {
        let mut out = io::stdout().lock();
        loop {
            match read_msg(&mut reader) {
                Ok(Some(Msg::Output(b))) => {
                    if out.write_all(&b).and_then(|()| out.flush()).is_err() {
                        break String::from("lost terminal");
                    }
                }
                Ok(Some(Msg::Exit { reason })) => break reason,
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => {
                    break String::from(match leaving.load(Ordering::Acquire) {
                        TERMINATED => "terminated",
                        NO_INPUT => "lost terminal",
                        _ => "lost server",
                    });
                }
            }
        }
    };
    drop(restore);
    Ok(format!("[{reason}]"))
}
