//! The configuration file format (`PLAN.md` 11.2, decision D-8), shared by
//! patter and pitter: `key = value` lines, `[sections]`, `#` comments;
//! strings, numbers, booleans and one-line lists. Every file this accepts
//! is also valid TOML with the same meaning, so a switch to TOML later
//! breaks nobody. Each program applies the entries to its own settings.
//!
//! Mistakes do not stop the program: each is reported as
//! `file:line:column: message` and that key keeps its default.

use std::fmt;
use std::path::{Path, PathBuf};

use patter_vt::Rgb;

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
    /// What kind of value it is, for messages (`a string`).
    pub fn kind(&self) -> &'static str {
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

    /// The comment from here, if it has a control character TOML refuses
    /// in one (all but tab): where.
    fn bad_comment(&self) -> Option<Problem> {
        if self.peek() != Some(b'#') {
            return None;
        }
        let at = self.s[self.i..].iter().position(|&b| (b < 0x20 && b != b'\t') || b == 0x7f)?;
        let msg = "a control character in a comment (TOML allows none but tab)";
        Some(Problem { line: self.line, col: self.i + at + 1, msg: msg.into() })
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
                // A raw control character (other than a tab) is not text in
                // TOML; written as an escape it is (`\u001b`).
                c if (c < 0x20 && c != b'\t') || c == 0x7f => {
                    self.i -= 1;
                    return self.err(format!("a control character (0x{c:02x}) in a string: write it as \\u{c:04x}"));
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
                        // TOML's numbers only (the files stay TOML): Rust
                        // also reads `1.`, `.5` and `01`.
                        let w = if toml_number(w) { w.replace('_', "") } else { String::new() };
                        let integer = !w.is_empty() && !w.contains(['.', 'e', 'E']);
                        if let Ok(n) = w.parse::<i64>() {
                            Value::Int(n)
                        } else if integer {
                            // TOML: an integer that does not fit in 64 bits is
                            // an error, not a float.
                            self.i = start;
                            return self.err("an integer too big (64 bits at most)");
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

/// The lines of a configuration file that applied, by section and key:
/// on a reload, a line with a problem takes the value its key had (the
/// last line for it that applied) rather than the default. Two are always
/// equal: a configuration is its settings, not where they came from.
#[derive(Clone, Debug, Default)]
pub struct Applied(Vec<(String, String, Value)>);

impl PartialEq for Applied {
    fn eq(&self, _: &Applied) -> bool {
        true
    }
}

impl Applied {
    /// `value` applied for `key` in `section`.
    pub fn record(&mut self, section: &str, key: &str, value: &Value) {
        self.0.push((section.to_string(), key.to_string(), value.clone()));
    }

    /// The last value that applied for `key` in `section`.
    pub fn last(&self, section: &str, key: &str) -> Option<&Value> {
        self.0.iter().rev().find(|(s, k, _)| s == section && k == key).map(|(_, _, v)| v)
    }
}

/// What a problem on a reload says when the key keeps its value.
pub const KEPT: &str = " (the value in use stays)";

/// Parses a file's text into entries; problems are returned alongside.
pub fn parse(text: &str) -> (Vec<Entry>, Vec<Problem>) {
    // A byte-order mark (editors on Windows write one) is not text.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    let mut problems = Vec::new();
    let mut section = String::new();
    let mut sections: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (n, line) in text.lines().enumerate() {
        let mut c = Cursor { s: line.as_bytes(), i: 0, line: n + 1 };
        let r: Result<(), Problem> = (|| {
            if c.at_end() {
                return c.bad_comment().map_or(Ok(()), Err);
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
                section = name.clone();
                // Twice in a file is a mistake TOML refuses; its keys are
                // still read as the section's (they would otherwise fall
                // into the section before).
                if !sections.insert(name.clone()) {
                    return Err(Problem { line: n + 1, col: 1, msg: format!("`[{name}]` appears twice in the file") });
                }
                // A key of the file by that name (before every section):
                // TOML refuses a name that is both.
                if seen.contains(&(String::new(), name.clone())) {
                    let msg = format!("`[{name}]` is also a key above");
                    return Err(Problem { line: n + 1, col: 1, msg });
                }
                return c.bad_comment().map_or(Ok(()), Err);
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
            c.bad_comment().map_or(Ok(()), Err)
        })();
        if let Err(p) = r {
            problems.push(p);
        }
    }
    (entries, problems)
}

/// The value as a string, or why not.
pub fn want_str(v: &Value) -> Result<&str, String> {
    match v {
        Value::Str(s) => Ok(s),
        v => Err(format!("expected a string, found {}", v.kind())),
    }
}

/// The value as a boolean, or why not.
pub fn want_bool(v: &Value) -> Result<bool, String> {
    match v {
        Value::Bool(b) => Ok(*b),
        v => Err(format!("expected true or false, found {}", v.kind())),
    }
}

/// The value as a number in `lo..=hi`, or why not.
pub fn want_num(v: &Value, lo: f64, hi: f64) -> Result<f64, String> {
    let n = match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        v => return Err(format!("expected a number, found {}", v.kind())),
    };
    if (lo..=hi).contains(&n) { Ok(n) } else { Err(format!("{n} is out of range ({lo} to {hi})")) }
}

/// The value as an integer in `lo..=hi`, or why not.
pub fn want_int(v: &Value, lo: i64, hi: i64) -> Result<i64, String> {
    match v {
        Value::Int(i) if (lo..=hi).contains(i) => Ok(*i),
        Value::Int(i) => Err(format!("{i} is out of range ({lo} to {hi})")),
        v => Err(format!("expected an integer, found {}", v.kind())),
    }
}

/// The value as a color `"#rrggbb"`, or why not.
pub fn want_color(v: &Value) -> Result<Rgb, String> {
    let s = want_str(v)?;
    let hex = s.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|c| c.is_ascii_hexdigit()));
    let Some(hex) = hex else { return Err(format!("expected a color \"#rrggbb\", found \"{s}\"")) };
    let n = u32::from_str_radix(hex, 16).unwrap();
    Ok(Rgb { r: (n >> 16) as u8, g: (n >> 8) as u8, b: n as u8 })
}

/// The value as a string, `None` if empty (a font, a program: unset).
pub fn want_optional_str(v: &Value) -> Result<Option<String>, String> {
    let s = want_str(v)?;
    Ok((!s.is_empty()).then(|| s.to_string()))
}

/// The value as one of the named `options`, or why not.
pub fn one_of<T: Copy>(v: &Value, options: &[(&str, T)]) -> Result<T, String> {
    let s = want_str(v)?;
    options.iter().find(|(n, _)| *n == s).map(|(_, t)| *t).ok_or_else(|| {
        let names: Vec<_> = options.iter().map(|(n, _)| format!("\"{n}\"")).collect();
        format!("expected one of {}, found \"{s}\"", names.join(", "))
    })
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

/// Where `program`'s configuration file is looked for, in order:
/// `$XDG_CONFIG_HOME/<program>/<program>.conf` (else under `~/.config`),
/// and on macOS `~/Library/Application Support/<program>/<program>.conf`.
pub fn default_paths(program: &str) -> Vec<PathBuf> {
    paths_from(program, home(), absolute(std::env::var_os("XDG_CONFIG_HOME")))
}

/// A directory named by an environment variable, if it is one: set, not
/// empty, and absolute. The XDG base directory specification has a
/// relative one ignored; an empty or relative `HOME` made a file relative
/// to the working directory (the fourth review's Later list).
pub fn absolute(v: Option<std::ffi::OsString>) -> Option<PathBuf> {
    v.map(PathBuf::from).filter(|p| p.is_absolute())
}

/// The home directory (`HOME`), if it is an absolute path.
pub fn home() -> Option<PathBuf> {
    absolute(std::env::var_os("HOME"))
}

fn paths_from(program: &str, home: Option<PathBuf>, xdg_config: Option<PathBuf>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let file = format!("{program}/{program}.conf");
    match xdg_config {
        Some(x) => v.push(x.join(&file)),
        None => v.extend(home.as_ref().map(|h| h.join(".config").join(&file))),
    }
    if cfg!(target_os = "macos") {
        v.extend(home.map(|h| h.join("Library/Application Support").join(&file)));
    }
    v
}

/// The most a configuration file may hold (a few KB is usual).
pub const MOST: u64 = 1 << 20;

/// A configuration file's text. Not UTF-8 is a problem like any other
/// (D-50): reported on stderr, and the file is read with the bad bytes
/// replaced. Only a regular file, of at most [`MOST`] bytes: pitter reads
/// its file (and what it includes) on the server's one thread, and a FIFO
/// held the reload, and every session, until someone wrote to it;
/// `/dev/zero` grew until the server was killed (the review of
/// 2026-12-04).
pub fn read(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let what = |e: std::io::Error| format!("{}: {e}", path.display());
    let meta = std::fs::metadata(path).map_err(what)?;
    if !meta.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(what)?.take(MOST + 1).read_to_end(&mut bytes).map_err(what)?;
    if bytes.len() as u64 > MOST {
        return Err(format!("{}: bigger than {} KiB", path.display(), MOST / 1024));
    }
    Ok(match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{}: not valid UTF-8 (invalid bytes replaced)", path.display());
            String::from_utf8_lossy(e.as_bytes()).into_owned()
        }
    })
}

/// Whether `w` is a decimal number as TOML writes one: an optional sign,
/// digits (no leading zero), a fraction with digits on both sides of the
/// point, an exponent; `_` only between two digits.
fn toml_number(w: &str) -> bool {
    fn digits(s: &str) -> bool {
        let b = s.as_bytes();
        !b.is_empty()
            && b[0].is_ascii_digit()
            && b[b.len() - 1].is_ascii_digit()
            && b.iter().all(|c| c.is_ascii_digit() || *c == b'_')
            && !s.contains("__")
    }
    let w = w.strip_prefix(['+', '-']).unwrap_or(w);
    let (mantissa, exp) = match w.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e.strip_prefix(['+', '-']).unwrap_or(e))),
        None => (w, None),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (mantissa, None),
    };
    digits(int) && (int == "0" || !int.starts_with('0')) && frac.is_none_or(digits) && exp.is_none_or(digits)
}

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

    /// Review (2026-12-02). "Every file this accepts is also valid TOML":
    /// these numbers are not TOML (a digit is needed on both sides of the
    /// point and of an underscore, and no leading zero), so a later switch
    /// to a TOML parser would reject files that work today.
    #[test]
    fn numbers_toml_does_not_have_are_problems() {
        for bad in ["1.", ".5", "01", "1__0", "_1", "1_", "1_.5", "-.5", "1e"] {
            let (e, p) = parse(&format!("a = {bad}"));
            assert!(e.is_empty() && p.len() == 1, "`a = {bad}` gave {e:?}");
        }
        // And these are.
        for (good, v) in [("1_000", Value::Int(1000)), ("+7", Value::Int(7)), ("1e3", Value::Float(1000.0))] {
            let (e, p) = parse(&format!("a = {good}"));
            assert!(p.is_empty(), "{good}: {p:?}");
            assert_eq!(e[0].value, v, "{good}");
        }
    }

    /// Review (2026-12-02). The forms a file comes in: a byte-order mark,
    /// CRLF line ends, a key twice in one section and once each in two,
    /// quotes inside quotes, `#` inside a string; and any bytes at all give
    /// problems with a line and a column inside the text, never a panic.
    #[test]
    fn files_as_they_come() {
        let (e, p) = parse("\u{feff}a = 1\r\n[s]\r\na = \"x # y\" # z\r\nb = 'it''s'\r\n\"k \\\" k\" = '\\'\r\n");
        let v: Vec<_> = e.iter().map(|e| (e.section.as_str(), e.key.as_str(), e.value.clone(), e.line)).collect();
        assert_eq!(
            v,
            [
                ("", "a", Value::Int(1), 1),
                ("s", "a", Value::Str("x # y".into()), 3),
                ("s", "k \" k", Value::Str("\\".into()), 5),
            ]
        );
        assert_eq!(p.iter().map(|p| (p.line, p.col)).collect::<Vec<_>>(), [(4, 9)], "{p:?}");
        // Random text.
        let mut rng = 0x9e37_79b9_7f4a_7c15u64;
        let pieces = [
            "a", " = ", "\"", "'", "\\", "\\u00e9", "\\u12", "[", "]", ",", "#", "\n", "\r\n", "1", "-", ".", "_", "é",
            "\u{feff}", "\0", "true",
        ];
        for _ in 0..3000 {
            let mut text = String::new();
            for _ in 0..40 {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                text.push_str(pieces[(rng % pieces.len() as u64) as usize]);
            }
            let (entries, problems) = parse(&text);
            let lines: Vec<&str> = text.lines().collect();
            for pr in &problems {
                assert!(pr.line >= 1 && pr.line <= lines.len(), "{text:?}: {pr:?}");
                assert!(pr.col >= 1 && pr.col <= lines[pr.line - 1].len() + 1, "{text:?}: {pr:?}");
            }
            for en in &entries {
                assert!(en.line >= 1 && en.line <= lines.len() && !en.key.is_empty(), "{text:?}: {en:?}");
            }
        }
    }

    #[test]
    fn values_by_kind() {
        assert_eq!(want_int(&Value::Int(3), 1, 5), Ok(3));
        assert!(want_int(&Value::Int(9), 1, 5).unwrap_err().contains("out of range"));
        assert_eq!(want_color(&Value::Str("#102030".into())), Ok(Rgb { r: 0x10, g: 0x20, b: 0x30 }));
        assert!(want_color(&Value::Str("#fff".into())).is_err());
        assert_eq!(want_optional_str(&Value::Str(String::new())), Ok(None));
        assert_eq!(one_of(&Value::Str("b".into()), &[("a", 1), ("b", 2)]), Ok(2));
        assert!(one_of(&Value::Str("c".into()), &[("a", 1)]).unwrap_err().contains("\"a\""));
    }

    #[test]
    fn paths_follow_xdg_and_the_program() {
        let paths = default_paths("pitter");
        assert!(paths[0].ends_with("pitter/pitter.conf"), "{paths:?}");
    }

    /// The fourth review's Later list: a repeated `[section]` and raw
    /// control characters in strings were accepted. Both are problems; the
    /// repeated section's keys are still its own.
    #[test]
    fn a_repeated_section_and_control_characters_are_problems() {
        let (entries, problems) = parse("[a]\nx = 1\n[b]\ny = 2\n[a]\nz = 3\n");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!((problems[0].line, problems[0].msg.as_str()), (5, "`[a]` appears twice in the file"));
        assert_eq!(
            entries.iter().map(|e| (e.section.as_str(), e.key.as_str())).collect::<Vec<_>>(),
            [("a", "x"), ("b", "y"), ("a", "z")]
        );
        let (entries, problems) =
            parse("t = \"a\u{1b}[31m\"\nu = \"tab\there\"\nv = 'del\u{7f}'\nw = \"\\u001b ok\"\n");
        assert_eq!(problems.iter().map(|p| p.line).collect::<Vec<_>>(), [1, 3], "{problems:?}");
        assert!(problems[0].msg.contains("\\u001b"), "{}", problems[0].msg);
        assert_eq!(entries.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["u", "w"]);
    }

    /// The fourth review's Later list: a relative `XDG_CONFIG_HOME` or an
    /// empty `HOME` named a file relative to the working directory.
    #[test]
    fn only_absolute_directories_name_the_file() {
        use std::ffi::OsString;
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(absolute(os("")), None);
        assert_eq!(absolute(os("rel/dir")), None);
        assert_eq!(absolute(os("/abs")), Some(PathBuf::from("/abs")));
        let first = |home, xdg| paths_from("p", absolute(home), absolute(xdg)).first().cloned();
        assert_eq!(first(os("/h"), os("cfg")), Some(PathBuf::from("/h/.config/p/p.conf")), "relative XDG ignored");
        assert_eq!(first(os("/h"), os("/x")), Some(PathBuf::from("/x/p/p.conf")));
        assert_eq!(first(os(""), None), None, "no file when HOME is empty");
        assert_eq!(first(os("h"), None), None, "nor relative");
    }
}
