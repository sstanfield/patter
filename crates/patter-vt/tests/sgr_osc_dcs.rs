//! SGR (`PLAN.md` 6.5), OSC (6.6) and DCS (6.7).

mod common;
use common::*;
use patter_vt::debug::snapshot;
use patter_vt::{ClipboardKind, GridSize, Osc52, Rgb, RowMarks, TermOptions};

#[test]
fn sgr_attributes() {
    check(
        snap(
            b"\x1b[1ma\x1b[2mb\x1b[22;3mc\x1b[23;4md\x1b[24;5me\x1b[25;7mf\x1b[27;8mg\x1b[28;9mh\x1b[29;53mi\x1b[55mj",
            10,
            1,
        ),
        "
        |abcdefghij|
        cursor 9,0 visible block pending
        attrs  r0 c0 bold
        attrs  r0 c1 bold dim
        attrs  r0 c2 italic
        attrs  r0 c3 underline
        attrs  r0 c4 blink
        attrs  r0 c5 inverse
        attrs  r0 c6 hidden
        attrs  r0 c7 strike
        attrs  r0 c8 overline
        ",
    );
}

#[test]
fn sgr_rapid_blink_and_reset() {
    check(
        snap(b"\x1b[1;6;31ma\x1b[0mb\x1b[1mc\x1b[md", 4, 1),
        "|abcd|\ncursor 3,0 visible block pending\nattrs  r0 c0 bold blink fg=1\nattrs  r0 c2 bold",
    );
}

#[test]
fn sgr_underline_styles() {
    check(
        snap(b"\x1b[4:0ma\x1b[4:1mb\x1b[4:2mc\x1b[4:3md\x1b[4:4me\x1b[4:5mf\x1b[21mg\x1b[24mh", 8, 1),
        "
        |abcdefgh|
        cursor 7,0 visible block pending
        attrs  r0 c1 underline
        attrs  r0 c2 underline=double
        attrs  r0 c3 underline=curly
        attrs  r0 c4 underline=dotted
        attrs  r0 c5 underline=dashed
        attrs  r0 c6 underline=double
        ",
    );
}

#[test]
fn sgr_basic_and_bright_colors() {
    check(
        snap(b"\x1b[31;42ma\x1b[39mb\x1b[49;97mc\x1b[105md\x1b[39;49me", 5, 1),
        "
        |abcde|
        cursor 4,0 visible block pending
        attrs  r0 c0 fg=1 bg=2
        attrs  r0 c1 bg=2
        attrs  r0 c2 fg=15
        attrs  r0 c3 fg=15 bg=13
        ",
    );
}

#[test]
fn sgr_extended_colors_semicolon_and_colon_forms() {
    check(
        snap(b"\x1b[38;5;123ma\x1b[38;2;1;2;3mb\x1b[38:5:200mc\x1b[38:2::4:5:6md\x1b[38:2:7:8:9me\x1b[48;5;17mf", 6, 1),
        "
        |abcdef|
        cursor 5,0 visible block pending
        attrs  r0 c0 fg=123
        attrs  r0 c1 fg=#010203
        attrs  r0 c2 fg=200
        attrs  r0 c3 fg=#040506
        attrs  r0 c4 fg=#070809
        attrs  r0 c5 fg=#070809 bg=17
        ",
    );
}

#[test]
fn sgr_extended_color_followed_by_more_attributes() {
    check(snap(b"\x1b[38;5;1;1ma", 2, 1), "|a·|\ncursor 1,0 visible block\nattrs  r0 c0 bold fg=1");
    check(snap(b"\x1b[38;2;1;2;3;4ma", 2, 1), "|a·|\ncursor 1,0 visible block\nattrs  r0 c0 underline fg=#010203");
}

#[test]
fn sgr_malformed_extended_colors_are_ignored() {
    check(
        snap(b"\x1b[38;5ma\x1b[38;2;1;2mb\x1b[38;5;300mc\x1b[38:2:1mz", 4, 1),
        "|abcz|\ncursor 3,0 visible block pending",
    );
}

#[test]
fn sgr_underline_color() {
    check(
        snap(b"\x1b[4;58;5;9ma\x1b[58:2::1:2:3mb\x1b[59mc", 3, 1),
        "
        |abc|
        cursor 2,0 visible block pending
        attrs  r0 c0 underline ul=9
        attrs  r0 c1 underline ul=#010203
        attrs  r0 c2 underline
        ",
    );
}

#[test]
fn sgr_unknown_codes_are_ignored() {
    check(snap(b"\x1b[1;73;31ma", 2, 1), "|a·|\ncursor 1,0 visible block\nattrs  r0 c0 bold fg=1");
}

#[test]
fn osc_title() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    t.advance(b"\x1b]0;one\x07\x1b]2;two\x1b\\\x1b]1;icon\x07\x1bkthree\x1b\\", &mut h);
    assert_eq!(h.titles, ["one", "two", "three"]);
    assert_eq!(t.title(), "three");
    t.advance("\x1b]2;caf\u{e9}\x07".as_bytes(), &mut h);
    assert_eq!(t.title(), "café");
}

#[test]
fn osc_4_sets_queries_and_104_resets_the_palette() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    t.advance(b"\x1b]4;1;rgb:12/34/56;2;#abcdef\x07", &mut h);
    assert_eq!(t.palette().colors[1], Rgb::new(0x12, 0x34, 0x56));
    assert_eq!(t.palette().colors[2], Rgb::new(0xab, 0xcd, 0xef));
    assert_eq!(h.palette_changes, 1);
    t.advance(b"\x1b]4;1;?\x07\x1b]4;2;?\x1b\\", &mut h);
    assert_eq!(h.reply(), "^]4;1;rgb:1212/3434/5656\x07^]4;2;rgb:abab/cdcd/efef^[\\".replace("^]", "^[]"));
    t.advance(b"\x1b]104;1\x07", &mut h);
    assert_eq!(t.palette().colors[1], Rgb::new(0xcd, 0, 0));
    assert_eq!(t.palette().colors[2], Rgb::new(0xab, 0xcd, 0xef));
    t.advance(b"\x1b]104\x07", &mut h);
    assert_eq!(t.palette().colors[2], Rgb::new(0, 0xcd, 0));
}

#[test]
fn osc_10_11_12_and_resets() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    t.advance(b"\x1b]11;?\x07", &mut h);
    assert_eq!(h.reply(), "^[]11;rgb:0000/0000/0000\x07");
    h.replies.clear();
    t.advance(b"\x1b]10;#ffffff;#202020\x07\x1b]12;rgb:ff/00/00\x07", &mut h);
    assert_eq!(t.palette().foreground, Rgb::new(255, 255, 255));
    assert_eq!(t.palette().background, Rgb::new(0x20, 0x20, 0x20));
    assert_eq!(t.palette().cursor, Some(Rgb::new(255, 0, 0)));
    t.advance(b"\x1b]10;?;?\x1b\\", &mut h);
    assert_eq!(h.reply(), "^[]10;rgb:ffff/ffff/ffff^[\\^[]11;rgb:2020/2020/2020^[\\");
    t.advance(b"\x1b]110\x07\x1b]111\x07\x1b]112\x07", &mut h);
    assert_eq!(*t.palette(), patter_vt::Palette::default());
}

#[test]
fn osc_7_reports_the_working_directory() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    t.advance(b"\x1b]7;file://host/home/me\x07", &mut h);
    assert_eq!(h.cwd, ["file://host/home/me"]);
}

#[test]
fn osc_8_hyperlinks() {
    check(
        snap(b"a\x1b]8;id=x;https://example.com\x1b\\bc\x1b[0md\x1b]8;;\x1b\\e", 5, 1),
        "
        |abcde|
        cursor 4,0 visible block pending
        attrs  r0 c1-3 link=https://example.com
        ",
    );
}

#[test]
fn osc_52_sets_the_clipboard() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    t.advance(b"\x1b]52;c;aGVsbG8=\x07\x1b]52;p;d29ybGQ=\x1b\\\x1b]52;;YQ==\x07", &mut h);
    assert_eq!(
        h.clipboard,
        [
            (ClipboardKind::Clipboard, b"hello".to_vec()),
            (ClipboardKind::Primary, b"world".to_vec()),
            (ClipboardKind::Clipboard, b"a".to_vec())
        ]
    );
    // Invalid base64 is ignored.
    t.advance(b"\x1b]52;c;!!!\x07", &mut h);
    assert_eq!(h.clipboard.len(), 3);
}

#[test]
fn osc_52_query_is_off_by_default() {
    let mut t = term(4, 1);
    let mut h = Rec { clipboard_content: Some(b"secret".to_vec()), ..Default::default() };
    t.advance(b"\x1b]52;c;?\x07", &mut h);
    assert_eq!(h.reply(), "");

    let opts = TermOptions { osc52: Osc52::CopyPaste, ..Default::default() };
    let mut t = term_with(4, 1, opts);
    t.advance(b"\x1b]52;c;?\x07", &mut h);
    assert_eq!(h.reply(), "^[]52;c;c2VjcmV0\x07");

    let opts = TermOptions { osc52: Osc52::Off, ..Default::default() };
    let mut t = term_with(4, 1, opts);
    let mut h = Rec::default();
    t.advance(b"\x1b]52;c;aGVsbG8=\x07", &mut h);
    assert!(h.clipboard.is_empty());
}

#[test]
fn osc_52_accepts_large_payloads() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    let payload = vec![b'A'; 400_000];
    let mut s = b"\x1b]52;c;".to_vec();
    s.extend_from_slice(&payload);
    s.push(7);
    t.advance(&s, &mut h);
    assert_eq!(h.clipboard.len(), 1);
    assert_eq!(h.clipboard[0].1.len(), 300_000);
}

#[test]
fn unknown_osc_is_ignored() {
    let mut t = term(4, 1);
    t.advance(b"\x1b]9;notify\x07\x1b]777;x\x07a", &mut Rec::default());
    check(snapshot(&t), "|a···|\ncursor 1,0 visible block");
    assert!(t.stats().ignored_kinds.contains_key("OSC 9"));
}

/// OSC 133 (M9): shell integration marks on the cursor's row; they move
/// with their rows into scrollback and through a reflow, and leave with a
/// recycled row. Prompts are found from a line, and the view scrolls to one.
#[test]
fn osc_133_marks_rows_and_prompts_are_found() {
    let marks =
        |t: &patter_vt::Terminal| -> Vec<u8> { (0..t.line_count()).map(|l| t.line(l).unwrap().marks().0).collect() };
    let opts = TermOptions { scrollback_lines: 100, ..TermOptions::default() };
    let mut t = patter_vt::Terminal::new(GridSize::new(10, 3), opts);
    // Two prompts with a command each: A and B on the prompt's row, C on
    // the output's, D before the next prompt.
    let cmd = "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07out1\r\nout2\r\n\x1b]133;D;0\x07";
    t.advance(format!("{cmd}{cmd}\x1b]133;A\x07$ ").as_bytes(), &mut Rec::default());
    let (p, i, o, d) = (RowMarks::PROMPT, RowMarks::INPUT, RowMarks::OUTPUT, RowMarks::END);
    assert_eq!(marks(&t), [p | i, o, 0, d | p | i, o, 0, d | p]);
    assert_eq!(t.line_count(), 7, "four rows in scrollback");
    // From the last prompt (line 6): the one before is line 3, then 0.
    assert_eq!(t.prompt_line(6, true), Some(3));
    assert_eq!(t.prompt_line(3, true), Some(0));
    assert_eq!(t.prompt_line(0, true), None);
    assert_eq!(t.prompt_line(0, false), Some(3));
    t.scroll_to_line(3);
    assert_eq!(t.view_top(), 3);
    t.scroll_to_line(0);
    assert_eq!((t.view_top(), t.display_offset()), (0, 4));
    t.scroll_to_line(6);
    assert_eq!(t.display_offset(), 0, "a line on the live screen: the live view");
    // A reflow keeps the marks on the rows where their text starts.
    t.resize(GridSize::new(3, 3));
    let after = marks(&t);
    assert_eq!(after.iter().filter(|&&m| m & p != 0).count(), 3, "{after:?}");
    assert_eq!(t.prompt_line(t.line_count(), true).map(|l| t.line(l).unwrap().to_text()), Some(String::from("$")));
    // Unknown kinds are ignored.
    let mut t = term(4, 1);
    t.advance(b"\x1b]133;Z\x07", &mut Rec::default());
    assert_eq!(t.screen().row(0).marks(), RowMarks(0));
}

/// A recycled row (scrollback full) carries no marks over.
#[test]
fn recycled_rows_lose_their_marks() {
    let opts = TermOptions { scrollback_lines: 1, ..TermOptions::default() };
    let mut t = patter_vt::Terminal::new(GridSize::new(4, 1), opts);
    t.advance(b"\x1b]133;A\x07a\r\nb\r\nc", &mut Rec::default());
    assert!((0..t.line_count()).all(|l| t.line(l).unwrap().marks() == RowMarks(0)));
}

#[test]
fn decrqss() {
    assert_eq!(replies(b"\x1b[1;4:3;38;2;1;2;3;44m\x1bP$qm\x1b\\"), "^[P1$r0;1;4:3;38;2;1;2;3;44m^[\\");
    assert_eq!(replies(b"\x1b[91;100m\x1bP$qm\x1b\\"), "^[P1$r0;91;100m^[\\");
    assert_eq!(replies(b"\x1bP$qm\x1b\\"), "^[P1$r0m^[\\");
    assert_eq!(replies(b"\x1b[2;3r\x1bP$qr\x1b\\"), "^[P1$r2;3r^[\\");
    assert_eq!(replies(b"\x1b[5 q\x1bP$q q\x1b\\"), "^[P1$r5 q^[\\");
    assert_eq!(replies(b"\x1bP$qx\x1b\\"), "^[P0$r^[\\");
}

#[test]
fn xtgettcap() {
    // "TN" = 544E, "Co" = 436F, "RGB" = 524742, "xx" = 7878.
    assert_eq!(replies(b"\x1bP+q544E\x1b\\"), "^[P1+r544E=706174746572^[\\");
    assert_eq!(replies(b"\x1bP+q436F;524742\x1b\\"), "^[P1+r436F=323536^[\\^[P1+r524742=382F382F38^[\\");
    assert_eq!(replies(b"\x1bP+q7878\x1b\\"), "^[P0+r7878^[\\");
}

#[test]
fn other_dcs_is_consumed() {
    check(snap(b"\x1bPq#0;2;0;0;0#0~~@@vv\x1b\\x", 3, 1), "|x··|\ncursor 1,0 visible block");
}

/// The reply a host sends later for an OSC 52 query: base64, ended as the
/// query was. The host is told how (it was always ST, after a query ended
/// with BEL too; xterm ends it as the query did).
#[test]
fn osc52_reply_format() {
    use patter_vt::{ClipboardKind, Host, osc52_reply};
    assert_eq!(osc52_reply(ClipboardKind::Clipboard, b"hi!", b"\x1b\\"), b"\x1b]52;c;aGkh\x1b\\");
    assert_eq!(osc52_reply(ClipboardKind::Primary, b"", b"\x07"), b"\x1b]52;p;\x07");
    // A host that answers later, as patter's does: told how each ended.
    #[derive(Default)]
    struct Later(Vec<(ClipboardKind, &'static [u8])>);
    impl Host for Later {
        fn clipboard_load(&mut self, kind: ClipboardKind, end: &'static [u8]) -> Option<Vec<u8>> {
            self.0.push((kind, end));
            None
        }
    }
    let opts = TermOptions { osc52: Osc52::CopyPaste, ..Default::default() };
    let mut t = term_with(4, 1, opts);
    let mut h = Later::default();
    t.advance(b"\x1b]52;c;?\x07\x1b]52;p;?\x1b\\", &mut h);
    assert_eq!(h.0, [(ClipboardKind::Clipboard, &b"\x07"[..]), (ClipboardKind::Primary, &b"\x1b\\"[..])]);
}

/// DEL inside a DCS payload is dropped whether the payload arrives in one
/// read or byte by byte (the bulk path once kept it).
#[test]
fn dcs_del_is_dropped_however_the_input_is_split() {
    use patter_vt::parser::{Limits, Params, Parser, Perform};
    #[derive(Default)]
    struct P(Vec<u8>);
    impl Perform for P {
        fn print(&mut self, _: char) {}
        fn execute(&mut self, _: u8) {}
        fn csi_dispatch(&mut self, _: &Params, _: &[u8], _: u8) {}
        fn esc_dispatch(&mut self, _: &[u8], _: u8) {}
        fn osc_dispatch(&mut self, _: &[u8], _: bool) {}
        fn dcs_dispatch(&mut self, _: &Params, _: &[u8], _: u8, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }
    let input = b"\x1bPqab\x7fcd\x1b\\";
    let mut whole = P::default();
    Parser::new(Limits::default()).advance(input, &mut whole);
    let mut split = P::default();
    let mut p = Parser::new(Limits::default());
    for b in input {
        p.advance(std::slice::from_ref(b), &mut split);
    }
    assert_eq!(whole.0, b"abcd");
    assert_eq!(split.0, b"abcd");
}

/// A configuration reload (`Terminal::set_options`): colors take the new
/// configured values, except those a program set (OSC 4, 11), which keep
/// the program's; the cursor shape likewise (DECSCUSR).
#[test]
fn new_options_keep_what_programs_set() {
    let mut t = term(4, 1);
    t.advance(b"\x1b]4;1;#123456\x07\x1b]11;#010203\x07\x1b[6 q", &mut Rec::default());
    let mut opts = TermOptions::default();
    opts.palette.colors[1] = Rgb::new(9, 9, 9);
    opts.palette.colors[2] = Rgb::new(8, 8, 8);
    opts.palette.foreground = Rgb::new(7, 7, 7);
    opts.palette.background = Rgb::new(6, 6, 6);
    opts.cursor_shape = patter_vt::CursorShape::Underline;
    t.set_options(opts);
    let p = t.palette();
    assert_eq!(p.colors[1], Rgb::new(0x12, 0x34, 0x56), "set by the program");
    assert_eq!(p.colors[2], Rgb::new(8, 8, 8), "configured");
    assert_eq!(p.foreground, Rgb::new(7, 7, 7));
    assert_eq!(p.background, Rgb::new(1, 2, 3), "set by the program");
    assert_eq!(t.cursor().shape, patter_vt::CursorShape::Bar, "set by the program");
    // OSC 104 now resets to the new configured value.
    t.advance(b"\x1b]104;1\x07", &mut Rec::default());
    assert_eq!(t.palette().colors[1], Rgb::new(9, 9, 9));
}

/// A reload's scrollback size is a new terminal's: this one keeps its own
/// and says so (patter's About showed the configured one, the fourth
/// review's Later list).
#[test]
fn a_reload_keeps_the_scrollback_size() {
    let mut t =
        patter_vt::Terminal::new(GridSize::new(4, 1), TermOptions { scrollback_lines: 100, ..TermOptions::default() });
    assert_eq!(t.scrollback_lines(), 100);
    t.set_options(TermOptions { scrollback_lines: 5, ..TermOptions::default() });
    assert_eq!(t.scrollback_lines(), 100);
}

/// Erasing the screen (`clear`, Ctrl+L) erases the rows' prompt marks too:
/// output later written there is not a prompt (review, after M9).
#[test]
fn erasing_rows_erases_their_marks() {
    let opts = TermOptions { scrollback_lines: 100, ..TermOptions::default() };
    let mut t = patter_vt::Terminal::new(GridSize::new(10, 3), opts);
    t.advance(b"out0\r\n\x1b]133;A\x07$ x\r\n", &mut Rec::default());
    t.advance(b"\x1b[H\x1b[2J\x1b]133;A\x07$ \r\nfoo\r\nbar\r\nbaz", &mut Rec::default());
    let p: Vec<usize> = (0..t.line_count()).filter(|&l| t.line(l).unwrap().marks().has(RowMarks::PROMPT)).collect();
    assert_eq!(p, [0]);
    assert_eq!(t.prompt_line(4, true), Some(0));
    // ED 0 and ED 1 erase whole rows below and above the cursor too.
    let mut t = patter_vt::Terminal::new(GridSize::new(10, 3), TermOptions::default());
    t.advance(b"\x1b]133;A\x07a\r\n\x1b]133;A\x07b\r\n\x1b]133;A\x07c\x1b[2;1H\x1b[J\x1b[1J", &mut Rec::default());
    assert_eq!((0..3).map(|l| t.line(l).unwrap().marks().0).collect::<Vec<_>>(), [0, 1, 0]);
}

/// XTGETTCAP echoes a name it does not know only when it is hex: output
/// could otherwise put a command line into the shell's input (the class of
/// iTerm2's CVE-2022-45872; review, after M9).
#[test]
fn xtgettcap_does_not_echo_names_that_are_not_hex() {
    assert_eq!(replies(b"\x1bP+q\rtouch /tmp/x\r\x1b\\"), "^[P0+r^[\\");
    assert_eq!(replies(b"\x1bP+q7878;\x01\x1b\\"), "^[P0+r7878^[\\^[P0+r^[\\");
}

/// An `ESC k` title that starts with "52;" is a title, not an OSC 52: it
/// keeps the 4096-byte limit (it got OSC 52's megabyte, went to the window
/// system whole, and each `CSI 22 t` then copied it).
#[test]
fn an_esc_k_title_starting_with_52_keeps_the_osc_limit() {
    let mut t = term(10, 2);
    let mut s = Vec::from(&b"\x1bk52;"[..]);
    s.extend(std::iter::repeat_n(b'a', 1_000_000));
    s.extend_from_slice(b"\x1b\\");
    t.advance(&s, &mut Rec::default());
    assert!(t.title().len() <= 4096, "title of {} bytes", t.title().len());
    // OSC 52 itself still takes a large clipboard.
    let mut h = Rec::default();
    let mut s = Vec::from(&b"\x1b]52;c;"[..]);
    s.extend(std::iter::repeat_n(b'A', 400_000));
    s.push(7);
    t.advance(&s, &mut h);
    assert_eq!(h.clipboard.len(), 1, "a 300 KB clipboard is stored");
}

/// Review (fourth): an OSC string keeps DEL and, as UTF-8, the C1 controls
/// (the parser drops only C0), and OSC 8 stored both in the link's target
/// and id. Whoever writes a link out again (pitter's renderer: an OSC 8 to
/// the outer terminal) would send U+009C, which xterm takes as ST: the rest
/// of the "URI" is then the pane's program talking to the outer terminal
/// directly. A link with a control character is no link (the application's
/// `links::target` says the same); the title already drops them. An id is
/// only compared: its controls are stripped.
#[test]
fn osc_8_keeps_no_control_characters() {
    // (the sequence, the link of the `L` it prints: id and URI)
    type Link<'a> = Option<(Option<&'a str>, &'a str)>;
    let cases: [(&str, Link<'_>); 5] = [
        ("\x1b]8;;https://x.y/\u{9c}]52;c;aGk=\x1b\\L", None),
        ("\x1b]8;;https://x.y/\x7fz\x1b\\L", None),
        ("\x1b]8;id=a\u{9b}31mb;https://x.y/\x1b\\L", Some((Some("a31mb"), "https://x.y/"))),
        ("\x1b]8;id=a\x7f;https://x.y/\u{85}\x07L", None),
        // A link that was open ends at a refused one (as at `OSC 8 ;;`).
        ("\x1b]8;;https://ok/\x07\x1b]8;;https://x.y/\x7f\x07L", None),
    ];
    for (seq, expect) in cases {
        let mut t = term(4, 1);
        t.advance(seq.as_bytes(), &mut Rec::default());
        let row = t.screen().row(0);
        assert_eq!(row.to_text(), "L", "{seq:?}");
        let link = row.extra(&row.cell(0)).and_then(|e| e.link.clone());
        let got = link.as_ref().map(|l| (l.id.as_deref(), l.uri.as_str()));
        assert_eq!(got, expect, "{seq:?}");
    }
}

/// An OSC 8 id is kept to 256 bytes, cut at a character boundary (every
/// cell of a link holds a reference to it, and pitter writes it out again).
#[test]
fn osc_8_id_is_capped() {
    let link_id = |id: &str| {
        let mut t = term(4, 1);
        t.advance(format!("\x1b]8;id={id};https://x.y/\x07L").as_bytes(), &mut Rec::default());
        let row = t.screen().row(0);
        row.extra(&row.cell(0)).and_then(|e| e.link.clone()).and_then(|l| l.id.clone())
    };
    assert_eq!(link_id(&"a".repeat(256)), Some("a".repeat(256)));
    assert_eq!(link_id(&"a".repeat(300)), Some("a".repeat(256)));
    // 255 bytes, then a two-byte character across the limit: left out.
    assert_eq!(link_id(&format!("{}é", "a".repeat(255))), Some("a".repeat(255)));
}

/// OSC 7 with a control character (DEL, a C1 control as UTF-8; the parser
/// drops C0) is dropped, by the same rule: the value ends up in titles and
/// in the working directory of new sessions.
#[test]
fn osc_7_with_a_control_character_is_dropped() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    t.advance("\x1b]7;file://host/home/\u{9b}31mme\x07".as_bytes(), &mut h);
    t.advance(b"\x1b]7;file://host/home/\x7fme\x07", &mut h);
    assert!(h.cwd.is_empty(), "{:?}", h.cwd);
    t.advance("\x1b]7;file://host/home/h\u{e9}\x07".as_bytes(), &mut h);
    assert_eq!(h.cwd, ["file://host/home/h\u{e9}"]);
}

/// Review (fourth): OSC 52's first parameter is a set of selections, and
/// xterm (and kitty) store to each one named: `pc` is both PRIMARY and the
/// clipboard. patter took the first letter it knew and dropped the rest,
/// so `52;pc;...` never reached the clipboard.
#[test]
fn osc_52_with_two_selections_sets_both() {
    let mut t = term(4, 1);
    let mut h = Rec::default();
    t.advance(b"\x1b]52;pc;aGk=\x07", &mut h);
    assert!(h.clipboard.contains(&(ClipboardKind::Clipboard, b"hi".to_vec())), "{:?}", h.clipboard);
    assert!(h.clipboard.contains(&(ClipboardKind::Primary, b"hi".to_vec())), "{:?}", h.clipboard);
    // Once per kind, however often it is named (`s`, SELECT, is PRIMARY
    // here), in the order given; letters for cut buffers are skipped.
    let mut h = Rec::default();
    t.advance(b"\x1b]52;pscp0c;aGk=\x07", &mut h);
    assert_eq!(h.clipboard, [(ClipboardKind::Primary, b"hi".to_vec()), (ClipboardKind::Clipboard, b"hi".to_vec())]);
    // Only letters patter does not have: nothing.
    let mut h = Rec::default();
    t.advance(b"\x1b]52;q0;aGk=\x07", &mut h);
    assert!(h.clipboard.is_empty(), "{:?}", h.clipboard);
}
