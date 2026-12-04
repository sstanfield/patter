//! patter's settings (`PLAN.md` 11.2): what each key of `patter.conf`
//! means, the defaults, the key bindings and their actions. The file
//! format is `patter_session::conf`'s (pitter's configuration has it too):
//! mistakes do not stop the terminal; each is reported as
//! `file:line:column: message` and that key keeps its default.

use std::path::{Path, PathBuf};

use patter_session::conf::{
    Entry, Problem, Report, Value, one_of, want_bool, want_color, want_int, want_num, want_optional_str, want_str,
};
use patter_vt::{CursorShape, Osc52, Rgb};

/// A key with modifiers, as written in `[keybindings]` (`patter-keys`').
pub use patter_keys::Chord;
/// Option as Alt on macOS (`patter_session::keys`').
pub use patter_session::keys::OptionAsAlt;

/// What BEL does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bell {
    /// Nothing.
    None,
    /// Flash the window.
    Visual,
}

/// Linux window system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// X11, falling back to Wayland.
    X11,
    /// Wayland, falling back to X11.
    Wayland,
}

/// An application action a key can trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Copy the selection to the clipboard.
    Copy,
    /// Paste the clipboard.
    Paste,
    /// Paste the primary selection (what was last selected).
    PastePrimary,
    /// Select everything: scrollback and screen.
    SelectAll,
    /// Open the search bar.
    Find,
    /// Bigger font.
    FontBigger,
    /// Smaller font.
    FontSmaller,
    /// The configured font size.
    FontReset,
    /// Scroll back a page.
    ScrollPageUp,
    /// Scroll forward a page.
    ScrollPageDown,
    /// Scroll back a line.
    ScrollLineUp,
    /// Scroll forward a line.
    ScrollLineDown,
    /// The oldest line.
    ScrollTop,
    /// The live screen.
    ScrollBottom,
    /// A new window in the current directory.
    NewWindow,
    /// Scroll to the prompt before the top of the view (OSC 133 marks).
    PreviousPrompt,
    /// Scroll to the prompt after the top of the view.
    NextPrompt,
    /// Read the configuration file again (also on SIGUSR1).
    ReloadConfig,
    /// Show the keys and mouse gestures (the menu's Help).
    Help,
    /// Show what this patter is: version, build, renderer, window.
    About,
    /// Nothing: removes a default binding (the key goes to the terminal).
    None,
}

/// Is key pass-through in force? When the program asked for it (`mode`)
/// and is still there: once the child has ended (the window held open by
/// `--hold`) nobody reads the keys, and patter's chords act again (D-85:
/// reset and the child's exit end the mode).
pub fn passthrough_in_force(mode: bool, child_ended: bool) -> bool {
    mode && !child_ended
}

/// Under key pass-through: does a chord go to the program? Yes if it is
/// bound to a session action (copy only with nothing `selected` here), or
/// bound to nothing and held with Cmd (`logo`).
pub fn passes_through(bound: Option<Action>, logo: bool, selected: bool) -> bool {
    match bound {
        Some(Action::Copy) => !selected,
        Some(a) => a.is_session(),
        None => logo,
    }
}

impl Action {
    /// A session action (D-91): what the terminal does to the session
    /// shown, which a program under key pass-through (pitter) does to its
    /// own focused pane instead. The others are the window's (pastes, which
    /// read the clipboard; fonts; windows; configuration; Help, About) and
    /// are never passed.
    pub fn is_session(self) -> bool {
        matches!(
            self,
            Action::Copy
                | Action::Find
                | Action::SelectAll
                | Action::ScrollPageUp
                | Action::ScrollPageDown
                | Action::ScrollLineUp
                | Action::ScrollLineDown
                | Action::ScrollTop
                | Action::ScrollBottom
                | Action::PreviousPrompt
                | Action::NextPrompt
        )
    }

    const NAMES: [(&str, Action); 21] = [
        ("find", Action::Find),
        ("copy", Action::Copy),
        ("paste", Action::Paste),
        ("paste_primary", Action::PastePrimary),
        ("select_all", Action::SelectAll),
        ("font_bigger", Action::FontBigger),
        ("font_smaller", Action::FontSmaller),
        ("font_reset", Action::FontReset),
        ("scroll_page_up", Action::ScrollPageUp),
        ("scroll_page_down", Action::ScrollPageDown),
        ("scroll_line_up", Action::ScrollLineUp),
        ("scroll_line_down", Action::ScrollLineDown),
        ("scroll_top", Action::ScrollTop),
        ("scroll_bottom", Action::ScrollBottom),
        ("new_window", Action::NewWindow),
        ("previous_prompt", Action::PreviousPrompt),
        ("next_prompt", Action::NextPrompt),
        ("reload_config", Action::ReloadConfig),
        ("help", Action::Help),
        ("about", Action::About),
        ("none", Action::None),
    ];

    fn parse(s: &str) -> Option<Action> {
        Action::NAMES.iter().find(|(n, _)| *n == s).map(|(_, a)| *a)
    }
}

/// The colors.
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    /// Default text.
    pub foreground: Rgb,
    /// Default background.
    pub background: Rgb,
    /// Cursor (`None`: the text color, inverted).
    pub cursor: Option<Rgb>,
    /// Selection background.
    pub selection: Rgb,
    /// The 16 ANSI colors (`None`: patter's defaults).
    pub ansi: [Option<Rgb>; 16],
}

/// Everything configurable.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The file's lines that applied (a reload keeps their values for
    /// lines with problems).
    pub applied: patter_session::conf::Applied,
    /// Family name or path.
    pub font: Option<String>,
    /// Points.
    pub font_size: f32,
    /// Family name or path.
    pub bold_font: Option<String>,
    /// Family name or path.
    pub italic_font: Option<String>,
    /// Family name or path.
    pub bold_italic_font: Option<String>,
    /// Family names or paths, tried in order after the built-in ones.
    pub fallback_fonts: Vec<String>,
    /// Coverage gamma (1 = as rasterized; higher = heavier).
    pub font_gamma: f32,
    /// Draw the font's ligatures for code (`->`, `!=`) where it has them.
    pub font_ligatures: bool,
    /// Line height multiplier.
    pub line_height: f32,
    /// Pixels added to the cell width.
    pub cell_width_adjust: i32,
    /// Space around the grid, in logical pixels.
    pub padding: u32,
    /// Colors.
    pub colors: Colors,
    /// Bold text in the 8 basic colors uses the bright ones.
    pub bold_is_bright: bool,
    /// Cursor shape.
    pub cursor_shape: CursorShape,
    /// Blink the cursor when applications ask for it.
    pub cursor_blink: bool,
    /// Scrollback lines.
    pub scrollback_lines: usize,
    /// The program to run (default: the user's shell).
    pub shell: Option<String>,
    /// `TERM` (default: `patter` if installed, else `xterm-256color`).
    pub term: Option<String>,
    /// East Asian Ambiguous width: 1 or 2.
    pub ambiguous_width: u8,
    /// macOS Option as Alt.
    pub macos_option_as_alt: OptionAsAlt,
    /// Linux window system.
    pub backend: Backend,
    /// BEL.
    pub bell: Bell,
    /// OSC 52.
    pub osc52: Osc52,
    /// Strip control characters from pastes.
    pub paste_sanitize: bool,
    /// Selecting also copies to the clipboard (it always sets the primary
    /// selection).
    pub copy_on_select: bool,
    /// Characters that end a word for double-click selection.
    pub word_separators: String,
    /// Lines the wheel scrolls per notch (a trackpad's fractions of a
    /// notch add up).
    pub wheel_lines: f32,
    /// Programs may ask for the session's chords (key pass-through, D-91):
    /// pitter then gets copy, find, scrolling and Cmd chords.
    pub key_passthrough: bool,
    /// Ask before closing while a program other than the shell runs.
    pub confirm_close: bool,
    /// Ask before pasting several lines into a program that does not use
    /// bracketed paste.
    pub confirm_multiline_paste: bool,
    /// Key bindings (later entries win).
    pub keybindings: Vec<(Chord, Action)>,
}

/// The default key bindings. The Ctrl+Shift set is bound on every platform,
/// so the same keys work on macOS and Linux (Steve switches between them);
/// macOS adds its usual Cmd shortcuts.
fn default_keybindings() -> Vec<(Chord, Action)> {
    const EVERYWHERE: &[(&str, Action)] = &[
        ("ctrl+shift+c", Action::Copy),
        ("ctrl+shift+v", Action::Paste),
        ("ctrl+shift+a", Action::SelectAll),
        ("ctrl+shift+f", Action::Find),
        ("shift+insert", Action::Paste),
        ("ctrl+shift+=", Action::FontBigger),
        ("ctrl+shift+-", Action::FontSmaller),
        ("ctrl+shift+0", Action::FontReset),
        ("ctrl+shift+n", Action::NewWindow),
        ("shift+pageup", Action::ScrollPageUp),
        ("shift+pagedown", Action::ScrollPageDown),
        ("shift+home", Action::ScrollTop),
        ("shift+end", Action::ScrollBottom),
        ("ctrl+shift+up", Action::ScrollLineUp),
        ("ctrl+shift+down", Action::ScrollLineDown),
        ("ctrl+shift+z", Action::PreviousPrompt),
        ("ctrl+shift+x", Action::NextPrompt),
    ];
    const MACOS: &[(&str, Action)] = &[
        ("cmd+c", Action::Copy),
        ("cmd+v", Action::Paste),
        ("cmd+a", Action::SelectAll),
        ("cmd+f", Action::Find),
        ("cmd+=", Action::FontBigger),
        ("cmd+shift+=", Action::FontBigger),
        ("cmd+-", Action::FontSmaller),
        ("cmd+0", Action::FontReset),
        ("cmd+n", Action::NewWindow),
        ("cmd+up", Action::ScrollLineUp),
        ("cmd+down", Action::ScrollLineDown),
        ("cmd+shift+up", Action::PreviousPrompt),
        ("cmd+shift+down", Action::NextPrompt),
    ];
    let mac: &[(&str, Action)] = if cfg!(target_os = "macos") { MACOS } else { &[] };
    EVERYWHERE.iter().chain(mac).map(|(c, a)| (Chord::parse(c).expect("default chord"), *a)).collect()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            applied: Default::default(),
            font: None,
            font_size: if cfg!(target_os = "macos") { 13.0 } else { 11.0 },
            bold_font: None,
            italic_font: None,
            bold_italic_font: None,
            fallback_fonts: Vec::new(),
            font_gamma: 1.0,
            font_ligatures: false,
            line_height: 1.0,
            cell_width_adjust: 0,
            padding: 2,
            colors: Colors {
                foreground: patter_vt::Palette::default().foreground,
                background: patter_vt::Palette::default().background,
                cursor: None,
                selection: Rgb { r: 0x44, g: 0x5a, b: 0x80 },
                ansi: [None; 16],
            },
            bold_is_bright: false,
            cursor_shape: CursorShape::Block,
            cursor_blink: false,
            scrollback_lines: 10_000,
            shell: None,
            term: None,
            ambiguous_width: 1,
            macos_option_as_alt: OptionAsAlt::None,
            backend: Backend::X11,
            bell: Bell::Visual,
            osc52: Osc52::Copy,
            paste_sanitize: true,
            key_passthrough: true,
            copy_on_select: false,
            wheel_lines: 3.0,
            word_separators: patter_vt::DEFAULT_WORD_SEPARATORS.to_string(),
            confirm_close: true,
            confirm_multiline_paste: false,
            keybindings: default_keybindings(),
        }
    }
}

/// Keys accepted now and used by later milestones (no warning for them).
const LATER: &[&str] = &["vsync"];

const COLOR_NAMES: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "bright_black",
    "bright_red",
    "bright_green",
    "bright_yellow",
    "bright_blue",
    "bright_magenta",
    "bright_cyan",
    "bright_white",
];

impl Config {
    fn apply(&mut self, e: &Entry) -> Result<(), String> {
        let v = &e.value;
        match (e.section.as_str(), e.key.as_str()) {
            ("", "font") => self.font = want_optional_str(v)?,
            ("", "font_size") => self.font_size = want_num(v, 1.0, 500.0)? as f32,
            ("", "bold_font") => self.bold_font = want_optional_str(v)?,
            ("", "italic_font") => self.italic_font = want_optional_str(v)?,
            ("", "bold_italic_font") => self.bold_italic_font = want_optional_str(v)?,
            ("", "fallback_fonts") => {
                let Value::List(items) = v else { return Err(format!("expected a list, found {}", v.kind())) };
                self.fallback_fonts =
                    items.iter().map(|i| want_str(i).map(str::to_string)).collect::<Result<_, _>>()?;
            }
            ("", "font_gamma") => self.font_gamma = want_num(v, 0.25, 4.0)? as f32,
            ("", "font_ligatures") => self.font_ligatures = want_bool(v)?,
            ("", "line_height") => self.line_height = want_num(v, 0.5, 3.0)? as f32,
            ("", "cell_width_adjust") => self.cell_width_adjust = want_int(v, -20, 50)? as i32,
            ("", "padding") => self.padding = want_int(v, 0, 200)? as u32,
            ("", "bold_is_bright") => self.bold_is_bright = want_bool(v)?,
            ("", "cursor_shape") => {
                self.cursor_shape = one_of(
                    v,
                    &[("block", CursorShape::Block), ("underline", CursorShape::Underline), ("bar", CursorShape::Bar)],
                )?
            }
            ("", "cursor_blink") => self.cursor_blink = want_bool(v)?,
            ("", "scrollback_lines") => self.scrollback_lines = want_int(v, 0, 1_000_000)? as usize,
            ("", "shell") => self.shell = want_optional_str(v)?,
            ("", "term") => self.term = want_optional_str(v)?,
            ("", "ambiguous_width") => self.ambiguous_width = want_int(v, 1, 2)? as u8,
            ("", "macos_option_as_alt") => {
                self.macos_option_as_alt = one_of(
                    v,
                    &[
                        ("none", OptionAsAlt::None),
                        ("left", OptionAsAlt::Left),
                        ("right", OptionAsAlt::Right),
                        ("both", OptionAsAlt::Both),
                    ],
                )?
            }
            ("", "backend") => self.backend = one_of(v, &[("x11", Backend::X11), ("wayland", Backend::Wayland)])?,
            ("", "bell") => self.bell = one_of(v, &[("none", Bell::None), ("visual", Bell::Visual)])?,
            ("", "osc52") => {
                self.osc52 = one_of(v, &[("off", Osc52::Off), ("copy", Osc52::Copy), ("copy-paste", Osc52::CopyPaste)])?
            }
            ("", "paste_sanitize") => self.paste_sanitize = want_bool(v)?,
            ("", "copy_on_select") => self.copy_on_select = want_bool(v)?,
            ("", "wheel_lines") => self.wheel_lines = want_num(v, 0.1, 100.0)? as f32,
            ("", "key_passthrough") => self.key_passthrough = want_bool(v)?,
            ("", "word_separators") => self.word_separators = want_str(v)?.to_string(),
            ("", "confirm_close") => self.confirm_close = want_bool(v)?,
            ("", "confirm_multiline_paste") => self.confirm_multiline_paste = want_bool(v)?,
            ("", k) if LATER.contains(&k) => {}
            ("colors", "foreground") => self.colors.foreground = want_color(v)?,
            ("colors", "background") => self.colors.background = want_color(v)?,
            ("colors", "cursor") => self.colors.cursor = Some(want_color(v)?),
            ("colors", "selection") => self.colors.selection = want_color(v)?,
            ("colors", k) => {
                let i = COLOR_NAMES
                    .iter()
                    .position(|n| *n == k)
                    .or_else(|| {
                        k.strip_prefix("color")
                            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                            .and_then(|n| n.parse::<usize>().ok())
                            .filter(|n| *n < 16)
                    })
                    .ok_or_else(|| format!("unknown color `{k}` (foreground, background, cursor, selection, color0 to color15, black ... bright_white)"))?;
                self.colors.ansi[i] = Some(want_color(v)?);
            }
            ("keybindings", chord) => {
                let c = Chord::parse(chord).ok_or_else(|| format!("cannot read the key `{chord}`"))?;
                let name = want_str(v)?;
                let a = Action::parse(name).ok_or_else(|| {
                    let names: Vec<_> = Action::NAMES.iter().map(|(n, _)| *n).collect();
                    format!("unknown action \"{name}\" ({})", names.join(", "))
                })?;
                self.keybindings.push((c, a));
            }
            ("", k) => return Err(format!("unknown key `{k}`")),
            (s, _) => return Err(format!("unknown section `[{s}]`")),
        }
        Ok(())
    }

    /// The configuration from a file's text; problems are reported with
    /// their location and leave the defaults in place.
    #[cfg(test)]
    pub fn from_text(text: &str) -> (Config, Vec<Problem>) {
        Config::reloaded(text, None)
    }

    /// The same on a reload over `old`: a line with a problem keeps the
    /// value `old` had from its file for that key (not the default), and
    /// says so.
    pub fn reloaded(text: &str, old: Option<&Config>) -> (Config, Vec<Problem>) {
        let (entries, mut problems) = patter_session::conf::parse(text);
        let mut cfg = Config::default();
        for e in &entries {
            match cfg.apply(e) {
                Ok(()) => cfg.applied.record(&e.section, &e.key, &e.value),
                Err(mut msg) => {
                    if let Some(prev) = old.and_then(|o| o.applied.last(&e.section, &e.key)) {
                        let prev = Entry { value: prev.clone(), ..e.clone() };
                        if cfg.apply(&prev).is_ok() {
                            cfg.applied.record(&e.section, &e.key, &prev.value);
                            msg.push_str(patter_session::conf::KEPT);
                        }
                    }
                    problems.push(Problem { line: e.line, col: e.col, msg });
                }
            }
        }
        problems.sort_by_key(|p| (p.line, p.col));
        (cfg, problems)
    }

    /// The action bound to a key, if any (the last binding wins; see
    /// `patter_keys::lookup`). `Some(Action::None)` for a key whose
    /// default binding was removed.
    pub fn action(&self, key: patter_platform::KeyCode, mods: patter_platform::Mods) -> Option<Action> {
        patter_keys::lookup(&self.keybindings, key, mods)
    }

    /// The action a key triggers, if any: [`Config::action`] without the
    /// removed bindings (the key goes to the terminal).
    pub fn bound(&self, key: patter_platform::KeyCode, mods: patter_platform::Mods) -> Option<Action> {
        self.action(key, mods).filter(|a| *a != Action::None)
    }

    /// The chords that trigger `action` now, the one to show first first:
    /// the user's own bindings, newest first; then the defaults, on macOS
    /// the Cmd ones before the others.
    pub fn shortcuts(&self, action: Action) -> Vec<Chord> {
        patter_keys::shortcuts(&self.keybindings, default_keybindings().len(), &action)
    }

    /// How the keyboard treats Option: the setting on macOS, `None`
    /// elsewhere (Alt is always Alt).
    pub fn option_as_alt(&self) -> Option<OptionAsAlt> {
        cfg!(target_os = "macos").then_some(self.macos_option_as_alt)
    }

    /// The chord to show for `action` in a menu, if it has one.
    pub fn shortcut(&self, action: Action) -> Option<Chord> {
        self.shortcuts(action).into_iter().next()
    }

    /// The terminal's options (at start and after a reload).
    pub fn term_options(&self) -> patter_vt::TermOptions {
        patter_vt::TermOptions {
            scrollback_lines: self.scrollback_lines,
            ambiguous_wide: self.ambiguous_width == 2,
            osc52: self.osc52,
            palette: self.palette(),
            cursor_shape: self.cursor_shape,
            // patter's version (XTVERSION, DA2), not the core crate's.
            version: String::from(crate::about::VERSION),
            key_passthrough: self.key_passthrough,
            ..patter_vt::TermOptions::default()
        }
    }

    /// The terminal's palette.
    pub fn palette(&self) -> patter_vt::Palette {
        let mut p = patter_vt::Palette {
            foreground: self.colors.foreground,
            background: self.colors.background,
            cursor: self.colors.cursor,
            ..Default::default()
        };
        for (i, c) in self.colors.ansi.iter().enumerate() {
            if let Some(c) = c {
                p.colors[i] = *c;
            }
        }
        p
    }
}

/// Where the configuration file is looked for, in order.
pub fn default_paths() -> Vec<PathBuf> {
    patter_session::conf::default_paths("patter")
}

/// Problems in a file, for the window: its name, then one "line N: message"
/// each.
pub type Problems = (String, Vec<String>);

/// Loads the configuration: `explicit` if given (an error if unreadable),
/// else the first default path that exists, else the defaults. Problems in
/// the file are printed to stderr and returned (the window shows them too)
/// as the file's name and one "line N: message" per problem.
pub fn load(explicit: Option<&Path>) -> Result<(Config, Option<PathBuf>, Option<Problems>), String> {
    reload(explicit, None)
}

/// [`load`] on a reload over `old`: a line with a problem keeps its key's
/// value in `old` ([`Config::reloaded`]).
pub fn reload(
    explicit: Option<&Path>,
    old: Option<&Config>,
) -> Result<(Config, Option<PathBuf>, Option<Problems>), String> {
    let path = match explicit {
        Some(p) => Some(p.to_path_buf()),
        None => default_paths().into_iter().find(|p| p.is_file()),
    };
    let Some(path) = path else { return Ok((Config::default(), None, None)) };
    let text = patter_session::conf::read(&path)?;
    let (cfg, problems) = Config::reloaded(&text, old);
    if !problems.is_empty() {
        eprint!("{}", Report { path: &path, problems: &problems });
    }
    let report = (!problems.is_empty()).then(|| {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        (name, problems.iter().map(|p| format!("line {}: {}", p.line, p.msg)).collect())
    });
    Ok((cfg, Some(path), report))
}

/// `patter --print-default-config`: every key, commented out, with its default.
pub const DEFAULT_CONFIG: &str = r##"# patter configuration. Location: $XDG_CONFIG_HOME/patter/patter.conf
# (~/.config/patter/patter.conf); on macOS also
# ~/Library/Application Support/patter/patter.conf.
# The format is a subset of TOML. Every line here shows a default.

# Fonts: a family name ("DejaVu Sans Mono") or a file path. Without a
# font, patter uses Menlo (macOS) or DejaVu Sans Mono / the first monospaced
# family it finds (Linux); `patter --list-fonts` shows what it can see.
# Missing bold or italic faces are synthesized.
# font = ""
# bold_font = ""
# italic_font = ""
# bold_italic_font = ""
# Tried in order for characters the font lacks (before patter's built-in list).
# For example, ["STIX Two Math"] (macOS) draws ⎿ and the other bracket
# pieces full height, where Apple Symbols, first in the built-in list, has a
# small L.
# fallback_fonts = []
# Points (13 on macOS, 11 elsewhere).
# font_size = 11
# Heavier (above 1) or lighter text.
# font_gamma = 1.0
# Ligatures for code: a font that has them (Fira Code, JetBrains Mono,
# Cascadia Code, Victor Mono, Monaspace) draws -> != === as one shape.
# The word under the cursor stays plain.
# font_ligatures = false
# line_height = 1.0
# cell_width_adjust = 0
# Space around the text, in logical pixels.
# padding = 2

# bold_is_bright = false
# "block", "underline" or "bar".
# cursor_shape = "block"
# Blink when applications ask for a blinking cursor.
# cursor_blink = false
# scrollback_lines = 10000
# The program to run (default: $SHELL).
# shell = ""
# TERM (default: "patter" if its terminfo entry is installed, else
# "xterm-256color"; `patter --install-terminfo` installs it).
# term = ""
# Width of East Asian Ambiguous characters: 1 or 2.
# ambiguous_width = 1
# macOS: "none" (Option types characters such as é), "left", "right" or
# "both": which Option keys send ESC prefixes like Alt (the other one keeps
# typing characters).
# macos_option_as_alt = "none"
# Linux: "x11" or "wayland" (each falls back to the other).
# backend = "x11"
# "none" or "visual".
# bell = "visual"
# Applications may set the clipboard ("copy"), also read it ("copy-paste"),
# or neither ("off").
# osc52 = "copy"
# Remove control characters from pasted text.
# paste_sanitize = true
# Selecting always sets the primary selection (middle click pastes it);
# this also puts the selection on the clipboard.
# copy_on_select = false
# Characters that end a word for double-click selection.
# word_separators = " \t`'\"()[]{}<>|,;│"
# Lines the wheel scrolls per notch (0.1 to 100; a trackpad's fractions of
# a notch add up). A program that takes the mouse gets one wheel event per
# notch whatever this is.
# wheel_lines = 3
# Programs may ask for the keys patter would use on this session (copy,
# find, select all, scrolling, prompt jumps) and for Cmd chords: pitter
# asks, so they act in its focused pane. false: patter keeps them.
# key_passthrough = true
# Ask before closing the window while a program other than the shell runs.
# confirm_close = true
# Ask before pasting several lines into a program without bracketed paste.
# confirm_multiline_paste = false

[colors]
# foreground = "#e5e5e5"
# background = "#000000"
# cursor = "#e5e5e5"
# selection = "#445a80"
# The 16 ANSI colors, as color0 to color15 or by name:
# black, red, green, yellow, blue, magenta, cyan, white,
# bright_black, ..., bright_white. Unset ones keep patter's defaults.
# red = "#cd0000"

[keybindings]
# "ctrl+shift+c" = "copy"
# Actions: copy, paste, paste_primary, select_all, find, font_bigger,
# font_smaller, font_reset, scroll_page_up, scroll_page_down,
# scroll_line_up, scroll_line_down, scroll_top, scroll_bottom, new_window,
# previous_prompt, next_prompt (shell integration: OSC 133), reload_config
# (not bound by default; also in the context menu and on SIGUSR1), help and
# about (the context menu's windows; not bound by default), none (removes a
# default binding).
# Defaults (every platform, macOS too): ctrl+shift+c copy, ctrl+shift+v /
# shift+insert paste, ctrl+shift+a select all, ctrl+shift+f find,
# ctrl+shift+= bigger, ctrl+shift+- smaller, ctrl+shift+0 reset,
# ctrl+shift+n new window, ctrl+shift+up/down one line, ctrl+shift+z/x
# previous/next prompt.
# Also on macOS: cmd+c copy, cmd+v paste, cmd+a select all, cmd+f find,
# cmd+= / cmd+shift+= bigger, cmd+- smaller, cmd+0 reset, cmd+n new window,
# cmd+up/down one line, cmd+shift+up/down previous/next prompt.
# Mouse: drag selects, double click a word, triple click a line, Shift+click
# extends, Alt/Option+drag a rectangle, middle click pastes the selection.
# When a program takes the mouse (vim, htop, tmux), hold Shift to select.
# Right click (or Ctrl+click on macOS) opens the context menu.
# Everywhere: shift+pageup/pagedown a page, shift+home/end top/bottom.
"##;

#[cfg(test)]
mod tests {
    /// pitter's direct chords are its own: patter binds none of them (they
    /// reach pitter through patter, P6). The actions both programs have
    /// take the same chords in both (the multiplexer plan's S-3, S-8).
    #[test]
    fn default_keys_agree_with_pitters() {
        use patter_mux::command::{CMD_BINDINGS, DEFAULT_BINDINGS};
        let ours = super::default_keybindings();
        let name = |a: &super::Action| super::Action::NAMES.iter().find(|(_, x)| x == a).map(|(n, _)| *n);
        // Both programs add their Cmd chords on macOS only.
        // pitter binds its Cmd chords everywhere (they come only from a
        // patter that passes them); patter binds Cmd on macOS only.
        let mac: &[(&str, &str)] = if cfg!(target_os = "macos") { CMD_BINDINGS } else { &[] };
        let pitter: Vec<(Chord, &str)> = DEFAULT_BINDINGS
            .iter()
            .chain(mac)
            .filter(|(k, _)| !k.starts_with("leader"))
            .map(|(k, c)| (Chord::parse(k).unwrap(), *c))
            .collect();
        // The actions that mean the same in both: what a pane does (the
        // plan's section 8). `new_window` is in both with two meanings (an
        // OS window in patter, a pitter window in pitter): not shared.
        const SHARED: &[&str] = &[
            "copy",
            "find",
            "select_all",
            "scroll_page_up",
            "scroll_page_down",
            "scroll_line_up",
            "scroll_line_down",
            "scroll_top",
            "scroll_bottom",
            "previous_prompt",
            "next_prompt",
            "reload_config",
        ];
        for (chord, cmd) in &pitter {
            let shared = SHARED.contains(cmd);
            let mine = ours.iter().find(|(c, _)| c == chord).map(|(_, a)| name(a));
            if shared {
                assert_eq!(mine, Some(Some(*cmd)), "{chord:?}: pitter's {cmd}, patter's {mine:?}");
            } else {
                assert_eq!(mine, None, "{chord:?} is pitter's {cmd}, patter binds it too");
            }
        }
        // And patter's chords for those actions are pitter's too.
        for (chord, a) in &ours {
            let Some(n) = name(a) else { continue };
            if SHARED.contains(&n) && pitter.iter().any(|(_, c)| *c == n) {
                assert!(pitter.contains(&(*chord, n)), "patter's {chord:?} for {n} is not pitter's");
            }
        }
    }

    use super::*;

    use patter_session::keys::{Keyboard, Outcome};
    use patter_vt::Modes;

    /// Modifiers by letter: s, c, a (Alt, side unknown), l (logo), L / R.
    fn m(s: &str) -> patter_platform::Mods {
        let (left, right) = (s.contains('L'), s.contains('R'));
        patter_platform::Mods {
            shift: s.contains('s'),
            ctrl: s.contains('c'),
            alt: s.contains('a') || left || right,
            logo: s.contains('l'),
            left_alt: left,
            right_alt: right,
        }
    }

    /// A key through patter's bindings, then the keyboard.
    fn press(
        k: &mut Keyboard,
        cfg: &Config,
        key: patter_platform::KeyCode,
        mods: patter_platform::Mods,
    ) -> Outcome<Action> {
        k.key(key, mods, false, cfg.bound(key, mods), &Modes::default())
    }

    /// A binding written `alt+...` matches either Option key.
    #[test]
    fn bindings_ignore_the_alt_side() {
        use patter_platform::KeyCode;
        let mut cfg = Config { keybindings: Vec::new(), ..Config::default() };
        cfg.keybindings.push((Chord::parse("alt+enter").unwrap(), Action::Paste));
        for side in ["a", "L", "R"] {
            assert_eq!(cfg.action(KeyCode::Enter, m(side)), Some(Action::Paste), "{side}");
        }
    }

    #[test]
    fn bindings_win_and_none_unbinds() {
        use patter_platform::KeyCode;
        let mut cfg = Config::default();
        let paste = if cfg!(target_os = "macos") { ('v', m("l")) } else { ('v', m("cs")) };
        let mut k = Keyboard::new(cfg.option_as_alt());
        assert_eq!(press(&mut k, &cfg, KeyCode::Char(paste.0), paste.1), Outcome::Action(Action::Paste));
        assert_eq!(press(&mut k, &cfg, KeyCode::PageUp, m("s")), Outcome::Action(Action::ScrollPageUp));
        // Unbound: Shift+PageUp goes to the child.
        cfg.keybindings.push((Chord::parse("shift+pageup").unwrap(), Action::None));
        assert_eq!(press(&mut k, &cfg, KeyCode::PageUp, m("s")), Outcome::Send(b"\x1b[5;2~".to_vec()));
    }

    /// A key bound by default gets no release with the kitty protocol: the
    /// program never saw it go down (review, after M9).
    #[test]
    fn a_bound_key_gets_no_release() {
        use patter_platform::KeyCode;
        let cfg = Config::default();
        let three = Modes { kitty_keyboard: 3, ..Modes::default() };
        let mut k = Keyboard::new(cfg.option_as_alt());
        let out = k.key(KeyCode::PageUp, m("s"), false, cfg.bound(KeyCode::PageUp, m("s")), &three);
        assert!(matches!(out, Outcome::Action(_)));
        assert_eq!(k.key_up(KeyCode::PageUp, m("s"), &three), b"");
    }

    #[test]
    fn config_keys_and_mistakes() {
        let (c, p) = Config::from_text(
            "font = \"Iosevka\"\nfont_size = 14\npadding = -1\ncursor_shape = \"bar\"\nbell = \"loud\"\nwat = 1\n\
             [colors]\nbackground = \"#102030\"\nred = \"#ff0000\"\ncolor12 = \"#0000ff\"\ncolor16 = \"#000000\"\nfg = \"#fff\"\n\
             [keybindings]\n\"ctrl+shift+c\" = \"none\"\n\"alt+enter\" = \"paste\"\n\"hyper+x\" = \"copy\"\n\"ctrl+x\" = \"fly\"",
        );
        assert_eq!(c.font.as_deref(), Some("Iosevka"));
        assert_eq!(c.font_size, 14.0);
        assert_eq!(c.padding, Config::default().padding);
        assert_eq!(c.cursor_shape, CursorShape::Bar);
        assert_eq!(c.bell, Bell::Visual);
        assert_eq!(c.colors.background, Rgb { r: 0x10, g: 0x20, b: 0x30 });
        assert_eq!(c.palette().colors[1], Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(c.palette().colors[12], Rgb { r: 0, g: 0, b: 255 });
        let lines: Vec<_> = p.iter().map(|p| p.line).collect();
        assert_eq!(lines, [3, 5, 6, 11, 12, 16, 17], "{p:?}");
        use patter_platform::{KeyCode, Mods};
        let ctrl_shift = Mods { ctrl: true, shift: true, ..Mods::default() };
        assert_eq!(c.action(KeyCode::Char('c'), ctrl_shift), Some(Action::None));
        assert_eq!(c.action(KeyCode::Enter, Mods { alt: true, ..Mods::default() }), Some(Action::Paste));
        assert_eq!(c.action(KeyCode::Char('c'), Mods::default()), None);
    }

    /// The Ctrl+Shift shortcuts work on every platform, so the same keys
    /// serve on macOS and Linux (Steve, 2026-12-01: only Cmd worked on
    /// macOS); macOS keeps its Cmd ones too.
    #[test]
    fn ctrl_shift_shortcuts_work_everywhere() {
        use patter_platform::{KeyCode as K, Mods};
        let c = Config::default();
        let ctrl_shift = Mods { ctrl: true, shift: true, ..Mods::default() };
        for (k, a) in [
            ('c', Action::Copy),
            ('v', Action::Paste),
            ('a', Action::SelectAll),
            ('f', Action::Find),
            ('n', Action::NewWindow),
            ('z', Action::PreviousPrompt),
        ] {
            assert_eq!(c.action(K::Char(k), ctrl_shift), Some(a), "ctrl+shift+{k}");
        }
        assert_eq!(c.action(K::Up, ctrl_shift), Some(Action::ScrollLineUp));
        let cmd = Mods { logo: true, ..Mods::default() };
        let want = if cfg!(target_os = "macos") { Some(Action::Copy) } else { None };
        assert_eq!(c.action(K::Char('c'), cmd), want);
        // Ctrl+C alone still goes to the program.
        assert_eq!(c.action(K::Char('c'), Mods { ctrl: true, ..Mods::default() }), None);
    }

    /// A byte-order mark at the start (a file saved as "UTF-8 with BOM")
    /// is skipped: it made the first line a problem and lost its setting.
    /// The fourth review's Later list: a reload applied the default for a
    /// key whose line had a problem (a font size typed `"14"`, the window
    /// jumping to 13). It keeps the value in use now, and says so.
    #[test]
    fn a_reload_keeps_a_value_whose_line_has_a_problem() {
        let (old, p) = Config::from_text("font_size = 16\npadding = 7\n");
        assert!(p.is_empty(), "{p:?}");
        let (cfg, p) = Config::reloaded("font_size = \"14\"\npadding = 3\ncursor_blink = 2\n", Some(&old));
        assert_eq!((cfg.font_size, cfg.padding), (16.0, 3));
        assert!(!cfg.cursor_blink, "nothing before: the default");
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].msg.ends_with(patter_session::conf::KEPT), "{}", p[0].msg);
        assert!(!p[1].msg.ends_with(patter_session::conf::KEPT), "{}", p[1].msg);
    }

    #[test]
    fn a_byte_order_mark_is_skipped() {
        let (cfg, problems) = Config::from_text("\u{feff}font_size = 20\npadding = 7\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(cfg.font_size, 20.0);
        // Duplicates are still found (now with a set: 20,000 entries took seconds).
        let (_, problems) = Config::from_text("padding = 1\n[colors]\npadding = 2\nred = \"#f00\"\nred = \"#f00\"\n");
        assert_eq!(problems.iter().filter(|p| p.msg.contains("set twice")).count(), 1, "{problems:?}");
    }

    /// Keys arrive unshifted: `ctrl++` is Ctrl + Shift + `=`.
    #[test]
    fn bindings_with_shifted_characters_match() {
        use patter_platform::{KeyCode as K, Mods};
        let (mut c, p) = Config::from_text(
            "[keybindings]\n\"ctrl++\" = \"font_bigger\"\n\"cmd+plus\" = \"font_reset\"\n\"ctrl+shift+=\" = \"copy\"",
        );
        assert!(p.is_empty(), "{p:?}");
        c.keybindings.drain(..default_keybindings().len());
        let ctrl_shift = Mods { ctrl: true, shift: true, ..Mods::default() };
        // An exact binding wins over the shifted spelling.
        assert_eq!(c.action(K::Char('='), ctrl_shift), Some(Action::Copy));
        let logo_shift = Mods { logo: true, shift: true, ..Mods::default() };
        assert_eq!(c.action(K::Char('='), logo_shift), Some(Action::FontReset));
        c.keybindings.retain(|(ch, _)| ch.key == K::Char('+'));
        assert_eq!(c.action(K::Char('='), ctrl_shift), Some(Action::FontBigger));
        assert_eq!(c.action(K::Char('='), Mods { ctrl: true, ..Mods::default() }), None);
    }

    /// Only digits after `color`, only hex digits after `\u` (Rust's number
    /// parsing once let `color+5` and `\u+041` through).
    #[test]
    fn strict_color_index_and_unicode_escape() {
        let (c, p) = Config::from_text("[colors]\n\"color+5\" = \"#ffffff\"\n");
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(c.colors.ansi[5], None);
        let (_, p) = Config::from_text("shell = \"\\u+041\"\n");
        assert_eq!(p.len(), 1, "{p:?}");
    }

    /// The printed default file, uncommented, is valid and says the defaults.
    #[test]
    fn default_file_matches_defaults() {
        let (c, p) = Config::from_text(DEFAULT_CONFIG);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(c, Config::default());
        let mut uncommented = String::new();
        for line in DEFAULT_CONFIG.lines() {
            let l = line.strip_prefix("# ").unwrap_or(line);
            // Lines that look like settings (but not prose or the platform's own size).
            if l.contains(" = ") && !l.starts_with("font_size") {
                uncommented.push_str(l);
            } else if !line.starts_with('#') {
                uncommented.push_str(line);
            }
            uncommented.push('\n');
        }
        let (mut c, p) = Config::from_text(&uncommented);
        assert!(p.is_empty(), "{p:?}\n{uncommented}");
        // The example lines set what the defaults leave unset.
        assert_eq!(c.colors.cursor, Some(c.colors.foreground));
        assert_eq!(c.colors.ansi[1], Some(patter_vt::Palette::default().colors[1]));
        c.colors.cursor = None;
        c.colors.ansi[1] = None;
        let n = c.keybindings.len();
        assert_eq!(c.keybindings[n - 1], (Chord::parse("ctrl+shift+c").unwrap(), Action::Copy));
        c.keybindings.pop();
        assert_eq!(c, Config::default());
    }

    /// Which of an action's chords comes first: the user's own (the newest), then the defaults
    /// (Cmd first); a chord bound to something else since does not count.
    #[test]
    fn actions_have_their_shortcuts() {
        let labels = |c: &Config, a| c.shortcuts(a).iter().map(|c| c.label(false)).collect::<Vec<_>>();
        let mut c = Config::default();
        c.keybindings.retain(|(c, _)| !c.mods.logo);
        assert_eq!(labels(&c, Action::Paste), ["Ctrl+Shift+V", "Shift+Insert"]);
        assert_eq!(labels(&c, Action::ReloadConfig), [] as [&str; 0]);
        assert_eq!(c.shortcut(Action::Copy), Chord::parse("ctrl+shift+c"));
        assert_eq!(c.shortcut(Action::Help), None);
        // On macOS the defaults have the Cmd chords, shown first.
        if cfg!(target_os = "macos") {
            let c = Config::default();
            let got: Vec<String> = c.shortcuts(Action::Paste).iter().map(|c| c.label(true)).collect();
            assert_eq!(got, ["Cmd+V", "Ctrl+Shift+V", "Shift+Insert"]);
        }
        let (c, problems) = Config::from_text(
            "[keybindings]\n\"alt+p\" = \"paste\"\n\"f2\" = \"paste\"\n\"shift+insert\" = \"copy\"\n\
             \"cmd+v\" = \"none\"\n\"cmd+c\" = \"none\"\n\"ctrl+shift+f\" = \"select_all\"\n\"cmd+f\" = \"none\"\n\
             \"cmd+a\" = \"none\"\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(labels(&c, Action::Paste), ["F2", "Alt+P", "Ctrl+Shift+V"], "Shift+Insert copies now");
        assert_eq!(labels(&c, Action::Copy), ["Shift+Insert", "Ctrl+Shift+C"]);
        assert_eq!(labels(&c, Action::SelectAll), ["Ctrl+Shift+F", "Ctrl+Shift+A"]);
        assert_eq!(labels(&c, Action::Find), [] as [&str; 0], "its chord selects all now");
    }

    /// Every key of the default file (`--print-default-config`) is in the
    /// Key pass-through (D-91): with the mode set, the default chords of
    /// the session actions and Cmd chords bound to nothing reach the
    /// program as `CSI u`; the window's never do; copy stays patter's while
    /// it has a selection. Without the mode nothing changes (the caller
    /// only asks when the mode is set).
    #[test]
    fn passthrough_with_the_mode() {
        let c = Config::default();
        let chord = |s: &str| Chord::parse(s).unwrap();
        let passes = |s: &str, selected: bool| {
            let k = chord(s);
            passes_through(c.bound(k.key, k.mods), k.mods.logo, selected)
        };
        for s in ["ctrl+shift+c", "ctrl+shift+f", "ctrl+shift+a", "shift+pageup", "ctrl+shift+z", "ctrl+shift+up"] {
            assert!(passes(s, false), "{s} is a session action");
        }
        assert!(!passes("ctrl+shift+c", true), "copy with a selection is patter's");
        for s in ["ctrl+shift+v", "ctrl+shift+n", "ctrl+shift+equal", "ctrl+shift+r"] {
            if Chord::parse(s).is_some() {
                assert!(!passes(s, false), "{s} is the window's");
            }
        }
        assert!(passes("cmd+d", false) && passes("cmd+shift+enter", false), "Cmd chords bound to nothing");
        assert!(!passes("ctrl+d", false), "a plain key is not passed (it is typed as usual)");
        if cfg!(target_os = "macos") {
            assert!(passes("cmd+f", false) && passes("cmd+c", false));
            assert!(!passes("cmd+v", false) && !passes("cmd+n", false) && !passes("cmd+equal", false));
        }
        // The bytes: kitty's form, every modifier.
        let k = chord("ctrl+shift+c");
        assert_eq!(patter_session::keys::passthrough(k.key, k.mods), b"\x1b[99;6u");
        let k = chord("cmd+shift+d");
        assert_eq!(patter_session::keys::passthrough(k.key, k.mods), b"\x1b[100;10u");
    }

    /// The child's exit ends key pass-through (D-85): in a window held open
    /// (`--hold`) after a program that set the mode, the chords were still
    /// encoded for a program that was gone, and Shift+PageUp or Find did
    /// nothing. Once the child has ended, patter's chords are patter's.
    #[test]
    fn passthrough_ends_with_the_child() {
        assert!(passthrough_in_force(true, false), "the program asked and is there");
        assert!(!passthrough_in_force(true, true), "the program asked and has ended");
        assert!(!passthrough_in_force(false, false));
        assert!(!passthrough_in_force(false, true));
    }

    /// README's and the manual's tables (M9 acceptance: the README documents
    /// every key).
    #[test]
    fn every_key_is_documented() {
        let readme = include_str!("../../../README.md");
        let manual = include_str!("../../../docs/manual.md");
        // The settings before the first section ([colors] lists colour
        // names, documented as a group).
        let keys: Vec<&str> = DEFAULT_CONFIG
            .lines()
            .take_while(|l| !l.starts_with('['))
            .filter_map(|l| l.strip_prefix("# ")?.split_once(" = ").map(|(k, _)| k))
            .filter(|k| k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            .collect();
        assert!(keys.len() > 25, "{keys:?}");
        for k in keys {
            let q = format!("`{k}`");
            assert!(readme.contains(&q), "{k} is missing from README.md");
            assert!(manual.contains(&q), "{k} is missing from docs/manual.md");
        }
    }
}
