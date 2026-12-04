//! A peer that speaks the protocol itself, not through pitter's client:
//! what it sends is not believed (the server holds every session, so
//! nothing a connection says may end it).
#![cfg(unix)]

mod common;

use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::*;
use patter_mux::proto::{Create, Hello, Kind, MAJOR, MINOR, Msg, read_msg, write_msg};

fn hello(kind: Kind, session: &str, create: Create, size: (u16, u16)) -> Hello {
    Hello {
        major: MAJOR,
        minor: MINOR,
        kind,
        term: String::from("xterm-256color"),
        colorterm: String::new(),
        cols: size.0,
        rows: size.1,
        session: session.to_string(),
        create,
        program: vec![String::from("sh")],
        cwd: String::from("/"),
    }
}

/// Sends a command as pitter's command line would; the server's answer.
fn command(srv: &Server, args: &[&str]) -> (u8, String) {
    let mut s = UnixStream::connect(&srv.socket).unwrap();
    s.set_read_timeout(Some(TIMEOUT)).unwrap();
    write_msg(&mut s, &Msg::Hello(hello(Kind::Command, "", Create::Never, (80, 24)))).unwrap();
    write_msg(&mut s, &Msg::Command(args.iter().map(|a| a.to_string()).collect())).unwrap();
    loop {
        match read_msg(&mut s).unwrap() {
            Some(Msg::Reply { status, text }) => return (status, text),
            Some(_) => {}
            None => panic!("no reply"),
        }
    }
}

/// A terminal of 65535 by 65535 cells does not exist: every cell of a
/// client's frame and of a pane's screen is allocated, so the size was
/// four thousand million cells and the server's end. Sizes are cut to the
/// largest terminal believed, wherever they come from: a session made by a
/// command, a client attaching, a client resized.
#[test]
fn a_made_up_size_is_cut() {
    let srv = Server::new("bigsize");
    // The server, with one ordinary session.
    assert!(srv.cmd(&["new", "-d", "-s", "first", "--", "sh"]).0);
    let big = format!("({}x{})", patter_mux::server::MAX_COLS, patter_mux::server::MAX_ROWS);

    // A session made at a size given in the command.
    let (status, text) = command(&srv, &["new-session", "-s", "cmd", "-x", "65535", "-y", "65535"]);
    assert_eq!((status, text.as_str()), (0, "cmd\n"));
    let (_, ls) = srv.cmd(&["ls"]);
    assert!(ls.contains(&format!("cmd: 1 window {big}")), "{ls}");
    assert!(srv.cmd(&["kill", "-t", "cmd"]).0);

    // A client that attaches saying it is that big, then says so again.
    let mut s = UnixStream::connect(&srv.socket).unwrap();
    s.set_read_timeout(Some(TIMEOUT)).unwrap();
    write_msg(&mut s, &Msg::Hello(hello(Kind::Attach, "att", Create::Always, (65535, 65535)))).unwrap();
    assert_eq!(read_msg(&mut s).unwrap(), Some(Msg::Welcome { session: String::from("att") }));
    let (_, ls) = srv.cmd(&["ls"]);
    assert!(ls.contains(&format!("att: 1 window {big} (attached)")), "{ls}");
    let wait_ls = |want: &str| {
        let until = std::time::Instant::now() + TIMEOUT;
        loop {
            let (ok, ls) = srv.cmd(&["ls"]);
            assert!(ok, "the server is gone: {ls}");
            if ls.contains(want) && ls.contains("first: 1 window") {
                return;
            }
            assert!(std::time::Instant::now() < until, "waiting for {want:?}: {ls}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    write_msg(&mut s, &Msg::Resize { cols: 100, rows: 30 }).unwrap();
    wait_ls("att: 1 window (100x30) (attached)");
    write_msg(&mut s, &Msg::Resize { cols: 65535, rows: 65535 }).unwrap();
    wait_ls(&format!("att: 1 window {big} (attached)"));
}

/// The fourth review's Later list: a connection that never says hello
/// kept its thread (and its descriptor) for as long as it stayed open. It
/// is closed after a few seconds now; the server carries on.
#[test]
fn a_connection_that_never_says_hello_is_closed() {
    let srv = Server::new("nohello");
    assert!(srv.cmd(&["new", "-d", "-s", "s", "--", "sh"]).0);
    let mut s = UnixStream::connect(&srv.socket).unwrap();
    s.set_read_timeout(Some(TIMEOUT)).unwrap();
    let start = std::time::Instant::now();
    // The server's end closes: the read sees the end, not a timeout.
    assert_eq!(read_msg(&mut s).ok(), Some(None), "closed");
    assert!(start.elapsed() < TIMEOUT, "before the read gave up");
    assert!(srv.cmd(&["ls"]).0, "the server goes on");
}

/// Review (2026-12-04). The hello deadline covers only a connection that
/// says nothing: one that says hello as a command and never sends the
/// command is kept for good (its thread and descriptor), and since the
/// server stays up while any command connection is open, it outlives its
/// last session too. pitter's client sends the command with its hello.
#[test]
fn a_command_connection_that_never_sends_its_command_is_closed() {
    let srv = Server::new("nocommand");
    assert!(srv.cmd(&["new", "-d", "-s", "s", "--", "sh"]).0);
    let mut s = UnixStream::connect(&srv.socket).unwrap();
    s.set_read_timeout(Some(TIMEOUT)).unwrap();
    write_msg(&mut s, &Msg::Hello(hello(Kind::Command, "", Create::Never, (80, 24)))).unwrap();
    let start = std::time::Instant::now();
    assert_eq!(read_msg(&mut s).ok(), Some(None), "closed");
    assert!(start.elapsed() < TIMEOUT, "before the read gave up");
}
