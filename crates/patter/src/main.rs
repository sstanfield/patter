//! patter: a small, fast GPU terminal emulator.
//!
//! `main` reads the command line and configuration, loads the fonts, starts
//! the child, then opens the window ([`app::Term`] runs it).

#![forbid(unsafe_code)]

mod app;
mod cli;
mod config;
mod fonts;
mod io;
mod keys;
mod links;
mod mouse;
mod popups;
mod terminfo;

use std::sync::Arc;

use patter_platform::WindowConfig;
use patter_pty::{Pty, PtyConfig, WinSize};
use patter_vt::{GridSize, Terminal};

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("patter: {msg}");
    std::process::exit(1);
}

fn main() {
    let cli = cli::parse(std::env::args_os().skip(1)).unwrap_or_else(|e| fail(e));
    if cli.help {
        print!("{}", cli::USAGE);
        return;
    }
    if cli.version {
        println!("patter {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if cli.print_default_config {
        print!("{}", config::DEFAULT_CONFIG);
        return;
    }
    if cli.install_terminfo {
        match terminfo::install() {
            Ok(dir) => println!("installed the patter terminfo entry into {}", dir.display()),
            Err(e) => fail(e),
        }
        return;
    }
    if cli.list_fonts {
        print!("{}", fonts::list());
        return;
    }

    app::handle_sigusr1();
    let (cfg, _path, problems) = config::load(cli.config.as_deref()).unwrap_or_else(|e| fail(e));
    let points = cli.font_size.unwrap_or(cfg.font_size);
    let fontset = fonts::load_set(&cfg, cli.font.as_deref()).unwrap_or_else(|e| fail(e));

    // The window's size in logical pixels, from the cells at the scale the
    // window will most likely have (corrected once it exists if not).
    let (cols, rows) = cli.geometry.unwrap_or((80, 24));
    let scale = patter_platform::initial_scale();
    let m = patter_font::Fonts::new(fontset.config(fonts::pixel_size(points, scale), &cfg)).metrics();
    let (win_w, win_h) = app::window_size(m, (cols, rows), cfg.padding, scale);

    let term = Terminal::new(GridSize::new(cols, rows), cfg.term_options());

    // Start the child now: its startup overlaps the window's.
    let size = WinSize::new(cols, rows);
    let mut pc = match (&cli.command, &cfg.shell) {
        (Some(cmd), _) => PtyConfig::command(&cmd[0], cmd[1..].iter().cloned(), size),
        (None, Some(shell)) => PtyConfig { program: shell.clone(), ..PtyConfig::shell(size) },
        (None, None) => PtyConfig::shell(size),
    };
    let term_name = cfg.term.clone().unwrap_or_else(|| terminfo::detect().to_string());
    pc.env.push((String::from("TERM"), term_name));
    pc.cwd = start_dir(
        cli.dir.clone(),
        std::env::current_dir().ok(),
        std::env::var_os("HOME").map(std::path::PathBuf::from),
    );
    let pty = Pty::spawn(&pc).unwrap_or_else(|e| fail(format!("cannot start {}: {e}", pc.program)));

    let shared = Arc::new(io::SharedLock::new(io::Shared { term, host: Default::default(), eof: false }));
    let title = cli.title.clone().unwrap_or_else(|| String::from("patter"));
    let blocking = match std::env::var("PATTER_BLOCKING").as_deref() {
        Ok("1") => Some(true),
        Ok("0") => Some(false),
        _ => None,
    };
    let backend = std::env::var("PATTER_BACKEND").unwrap_or_default();
    let wayland = match backend.as_str() {
        "wayland" => true,
        "x11" => false,
        _ => cfg.backend == config::Backend::Wayland,
    };
    // macOS: the native backend (Metal) unless asked for miniquad (OpenGL).
    let miniquad = backend == "miniquad";
    let class = cli.class.clone().unwrap_or_else(|| String::from("patter"));
    let window = WindowConfig { title: title.clone(), width: win_w, height: win_h, wayland, blocking, miniquad, class };
    let setup = app::Setup {
        cfg,
        fontset,
        points,
        shared,
        pty,
        hold: cli.hold,
        stats: cli.stats,
        title,
        grid: (cols, rows),
        config_problems: problems,
        config_path: cli.config.clone(),
        cli_font: cli.font.clone(),
        cli_size: cli.font_size,
    };
    patter_platform::run(window, move |platform, gpu| Box::new(app::Term::new(platform, gpu, setup)));
    std::process::exit(0);
}

/// Where the shell starts: `-d`, else the current directory, except `/`
/// (what an app started from the Finder, the Dock or a desktop launcher
/// gets), where the home directory is meant.
fn start_dir(
    dir: Option<std::path::PathBuf>,
    current: Option<std::path::PathBuf>,
    home: Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    match (dir, current) {
        (Some(d), _) => Some(d),
        (None, Some(c)) if c == std::path::Path::new("/") => home,
        (None, _) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    #[test]
    fn the_shell_starts_at_home_when_launched_from_the_desktop() {
        let p = |s: &str| Some(PathBuf::from(s));
        assert_eq!(super::start_dir(p("/tmp"), p("/"), p("/home/s")), p("/tmp"), "-d wins");
        assert_eq!(super::start_dir(None, p("/"), p("/home/s")), p("/home/s"), "from the Dock or Finder");
        assert_eq!(super::start_dir(None, p("/src"), p("/home/s")), None, "inherits the directory");
    }
}
