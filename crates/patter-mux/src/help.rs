//! What the menu, the Help and About say (D-129), from the configuration
//! in effect: every key is shown as it is bound now (a binding of the
//! user's, a default bound to `none`), with the leader written out. Pure.

use std::path::Path;
use std::time::Duration;

use patter_keys::{Chord, KeyCode, Sequence};

use crate::command::Command;
use crate::command::Config;
use crate::overlay::{Item, Line};

/// The leader as it is shown: `Ctrl+A`.
pub fn leader(cfg: &Config) -> String {
    Chord::parse(&cfg.leader).map_or_else(|| cfg.leader.clone(), |c| chord_label(&c, false))
}

/// A chord as the menu shows it: a key after the leader as it is typed
/// (`x`, `%`, not `X`), Cmd for the logo key (pitter's Cmd bindings come
/// from patter on a Mac).
fn chord_label(c: &Chord, after_leader: bool) -> String {
    if after_leader
        && c.mods == Default::default()
        && let KeyCode::Char(ch) = c.key
    {
        return ch.to_string();
    }
    c.label(false).replace("Super+", "Cmd+")
}

/// A sequence as the menu shows it: `Ctrl+A %`, `Ctrl+Shift+D`.
pub fn sequence_label(s: &Sequence) -> String {
    let mut out = Vec::new();
    for (i, c) in s.0.iter().enumerate() {
        out.push(chord_label(c, i > 0));
    }
    out.join(" ")
}

/// The keys that run `cmd` now, the leader's first: a later binding of the
/// same keys wins, and a single key bound to `none` is not bound.
pub fn keys_of(cfg: &Config, cmd: &Command) -> Vec<Sequence> {
    let lead = Chord::parse(&cfg.leader);
    // From the last binding back: the first seen of each keys is the one
    // that counts (linear: the menu and the Help ask for some seventy
    // commands, and a configuration may bind thousands of keys).
    let mut seen: std::collections::HashSet<&Sequence> = std::collections::HashSet::new();
    let mut found: Vec<&Sequence> = Vec::new();
    for (seq, c) in cfg.bindings.iter().rev() {
        if seen.insert(seq) && c == cmd {
            found.push(seq);
        }
    }
    found.reverse();
    let leads = |s: &Sequence| s.0.len() > 1 && lead.as_ref() == s.0.first();
    let mut keys: Vec<Sequence> = found.iter().filter(|s| leads(s)).map(|s| (*s).clone()).collect();
    keys.extend(found.iter().filter(|s| !leads(s) && !s.0.iter().any(|c| c.mods.logo)).map(|s| (*s).clone()));
    keys.extend(found.iter().filter(|s| s.0.iter().any(|c| c.mods.logo)).map(|s| (*s).clone()));
    keys
}

/// The first key of `cmd`, shown; empty if it has none.
fn first_key(cfg: &Config, cmd: &Command) -> String {
    keys_of(cfg, cmd).first().map(sequence_label).unwrap_or_default()
}

/// What the menu needs to know about where it was opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuState {
    /// The pane has a selection (Copy).
    pub selection: bool,
    /// pitter has a selection to paste (Paste Selection).
    pub primary: bool,
    /// The pane is zoomed.
    pub zoomed: bool,
    /// Panes in the window (Zoom needs two).
    pub panes: usize,
    /// Windows in the session.
    pub windows: usize,
}

/// The menu's entries, with their keys as bound now.
pub fn menu_items(cfg: &Config, st: MenuState) -> Vec<Item> {
    let e = |label: &str, cmd: Command, enabled: bool| Item::Entry {
        label: label.to_string(),
        keys: first_key(cfg, &cmd),
        cmd,
        enabled,
    };
    let zoom = if st.zoomed { "Unzoom Pane" } else { "Zoom Pane" };
    vec![
        e("Copy", Command::Copy, st.selection),
        e("Paste Selection", Command::PasteSelection, st.primary),
        e("Select All", Command::SelectAll, true),
        e("Find…", Command::Find, true),
        e("Copy Mode", Command::CopyMode, true),
        Item::Separator,
        e("Split Right", Command::SplitRight, true),
        e("Split Down", Command::SplitDown, true),
        e(zoom, Command::Zoom, st.zoomed || st.panes > 1),
        e("Close Pane", Command::ClosePane, true),
        Item::Separator,
        e("New Window", Command::NewWindow, true),
        e("Next Window", Command::NextWindow, st.windows > 1),
        e("Previous Window", Command::PreviousWindow, st.windows > 1),
        Item::Separator,
        e("Clear Scrollback", Command::ClearScrollback, true),
        e("Reset Terminal", Command::Reset, true),
        e("Reload Configuration", Command::ReloadConfig, true),
        e("Detach", Command::Detach, true),
        Item::Separator,
        e("Help", Command::Help, true),
        e("About pitter", Command::About, true),
    ]
}

/// A section of the Help: its title, and rows of what and how (`None`:
/// a command without a key, left out).
type Section<'a> = (&'a str, Vec<Option<(String, String)>>);

/// The Help: the leader, every command with its keys as bound now (those
/// without a key are left out), then the find prompt, copy mode, the
/// mouse, and what there is beyond.
pub fn help_lines(cfg: &Config, config_file: Option<&Path>, home: Option<&Path>) -> Vec<Line> {
    let lead = leader(cfg);
    // One command: up to three of its keys.
    let one = |what: &str, cmd: Command| {
        let keys: Vec<String> = keys_of(cfg, &cmd).iter().take(3).map(sequence_label).collect();
        (!keys.is_empty()).then(|| (what.to_string(), keys.join(", ")))
    };
    // Commands that go together: a key of each, of the first kind they
    // all have (the leader's, a direct chord, Cmd), written short.
    let group = |what: &str, cmds: &[Command]| group_keys(cfg, cmds).map(|k| (what.to_string(), k));
    use crate::layout::Dir::*;
    use Command as C;
    let windows: Vec<Command> = (1..=9).map(C::SelectWindow).collect();
    let sections: Vec<Section> = vec![
        (
            "Panes",
            vec![
                one("Split right", C::SplitRight),
                one("Split down", C::SplitDown),
                one("Close the pane", C::ClosePane),
                group("The pane beside", &[C::Focus(Left), C::Focus(Right), C::Focus(Up), C::Focus(Down)]),
                one("The next pane", C::NextPane),
                one("The previous pane", C::PreviousPane),
                one("The pane active before", C::LastPane),
                one("Zoom, and back", C::Zoom),
                group(
                    "Move the edge 1 cell",
                    &[C::Resize(Left, 1), C::Resize(Right, 1), C::Resize(Up, 1), C::Resize(Down, 1)],
                ),
                group(
                    "Move the edge 5 cells",
                    &[C::Resize(Left, 5), C::Resize(Right, 5), C::Resize(Up, 5), C::Resize(Down, 5)],
                ),
            ],
        ),
        (
            "Windows",
            vec![
                one("A new window", C::NewWindow),
                one("The next window", C::NextWindow),
                one("The previous window", C::PreviousWindow),
                one("The window before", C::LastWindow),
                group("Window 1 to 9", &windows),
                group("Swap with the one before, after", &[C::SwapWindowLeft, C::SwapWindowRight]),
                one("Close the window", C::KillWindow),
            ],
        ),
        (
            "Scrolling",
            vec![
                group("A page up, down", &[C::ScrollPageUp, C::ScrollPageDown]),
                group("A line up, down", &[C::ScrollLineUp, C::ScrollLineDown]),
                group("The top, the bottom", &[C::ScrollTop, C::ScrollBottom]),
                group("The previous, next prompt", &[C::PreviousPrompt, C::NextPrompt]),
            ],
        ),
        (
            "Selecting and copying",
            vec![
                one("Copy the selection", C::Copy),
                one("Paste pitter's selection", C::PasteSelection),
                one("Select all", C::SelectAll),
                one("Find", C::Find),
                one("Copy mode (vi's keys)", C::CopyMode),
                one("Clear the scrollback", C::ClearScrollback),
                one("Reset the terminal", C::Reset),
            ],
        ),
        (
            "The session",
            vec![
                one("Detach (it keeps running)", C::Detach),
                one("End the session", C::KillSession),
                one("Read pitter.conf again", C::ReloadConfig),
                one("Keys to a pitter inside, or here", C::ToggleInner),
                one("Send the leader to the program", C::SendLeader),
                one("The menu", C::Menu),
                one("This help", C::Help),
                one("About pitter", C::About),
            ],
        ),
    ];
    let s = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
    let fixed: Vec<Section> = vec![
        (
            "The find prompt",
            vec![s("Enter or Up, Shift+Enter or Down", "The next older, newer match"), s("Escape", "Close it")],
        ),
        (
            "Copy mode",
            vec![
                s("Arrows, h j k l", "Move"),
                s("w b e, W B E", "Words, and words between blanks"),
                s("0 ^ $, Home End", "The start, first character, end of the line"),
                s("g G, H M L", "Top, bottom; the view's top, middle, bottom"),
                s("Ctrl+U Ctrl+D", "Half a page"),
                s("Ctrl+B Ctrl+F, PgUp PgDn", "A page"),
                s("Ctrl+Y Ctrl+E", "The view a line (the cursor stays)"),
                s("A number first", "That many times (5j)"),
                s("v V Ctrl+V, Space", "Select characters, lines, a block"),
                s("o", "The other end of the selection"),
                s("y, Enter", "Copy and leave"),
                s("/ ? n N", "Search down, up, again, back"),
                s("Escape", "Drop the selection, else leave"),
                s("q, Ctrl+C", "Leave"),
            ],
        ),
        (
            "The mouse (mouse = true)",
            vec![
                s("Click", "Focus a pane; a window in the status row"),
                s("Drag a divider", "Move it"),
                s("Drag", "Select (to the primary selection)"),
                s("Double, triple click", "Select words, lines"),
                s("Alt+drag", "Select a block"),
                s("Shift+click", "Extend the selection"),
                s("Middle click", "Paste pitter's selection"),
                s("Wheel", "Scroll"),
                s("Right click, Ctrl+click", "The menu"),
                s("A program has the mouse", "Shift+drag, Shift+right click"),
            ],
        ),
        (
            "From a shell",
            vec![
                s("pitter", "A new session (or pitter new -s name)"),
                s("pitter attach, pitter ls", "Go back to a session; list them"),
                s("pitter split-right ...", "Any command, by name"),
                s("pitter --commands", "Every command"),
                s("pitter --print-default-config", "Every setting"),
                s("man pitter", "The manual page"),
            ],
        ),
        // What the commands written with an argument take, in pitter.conf
        // (`"leader m" = "select_window 3"`) and from a shell.
        (
            "Commands with an argument",
            Command::names()
                .filter_map(|(name, arg)| arg.map(|a| (name.to_string(), a.to_string())))
                .map(Some)
                .collect(),
        ),
    ];
    let mut out = vec![
        Line::text(format!("The leader is {lead}: press it, let go, then the next key.")),
        Line::text(format!("{lead} twice sends {lead} itself to the program.")),
    ];
    let file = config_file.map_or(String::from("none: the defaults"), |p| tilde(p, home));
    out.push(Line::text(format!("Configuration: {file}")));
    let all: Vec<(&str, Vec<(String, String)>)> = sections
        .into_iter()
        .chain(fixed)
        .map(|(t, lines)| (t, lines.into_iter().flatten().collect::<Vec<_>>()))
        .filter(|(_, lines)| !lines.is_empty())
        .collect();
    for (title, lines) in all {
        out.push(Line::text(""));
        out.push(Line::heading(title));
        // A column for each section.
        let width = lines.iter().map(|(what, _)| what.chars().count()).max().unwrap_or(0);
        for (what, how) in lines {
            out.push(Line::text(format!("  {what:width$}  {how}")));
        }
    }
    out
}

/// Keys for commands that go together (the four directions, windows 1 to
/// 9): one of each, all of the same kind, the leader's first, then direct
/// chords, then Cmd; after the leader written once, and the arrows and
/// digits short (`Ctrl+A Ctrl+arrows`, `Ctrl+A 1 to 9`). `None` if none of
/// them has a key.
fn group_keys(cfg: &Config, cmds: &[Command]) -> Option<String> {
    let lead = Chord::parse(&cfg.leader);
    let all: Vec<Vec<Sequence>> = cmds.iter().map(|c| keys_of(cfg, c)).collect();
    let kinds: [&dyn Fn(&Sequence) -> bool; 3] =
        [&|s| s.0.len() == 2 && lead.as_ref() == s.0.first(), &|s| s.0.len() == 1 && !s.0[0].mods.logo, &|s| {
            s.0.len() == 1 && s.0[0].mods.logo
        }];
    for kind in kinds {
        let picked: Option<Vec<&Sequence>> = all.iter().map(|ks| ks.iter().find(|s| kind(s))).collect();
        let Some(picked) = picked else { continue };
        let short = |chords: Vec<&Chord>, after_leader: bool| -> String {
            let labels: Vec<String> = chords.iter().map(|c| chord_label(c, after_leader)).collect();
            let mods = chords[0].mods;
            let arrows = [KeyCode::Left, KeyCode::Right, KeyCode::Up, KeyCode::Down];
            if chords.len() == 4 && chords.iter().zip(arrows).all(|(c, a)| c.key == a && c.mods == mods) {
                let m = chord_label(&Chord { key: KeyCode::Left, mods }, false);
                return format!("{}arrows", m.trim_end_matches("Left"));
            }
            let digits: Vec<char> =
                chords.iter().filter_map(|c| if let KeyCode::Char(d) = c.key { Some(d) } else { None }).collect();
            if chords.len() == 9 && digits.iter().copied().eq('1'..='9') && chords.iter().all(|c| c.mods == mods) {
                return format!("{} to {}", labels[0], labels[8]);
            }
            labels.join(if after_leader { " " } else { ", " })
        };
        return Some(if picked[0].0.len() == 2 {
            let rest = picked.iter().map(|s| &s.0[1]).collect();
            format!("{} {}", chord_label(&picked[0].0[0], false), short(rest, true))
        } else {
            short(picked.iter().map(|s| &s.0[0]).collect(), false)
        });
    }
    // No kind covers them all: the first key of each that has one.
    let firsts: Vec<String> = all.iter().filter_map(|ks| ks.first().map(sequence_label)).collect();
    (!firsts.is_empty()).then(|| firsts.join(", "))
}

/// `path` with the home directory written `~`: only a home that is
/// absolute and not the root (`HOME=/` would make every path `~/…`).
fn tilde(path: &Path, home: Option<&Path>) -> String {
    let home = home.filter(|h| h.is_absolute() && h.parent().is_some());
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// What About says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// pitter's version.
    pub version: String,
    /// The server's process id.
    pub pid: u32,
    /// How long the server has run.
    pub up: Duration,
    /// Its socket.
    pub socket: std::path::PathBuf,
    /// Sessions, windows and panes of the server.
    pub counts: (usize, usize, usize),
    /// The configuration file in use, if one was found.
    pub config: Option<std::path::PathBuf>,
    /// The user's home directory (shown as `~`).
    pub home: Option<std::path::PathBuf>,
    /// The leader, shown.
    pub leader: String,
    /// `TERM` in panes.
    pub term: String,
    /// This terminal: columns and rows.
    pub size: (u16, u16),
    /// Its colors as pitter draws them (`24-bit`, `256`, `16`).
    pub colors: String,
    /// It shows links (OSC 8).
    pub links: bool,
    /// What it said it is (its answer to XTVERSION), if it did.
    pub name: Option<String>,
}

/// A duration as `3 min`, `2 h 5 min`, `4 days 2 h`.
fn uptime(d: Duration) -> String {
    let m = d.as_secs() / 60;
    let (days, h, m) = (m / (24 * 60), m / 60 % 24, m % 60);
    match (days, h) {
        (0, 0) => format!("{m} min"),
        (0, h) => format!("{h} h {m} min"),
        (1, h) => format!("1 day {h} h"),
        (d, h) => format!("{d} days {h} h"),
    }
}

/// The About box's lines.
pub fn about_lines(a: &About) -> Vec<Line> {
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let (s, w, p) = a.counts;
    let (major, minor, patch) = patter_vt::UNICODE_VERSION;
    let rows: Vec<(&str, String)> = vec![
        ("Server", format!("pid {}, up {}", a.pid, uptime(a.up))),
        ("Socket", tilde(&a.socket, a.home.as_deref())),
        ("Sessions", format!("{s}: {}, {}", plural(w, "window", "windows"), plural(p, "pane", "panes"))),
        (
            "Configuration",
            a.config.as_deref().map_or(String::from("no file: the defaults"), |c| tilde(c, a.home.as_deref())),
        ),
        ("Leader", a.leader.clone()),
        ("TERM in panes", a.term.clone()),
        ("Unicode", format!("{major}.{minor}.{patch}")),
        ("", String::new()),
        (
            "This terminal",
            format!("{} x {}, {} colors{}", a.size.0, a.size.1, a.colors, if a.links { ", links" } else { "" }),
        ),
        ("It says", a.name.clone().unwrap_or_default()),
    ];
    let width = rows.iter().map(|(l, _)| l.len()).max().unwrap_or(0);
    let mut out = vec![
        Line::heading(format!("pitter {}", a.version)),
        Line::text("A terminal multiplexer, with patter's selection,"),
        Line::text("find and links in every pane."),
        Line::text(""),
    ];
    for (label, value) in rows {
        if label.is_empty() {
            out.push(Line::text(""));
        } else if !value.is_empty() {
            out.push(Line::text(format!("{label:width$}  {value}")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(items: &[Item], label: &str) -> Option<(String, bool)> {
        items.iter().find_map(|i| match i {
            Item::Entry { label: l, keys, enabled, .. } if l == label => Some((keys.clone(), *enabled)),
            _ => None,
        })
    }

    /// The review of 2026-12-04: the keys of a command were found by
    /// looking, for each binding, at every binding after it: with a few
    /// thousand bindings (a generated configuration) the menu and the Help
    /// held the server's one thread for many seconds as they opened.
    #[test]
    fn keys_are_found_in_linear_time() {
        let mut cfg = Config::default();
        // Distinct keys (three letters each), so no search ends early.
        let letters: Vec<char> = ('a'..='z').collect();
        for &a in &letters {
            for &b in &letters {
                for &c in &letters {
                    let seq = Sequence::parse(&format!("ctrl+b {a} {b} {c}")).unwrap();
                    cfg.bindings.push((seq, Command::None));
                }
            }
        }
        let start = std::time::Instant::now();
        for _ in 0..10 {
            keys_of(&cfg, &Command::SplitRight);
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "took {:?}", start.elapsed());
        // And still the right keys: the default leader's, and a later
        // binding of the same keys wins.
        assert_eq!(first_key(&cfg, &Command::SplitRight), "Ctrl+A %");
        let pct = keys_of(&cfg, &Command::SplitRight)[0].clone();
        cfg.bindings.push((pct, Command::SplitDown));
        assert_eq!(first_key(&cfg, &Command::SplitRight), "Ctrl+A |", "% is Split Down's now");
        assert!(keys_of(&cfg, &Command::SplitDown).iter().any(|k| sequence_label(k) == "Ctrl+A %"));
    }

    /// The menu shows each entry's leader key (as typed: `x`, not `X`),
    /// greys what cannot be done, and follows the bindings.
    #[test]
    fn the_menu_shows_the_keys_as_bound() {
        let cfg = Config::default();
        let st = MenuState { panes: 1, windows: 1, ..MenuState::default() };
        let items = menu_items(&cfg, st);
        assert_eq!(keys(&items, "Split Right"), Some((String::from("Ctrl+A %"), true)));
        assert_eq!(keys(&items, "Close Pane"), Some((String::from("Ctrl+A x"), true)));
        assert_eq!(keys(&items, "Copy"), Some((String::from("Ctrl+A y"), false)), "no selection");
        assert_eq!(keys(&items, "Zoom Pane"), Some((String::from("Ctrl+A z"), false)), "one pane");
        assert_eq!(keys(&items, "Next Window").map(|k| k.1), Some(false), "one window");
        assert_eq!(keys(&items, "Help"), Some((String::from("Ctrl+A ?"), true)));
        assert_eq!(keys(&items, "About pitter"), Some((String::new(), true)), "no key by default");
        assert_eq!(leader(&cfg), "Ctrl+A");
        let st = MenuState { selection: true, zoomed: true, panes: 2, windows: 2, primary: true };
        let items = menu_items(&cfg, st);
        assert_eq!(keys(&items, "Copy").map(|k| k.1), Some(true));
        assert_eq!(keys(&items, "Unzoom Pane").map(|k| k.1), Some(true));

        // Another leader, a split moved to another key, a default removed.
        let (cfg, problems) = Config::from_text(
            "leader = \"ctrl+b\"\n[keybindings]\n\"leader %\" = \"none\"\n\"leader |\" = \"none\"\n\
             \"leader v\" = \"split_right\"\n\"ctrl+shift+d\" = \"none\"\n\"f1\" = \"about\"\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        let items = menu_items(&cfg, MenuState::default());
        assert_eq!(keys(&items, "Split Right").map(|k| k.0).as_deref(), Some("Ctrl+B v"));
        assert_eq!(keys(&items, "About pitter").map(|k| k.0).as_deref(), Some("F1"));
        assert_eq!(leader(&cfg), "Ctrl+B");
        assert_eq!(
            keys_of(&cfg, &Command::SplitRight).iter().map(sequence_label).collect::<Vec<_>>(),
            ["Ctrl+B v", "Cmd+D"],
            "the leader's first, Cmd last; Ctrl+Shift+D removed"
        );
    }

    fn line<'a>(lines: &'a [Line], what: &str) -> Option<&'a str> {
        lines.iter().find_map(|l| l.text.trim_start().strip_prefix(what).map(str::trim_start))
    }

    /// The Help says the leader, lists each command's keys as bound, puts
    /// groups after one leader, and has headings.
    #[test]
    fn the_help_lists_the_keys_as_bound() {
        let cfg = Config::default();
        let home = Path::new("/home/s");
        let lines = help_lines(&cfg, Some(Path::new("/home/s/.config/pitter/pitter.conf")), Some(home));
        assert_eq!(lines[0].text, "The leader is Ctrl+A: press it, let go, then the next key.");
        assert_eq!(lines[2].text, "Configuration: ~/.config/pitter/pitter.conf");
        assert_eq!(line(&lines, "Split right"), Some("Ctrl+A %, Ctrl+A |, Ctrl+Shift+D"));
        assert_eq!(line(&lines, "The pane beside"), Some("Ctrl+A arrows"));
        assert_eq!(line(&lines, "Move the edge 5 cells"), Some("Ctrl+A Alt+arrows"));
        assert_eq!(line(&lines, "Window 1 to 9"), Some("Ctrl+A 1 to 9"));
        assert_eq!(line(&lines, "Swap with the one before, after"), Some("Ctrl+A < >"));
        // Not all have the leader's: the direct chords, of one kind.
        assert_eq!(line(&lines, "A page up, down"), Some("Shift+PageUp, Shift+PageDown"));
        assert_eq!(line(&lines, "This help"), Some("Ctrl+A ?"));
        assert_eq!(line(&lines, "About pitter"), None, "no key: left out");
        assert!(lines.iter().any(|l| l.heading && l.text == "Copy mode"));
        // What a command written with an argument takes (D-129's Later
        // list: the Help said nothing of it).
        assert!(lines.iter().any(|l| l.heading && l.text == "Commands with an argument"));
        assert_eq!(line(&lines, "select_window"), Some("a number"));
        assert_eq!(line(&lines, "resize_left"), Some("cells (default 1)"));
        assert_eq!(line(&lines, "rename_session"), Some("a name"));
        assert!(lines.iter().filter(|l| l.heading).count() >= 8);
        // Every line fits 80 columns less the box's edges.
        let longest = lines.iter().map(|l| l.text.chars().count()).max().unwrap();
        assert!(longest <= 76, "{longest} columns");

        let (cfg, _) = Config::from_text("[keybindings]\n\"f1\" = \"about\"\n\"leader ?\" = \"none\"\n");
        let lines = help_lines(&cfg, None, None);
        assert_eq!(line(&lines, "About pitter"), Some("F1"));
        assert_eq!(line(&lines, "This help"), None);
        assert_eq!(lines[2].text, "Configuration: none: the defaults");
    }

    /// Review (2026-12-04). The server passes `HOME` as it is (not
    /// `conf::home`, D-136's absolute directories): an empty `HOME` (or a
    /// relative one) makes every path `~` and the path again (`~//tmp/…`),
    /// and `HOME=/` (a service's) shows `/tmp/pitter-0/default` as
    /// `~/tmp/pitter-0/default`, a file that is not there.
    #[test]
    fn a_home_that_is_empty_or_the_root_is_not_written_as_tilde() {
        let socket = Path::new("/tmp/pitter-0/default");
        assert_eq!(tilde(socket, Some(Path::new(""))), "/tmp/pitter-0/default");
        assert_eq!(tilde(socket, Some(Path::new("/"))), "/tmp/pitter-0/default");
    }

    /// About: the version first, then the server and this terminal.
    #[test]
    fn about_says_what_runs() {
        let a = About {
            version: String::from("0.7.0"),
            pid: 4242,
            up: Duration::from_secs(2 * 3600 + 5 * 60 + 9),
            socket: std::path::PathBuf::from("/home/s/run/pitter/default"),
            counts: (2, 5, 1),
            config: None,
            home: Some(std::path::PathBuf::from("/home/s")),
            leader: String::from("Ctrl+A"),
            term: String::from("patter"),
            size: (120, 40),
            colors: String::from("24-bit"),
            links: true,
            name: Some(String::from("patter(0.5.13)")),
        };
        let lines = about_lines(&a);
        assert_eq!(lines[0], Line::heading("pitter 0.7.0"));
        let row = |label: &str| line(&lines, label).map(str::to_string);
        assert_eq!(row("Server").as_deref(), Some("pid 4242, up 2 h 5 min"));
        assert_eq!(row("Socket").as_deref(), Some("~/run/pitter/default"));
        assert_eq!(row("Sessions").as_deref(), Some("2: 5 windows, 1 pane"));
        assert_eq!(row("Configuration").as_deref(), Some("no file: the defaults"));
        assert_eq!(row("This terminal").as_deref(), Some("120 x 40, 24-bit colors, links"));
        assert_eq!(row("It says").as_deref(), Some("patter(0.5.13)"));
        let lines = about_lines(&About { name: None, links: false, ..a });
        assert!(!lines.iter().any(|l| l.text.starts_with("It says")));
        assert_eq!(uptime(Duration::from_secs(59)), "0 min");
        assert_eq!(uptime(Duration::from_secs(26 * 3600)), "1 day 2 h");
        assert_eq!(uptime(Duration::from_secs(3 * 86400)), "3 days 0 h");
    }
}
