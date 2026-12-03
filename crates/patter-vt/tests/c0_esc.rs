//! C0 controls and ESC sequences (`PLAN.md` 6.1).

mod common;
use common::*;
use patter_vt::debug::snapshot;

#[test]
fn printing_and_autowrap() {
    check(
        snap(b"hello world", 9, 3),
        "
        |hello wor|\\
        |ld·······|
        |·········|
        cursor 2,1 visible block
        ",
    );
}

#[test]
fn wrap_is_pending_at_the_last_column() {
    check(
        snap(b"abc", 3, 2),
        "
        |abc|
        |···|
        cursor 2,0 visible block pending
        ",
    );
}

#[test]
fn bel_rings() {
    let mut t = term(5, 1);
    let mut h = Rec::default();
    t.advance(b"a\x07b", &mut h);
    assert_eq!(h.bells, 1);
    check(snapshot(&t), "|ab···|\ncursor 2,0 visible block");
}

#[test]
fn backspace_stops_at_column_zero_and_clears_pending_wrap() {
    check(snap(b"ab\x08\x08\x08x", 4, 1), "|xb··|\ncursor 1,0 visible block");
    // At the last column with wrap pending, BS moves back from the last column.
    check(snap(b"abcd\x08x", 4, 1), "|abxd|\ncursor 3,0 visible block");
}

#[test]
fn tab_moves_to_next_stop_or_last_column() {
    check(snap(b"a\tb\tc\td", 20, 1), "|a·······b·······c··d|\ncursor 19,0 visible block pending");
}

#[test]
fn lf_vt_ff_move_down_and_keep_column() {
    check(
        snap(b"a\nb\x0bc\x0cd", 5, 4),
        "
        |a····|
        |·b···|
        |··c··|
        |···d·|
        cursor 4,3 visible block
        ",
    );
}

#[test]
fn lf_scrolls_at_the_bottom() {
    check(
        snap(b"1\r\n2\r\n3\r\n4", 3, 3),
        "
        |2··|
        |3··|
        |4··|
        cursor 1,2 visible block
        ",
    );
}

#[test]
fn lnm_makes_lf_return_too() {
    check(snap(b"\x1b[20ha\nb", 3, 2), "|a··|\n|b··|\ncursor 1,1 visible block");
    check(snap(b"\x1b[20h\x1b[20la\nb", 3, 2), "|a··|\n|·b·|\ncursor 2,1 visible block");
}

#[test]
fn cr_returns() {
    check(snap(b"abc\rx", 5, 1), "|xbc··|\ncursor 1,0 visible block");
}

#[test]
fn so_si_switch_to_g1_and_back() {
    // G1 = DEC graphics; SO selects it, SI returns to G0.
    check(snap(b"\x1b)0q\x0eqx\x0fq", 6, 1), "|q─│q··|\ncursor 4,0 visible block");
}

#[test]
fn ignored_controls_print_nothing() {
    check(snap(b"a\x00\x05\x11\x13\x7fb", 4, 1), "|ab··|\ncursor 2,0 visible block");
}

#[test]
fn decsc_decrc_restore_position_attributes_charset_and_origin() {
    check(
        snap(b"\x1b[2;3H\x1b[1;31m\x1b(0\x1b7\x1b[H\x1b[m\x1b(Bq\x1b8q", 6, 3),
        "
        |q·····|
        |··─···|
        |······|
        cursor 3,1 visible block
        attrs  r1 c2 bold fg=1
        ",
    );
}

#[test]
fn decrc_without_save_homes_and_resets_attributes() {
    check(snap(b"\x1b[3;3H\x1b[1m\x1b8x", 4, 3), "|x···|\n|····|\n|····|\ncursor 1,0 visible block");
}

#[test]
fn decsc_saves_pending_wrap() {
    check(snap(b"abc\x1b7\x1b[H\x1b8d", 3, 2), "|abc|\\\n|d··|\ncursor 1,1 visible block");
}

#[test]
fn ind_nel_ri() {
    check(snap(b"ab\x1bDc\x1bEd", 4, 3), "|ab··|\n|··c·|\n|d···|\ncursor 1,2 visible block");
    // RI at the top scrolls down.
    check(snap(b"a\r\nb\x1b[H\x1bMc", 3, 3), "|c··|\n|a··|\n|b··|\ncursor 1,0 visible block");
}

#[test]
fn ind_and_ri_respect_the_scroll_region() {
    check(
        snap(b"1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[3;1H\x1bDx\x1b[2;1H\x1bMy", 3, 4),
        "
        |1··|
        |y··|
        |3··|
        |4··|
        cursor 1,1 visible block
        ",
    );
}

#[test]
fn hts_sets_a_tab_stop() {
    check(snap(b"\x1b[3G\x1bH\r\tx", 10, 1), "|··x·······|\ncursor 3,0 visible block");
}

#[test]
fn ris_resets_everything_but_scrollback() {
    let mut t = term(4, 2);
    let mut h = Rec::default();
    t.advance(b"1\r\n2\r\n3\x1b]2;title\x07\x1b[?1049h\x1b[31mx\x1b[2;2r\x1b[?25l\x1bc", &mut h);
    check(snapshot(&t), "|····|\n|····|\ncursor 0,0 visible block");
    assert!(!t.modes().alt_screen);
    assert_eq!(t.title(), "");
    assert_eq!(t.scroll_region(), (0, 1));
    assert_eq!(patter_vt::debug::scrollback_text(&t), "1\n"); // The host hears about what it keeps a copy of (the window title once
    // stayed after `reset`).
    assert_eq!(h.titles.last().map(String::as_str), Some(""));
    assert!(h.palette_changes > 0);
}

#[test]
fn deckpam_deckpnm() {
    let mut t = term(4, 1);
    t.advance(b"\x1b=", &mut Rec::default());
    assert!(t.modes().app_keypad);
    t.advance(b"\x1b>", &mut Rec::default());
    assert!(!t.modes().app_keypad);
}

#[test]
fn dec_special_graphics() {
    check(
        snap(b"\x1b(0lqqk\r\nx`ax\r\nmqqj\x1b(Bq", 5, 3),
        "
        |┌──┐·|
        |│◆▒│·|
        |└──┘q|
        cursor 4,2 visible block pending
        ",
    );
}

#[test]
fn dec_graphics_stay_narrow_with_wide_ambiguous() {
    let opts = patter_vt::TermOptions { ambiguous_wide: true, ..Default::default() };
    let mut t = term_with(4, 1, opts);
    t.advance(b"\x1b(0qq\x1b(B\xe2\x94\x80", &mut Rec::default());
    check(snapshot(&t), "|───›|\ncursor 3,0 visible block pending");
}

#[test]
fn decaln_fills_with_e() {
    check(snap(b"ab\x1b[2;3r\x1b#8", 3, 3), "|EEE|\n|EEE|\n|EEE|\ncursor 0,0 visible block");
}

#[test]
fn string_terminator_alone_is_harmless() {
    check(snap(b"a\x1b\\b", 3, 1), "|ab·|\ncursor 2,0 visible block");
}

#[test]
fn unknown_esc_is_ignored_and_counted() {
    let mut t = term(3, 1);
    t.advance(b"\x1b(Ka\x1bZb", &mut Rec::default());
    check(snapshot(&t), "|ab·|\ncursor 2,0 visible block");
    assert_eq!(t.stats().ignored, 2);
    assert!(t.stats().ignored_kinds.contains_key("ESC (K"));
}

/// `ESC % G` (select UTF-8) and `ESC % @` (the default character set):
/// UTF-8 is always on, so both are taken and change nothing; they are not
/// counted as ignored (programs send them at start as a matter of course).
#[test]
fn selecting_utf8_is_accepted_and_changes_nothing() {
    let mut t = term(4, 1);
    t.advance("\x1b%@é\x1b%Gé".as_bytes(), &mut Rec::default());
    check(snapshot(&t), "|éé··|\ncursor 2,0 visible block");
    assert_eq!(t.stats().ignored, 0);
}

#[test]
fn decrc_with_origin_mode_stays_inside_the_current_region() {
    // Regression: the restored row was above the region, and DSR underflowed.
    assert_eq!(replies(b"\x1b[?6h\x1b7\x1b[2;3r\x1b8\x1b[6n"), "^[[1;1R");
    assert_eq!(replies(b"\x1b[?6h\x1b[s\x1b[2;3r\x1b[u\x1b[6n"), "^[[1;1R");
}

#[test]
fn wrapping_on_the_last_line_below_the_region_does_not_mark_it_wrapped() {
    check(snap(b"\x1b[1;2r\x1b[3;1Habcdef", 4, 3), "|····|\n|····|\n|efcd|\ncursor 2,2 visible block");
}

/// Review (fourth): HT must not cancel a pending wrap. xterm's
/// `TabToNextStop` only sets the column (no `ResetWrap`); st, tmux and foot
/// keep the flag too (foot's comment: "XTerm, and nearly all other
/// emulators, don't" cancel it), and Alacritty wraps at once. patter
/// cleared it, so the next character overwrote the one in the last column:
/// a field that ends exactly at the right edge and is followed by a tab
/// (`cat` of tab-separated text) lost its last character.
#[test]
fn tab_keeps_a_pending_wrap() {
    check(snap(b"abcd\tX", 4, 2), "|abcd|\\\n|X···|\ncursor 1,1 visible block");
    // Not pending: the tab still stops in the last column and the next
    // character is written there.
    check(snap(b"abc\tX", 4, 2), "|abcX|\n|····|\ncursor 3,0 visible block pending");
}
