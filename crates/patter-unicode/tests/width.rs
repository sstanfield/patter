//! Widths must match the `unicode-width` crate (same Unicode version) for every
//! code point, except the differences listed in `EXCEPTIONS` with a reason.

use patter_unicode::{Width, width};
use unicode_width::UnicodeWidthChar;

/// Code points (ranges, inclusive) where patter deliberately differs from
/// `unicode-width`'s single-character width, with the reason.
const EXCEPTIONS: &[(u32, u32, &str)] = &[
    // unicode-width returns 0 for SOFT HYPHEN; terminals (xterm, st, glibc
    // wcwidth) give it a cell, and programs that print it expect that.
    (0x00AD, 0x00AD, "soft hyphen is visible in terminals"),
    // unicode-width gives 3 to KHMER SIGN BEYYAL; a cell holds at most a wide
    // character, and wcwidth says 1.
    (0x17D8, 0x17D8, "width 3 does not exist in a cell grid"),
    // unicode-width makes KHMER INDEPENDENT VOWEL QAAU wide for its
    // ligature handling in strings; alone it is an ordinary letter.
    (0x17A4, 0x17A4, "string-ligature special case in unicode-width"),
];

fn exception(cp: u32) -> Option<&'static str> {
    EXCEPTIONS.iter().find(|(lo, hi, _)| (*lo..=*hi).contains(&cp)).map(|e| e.2)
}

#[test]
fn width_matches_unicode_width_for_every_code_point() {
    assert_eq!(patter_unicode::UNICODE_VERSION, unicode_width::UNICODE_VERSION, "oracle has another version");
    let mut diffs = Vec::new();
    let mut used = vec![false; EXCEPTIONS.len()];
    for cp in 0..=0x10FFFFu32 {
        let Some(c) = char::from_u32(cp) else { continue };
        let ours = width(c).cells(false);
        let theirs = c.width().unwrap_or(0); // None = control character: zero for us
        if ours != theirs {
            match exception(cp) {
                Some(_) => used[EXCEPTIONS.iter().position(|(lo, hi, _)| (*lo..=*hi).contains(&cp)).unwrap()] = true,
                None => diffs.push(format!("U+{cp:04X}: ours {ours}, unicode-width {theirs}")),
            }
        }
    }
    let unused: Vec<_> = EXCEPTIONS.iter().zip(&used).filter(|(_, u)| !**u).map(|(e, _)| e).collect();
    assert!(unused.is_empty(), "exceptions that no longer differ (remove them): {unused:?}");
    assert!(
        diffs.is_empty(),
        "{} differences:\n{}",
        diffs.len(),
        diffs.iter().take(200).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// Code points `unicode-width` widens in CJK mode although their
/// East_Asian_Width is not A: it also uses LineBreak=AI and makes canonically
/// decomposable negations (U+2209 = U+2208 U+0338, ...) follow their base.
/// patter's ambiguous class is East_Asian_Width=A only (`PLAN.md` 3.4).
const CJK_ONLY_IN_UNICODE_WIDTH: &[(u32, u32)] = &[
    (0x0387, 0x0387),
    (0x2150, 0x2152),
    (0x2155, 0x215A),
    (0x219A, 0x219B),
    (0x21AE, 0x21AE),
    (0x21CE, 0x21CF),
    (0x2204, 0x2204),
    (0x2209, 0x2209),
    (0x220C, 0x220C),
    (0x2224, 0x2224),
    (0x2226, 0x2226),
    (0x2241, 0x2241),
    (0x2249, 0x2249),
    (0x2262, 0x2262),
    (0x2270, 0x2271),
    (0x2284, 0x2285),
    (0x2288, 0x2289),
    (0x24EA, 0x24EA),
    (0x2574, 0x2574),
    (0x2616, 0x2617),
    (0x2780, 0x2793),
    (0x1F10B, 0x1F10C),
];

/// Everything `unicode-width` widens in its CJK mode is ambiguous (or already
/// wide) for patter. The converse does not hold on purpose: `unicode-width`
/// keeps ambiguous *letters* (Greek, Cyrillic, ...) narrow even in CJK mode,
/// while patter's `ambiguous_width = 2` follows East_Asian_Width=A as xterm's
/// `cjk_width` and glibc in CJK locales do.
#[test]
fn cjk_wide_is_ambiguous_for_us() {
    let mut diffs = Vec::new();
    let mut letters_kept_narrow = 0;
    for cp in 0..=0x10FFFFu32 {
        let Some(c) = char::from_u32(cp) else { continue };
        let ours = width(c);
        if c.width_cjk() == Some(2)
            && c.width() == Some(1)
            && ours != Width::Ambiguous
            && exception(cp).is_none()
            && !CJK_ONLY_IN_UNICODE_WIDTH.iter().any(|(lo, hi)| (*lo..=*hi).contains(&cp))
        {
            diffs.push(format!("U+{cp:04X}: ours {ours:?}"));
        }
        if ours == Width::Ambiguous && c.width_cjk() == Some(1) {
            letters_kept_narrow += 1;
        }
    }
    assert!(
        diffs.is_empty(),
        "{} differences:\n{}",
        diffs.len(),
        diffs.iter().take(100).cloned().collect::<Vec<_>>().join("\n")
    );
    // A sanity bound so a table regression shows up here too.
    assert!(letters_kept_narrow < 400, "{letters_kept_narrow}");
}
