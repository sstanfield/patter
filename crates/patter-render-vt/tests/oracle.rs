//! The VT renderer against `patter-vt` as the outer terminal (the
//! multiplexer plan's P2): what the renderer writes, fed to a fresh
//! terminal of the client's size, shows the frame cell for cell (degraded
//! as the capabilities say); a sequence of differences ends where one full
//! draw of the last frame does; the corpus replayed inside a pane comes out
//! whole, for three capability sets.

use std::sync::Arc;

use patter_render_vt::color::degrade;
use patter_render_vt::{Caps, CursorState, Frame, Text, VCell, VtRenderer, pane_cursor};
use patter_vt::{Attrs, Color, CursorShape, GridSize, Hyperlink, NoHost, TermOptions, Terminal, UnderlineStyle};

/// Every SGR attribute a cell can have (bold to overline).
const ATTR_BITS: u16 = (1 << 11) - 1;

const UNDERLINES: [UnderlineStyle; 6] = [
    UnderlineStyle::None,
    UnderlineStyle::Single,
    UnderlineStyle::Double,
    UnderlineStyle::Curly,
    UnderlineStyle::Dotted,
    UnderlineStyle::Dashed,
];

const ALL_CAPS: [Caps; 3] = [Caps::PATTER, Caps::XTERM_256, Caps::BASIC];

fn term(cols: usize, rows: usize) -> Terminal {
    Terminal::new(
        GridSize::new(cols as u16, rows as u16),
        TermOptions { scrollback_lines: 0, ..TermOptions::default() },
    )
}

fn is_control(c: char) -> bool {
    c < ' ' || ('\u{7f}'..='\u{9f}').contains(&c)
}

/// The frame cell's text as the outer terminal should show it.
fn want_text(c: &VCell) -> String {
    match &c.text {
        Text::Empty => String::from(" "),
        Text::Char(ch) if is_control(*ch) => String::from("\u{fffd}"),
        Text::Char(ch) => ch.to_string(),
        Text::Cluster(s) => s.chars().map(|c| if is_control(c) { '\u{fffd}' } else { c }).collect(),
    }
}

/// Checks that `outer` shows `frame` as `caps` allow, and the cursor.
fn check(outer: &Terminal, frame: &Frame, caps: Caps, cursor: Option<CursorState>, what: &str) {
    for r in 0..frame.rows() {
        let row = outer.display_row(r);
        for c in 0..frame.cols() {
            let f = frame.cell(c, r);
            let o = if c < row.len() { row.cell(c) } else { patter_vt::Cell::DEFAULT };
            let at = format!("{what}: cell {c},{r} {f:?} vs {o:?}");
            assert_eq!(o.is_wide(), f.wide, "{at}");
            assert_eq!(o.is_spacer(), f.spacer, "{at}");
            if f.spacer {
                continue;
            }
            let got = match row.text(c) {
                patter_vt::CellText::Empty => String::from(" "),
                patter_vt::CellText::Char(ch) => ch.to_string(),
                patter_vt::CellText::Cluster(s) => s.to_string(),
            };
            assert_eq!(got, want_text(f), "{at}");
            let mut a = Attrs(f.attrs);
            if !caps.overline {
                a.set(Attrs::OVERLINE, false);
            }
            if !caps.underline_styles && a.underline() != UnderlineStyle::None {
                a.set_underline(UnderlineStyle::Single);
            }
            assert_eq!(o.attrs.0 & Attrs::SGR_MASK, a.0, "{at}");
            assert_eq!(o.bg, degrade(f.bg, caps.depth), "{at}");
            // The foreground of a blank is not seen (erasing resets it).
            let visible_fg =
                got != " " || a.0 & (Attrs::INVERSE | Attrs::UNDERLINE_MASK | Attrs::STRIKE | Attrs::OVERLINE) != 0;
            if visible_fg {
                assert_eq!(o.fg, degrade(f.fg, caps.depth), "{at}");
            }
            let extra = row.extra(&o);
            let ul = extra.map_or(Color::DEFAULT, |e| e.underline_color);
            let want_ul = if caps.underline_color && a.underline() != UnderlineStyle::None {
                degrade(f.underline_color, caps.depth)
            } else {
                Color::DEFAULT
            };
            assert_eq!(ul, want_ul, "{at}");
            let link = extra.and_then(|e| e.link.as_ref()).map(|l| l.uri.clone());
            let want_link = if caps.hyperlinks {
                f.link.as_ref().map(|l| l.uri.chars().filter(|c| !is_control(*c)).collect())
            } else {
                None
            };
            assert_eq!(link, want_link, "{at}");
        }
    }
    let cur = outer.cursor();
    match cursor {
        Some(c) => {
            assert!(cur.visible, "{what}: cursor hidden");
            assert_eq!((cur.col, cur.row), (c.col, c.row), "{what}: cursor");
            // Unstyled: the outer terminal's own (a block, here).
            let want = if c.styled { c.shape } else { CursorShape::Block };
            assert_eq!(cur.shape, want, "{what}: cursor shape");
        }
        None => assert!(!cur.visible, "{what}: cursor shown"),
    }
}

/// What the outer terminal shows, as a snapshot where an empty cell and a
/// written space look alike (they do on screen: the renderer writes a blank
/// in the middle of a row as a space, a full draw leaves it empty).
fn seen(t: &Terminal) -> String {
    patter_vt::debug::snapshot(t).replace('·', " ")
}

/// Renders `frame` with `r` and feeds the bytes to `outer`.
fn show(r: &mut VtRenderer, outer: &mut Terminal, frame: &Frame, cursor: Option<CursorState>) -> Vec<u8> {
    let mut out = Vec::new();
    r.render(frame, cursor, &mut out);
    outer.advance(&out, &mut NoHost);
    out
}

fn corpus() -> Vec<(String, Vec<u8>)> {
    let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/corpus"));
    let mut v = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "bin") {
            v.push((path.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&path).unwrap()));
        }
    }
    v.sort();
    assert!(v.len() >= 5, "{v:?}");
    v
}

/// Every recording, replayed inside a pane in chunks, drawn after each
/// chunk into one outer terminal: it always shows the pane, and ends as a
/// fresh full draw of the last frame does.
#[test]
fn the_corpus_through_the_renderer() {
    for caps in ALL_CAPS {
        for (name, data) in corpus() {
            let mut pane = term(80, 24);
            let mut outer = term(80, 24);
            let mut r = VtRenderer::new(caps);
            let mut frame = Frame::new(80, 24);
            let mut total = 0;
            for chunk in data.chunks(1500) {
                pane.advance(chunk, &mut NoHost);
                frame.clear();
                frame.put_pane(&pane, (0, 0), (80, 24));
                let cursor = pane_cursor(&pane, (0, 0));
                total += show(&mut r, &mut outer, &frame, cursor).len();
                check(&outer, &frame, caps, cursor, &format!("{name} {caps:?}"));
            }
            // One full draw of the last frame gives the same screen.
            let mut fresh = term(80, 24);
            let mut r2 = VtRenderer::new(caps);
            let cursor = pane_cursor(&pane, (0, 0));
            show(&mut r2, &mut fresh, &frame, cursor);
            assert_eq!(seen(&fresh), seen(&outer), "{name} {caps:?}");
            assert!(total > 0);
        }
    }
}

/// Two panes side by side with a divider and a status row, as pitter lays
/// them out: each pane's cells land in its rectangle.
#[test]
fn panes_compose_into_their_rectangles() {
    let mut left = term(10, 4);
    let mut right = term(9, 4);
    left.advance("left\r\n\x1b[31mred\x1b[m 中文".as_bytes(), &mut NoHost);
    right.advance(b"right\r\n\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\", &mut NoHost);
    let mut frame = Frame::new(20, 5);
    frame.put_pane(&left, (0, 0), (10, 4));
    let divider = VCell { text: Text::Char('│'), ..VCell::BLANK };
    frame.fill((10, 0), (1, 4), &divider);
    frame.put_pane(&right, (11, 0), (9, 4));
    let status = VCell { fg: Color::indexed(0), bg: Color::indexed(2), ..VCell::BLANK };
    frame.fill((0, 4), (20, 1), &status);
    frame.put_str(0, 4, "[main] 0:sh*", &status, 20);
    for caps in ALL_CAPS {
        let mut outer = term(20, 5);
        let mut r = VtRenderer::new(caps);
        let cursor = pane_cursor(&right, (11, 0));
        show(&mut r, &mut outer, &frame, cursor);
        check(&outer, &frame, caps, cursor, &format!("{caps:?}"));
        let text: Vec<String> = (0..5).map(|i| outer.display_row(i).to_text()).collect();
        assert_eq!(text[0], "left      │right");
        assert_eq!(text[1], "red 中文  │link");
        assert_eq!(text[4], "[main] 0:sh*");
        assert_eq!((outer.cursor().col, outer.cursor().row), (15, 1));
    }
}

/// A small xorshift.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

fn random_color(rng: &mut Rng) -> Color {
    match rng.below(4) {
        0 => Color::DEFAULT,
        1 => Color::indexed(rng.below(16) as u8),
        2 => Color::indexed(rng.below(256) as u8),
        _ => Color::rgb(rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8),
    }
}

/// A random frame: text, wide characters, clusters, controls, colors,
/// attributes, links; with runs so that differences are local too.
fn random_frame(rng: &mut Rng, cols: usize, rows: usize, base: &Frame) -> Frame {
    let mut f = base.clone();
    let links = [
        Arc::new(Hyperlink { id: None, uri: String::from("https://a.example/") }),
        Arc::new(Hyperlink { id: Some(String::from("x:1;y")), uri: String::from("file:///tmp/\u{1b}]evil") }),
    ];
    for _ in 0..rng.below(12) {
        let r = rng.below(rows as u64) as usize;
        let mut c = rng.below(cols as u64) as usize;
        let style = VCell {
            fg: random_color(rng),
            bg: if rng.below(3) == 0 { random_color(rng) } else { Color::DEFAULT },
            attrs: if rng.below(3) == 0 {
                let mut a = Attrs((rng.next() as u16) & ATTR_BITS);
                a.set_underline(UNDERLINES[rng.below(6) as usize]);
                a.0
            } else {
                0
            },
            underline_color: if rng.below(4) == 0 { random_color(rng) } else { Color::DEFAULT },
            link: if rng.below(5) == 0 { Some(links[rng.below(2) as usize].clone()) } else { None },
            ..VCell::BLANK
        };
        for _ in 0..rng.below(30) {
            if c >= cols {
                break;
            }
            // Never leave half a wide character.
            if f.cell(c, r).spacer && c > 0 {
                *f.cell_mut(c - 1, r) = VCell { text: Text::Empty, ..VCell::BLANK };
            }
            if f.cell(c, r).wide && c + 1 < cols {
                *f.cell_mut(c + 1, r) = VCell { text: Text::Empty, ..VCell::BLANK };
            }
            match rng.below(10) {
                0 if c + 1 < cols => {
                    if f.cell(c + 1, r).wide && c + 2 < cols {
                        *f.cell_mut(c + 2, r) = VCell { text: Text::Empty, ..VCell::BLANK };
                    }
                    *f.cell_mut(c, r) = VCell { text: Text::Char('中'), wide: true, ..style.clone() };
                    *f.cell_mut(c + 1, r) = VCell { text: Text::Empty, spacer: true, ..style.clone() };
                    c += 2;
                }
                1 => {
                    *f.cell_mut(c, r) = VCell { text: Text::Cluster("e\u{301}".into()), ..style.clone() };
                    c += 1;
                }
                2 => {
                    *f.cell_mut(c, r) = VCell { text: Text::Char('\u{9b}'), ..style.clone() };
                    c += 1;
                }
                3 => {
                    *f.cell_mut(c, r) = VCell { text: Text::Empty, ..style.clone() };
                    c += 1;
                }
                _ => {
                    let ch = (b'a' + rng.below(26) as u8) as char;
                    *f.cell_mut(c, r) = VCell { text: Text::Char(ch), ..style.clone() };
                    c += 1;
                }
            }
        }
    }
    f
}

/// Random frames one after the other: each shows exactly, and the end is
/// a full draw's.
#[test]
fn random_frames_show_exactly() {
    for caps in ALL_CAPS {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for round in 0..30 {
            let (cols, rows) = (5 + rng.below(40) as usize, 1 + rng.below(12) as usize);
            let mut outer = term(cols, rows);
            let mut r = VtRenderer::new(caps);
            let mut frame = Frame::new(cols, rows);
            for step in 0..40 {
                frame = random_frame(&mut rng, cols, rows, &frame);
                let cursor = (rng.below(3) != 0).then(|| CursorState {
                    col: rng.below(cols as u64) as usize,
                    row: rng.below(rows as u64) as usize,
                    shape: [CursorShape::Block, CursorShape::Bar, CursorShape::Underline][rng.below(3) as usize],
                    blinking: rng.below(2) == 0,
                    styled: rng.below(4) != 0,
                });
                let bytes = show(&mut r, &mut outer, &frame, cursor);
                check(&outer, &frame, caps, cursor, &format!("{caps:?} round {round} step {step}"));
                // Nothing of a pane's text reaches the outer terminal as a control.
                assert!(!bytes.windows(2).any(|w| w == [0xc2, 0x9b]), "C1 control sent");
            }
            let mut fresh = term(cols, rows);
            show(&mut VtRenderer::new(caps), &mut fresh, &frame, None);
            // Where a hidden cursor was left does not show.
            outer.advance(b"\x1b[?25l\x1b[H\x1b[0 q", &mut NoHost);
            fresh.advance(b"\x1b[H\x1b[0 q", &mut NoHost);
            assert_eq!(seen(&fresh), seen(&outer), "{caps:?} round {round}");
        }
    }
}

/// The exact bytes of small cases: the first frame clears; a change of
/// color sends only that; an unchanged frame sends nothing; a blank tail
/// is erased, not written.
#[test]
fn small_frames_send_little() {
    let mut r = VtRenderer::new(Caps::PATTER);
    let mut f = Frame::new(10, 2);
    let red = VCell { fg: Color::indexed(1), ..VCell::BLANK };
    f.put_str(0, 0, "hi", &red, 10);
    let mut out = Vec::new();
    r.render(&f, None, &mut out);
    // The first frame: the modes that would misplace or change what is
    // written are put right (G0 and ASCII, no insert mode, no origin mode,
    // no scroll region, no wrapping), an open link is closed, then the
    // pen, the cursor home, the screen cleared.
    assert_eq!(
        String::from_utf8_lossy(&out),
        "\x1b[?2026h\x0f\x1b(B\x1b[4l\x1b[?6l\x1b[r\x1b[?7l\x1b]8;;\x1b\\\x1b[0m\x1b[H\x1b[2J\x1b[31mhi\x1b[?25l\x1b[?2026l"
    );
    out.clear();
    r.render(&f, None, &mut out);
    assert!(out.is_empty(), "{:?}", String::from_utf8_lossy(&out));
    // Only the second character's color changes: one move, one SGR.
    f.cell_mut(1, 0).fg = Color::indexed(2);
    r.render(&f, None, &mut out);
    assert_eq!(String::from_utf8_lossy(&out), "\x1b[?2026h\x1b[1;2H\x1b[32mi\x1b[?2026l");
    // The text goes: erased to the end of the line.
    out.clear();
    f.clear();
    r.render(&f, None, &mut out);
    assert_eq!(String::from_utf8_lossy(&out), "\x1b[?2026h\x1b[1H\x1b[0m\x1b[K\x1b[?2026l");
}

/// Without the same widths, the cursor is placed after a wide character
/// before the next one is written; with them (patter), it is not.
#[test]
fn wide_characters_are_followed_by_a_cursor_move() {
    let mut f = Frame::new(10, 1);
    f.put_str(0, 0, "中a", &VCell::BLANK, 10);
    let mut out = Vec::new();
    VtRenderer::new(Caps::XTERM_256).render(&f, None, &mut out);
    let s = String::from_utf8_lossy(&out);
    assert!(s.contains("中\x1b[1;3Ha"), "{s:?}");
    out.clear();
    VtRenderer::new(Caps::PATTER).render(&f, None, &mut out);
    let s = String::from_utf8_lossy(&out);
    assert!(s.contains("中a"), "{s:?}");
}

/// An outer terminal that measures a character wider than the pane did
/// (ambiguous width counted as two) loses that character's neighbour at
/// most, never the rest of the row.
#[test]
fn a_width_disagreement_stays_local() {
    let mut pane = term(12, 1);
    pane.advance("a±b←cdefgh".as_bytes(), &mut NoHost);
    let mut frame = Frame::new(12, 1);
    frame.put_pane(&pane, (0, 0), (12, 1));
    let opts = TermOptions { scrollback_lines: 0, ambiguous_wide: true, ..TermOptions::default() };
    let mut outer = Terminal::new(GridSize::new(12, 1), opts);
    let mut out = Vec::new();
    VtRenderer::new(Caps::XTERM_256).render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    let text = outer.display_row(0).to_text();
    // '±' and '←' are drawn two wide there and lose the cell after them,
    // which is then rewritten at its own column.
    assert!(text.ends_with("cdefgh"), "{text:?}");
    assert_eq!(outer.display_row(0).cell(2).ch.as_char(), Some('b'), "{text:?}");
    assert_eq!(outer.display_row(0).cell(4).ch.as_char(), Some('c'), "{text:?}");
}

/// The answer to XTVERSION refines what `TERM` said (it gets through ssh
/// when `COLORTERM` does not): modern terminals have everything but the
/// same widths, xterm 24-bit colors, others stay as they were.
#[test]
fn caps_from_the_version_answer() {
    use patter_render_vt::{Caps, Depth};
    let guess = Caps::from_env("xterm-256color", "");
    assert_eq!(guess.depth, Depth::C256);
    let p = guess.refine("patter 0.3.1");
    assert_eq!(p, Caps { same_widths: false, ..Caps::PATTER });
    assert_eq!(guess.refine("kitty(0.36.4)").depth, Depth::True);
    assert_eq!(guess.refine(" WezTerm 20240203").depth, Depth::True);
    let x = guess.refine("XTerm(390)");
    assert_eq!((x.depth, x.underline_styles), (Depth::True, false));
    assert_eq!(guess.refine("tmux 3.5a"), guess);
    assert_eq!(guess.refine(""), guess);
}

/// Nothing of a link reaches the outer terminal as a control: not from its
/// target, and not from its id. The id was filtered by bytes, so a C1
/// control (U+009C, the string's end where C1 is honoured in UTF-8, as in
/// xterm; U+009B, the start of a sequence) went out as its two UTF-8
/// bytes: a pane's program closing the link's string and sending the
/// terminal a sequence of its own.
#[test]
fn a_links_id_carries_no_control() {
    let id = "a\u{9c}\u{9b}?1049l\u{1b}[2J\u{7}b\u{85}c\u{7f}d\u{90}e;f:g h";
    let link =
        Arc::new(Hyperlink { id: Some(String::from(id)), uri: String::from("https://a.example/\u{9c}\u{9b}5n") });
    let mut frame = Frame::new(10, 1);
    *frame.cell_mut(0, 0) = VCell { link: Some(link), ..VCell::styled('x', Color::DEFAULT, Color::DEFAULT, 0) };
    let mut out = Vec::new();
    VtRenderer::new(Caps::PATTER).render(&frame, None, &mut out);
    let text = String::from_utf8(out).expect("UTF-8");
    assert!(!text.chars().any(|c| ('\u{80}'..='\u{9f}').contains(&c) || c == '\u{7f}' || c == '\u{7}'), "{text:?}");
    // The link is still there, its id without what was dropped.
    assert!(text.contains("\x1b]8;id=a?1049l[2Jbcdefgh;https://a.example/5n\x1b\\x"), "{text:?}");
}
