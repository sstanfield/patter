//! pitter's commands (the plan's sections 5 and 10): one enum with one text
//! form, for key bindings (`"ctrl+a %" = "split_right"`) and the command
//! line (`pitter split-right`); the default bindings; `pitter.conf`.

use std::path::{Path, PathBuf};

use patter_keys::Sequence;
use patter_session::conf::{Problem, Report, Value, one_of, want_bool, want_int, want_optional_str, want_str};

use crate::layout::Dir;
use crate::model::StatusPos;

/// What a binding or the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Split the active pane: the new one to the right.
    SplitRight,
    /// Split the active pane: the new one below.
    SplitDown,
    /// End the active pane's program and close the pane.
    ClosePane,
    /// The pane next to the active one in a direction.
    Focus(Dir),
    /// The next pane in the window, round.
    NextPane,
    /// The pane before.
    PreviousPane,
    /// The pane active before.
    LastPane,
    /// A new window.
    NewWindow,
    /// The next window, round.
    NextWindow,
    /// The window before.
    PreviousWindow,
    /// The window current before.
    LastWindow,
    /// The window with this number.
    SelectWindow(u32),
    /// Close every pane of the current window.
    KillWindow,
    /// The active pane fills the window, or no longer.
    Zoom,
    /// Move the active pane's edge in a direction by some cells.
    Resize(Dir, u16),
    /// Name the current window (empty: named by its program).
    RenameWindow(String),
    /// Name the session.
    RenameSession(String),
    /// The client leaves; the session goes on.
    Detach,
    /// End the session.
    KillSession,
    /// The leader key itself, to the program.
    SendLeader,
    /// Read `pitter.conf` again.
    ReloadConfig,
    /// Scroll the active pane back a page.
    ScrollPageUp,
    /// Forward a page.
    ScrollPageDown,
    /// Back a line.
    ScrollLineUp,
    /// Forward a line.
    ScrollLineDown,
    /// The oldest line.
    ScrollTop,
    /// The live screen.
    ScrollBottom,
    /// The prompt before the top of the view (OSC 133 marks).
    PreviousPrompt,
    /// The prompt after.
    NextPrompt,
    /// Forget the active pane's scrollback.
    ClearScrollback,
    /// Reset the active pane's terminal.
    Reset,
    /// The active pane's selection to the clipboard (OSC 52 to the terminal).
    Copy,
    /// Select all of the active pane, scrollback included.
    SelectAll,
    /// Search the active pane: a prompt in the status row.
    Find,
    /// The active pane's program asked for pitter's keys (it is a pitter
    /// too): give them to it, or keep them here (D-91).
    ToggleInner,
    /// Nothing: removes a default binding (the key goes to the program).
    None,
}

/// The names without an argument, as bindings write them.
const SIMPLE: &[(&str, Command)] = &[
    ("split_right", Command::SplitRight),
    ("split_down", Command::SplitDown),
    ("close_pane", Command::ClosePane),
    ("focus_left", Command::Focus(Dir::Left)),
    ("focus_right", Command::Focus(Dir::Right)),
    ("focus_up", Command::Focus(Dir::Up)),
    ("focus_down", Command::Focus(Dir::Down)),
    ("next_pane", Command::NextPane),
    ("previous_pane", Command::PreviousPane),
    ("last_pane", Command::LastPane),
    ("new_window", Command::NewWindow),
    ("next_window", Command::NextWindow),
    ("previous_window", Command::PreviousWindow),
    ("last_window", Command::LastWindow),
    ("kill_window", Command::KillWindow),
    ("zoom", Command::Zoom),
    ("detach", Command::Detach),
    ("kill_session", Command::KillSession),
    ("send_leader", Command::SendLeader),
    ("reload_config", Command::ReloadConfig),
    ("scroll_page_up", Command::ScrollPageUp),
    ("scroll_page_down", Command::ScrollPageDown),
    ("scroll_line_up", Command::ScrollLineUp),
    ("scroll_line_down", Command::ScrollLineDown),
    ("scroll_top", Command::ScrollTop),
    ("scroll_bottom", Command::ScrollBottom),
    ("previous_prompt", Command::PreviousPrompt),
    ("next_prompt", Command::NextPrompt),
    ("clear_scrollback", Command::ClearScrollback),
    ("reset", Command::Reset),
    ("copy", Command::Copy),
    ("select_all", Command::SelectAll),
    ("find", Command::Find),
    ("toggle_inner", Command::ToggleInner),
    ("none", Command::None),
];

/// The names that take an argument, and what it is.
const WITH_ARG: &[(&str, &str)] = &[
    ("select_window", "a number"),
    ("resize_left", "cells (default 1)"),
    ("resize_right", "cells (default 1)"),
    ("resize_up", "cells (default 1)"),
    ("resize_down", "cells (default 1)"),
    ("rename_window", "a name"),
    ("rename_session", "a name"),
];

impl Command {
    /// Every command's name (with `_`; the command line also takes `-`),
    /// and the argument it takes, if any.
    pub fn names() -> impl Iterator<Item = (&'static str, Option<&'static str>)> {
        SIMPLE.iter().map(|(n, _)| (*n, None)).chain(WITH_ARG.iter().map(|(n, a)| (*n, Some(*a))))
    }

    /// Reads `split_right`, `select_window 3`, `resize-left 5`,
    /// `rename_window "my logs"` (quotes optional for one word).
    pub fn parse(text: &str) -> Result<Command, String> {
        let text = text.trim();
        let (name, arg) = match text.split_once(char::is_whitespace) {
            Some((n, a)) => (n, a.trim()),
            None => (text, ""),
        };
        let name = name.replace('-', "_");
        if let Some((_, c)) = SIMPLE.iter().find(|(n, _)| *n == name) {
            if !arg.is_empty() {
                return Err(format!("{name} takes no argument"));
            }
            return Ok(c.clone());
        }
        let unquoted = arg.strip_prefix('"').and_then(|a| a.strip_suffix('"')).unwrap_or(arg);
        let cells = || -> Result<u16, String> {
            if arg.is_empty() {
                return Ok(1);
            }
            arg.parse::<u16>().ok().filter(|n| *n > 0).ok_or_else(|| format!("{name}: not a number of cells: {arg}"))
        };
        Ok(match name.as_str() {
            "select_window" => {
                Command::SelectWindow(arg.parse().map_err(|_| format!("select_window: not a window number: {arg:?}"))?)
            }
            "resize_left" => Command::Resize(Dir::Left, cells()?),
            "resize_right" => Command::Resize(Dir::Right, cells()?),
            "resize_up" => Command::Resize(Dir::Up, cells()?),
            "resize_down" => Command::Resize(Dir::Down, cells()?),
            "rename_window" => Command::RenameWindow(clean_name(unquoted)?),
            "rename_session" if unquoted.is_empty() => return Err(String::from("rename_session: a name is needed")),
            "rename_session" => Command::RenameSession(clean_name(unquoted)?),
            _ => {
                let names: Vec<_> = Command::names().map(|(n, _)| n).collect();
                return Err(format!("unknown command \"{name}\" ({})", names.join(", ")));
            }
        })
    }
}

/// A name for a window or session: no control characters, 64 bytes at
/// most (it is drawn in the status row and listed).
pub fn clean_name(s: &str) -> Result<String, String> {
    if s.chars().any(char::is_control) || s.len() > 64 {
        return Err(format!("bad name: {s:?}"));
    }
    Ok(s.to_string())
}

/// The default bindings: `leader` stands for the leader key. The direct
/// chords are the plan's S-3; the scroll and prompt chords are patter's own
/// (the same names and keys in both programs, S-8).
pub const DEFAULT_BINDINGS: &[(&str, &str)] = &[
    ("leader d", "detach"),
    ("leader leader", "send_leader"),
    ("leader a", "send_leader"),
    ("leader %", "split_right"),
    ("leader |", "split_right"),
    ("leader \"", "split_down"),
    ("leader -", "split_down"),
    ("leader x", "close_pane"),
    ("leader left", "focus_left"),
    ("leader right", "focus_right"),
    ("leader up", "focus_up"),
    ("leader down", "focus_down"),
    ("leader h", "focus_left"),
    ("leader l", "focus_right"),
    ("leader k", "focus_up"),
    ("leader j", "focus_down"),
    ("leader o", "next_pane"),
    ("leader ;", "last_pane"),
    ("leader z", "zoom"),
    ("leader ctrl+left", "resize_left"),
    ("leader ctrl+right", "resize_right"),
    ("leader ctrl+up", "resize_up"),
    ("leader ctrl+down", "resize_down"),
    ("leader alt+left", "resize_left 5"),
    ("leader alt+right", "resize_right 5"),
    ("leader alt+up", "resize_up 5"),
    ("leader alt+down", "resize_down 5"),
    ("leader c", "new_window"),
    ("leader n", "next_window"),
    ("leader p", "previous_window"),
    ("leader tab", "last_window"),
    ("leader &", "kill_window"),
    ("leader 1", "select_window 1"),
    ("leader 2", "select_window 2"),
    ("leader 3", "select_window 3"),
    ("leader 4", "select_window 4"),
    ("leader 5", "select_window 5"),
    ("leader 6", "select_window 6"),
    ("leader 7", "select_window 7"),
    ("leader 8", "select_window 8"),
    ("leader 9", "select_window 9"),
    ("leader r", "reload_config"),
    ("leader pageup", "scroll_page_up"),
    ("leader /", "find"),
    ("leader y", "copy"),
    ("leader i", "toggle_inner"),
    ("ctrl+shift+d", "split_right"),
    ("ctrl+shift+e", "split_down"),
    ("ctrl+shift+w", "close_pane"),
    ("ctrl+shift+t", "new_window"),
    ("ctrl+shift+]", "next_pane"),
    ("ctrl+shift+[", "previous_pane"),
    ("ctrl+shift+enter", "zoom"),
    ("ctrl+shift+o", "toggle_inner"),
    // patter's.
    ("shift+pageup", "scroll_page_up"),
    ("shift+pagedown", "scroll_page_down"),
    ("shift+home", "scroll_top"),
    ("shift+end", "scroll_bottom"),
    ("ctrl+shift+up", "scroll_line_up"),
    ("ctrl+shift+down", "scroll_line_down"),
    ("ctrl+shift+z", "previous_prompt"),
    ("ctrl+shift+x", "next_prompt"),
    ("ctrl+shift+c", "copy"),
    ("ctrl+shift+a", "select_all"),
    ("ctrl+shift+f", "find"),
];

/// Cmd chords. They reach pitter only through key pass-through (patter
/// sends Cmd only while pitter's mode 7288 is set), so they are bound on
/// every system: patter on a Mac reaches a pitter over ssh on Linux.
pub const CMD_BINDINGS: &[(&str, &str)] = &[
    ("cmd+d", "split_right"),
    ("cmd+shift+d", "split_down"),
    ("cmd+w", "close_pane"),
    ("cmd+t", "new_window"),
    ("cmd+]", "next_pane"),
    ("cmd+[", "previous_pane"),
    ("cmd+shift+enter", "zoom"),
    ("cmd+1", "select_window 1"),
    ("cmd+2", "select_window 2"),
    ("cmd+3", "select_window 3"),
    ("cmd+4", "select_window 4"),
    ("cmd+5", "select_window 5"),
    ("cmd+6", "select_window 6"),
    ("cmd+7", "select_window 7"),
    ("cmd+8", "select_window 8"),
    ("cmd+9", "select_window 9"),
    ("cmd+up", "scroll_line_up"),
    ("cmd+down", "scroll_line_down"),
    ("cmd+shift+up", "previous_prompt"),
    ("cmd+shift+down", "next_prompt"),
    ("cmd+c", "copy"),
    ("cmd+a", "select_all"),
    ("cmd+f", "find"),
];

/// The default leader.
pub const DEFAULT_LEADER: &str = "ctrl+a";

/// A binding's keys with `leader` replaced; `None` if they do not parse.
pub fn sequence(keys: &str, leader: &str) -> Option<Sequence> {
    let text: Vec<&str> = keys.split_whitespace().map(|k| if k == "leader" { leader } else { k }).collect();
    Sequence::parse(&text.join(" "))
}

/// Everything in `pitter.conf`.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The leader key, as written (`ctrl+a`).
    pub leader: String,
    /// Where the status row is.
    pub status: StatusPos,
    /// The program new panes run (default: the user's shell).
    pub shell: Option<String>,
    /// Scrollback lines per pane.
    pub scrollback_lines: usize,
    /// OSC 52 stores from programs reach the terminal.
    pub osc52: bool,
    /// pitter uses the mouse: a click focuses a pane, a drag moves a
    /// divider, the wheel scrolls a pane, a drag selects.
    pub mouse: bool,
    /// A selection made with the mouse also goes to the clipboard (it
    /// always goes to the primary selection).
    pub copy_on_select: bool,
    /// What ends a word for double-click selection (patter's setting).
    pub word_separators: String,
    /// The bindings: keys (with `leader` resolved) and what they do; later
    /// entries win.
    pub bindings: Vec<(Sequence, Command)>,
}

impl Default for Config {
    fn default() -> Config {
        let mut c = Config {
            leader: DEFAULT_LEADER.to_string(),
            status: StatusPos::Bottom,
            shell: None,
            scrollback_lines: 10_000,
            osc52: true,
            mouse: true,
            copy_on_select: false,
            word_separators: patter_vt::DEFAULT_WORD_SEPARATORS.to_string(),
            bindings: Vec::new(),
        };
        c.bindings = c.default_bindings();
        c
    }
}

impl Config {
    fn default_bindings(&self) -> Vec<(Sequence, Command)> {
        DEFAULT_BINDINGS
            .iter()
            .chain(CMD_BINDINGS)
            .map(|(k, c)| {
                (sequence(k, &self.leader).expect("default binding"), Command::parse(c).expect("default command"))
            })
            .collect()
    }

    /// The configuration from a file's text; problems are reported with
    /// their location and leave those keys at their defaults.
    pub fn from_text(text: &str) -> (Config, Vec<Problem>) {
        let (entries, mut problems) = patter_session::conf::parse(text);
        let mut cfg = Config::default();
        // The leader first: the bindings are written with it.
        for e in entries.iter().filter(|e| e.section.is_empty() && e.key == "leader") {
            match want_str(&e.value).map(str::to_string).and_then(|l| {
                patter_keys::Chord::parse(&l).map(|_| l.clone()).ok_or_else(|| format!("cannot read the key `{l}`"))
            }) {
                Ok(l) => cfg.leader = l,
                Err(msg) => problems.push(Problem { line: e.line, col: e.col, msg }),
            }
        }
        cfg.bindings = cfg.default_bindings();
        for e in &entries {
            if let Err(msg) = cfg.apply(&e.section, &e.key, &e.value) {
                problems.push(Problem { line: e.line, col: e.col, msg });
            }
        }
        problems.sort_by_key(|p| (p.line, p.col));
        (cfg, problems)
    }

    fn apply(&mut self, section: &str, key: &str, v: &Value) -> Result<(), String> {
        match (section, key) {
            ("", "leader") => {}
            ("", "status") => {
                self.status =
                    one_of(v, &[("bottom", StatusPos::Bottom), ("top", StatusPos::Top), ("off", StatusPos::Off)])?
            }
            ("", "shell") => self.shell = want_optional_str(v)?,
            ("", "scrollback_lines") => self.scrollback_lines = want_int(v, 0, 1_000_000)? as usize,
            ("", "osc52") => self.osc52 = one_of(v, &[("off", false), ("copy", true)])?,
            ("", "mouse") => self.mouse = want_bool(v)?,
            ("", "copy_on_select") => self.copy_on_select = want_bool(v)?,
            ("", "word_separators") => self.word_separators = want_str(v)?.to_string(),
            ("keybindings", keys) => {
                let seq = sequence(keys, &self.leader).ok_or_else(|| format!("cannot read the keys `{keys}`"))?;
                let cmd = Command::parse(want_str(v)?)?;
                self.bindings.push((seq, cmd));
            }
            ("", k) => return Err(format!("unknown key `{k}`")),
            (s, _) => return Err(format!("unknown section `[{s}]`")),
        }
        Ok(())
    }
}

/// Reads the configuration: `explicit`, else the first default path that
/// exists, else the defaults. Returns it, the file read, and its problems
/// as `file:line:col: message` lines.
pub fn load(explicit: Option<&Path>) -> (Config, Option<PathBuf>, Vec<String>) {
    let path = match explicit {
        Some(p) => Some(p.to_path_buf()),
        None => patter_session::conf::default_paths("pitter").into_iter().find(|p| p.is_file()),
    };
    let Some(path) = path else { return (Config::default(), None, Vec::new()) };
    let text = match patter_session::conf::read(&path) {
        Ok(t) => t,
        Err(e) => return (Config::default(), Some(path), vec![e]),
    };
    let (cfg, problems) = Config::from_text(&text);
    let report = Report { path: &path, problems: &problems }.to_string();
    (cfg, Some(path), report.lines().map(str::to_string).collect())
}

/// `pitter --print-default-config`.
pub const DEFAULT_CONFIG: &str = r##"# pitter configuration. Location: $XDG_CONFIG_HOME/pitter/pitter.conf
# (~/.config/pitter/pitter.conf); on macOS also
# ~/Library/Application Support/pitter/pitter.conf. The format is patter's.
# Every line here shows a default. Read again with `pitter reload-config`,
# the reload_config binding (leader r) or SIGUSR1 to the server.

# The key that starts a binding of several keys ("leader d").
# leader = "ctrl+a"

# The status row: "bottom", "top" or "off".
# status = "bottom"

# The program new panes run ("" : your login shell).
# shell = ""

# Lines of scrollback per pane.
# scrollback_lines = 10000

# Programs may copy to the clipboard through the terminal (OSC 52):
# "copy" passes their copies on to it, "off" drops them.
# osc52 = "copy"

# pitter takes the mouse: a click focuses a pane, dragging a divider
# resizes, the wheel scrolls a pane, dragging selects in a pane (double
# click: words, triple: lines, Alt: a block); programs that ask for the
# mouse still get it, and Shift takes it back. In terminals other than
# patter and xterm, Shift+drag selects the terminal's own text.
# mouse = true

# A selection made with the mouse also goes to the clipboard, not only to
# the primary selection (both through OSC 52: the terminal must allow it).
# copy_on_select = false

# What ends a word for double-click selection.
# word_separators = " \t`'\"()[]{}<>|,;│"

# [keybindings]: keys = "command". `leader` is the leader key; "none"
# removes a default binding. Commands with an argument: "select_window 3",
# "resize_left 5", "rename_window name".
# [keybindings]
# "leader d" = "detach"
# "leader %" = "split_right"
# "ctrl+shift+d" = "split_right"
# A pitter running in a pane that asked for the keys gets the chords bound
# here by themselves; toggle_inner keeps them here (leader keys stay here).
# "ctrl+shift+o" = "toggle_inner"
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use patter_keys::Chord;

    #[test]
    fn commands_parse() {
        assert_eq!(Command::parse("split-right"), Ok(Command::SplitRight));
        assert_eq!(Command::parse(" select_window 3 "), Ok(Command::SelectWindow(3)));
        assert_eq!(Command::parse("resize-left"), Ok(Command::Resize(Dir::Left, 1)));
        assert_eq!(Command::parse("resize_up 5"), Ok(Command::Resize(Dir::Up, 5)));
        assert_eq!(Command::parse("rename_window \"my logs\""), Ok(Command::RenameWindow("my logs".into())));
        assert_eq!(Command::parse("rename_window"), Ok(Command::RenameWindow(String::new())));
        assert!(Command::parse("rename_session").is_err());
        assert!(Command::parse("rename_window a\x1bb").is_err());
        assert!(Command::parse("zoom 3").is_err());
        assert!(Command::parse("select_window x").is_err());
        assert!(Command::parse("resize_left 0").is_err());
        assert!(Command::parse("splat").unwrap_err().contains("split_right"));
        // Every name reads.
        for (n, arg) in Command::names() {
            let text = if arg.is_some() { format!("{n} 2") } else { n.to_string() };
            assert!(Command::parse(&text).is_ok(), "{text}");
        }
    }

    #[test]
    fn config_reads_and_reports() {
        let (c, p) = Config::from_text(
            "leader = \"ctrl+b\"\nstatus = \"top\"\nmouse = false\nosc52 = \"off\"\nscrollback_lines = 50\n\
             copy_on_select = true\nbogus = 1\n[keybindings]\n\"leader v\" = \"split_right\"\n\
             \"ctrl+shift+d\" = \"none\"\n\"leader q\" = \"fly\"\n",
        );
        assert_eq!(c.leader, "ctrl+b");
        assert_eq!(c.status, StatusPos::Top);
        assert!(!c.mouse && !c.osc52);
        assert_eq!(c.scrollback_lines, 50);
        assert_eq!(p.iter().map(|p| p.line).collect::<Vec<_>>(), vec![7, 11]);
        let find = |s: &str| {
            let seq = Sequence::parse(s).unwrap();
            c.bindings.iter().rev().find(|(k, _)| *k == seq).map(|(_, c)| c.clone())
        };
        // The defaults are written with the leader in place.
        assert_eq!(find("ctrl+b d"), Some(Command::Detach));
        assert_eq!(find("ctrl+a d"), None);
        assert_eq!(find("ctrl+b ctrl+b"), Some(Command::SendLeader));
        assert_eq!(find("ctrl+b v"), Some(Command::SplitRight));
        assert_eq!(find("ctrl+shift+d"), Some(Command::None));
        let (c, p) = Config::from_text("leader = \"ctrl+\"\n");
        assert_eq!(c.leader, DEFAULT_LEADER);
        assert_eq!(p.len(), 1);
        // The default file reads with no problem and sets nothing.
        let (c, p) = Config::from_text(DEFAULT_CONFIG);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(c, Config::default());
    }

    #[test]
    fn every_default_binding_reads() {
        for (k, c) in DEFAULT_BINDINGS.iter().chain(CMD_BINDINGS) {
            assert!(sequence(k, DEFAULT_LEADER).is_some(), "{k}");
            assert!(Command::parse(c).is_ok(), "{c}");
        }
        assert_eq!(sequence("leader %", "ctrl+a").unwrap().0[1], Chord::parse("%").unwrap());
    }
}
