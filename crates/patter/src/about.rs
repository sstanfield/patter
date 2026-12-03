//! What this patter is, for `--version` and the About window, and the
//! Help window's text.
//!
//! The version is the package's (`Cargo.toml`), bumped with each commit
//! that changes the program (`CLAUDE.md`, "Rules"). What it was built from
//! is `build.rs`'s stamp: the branch and the commit, `+` if the sources had
//! changes not committed ([`COMMIT`]); the profile, the target, when, and
//! the compiler ([`BUILD`]).
//!
//! Both windows are text in the terminal's own font, which has one width:
//! the columns are made with spaces.

use std::path::{Path, PathBuf};

use crate::config::{Action, Config};

/// The version (`0.<minor>.<patch>`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The branch and the commit it was built from, `+` after it if the
/// sources had changes not committed ("main 9056171+"); empty if they were
/// not in git (`build.rs`).
pub const COMMIT: &str = env!("PATTER_COMMIT");

/// How it was built: the profile, the target, when, the compiler
/// (`build.rs`).
pub const BUILD: &str = env!("PATTER_BUILD");

/// The Turbo Ferret commit it is built with (empty if unknown).
pub const TURBO_FERRET: &str = env!("PATTER_TURBO_FERRET");

/// The miniquad version patter's copy of it began as (`crates/patter-miniquad`,
/// D-102; empty if unknown).
pub const MINIQUAD: &str = env!("PATTER_MINIQUAD");

/// One line: the name, the version and the build, as `--version` prints it.
pub fn line() -> String {
    let commit = if COMMIT.is_empty() { String::new() } else { format!("{COMMIT}, ") };
    format!("patter {VERSION} ({commit}{BUILD})")
}

/// The commit patter was built from (with its branch), and whether the
/// sources had changes not committed; None if they were not in git.
pub fn commit() -> Option<(&'static str, bool)> {
    (!COMMIT.is_empty()).then(|| (COMMIT.trim_end_matches('+'), COMMIT.ends_with('+')))
}

/// What stays the same about a window while it is open, from `main`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fixed {
    /// The window system (`patter_platform::window_system`).
    pub window_system: String,
    /// The window draws through miniquad (its version is shown).
    pub miniquad: bool,
    /// `TERM` as the child got it.
    pub term: String,
    /// The program started in the window.
    pub program: String,
}

/// What the About window says about this window, beyond the build.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The renderer (`WindowRenderer::info`): the graphics API and device.
    pub renderer: String,
    /// The window system (`patter_platform::window_system`).
    pub window_system: String,
    /// The window draws through miniquad (its version is shown).
    pub miniquad: bool,
    /// Columns and rows.
    pub grid: (u16, u16),
    /// The window in framebuffer pixels.
    pub pixels: (u32, u32),
    /// Framebuffer pixels per logical pixel.
    pub scale: f32,
    /// The font's family name.
    pub font: String,
    /// Its size in points and in pixels.
    pub points: f32,
    /// See `points`.
    pub font_px: f32,
    /// A cell in pixels.
    pub cell: (u32, u32),
    /// How many fallback fonts are configured (loaded as text needs them).
    pub fallbacks: usize,
    /// `TERM` as the child got it.
    pub term: String,
    /// The program started in the window, and its process id.
    pub program: String,
    /// See `program`.
    pub pid: u32,
    /// Scrollback rows in use, and the most kept.
    pub scrollback: (usize, usize),
    /// The configuration file in use, if one was found.
    pub config: Option<PathBuf>,
    /// The user's home directory (shown as `~` in the file's path).
    pub home: Option<PathBuf>,
}

/// Rows of `label` and `value` (those that have one), the values in a
/// column after labels of `width`.
fn rows(out: &mut String, width: usize, rows: &[(&str, String)]) {
    for (label, value) in rows.iter().filter(|(_, v)| !v.is_empty()) {
        out.push_str(&format!("{label:width$}  {value}\n"));
    }
}

/// `path` with the home directory written `~`.
fn tilde(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A number with its thousands apart (`12,345`).
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A size without a needless `.0` (`13`, `13.5`).
fn number(x: f32) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The Unicode version of the width and segmentation tables (`17.0.0`).
fn unicode() -> String {
    let (major, minor, patch) = patter_vt::UNICODE_VERSION;
    format!("{major}.{minor}.{patch}")
}

/// What the About window says: the version and the build, then this
/// window's renderer, size, font and the rest of `state`.
pub fn about_text(state: &State) -> String {
    let built = match commit() {
        Some((commit, true)) => format!("{commit}, with changes not committed"),
        Some((commit, false)) => commit.to_string(),
        None => String::from("sources outside git"),
    };
    // The profile and the target; when; the compiler: a row each.
    let parts: Vec<&str> = BUILD.split(", ").collect();
    let part = |i: usize| parts.get(i).map_or(String::new(), |p| p.to_string());
    let mut out = format!("patter {VERSION}\nA small, fast GPU terminal emulator.\n\n");
    // The longest label of both blocks: one column of values.
    let width = "Configuration".len();
    rows(
        &mut out,
        width,
        &[
            ("Built from", built),
            ("Build", parts.get(..2).map_or(BUILD.to_string(), |p| p.join(", "))),
            ("Built", part(2)),
            ("Compiler", part(3).trim_start_matches("rustc ").to_string()),
            ("Unicode", unicode()),
            ("Turbo Ferret", TURBO_FERRET.to_string()),
            ("miniquad", if state.miniquad { format!("{MINIQUAD} (patter's copy)") } else { String::new() }),
        ],
    );
    out.push('\n');
    let s = state;
    let fallbacks = match s.fallbacks {
        0 => String::new(),
        1 => String::from(", 1 fallback font"),
        n => format!(", {n} fallback fonts"),
    };
    rows(
        &mut out,
        width,
        &[
            ("Renderer", s.renderer.clone()),
            (
                "Window",
                format!("{}, {} x {} pixels, scale {}", s.window_system, s.pixels.0, s.pixels.1, number(s.scale)),
            ),
            ("Grid", format!("{} x {} cells of {} x {} pixels", s.grid.0, s.grid.1, s.cell.0, s.cell.1)),
            ("Font", format!("{} {} pt ({} px){fallbacks}", s.font, number(s.points), number(s.font_px))),
            ("Scrollback", format!("{} of {} lines", grouped(s.scrollback.0), grouped(s.scrollback.1))),
            ("Program", format!("{} (pid {})", s.program, s.pid)),
            ("TERM", s.term.clone()),
            (
                "Configuration",
                s.config.as_deref().map_or(String::from("no file: the defaults"), |p| tilde(p, s.home.as_deref())),
            ),
        ],
    );
    out.truncate(out.trim_end().len());
    out
}

/// The chords of `action` for the help, at most `most` of them (the one a
/// menu shows first); `None` if it is not bound.
fn keys(cfg: &Config, action: Action, most: usize, mac: bool) -> Option<String> {
    let chords = cfg.shortcuts(action);
    let labels: Vec<String> = chords.iter().take(most).map(|c| c.label(mac)).collect();
    (!labels.is_empty()).then(|| labels.join(", "))
}

/// What the Help window says: the keys as they are bound now (`cfg`), the
/// search bar's, and the mouse. `mac`: the macOS names and gestures.
pub fn help_text(cfg: &Config, mac: bool) -> String {
    let mut sections: Vec<(&str, Vec<(String, String)>)> = Vec::new();
    let mut section = |title: &'static str, lines: Vec<(String, String)>| sections.push((title, lines));
    let one = |name: &str, a: Action| keys(cfg, a, 3, mac).map(|k| (name.to_string(), k));
    // Two actions that go together: the first chord of each.
    let two = |name: &str, a: Action, b: Action| match (keys(cfg, a, 1, mac), keys(cfg, b, 1, mac)) {
        (Some(a), Some(b)) => Some((name.to_string(), format!("{a}, {b}"))),
        (Some(k), None) | (None, Some(k)) => Some((name.to_string(), k)),
        (None, None) => None,
    };
    let bound: Vec<(String, String)> = [
        one("Copy", Action::Copy),
        one("Paste", Action::Paste),
        one("Paste the selection", Action::PastePrimary),
        one("Select all", Action::SelectAll),
        one("Find", Action::Find),
        one("Bigger font", Action::FontBigger),
        one("Smaller font", Action::FontSmaller),
        one("Reset the font size", Action::FontReset),
        one("New window", Action::NewWindow),
        two("Page up, down", Action::ScrollPageUp, Action::ScrollPageDown),
        two("Line up, down", Action::ScrollLineUp, Action::ScrollLineDown),
        two("Top, bottom", Action::ScrollTop, Action::ScrollBottom),
        two("Previous, next prompt", Action::PreviousPrompt, Action::NextPrompt),
        one("Reload the configuration", Action::ReloadConfig),
        one("Help", Action::Help),
        one("About", Action::About),
    ]
    .into_iter()
    .flatten()
    .collect();
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    section("Keys", bound);
    section("Search bar", vec![s("Enter, Shift+Enter", "The next older, newer match"), s("Escape", "Close the bar")]);
    let alt = if mac { "Option" } else { "Alt" };
    let link = if mac { "Cmd" } else { "Ctrl" };
    let menu = if mac { "Right click, Ctrl+click" } else { "Right click" };
    section(
        "Mouse",
        vec![
            s("Drag", "Select"),
            s("Double, triple click", "Select words, lines"),
            s("Shift+click", "Extend the selection"),
            (format!("{alt}+drag"), String::from("Select a rectangle")),
            s("Middle click", "Paste the selection"),
            s("Wheel", "Scroll"),
            s(menu, "The menu"),
            (format!("{link}+point at a link"), String::from("Show where it leads")),
            (format!("{link}+click a link"), String::from("Open it")),
        ],
    );
    section(
        "When a program has the mouse (tmux, vim)",
        vec![s("Shift+drag, Shift+wheel", "Select and scroll here"), s("Shift+right click", "The menu")],
    );
    section(
        "More",
        vec![s("Every setting", "patter --print-default-config"), s("The manual", "man patter, docs/manual.md")],
    );
    // One column for every section.
    let width = sections.iter().flat_map(|(_, lines)| lines).map(|(what, _)| what.chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for (title, lines) in sections {
        out.push_str(&format!("{title}\n"));
        for (what, how) in lines {
            out.push_str(&format!("  {what:width$}  {how}\n"));
        }
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stamp `build.rs` made: the version is the package's, the build
    /// says the profile, when and the compiler, and `--version`'s line has
    /// them all.
    #[test]
    fn the_version_is_the_packages_and_the_build_says_how() {
        assert_eq!(VERSION.split('.').count(), 3, "{VERSION}");
        assert!(VERSION.split('.').all(|n| n.parse::<u32>().is_ok()), "{VERSION}");
        let line = line();
        assert!(line.starts_with(&format!("patter {VERSION} (")), "{line}");
        assert!(BUILD.contains("debug") || BUILD.contains("release"), "{BUILD}");
        assert!(BUILD.contains("rustc "), "{BUILD}");
        assert!(BUILD.contains(" UTC"), "{BUILD}");
        // This repository is in git, pins Turbo Ferret and holds its miniquad.
        let (commit, _) = commit().expect("built in the repository");
        let hash = commit.rsplit(' ').next().unwrap();
        assert!(hash.len() >= 7 && hash.bytes().all(|b| b.is_ascii_hexdigit()), "{commit}");
        assert_eq!(TURBO_FERRET.len(), 7, "{TURBO_FERRET}");
        assert!(MINIQUAD.split('.').count() == 3, "{MINIQUAD}");
    }

    fn state() -> State {
        State {
            renderer: String::from("Metal Apple M2"),
            window_system: String::from("AppKit"),
            miniquad: false,
            grid: (80, 24),
            pixels: (1296, 760),
            scale: 2.0,
            font: String::from("Menlo"),
            points: 13.0,
            font_px: 26.0,
            cell: (16, 31),
            fallbacks: 9,
            term: String::from("patter"),
            program: String::from("/bin/zsh"),
            pid: 4242,
            scrollback: (12_345, 100_000),
            config: Some(PathBuf::from("/Users/s/.config/patter/patter.conf")),
            home: Some(PathBuf::from("/Users/s")),
        }
    }

    /// The About window: the build's rows, then the window's, in columns;
    /// miniquad's version only where miniquad draws.
    #[test]
    fn about_says_what_was_built_and_what_runs() {
        let text = about_text(&state());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], format!("patter {VERSION}"));
        let row = |label: &str| {
            let start = format!("{label}  ");
            let l = lines.iter().find(|l| l.starts_with(&start)).unwrap_or_else(|| panic!("no {label} row\n{text}"));
            l[label.len()..].trim_start().to_string()
        };
        assert!(row("Built from").contains(commit().unwrap().0), "{text}");
        assert!(row("Build").contains(env!("PATTER_BUILD").split(", ").nth(1).unwrap()), "{text}");
        assert!(row("Built").ends_with(" UTC"), "{text}");
        assert!(row("Compiler").starts_with(|c: char| c.is_ascii_digit()), "{text}");
        assert_eq!(row("Unicode"), unicode());
        assert_eq!(unicode().split('.').count(), 3);
        assert_eq!(row("Turbo Ferret"), TURBO_FERRET);
        assert_eq!(row("Renderer"), "Metal Apple M2");
        assert_eq!(row("Window"), "AppKit, 1296 x 760 pixels, scale 2");
        assert_eq!(row("Grid"), "80 x 24 cells of 16 x 31 pixels");
        assert_eq!(row("Font"), "Menlo 13 pt (26 px), 9 fallback fonts");
        assert_eq!(row("Scrollback"), "12,345 of 100,000 lines");
        assert_eq!(row("Program"), "/bin/zsh (pid 4242)");
        assert_eq!(row("TERM"), "patter");
        assert_eq!(row("Configuration"), "~/.config/patter/patter.conf");
        assert!(!text.contains("miniquad"), "not drawn by miniquad:\n{text}");
        // The values start in one column.
        let col = |label: &str| lines.iter().find(|l| l.starts_with(label)).map(|l| l.rfind(&row(label)).unwrap());
        for label in ["Built from", "Unicode", "Renderer", "TERM"] {
            assert_eq!(col(label), col("Configuration"), "{label}\n{text}");
        }

        let mq = State { miniquad: true, config: None, fallbacks: 1, points: 11.5, ..state() };
        let text = about_text(&mq);
        assert!(text.contains(&format!("miniquad       {MINIQUAD} (patter's copy)\n")), "{text}");
        assert!(text.contains("Configuration  no file: the defaults"), "{text}");
        assert!(text.contains("Menlo 11.5 pt (26 px), 1 fallback font\n"), "{text}");
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    /// The Help window lists the keys as they are bound: the defaults, a
    /// binding of the user's first, nothing for an action without a key.
    #[test]
    fn help_lists_the_keys_as_bound() {
        let line = |text: &str, what: &str| {
            let l = text.lines().find(|l| l.trim_start().starts_with(what));
            l.map(|l| l.trim_start()[what.len()..].trim_start().to_string())
        };
        // The defaults of this platform, and those of Linux anywhere
        // (macOS adds its Cmd chords).
        let cfg = Config::default();
        let mut everywhere = Config::default();
        everywhere.keybindings.retain(|(c, _)| !c.mods.logo);
        let linux = help_text(&everywhere, false);
        let on_mac = cfg!(target_os = "macos");
        let copy = if on_mac { "Cmd+C, Ctrl+Shift+C" } else { "Ctrl+Shift+C" };
        assert_eq!(line(&help_text(&cfg, on_mac), "Copy").as_deref(), Some(copy));
        assert_eq!(line(&linux, "Paste").as_deref(), Some("Ctrl+Shift+V, Shift+Insert"));
        assert_eq!(line(&linux, "Page up, down").as_deref(), Some("Shift+PageUp, Shift+PageDown"));
        assert_eq!(line(&linux, "Top, bottom").as_deref(), Some("Shift+Home, Shift+End"));
        assert_eq!(line(&linux, "Reload the configuration"), None, "not bound by default");
        assert_eq!(line(&linux, "Alt+drag").as_deref(), Some("Select a rectangle"));
        assert_eq!(line(&help_text(&cfg, true), "Option+drag").as_deref(), Some("Select a rectangle"));
        assert!(linux.contains("Ctrl+click a link") && help_text(&cfg, true).contains("Cmd+click a link"));
        // Every line fits a window of 80 columns less the message window's
        // margins.
        for text in [&linux, &help_text(&cfg, on_mac)] {
            let longest = text.lines().map(|l| l.chars().count()).max().unwrap();
            assert!(longest <= 62, "{longest} columns:\n{text}");
        }

        let (cfg, problems) = Config::from_text(
            "[keybindings]\n\"f5\" = \"reload_config\"\n\"ctrl+shift+c\" = \"none\"\n\"alt+c\" = \"copy\"\n\
             \"shift+pageup\" = \"none\"\n\"f1\" = \"help\"\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        let text = help_text(&cfg, false);
        assert_eq!(line(&text, "Reload the configuration").as_deref(), Some("F5"));
        assert_eq!(line(&text, "Help").as_deref(), Some("F1"));
        let copy = line(&text, "Copy").unwrap();
        assert!(copy.starts_with("Alt+C") && !copy.contains("Ctrl+Shift+C"), "{copy}");
        assert_eq!(line(&text, "Page up, down").as_deref(), Some("Shift+PageDown"), "one of the pair is left");
    }
}
