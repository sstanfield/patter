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
usage: pitter [-S socket | -L name] [-f file] [command]

commands:
  new [-s name] [-d] [-- program [args]]   start a session and attach (the default);
                                           -d: start it without attaching
  attach [-t name]                         attach to a session (the last used)
  ls                                       list the sessions
  has-session [-t name]                    succeed if the session exists
  list-windows [-t target]                 list a session's windows
  list-panes [-t target]                   list a window's panes
  kill [-t name]                           end a session (the last used)
  kill-server                              end every session and the server
  reload-config                            read pitter.conf again
  <command> [-t target] [argument]         any command bindings run: split-right,
                                           select-window 2, rename-window logs ...
                                           (pitter --commands lists them)

  A target is a session name, name:window, or %pane. Run inside a pane,
  commands act on that pane. tmux's names are understood: new-session,
  attach-session (a), list-sessions, kill-session.

options:
  -S socket                the server's socket
  -L name                  the socket called name in pitter's directory
  -f file                  the configuration file (when the server starts)
  --print-default-config   pitter.conf with every default
  --commands               the commands bindings and the command line take
  --install-terminfo       install the patter terminfo entry (TERM in panes)
  -V, --version            pitter's version
  -h, --help               this

in a session: the leader (ctrl+a) then d detaches, % splits right,
\" splits down, c makes a window, 1 to 9 choose one, z zooms, x closes
a pane, a or ctrl+a sends ctrl+a; ctrl+shift+d and ctrl+shift+e split
where the terminal reports them. The manual lists every key.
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
    let mut config: Option<PathBuf> = None;
    let mut name = None;
    while let Some(a) = args.first() {
        match a.as_str() {
            "-S" | "-L" | "-f" if args.len() < 2 => return Err(format!("{a} needs a value")),
            "-f" => {
                config = Some(PathBuf::from(&args[1]));
                args.drain(..2);
            }
            "-S" => {
                socket = Some(PathBuf::from(&args[1]));
                args.drain(..2);
            }
            "-L" => {
                name = Some(args[1].clone());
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
            "--print-default-config" => {
                print!("{}", patter_mux::command::DEFAULT_CONFIG);
                return Ok(ExitCode::SUCCESS);
            }
            "--commands" => {
                for (n, arg) in patter_mux::command::Command::names() {
                    let n = n.replace('_', "-");
                    match arg {
                        Some(a) => println!("{n} <{a}>"),
                        None => println!("{n}"),
                    }
                }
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
    // Neither -S nor -L: in a pane, its own server (as tmux reads $TMUX).
    let socket = match (socket, name) {
        (Some(s), _) => s,
        (None, Some(n)) => patter_mux::paths::socket_path(&n).map_err(|e| e.to_string())?,
        (None, None) => match pitter_var() {
            Some((path, _)) => path,
            None => patter_mux::paths::socket_path(patter_mux::paths::DEFAULT_NAME).map_err(|e| e.to_string())?,
        },
    };
    // Absolute from here on: the server works in `/`, and a pane's `PITTER`
    // must name the socket from wherever the pane's program is.
    let socket = std::path::absolute(&socket).unwrap_or(socket);
    let start = client::Start { config: config.map(|c| std::path::absolute(&c).unwrap_or(c)) };
    let cmd = if args.is_empty() { String::from("new") } else { args.remove(0) };
    match cmd.as_str() {
        "__server" => {
            // Started by a client: it keeps nothing of the client's open
            // (first thing: nothing of its own is open yet), and has no
            // terminal of its own, so the terminal it was started from
            // closing does not end it.
            patter_pty::close_inherited_fds();
            let _ = patter_pty::new_session();
            let _ = std::env::set_current_dir("/");
            let opts = patter_mux::server::ServerOptions { socket, version: VERSION.to_string(), config: start.config };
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
                return reply(client::command(&socket, h, c, Some(&start))?);
            }
            nested_check(&socket)?;
            let msg = client::attach(&socket, hello(Kind::Attach, session, Create::Always, program), Some(&start))?;
            println!("{msg}");
            Ok(ExitCode::SUCCESS)
        }
        "attach" | "attach-session" | "a" => {
            let session = take_opt(&mut args, "-t")?.unwrap_or_default();
            if let Some(a) = args.first() {
                return Err(format!("attach: unexpected {a:?}"));
            }
            nested_check(&socket)?;
            let msg = client::attach(&socket, hello(Kind::Attach, session, Create::Never, Vec::new()), None)?;
            println!("{msg}");
            Ok(ExitCode::SUCCESS)
        }
        "ls" | "list-sessions" | "kill-server" | "has-session" => {
            let verb = if cmd == "ls" { "list-sessions" } else { cmd.as_str() };
            let mut c = vec![verb.to_string()];
            c.extend(args);
            let h = hello(Kind::Command, String::new(), Create::Never, Vec::new());
            reply(client::command(&socket, h, c, None)?)
        }
        other => {
            // A command bindings run, or one that lists: for the pane this
            // runs in when no target is given.
            let verb = match other {
                "kill" => "kill-session",
                v => v,
            };
            let lists = matches!(verb, "list-windows" | "list-panes");
            if !lists {
                // Without the target and its value.
                let mut text = vec![verb.to_string()];
                let mut it = args.iter();
                while let Some(a) = it.next() {
                    if a == "-t" {
                        it.next();
                    } else {
                        text.push(a.clone());
                    }
                }
                if let Err(e) = patter_mux::command::Command::parse(&text.join(" ")) {
                    return Err(format!("{e}\n(pitter --help for the others)"));
                }
            }
            let mut c = vec![verb.to_string()];
            if !args.iter().any(|a| a == "-t")
                && let Some(pane) = own_pane(&socket)
            {
                c.extend([String::from("-t"), format!("%{pane}")]);
            }
            c.extend(args);
            let h = hello(Kind::Command, String::new(), Create::Never, Vec::new());
            reply(client::command(&socket, h, c, None)?)
        }
    }
}

/// `PITTER`: socket, server, session, pane. The socket path may hold
/// commas, so it is read from the right.
fn pitter_var() -> Option<(PathBuf, String)> {
    let p = std::env::var("PITTER").ok()?;
    let mut parts = p.rsplitn(4, ',');
    let pane = parts.next()?.to_string();
    let (_, _, path) = (parts.next()?, parts.next()?, parts.next()?);
    Some((PathBuf::from(path), pane))
}

/// The pane this runs in, if it is one of `socket`'s.
fn own_pane(socket: &std::path::Path) -> Option<u32> {
    let (path, pane) = pitter_var()?;
    (path == socket).then(|| pane.parse().ok()).flatten()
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
    if pitter_var().is_some_and(|(path, _)| path == socket) {
        return Err(String::from("already in a pitter session on this socket (unset PITTER to force)"));
    }
    Ok(())
}
