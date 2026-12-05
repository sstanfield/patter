//! The command line (`PLAN.md` 11.1), st's flags as the model.

use std::path::PathBuf;

/// What the command line asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cli {
    /// `-e cmd args...`: run this instead of the shell.
    pub command: Option<Vec<String>>,
    /// `-t title`.
    pub title: Option<String>,
    /// `-c class`: the window class on X11, the app id on Wayland (default `patter`).
    pub class: Option<String>,
    /// `-d dir`: working directory.
    pub dir: Option<PathBuf>,
    /// `-f font`: a family name or a path.
    pub font: Option<String>,
    /// `-s size`: font size in points.
    pub font_size: Option<f32>,
    /// `-g COLSxROWS`.
    pub geometry: Option<(u16, u16)>,
    /// `--config path`.
    pub config: Option<PathBuf>,
    /// `--hold`: keep the window after the child exits.
    pub hold: bool,
    /// `--stats`: print frame and parse statistics to stderr once a second.
    pub stats: bool,
    /// `--install-terminfo`.
    pub install_terminfo: bool,
    /// `--print-default-config`.
    pub print_default_config: bool,
    /// `--list-fonts`: print the fonts discovery found.
    pub list_fonts: bool,
    /// `--version`.
    pub version: bool,
    /// `--help`.
    pub help: bool,
}

/// The `--help` text.
pub const USAGE: &str = "\
usage: patter [options] [-e command [args...]]

  -e command [args...]   run command instead of the shell (must be last)
  -t, --title title      window title (also -T)
  -c, --class class      window class (X11) or app id (Wayland)
  -d, --dir dir          working directory
  -f, --font font        font family or file
  -s, --font-size size   font size in points
  -g, --geometry COLSxROWS
                         initial size in cells (default 80x24)
      --config path      configuration file
      --hold             keep the window open after the command exits
      --stats            print frame timings and throughput to stderr every second
      --install-terminfo install the patter terminfo entry into ~/.terminfo
      --print-default-config
                         print a commented configuration file
      --list-fonts       print the fonts found on this system
  -v, --version          print the version
  -h, --help             print this help
";

/// Parses the arguments (without the program name).
/// Parses the arguments (without the program name). Paths may be any bytes
/// (`-d`, `--config`); everything else must be UTF-8, and is an error, not a
/// panic, otherwise.
pub fn parse(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut it = args.into_iter();
    let utf8 = |s: std::ffi::OsString| s.into_string().map_err(|s| format!("not valid UTF-8: {}", s.to_string_lossy()));
    while let Some(arg) = it.next() {
        let arg = utf8(arg)?;
        let mut path = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        if matches!(arg.as_str(), "-d" | "--dir" | "--config") {
            let p = PathBuf::from(path(&arg)?);
            if arg == "--config" {
                cli.config = Some(p);
            } else {
                cli.dir = Some(p);
            }
            continue;
        }
        if arg == "-e" {
            let rest = it.by_ref().map(utf8).collect::<Result<Vec<String>, String>>()?;
            if rest.is_empty() {
                return Err(String::from("-e needs a command"));
            }
            cli.command = Some(rest);
            continue;
        }
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value")).and_then(utf8);
        match arg.as_str() {
            "-t" | "-T" | "--title" => cli.title = Some(value(&arg)?),
            "-c" | "--class" => cli.class = Some(value(&arg)?),
            "-f" | "--font" => cli.font = Some(value(&arg)?),
            "-s" | "--font-size" => {
                let v = value(&arg)?;
                let size: f32 = v.parse().map_err(|_| format!("{arg}: not a number: {v}"))?;
                if !(size.is_finite() && (1.0..=500.0).contains(&size)) {
                    return Err(format!("{arg}: size out of range: {v}"));
                }
                cli.font_size = Some(size);
            }
            "-g" | "--geometry" => {
                let v = value(&arg)?;
                cli.geometry = Some(parse_geometry(&v).ok_or_else(|| format!("{arg}: expected COLSxROWS, got {v}"))?);
            }
            "--hold" => cli.hold = true,
            "--stats" => cli.stats = true,
            "--install-terminfo" => cli.install_terminfo = true,
            "--print-default-config" => cli.print_default_config = true,
            "--list-fonts" => cli.list_fonts = true,
            "-v" | "--version" => cli.version = true,
            "-h" | "--help" => cli.help = true,
            other => return Err(format!("unknown option: {other} (patter --help)")),
        }
    }
    Ok(cli)
}

/// `COLSxROWS`, both 1 to 1000.
fn parse_geometry(s: &str) -> Option<(u16, u16)> {
    let (c, r) = s.split_once(['x', 'X'])?;
    let (c, r): (u16, u16) = (c.parse().ok()?, r.parse().ok()?);
    ((1..=1000).contains(&c) && (1..=1000).contains(&r)).then_some((c, r))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Cli, String> {
        parse(args.iter().map(std::ffi::OsString::from))
    }

    #[test]
    fn flags_and_command() {
        let c = p(&["-t", "hi", "-g", "100x30", "--hold", "-e", "vim", "-u", "NONE"]).unwrap();
        assert_eq!(c.title.as_deref(), Some("hi"));
        assert_eq!(c.geometry, Some((100, 30)));
        assert!(c.hold);
        // Everything after -e belongs to the command, even options.
        assert_eq!(c.command, Some(vec!["vim".into(), "-u".into(), "NONE".into()]));
        let c = p(&["-e", "sh", "-t", "x"]).unwrap();
        assert_eq!(c.command.unwrap(), ["sh", "-t", "x"]);
        assert_eq!(c.title, None);
    }

    #[test]
    fn errors() {
        assert!(p(&["-e"]).is_err());
        assert!(p(&["-t"]).is_err());
        assert!(p(&["-g", "80"]).is_err());
        assert!(p(&["-g", "0x24"]).is_err());
        assert!(p(&["-s", "huge"]).is_err());
        assert!(p(&["-s", "NaN"]).is_err());
        assert!(p(&["--bogus"]).is_err());
        assert_eq!(p(&["-s", "13.5"]).unwrap().font_size, Some(13.5));
    }

    /// Arguments that are not UTF-8: a path is kept as it is, anything else
    /// is an error (it once panicked before parsing).
    #[cfg(unix)]
    #[test]
    fn non_utf8_arguments() {
        use std::os::unix::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_vec(vec![b'/', b't', 0xff]);
        let cli = parse([std::ffi::OsString::from("-d"), bad.clone()]).unwrap();
        assert_eq!(cli.dir.unwrap().as_os_str(), bad.as_os_str());
        assert!(parse([std::ffi::OsString::from("-t"), bad.clone()]).is_err());
        assert!(parse([std::ffi::OsString::from("-e"), std::ffi::OsString::from("ls"), bad]).is_err());
    }
}
