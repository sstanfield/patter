//! `shim`: runs a program in a headless terminal (`patter-vt` on a
//! `patter-pty` pseudo-terminal) and prints the screen. The proof that the
//! core is reusable, and the end-to-end headless test.
//!
//! ```text
//! cargo run -p patter-vt --example shim -- [OPTIONS] [STEPS] [--] COMMAND [ARGS...]
//!
//! options: --size COLSxROWS (80x24)  --ansi (print with colors instead of the
//!          snapshot format)  --timeout SECS (10)  --no-final  --env NAME=VALUE
//!          --cwd DIR
//! steps, run in order:
//!          --send TEXT     write to the program (\r \n \t \e \\ \xHH escapes)
//!          --sleep MS      keep processing output for a while
//!          --wait-for TEXT process output until the screen shows TEXT
//!          --quiet MS      process output until none arrives for MS
//!          --resize COLSxROWS
//!          --dump          print the screen now
//! ```
//!
//! The screen is printed again when the program has finished (unless
//! `--no-final`). Example: `shim --wait-for '~' --dump --send ':q\r' -- vim -u NONE`.
//! The exit status is the program's.

#[path = "run.rs"]
mod run;

use std::process::ExitCode;
use std::time::Duration;

use run::{Options, Step};

fn size(s: &str) -> Result<(u16, u16), String> {
    s.split_once('x')
        .and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?)))
        .filter(|(c, r)| *c > 0 && *r > 0)
        .ok_or_else(|| format!("bad size {s:?}, want COLSxROWS"))
}

fn parse() -> Result<Options, String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut o = Options::new("", &[]);
    while let Some(a) = args.peek().cloned() {
        if !a.starts_with("--") {
            break;
        }
        args.next();
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--" => break,
            "--size" => (o.cols, o.rows) = size(&value("--size")?)?,
            "--ansi" => o.ansi = true,
            "--cwd" => o.cwd = Some(value("--cwd")?.into()),
            "--no-final" => o.final_dump = false,
            "--timeout" => {
                o.timeout = Duration::from_secs_f64(value("--timeout")?.parse().map_err(|_| "bad --timeout")?)
            }
            "--env" => {
                let kv = value("--env")?;
                let (k, v) = kv.split_once('=').ok_or("--env wants NAME=VALUE")?;
                o.env.push((k.to_string(), v.to_string()));
            }
            "--send" => o.steps.push(Step::Send(run::unescape(&value("--send")?)?)),
            "--sleep" => {
                let ms: u64 = value("--sleep")?.parse().map_err(|_| "bad --sleep")?;
                o.steps.push(Step::Sleep(Duration::from_millis(ms)))
            }
            "--quiet" => {
                let ms: u64 = value("--quiet")?.parse().map_err(|_| "bad --quiet")?;
                o.steps.push(Step::Quiet(Duration::from_millis(ms)))
            }
            "--wait-for" => o.steps.push(Step::WaitFor(value("--wait-for")?)),
            "--resize" => {
                let (c, r) = size(&value("--resize")?)?;
                o.steps.push(Step::Resize(c, r))
            }
            "--dump" => o.steps.push(Step::Dump),
            other => return Err(format!("unknown option {other}")),
        }
    }
    o.program = args.next().ok_or("no command given")?;
    o.args = args.collect();
    Ok(o)
}

fn main() -> ExitCode {
    let opts = match parse() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("shim: {e}");
            eprintln!(
                "usage: shim [--size COLSxROWS] [--ansi] [--timeout SECS] [--no-final] [--env K=V] [--cwd DIR] [--send TEXT | --sleep MS | --wait-for TEXT | --quiet MS | --resize COLSxROWS | --dump]... [--] COMMAND [ARGS...]"
            );
            return ExitCode::from(2);
        }
    };
    let out = match run::run(&opts) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("shim: {}: {e}", opts.program);
            return ExitCode::FAILURE;
        }
    };
    for (i, d) in out.dumps.iter().enumerate() {
        if i > 0 {
            println!("----");
        }
        print!("{d}");
    }
    if let Some(t) = &out.timed_out {
        eprintln!("shim: timed out {t}");
        return ExitCode::FAILURE;
    }
    ExitCode::from(out.exit.unwrap_or(1).clamp(0, 255) as u8)
}
