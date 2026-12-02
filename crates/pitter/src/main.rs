//! pitter: a terminal multiplexer on patter's terminal core. Sessions keep
//! their programs running while no terminal shows them; any terminal can
//! attach (`design/multiplexer-plan.md`).

#![forbid(unsafe_code)]

mod client;

use std::path::PathBuf;
use std::process::ExitCode;

use patter_mux::proto::{Create, Hello, Kind, MAJOR, MINOR};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
usage: pitter [-S socket | -L name] [command]

commands:
  new [-s name] [-d] [-- program [args]]   start a session and attach (the default);
                                           -d: start it without attaching
  attach [-t name]                         attach to a session (the last used)
  ls                                       list the sessions
  kill [-t name]                           end a session (the last used)
  kill-server                              end every session and the server

options:
  -S socket             the server's socket
  -L name               the socket called name in pitter's directory
  --install-terminfo    install the patter terminfo entry (TERM in panes)
  --version             pitter's version
  --help                this

in a session: ctrl+a d detaches, ctrl+a a sends ctrl+a
";

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("pitter: {e}");
            ExitCode::FAILURE
        }
    }
}

fn hello(kind: Kind, session: String, create: Create, program: Vec<String>) -> Hello {
    let size = patter_pty::stdin_size().ok().filter(|s| s.cols > 0 && s.rows > 0);
    Hello {
        major: MAJOR,
        minor: MINOR,
        kind,
        term: std::env::var("TERM").unwrap_or_default(),
        colorterm: std::env::var("COLORTERM").unwrap_or_default(),
        cols: size.map_or(80, |s| s.cols),
        rows: size.map_or(24, |s| s.rows),
        session,
        create,
        program,
        cwd: std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

/// The option's value after `flag` in `args`, removed from them.
fn take_opt(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    let Some(i) = args.iter().position(|a| a == flag) else { return Ok(None) };
    if i + 1 >= args.len() {
        return Err(format!("{flag} needs a value"));
    }
    let v = args.remove(i + 1);
    args.remove(i);
    Ok(Some(v))
}

fn run(mut args: Vec<String>) -> Result<ExitCode, String> {
    // Options before the command.
    let mut socket: Option<PathBuf> = None;
    let mut name = String::from(patter_mux::paths::DEFAULT_NAME);
    while let Some(a) = args.first() {
        match a.as_str() {
            "-S" | "-L" if args.len() < 2 => return Err(format!("{a} needs a value")),
            "-S" => {
                socket = Some(PathBuf::from(&args[1]));
                args.drain(..2);
            }
            "-L" => {
                name = args[1].clone();
                args.drain(..2);
            }
            "--version" | "-V" => {
                println!("pitter {VERSION}");
                return Ok(ExitCode::SUCCESS);
            }
            "--help" | "-h" => {
                print!("{USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--install-terminfo" => {
                let p = patter_session::terminfo::install()?;
                println!("installed the patter terminfo entry in {}", p.display());
                return Ok(ExitCode::SUCCESS);
            }
            _ => break,
        }
    }
    let socket = match socket {
        Some(s) => s,
        None => patter_mux::paths::socket_path(&name).map_err(|e| e.to_string())?,
    };
    let cmd = if args.is_empty() { String::from("new") } else { args.remove(0) };
    match cmd.as_str() {
        "__server" => {
            // Started by a client: no terminal of its own, so the terminal
            // it was started from closing does not end it.
            let _ = patter_pty::new_session();
            let _ = std::env::set_current_dir("/");
            let opts = patter_mux::server::ServerOptions { socket, version: VERSION.to_string() };
            patter_mux::server::run(opts).map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        "new" | "new-session" => {
            let program = match args.iter().position(|a| a == "--") {
                Some(i) => args.split_off(i).into_iter().skip(1).collect(),
                None => Vec::new(),
            };
            let session = take_opt(&mut args, "-s")?.unwrap_or_default();
            let detached = args.iter().any(|a| a == "-d");
            args.retain(|a| a != "-d");
            if let Some(a) = args.first() {
                return Err(format!("new: unexpected {a:?} (the program goes after --)"));
            }
            if detached {
                let h = hello(Kind::Command, String::new(), Create::Never, Vec::new());
                let mut c = vec![String::from("new-session"), String::from("-x"), h.cols.to_string()];
                c.extend([String::from("-y"), h.rows.to_string(), String::from("-c"), h.cwd.clone()]);
                if !session.is_empty() {
                    c.extend([String::from("-s"), session]);
                }
                if !program.is_empty() {
                    c.push(String::from("--"));
                    c.extend(program);
                }
                return reply(client::command(&socket, h, c, true)?);
            }
            nested_check(&socket)?;
            let msg = client::attach(&socket, hello(Kind::Attach, session, Create::Always, program), true)?;
            println!("{msg}");
            Ok(ExitCode::SUCCESS)
        }
        "attach" | "attach-session" | "a" => {
            let session = take_opt(&mut args, "-t")?.unwrap_or_default();
            if let Some(a) = args.first() {
                return Err(format!("attach: unexpected {a:?}"));
            }
            nested_check(&socket)?;
            let msg = client::attach(&socket, hello(Kind::Attach, session, Create::Never, Vec::new()), false)?;
            println!("{msg}");
            Ok(ExitCode::SUCCESS)
        }
        "ls" | "list-sessions" | "kill" | "kill-session" | "kill-server" | "has-session" => {
            let verb = match cmd.as_str() {
                "ls" => "list-sessions",
                "kill" => "kill-session",
                c => c,
            };
            let mut c = vec![verb.to_string()];
            c.extend(args);
            let h = hello(Kind::Command, String::new(), Create::Never, Vec::new());
            reply(client::command(&socket, h, c, false)?)
        }
        other => Err(format!("unknown command {other:?}\n{USAGE}")),
    }
}

fn reply((status, text): (u8, String)) -> Result<ExitCode, String> {
    if status == 0 {
        print!("{text}");
        Ok(ExitCode::SUCCESS)
    } else {
        Err(text)
    }
}

/// Attaching to the session one is in would draw it into itself, without
/// end: refused when `PITTER` names this socket.
fn nested_check(socket: &std::path::Path) -> Result<(), String> {
    let Ok(p) = std::env::var("PITTER") else { return Ok(()) };
    // socket,pid,session: the socket path may itself hold commas.
    let mut parts = p.rsplitn(3, ',');
    let (_, _, path) = (parts.next(), parts.next(), parts.next());
    if path.is_some_and(|path| std::path::Path::new(path) == socket) {
        return Err(String::from("already in a pitter session on this socket (unset PITTER to force)"));
    }
    Ok(())
}
