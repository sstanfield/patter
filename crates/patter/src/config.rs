//! The configuration file (`PLAN.md` 11.2, decision D-8): `key = value`
//! lines, `[sections]`, `#` comments; strings, numbers, booleans and
//! one-line lists. Every file this accepts is also valid TOML with the same
//! meaning, so a switch to TOML later breaks nobody.
//!
//! Mistakes do not stop the terminal: each is reported as
//! `file:line:column: message` and that key keeps its default.

use std::fmt;
use std::path::{Path, PathBuf};

use patter_vt::{CursorShape, Osc52, Rgb};

/// A parsed value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `"text"` or `'text'`.
    Str(String),
    /// `42`, `-3`.
    Int(i64),
    /// `1.5`.
    Float(f64),
    /// `true`, `false`.
    Bool(bool),
    /// `[a, b]`.
    List(Vec<Value>),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Value::Str(_) => "a string",
            Value::Int(_) => "an integer",
            Value::Float(_) => "a number",
            Value::Bool(_) => "a boolean",
            Value::List(_) => "a list",
        }
    }
}

/// One `key = value` with where it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The section (`""` before the first header).
    pub section: String,
    /// The key.
    pub key: String,
    /// The value.
    pub value: Value,
    /// 1-based line.
    pub line: usize,
    /// 1-based column of the value.
    pub col: usize,
}

/// A problem with a location.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// 1-based line.
    pub line: usize,
    /// 1-based column.
    pub col: usize,
    /// What is wrong.
    pub msg: String,
}

struct Cursor<'a> {
    s: &'a [u8],
    i: usize,
    line: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.i += 1;
        }
    }

    fn err<T>(&self, msg: impl Into<String>) -> Result<T, Problem> {
        Err(Problem { line: self.line, col: self.i + 1, msg: msg.into() })
    }

    /// At the end of meaningful text (only spaces and a comment left).
    fn at_end(&mut self) -> bool {
        self.skip_ws();
        matches!(self.peek(), None | Some(b'#'))
    }

    fn bare(&mut self) -> &str {
        let start = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).unwrap_or("")
    }

    fn string(&mut self) -> Result<String, Problem> {
        let quote = self.s[self.i];
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let Some(c) = self.peek() else { return self.err("unterminated string") };
            self.i += 1;
            match c {
                c if c == quote => break,
                b'\\' if quote == b'"' => {
                    let Some(e) = self.peek() else { return self.err("unterminated string") };
                    self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = self
                                .s
                                .get(self.i..self.i + 4)
                                .filter(|h| h.iter().all(u8::is_ascii_hexdigit))
                                .and_then(|h| std::str::from_utf8(h).ok());
                            let ch = hex.and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
                            let Some(ch) = ch else { return self.err("\\u needs four hex digits") };
                            self.i += 4;
                            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                        }
                        _ => {
                            self.i -= 1;
                            return self.err(format!("unknown escape \\{}", e as char));
                        }
                    }
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).or_else(|_| self.err("invalid UTF-8 in string"))
    }

    fn value(&mut self) -> Result<Value, Problem> {
        self.skip_ws();
        match self.peek() {
            None | Some(b'#') => self.err("missing value"),
            Some(b'"' | b'\'') => Ok(Value::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    match self.peek() {
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Value::List(items));
                        }
                        // One level only: no setting takes a list of lists,
                        // and no recursion means no stack to exhaust.
                        Some(b'[') => return self.err("lists cannot contain lists"),
                        _ => {}
                    }
                    items.push(self.value()?);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {}
                        _ => return self.err("expected `,` or `]` (lists must fit on one line)"),
                    }
                }
            }
            Some(_) => {
                let start = self.i;
                while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || b"+-._".contains(&c)) {
                    self.i += 1;
                }
                let word = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                let v = match word {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    w => {
                        let w = w.replace('_', "");
                        if let Ok(n) = w.parse::<i64>() {
                            Value::Int(n)
                        } else if let Ok(f) = w.parse::<f64>()
                            && f.is_finite()
                            && w.bytes().any(|c| c.is_ascii_digit())
                        {
                            Value::Float(f)
                        } else {
                            self.i = start;
                            return self.err("expected a string (in quotes), number, boolean or list");
                        }
                    }
                };
                Ok(v)
            }
        }
    }
}

/// Parses a file's text into entries; problems are returned alongside.
pub fn parse(text: &str) -> (Vec<Entry>, Vec<Problem>) {
    // A byte-order mark (editors on Windows write one) is not text.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    let mut problems = Vec::new();
    let mut section = String::new();
    for (n, line) in text.lines().enumerate() {
        let mut c = Cursor { s: line.as_bytes(), i: 0, line: n + 1 };
        let r: Result<(), Problem> = (|| {
            if c.at_end() {
                return Ok(());
            }
            if c.peek() == Some(b'[') {
                c.i += 1;
                c.skip_ws();
                let name = c.bare().to_string();
                c.skip_ws();
                if name.is_empty() || c.peek() != Some(b']') {
                    return c.err("expected `[section]`");
                }
                c.i += 1;
                if !c.at_end() {
                    return c.err("unexpected text after the section header");
                }
                section = name;
                return Ok(());
            }
            let key = match c.peek() {
                Some(b'"' | b'\'') => c.string()?,
                _ => c.bare().to_string(),
            };
            if key.is_empty() {
                return c.err("expected `key = value`");
            }
            c.skip_ws();
            if c.peek() != Some(b'=') {
                return c.err("expected `=` after the key");
            }
            c.i += 1;
            c.skip_ws();
            let col = c.i + 1;
            let value = c.value()?;
            if !c.at_end() {
                return c.err("unexpected text after the value");
            }
            if !seen.insert((section.clone(), key.clone())) {
                return Err(Problem { line: n + 1, col: 1, msg: format!("`{key}` is set twice") });
            }
            entries.push(Entry { section: section.clone(), key, value, line: n + 1, col });
            Ok(())
        })();
        if let Err(p) = r {
            problems.push(p);
        }
    }
    (entries, problems)
}

/// Option as Alt on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionAsAlt {
    /// Option composes characters (é, å): what Mac users expect.
    None,
    /// Left Option is Alt; right Option composes. Where the platform cannot
    /// tell the two apart (the miniquad fallback), both are Alt.
    Left,
    /// Right Option is Alt; left Option composes (as `Left`).
    Right,
    /// Both are Alt.
    Both,
}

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

impl Action {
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

/// A key with modifiers, as written in `[keybindings]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// The key.
    pub key: patter_platform::KeyCode,
    /// The modifiers, exactly.
    pub mods: patter_platform::Mods,
}

impl Chord {
    /// Parses `ctrl+shift+c`, `cmd+=`, `shift+pageup`, `ctrl+plus`.
    pub fn parse(s: &str) -> Option<Chord> {
        use patter_platform::KeyCode as K;
        let mut mods = patter_platform::Mods::default();
        let lower = s.to_ascii_lowercase();
        // `+` is the separator; a trailing `+` (as in `ctrl++`) is the key.
        let (prefix, last) = match lower.strip_suffix('+') {
            Some(p) if p.is_empty() || p.ends_with('+') => (p.strip_suffix('+').unwrap_or(p), "+"),
            _ => match lower.rsplit_once('+') {
                Some((p, l)) => (p, l),
                None => ("", lower.as_str()),
            },
        };
        for m in prefix.split('+').filter(|m| !m.is_empty()) {
            match m {
                "ctrl" | "control" => mods.ctrl = true,
                "shift" => mods.shift = true,
                "alt" | "option" | "opt" => mods.alt = true,
                "super" | "cmd" | "command" | "logo" => mods.logo = true,
                _ => return None,
            }
        }
        let key = match last {
            "enter" | "return" => K::Enter,
            "tab" => K::Tab,
            "backspace" => K::Backspace,
            "escape" | "esc" => K::Escape,
            "up" => K::Up,
            "down" => K::Down,
            "left" => K::Left,
            "right" => K::Right,
            "home" => K::Home,
            "end" => K::End,
            "pageup" => K::PageUp,
            "pagedown" => K::PageDown,
            "insert" => K::Insert,
            "delete" => K::Delete,
            "space" => K::Char(' '),
            "plus" => K::Char('+'),
            "minus" => K::Char('-'),
            "equal" | "equals" => K::Char('='),
            f if f.len() > 1 && f.starts_with('f') => {
                let n: u8 = f[1..].parse().ok()?;
                if !(1..=25).contains(&n) {
                    return None;
                }
                K::F(n)
            }
            k => {
                let mut chars = k.chars();
                let c = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                K::Char(c)
            }
        };
        Some(Chord { key, mods })
    }

    /// The chord as menus and the help show it: `Ctrl+Shift+C`, `Cmd+=`,
    /// `Shift+PageUp`. The modifiers have the platform's names (`mac`:
    /// Cmd and Option; else Super and Alt).
    pub fn label(&self, mac: bool) -> String {
        use patter_platform::KeyCode as K;
        let m = self.mods;
        let names = [
            (m.ctrl, "Ctrl"),
            (m.logo, if mac { "Cmd" } else { "Super" }),
            (m.alt, if mac { "Option" } else { "Alt" }),
            (m.shift, "Shift"),
        ];
        let mut out: String = names.iter().filter(|(on, _)| *on).map(|(_, n)| format!("{n}+")).collect();
        match self.key {
            K::Char(' ') => out.push_str("Space"),
            K::Char(c) => out.extend(c.to_uppercase()),
            K::F(n) => out.push_str(&format!("F{n}")),
            K::KpEnter => out.push_str("Enter"),
            // The others are named as they are written (`PageUp`, `Insert`).
            k => out.push_str(&format!("{k:?}")),
        }
        out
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
            font: None,
            font_size: if cfg!(target_os = "macos") { 13.0 } else { 11.0 },
            bold_font: None,
            italic_font: None,
            bold_italic_font: None,
            fallback_fonts: Vec::new(),
            font_gamma: 1.0,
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
            copy_on_select: false,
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

fn want_str(v: &Value) -> Result<&str, String> {
    match v {
        Value::Str(s) => Ok(s),
        v => Err(format!("expected a string, found {}", v.kind())),
    }
}

fn want_bool(v: &Value) -> Result<bool, String> {
    match v {
        Value::Bool(b) => Ok(*b),
        v => Err(format!("expected true or false, found {}", v.kind())),
    }
}

fn want_num(v: &Value, lo: f64, hi: f64) -> Result<f64, String> {
    let n = match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        v => return Err(format!("expected a number, found {}", v.kind())),
    };
    if (lo..=hi).contains(&n) { Ok(n) } else { Err(format!("{n} is out of range ({lo} to {hi})")) }
}

fn want_int(v: &Value, lo: i64, hi: i64) -> Result<i64, String> {
    match v {
        Value::Int(i) if (lo..=hi).contains(i) => Ok(*i),
        Value::Int(i) => Err(format!("{i} is out of range ({lo} to {hi})")),
        v => Err(format!("expected an integer, found {}", v.kind())),
    }
}

fn want_color(v: &Value) -> Result<Rgb, String> {
    let s = want_str(v)?;
    let hex = s.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|c| c.is_ascii_hexdigit()));
    let Some(hex) = hex else { return Err(format!("expected a color \"#rrggbb\", found \"{s}\"")) };
    let n = u32::from_str_radix(hex, 16).unwrap();
    Ok(Rgb { r: (n >> 16) as u8, g: (n >> 8) as u8, b: n as u8 })
}

fn want_font(v: &Value) -> Result<Option<String>, String> {
    let s = want_str(v)?;
    Ok((!s.is_empty()).then(|| s.to_string()))
}

fn one_of<T: Copy>(v: &Value, options: &[(&str, T)]) -> Result<T, String> {
    let s = want_str(v)?;
    options.iter().find(|(n, _)| *n == s).map(|(_, t)| *t).ok_or_else(|| {
        let names: Vec<_> = options.iter().map(|(n, _)| format!("\"{n}\"")).collect();
        format!("expected one of {}, found \"{s}\"", names.join(", "))
    })
}

impl Config {
    fn apply(&mut self, e: &Entry) -> Result<(), String> {
        let v = &e.value;
        match (e.section.as_str(), e.key.as_str()) {
            ("", "font") => self.font = want_font(v)?,
            ("", "font_size") => self.font_size = want_num(v, 1.0, 500.0)? as f32,
            ("", "bold_font") => self.bold_font = want_font(v)?,
            ("", "italic_font") => self.italic_font = want_font(v)?,
            ("", "bold_italic_font") => self.bold_italic_font = want_font(v)?,
            ("", "fallback_fonts") => {
                let Value::List(items) = v else { return Err(format!("expected a list, found {}", v.kind())) };
                self.fallback_fonts =
                    items.iter().map(|i| want_str(i).map(str::to_string)).collect::<Result<_, _>>()?;
            }
            ("", "font_gamma") => self.font_gamma = want_num(v, 0.25, 4.0)? as f32,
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
            ("", "shell") => self.shell = want_font(v)?,
            ("", "term") => self.term = want_font(v)?,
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
    pub fn from_text(text: &str) -> (Config, Vec<Problem>) {
        let (entries, mut problems) = parse(text);
        let mut cfg = Config::default();
        for e in &entries {
            if let Err(msg) = cfg.apply(e) {
                problems.push(Problem { line: e.line, col: e.col, msg });
            }
        }
        problems.sort_by_key(|p| (p.line, p.col));
        (cfg, problems)
    }

    /// The action bound to a key, if any (the last binding wins). Keys
    /// arrive as their unshifted character, so Shift + `=` also matches a
    /// binding written with `+` (`ctrl++`, `cmd+plus`; US layout).
    pub fn action(&self, key: patter_platform::KeyCode, mods: patter_platform::Mods) -> Option<Action> {
        // Bindings do not say which Alt key.
        let mods = mods.sideless();
        let find = |key, mods| self.keybindings.iter().rev().find(|(c, _)| c.key == key && c.mods == mods);
        let mut hit = find(key, mods);
        if hit.is_none()
            && mods.shift
            && let patter_platform::KeyCode::Char(c) = key
            && !c.is_alphabetic()
            && shifted(c) != c
        {
            let unshifted = patter_platform::Mods { shift: false, ..mods };
            hit = find(patter_platform::KeyCode::Char(shifted(c)), unshifted);
        }
        hit.map(|(_, a)| *a)
    }

    /// The chords that trigger `action` now (a binding replaced by a later
    /// one of the same chord does not count), the one to show first: the
    /// user's own bindings, newest first; then the defaults, on macOS the
    /// Cmd ones before the others.
    pub fn shortcuts(&self, action: Action) -> Vec<Chord> {
        let all = &self.keybindings;
        let live = |i: &usize| all[*i].1 == action && !all[*i + 1..].iter().any(|(c, _)| *c == all[*i].0);
        let defaults = default_keybindings().len().min(all.len());
        let own = (defaults..all.len()).rev().filter(live);
        let (cmd, other): (Vec<usize>, Vec<usize>) = (0..defaults).filter(live).partition(|i| all[*i].0.mods.logo);
        own.chain(cmd).chain(other).map(|i| all[i].0).collect()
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

/// The character Shift gives on a US layout (letters: upper case).
pub fn shifted(c: char) -> char {
    const PAIRS: [(char, char); 21] = [
        ('1', '!'),
        ('2', '@'),
        ('3', '#'),
        ('4', '$'),
        ('5', '%'),
        ('6', '^'),
        ('7', '&'),
        ('8', '*'),
        ('9', '('),
        ('0', ')'),
        ('-', '_'),
        ('=', '+'),
        ('[', '{'),
        (']', '}'),
        ('\\', '|'),
        (';', ':'),
        ('\'', '"'),
        (',', '<'),
        ('.', '>'),
        ('/', '?'),
        ('`', '~'),
    ];
    PAIRS.iter().find(|(a, _)| *a == c).map(|(_, b)| *b).unwrap_or(c.to_ascii_uppercase())
}

/// Where the configuration file is looked for, in order.
pub fn default_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()) {
        Some(x) => v.push(PathBuf::from(x).join("patter/patter.conf")),
        None => v.extend(home.as_ref().map(|h| h.join(".config/patter/patter.conf"))),
    }
    if cfg!(target_os = "macos") {
        v.extend(home.map(|h| h.join("Library/Application Support/patter/patter.conf")));
    }
    v
}

/// Problems in a file, for printing.
pub struct Report<'a> {
    /// The file.
    pub path: &'a Path,
    /// What was wrong.
    pub problems: &'a [Problem],
}

impl fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for p in self.problems {
            writeln!(f, "{}:{}:{}: {}", self.path.display(), p.line, p.col, p.msg)?;
        }
        Ok(())
    }
}

/// Problems in a file, for the window: its name, then one "line N: message"
/// each.
pub type Problems = (String, Vec<String>);

/// Loads the configuration: `explicit` if given (an error if unreadable),
/// else the first default path that exists, else the defaults. Problems in
/// the file are printed to stderr and returned (the window shows them too)
/// as the file's name and one "line N: message" per problem.
pub fn load(explicit: Option<&Path>) -> Result<(Config, Option<PathBuf>, Option<Problems>), String> {
    let path = match explicit {
        Some(p) => Some(p.to_path_buf()),
        None => default_paths().into_iter().find(|p| p.is_file()),
    };
    let Some(path) = path else { return Ok((Config::default(), None, None)) };
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Not UTF-8 is a problem like any other (D-50): reported, and the file
    // is read with the bad bytes replaced.
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{}: not valid UTF-8 (invalid bytes replaced)", path.display());
            String::from_utf8_lossy(e.as_bytes()).into_owned()
        }
    };
    let (cfg, problems) = Config::from_text(&text);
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
# fallback_fonts = []
# Points (13 on macOS, 11 elsewhere).
# font_size = 11
# Heavier (above 1) or lighter text.
# font_gamma = 1.0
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
# typing characters; with PATTER_BACKEND=miniquad any of these means both).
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
    use super::*;

    #[test]
    fn values() {
        let (e, p) = parse(
            "a = \"x\\ty\\u00e9\" # comment\nb = -3\nc = 1.5\nd = true\ne = [\"p\", 'q\\n', 2,]\n[colors]\n\"ctrl+c\" = 'raw'\nf = []",
        );
        assert!(p.is_empty(), "{p:?}");
        let v: Vec<_> = e.iter().map(|e| (e.section.as_str(), e.key.as_str(), e.value.clone())).collect();
        assert_eq!(
            v,
            [
                ("", "a", Value::Str("x\tyé".into())),
                ("", "b", Value::Int(-3)),
                ("", "c", Value::Float(1.5)),
                ("", "d", Value::Bool(true)),
                ("", "e", Value::List(vec![Value::Str("p".into()), Value::Str("q\\n".into()), Value::Int(2)])),
                ("colors", "ctrl+c", Value::Str("raw".into())),
                ("colors", "f", Value::List(vec![])),
            ]
        );
    }

    #[test]
    fn problems_have_locations() {
        let (_, p) = parse("a = \nb = \"open\nc = 1 2\n[bad\nd = [1, 2\ne\n= 3\nf = nan\nf = 1\ng = 1\ng = 2");
        let got: Vec<_> = p.iter().map(|p| (p.line, p.col)).collect();
        assert_eq!(got, [(1, 5), (2, 10), (3, 7), (4, 5), (5, 10), (6, 2), (7, 1), (8, 5), (11, 1)]);
        assert!(p[1].msg.contains("unterminated"));
        assert!(p[8].msg.contains("twice"));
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

    #[test]
    fn chords() {
        use patter_platform::{KeyCode as K, Mods};
        let c = Chord::parse("Ctrl+Shift+PageUp").unwrap();
        assert_eq!((c.key, c.mods), (K::PageUp, Mods { ctrl: true, shift: true, ..Mods::default() }));
        assert_eq!(Chord::parse("ctrl++").unwrap().key, K::Char('+'));
        assert_eq!(Chord::parse("cmd+plus").unwrap().key, K::Char('+'));
        assert_eq!(Chord::parse("f12").unwrap().key, K::F(12));
        assert_eq!(Chord::parse("+").unwrap().key, K::Char('+'));
        assert_eq!(Chord::parse("ctrl++").unwrap().mods, Mods { ctrl: true, ..Mods::default() });
        assert!(Chord::parse("ctrl+").is_none());
        assert!(Chord::parse("ctrl+ab").is_none());
        assert!(Chord::parse("f99").is_none());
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

    /// Lists of lists are refused, not parsed by recursion (200,000 `[`
    /// overflowed the stack).
    #[test]
    fn nested_lists_are_an_error_not_a_crash() {
        let text = format!("fallback_fonts = {}", "[".repeat(200_000));
        let (e, p) = parse(&text);
        assert!(e.is_empty());
        assert_eq!((p[0].line, p[0].col), (1, 19));
        assert!(p[0].msg.contains("lists cannot contain lists"), "{}", p[0].msg);
        assert_eq!(parse("a = [[1]]").1[0].col, 6);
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

    /// A chord as menus and the help show it, and which of an action's
    /// chords comes first: the user's own (the newest), then the defaults
    /// (Cmd first); a chord bound to something else since does not count.
    #[test]
    fn chords_have_labels_and_actions_their_shortcuts() {
        let label = |s: &str, mac: bool| Chord::parse(s).unwrap().label(mac);
        assert_eq!(label("ctrl+shift+c", false), "Ctrl+Shift+C");
        assert_eq!(label("cmd+shift+=", true), "Cmd+Shift+=");
        assert_eq!(label("super+alt+f5", false), "Super+Alt+F5");
        assert_eq!(label("ctrl+cmd+option+shift+space", true), "Ctrl+Cmd+Option+Shift+Space");
        assert_eq!(label("shift+pageup", false), "Shift+PageUp");
        assert_eq!(label("shift+insert", false), "Shift+Insert");
        assert_eq!(label("ctrl++", false), "Ctrl++");
        assert_eq!(label("alt+enter", false), "Alt+Enter");
        assert_eq!(label("escape", false), "Escape");
        assert_eq!(label("ctrl+é", false), "Ctrl+É");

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
