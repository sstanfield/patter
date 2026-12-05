//! CSI sequences (`PLAN.md` 6.2).

mod common;
use common::*;
use patter_vt::debug::snapshot;

#[test]
fn ich_inserts_blanks() {
    check(snap(b"abcdef\x1b[3G\x1b[2@", 6, 1), "|ab··cd|\ncursor 2,0 visible block");
    check(snap(b"abc\x1b[2G\x1b[@x", 4, 1), "|axbc|\ncursor 2,0 visible block");
}

#[test]
fn dch_deletes_cells() {
    check(snap(b"abcdef\x1b[2G\x1b[2P", 6, 1), "|adef··|\ncursor 1,0 visible block");
    check(snap(b"abc\x1b[1G\x1b[9P", 3, 1), "|···|\ncursor 0,0 visible block");
}

#[test]
fn ech_erases_without_moving() {
    check(snap(b"abcdef\x1b[2G\x1b[3X", 6, 1), "|a···ef|\ncursor 1,0 visible block");
    check(snap(b"abc\x1b[2G\x1b[X", 3, 1), "|a·c|\ncursor 1,0 visible block");
}

#[test]
fn cursor_up_down_forward_back() {
    check(
        snap(b"\x1b[3;3H\x1b[Aa\x1b[2Db\x1b[Bc\x1b[Cd", 6, 4),
        "|······|\n|·ba···|\n|··c·d·|\n|······|\ncursor 5,2 visible block",
    );
}

#[test]
fn cursor_motion_clamps_at_edges() {
    check(
        snap(b"\x1b[99A\x1b[99Dx\x1b[99B\x1b[99Cy", 4, 3),
        "|x···|\n|····|\n|···y|\ncursor 3,2 visible block pending",
    );
}

#[test]
fn cnl_cpl_move_lines_and_return() {
    check(snap(b"ab\x1b[2Ec\x1b[Fd", 4, 3), "|ab··|\n|d···|\n|c···|\ncursor 1,1 visible block");
}

#[test]
fn cha_hpa_hpr() {
    check(snap(b"\x1b[3Ga\x1b[1`b\x1b[2ac", 6, 1), "|b·ac··|\ncursor 4,0 visible block");
}

#[test]
fn cup_hvp_vpa_vpr() {
    check(
        snap(b"\x1b[2;3Ha\x1b[1;1fb\x1b[3dc\x1b[ed", 5, 4),
        "|b····|\n|··a··|\n|·c···|\n|··d··|\ncursor 3,3 visible block",
    );
    // Missing and zero parameters mean 1.
    check(snap(b"x\x1b[;2Hy\x1b[0;0Hz", 3, 2), "|zy·|\n|···|\ncursor 1,0 visible block");
}

#[test]
fn cht_cbt() {
    check(snap(b"\x1b[2Ia\x1b[2Zb\x1b[3Zc", 20, 1), "|c·······b·······a···|\ncursor 1,0 visible block");
}

#[test]
fn ed_erases_display() {
    let base = b"aaa\r\nbbb\r\nccc\x1b[2;2H";
    let mut s = base.to_vec();
    s.extend_from_slice(b"\x1b[J");
    check(snap(&s, 3, 3), "|aaa|\n|b··|\n|···|\ncursor 1,1 visible block");
    let mut s = base.to_vec();
    s.extend_from_slice(b"\x1b[1J");
    check(snap(&s, 3, 3), "|···|\n|··b|\n|ccc|\ncursor 1,1 visible block");
    let mut s = base.to_vec();
    s.extend_from_slice(b"\x1b[2J");
    check(snap(&s, 3, 3), "|···|\n|···|\n|···|\ncursor 1,1 visible block");
    // DECSED is treated as ED.
    let mut s = base.to_vec();
    s.extend_from_slice(b"\x1b[?J");
    check(snap(&s, 3, 3), "|aaa|\n|b··|\n|···|\ncursor 1,1 visible block");
}

#[test]
fn ed3_clears_scrollback_only() {
    let mut t = term(3, 2);
    t.advance(b"1\r\n2\r\n3\r\n4", &mut Rec::default());
    assert_eq!(patter_vt::debug::scrollback_text(&t), "1\n2\n");
    t.advance(b"\x1b[3J", &mut Rec::default());
    assert_eq!(patter_vt::debug::scrollback_text(&t), "");
    check(snapshot(&t), "|3··|\n|4··|\ncursor 1,1 visible block");
}

#[test]
fn el_erases_line() {
    check(snap(b"abcde\x1b[3G\x1b[K", 5, 1), "|ab···|\ncursor 2,0 visible block");
    check(snap(b"abcde\x1b[3G\x1b[1K", 5, 1), "|···de|\ncursor 2,0 visible block");
    check(snap(b"abcde\x1b[3G\x1b[2K", 5, 1), "|·····|\ncursor 2,0 visible block");
    check(snap(b"abcde\x1b[3G\x1b[?K", 5, 1), "|ab···|\ncursor 2,0 visible block");
}

#[test]
fn erase_uses_the_current_background() {
    check(
        snap(b"abc\x1b[44m\x1b[2G\x1b[K", 4, 1),
        "
        |a···|
        cursor 1,0 visible block
        attrs  r0 c1-3 bg=4
        ",
    );
}

#[test]
fn il_dl_inside_the_scroll_region() {
    let rows = b"1\r\n2\r\n3\r\n4\r\n5";
    let mut s = rows.to_vec();
    s.extend_from_slice(b"\x1b[2;4r\x1b[3;2H\x1b[L");
    check(snap(&s, 2, 5), "|1·|\n|2·|\n|··|\n|3·|\n|5·|\ncursor 0,2 visible block");
    let mut s = rows.to_vec();
    s.extend_from_slice(b"\x1b[2;4r\x1b[2;1H\x1b[2M");
    check(snap(&s, 2, 5), "|1·|\n|4·|\n|··|\n|··|\n|5·|\ncursor 0,1 visible block");
    // Outside the region: nothing happens.
    let mut s = rows.to_vec();
    s.extend_from_slice(b"\x1b[2;4r\x1b[5;1H\x1b[L");
    check(snap(&s, 2, 5), "|1·|\n|2·|\n|3·|\n|4·|\n|5·|\ncursor 0,4 visible block");
}

#[test]
fn su_sd_scroll_the_region() {
    let rows = b"1\r\n2\r\n3\r\n4";
    let mut s = rows.to_vec();
    s.extend_from_slice(b"\x1b[2S");
    check(snap(&s, 2, 4), "|3·|\n|4·|\n|··|\n|··|\ncursor 1,3 visible block");
    let mut s = rows.to_vec();
    s.extend_from_slice(b"\x1b[2;3r\x1b[T");
    check(snap(&s, 2, 4), "|1·|\n|··|\n|2·|\n|4·|\ncursor 0,0 visible block");
}

#[test]
fn su_on_the_full_screen_feeds_scrollback() {
    let mut t = term(2, 2);
    t.advance(b"1\r\n2\x1b[S", &mut Rec::default());
    assert_eq!(patter_vt::debug::scrollback_text(&t), "1\n");
}

#[test]
fn rep_repeats_the_last_character() {
    check(snap(b"ab\x1b[3b", 6, 1), "|abbbb·|\ncursor 5,0 visible block");
    check(snap(b"\x1b[3b", 4, 1), "|····|\ncursor 0,0 visible block");
    check(snap("中\x1b[2b".as_bytes(), 6, 1), "|中›中›中›|\ncursor 5,0 visible block pending");
}

#[test]
fn da1_da2() {
    assert_eq!(replies(b"\x1b[c"), "^[[?62;22c");
    assert_eq!(replies(b"\x1b[0c"), "^[[?62;22c");
    assert_eq!(replies(b"\x1b[>c"), "^[[>1;100;0c");
}

#[test]
fn tbc_clears_tab_stops() {
    check(snap(b"\x1b[9G\x1b[g\r\tx", 20, 1), "|················x···|\ncursor 17,0 visible block");
    check(snap(b"\x1b[3g\r\tx", 20, 1), "|···················x|\ncursor 19,0 visible block pending");
}

#[test]
fn irm_inserts() {
    check(snap(b"abc\r\x1b[4hxy\x1b[4lz", 6, 1), "|xyzbc·|\ncursor 3,0 visible block");
}

#[test]
fn irm_pushes_text_off_the_edge() {
    check(snap(b"abcd\r\x1b[4hxy", 4, 1), "|xyab|\ncursor 2,0 visible block");
}

#[test]
fn dsr_status_and_cursor_position() {
    assert_eq!(replies(b"\x1b[5n"), "^[[0n");
    assert_eq!(replies(b"\x1b[2;3H\x1b[6n"), "^[[2;3R");
    assert_eq!(replies(b"\x1b[2;3H\x1b[?6n"), "^[[?2;3;1R");
    // With origin mode the row is relative to the region.
    assert_eq!(replies(b"\x1b[2;4r\x1b[?6h\x1b[2;3H\x1b[6n"), "^[[2;3R");
}

#[test]
fn decstbm_sets_region_and_homes() {
    let mut t = term(4, 5);
    t.advance(b"\x1b[3;3H\x1b[2;4r", &mut Rec::default());
    assert_eq!(t.scroll_region(), (1, 3));
    assert_eq!((t.cursor().row, t.cursor().col), (0, 0));
    // Invalid (top >= bottom) is ignored.
    t.advance(b"\x1b[4;4r", &mut Rec::default());
    assert_eq!(t.scroll_region(), (1, 3));
    // No parameters: the whole screen.
    t.advance(b"\x1b[r", &mut Rec::default());
    assert_eq!(t.scroll_region(), (0, 4));
}

#[test]
fn origin_mode_addresses_inside_the_region() {
    check(snap(b"\x1b[2;3r\x1b[?6h\x1b[Ha\x1b[9;1Hb", 3, 4), "|···|\n|a··|\n|b··|\n|···|\ncursor 1,2 visible block");
}

#[test]
fn scosc_scorc() {
    check(snap(b"\x1b[2;2H\x1b[s\x1b[Hx\x1b[uy", 3, 2), "|x··|\n|·y·|\ncursor 2,1 visible block");
}

#[test]
fn xtwinops_size_reports_and_title_stack() {
    assert_eq!(replies(b"\x1b[18t"), "^[[8;4;10t");
    let mut t = term(10, 4);
    let mut h = Rec { px: Some((800, 600)), ..Default::default() };
    t.advance(b"\x1b[14t", &mut h);
    assert_eq!(h.reply(), "^[[4;600;800t");

    t.advance(b"\x1b]2;one\x07\x1b[22;0t\x1b]2;two\x07", &mut h);
    assert_eq!(t.title(), "two");
    t.advance(b"\x1b[23;0t", &mut h);
    assert_eq!(t.title(), "one");
    assert_eq!(h.titles.last().map(String::as_str), Some("one"));
    // Window manipulation is refused.
    t.advance(b"\x1b[3;0;0t\x1b[8;50;100t", &mut h);
    assert_eq!(t.size(), patter_vt::GridSize::new(10, 4));
}

#[test]
fn decscusr_sets_cursor_shape() {
    // 0 is the terminal's default, as at start (not blinking; xterm's
    // literal "blinking block" is its own default, D-49).
    for (seq, shape, blink) in [
        (&b"\x1b[0 q"[..], "block", false),
        (b"\x1b[1 q", "block", true),
        (b"\x1b[2 q", "block", false),
        (b"\x1b[3 q", "underline", true),
        (b"\x1b[4 q", "underline", false),
        (b"\x1b[5 q", "bar", true),
        (b"\x1b[6 q", "bar", false),
    ] {
        let mut t = term(2, 1);
        t.advance(seq, &mut Rec::default());
        assert!(snapshot(&t).contains(shape), "{seq:?}");
        assert_eq!(t.cursor().blinking, blink, "{seq:?}");
    }
}

/// `DECSCUSR 0` and RIS return to the configured shape, not always a block.
#[test]
fn decscusr_zero_and_ris_restore_the_configured_shape() {
    let opts = patter_vt::TermOptions { cursor_shape: patter_vt::CursorShape::Bar, ..Default::default() };
    let mut t = patter_vt::Terminal::new(patter_vt::GridSize::new(2, 1), opts);
    assert_eq!(t.cursor().shape, patter_vt::CursorShape::Bar);
    t.advance(b"\x1b[2 q", &mut Rec::default());
    assert_eq!(t.cursor().shape, patter_vt::CursorShape::Block);
    t.advance(b"\x1b[0 q", &mut Rec::default());
    assert_eq!(t.cursor().shape, patter_vt::CursorShape::Bar);
    t.advance(b"\x1b[4 q\x1bc", &mut Rec::default());
    assert_eq!(t.cursor().shape, patter_vt::CursorShape::Bar);
}

/// Whether the program chose the cursor's style (D-134: pitter leaves the
/// outer terminal's own otherwise): DECSCUSR 1 to 6 and mode 12 choose;
/// the start, DECSCUSR 0 and RIS do not.
#[test]
fn the_cursor_is_styled_only_when_the_program_chose() {
    let mut t = patter_vt::Terminal::new(patter_vt::GridSize::new(2, 1), Default::default());
    assert!(!t.cursor().styled);
    t.advance(b"\x1b[1 q", &mut Rec::default());
    assert!(t.cursor().styled, "even the default's look, chosen");
    t.advance(b"\x1b[0 q", &mut Rec::default());
    assert!(!t.cursor().styled);
    t.advance(b"\x1b[?12h", &mut Rec::default());
    assert!(t.cursor().styled);
    t.advance(b"\x1bc", &mut Rec::default());
    assert!(!t.cursor().styled);
}

#[test]
fn xtversion() {
    assert_eq!(replies(b"\x1b[>q"), format!("^[P>|patter {}^[\\", patter_vt::VERSION));
}

/// XTVERSION and DA2 report the version of the program the core is built
/// into, when it gives one (patter's own, which is not this crate's).
#[test]
fn the_version_reported_is_the_programs() {
    let reply = |version: &str, input: &[u8]| {
        let opts = patter_vt::TermOptions { version: version.to_string(), ..Default::default() };
        let mut t = patter_vt::Terminal::new(patter_vt::GridSize::new(10, 4), opts);
        let mut h = Rec::default();
        t.advance(input, &mut h);
        h.reply()
    };
    assert_eq!(reply("1.22.3", b"\x1b[>q"), "^[P>|patter 1.22.3^[\\");
    assert_eq!(reply("1.22.3", b"\x1b[>c"), "^[[>1;12203;0c");
    assert_eq!(reply("0.2.0", b"\x1b[>c"), "^[[>1;200;0c");
    assert_eq!(reply("2.150.7", b"\x1b[>c"), "^[[>1;29907;0c", "a part over 99 does not run into the next");
    // Nothing but a version's characters goes back to the program.
    assert_eq!(reply("1.0\x1b\\\rrm -rf x", b"\x1b[>q"), "^[P>|patter 1.0rm-rfx^[\\");
    // And the program's name, as the embedder gives it (pitter's panes).
    let opts = patter_vt::TermOptions {
        version: String::from("0.1.0"),
        program: String::from("pitter\x1b]x"),
        ..Default::default()
    };
    let mut t = patter_vt::Terminal::new(patter_vt::GridSize::new(10, 4), opts);
    let mut h = Rec::default();
    t.advance(b"\x1b[>q", &mut h);
    assert_eq!(h.reply(), "^[P>|pitterx 0.1.0^[\\");
}

#[test]
fn decstr_soft_reset() {
    let mut t = term(4, 3);
    t.advance(b"\x1b[?25l\x1b[4h\x1b[?6h\x1b[?7l\x1b[?1h\x1b[2;3r\x1b[1;31m\x1b(0", &mut Rec::default());
    t.advance(b"\x1b[!p", &mut Rec::default());
    let m = t.modes();
    assert!(m.cursor_visible && !m.insert && !m.origin && m.autowrap && !m.app_cursor);
    assert_eq!(t.scroll_region(), (0, 2));
    t.advance(b"\x1b[Hq", &mut Rec::default());
    check(snapshot(&t), "|q···|\n|····|\n|····|\ncursor 1,0 visible block");
}

/// Kitty keyboard protocol (M9): `CSI > flags u` pushes, `CSI < n u` pops,
/// `CSI = flags ; mode u` sets the current flags (1 exactly, 2 adds, 3
/// removes), `CSI ? u` answers `CSI ? flags u`. Expected from the spec.
#[test]
fn kitty_keyboard_flags_stack() {
    assert_eq!(replies(b"\x1b[?u"), "^[[?0u");
    assert_eq!(replies(b"\x1b[>1u\x1b[?u\x1b[>5u\x1b[?u\x1b[<u\x1b[?u\x1b[<u\x1b[?u"), "^[[?1u^[[?5u^[[?1u^[[?0u");
    assert_eq!(replies(b"\x1b[=3u\x1b[?u\x1b[=8;2u\x1b[?u\x1b[=1;3u\x1b[?u"), "^[[?3u^[[?11u^[[?10u");
    // Popping more than was pushed empties the stack: flags 0.
    assert_eq!(replies(b"\x1b[>1u\x1b[>3u\x1b[<5u\x1b[?u"), "^[[?0u");
    // Only the five defined bits are kept.
    assert_eq!(replies(b"\x1b[>255u\x1b[?u"), "^[[?31u");
    let mut t = term(4, 2);
    t.advance(b"\x1b[>1u", &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 1);
}

/// The main and alternate screens have their own stacks (the spec's
/// "must"); RIS empties both. A full stack evicts its oldest entry.
#[test]
fn kitty_keyboard_stacks_per_screen() {
    let mut t = term(4, 2);
    t.advance(b"\x1b[>1u\x1b[?1049h", &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 0, "the alternate screen's own stack");
    t.advance(b"\x1b[>15u", &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 15);
    t.advance(b"\x1b[?1049l", &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 1, "back to the main screen's");
    t.advance(b"\x1bc", &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 0);
    // Twenty pushes keep the newest sixteen (5 to 20): popping sixteen
    // empties the stack (without eviction, 4 would be left).
    let mut s = String::new();
    for i in 1..=20 {
        s.push_str(&format!("\x1b[>{i}u"));
    }
    t.advance(s.as_bytes(), &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 20);
    t.advance(b"\x1b[<15u", &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 5);
    t.advance(b"\x1b[<u", &mut Rec::default());
    assert_eq!(t.modes().kitty_keyboard, 0, "the oldest four were evicted");
}

#[test]
fn xterm_modify_other_keys_is_not_sgr() {
    check(snap(b"\x1b[>4;2mx", 2, 1), "|x·|\ncursor 1,0 visible block");
}

#[test]
fn unknown_csi_is_ignored_and_counted() {
    let mut t = term(3, 1);
    t.advance(b"\x1b[5yx\x1b[?1005h", &mut Rec::default());
    check(snapshot(&t), "|x··|\ncursor 1,0 visible block");
    assert!(t.stats().ignored_kinds.contains_key("CSI y"), "{:?}", t.stats().ignored_kinds);
    assert!(t.stats().ignored_kinds.contains_key("CSI ? 1005 h"), "{:?}", t.stats().ignored_kinds);
}

#[test]
fn scrolling_a_whole_region_that_starts_at_the_top() {
    // Regression: a partial region starting at row 1 scrolled by its full height underflowed.
    let rows = b"1\r\n2\r\n3\r\n4";
    for cmd in [&b"\x1b[1;3r\x1b[3S"[..], b"\x1b[1;3r\x1b[9S", b"\x1b[1;3r\x1b[H\x1b[3M", b"\x1b[1;3r\x1b[H\x1b[9L"] {
        let mut s = rows.to_vec();
        s.extend_from_slice(cmd);
        check(snap(&s, 2, 4), "|··|\n|··|\n|··|\n|4·|\ncursor 0,0 visible block");
    }
}

/// Huge counts for REP, CHT and CBT cost what they change, not what they
/// ask: 64 KiB of `CSI 65535 b` took 5.6 s with the lock held (review,
/// after M9).
#[test]
fn huge_repeat_and_tab_counts_are_cheap() {
    let mut t = term(80, 24);
    let mut s = b"x".to_vec();
    for _ in 0..1000 {
        s.extend_from_slice(b"\x1b[65535b\x1b[65535I\x1b[65535Z");
    }
    let start = std::time::Instant::now();
    t.advance(&s, &mut Rec::default());
    // 40 ms in a debug build here; 5.6 s before. Room for a slow machine.
    assert!(start.elapsed() < std::time::Duration::from_secs(2), "took {:?}", start.elapsed());
}

/// REP of a wide character and of an ASCII one, wrapping as printing does.
#[test]
fn rep_repeats_wide_and_ascii_characters() {
    check(snap("中\x1b[2b".as_bytes(), 4, 2), "|中›中›|\\\n|中›··|\ncursor 2,1 visible block");
    check(snap(b"ab\x1b[2b\x1b[1b", 4, 2), "|abbb|\\\n|b···|\ncursor 1,1 visible block");
    // Far more than a screenful: the same screen and cursor as printing
    // the character that many times.
    for (cols, rows, ch, n) in [(3, 2, "x", 65535), (7, 3, "x", 1000), (5, 2, "中", 999), (4, 3, "中", 1001)] {
        let mut many = ch.repeat(n + 1);
        many.insert_str(0, "\x1b[?7h");
        let rep = format!("{ch}\x1b[{n}b");
        assert_eq!(snap(rep.as_bytes(), cols, rows), snap(many.as_bytes(), cols, rows), "{ch} x {n} at {cols}x{rows}");
    }
}

/// REP floods stay cheap in the modes where each print is expensive: in
/// insert mode every character shifted the row (5 s per 64 KiB of output
/// at 300x80), and without autowrap every repeat rewrote the last column
/// through the row's side table (16 s).
#[test]
fn rep_floods_stay_fast_in_insert_mode_and_without_autowrap() {
    use patter_vt::{GridSize, NoHost, TermOptions, Terminal};
    let seq = b"\x1b[9999b";
    let flood = seq.repeat(65536 / seq.len());
    let time = |cols: u16, rows: u16, setup: &[u8]| {
        let mut t = Terminal::new(GridSize::new(cols, rows), TermOptions::default());
        t.advance(setup, &mut NoHost);
        let start = std::time::Instant::now();
        t.advance(&flood, &mut NoHost);
        start.elapsed()
    };
    // A row holding as many extras as it can (a new underline colour per
    // cell), autowrap off before the last column, then a non-ASCII
    // character with one more.
    let extras = |cols: u16| {
        let mut s = Vec::new();
        for n in 0..cols as u32 + 15 {
            s.extend_from_slice(format!("\x1b[58:2::{}:{}:9mx", n & 255, n >> 8).as_bytes());
            if n + 2 == cols as u32 {
                s.extend_from_slice(b"\x1b[?7l");
            }
        }
        s.extend_from_slice("\x1b[58:2::1:1:1mé".as_bytes());
        s
    };
    // Debug builds are some 20 times slower than the release figures above.
    let limit = std::time::Duration::from_millis(if cfg!(debug_assertions) { 4000 } else { 400 });
    let (cols, rows) = (300, 80);
    let insert = time(cols, rows, b"\x1b[4hx");
    let nowrap = time(cols, rows, &extras(cols));
    // A non-ASCII character, wide or not, printed one by one: a second per
    // 64 KiB in release (as long again as the limit in debug).
    let accent = time(cols, rows, "\x1b[41mé".as_bytes());
    let wide = time(cols, rows, "中".as_bytes());
    assert!(insert < limit, "insert mode: {insert:?}");
    assert!(nowrap < limit, "no autowrap: {nowrap:?}");
    assert!(accent < limit, "é: {accent:?}");
    assert!(wide < limit, "中: {wide:?}");
}

/// REP leaves the screen that printing the character that many times
/// leaves, in every mode (insert, no autowrap, regions, origin mode, DEC
/// graphics, wide characters on odd widths, the alternate screen): random
/// cases against literal printing. A wide character on an odd width never
/// writes the last column, and REP's cut left what was there on rows that
/// literal printing scrolls out.
#[test]
fn rep_equals_printing_in_every_mode() {
    use patter_vt::{GridSize, NoHost, TermOptions, Terminal};
    check(
        snap("abcde\r\nfghij\r\nklmno\x1b[H中\x1b[65535b".as_bytes(), 5, 3),
        "|中›中›·|\\\n|中›中›·|\\\n|中›中›·|\ncursor 4,2 visible block",
    );
    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % n.max(1)
        }
    }
    let setups: &[&str] = &[
        "\x1b[4h",
        "\x1b[?7l",
        "\x1b[2;3r",
        "\x1b[1;2r",
        "\x1b[2;99r",
        "\x1b[?6h",
        "\x1b[99;1H",
        "\x1b[2;2H",
        "\x1b[1;99H",
        "\x1b[3;4H",
        "abcdefghijklmnopqrstuvwxyz",
        "中文字中文字中文",
        "\r\n",
        "\x1b(0",
        "\x1b[41m",
        "\x1b[?2027h",
        "\x1b]8;;http://x\x07",
        "\x1b[20h",
        "\x1b[?1049h",
    ];
    let chars = ["x", " ", "q", "中", "é", "👍", "\u{261d}", "─", "🇩", "\u{600}", "\u{1100}"];
    // `REP_CASES=100000 cargo test --release ... rep_equals` for a long run.
    let cases: u32 = std::env::var("REP_CASES").ok().and_then(|s| s.parse().ok()).unwrap_or(600);
    let mut seed = 9u64;
    for _ in 0..cases {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut rng = Rng(seed | 1);
        let size = GridSize::new(1 + rng.below(10) as u16, 1 + rng.below(5) as u16);
        let mut setup = String::new();
        for _ in 0..rng.below(6) {
            setup.push_str(setups[rng.below(setups.len() as u64) as usize]);
        }
        let ch = chars[rng.below(chars.len() as u64) as usize];
        let n = match rng.below(16) {
            0..=4 => 1 + rng.below(12) as usize,
            5..=10 => 1 + rng.below(200) as usize,
            11..=14 => 1 + rng.below(3000) as usize,
            _ => 65535,
        };
        let ambiguous_wide = rng.below(2) == 0;
        let start = || {
            let opts = TermOptions { scrollback_lines: 0, ambiguous_wide, ..Default::default() };
            let mut t = Terminal::new(size, opts);
            t.advance(setup.as_bytes(), &mut NoHost);
            t
        };
        // A character that was not placed (no room for a wide one) is not
        // what REP repeats: skip.
        let mut t = start();
        t.advance(b"\x1b[?2026$p", &mut NoHost);
        let before = snapshot(&t);
        t.advance(ch.as_bytes(), &mut NoHost);
        if before == snapshot(&t) {
            continue;
        }
        let run = |tail: &str| {
            let mut t = start();
            t.advance(ch.as_bytes(), &mut NoHost);
            t.advance(tail.as_bytes(), &mut NoHost);
            snapshot(&t)
        };
        // Literal printing with the cluster ended between characters, as
        // REP does (a mode query changes nothing and ends the cluster).
        let literal: String = (0..n).map(|_| format!("\x1b[?2026$p{ch}")).collect();
        let (rep, lit) = (run(&format!("\x1b[{n}b")), run(&literal));
        assert!(
            rep == lit,
            "seed {seed:#x}: {size:?} setup {setup:?} char {ch:?} x {n} (ambiguous_wide {ambiguous_wide})\nREP:\n{rep}\nliteral:\n{lit}"
        );
    }
}

/// Review (fourth): CHT at a pending wrap, as HT (`c0_esc.rs`
/// `tab_keeps_a_pending_wrap`): xterm runs the same `TabToNextStop`, which
/// leaves the wrap flag alone. The character in the last column was
/// overwritten.
#[test]
fn cht_keeps_a_pending_wrap() {
    check(snap(b"abcd\x1b[IX", 4, 2), "|abcd|\\\n|X···|\ncursor 1,1 visible block");
}
