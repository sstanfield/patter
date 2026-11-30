//! The command line (`PLAN.md` 11.1), st's flags as the model.

use std::path::PathBuf;

/// What the command line asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cli {
    /// `-e cmd args...`: run this instead of the shell.
    pub command: Option<Vec<String>>,
    /// `-t title`.
    pub title: Option<String>,
    /// `-c class` (the X11 window class; accepted, not yet applied: miniquad sets it).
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
  -t title               window title
  -c class               window class (X11)
  -d dir                 working directory
  -f font                font family or file
  -s size                font size in points
  -g COLSxROWS           initial size in cells (default 80x24)
      --config path      configuration file
      --hold             keep the window open after the command exits
      --stats            print frame timings to stderr every second
      --install-terminfo install the patter terminfo entry into ~/.terminfo
      --print-default-config
                         print a commented configuration file
      --list-fonts       print the fonts found on this system
  -v, --version          print the version
  -h, --help             print this help
";

/// Parses the arguments (without the program name).
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-e" => {
                let rest: Vec<String> = it.by_ref().collect();
                if rest.is_empty() {
                    return Err(String::from("-e needs a command"));
                }
                cli.command = Some(rest);
            }
            "-t" | "-T" | "--title" => cli.title = Some(value(&arg)?),
            "-c" | "--class" => cli.class = Some(value(&arg)?),
            "-d" | "--dir" => cli.dir = Some(PathBuf::from(value(&arg)?)),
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
            "--config" => cli.config = Some(PathBuf::from(value(&arg)?)),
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
        parse(args.iter().map(|s| s.to_string()))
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
}
