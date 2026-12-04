//! pitter's commands (the plan's sections 5 and 10): one enum with one text
//! form, for key bindings (`"ctrl+a %" = "split_right"`) and the command
//! line (`pitter split-right`); the default bindings; `pitter.conf`.

use std::path::{Path, PathBuf};

use patter_keys::Sequence;
use patter_session::conf::{Problem, Report, Value, one_of, want_bool, want_int, want_optional_str, want_str};

use patter_vt::Color;

use crate::compose::Colors;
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
    /// The current window changes places (and numbers) with the one before
    /// it.
    SwapWindowLeft,
    /// The same with the one after it.
    SwapWindowRight,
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
    /// Copy mode in the active pane: keys move a cursor over its screen and
    /// scrollback, and select (vi's keys; D-94).
    CopyMode,
    /// The active pane's program asked for pitter's keys (it is a pitter
    /// too): give them to it, or keep them here (D-91).
    ToggleInner,
    /// Paste pitter's last selection (what a middle click pastes) into the
    /// active pane.
    PasteSelection,
    /// The menu, in the middle of the terminal (D-129).
    Menu,
    /// The Help: every key as bound now, the mouse, copy mode.
    Help,
    /// About pitter: its version, the server, this terminal.
    About,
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
    ("swap_window_left", Command::SwapWindowLeft),
    ("swap_window_right", Command::SwapWindowRight),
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
    ("copy_mode", Command::CopyMode),
    ("toggle_inner", Command::ToggleInner),
    ("paste_selection", Command::PasteSelection),
    ("menu", Command::Menu),
    ("help", Command::Help),
    ("about", Command::About),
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
            "rename_session" => Command::RenameSession(clean_session_name(unquoted)?),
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

/// A session's name: a [`clean_name`] that cannot be read as another
/// target (`name:window`, `%pane`). A session called `a:1` could not be
/// told from window 1 of session `a`: `kill -t a:1` ended `a`.
pub fn clean_session_name(s: &str) -> Result<String, String> {
    let name = clean_name(s)?;
    if name.contains(':') || name.starts_with('%') {
        return Err(format!("bad session name: {s:?} (`:` and a leading `%` name windows and panes)"));
    }
    Ok(name)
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
    ("leader <", "swap_window_left"),
    ("leader >", "swap_window_right"),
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
    ("leader [", "copy_mode"),
    ("leader y", "copy"),
    ("leader i", "toggle_inner"),
    ("leader m", "menu"),
    ("leader ?", "help"),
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

/// The most files a configuration's includes read, in all.
const INCLUDES: usize = 64;

/// The values each included file gave: section, key and value by file.
/// Not compared (two configurations are equal by what they set).
#[derive(Clone, Debug, Default)]
pub struct Included(Vec<(PathBuf, String, String, Value)>);

impl PartialEq for Included {
    fn eq(&self, _: &Included) -> bool {
        true
    }
}

impl Included {
    /// What `path` gave, in order.
    fn of(&self, path: &Path) -> Vec<(String, String, Value)> {
        self.0.iter().filter(|(p, ..)| p == path).map(|(_, s, k, v)| (s.clone(), k.clone(), v.clone())).collect()
    }
}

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
    /// The file's lines that applied (a reload keeps their values for
    /// lines with problems).
    pub applied: patter_session::conf::Applied,
    /// What each included file gave (a reload that cannot read one keeps
    /// its values).
    pub included: Included,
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
    /// Lines the wheel scrolls a pane per notch (patter's setting).
    pub wheel_lines: usize,
    /// The bindings: keys (with `leader` resolved) and what they do; later
    /// entries win.
    pub bindings: Vec<(Sequence, Command)>,
    /// How long a lone ESC from the terminal may be the start of a key's
    /// sequence before it is the Escape key.
    pub escape_time: std::time::Duration,
    /// `TERM` for programs in panes (default: `patter` when its terminfo
    /// entry is installed, else `xterm-256color`).
    pub term: Option<String>,
    /// The colors the terminal is drawn in: found out, or as set.
    pub terminal_colors: TerminalColors,
    /// After a window closes, the others are numbered again from 1.
    pub renumber_windows: bool,
    /// `[colors]`.
    pub colors: Colors,
}

/// `terminal_colors`: what pitter's terminal can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalColors {
    /// From `TERM`, `COLORTERM` and the terminal's answer to XTVERSION.
    Auto,
    /// 24-bit colors.
    True,
    /// 256 colors.
    C256,
    /// 16 colors.
    C16,
}

impl Default for Config {
    fn default() -> Config {
        let mut c = Config {
            leader: DEFAULT_LEADER.to_string(),
            applied: Default::default(),
            included: Default::default(),
            status: StatusPos::Bottom,
            shell: None,
            scrollback_lines: 10_000,
            osc52: true,
            mouse: true,
            copy_on_select: false,
            word_separators: patter_vt::DEFAULT_WORD_SEPARATORS.to_string(),
            wheel_lines: 3,
            bindings: Vec::new(),
            escape_time: std::time::Duration::from_millis(20),
            term: None,
            terminal_colors: TerminalColors::Auto,
            renumber_windows: false,
            colors: Colors::default(),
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
            // Never a panic for what a file says: the server reads it again
            // while it holds every session (a test reads every default).
            .filter_map(|(k, c)| Some((sequence(k, &self.leader)?, Command::parse(c).ok()?)))
            .collect()
    }

    /// The configuration from a file's text; problems are reported with
    /// their location and leave those keys at their defaults. An `include`
    /// is read relative to the working directory (there is no file to be
    /// relative to): see [`Config::from_file_text`].
    pub fn from_text(text: &str) -> (Config, Vec<Problem>) {
        Config::from_file_text(text, None)
    }

    /// The same for the text of a file in `dir`: `include = "file"`
    /// (relative to `dir`, `~/` for the home directory) reads another
    /// file's settings at that point, as tmux's `source` (themes).
    pub fn from_file_text(text: &str, dir: Option<&Path>) -> (Config, Vec<Problem>) {
        Config::reloaded(text, dir, None)
    }

    /// The same on a reload over `old`: a line with a problem keeps the
    /// value `old` had from its file for that key (not the default), and
    /// says so.
    pub fn reloaded(text: &str, dir: Option<&Path>, old: Option<&Config>) -> (Config, Vec<Problem>) {
        let (entries, mut problems) = patter_session::conf::parse(text);
        let mut cfg = Config::default();
        // The leader first: the bindings are written with it.
        for e in entries.iter().filter(|e| e.section.is_empty() && e.key == "leader") {
            // One chord in one word: the bindings are written `leader x`,
            // split at blanks (`"ctrl+ "` read as a chord, the bindings
            // with it did not, and the server ended there).
            match want_str(&e.value).map(str::to_string).and_then(|l| {
                let one = !l.chars().any(char::is_whitespace) && patter_keys::Chord::parse(&l).is_some();
                if one {
                    Ok(l)
                } else {
                    Err(format!("cannot read the key `{l}` (one key, as `ctrl+a` or `ctrl+space`)"))
                }
            }) {
                Ok(l) => {
                    cfg.leader = l;
                    cfg.applied.record("", "leader", &e.value);
                }
                Err(mut msg) => {
                    if let Some(o) = old.filter(|o| o.applied.last("", "leader").is_some()) {
                        cfg.leader = o.leader.clone();
                        cfg.applied.record("", "leader", &Value::Str(o.leader.clone()));
                        msg.push_str(patter_session::conf::KEPT);
                    }
                    problems.push(Problem { line: e.line, col: e.col, msg });
                }
            }
        }
        cfg.bindings = cfg.default_bindings();
        let mut reads = 0;
        for e in &entries {
            let r = if e.section.is_empty() && e.key == "include" {
                cfg.include(&e.value, dir, 0, old, &mut reads)
            } else if e.section.is_empty() && e.key == "leader" {
                Ok(())
            } else {
                cfg.apply_or_keep(&e.section, &e.key, &e.value, old)
            };
            if let Err(msg) = r {
                problems.push(Problem { line: e.line, col: e.col, msg });
            }
        }
        problems.sort_by_key(|p| (p.line, p.col));
        (cfg, problems)
    }

    /// Applies a line and records it; if it has a problem, the value `old`
    /// had for the key from its file applies instead (a reload).
    fn apply_or_keep(&mut self, section: &str, key: &str, v: &Value, old: Option<&Config>) -> Result<(), String> {
        match self.apply(section, key, v) {
            Ok(()) => {
                self.applied.record(section, key, v);
                Ok(())
            }
            Err(mut msg) => {
                if let Some(prev) = old.and_then(|o| o.applied.last(section, key))
                    && self.apply(section, key, prev).is_ok()
                {
                    self.applied.record(section, key, prev);
                    msg.push_str(patter_session::conf::KEPT);
                }
                Err(msg)
            }
        }
    }

    /// Applies the files `v` names (a string or a list), relative to `dir`;
    /// their problems come back as one message. At most [`INCLUDES`] files
    /// are read in all (`reads` counts them):
    /// a file that names itself a hundred times was read a million times
    /// at a depth of four.
    fn include(
        &mut self,
        v: &Value,
        dir: Option<&Path>,
        depth: usize,
        old: Option<&Config>,
        reads: &mut usize,
    ) -> Result<(), String> {
        let names: Vec<String> = match v {
            Value::List(items) => items.iter().map(|i| want_str(i).map(str::to_string)).collect::<Result<_, _>>()?,
            v => vec![want_str(v)?.to_string()],
        };
        if depth >= 4 {
            return Err(String::from("include: files include each other too deep"));
        }
        let mut msgs = Vec::new();
        for name in names {
            let path = match (name.strip_prefix("~/"), dir) {
                (Some(rest), _) => {
                    // Without an absolute HOME the name stays as written,
                    // and reading it is a reported problem.
                    patter_session::conf::home().map_or_else(|| PathBuf::from(&name), |h| h.join(rest))
                }
                (None, Some(d)) => d.join(&name),
                (None, None) => PathBuf::from(&name),
            };
            if *reads >= INCLUDES {
                msgs.push(format!("include: more than {INCLUDES} files in all; {} and after not read", path.display()));
                break;
            }
            *reads += 1;
            let text = match patter_session::conf::read(&path) {
                Ok(t) => t,
                Err(mut e) => {
                    // A reload keeps what the file gave, as it keeps a
                    // main file that cannot be read.
                    let gave = old.map(|o| o.included.of(&path)).unwrap_or_default();
                    if !gave.is_empty() {
                        for (s, k, v) in gave {
                            if self.apply(&s, &k, &v).is_ok() {
                                self.applied.record(&s, &k, &v);
                                self.included.0.push((path.clone(), s, k, v));
                            }
                        }
                        e.push_str(&patter_session::conf::KEPT.replace("value", "file's values"));
                    }
                    msgs.push(format!("include: {e}"));
                    continue;
                }
            };
            let (entries, problems) = patter_session::conf::parse(&text);
            let mut bad: Vec<String> = problems.iter().map(|p| format!("{}:{}: {}", p.line, p.col, p.msg)).collect();
            for e in &entries {
                let r = match (e.section.as_str(), e.key.as_str()) {
                    ("", "include") => self.include(&e.value, path.parent(), depth + 1, old, reads),
                    ("", "leader") => Err(String::from("`leader` must be in the main file")),
                    (s, k) => {
                        let r = self.apply_or_keep(s, k, &e.value, old);
                        if r.is_ok() {
                            self.included.0.push((path.clone(), s.to_string(), k.to_string(), e.value.clone()));
                        }
                        r
                    }
                };
                if let Err(m) = r {
                    bad.push(format!("{}:{}: {m}", e.line, e.col));
                }
            }
            if !bad.is_empty() {
                msgs.push(format!("in {}: {}", path.display(), bad.join("; ")));
            }
        }
        if msgs.is_empty() { Ok(()) } else { Err(msgs.join("; ")) }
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
            ("", "wheel_lines") => self.wheel_lines = want_int(v, 1, 100)? as usize,
            ("", "escape_time") => self.escape_time = std::time::Duration::from_millis(want_int(v, 0, 2000)? as u64),
            ("", "term") => self.term = want_optional_str(v)?,
            ("", "terminal_colors") => {
                self.terminal_colors = one_of(
                    v,
                    &[
                        ("auto", TerminalColors::Auto),
                        ("truecolor", TerminalColors::True),
                        ("256", TerminalColors::C256),
                        ("16", TerminalColors::C16),
                    ],
                )?
            }
            ("", "renumber_windows") => self.renumber_windows = want_bool(v)?,
            ("colors", k) => {
                let c = want_term_color(v)?;
                let o = &mut self.colors;
                let slot: &mut Color = match k {
                    "status_foreground" => &mut o.status.0,
                    "status_background" => &mut o.status.1,
                    "divider_foreground" => &mut o.divider.0,
                    "divider_background" => &mut o.divider.1,
                    "active_divider_foreground" => &mut o.active_divider.0,
                    "active_divider_background" => &mut o.active_divider.1,
                    "find_foreground" => &mut o.find.0,
                    "find_background" => &mut o.find.1,
                    "find_current_foreground" => &mut o.find_current.0,
                    "find_current_background" => &mut o.find_current.1,
                    "foreground" => &mut o.pane.0,
                    "background" => &mut o.pane.1,
                    _ => {
                        let opt = match k {
                            "window_foreground" => &mut o.window.0,
                            "window_background" => &mut o.window.1,
                            "current_window_foreground" => &mut o.current_window.0,
                            "current_window_background" => &mut o.current_window.1,
                            "message_foreground" => &mut o.message.0,
                            "message_background" => &mut o.message.1,
                            "selection_foreground" => &mut o.selection.0,
                            "selection_background" => &mut o.selection.1,
                            "inactive_foreground" => &mut o.inactive_pane.0,
                            "inactive_background" => &mut o.inactive_pane.1,
                            "menu_foreground" => &mut o.menu.0,
                            "menu_background" => &mut o.menu.1,
                            "menu_selected_foreground" => &mut o.menu_selected.0,
                            "menu_selected_background" => &mut o.menu_selected.1,
                            "menu_border_foreground" => &mut o.menu_border.0,
                            "menu_border_background" => &mut o.menu_border.1,
                            _ => return Err(format!("unknown color `{k}`")),
                        };
                        *opt = Some(c);
                        return Ok(());
                    }
                };
                *slot = c;
            }
            ("keybindings", keys) => {
                let seq = sequence(keys, &self.leader).ok_or_else(|| format!("cannot read the keys `{keys}`"))?;
                let cmd = Command::parse(want_str(v)?)?;
                // The leader alone, bound: a key is looked up on its own
                // first, so every `leader ...` would be hidden, silently.
                if seq.0.len() == 1 && sequence("leader", &self.leader).is_some_and(|l| l == seq) {
                    return Err(format!(
                        "`{keys}` is the leader: bound alone it would hide every `leader ...` key \
                         (bind `leader leader`, or choose another leader)"
                    ));
                }
                self.bindings.push((seq, cmd));
            }
            ("", k) => return Err(format!("unknown key `{k}`")),
            (s, _) => return Err(format!("unknown section `[{s}]`")),
        }
        Ok(())
    }
}

/// A color in `[colors]`: `"#rrggbb"`, a palette number 0 to 255 (or
/// `"colour136"`, as tmux writes it), one of the 16 names (`"red"`,
/// `"bright_blue"`), or `"default"` (the terminal's own).
pub fn want_term_color(v: &Value) -> Result<Color, String> {
    const NAMES: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
    if let Value::Int(n) = v {
        return u8::try_from(*n).map(Color::indexed).map_err(|_| format!("a palette number is 0 to 255, not {n}"));
    }
    let s = want_str(v)?;
    let l = s.to_ascii_lowercase();
    if l == "default" {
        return Ok(Color::DEFAULT);
    }
    if l.starts_with('#') {
        let rgb = patter_session::conf::want_color(v)?;
        return Ok(Color::rgb(rgb.r, rgb.g, rgb.b));
    }
    if let Some(n) = l.strip_prefix("colour").or_else(|| l.strip_prefix("color"))
        && let Ok(i) = n.parse::<u8>()
    {
        return Ok(Color::indexed(i));
    }
    let (bright, base) = match l.strip_prefix("bright_").or_else(|| l.strip_prefix("bright")) {
        Some(b) => (8, b),
        None => (0, l.as_str()),
    };
    match NAMES.iter().position(|n| *n == base) {
        Some(i) => Ok(Color::indexed(i as u8 + bright)),
        None => {
            Err(format!("expected a color (\"#rrggbb\", 0 to 255, a name such as \"red\", \"default\"), found \"{s}\""))
        }
    }
}

/// Reads the configuration: `explicit`, else the first default path that
/// exists, else the defaults. Returns it, the file read, and its problems
/// as `file:line:col: message` lines.
pub fn load(explicit: Option<&Path>) -> (Config, Option<PathBuf>, Vec<String>) {
    reload(explicit, None)
}

/// [`load`] on a reload over `old`: a line with a problem keeps its key's
/// value in `old`, and a file that cannot be read changes nothing.
pub fn reload(explicit: Option<&Path>, old: Option<&Config>) -> (Config, Option<PathBuf>, Vec<String>) {
    let path = match explicit {
        Some(p) => Some(p.to_path_buf()),
        None => patter_session::conf::default_paths("pitter").into_iter().find(|p| p.is_file()),
    };
    let Some(path) = path else { return (Config::default(), None, Vec::new()) };
    let text = match patter_session::conf::read(&path) {
        Ok(t) => t,
        Err(e) => {
            let cfg = old.cloned().unwrap_or_default();
            let e = if old.is_some() {
                format!("{e}{}", patter_session::conf::KEPT.replace("value", "configuration"))
            } else {
                e
            };
            return (cfg, Some(path), vec![e]);
        }
    };
    let (cfg, problems) = Config::reloaded(&text, path.parent(), old);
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

# Lines the wheel scrolls a pane per notch (its scrollback, copy mode, the
# arrows sent to a full-screen program). A program that takes the mouse
# gets the wheel itself.
# wheel_lines = 3

# Milliseconds a lone ESC from the terminal may be the start of a key's
# sequence before it is the Escape key (tmux's escape-time). Terminals that
# report keys in the kitty protocol (patter, kitty) never send a lone ESC.
# escape_time = 20

# TERM for programs in panes ("": "patter" if its terminfo entry is
# installed, else "xterm-256color").
# term = ""

# What the terminal can show: "auto" (from TERM, COLORTERM and what the
# terminal says it is when asked), "truecolor", "256" or "16".
# terminal_colors = "auto"

# After a window closes, the others are numbered again from 1.
# renumber_windows = false

# Other files' settings, read at this point (a theme): a name relative to
# this file's directory, "~/" for your home, or a list of names.
# include = "solarized-dark.conf"

# [colors]: "#rrggbb", a palette number 0 to 255 (or "colour136"), a name
# ("red", "bright_blue"), or "default" (the terminal's own). Each has a
# _foreground and a _background: status (the status row), window (the
# windows' labels; else the status row's), current_window (bold; else
# window's), message (messages and the find prompt; else the status
# row's), divider, active_divider (along the active pane), selection
# (else reverse video), find and find_current (matches). foreground and
# background are the panes' own default colors (and what programs asking
# are told); inactive_foreground and inactive_background the same for the
# panes but the active one. menu (the menu, Help and About; else the
# panes'), menu_selected (its selected entry; else the status row's) and
# menu_border (their edges; else the active divider's).
# [colors]
# status_foreground = 0
# status_background = 2
# divider_foreground = "default"
# active_divider_foreground = 2
# find_foreground = 0
# find_background = 3
# find_current_foreground = 15
# find_current_background = 1
# foreground = "default"
# background = "default"

# [keybindings]: keys = "command". `leader` is the leader key; "none"
# removes a default binding. Commands with an argument: "select_window 3",
# "resize_left 5", "rename_window name".
# [keybindings]
# "leader d" = "detach"
# "leader %" = "split_right"
# "ctrl+shift+d" = "split_right"
# "alt+l" = "next_window"
# "ctrl+t" = "new_window"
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

    /// `[colors]` (D-93): every entry, in each form a color takes; the
    /// labels and messages fall back to the status row's colors.
    #[test]
    fn colors_read() {
        let (c, p) = Config::from_text(
            "[colors]\nstatus_foreground = \"#b58900\"\nstatus_background = \"#073642\"\n\
             window_foreground = 244\ncurrent_window_foreground = \"colour166\"\n\
             divider_foreground = \"bright_black\"\nactive_divider_foreground = \"brightblue\"\n\
             divider_background = \"default\"\nselection_background = \"blue\"\n\
             background = \"#002b36\"\ninactive_background = \"#073642\"\n\
             message_foreground = \"Red\"\nfind_background = \"color3\"\n\
             nothing = \"#000000\"\nforeground = \"#12345\"\nfind_foreground = 300\n",
        );
        let k = &c.colors;
        let rgb = |r, g, b| Color::rgb(r, g, b);
        assert_eq!(k.status, (rgb(0xb5, 0x89, 0), rgb(7, 0x36, 0x42)));
        assert_eq!(k.window(), (Color::indexed(244), rgb(7, 0x36, 0x42)), "the background from the status row");
        assert_eq!(k.current_window(), (Color::indexed(166), rgb(7, 0x36, 0x42)));
        assert_eq!(k.divider, (Color::indexed(8), Color::DEFAULT));
        assert_eq!(k.active_divider.0, Color::indexed(12));
        assert_eq!(k.selection, (None, Some(Color::indexed(4))));
        assert_eq!(k.pane(true), (Color::DEFAULT, rgb(0, 0x2b, 0x36)));
        assert_eq!(k.pane(false), (Color::DEFAULT, rgb(7, 0x36, 0x42)));
        assert_eq!(k.message(), (Color::indexed(1), rgb(7, 0x36, 0x42)));
        assert_eq!(k.find.1, Color::indexed(3));
        let msgs: Vec<_> = p.iter().map(|p| (p.line, p.msg.as_str())).collect();
        assert_eq!(msgs.len(), 3, "{msgs:?}");
        assert!(msgs[0].1.contains("unknown color `nothing`"), "{msgs:?}");
        assert!(msgs[1].1.contains("#rrggbb"), "{msgs:?}");
        assert!(msgs[2].1.contains("0 to 255"), "{msgs:?}");
    }

    /// `wheel_lines`: 1 to 100, 3 unless set.
    #[test]
    fn wheel_lines_read() {
        let (c, p) = Config::from_text("wheel_lines = 7\n");
        assert!(p.is_empty() && c.wheel_lines == 7, "{p:?}");
        let (c, p) = Config::from_text("wheel_lines = 0\n");
        assert_eq!((p.len(), c.wheel_lines), (1, 3));
    }

    /// The settings for tmux's `escape-time`, `default-terminal`, `Tc` and
    /// `renumber-windows`.
    #[test]
    fn tmux_like_settings_read() {
        let (c, p) = Config::from_text(
            "escape_time = 0\nterm = \"tmux-256color\"\nterminal_colors = \"truecolor\"\nrenumber_windows = true\n",
        );
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(c.escape_time, std::time::Duration::ZERO);
        assert_eq!(c.term.as_deref(), Some("tmux-256color"));
        assert_eq!(c.terminal_colors, TerminalColors::True);
        assert!(c.renumber_windows);
        let d = Config::default();
        assert_eq!((d.escape_time.as_millis(), d.term, d.terminal_colors), (20, None, TerminalColors::Auto));
        let (_, p) = Config::from_text("escape_time = 5000\nterminal_colors = \"lots\"\n");
        assert_eq!(p.len(), 2, "{p:?}");
    }

    /// `include` (tmux's `source`): relative to the including file, nested,
    /// applied where it stands (later lines win); a missing file, a
    /// mistake inside one and `leader` there are reported.
    #[test]
    fn include_reads_other_files() {
        let dir = std::env::temp_dir().join(format!("pitter-include-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("themes")).unwrap();
        std::fs::write(
            dir.join("themes/dark.conf"),
            "include = \"more.conf\"\n[colors]\nstatus_background = \"#073642\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("themes/more.conf"), "renumber_windows = true\n").unwrap();
        std::fs::write(dir.join("bad.conf"), "leader = \"ctrl+b\"\nmouse = 3\n").unwrap();
        let text = "include = \"themes/dark.conf\"\n[colors]\nstatus_foreground = \"#b58900\"\n";
        let (c, p) = Config::from_file_text(text, Some(&dir));
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(c.colors.status, (Color::rgb(0xb5, 0x89, 0), Color::rgb(7, 0x36, 0x42)));
        assert!(c.renumber_windows, "nested");
        // Later lines win over the included file.
        let (c, _) = Config::from_file_text("renumber_windows = false\ninclude = \"themes/more.conf\"\n", Some(&dir));
        assert!(c.renumber_windows);
        let (c, _) = Config::from_file_text("include = \"themes/more.conf\"\nrenumber_windows = false\n", Some(&dir));
        assert!(!c.renumber_windows);
        let (c, p) = Config::from_file_text("include = [\"bad.conf\", \"none.conf\"]\n", Some(&dir));
        assert_eq!(c.leader, DEFAULT_LEADER);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].msg.contains("bad.conf: 1:10: `leader` must be in the main file"), "{}", p[0].msg);
        assert!(p[0].msg.contains("2:9:"), "{}", p[0].msg);
        assert!(p[0].msg.contains("none.conf"), "{}", p[0].msg);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every setting of the default file, and every color, is in the
    /// manual's tables (section 11.4).
    #[test]
    fn every_setting_is_documented() {
        let manual = include_str!("../../../docs/manual.md");
        let keys: Vec<&str> = DEFAULT_CONFIG
            .lines()
            .take_while(|l| !l.starts_with("# [colors]"))
            .filter_map(|l| l.strip_prefix("# ")?.split_once(" = ").map(|(k, _)| k))
            .filter(|k| k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            .collect();
        assert!(keys.len() >= 13, "{keys:?}");
        for k in keys {
            assert!(manual.contains(&format!("| `{k}` |")), "{k} is missing from the manual's table");
        }
        for k in [
            "status",
            "window",
            "current_window",
            "message",
            "divider",
            "active_divider",
            "selection",
            "find",
            "find_current",
            "inactive",
            "menu",
            "menu_selected",
            "menu_border",
        ] {
            assert!(manual.contains(&format!("`{k}`")), "[colors] {k} is missing from the manual");
            let (_, p) = Config::from_text(&format!("[colors]\n{k}_foreground = 1\n{k}_background = 2\n"));
            assert!(p.is_empty(), "{k}: {p:?}");
        }
    }

    /// The themes in `docs/pitter-themes` read with no problem.
    #[test]
    fn the_themes_read() {
        for (name, text) in [
            ("solarized-dark", include_str!("../../../docs/pitter-themes/solarized-dark.conf")),
            ("solarized-mix", include_str!("../../../docs/pitter-themes/solarized-mix.conf")),
        ] {
            let (c, p) = Config::from_text(text);
            assert!(p.is_empty(), "{name}: {p:?}");
            assert_eq!(c.colors.pane, (Color::rgb(0x83, 0x94, 0x96), Color::rgb(0, 0x2b, 0x36)), "{name}");
        }
    }

    #[test]
    fn every_default_binding_reads() {
        for (k, c) in DEFAULT_BINDINGS.iter().chain(CMD_BINDINGS) {
            assert!(sequence(k, DEFAULT_LEADER).is_some(), "{k}");
            assert!(Command::parse(c).is_ok(), "{c}");
        }
        assert_eq!(sequence("leader %", "ctrl+a").unwrap().0[1], Chord::parse("%").unwrap());
    }

    /// Review (2026-12-02): a leader written with a space in it (`"ctrl+ "`
    /// for Ctrl+Space, `" "`) is one chord to `Chord::parse` but not one
    /// word in a binding's keys, so the default bindings did not read and
    /// `expect("default binding")` panicked: in the server's only thread
    /// when the file is read again (`reload-config`, SIGUSR1), which ends
    /// every session. A mistake in the file is a problem reported, never a
    /// panic; whatever leader is kept, the default bindings read with it.
    #[test]
    fn a_leader_with_a_space_is_a_problem_not_a_panic() {
        for text in ["leader = \"ctrl+ \"\n", "leader = \" \"\n", "leader = \"ctrl+a \"\n", "leader = \"alt+\t\"\n"] {
            let read = std::panic::catch_unwind(|| Config::from_text(text));
            let Ok((cfg, problems)) = read else { panic!("{text:?} panicked") };
            for (k, _) in DEFAULT_BINDINGS {
                let seq = sequence(k, &cfg.leader);
                let words = k.split_whitespace().count();
                assert_eq!(seq.map(|s| s.0.len()), Some(words), "{text:?}: binding {k:?} with leader {:?}", cfg.leader);
            }
            assert_eq!(problems.len(), 1, "{text:?}: {problems:?}");
            assert_eq!(cfg.leader, "ctrl+a", "the default stays");
        }
        // The space key has a name.
        let (cfg, problems) = Config::from_text("leader = \"ctrl+space\"\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(cfg.bindings.len(), Config::default().bindings.len());
        // Every default reads (none is silently left out).
        assert_eq!(Config::default().bindings.len(), DEFAULT_BINDINGS.len() + CMD_BINDINGS.len());
    }

    /// The fourth review's Later list: a reload applied the default for a
    /// key whose line had a problem. It keeps the value in use now (from
    /// the file before), and says so; a key that had none takes the
    /// default.
    #[test]
    fn a_reload_keeps_a_value_whose_line_has_a_problem() {
        let (old, problems) =
            Config::from_text("leader = \"ctrl+b\"\nescape_time = 50\n[keybindings]\n\"leader v\" = \"split_right\"\n");
        assert!(problems.is_empty(), "{problems:?}");
        let text = "leader = \"ctrl+ b\"\nescape_time = \"slow\"\nmouse = 3\n[keybindings]\n\"leader v\" = \"split_sideways\"\n";
        let (cfg, problems) = Config::reloaded(text, None, Some(&old));
        assert_eq!(cfg.leader, "ctrl+b");
        assert_eq!(cfg.escape_time, std::time::Duration::from_millis(50));
        assert!(cfg.mouse, "no value before: the default");
        let v = sequence("leader v", "ctrl+b").unwrap();
        assert_eq!(cfg.bindings.iter().rev().find(|(s, _)| *s == v).map(|b| &b.1), Some(&Command::SplitRight));
        let kept = problems.iter().filter(|p| p.msg.ends_with(patter_session::conf::KEPT)).count();
        assert_eq!((problems.len(), kept), (4, 3), "{problems:?}");
        // Read afresh, the same text gives the defaults.
        let (fresh, _) = Config::from_text(text);
        assert_eq!((fresh.leader.as_str(), fresh.escape_time), (DEFAULT_LEADER, std::time::Duration::from_millis(20)));
    }

    /// The fourth review's Later list: the leader bound alone hid every
    /// `leader ...` key, without a word. A problem now, and the binding is
    /// not made.
    #[test]
    fn the_leader_bound_alone_is_a_problem() {
        for text in [
            "[keybindings]\n\"ctrl+a\" = \"new_window\"\n",
            "[keybindings]\nleader = \"none\"\n",
            "leader = \"ctrl+b\"\n[keybindings]\n\"ctrl+b\" = \"zoom\"\n",
        ] {
            let (cfg, problems) = Config::from_text(text);
            assert_eq!(problems.len(), 1, "{text:?}: {problems:?}");
            assert!(problems[0].msg.contains("is the leader"), "{}", problems[0].msg);
            assert!(
                cfg.bindings.iter().all(|(s, _)| s.0.len() > 1 || Some(s) != sequence("leader", &cfg.leader).as_ref())
            );
        }
        // `leader leader` is a sequence of two: fine.
        let (_, problems) = Config::from_text("[keybindings]\n\"leader leader\" = \"zoom\"\n");
        assert!(problems.is_empty(), "{problems:?}");
    }

    /// Review R1 (crash). A leader that is, or ends in, a blank passes
    /// `Chord::parse` (the key is the space) but the default bindings are
    /// written by joining it with spaces: `"leader leader"` becomes blank,
    /// `sequence` gives `None` and `default_bindings` panics on its
    /// `expect`. On a reload that ends the server and every session. As
    /// any other key that cannot be read: a problem, and the default.
    #[test]
    fn a_blank_leader_is_a_problem_not_a_panic() {
        for leader in ["\" \"", "\"ctrl+ \"", "\"\\t\"", "\"\u{a0}\""] {
            let text = format!("leader = {leader}\nstatus = \"top\"\n");
            let r = std::panic::catch_unwind(|| Config::from_text(&text));
            let (c, p) = r.unwrap_or_else(|_| panic!("leader = {leader} panicked"));
            assert_eq!(c.leader, DEFAULT_LEADER, "leader = {leader}");
            assert_eq!(p.len(), 1, "leader = {leader}: {p:?}");
            assert_eq!(c.status, StatusPos::Top, "the rest of the file still applies");
            // Every default binding is there, with the default leader.
            assert_eq!(c.bindings.len(), DEFAULT_BINDINGS.len() + CMD_BINDINGS.len());
        }
    }

    /// Review, exploratory: every commented default of the default file,
    /// uncommented, is the default.
    #[test]
    fn explore_commented_defaults_are_the_defaults() {
        let mut text = String::new();
        for l in DEFAULT_CONFIG.lines() {
            if let Some(rest) = l.strip_prefix("# ") {
                let is_setting = rest.split_once(" = ").is_some_and(|(k, _)| {
                    !k.is_empty() && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                });
                let is_binding = rest.starts_with('"') && rest.contains("\" = \"");
                if rest == "[colors]"
                    || rest == "[keybindings]"
                    || ((is_setting || is_binding) && !rest.starts_with("include"))
                {
                    text.push_str(rest);
                    text.push('\n');
                }
            }
        }
        let (c, p) = Config::from_text(&text);
        assert!(p.is_empty(), "{p:?}\n{text}");
        let d = Config::default();
        assert_eq!(c.colors, d.colors);
        assert_eq!(
            Config { bindings: Vec::new(), ..c.clone() },
            Config { bindings: Vec::new(), ..d.clone() },
            "{text}"
        );
        // The example bindings that are defaults resolve to the same commands.
        let find = |c: &Config, s: &str| {
            let seq = Sequence::parse(s).unwrap();
            c.bindings.iter().rev().find(|(k, _)| *k == seq).map(|(_, c)| c.clone())
        };
        for k in ["ctrl+a d", "ctrl+a %", "ctrl+shift+d", "ctrl+shift+o"] {
            assert_eq!(find(&c, k), find(&d, k), "{k}");
        }
    }

    /// Review, exploratory: odd commands and arguments.
    #[test]
    fn explore_command_edges() {
        for t in [
            "",
            " ",
            "\"",
            "select_window",
            "select_window -1",
            "select_window 99999999999",
            "resize_left -1",
            "resize_left 70000",
            "resize_left 1 2",
            "rename_window \"",
            "rename_session \"\"",
            "none 1",
            "select_window 1 2",
            "rename_window \"a\" \"b\"",
            "split_right\tx",
        ] {
            let _ = Command::parse(t);
        }
        assert_eq!(Command::parse("rename_window \"\""), Ok(Command::RenameWindow(String::new())));
        assert_eq!(Command::parse("select_window 0"), Ok(Command::SelectWindow(0)));
        assert!(Command::parse("rename_window ").is_ok());
        assert!(Command::parse(&format!("rename_window {}", "é".repeat(33))).is_err(), "66 bytes");
        // include: itself, a directory, depth.
        let dir = std::env::temp_dir().join(format!("pitter-review-inc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("d")).unwrap();
        std::fs::write(dir.join("self.conf"), "include = \"self.conf\"\nmouse = false\n").unwrap();
        let (c, p) = Config::from_file_text("include = \"self.conf\"\n", Some(&dir));
        assert!(!c.mouse);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].msg.contains("too deep"), "{p:?}");
        let (_, p) = Config::from_file_text("include = \"d\"\n", Some(&dir));
        assert_eq!(p.len(), 1, "{p:?}");
        let (_, p) = Config::from_file_text("include = 3\n", Some(&dir));
        assert_eq!(p.len(), 1, "{p:?}");
        let (_, p) = Config::from_file_text("include = []\n", Some(&dir));
        assert!(p.is_empty(), "{p:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Review (2026-12-04). `include` reads whatever it names to its end,
    /// on the server's one thread (at start and on every reload): a FIFO
    /// nobody writes holds the reload, and with it every session, for good
    /// (`/dev/zero` or `/dev/urandom` allocate until the server is killed).
    /// Only a regular file should be read, and not without bound.
    #[test]
    fn an_include_that_never_ends_does_not_hold_the_server() {
        let dir = std::env::temp_dir().join(format!("pitter-review-fifo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("theme.conf");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let (tx, rx) = std::sync::mpsc::channel();
        let d = dir.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Config::from_file_text("include = \"theme.conf\"\n", Some(&d)).1.len());
        });
        let done = rx.recv_timeout(std::time::Duration::from_secs(3));
        if done.is_err() {
            // Let the reader go (an end of file), then fail.
            drop(std::fs::OpenOptions::new().write(true).open(&fifo));
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(done.is_ok(), "reading the configuration waited for a FIFO's writer");
    }

    /// Review (2026-12-04). `include` stops at a depth of four, but each
    /// level may name a file many times: a file of 1 KB that names itself
    /// a hundred times is read a million times (100^3), with a problem
    /// string of each nested in its includer's (some 100 MB), on the
    /// server's thread, holding every session. Reading a configuration
    /// must stay cheap whatever it says.
    #[test]
    fn includes_that_fan_out_stay_cheap() {
        let dir = std::env::temp_dir().join(format!("pitter-review-fan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let names = vec!["\"a.conf\""; 100].join(", ");
        std::fs::write(dir.join("a.conf"), format!("include = [{names}]\n")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let d = dir.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Config::from_file_text("include = \"a.conf\"\n", Some(&d)).1.len());
        });
        let done = rx.recv_timeout(std::time::Duration::from_secs(5));
        assert!(done.is_ok(), "reading the configuration took more than 5 s");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review (2026-12-04, D-135). A reload keeps the value in use for a
    /// line with a problem, and a main file that cannot be read changes
    /// nothing; but an included file (a theme) that cannot be read on a
    /// reload sets every key it gave back to its default: the theme's
    /// colors and settings are lost though nothing in the file changed.
    #[test]
    fn a_reload_keeps_what_an_unreadable_include_gave() {
        let dir = std::env::temp_dir().join(format!("pitter-review-reinc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("theme.conf"), "status = \"top\"\n").unwrap();
        let text = "include = \"theme.conf\"\n";
        let (old, p) = Config::from_file_text(text, Some(&dir));
        assert!(p.is_empty() && old.status == StatusPos::Top, "{p:?}");
        std::fs::remove_file(dir.join("theme.conf")).unwrap();
        let (cfg, p) = Config::reloaded(text, Some(&dir), Some(&old));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(cfg.status, StatusPos::Top, "the include's value in use was dropped: {p:?}");
    }
}
