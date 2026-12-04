//! patter: a small, fast GPU terminal emulator.
//!
//! `main` reads the command line and configuration, loads the fonts, starts
//! the child, then opens the window ([`app::Term`] runs it).

#![forbid(unsafe_code)]

mod about;
mod app;
mod cli;
mod config;
mod fonts;
mod links;
mod mouse;
mod popups;

use std::sync::Arc;

use patter_platform::WindowConfig;
use patter_pty::{Pty, PtyConfig, WinSize};
use patter_session::{io, terminfo};
use patter_vt::{GridSize, Terminal};

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("patter: {msg}");
    std::process::exit(1);
}

/// The window's icon on X11 (D-138): the λ prompt at 16, 32 and 64 pixels,
/// as the Linux desktop icons draw it (`packaging/linux/icons`). macOS
/// takes the bundle's; Wayland the desktop entry's.
#[cfg(target_os = "linux")]
fn window_icon() -> Option<patter_platform::WindowIcon> {
    Some(patter_platform::WindowIcon {
        small: include_bytes!("../icon/patter-16.rgba"),
        medium: include_bytes!("../icon/patter-32.rgba"),
        big: include_bytes!("../icon/patter-64.rgba"),
    })
}

#[cfg(not(target_os = "linux"))]
fn window_icon() -> Option<patter_platform::WindowIcon> {
    None
}

fn main() {
    let cli = cli::parse(std::env::args_os().skip(1)).unwrap_or_else(|e| fail(e));
    if cli.help {
        print!("{}", cli::USAGE);
        return;
    }
    if cli.version {
        println!("{}", about::line());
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
    let (cfg, config_file, problems) = config::load(cli.config.as_deref()).unwrap_or_else(|e| fail(e));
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
    pc.env.extend(terminal_env(&term_name));
    if let Ok(exe) = std::env::current_exe()
        && let Some(path) = bundle_path(&exe, std::env::var("PATH").ok(), |p| p.is_file())
    {
        pc.env.push((String::from("PATH"), path));
    }
    pc.env.extend(debug_vars_emptied(|k| std::env::var_os(k).is_some()));
    let installed = |name: &str| std::path::Path::new("/usr/share/locale").join(name).is_dir();
    if let Some(lang) = child_locale(|k| std::env::var(k).ok(), patter_platform::system_locale(), installed) {
        pc.env.push((String::from("LANG"), lang));
    }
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
    // Linux: which of the two to try first (any other value is ignored).
    let wayland = match std::env::var("PATTER_BACKEND").as_deref() {
        Ok("wayland") => true,
        Ok("x11") => false,
        _ => cfg.backend == config::Backend::Wayland,
    };
    let class = cli.class.clone().unwrap_or_else(|| String::from("patter"));
    let window = WindowConfig {
        title: title.clone(),
        width: win_w,
        height: win_h,
        wayland,
        blocking,
        class,
        icon: window_icon(),
    };
    let about = about::Fixed { miniquad: cfg!(target_os = "linux"), term: term_name, program: pc.program.clone() };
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
        config_file,
        about,
        cli_font: cli.font.clone(),
        cli_size: cli.font_size,
        cli_class: cli.class.clone(),
        cli_geometry: cli.geometry,
        child_is_program: cli.command.as_ref().is_some_and(|c| !app::is_shell(&c[0], &patter_pty::default_shell())),
    };
    patter_platform::run(window, move |platform, gpu| Box::new(app::Term::new(platform, gpu, setup)));
    std::process::exit(0);
}

/// What the child's environment says about its terminal beyond the PTY's
/// defaults: `TERM`, and patter's own version as `TERM_PROGRAM_VERSION`
/// (the default there is the PTY crate's).
fn terminal_env(term: &str) -> Vec<(String, String)> {
    vec![(String::from("TERM"), term.to_string()), (String::from("TERM_PROGRAM_VERSION"), String::from(about::VERSION))]
}

/// `PATH` for the child when patter runs from `Patter.app` and pitter is
/// next to it there (D-92): the bundle's `Contents/MacOS` added at the end,
/// so `pitter` works in patter's shells and one installed elsewhere wins.
/// `None`: nothing to change (not in a bundle, no pitter, already there).
fn bundle_path(
    exe: &std::path::Path,
    path: Option<String>,
    exists: impl Fn(&std::path::Path) -> bool,
) -> Option<String> {
    let dir = exe.parent()?;
    if !dir.ends_with("Contents/MacOS") || !dir.parent()?.parent()?.extension().is_some_and(|e| e == "app") {
        return None;
    }
    if !exists(&dir.join("pitter")) {
        return None;
    }
    // `PATH` cannot quote a colon (a folder the Finder shows as `a/b` is
    // `a:b` on disk): such a directory would be read as two, the second
    // one relative.
    let dir = dir.to_str().filter(|d| !d.contains(':'))?;
    // No `PATH` means the system's default to a program (as to
    // `patter-pty`, looking for the shell); setting it must not take that
    // away.
    let path = path.unwrap_or_else(|| String::from(DEFAULT_PATH));
    if path.split(':').any(|p| p == dir) {
        return None;
    }
    Some(if path.is_empty() { dir.to_string() } else { format!("{path}:{dir}") })
}

/// Where programs are looked for when `PATH` is not set (`execvp`, the
/// shells, `patter-pty`).
const DEFAULT_PATH: &str = "/usr/bin:/bin";

/// patter's debugging variables (`PATTER_SCREENSHOT` writes an image when
/// the child ends, `PATTER_SHOW` opens About or Help at the start): they
/// are for the patter they were given to, not for a patter started from a
/// shell inside it or by New Window, which would write the same file or
/// open the same window.
pub const DEBUG_VARS: [&str; 2] = ["PATTER_SCREENSHOT", "PATTER_SHOW"];

/// A debugging variable's value; set to nothing is not set (what the
/// child's environment gets: [`debug_vars_emptied`]).
pub fn debug_var(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

/// What keeps the debugging variables that are `set` from the child: each
/// set to nothing (the child's environment can only be added to), which
/// [`debug_var`] reads as not set.
fn debug_vars_emptied(set: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    DEBUG_VARS.iter().filter(|k| set(k)).map(|k| (k.to_string(), String::new())).collect()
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

/// `LANG` for the child when patter inherited no locale (started from the
/// Finder, the Dock or a launcher: `ls` then shows `caf??` for `café`): the
/// system's locale in UTF-8 if it is `installed`, else `en_US.UTF-8`, else
/// `C.UTF-8`. `None` when `LC_ALL`, `LC_CTYPE` or `LANG` is set: the
/// user's choice stands, whatever it is.
fn child_locale(
    inherited: impl Fn(&str) -> Option<String>,
    system: Option<String>,
    installed: impl Fn(&str) -> bool,
) -> Option<String> {
    if ["LC_ALL", "LC_CTYPE", "LANG"].iter().any(|k| inherited(k).is_some_and(|v| !v.is_empty())) {
        return None;
    }
    // `en_US@rg=dezzzz` and `en-US` are the same locale to the C library
    // as `en_US`; anything else in the name is not a locale's.
    let system = system.map(|s| s.split('@').next().unwrap_or_default().replace('-', "_"));
    let system = system.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    let candidates = [system.map(|s| format!("{s}.UTF-8")), Some(String::from("en_US.UTF-8"))];
    Some(candidates.into_iter().flatten().find(|c| installed(c)).unwrap_or_else(|| String::from("C.UTF-8")))
}

#[cfg(test)]
mod tests {
    /// From `Patter.app` with pitter next to patter, its directory ends
    /// `PATH`; not twice, not outside a bundle, not without pitter (D-92).
    #[test]
    fn the_bundle_puts_pitter_on_the_path() {
        use std::path::Path;
        let exe = Path::new("/Applications/Patter.app/Contents/MacOS/patter");
        let dir = "/Applications/Patter.app/Contents/MacOS";
        let yes = |_: &Path| true;
        let path = Some(String::from("/usr/bin:/bin"));
        assert_eq!(super::bundle_path(exe, path.clone(), yes), Some(format!("/usr/bin:/bin:{dir}")));
        assert_eq!(super::bundle_path(exe, None, yes), Some(format!("/usr/bin:/bin:{dir}")), "no PATH: the default");
        assert_eq!(super::bundle_path(exe, Some(String::new()), yes).as_deref(), Some(dir), "an empty PATH stays so");
        assert_eq!(super::bundle_path(exe, Some(format!("/bin:{dir}")), yes), None, "already there");
        assert_eq!(super::bundle_path(exe, path.clone(), |_| false), None, "no pitter in it");
        assert_eq!(super::bundle_path(Path::new("/usr/local/bin/patter"), path.clone(), yes), None);
        assert_eq!(super::bundle_path(Path::new("/tmp/Contents/MacOS/patter"), path, yes), None, "not an .app");
    }

    /// `PATH` has no way to quote a colon, and a colon is an ordinary
    /// character in a macOS path (a folder the Finder shows as `a/b` is
    /// `a:b` on disk; a volume may be named so too). A bundle in such a
    /// place was appended whole: the shells then searched the two halves,
    /// the second one a relative directory (`b/Patter.app/Contents/MacOS`
    /// under whatever directory the shell is in), and pitter was found in
    /// neither. Such a directory cannot be on `PATH`: it is left out.
    #[test]
    fn a_bundle_directory_with_a_colon_is_not_put_on_the_path() {
        use std::path::Path;
        let exe = Path::new("/Volumes/a:b/Patter.app/Contents/MacOS/patter");
        let got = super::bundle_path(exe, Some(String::from("/usr/bin:/bin")), |_| true);
        assert_eq!(got, None, "PATH would get the relative element b/Patter.app/Contents/MacOS");
    }

    /// With no `PATH` in patter's environment the shell's `PATH` became the
    /// bundle's directory alone: the variable was unset, which leaves a
    /// program its system's default (`execvp` and the shells search
    /// `/usr/bin:/bin` then, as `patter-pty` does for the shell itself),
    /// and was then set to one directory with nothing but patter and pitter
    /// in it. The default stays in front of the bundle.
    #[test]
    fn no_path_keeps_the_default_directories_before_the_bundle() {
        use std::path::Path;
        let exe = Path::new("/Applications/Patter.app/Contents/MacOS/patter");
        let got = super::bundle_path(exe, None, |_| true);
        assert_eq!(got.as_deref(), Some("/usr/bin:/bin:/Applications/Patter.app/Contents/MacOS"));
    }

    /// The debugging variables are for the patter they were given to: a
    /// shell in it does not hand them on (a patter started from that shell
    /// wrote the same screenshot file, or opened About too). The child's
    /// environment gets each one that is set as nothing, which patter reads
    /// as not set; one that is not set is left alone.
    #[test]
    fn the_debugging_variables_are_not_the_childs() {
        let empty = |k: &str| (k.to_string(), String::new());
        assert_eq!(super::debug_vars_emptied(|_| true), [empty("PATTER_SCREENSHOT"), empty("PATTER_SHOW")]);
        assert_eq!(super::debug_vars_emptied(|k| k == "PATTER_SHOW"), [empty("PATTER_SHOW")]);
        assert_eq!(super::debug_vars_emptied(|_| false), []);
    }

    use std::path::PathBuf;

    #[test]
    fn the_child_gets_a_utf8_locale_when_none_is_inherited() {
        let none = |_: &str| None;
        let mac = |n: &str| ["en_US.UTF-8", "de_CH.UTF-8", "C.UTF-8"].contains(&n);
        let lang = |sys: &str| super::child_locale(none, Some(sys.to_string()), mac);
        assert_eq!(lang("de_CH").as_deref(), Some("de_CH.UTF-8"));
        assert_eq!(lang("de-CH@currency=EUR").as_deref(), Some("de_CH.UTF-8"));
        assert_eq!(lang("tlh_QO").as_deref(), Some("en_US.UTF-8"), "not installed");
        assert_eq!(lang("../../etc").as_deref(), Some("en_US.UTF-8"), "not a locale name");
        // No system locale and nothing known to be installed (Linux).
        assert_eq!(super::child_locale(none, None, |_| false).as_deref(), Some("C.UTF-8"));
        // A locale the user set stays, even a non-UTF-8 one; an empty value is not one.
        for key in ["LC_ALL", "LC_CTYPE", "LANG"] {
            let set = |k: &str| (k == key).then(|| String::from("C"));
            assert_eq!(super::child_locale(set, Some("de_CH".into()), mac), None, "{key}");
        }
        let empty = |k: &str| (k == "LANG").then(String::new);
        assert_eq!(super::child_locale(empty, Some("de_CH".into()), mac).as_deref(), Some("de_CH.UTF-8"));
    }

    /// One version everywhere a program can ask: the environment,
    /// XTVERSION and DA2 give the one `--version` and About show, not the
    /// library crates' own.
    #[test]
    fn programs_are_told_patters_version() {
        let env = super::terminal_env("xterm-256color");
        let get = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        assert_eq!(get("TERM"), Some("xterm-256color"));
        assert_eq!(get("TERM_PROGRAM_VERSION"), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(crate::config::Config::default().term_options().version, env!("CARGO_PKG_VERSION"));
        assert!(crate::about::line().starts_with(&format!("patter {} (", env!("CARGO_PKG_VERSION"))));
    }

    #[test]
    fn the_shell_starts_at_home_when_launched_from_the_desktop() {
        let p = |s: &str| Some(PathBuf::from(s));
        assert_eq!(super::start_dir(p("/tmp"), p("/"), p("/home/s")), p("/tmp"), "-d wins");
        assert_eq!(super::start_dir(None, p("/"), p("/home/s")), p("/home/s"), "from the Dock or Finder");
        assert_eq!(super::start_dir(None, p("/src"), p("/home/s")), None, "inherits the directory");
    }
}
