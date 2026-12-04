//! Keys, modifiers, mouse buttons and key bindings, without a window
//! system: what patter's window (`patter-platform`) and the multiplexer
//! (pitter, which runs on hosts with no window system) both speak.
//!
//! - [`KeyCode`], [`Mods`], [`MouseButton`]: a key or button and the
//!   modifiers held (`patter-platform` re-exports them).
//! - [`Chord`]: a key with modifiers as a configuration file writes it
//!   (`ctrl+shift+c`, `cmd+=`), and as menus show it.
//! - [`lookup`] and [`shortcuts`]: a table of bindings, generic over what
//!   a binding does, so each program has its own actions with one syntax.
//! - [`Sequence`]: chords pressed one after the other (`ctrl+a d`), for a
//!   leader key.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fmt::Write as _;

/// A key, independent of the windowing library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// A printable key, as the character it produces without Shift
    /// (letters lower case). Used for Ctrl and Cmd chords; typed text
    /// arrives separately, as text.
    Char(char),
    /// Return.
    Enter,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Escape.
    Escape,
    /// Arrows.
    Up,
    /// See `Up`.
    Down,
    /// See `Up`.
    Left,
    /// See `Up`.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// The keypad's middle key with Num Lock off (X11's `KP_Begin`).
    Begin,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Insert.
    Insert,
    /// Delete.
    Delete,
    /// F1 to F25.
    F(u8),
    /// Keypad digit.
    KpDigit(u8),
    /// Keypad `.`.
    KpDecimal,
    /// Keypad `/`.
    KpDivide,
    /// Keypad `*`.
    KpMultiply,
    /// Keypad `-`.
    KpSubtract,
    /// Keypad `+`.
    KpAdd,
    /// Keypad Enter.
    KpEnter,
    /// Keypad `=`.
    KpEqual,
    /// A modifier key on its own.
    Modifier,
    /// Anything else.
    Other,
}

/// Modifier keys held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    /// Shift.
    pub shift: bool,
    /// Control.
    pub ctrl: bool,
    /// Alt (Option on macOS).
    pub alt: bool,
    /// Super (Cmd on macOS).
    pub logo: bool,
    /// The left Alt/Option key is down, where the platform can tell the two
    /// apart (the native macOS window). Both false: not known.
    pub left_alt: bool,
    /// The right Alt/Option key is down (see `left_alt`).
    pub right_alt: bool,
}

impl Mods {
    /// The same modifiers without which Alt key is down (for comparing
    /// with keybindings, which do not say).
    pub fn sideless(self) -> Mods {
        Mods { left_alt: false, right_alt: false, ..self }
    }
}

/// Mouse buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Left.
    Left,
    /// Middle.
    Middle,
    /// Right.
    Right,
    /// Another button.
    Other,
}

/// A key with modifiers, as written in `[keybindings]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// The key.
    pub key: KeyCode,
    /// The modifiers, exactly.
    pub mods: Mods,
}

impl Chord {
    /// Parses `ctrl+shift+c`, `cmd+=`, `shift+pageup`, `ctrl+plus`.
    pub fn parse(s: &str) -> Option<Chord> {
        use KeyCode as K;
        let mut mods = Mods::default();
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
            "begin" => K::Begin,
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
                // A capital letter by itself (`D`, as tmux's `bind D`) is
                // Shift and the letter: it was read as the small letter,
                // could not be typed, and took the small letter's binding.
                // With Ctrl, Alt or Cmd the case says nothing (`Ctrl+C`).
                let written = s.chars().next_back().unwrap_or(c);
                let (key, m) = capital(K::Char(written), mods);
                if m != mods {
                    return Some(Chord { key, mods: m });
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
        use KeyCode as K;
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
            K::F(n) => {
                let _ = write!(out, "F{n}");
            }
            K::KpEnter => out.push_str("Enter"),
            // The others are named as they are written (`PageUp`, `Insert`).
            k => {
                let _ = write!(out, "{k:?}");
            }
        }
        out
    }

    /// True if this chord is `key` with `mods` (which Alt key is down does
    /// not count: bindings do not say).
    pub fn matches(&self, key: KeyCode, mods: Mods) -> bool {
        self.key == key && self.mods == mods.sideless()
    }
}

/// A key as the bindings know it: a capital letter without Ctrl, Alt or
/// Cmd is Shift and the small letter (a terminal sends `D`; with the kitty
/// protocol, `d` with Shift: both are the key written `D` or `shift+d`).
/// Everything else is unchanged.
pub fn capital(key: KeyCode, mods: Mods) -> (KeyCode, Mods) {
    if let KeyCode::Char(c) = key
        && !(mods.ctrl || mods.alt || mods.logo)
        && c.is_uppercase()
    {
        let mut lower = c.to_lowercase();
        if let (Some(l), None) = (lower.next(), lower.next())
            && l != c
        {
            return (KeyCode::Char(l), Mods { shift: true, ..mods });
        }
    }
    (key, mods)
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

/// What `bindings` binds to a key, if anything (the last binding of a chord
/// wins). Keys arrive as their unshifted character, so Shift + `=` also
/// matches a binding written with `+` (`ctrl++`, `cmd+plus`; US layout).
pub fn lookup<A: Copy>(bindings: &[(Chord, A)], key: KeyCode, mods: Mods) -> Option<A> {
    // Bindings do not say which Alt key.
    let mods = mods.sideless();
    let find = |key, mods| bindings.iter().rev().find(|(c, _)| c.key == key && c.mods == mods);
    let mut hit = find(key, mods);
    if hit.is_none()
        && mods.shift
        && let KeyCode::Char(c) = key
        && !c.is_alphabetic()
        && shifted(c) != c
    {
        let unshifted = Mods { shift: false, ..mods };
        hit = find(KeyCode::Char(shifted(c)), unshifted);
    }
    hit.map(|(_, a)| *a)
}

/// The chords that trigger `action` now in `bindings`, whose first
/// `defaults` entries are the program's defaults (a binding replaced by a
/// later one of the same chord does not count), the one to show first:
/// the user's own bindings, newest first; then the defaults, those with
/// Cmd (Super) before the others.
pub fn shortcuts<A: PartialEq>(bindings: &[(Chord, A)], defaults: usize, action: &A) -> Vec<Chord> {
    let all = bindings;
    let live = |i: &usize| all[*i].1 == *action && !all[*i + 1..].iter().any(|(c, _)| *c == all[*i].0);
    let defaults = defaults.min(all.len());
    let own = (defaults..all.len()).rev().filter(live);
    let (cmd, other): (Vec<usize>, Vec<usize>) = (0..defaults).filter(live).partition(|i| all[*i].0.mods.logo);
    own.chain(cmd).chain(other).map(|i| all[i].0).collect()
}

/// Chords pressed one after the other, as a binding writes them with
/// spaces between: `"ctrl+a d"` (the leader, then `d`). One chord is a
/// sequence of one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sequence(pub Vec<Chord>);

impl Sequence {
    /// Parses `ctrl+a d`, `ctrl+shift+d`; `None` if empty or any chord is
    /// not one.
    pub fn parse(s: &str) -> Option<Sequence> {
        let chords: Option<Vec<Chord>> = s.split_whitespace().map(Chord::parse).collect();
        chords.filter(|c| !c.is_empty()).map(Sequence)
    }

    /// As menus and help show it: chords separated by spaces.
    pub fn label(&self, mac: bool) -> String {
        self.0.iter().map(|c| c.label(mac)).collect::<Vec<_>>().join(" ")
    }
}

/// What a key does in a table of [`Sequence`] bindings, given the chords
/// pressed so far ([`SequenceMatcher`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step<A> {
    /// A whole sequence: its action.
    Action(A),
    /// The start of one or more sequences: wait for the next key.
    Pending,
    /// No sequence: the keys pressed so far (the pending ones and this one)
    /// are ordinary keys.
    NoMatch,
}

/// Follows keys through a table of sequences: a leader key, then what
/// comes after it.
#[derive(Clone, Debug, Default)]
pub struct SequenceMatcher {
    pending: Vec<Chord>,
}

impl SequenceMatcher {
    /// The chords pressed so far that started a sequence.
    pub fn pending(&self) -> &[Chord] {
        &self.pending
    }

    /// Forgets the pending chords (a timeout, focus lost).
    pub fn reset(&mut self) {
        self.pending.clear();
    }

    /// A key went down. With [`Step::NoMatch`] the pending chords are
    /// forgotten; the caller has them from [`SequenceMatcher::pending`]
    /// before the call if it wants to replay them.
    pub fn key<A: Copy>(&mut self, bindings: &[(Sequence, A)], key: KeyCode, mods: Mods) -> Step<A> {
        let (key, mods) = capital(key, mods);
        let n = self.pending.len();
        // Later bindings win, as for single chords.
        let mut started = false;
        let mut whole = None;
        for (seq, a) in bindings.iter().rev() {
            let s = &seq.0;
            if s.len() <= n || s[..n] != self.pending[..] || !s[n].matches(key, mods) {
                continue;
            }
            if s.len() == n + 1 {
                if whole.is_none() {
                    whole = Some(*a);
                }
            } else {
                started = true;
            }
        }
        // A whole sequence wins over a longer one it starts (no waiting for
        // a key that may never come).
        if let Some(a) = whole {
            self.pending.clear();
            return Step::Action(a);
        }
        if started {
            self.pending.push(Chord { key, mods: mods.sideless() });
            return Step::Pending;
        }
        self.pending.clear();
        Step::NoMatch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode as K;

    fn m(s: &str) -> Mods {
        Mods {
            shift: s.contains('s'),
            ctrl: s.contains('c'),
            alt: s.contains('a'),
            logo: s.contains('l'),
            ..Mods::default()
        }
    }

    #[test]
    fn chords() {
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

    #[test]
    fn chords_have_labels() {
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
    }

    /// Keys arrive unshifted: `ctrl++` is Ctrl + Shift + `=`; an exact
    /// binding wins over the shifted spelling; a later binding wins.
    #[test]
    fn lookup_finds_shifted_spellings_and_the_last_binding() {
        let b = |s: &str, a: u8| (Chord::parse(s).unwrap(), a);
        let table = [b("ctrl++", 1), b("cmd+plus", 2), b("ctrl+shift+=", 3), b("alt+enter", 4), b("alt+enter", 5)];
        assert_eq!(lookup(&table, K::Char('='), m("cs")), Some(3));
        assert_eq!(lookup(&table, K::Char('='), m("ls")), Some(2));
        assert_eq!(lookup(&table[..1], K::Char('='), m("cs")), Some(1));
        assert_eq!(lookup(&table, K::Char('='), m("c")), None);
        // Which Alt key does not count; the last binding wins.
        let left = Mods { left_alt: true, ..m("a") };
        assert_eq!(lookup(&table, K::Enter, left), Some(5));
    }

    #[test]
    fn shortcuts_list_the_users_own_first() {
        let b = |s: &str, a: char| (Chord::parse(s).unwrap(), a);
        let table =
            [b("ctrl+shift+v", 'p'), b("cmd+v", 'p'), b("shift+insert", 'p'), b("f2", 'p'), b("shift+insert", 'c')];
        let got: Vec<String> = shortcuts(&table, 3, &'p').iter().map(|c| c.label(true)).collect();
        assert_eq!(got, ["F2", "Cmd+V", "Ctrl+Shift+V"], "Shift+Insert copies now");
    }

    #[test]
    fn sequences_parse_and_label() {
        let s = Sequence::parse("ctrl+a  d").unwrap();
        assert_eq!(s.0.len(), 2);
        assert_eq!(s.label(false), "Ctrl+A D");
        assert!(Sequence::parse("").is_none());
        assert!(Sequence::parse("ctrl+a hyper+d").is_none());
    }

    /// Review (2026-12-02). A capital letter after the leader (`"ctrl+a D"`,
    /// tmux's `bind D`) is Shift and the letter, not the small letter: it
    /// was parsed as `d`, so it could never be typed (a terminal sends `D`,
    /// or `d` with Shift under the kitty protocol's flag 8) and it took
    /// the place of the binding of `d` written before it.
    #[test]
    fn a_capital_letter_in_a_sequence_is_the_shifted_key() {
        let b = |s: &str, a: u8| (Sequence::parse(s).unwrap(), a);
        let table = [b("ctrl+a d", 1), b("ctrl+a D", 2)];
        let mut sm = SequenceMatcher::default();
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Pending);
        assert_eq!(sm.key(&table, K::Char('d'), m("")), Step::Action(1), "the small letter keeps its binding");
        // As a terminal types it.
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Pending);
        assert_eq!(sm.key(&table, K::Char('D'), m("")), Step::Action(2));
        // As the kitty protocol reports it with all keys as escape codes.
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Pending);
        assert_eq!(sm.key(&table, K::Char('d'), m("s")), Step::Action(2));
        // With Ctrl, Alt or Cmd the letter's case says nothing, as before.
        assert_eq!(Chord::parse("Ctrl+Shift+C"), Chord::parse("ctrl+shift+c"));
        assert_eq!(Chord::parse("Ctrl+C"), Chord::parse("ctrl+c"));
    }

    /// Review (2026-12-02). What the matcher does with keys it has no use
    /// for: a key bound to nothing ends the wait and is not remembered; the
    /// leader twice is its own sequence.
    #[test]
    fn sequences_and_keys_out_of_turn() {
        let b = |s: &str, a: u8| (Sequence::parse(s).unwrap(), a);
        let table = [b("ctrl+a d", 1), b("ctrl+a ctrl+a", 2), b("ctrl+a x y", 3)];
        let mut sm = SequenceMatcher::default();
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Pending);
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Action(2));
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Pending);
        assert_eq!(sm.key(&table, K::Char('x'), m("")), Step::Pending);
        assert_eq!(sm.key(&table, K::Char('q'), m("")), Step::NoMatch);
        assert_eq!(sm.key(&table, K::Char('y'), m("")), Step::NoMatch, "the wait ended");
        assert!(sm.pending().is_empty());
    }

    /// A leader, then a key: pending, then the action; a key no sequence
    /// continues ends the wait; a whole sequence wins over a longer one.
    #[test]
    fn sequences_match_key_by_key() {
        let b = |s: &str, a: u8| (Sequence::parse(s).unwrap(), a);
        let table = [b("ctrl+a d", 1), b("ctrl+a c", 2), b("ctrl+shift+d", 3), b("ctrl+b", 4), b("ctrl+b x", 5)];
        let mut sm = SequenceMatcher::default();
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Pending);
        assert_eq!(sm.pending().len(), 1);
        assert_eq!(sm.key(&table, K::Char('d'), m("")), Step::Action(1));
        assert!(sm.pending().is_empty());
        assert_eq!(sm.key(&table, K::Char('d'), m("cs")), Step::Action(3));
        assert_eq!(sm.key(&table, K::Char('a'), m("c")), Step::Pending);
        assert_eq!(sm.key(&table, K::Char('z'), m("")), Step::NoMatch);
        assert!(sm.pending().is_empty());
        assert_eq!(sm.key(&table, K::Char('z'), m("")), Step::NoMatch);
        assert_eq!(sm.key(&table, K::Char('b'), m("c")), Step::Action(4), "whole beats longer");
    }
}
