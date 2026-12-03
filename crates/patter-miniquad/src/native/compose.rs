//! Compose sequences and dead keys (patter's: upstream had none, on X11 or
//! Wayland, and a dead key typed nothing and the letter after it came out
//! bare).
//!
//! The sequences are xkbcommon's (`xkb_compose`), read from the Compose
//! file of the locale as Xlib reads it. A backend feeds every key press's
//! keysym (with the modifiers and the layout applied) to [`Compose::feed`]
//! and types what the answer says. It needs neither a window nor a
//! keyboard map, so X11 and Wayland share it.
//!
//! The symbols are loaded apart from the rest of xkbcommon: a library
//! without them (before 0.5.0) leaves [`Compose::new`] with nothing, and
//! the keys type as they did.

#![allow(non_camel_case_types)]

use core::ffi::{c_char, c_int, c_uint};

#[repr(C)]
struct xkb_context {
    _unused: [u8; 0],
}
#[repr(C)]
struct xkb_compose_table {
    _unused: [u8; 0],
}
#[repr(C)]
struct xkb_compose_state {
    _unused: [u8; 0],
}

// xkbcommon-compose.h: enum xkb_compose_status and xkb_compose_feed_result.
const XKB_COMPOSE_COMPOSING: c_int = 1;
const XKB_COMPOSE_COMPOSED: c_int = 2;
const XKB_COMPOSE_CANCELLED: c_int = 3;
const XKB_COMPOSE_FEED_IGNORED: c_int = 0;

crate::declare_module!(
    LibXkbCompose,
    "libxkbcommon.so",
    "libxkbcommon.so.0",
    "libxkbcommon.so.0.0.0",
    ...
    ...
    fn xkb_context_new(c_int) -> *mut xkb_context,
    fn xkb_context_unref(*mut xkb_context),
    fn xkb_compose_table_new_from_locale(*mut xkb_context, *const c_char, c_int) -> *mut xkb_compose_table,
    fn xkb_compose_table_unref(*mut xkb_compose_table),
    fn xkb_compose_state_new(*mut xkb_compose_table, c_int) -> *mut xkb_compose_state,
    fn xkb_compose_state_unref(*mut xkb_compose_state),
    fn xkb_compose_state_feed(*mut xkb_compose_state, c_uint) -> c_int,
    fn xkb_compose_state_reset(*mut xkb_compose_state),
    fn xkb_compose_state_get_status(*mut xkb_compose_state) -> c_int,
    fn xkb_compose_state_get_utf8(*mut xkb_compose_state, *mut c_char, usize) -> c_int,
    ...
    ...
);

/// What a key press is to the sequences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Composed {
    /// Not part of a sequence: the key types what it typed without compose.
    /// (A modifier pressed in the middle of a sequence is this too: it
    /// types nothing and the sequence goes on.)
    NotComposing,
    /// The key began or continued a sequence that is not over: it types
    /// nothing yet.
    Composing,
    /// The key ended a sequence, which types this in the key's place.
    Text(String),
    /// The key ended a sequence that leads nowhere: nothing is typed, and
    /// the next key starts afresh.
    Cancelled,
}

/// The sequences of one locale and how far into one the keyboard is.
pub(crate) struct Compose {
    lib: LibXkbCompose,
    context: *mut xkb_context,
    table: *mut xkb_compose_table,
    state: *mut xkb_compose_state,
}

/// The locale whose Compose file is used: as the C library chooses the
/// character type's locale, from what `var` says of the environment.
pub(crate) fn locale_from(var: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|name| var(name))
        .find(|value| !value.is_empty())
        .unwrap_or_else(|| String::from("C"))
}

impl Compose {
    /// The sequences of the environment's locale. `None` where xkbcommon
    /// is not there, has no compose, or finds no table: then keys type as
    /// they do without.
    pub(crate) fn new() -> Option<Compose> {
        Compose::for_locale(&locale_from(|name| std::env::var(name).ok()))
    }

    /// The sequences of `locale` ("en_US.UTF-8"), or of "C" where that
    /// locale has none.
    pub(crate) fn for_locale(locale: &str) -> Option<Compose> {
        let lib = LibXkbCompose::try_load().ok()?;
        let locale = std::ffi::CString::new(locale).ok()?;
        // SAFETY: xkbcommon's functions as xkbcommon.h and
        // xkbcommon-compose.h declare them; every pointer handed on was
        // checked, the strings are NUL-terminated and outlive the calls,
        // and what is made here and not returned is released here.
        unsafe {
            let context = (lib.xkb_context_new)(0);
            if context.is_null() {
                return None;
            }
            let mut table = (lib.xkb_compose_table_new_from_locale)(context, locale.as_ptr(), 0);
            if table.is_null() {
                table = (lib.xkb_compose_table_new_from_locale)(context, b"C\0".as_ptr().cast(), 0);
            }
            if table.is_null() {
                (lib.xkb_context_unref)(context);
                return None;
            }
            let state = (lib.xkb_compose_state_new)(table, 0);
            if state.is_null() {
                (lib.xkb_compose_table_unref)(table);
                (lib.xkb_context_unref)(context);
                return None;
            }
            Some(Compose { lib, context, table, state })
        }
    }

    /// A key was pressed (not released; a repeat counts as a press) and
    /// gives `keysym`: what it types as far as the sequences go.
    pub(crate) fn feed(&mut self, keysym: u32) -> Composed {
        // SAFETY: `state` is the live state made in `for_locale`; the
        // buffer is as long as the call is told, and xkbcommon ends what
        // it writes with a NUL.
        unsafe {
            if (self.lib.xkb_compose_state_feed)(self.state, keysym) == XKB_COMPOSE_FEED_IGNORED {
                return Composed::NotComposing;
            }
            match (self.lib.xkb_compose_state_get_status)(self.state) {
                XKB_COMPOSE_COMPOSING => Composed::Composing,
                XKB_COMPOSE_COMPOSED => {
                    let mut buffer = [0u8; 64];
                    let mut needed =
                        (self.lib.xkb_compose_state_get_utf8)(self.state, buffer.as_mut_ptr().cast(), buffer.len());
                    let mut bytes = buffer.to_vec();
                    if needed as usize >= bytes.len() {
                        // Longer than any sequence in the files today.
                        bytes = vec![0u8; needed as usize + 1];
                        needed =
                            (self.lib.xkb_compose_state_get_utf8)(self.state, bytes.as_mut_ptr().cast(), bytes.len());
                    }
                    bytes.truncate((needed.max(0) as usize).min(bytes.len()));
                    (self.lib.xkb_compose_state_reset)(self.state);
                    Composed::Text(String::from_utf8_lossy(&bytes).into_owned())
                }
                XKB_COMPOSE_CANCELLED => {
                    (self.lib.xkb_compose_state_reset)(self.state);
                    Composed::Cancelled
                }
                _ => Composed::NotComposing,
            }
        }
    }

    /// Forgets a sequence that was begun (the keyboard went elsewhere).
    pub(crate) fn reset(&mut self) {
        // SAFETY: the live state made in `for_locale`.
        unsafe { (self.lib.xkb_compose_state_reset)(self.state) }
    }
}

impl Drop for Compose {
    fn drop(&mut self) {
        // SAFETY: made in `for_locale`, not null, released once.
        unsafe {
            (self.lib.xkb_compose_state_unref)(self.state);
            (self.lib.xkb_compose_table_unref)(self.table);
            (self.lib.xkb_context_unref)(self.context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // xkbcommon-keysyms.h.
    const DEAD_ACUTE: u32 = 0xfe51;
    const MULTI_KEY: u32 = 0xff20;
    const SHIFT_L: u32 = 0xffe1;

    fn key(c: char) -> u32 {
        // Latin-1 keysyms are the characters.
        c as u32
    }

    /// The sequences of en_US.UTF-8, or nothing to test where this machine
    /// has no xkbcommon with compose or no Compose files (libX11's data).
    fn en_us() -> Option<Compose> {
        let compose = Compose::for_locale("en_US.UTF-8");
        if compose.is_none() {
            eprintln!("no xkbcommon compose or no Compose file here: nothing to check");
        }
        compose
    }

    fn typed(compose: &mut Compose, keysyms: &[u32]) -> Vec<Composed> {
        keysyms.iter().map(|k| compose.feed(*k)).collect()
    }

    fn text(s: &str) -> Composed {
        Composed::Text(String::from(s))
    }

    #[test]
    fn the_locale_is_the_character_types() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
        };
        assert_eq!(locale_from(env(&[])), "C");
        assert_eq!(locale_from(env(&[("LANG", "de_DE.UTF-8")])), "de_DE.UTF-8");
        assert_eq!(locale_from(env(&[("LANG", "de_DE.UTF-8"), ("LC_CTYPE", "fr_FR.UTF-8")])), "fr_FR.UTF-8");
        assert_eq!(
            locale_from(env(&[("LANG", "de_DE.UTF-8"), ("LC_CTYPE", "fr_FR.UTF-8"), ("LC_ALL", "en_US.UTF-8")])),
            "en_US.UTF-8"
        );
        // A variable that is set and empty is not set (setlocale(3)).
        assert_eq!(locale_from(env(&[("LC_ALL", ""), ("LANG", "nb_NO.UTF-8")])), "nb_NO.UTF-8");
        assert_eq!(locale_from(env(&[("LC_ALL", ""), ("LC_CTYPE", ""), ("LANG", "")])), "C");
    }

    /// Expected by hand from libX11's en_US.UTF-8/Compose:
    /// `<dead_acute> <e> : "é"`, `<dead_acute> <E> : "É"`,
    /// `<dead_acute> <space> : "'"`, `<dead_acute> <dead_acute> : "´"`.
    #[test]
    fn a_dead_key_and_a_letter_are_the_accented_letter() {
        let mut c = match en_us() {
            Some(c) => c,
            None => return,
        };
        assert_eq!(typed(&mut c, &[DEAD_ACUTE, key('e')]), [Composed::Composing, text("é")]);
        assert_eq!(typed(&mut c, &[DEAD_ACUTE, key('E')]), [Composed::Composing, text("É")]);
        assert_eq!(typed(&mut c, &[DEAD_ACUTE, key(' ')]), [Composed::Composing, text("'")]);
        assert_eq!(typed(&mut c, &[DEAD_ACUTE, DEAD_ACUTE]), [Composed::Composing, text("´")]);
        // The sequence is over: the same letter is itself again.
        assert_eq!(c.feed(key('e')), Composed::NotComposing);
    }

    /// `<Multi_key> <apostrophe> <e> : "é"`, `<Multi_key> <o> <c> : "©"`,
    /// `<Multi_key> <f> <f> : "ﬀ"`, `<Multi_key> <minus> <minus> <minus> :
    /// "—"`.
    #[test]
    fn the_compose_key_starts_a_sequence() {
        let mut c = match en_us() {
            Some(c) => c,
            None => return,
        };
        use Composed::Composing;
        assert_eq!(typed(&mut c, &[MULTI_KEY, key('\''), key('e')]), [Composing, Composing, text("é")]);
        assert_eq!(typed(&mut c, &[MULTI_KEY, key('o'), key('c')]), [Composing, Composing, text("©")]);
        assert_eq!(typed(&mut c, &[MULTI_KEY, key('f'), key('f')]), [Composing, Composing, text("ﬀ")]);
        assert_eq!(
            typed(&mut c, &[MULTI_KEY, key('-'), key('-'), key('-')]),
            [Composing, Composing, Composing, text("—")]
        );
    }

    /// A key that is in no sequence types as before; one that ends a
    /// sequence nowhere (there is no `<dead_acute> <q>`) types nothing, and
    /// the key after it is itself; a modifier in the middle (Shift, for
    /// the capital) is not part of the sequence and does not end it.
    #[test]
    fn keys_outside_a_sequence_and_sequences_that_lead_nowhere() {
        let mut c = match en_us() {
            Some(c) => c,
            None => return,
        };
        assert_eq!(typed(&mut c, &[key('a'), key('1'), SHIFT_L]), vec![Composed::NotComposing; 3]);
        assert_eq!(typed(&mut c, &[DEAD_ACUTE, key('q')]), [Composed::Composing, Composed::Cancelled]);
        assert_eq!(c.feed(key('q')), Composed::NotComposing);
        assert_eq!(
            typed(&mut c, &[DEAD_ACUTE, SHIFT_L, key('E')]),
            [Composed::Composing, Composed::NotComposing, text("É")]
        );
    }

    #[test]
    fn a_sequence_that_was_begun_is_forgotten_on_reset() {
        let mut c = match en_us() {
            Some(c) => c,
            None => return,
        };
        assert_eq!(c.feed(DEAD_ACUTE), Composed::Composing);
        c.reset();
        assert_eq!(c.feed(key('e')), Composed::NotComposing);
    }

    /// A locale nobody has is no reason to fail: its place is taken by
    /// "C", or by nothing.
    #[test]
    fn an_unknown_locale_is_no_error() {
        if let Some(mut c) = Compose::for_locale("xx_NOWHERE.UTF-8") {
            assert_eq!(c.feed(key('a')), Composed::NotComposing);
        }
        assert!(Compose::for_locale("with\0nul").is_none());
    }
}
