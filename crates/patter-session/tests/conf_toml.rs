//! Review (2026-12-04, system calls and configuration): `conf.rs` promises
//! that "every file this accepts is also valid TOML with the same meaning"
//! (D-8; D-136 made it stricter: a repeated `[section]`, raw control
//! characters in strings). These files are accepted without a problem and
//! are not TOML; each test fails on main.

use patter_session::conf::{Value, parse};

/// What is wrong: a top-level key and a table of the same name. TOML
/// refuses it (`x` is defined as an integer, then as a table); the parser
/// takes both, and a later switch to TOML would refuse a file that works
/// today.
#[test]
fn a_key_and_a_section_of_one_name_is_a_problem() {
    let (_, problems) = parse("x = 1\n[x]\ny = 2\n");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].line, 2, "{problems:?}");
}

/// What is wrong: an integer that does not fit in 64 bits. TOML: "Arbitrary
/// 64-bit signed integers should be accepted and handled losslessly. If an
/// integer cannot be represented losslessly, an error must be thrown." The
/// parser makes it a float (`Value::Float(9.2e18)`), which `want_num`
/// accepts: not the same meaning.
#[test]
fn an_integer_past_64_bits_is_a_problem() {
    let (entries, problems) = parse("n = 9223372036854775808\n");
    assert!(
        problems.len() == 1 && entries.is_empty(),
        "accepted as {:?}",
        entries.iter().map(|e| &e.value).collect::<Vec<&Value>>()
    );
}

/// What is wrong: TOML allows no control character but tab in a comment
/// either ("Control characters other than tab (U+0000 to U+0008, U+000A to
/// U+001F, U+007F) are not permitted in comments"); D-136 refused them in
/// strings only.
#[test]
fn a_control_character_in_a_comment_is_a_problem() {
    let (entries, problems) = parse("a = 1 # bell \u{7}\n# escape \u{1b}[31m\n");
    assert_eq!(entries.len(), 1);
    assert_eq!(problems.iter().map(|p| p.line).collect::<Vec<_>>(), [1, 2], "{problems:?}");
}
