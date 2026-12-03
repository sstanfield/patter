//! DEC private modes and DECRQM (`PLAN.md` 6.3).

mod common;
use common::*;
use patter_vt::debug::snapshot;
use patter_vt::{MouseEncoding, MouseTracking};

#[test]
fn decckm() {
    let mut t = term(2, 1);
    t.advance(b"\x1b[?1h", &mut Rec::default());
    assert!(t.modes().app_cursor);
    t.advance(b"\x1b[?1l", &mut Rec::default());
    assert!(!t.modes().app_cursor);
}

#[test]
fn decscnm_reverse_video_damages_everything() {
    let mut t = term(2, 2);
    t.take_damage();
    t.advance(b"\x1b[?5h", &mut Rec::default());
    assert!(t.modes().reverse_video);
    assert!(t.take_damage().all);
}

#[test]
fn decawm_off_overwrites_the_last_column() {
    check(snap(b"\x1b[?7labcdef", 4, 2), "|abcf|\n|····|\ncursor 3,0 visible block");
    // A wide character does not fit in the last column and is dropped.
    check(snap("\x1b[?7labc中".as_bytes(), 4, 1), "|abc·|\ncursor 3,0 visible block");
    check(snap(b"\x1b[?7labcdef\x1b[?7hgh", 4, 2), "|abcg|\\\n|h···|\ncursor 1,1 visible block");
}

#[test]
fn mode_12_cursor_blink() {
    let mut t = term(2, 1);
    t.advance(b"\x1b[?12h", &mut Rec::default());
    assert!(t.cursor().blinking);
    t.advance(b"\x1b[?12l", &mut Rec::default());
    assert!(!t.cursor().blinking);
}

#[test]
fn dectcem() {
    check(snap(b"\x1b[?25l", 2, 1), "|··|\ncursor 0,0 hidden block");
    check(snap(b"\x1b[?25l\x1b[?25h", 2, 1), "|··|\ncursor 0,0 visible block");
}

#[test]
fn mode_1049_saves_cursor_and_uses_a_clean_alternate_screen() {
    let mut t = term(4, 2);
    let mut h = Rec::default();
    t.advance(b"ab\x1b[1;31m\x1b[?1049hX", &mut h);
    assert!(t.modes().alt_screen);
    // The alternate screen starts cleared; the cursor position carries over.
    check(snapshot(&t), "|··X·|\n|····|\ncursor 3,0 visible block\nattrs  r0 c2 bold fg=1");
    t.advance(b"\x1b[2;1H\x1b[m\x1b[?1049lY", &mut h);
    assert!(!t.modes().alt_screen);
    check(snapshot(&t), "|abY·|\n|····|\ncursor 3,0 visible block\nattrs  r0 c2 bold fg=1");
    // The alternate screen is clean again the next time.
    t.advance(b"\x1b[?1049h", &mut h);
    check(snapshot(&t), "|····|\n|····|\ncursor 3,0 visible block");
}

#[test]
fn alternate_screen_has_no_scrollback() {
    let mut t = term(2, 2);
    t.advance(b"p\r\n\x1b[?1049h1\r\n2\r\n3\r\n4", &mut Rec::default());
    assert_eq!(t.screen().scrollback().len(), 0);
    assert_eq!(t.primary_screen().scrollback().len(), 0);
    t.advance(b"\x1b[?1049l", &mut Rec::default());
    check(snapshot(&t), "|p·|\n|··|\ncursor 0,1 visible block");
}

#[test]
fn mode_47_switches_without_clearing() {
    let mut t = term(3, 1);
    t.advance(b"\x1b[?47hA\x1b[?47lb\x1b[?47h", &mut Rec::default());
    check(snapshot(&t), "|A··|\ncursor 2,0 visible block");
}

#[test]
fn mode_1047_clears_when_leaving() {
    let mut t = term(3, 1);
    t.advance(b"\x1b[?1047hA\x1b[?1047l\x1b[?47h", &mut Rec::default());
    check(snapshot(&t), "|···|\ncursor 1,0 visible block");
}

#[test]
fn mode_1048_saves_and_restores_the_cursor() {
    check(snap(b"\x1b[1;2H\x1b[?1048h\x1b[2;3H\x1b[?1048lx", 3, 2), "|·x·|\n|···|\ncursor 2,0 visible block");
}

#[test]
fn mouse_modes() {
    let mut t = term(2, 1);
    t.advance(b"\x1b[?1000h", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::Press);
    t.advance(b"\x1b[?1002h", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::ButtonMotion);
    t.advance(b"\x1b[?1003h\x1b[?1006h", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::AnyMotion);
    assert_eq!(t.modes().mouse_encoding, MouseEncoding::Sgr);
    // Tracking is one value (xterm: `IsSM() ? mode : MOUSE_OFF`): resetting
    // any of the three turns it off, also one that was not the one set.
    // The encoding is its own value and stays.
    t.advance(b"\x1b[?1000l", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::None);
    assert_eq!(t.modes().mouse_encoding, MouseEncoding::Sgr);
    t.advance(b"\x1b[?1003h\x1b[?1003l\x1b[?1016h", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::None);
    assert_eq!(t.modes().mouse_encoding, MouseEncoding::SgrPixels);
    t.advance(b"\x1b[?1016l", &mut Rec::default());
    assert_eq!(t.modes().mouse_encoding, MouseEncoding::X10);
}

#[test]
fn unsupported_mouse_encodings_are_ignored() {
    let mut t = term(2, 1);
    t.advance(b"\x1b[?9h\x1b[?1001h\x1b[?1005h\x1b[?1015h", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::None);
    assert_eq!(t.modes().mouse_encoding, MouseEncoding::X10);
}

#[test]
fn focus_bracketed_paste_sync_grapheme_modes() {
    let mut t = term(2, 1);
    t.advance(b"\x1b[?1004;2004;2026;2027h", &mut Rec::default());
    let m = *t.modes();
    assert!(m.focus_reporting && m.bracketed_paste && m.synchronized_output && m.grapheme_clusters);
    assert!(t.is_synchronized());
    t.advance(b"\x1b[?1004;2004;2026;2027l", &mut Rec::default());
    let m = *t.modes();
    assert!(!m.focus_reporting && !m.bracketed_paste && !m.synchronized_output && !m.grapheme_clusters);
}

/// Each update that begins is counted (setting the mode again inside one
/// does not count), so a front end can time each update separately.
#[test]
fn synchronized_updates_are_counted() {
    let mut t = term(2, 1);
    assert_eq!(t.sync_updates(), 0);
    t.advance(b"\x1b[?2026h\x1b[?2026h", &mut Rec::default());
    assert_eq!(t.sync_updates(), 1);
    t.advance(b"x\x1b[?2026l\x1b[?2026hy", &mut Rec::default());
    assert_eq!(t.sync_updates(), 2);
    assert!(t.is_synchronized());
}

#[test]
fn decrqm_reports_every_mode() {
    let cases: &[(&str, &[u8], &str)] = &[
        ("1", b"\x1b[?1h", "1"),
        ("5", b"", "2"),
        ("6", b"\x1b[?6h", "1"),
        ("7", b"", "1"),
        ("12", b"", "2"),
        ("25", b"", "1"),
        ("47", b"\x1b[?47h", "1"),
        ("1047", b"", "2"),
        ("1049", b"\x1b[?1049h", "1"),
        ("1000", b"\x1b[?1000h", "1"),
        ("1002", b"\x1b[?1000h", "2"),
        ("1003", b"\x1b[?1003h", "1"),
        ("1004", b"", "2"),
        ("1006", b"\x1b[?1006h", "1"),
        ("1016", b"", "2"),
        ("2004", b"\x1b[?2004h", "1"),
        ("2026", b"\x1b[?2026h", "1"),
        ("2027", b"", "2"),
        ("7288", b"\x1b[?7288h", "1"),
        ("9", b"", "4"),
        ("1001", b"", "4"),
        ("1005", b"", "4"),
        ("1015", b"", "4"),
        ("4242", b"", "0"),
    ];
    for (mode, setup, want) in cases {
        let mut input = setup.to_vec();
        input.extend_from_slice(format!("\x1b[?{mode}$p").as_bytes());
        assert_eq!(replies(&input), format!("^[[?{mode};{want}$y"), "mode {mode}");
    }
    assert_eq!(replies(b"\x1b[4h\x1b[4$p"), "^[[4;1$y");
    assert_eq!(replies(b"\x1b[20$p"), "^[[20;2$y");
    assert_eq!(replies(b"\x1b[3$p"), "^[[3;0$y");
}

/// Key pass-through (7288, D-91): set and reset by the program, answered by
/// DECRQM, ended by RIS; permanently reset when the embedder does not allow
/// it (patter's `key_passthrough = false`).
#[test]
fn key_passthrough_mode() {
    let mut t = term(4, 2);
    t.advance(b"\x1b[?7288h", &mut Rec::default());
    assert!(t.modes().key_passthrough);
    t.advance(b"\x1b[?7288l", &mut Rec::default());
    assert!(!t.modes().key_passthrough);
    t.advance(b"\x1b[?7288h\x1bc", &mut Rec::default());
    assert!(!t.modes().key_passthrough, "RIS ends it");

    let off = patter_vt::TermOptions { key_passthrough: false, ..Default::default() };
    let mut t = term_with(4, 2, off);
    let mut rec = Rec::default();
    t.advance(b"\x1b[?7288h\x1b[?7288$p", &mut rec);
    assert!(!t.modes().key_passthrough);
    assert_eq!(rec.reply(), "^[[?7288;4$y");
}

/// XTSHIFTESCAPE (`CSI > Ps s`): 1 and 2 give Shift with the mouse to the
/// program, 0 and 3 to the terminal; RIS gives it back; plain `CSI s`
/// still saves the cursor.
#[test]
fn xtshiftescape() {
    let mut t = term(4, 2);
    for (seq, want) in [(&b"\x1b[>1s"[..], true), (b"\x1b[>0s", false), (b"\x1b[>2s", true), (b"\x1b[>3s", false)] {
        t.advance(seq, &mut Rec::default());
        assert_eq!(t.modes().shift_escape, want, "{seq:?}");
    }
    t.advance(b"\x1b[>1s\x1bc", &mut Rec::default());
    assert!(!t.modes().shift_escape, "RIS");
    check(snap(b"\x1b[2;3H\x1b[>1s\x1b[1;1H\x1b[sab\x1b[ux", 4, 2), "|xb··|\n|····|\ncursor 1,0 visible block");
}

/// Review (fourth): in xterm the mouse tracking mode is one value, and
/// resetting any of 1000, 1002, 1003 turns tracking off whatever was set
/// (`set_mousemode`: `IsSM() ? mode : MOUSE_OFF`); kitty does the same. A
/// program that sets 1000 and 1002 and resets only 1000 when it leaves
/// (enough for xterm) left patter reporting the mouse to the shell. The
/// same for the encoding: `?1006l` ends SGR-pixels too (xterm's
/// `extend_coords = 0`).
#[test]
fn resetting_any_mouse_mode_turns_tracking_off_as_in_xterm() {
    let mut t = term(2, 1);
    t.advance(b"\x1b[?1000h\x1b[?1002h\x1b[?1000l", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::None);
    t.advance(b"\x1b[?1003h\x1b[?1002l", &mut Rec::default());
    assert_eq!(t.modes().mouse, MouseTracking::None);
    t.advance(b"\x1b[?1006h\x1b[?1016h\x1b[?1006l", &mut Rec::default());
    assert_eq!(t.modes().mouse_encoding, MouseEncoding::X10);
}
