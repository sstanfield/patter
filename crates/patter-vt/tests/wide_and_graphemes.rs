//! Wide characters and grapheme clusters: the torture suite (`PLAN.md` 3.3,
//! 3.4, 13.1). Every operation that can split a wide pair must clear both
//! halves; clusters must keep the cursor where `wcswidth` puts it (default
//! mode) or where the cluster width puts it (mode 2027).

mod common;
use common::*;

fn s(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

#[test]
fn wide_character_takes_two_cells() {
    check(snap(&s("中a"), 4, 1), "|中›a·|\ncursor 3,0 visible block");
}

#[test]
fn overwriting_the_first_half_clears_the_spacer() {
    check(snap(&s("中\rx"), 4, 1), "|x···|\ncursor 1,0 visible block");
}

#[test]
fn overwriting_the_second_half_clears_the_first() {
    check(snap(&s("中\x1b[2Gx"), 4, 1), "|·x··|\ncursor 2,0 visible block");
}

#[test]
fn wide_over_wide_shifted_by_one() {
    check(snap(&s("中文\x1b[2G字"), 4, 1), "|·字›·|\ncursor 3,0 visible block");
}

#[test]
fn wide_in_the_last_column_wraps_first() {
    check(snap(&s("abc中"), 4, 2), "|abc·|\\\n|中›··|\ncursor 2,1 visible block");
    check(snap(&s("abc😀"), 4, 2), "|abc·|\\\n|😀›··|\ncursor 2,1 visible block");
}

#[test]
fn wide_never_fits_in_one_column() {
    check(snap(&s("中a"), 1, 1), "|a|\ncursor 0,0 visible block pending");
}

#[test]
fn ich_on_either_half_splits_the_pair() {
    check(snap(&s("中ab\x1b[2G\x1b[@"), 5, 1), "|···ab|\ncursor 1,0 visible block");
    check(snap(&s("a中b\x1b[2G\x1b[@"), 5, 1), "|a·中›b|\ncursor 1,0 visible block");
    // Pushed half off the right edge.
    check(snap(&s("abc中\x1b[1G\x1b[@"), 5, 1), "|·abc·|\ncursor 0,0 visible block");
}

#[test]
fn dch_on_either_half_splits_the_pair() {
    check(snap(&s("a中b\x1b[2G\x1b[P"), 5, 1), "|a·b··|\ncursor 1,0 visible block");
    check(snap(&s("a中b\x1b[3G\x1b[P"), 5, 1), "|a·b··|\ncursor 2,0 visible block");
    check(snap(&s("ab中c\x1b[1G\x1b[P"), 5, 1), "|b中›c·|\ncursor 0,0 visible block");
}

#[test]
fn ech_and_el_across_a_pair() {
    check(snap(&s("a中b\x1b[3G\x1b[X"), 4, 1), "|a··b|\ncursor 2,0 visible block");
    check(snap(&s("a中b\x1b[2G\x1b[X"), 4, 1), "|a··b|\ncursor 1,0 visible block");
    check(snap(&s("a中b\x1b[3G\x1b[K"), 4, 1), "|a···|\ncursor 2,0 visible block");
    check(snap(&s("a中b\x1b[2G\x1b[1K"), 4, 1), "|···b|\ncursor 1,0 visible block");
}

#[test]
fn irm_insert_of_a_wide_character() {
    check(snap(&s("abcd\r\x1b[4h中"), 4, 1), "|中›ab|\ncursor 2,0 visible block");
}

#[test]
fn combining_mark_attaches() {
    check(snap(&s("e\u{301}x"), 4, 1), "|e\u{301}x··|\ncursor 2,0 visible block");
    check(snap(&s("中\u{301}x"), 4, 1), "|中\u{301}›x·|\ncursor 3,0 visible block");
}

#[test]
fn combining_mark_at_line_start_is_dropped() {
    check(snap(&s("\u{301}a"), 3, 1), "|a··|\ncursor 1,0 visible block");
}

#[test]
fn combining_mark_after_cursor_motion_does_not_attach() {
    check(snap(&s("e\x1b[C\u{301}x"), 4, 1), "|e·x·|\ncursor 3,0 visible block");
}

#[test]
fn combining_mark_with_wrap_pending_attaches_to_the_last_column() {
    check(snap(&s("abc\u{301}d"), 3, 2), "|abc\u{301}|\\\n|d··|\ncursor 1,1 visible block");
}

#[test]
fn zero_width_space_is_dropped() {
    check(snap(&s("a\u{200b}b"), 3, 1), "|ab·|\ncursor 2,0 visible block");
}

#[test]
fn vs16_makes_an_emoji_presentation_sequence_wide() {
    check(snap(&s("\u{2764}\u{fe0f}x"), 4, 1), "|\u{2764}\u{fe0f}›x·|\ncursor 3,0 visible block");
    // Already-wide emoji stay wide; VS15 is kept but does not narrow.
    check(snap(&s("😀\u{fe0f}😀\u{fe0e}"), 5, 1), "|😀\u{fe0f}›😀\u{fe0e}›·|\ncursor 4,0 visible block");
    // VS16 on a non-emoji base attaches without widening.
    check(snap(&s("a\u{fe0f}b"), 3, 1), "|a\u{fe0f}b·|\ncursor 2,0 visible block");
}

#[test]
fn vs16_without_room_stays_narrow() {
    check(snap(&s("abc\u{2764}\u{fe0f}"), 4, 1), "|abc\u{2764}\u{fe0f}|\ncursor 3,0 visible block pending");
}

#[test]
fn keycap_sequence() {
    check(snap(&s("1\u{fe0f}\u{20e3}x"), 4, 1), "|1\u{fe0f}\u{20e3}›x·|\ncursor 3,0 visible block");
}

#[test]
fn flags_are_one_cluster_of_two_cells() {
    check(snap(&s("🇩🇪x"), 4, 1), "|🇩🇪›x·|\ncursor 3,0 visible block");
    // A third regional indicator starts a new cluster.
    check(snap(&s("🇩🇪🇫"), 4, 1), "|🇩🇪›🇫·|\ncursor 3,0 visible block");
}

/// D-76: an emoji ZWJ sequence is one wide emoji in the default mode too
/// (wcswidth would say 2+0+2+0+2 = 6; other terminals and Node's
/// string-width say 2).
#[test]
fn zwj_family_in_default_mode_is_one_wide_emoji() {
    check(snap(&s("👨\u{200d}👩\u{200d}👧x"), 8, 1), "|👨\u{200d}👩\u{200d}👧›x·····|\ncursor 3,0 visible block");
    // Text-presentation parts: ❤ VS16 ZWJ 🔥 and 👨 ZWJ ⚕ VS16.
    check(snap(&s("\u{2764}\u{fe0f}\u{200d}🔥x"), 4, 1), "|\u{2764}\u{fe0f}\u{200d}🔥›x·|\ncursor 3,0 visible block");
    check(snap(&s("👨\u{200d}\u{2695}\u{fe0f}x"), 4, 1), "|👨\u{200d}\u{2695}\u{fe0f}›x·|\ncursor 3,0 visible block");
    // A ZWJ followed by something that is not an emoji does not join.
    check(snap(&s("👨\u{200d}ax"), 5, 1), "|👨\u{200d}›ax·|\ncursor 4,0 visible block");
}

#[test]
fn zwj_family_in_mode_2027_is_one_wide_cluster() {
    check(
        snap(&s("\x1b[?2027h👨\u{200d}👩\u{200d}👧x"), 8, 1),
        "|👨\u{200d}👩\u{200d}👧›x·····|\ncursor 3,0 visible block",
    );
}

#[test]
fn skin_tone_modifier() {
    // D-76: one wide emoji in the default mode too (Steve saw 👍 and a
    // skin-tone swatch from the macOS emoji picker).
    check(snap(&s("👍🏽x"), 6, 1), "|👍🏽›x···|\ncursor 3,0 visible block");
    // A narrow (text-presentation) base becomes a wide emoji...
    check(snap(&s("\u{261d}🏽x"), 4, 1), "|\u{261d}🏽›x·|\ncursor 3,0 visible block");
    // ...or stays narrow in the last column rather than lose the modifier.
    check(snap(&s("abc\u{261d}🏽"), 4, 1), "|abc\u{261d}🏽|\ncursor 3,0 visible block pending");
    // A lone modifier is its own wide character.
    check(snap(&s("a🏽"), 4, 1), "|a🏽›·|\ncursor 3,0 visible block");
    check(snap(&s("\x1b[?2027h👍🏽x"), 6, 1), "|👍🏽›x···|\ncursor 3,0 visible block");
}

#[test]
fn mode_2027_widens_text_presentation_emoji_with_vs16_and_flags() {
    check(snap(&s("\x1b[?2027h\u{2764}\u{fe0f}🇩🇪x"), 6, 1), "|\u{2764}\u{fe0f}›🇩🇪›x·|\ncursor 5,0 visible block");
}

#[test]
fn mode_2027_keeps_a_single_cell_for_combining_marks() {
    check(snap(&s("\x1b[?2027he\u{301}\u{302}x"), 4, 1), "|e\u{301}\u{302}x··|\ncursor 2,0 visible block");
}

#[test]
fn hangul_jamo_compose_into_one_wide_cell() {
    check(snap(&s("\u{1100}\u{1161}\u{11a8}x"), 4, 1), "|\u{1100}\u{1161}\u{11a8}›x·|\ncursor 3,0 visible block");
}

#[test]
fn devanagari_conjunct_follows_wcswidth() {
    // KA VIRAMA SSA: one cluster (GB9c), wcswidth 1+0+1 = 2.
    check(snap(&s("\u{915}\u{94d}\u{937}x"), 4, 1), "|\u{915}\u{94d}\u{937}›x·|\ncursor 3,0 visible block");
    // KA + vowel sign AA (spacing mark): 1+1 = 2.
    check(snap(&s("\u{915}\u{93e}x"), 4, 1), "|\u{915}\u{93e}›x·|\ncursor 3,0 visible block");
}

#[test]
fn spacing_mark_without_room_starts_the_next_line() {
    check(snap(&s("ab\u{915}\u{93e}"), 3, 2), "|ab\u{915}|\\\n|\u{93e}··|\ncursor 1,1 visible block");
}

#[test]
fn prepend_clusters_with_the_following_ascii() {
    // U+0600 ARABIC NUMBER SIGN is Prepend and visible (width 1): 1+1 = 2.
    check(snap(&s("\u{600}1x"), 4, 1), "|\u{600}1›x·|\ncursor 3,0 visible block");
}

#[test]
fn long_combining_sequences_are_capped() {
    let mut text = String::from("a");
    for _ in 0..200 {
        text.push('\u{301}');
    }
    text.push('b');
    let out = snap(&s(&text), 3, 1);
    let first = out.lines().next().unwrap();
    assert!(first.chars().filter(|c| *c == '\u{301}').count() < 40, "{first}");
    assert!(first.ends_with("b·|"));
}

#[test]
fn many_clusters_in_one_cell_do_not_grow_the_row_without_bound() {
    let mut t = term(4, 1);
    for _ in 0..10_000 {
        t.advance("\re\u{301}".as_bytes(), &mut Rec::default());
    }
    check(patter_vt::debug::snapshot(&t), "|e\u{301}···|\ncursor 1,0 visible block");
}

#[test]
fn ambiguous_width_option() {
    let opts = patter_vt::TermOptions { ambiguous_wide: true, ..Default::default() };
    let mut t = term_with(4, 1, opts);
    t.advance("αb".as_bytes(), &mut Rec::default());
    check(patter_vt::debug::snapshot(&t), "|α›b·|\ncursor 3,0 visible block");
    check(snap("αb".as_bytes(), 4, 1), "|αb··|\ncursor 2,0 visible block");
}

#[test]
fn utf8_split_across_advance_calls() {
    let mut t = term(4, 1);
    let bytes = "中e\u{301}".as_bytes();
    for b in bytes {
        t.advance(std::slice::from_ref(b), &mut Rec::default());
    }
    check(patter_vt::debug::snapshot(&t), "|中›e\u{301}·|\ncursor 3,0 visible block");
}

#[test]
fn invalid_utf8_prints_replacement_characters() {
    check(snap(b"a\xffb\xe4\xb8c", 6, 1), "|a\u{fffd}b\u{fffd}c·|\ncursor 5,0 visible block");
}

#[test]
fn widening_a_cluster_in_insert_mode_shifts_the_row() {
    // Regression: the spacer overwrote the next character instead of inserting.
    check(snap(&s("XYZ\r\x1b[4h🇩🇪"), 6, 1), "|🇩🇪›XYZ·|\ncursor 2,0 visible block");
    check(snap(&s("XYZ\r\x1b[4h\u{2764}\u{fe0f}"), 6, 1), "|\u{2764}\u{fe0f}›XYZ·|\ncursor 2,0 visible block");
}

/// An OSC string ends the cluster whatever its terminator (BEL used not to;
/// ST, arriving as `ESC \\`, did): a combining mark after it is dropped.
#[test]
fn osc_ends_the_cluster_with_either_terminator() {
    for seq in ["e\x1b]8;;x\x07\u{301}", "e\x1b]8;;x\x1b\\\u{301}", "e\x1b]2;t\x07\u{301}"] {
        let mut t = term(4, 1);
        t.advance(seq.as_bytes(), &mut Rec::default());
        assert_eq!(t.screen().row(0).to_text(), "e", "{seq:?}");
    }
}

/// A wide character that does not fit (last column, autowrap off) is
/// dropped; a combining mark after it does not land on the cell before, and
/// REP has nothing to repeat.
#[test]
fn a_dropped_wide_character_is_nothing_to_attach_to() {
    let mut t = term(5, 1);
    t.advance(s("\x1b[?7labcd中\u{301}").as_slice(), &mut Rec::default());
    assert_eq!(t.screen().row(0).to_text(), "abcd");
    // REP repeats the last character printed, 'd' (it used to be 中).
    let mut t = term(5, 1);
    t.advance(s("\x1b[?7labcd中\x1b[1G\x1b[b").as_slice(), &mut Rec::default());
    assert_eq!(t.screen().row(0).to_text(), "dbcd");
}

/// M7 acceptance: the cursor after each line of the checked-in Unicode test
/// page (`tests/unicode/test-page.txt`), in the default mode (wcwidth per
/// code point, except that emoji sequences are two cells: D-76) and in
/// mode 2027 (each cluster the width of its first code point, two for emoji
/// presentation). Expected columns worked out by hand from `PLAN.md` 3.4.
#[test]
fn unicode_test_page_cursor_positions() {
    const PAGE: &str = include_str!("../../../tests/unicode/test-page.txt");
    let columns = |mode_2027: bool| -> Vec<(String, usize)> {
        PAGE.lines()
            .map(|line| {
                let mut t = term(60, 1);
                let prefix = if mode_2027 { "\x1b[?2027h" } else { "" };
                t.advance(format!("{prefix}{line}").as_bytes(), &mut patter_vt::NoHost);
                (line.split(' ').next().unwrap().to_string(), t.cursor().col)
            })
            .collect()
    };
    let want = |cols: [usize; 10]| -> Vec<(String, usize)> {
        ["Latin", "CJK", "Kana", "Hangul", "Devanagari", "Box", "Nerd", "Emoji", "Flags", "Sequences"]
            .iter()
            .map(|s| s.to_string())
            .zip(cols)
            .collect()
    };
    // Label (11 columns) + text + "|". Default: Devanagari's spacing matras
    // count one each; box drawing and the private-use Nerd Font symbols are
    // East Asian Ambiguous (narrow by default); every emoji sequence is two
    // cells (D-76), as in mode 2027.
    assert_eq!(columns(false), want([39, 41, 29, 16, 28, 38, 26, 32, 23, 23]));
    // Mode 2027: a Devanagari cluster is one cell, every emoji sequence two.
    assert_eq!(columns(true), want([39, 41, 29, 16, 22, 38, 26, 32, 23, 23]));
}

/// D-76's skin tones only join an emoji that takes one (Emoji_Modifier_Base):
/// digits, `#`, `*`, © and ® have the Emoji property too, and `1` plus a
/// modifier became one two-cell cluster.
#[test]
fn a_skin_tone_only_joins_an_emoji_that_takes_one() {
    check(snap("1\u{1F3FD}x".as_bytes(), 8, 1), "|1🏽›x····|\ncursor 4,0 visible block");
    check(snap("#\u{1F3FD}x".as_bytes(), 8, 1), "|#🏽›x····|\ncursor 4,0 visible block");
    check(snap("\u{a9}\u{1F3FD}x".as_bytes(), 8, 1), "|©🏽›x····|\ncursor 4,0 visible block");
    // 😀 takes none either: the modifier is its own character after it.
    check(snap("😀\u{1F3FD}x".as_bytes(), 8, 1), "|😀›🏽›x···|\ncursor 5,0 visible block");
    // 👍 and ☝ do (the tests above); so does a ZWJ sequence's first emoji.
    check(snap("👩\u{1F3FD}\u{200d}💻x".as_bytes(), 8, 1), "|👩\u{1F3FD}\u{200d}💻›x·····|\ncursor 3,0 visible block");
}

/// A wide character that does not fit on the last line below the scroll
/// region: the text continues over the same row, which is not soft-wrapped,
/// so its last cell is no padding (reflow counted the marked cell as text).
#[test]
fn no_padding_mark_on_a_row_that_does_not_wrap() {
    let mut t = term(4, 3);
    // Region rows 1-2; the cursor on row 3, column 4; a wide character.
    t.advance("\x1b[1;2r\x1b[3;1Habc中".as_bytes(), &mut patter_vt::NoHost);
    let row = t.screen().row(2);
    assert!(!row.wrapped());
    assert!(!row.cell(3).attrs.has(patter_vt::Attrs::WRAP_PAD), "padding mark on a row that is not wrapped");
    // Where the row does wrap, the mark is still set.
    let mut t = term(4, 3);
    t.advance("abc中".as_bytes(), &mut patter_vt::NoHost);
    assert!(t.screen().row(0).wrapped() && t.screen().row(0).cell(3).attrs.has(patter_vt::Attrs::WRAP_PAD));
}
