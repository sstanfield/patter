//! The renderer at its edges (the review of 2026-12-02): a terminal left
//! in odd modes, one that draws characters wider, half a wide character
//! written over, links by the megabyte. `patter-vt` is the outer terminal,
//! as in `oracle.rs`.

use std::sync::Arc;

use patter_render_vt::color::degrade;
use patter_render_vt::{Caps, CursorState, Depth, Frame, Text, VCell, VtRenderer};
use patter_vt::{Attrs, Color, CursorShape, GridSize, Hyperlink, NoHost, TermOptions, Terminal, UnderlineStyle};

fn term(cols: usize, rows: usize) -> Terminal {
    Terminal::new(
        GridSize::new(cols as u16, rows as u16),
        TermOptions { scrollback_lines: 0, ..TermOptions::default() },
    )
}

fn row_text(t: &Terminal, r: usize) -> String {
    t.display_row(r).to_text()
}

/// A C1 control (U+0080 to U+009F) in UTF-8 at `i`.
fn c1_at(bytes: &[u8], i: usize) -> bool {
    bytes[i] == 0xc2 && bytes.get(i + 1).is_some_and(|b| (0x80..=0x9f).contains(b))
}

/// Whatever ran before pitter may have left a link open in the terminal
/// (`ls --hyperlink` interrupted, a program that died): `invalidate` says
/// "something else wrote to it", and the full draw resets SGR but not the
/// link, so every cell drawn until the first linked one carries the
/// stranger's link (the whole screen opens it on a click).
#[test]
fn a_full_draw_closes_a_link_left_open_by_others() {
    let mut outer = term(10, 2);
    outer.advance(b"\x1b]8;;http://left.open/\x1b\\", &mut NoHost);
    let mut frame = Frame::new(10, 2);
    frame.put_str(0, 0, "plain", &VCell::BLANK, 10);
    let mut r = VtRenderer::new(Caps::XTERM_256);
    r.invalidate();
    let mut out = Vec::new();
    r.render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    let row = outer.display_row(0);
    let cell = row.cell(0);
    assert_eq!(row_text(&outer, 0), "plain");
    assert_eq!(row.extra(&cell).and_then(|e| e.link.as_ref()).map(|l| l.uri.as_str()), None);
}

/// The same for the other things a program that died leaves behind and
/// that change what plain text and cursor moves do: the line-drawing
/// character set (`ESC ( 0`: every small letter a line), insert mode (each
/// character pushes the row to the right), a scroll region with origin mode
/// (rows are counted from the region's top). Neither pitter's attach
/// sequence nor the full draw ends them (tmux sends its terminal's `rmacs`,
/// `rmir` and a full-screen region first).
#[test]
fn a_full_draw_does_not_inherit_modes_left_by_others() {
    let left: [(&str, &[u8]); 3] =
        [("line drawing", b"\x1b(0"), ("insert mode", b"\x1b[4h"), ("origin mode in a region", b"\x1b[2;3r\x1b[?6h")];
    let mut wrong = Vec::new();
    for (what, bytes) in left {
        let mut outer = term(10, 3);
        outer.advance(bytes, &mut NoHost);
        // What pitter sends on attach, then the first frame.
        outer.advance(b"\x1b[22;0t\x1b[?1049h\x1b[?2004h\x1b[?1004h\x1b[>0u\x1b[?7288h\x1b[>0q", &mut NoHost);
        let mut frame = Frame::new(10, 3);
        frame.put_str(0, 0, "top", &VCell::BLANK, 10);
        frame.put_str(0, 1, "jklmnopqrs", &VCell::BLANK, 10);
        frame.put_str(0, 2, "last", &VCell::BLANK, 10);
        let mut r = VtRenderer::new(Caps::XTERM_256);
        let mut out = Vec::new();
        r.render(&frame, None, &mut out);
        outer.advance(&out, &mut NoHost);
        // A second frame changes cells in the middle of a row.
        frame.put_str(2, 1, "XY", &VCell::BLANK, 2);
        out.clear();
        r.render(&frame, None, &mut out);
        outer.advance(&out, &mut NoHost);
        let got: Vec<String> = (0..3).map(|i| row_text(&outer, i)).collect();
        if got != ["top", "jkXYnopqrs", "last"] {
            wrong.push(format!("{what}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `put_str` over the right half of a wide character (pitter's copy-mode
/// mark `[offset/history]` is written over the pane's top row): the left
/// half must become a blank, as `put_pane` does at a rectangle's edge. Left
/// as a wide cell without its spacer, the renderer draws it two cells wide
/// and never draws the text's first character.
#[test]
fn text_over_half_a_wide_character_blanks_the_other_half() {
    let mut pane = term(10, 1);
    pane.advance("中中中中中".as_bytes(), &mut NoHost);
    for caps in [Caps::PATTER, Caps::XTERM_256, Caps::BASIC] {
        let mut frame = Frame::new(10, 1);
        frame.put_pane(&pane, (0, 0), (10, 1));
        // Columns 5 to 9: column 5 is the right half of the third character.
        assert_eq!(frame.put_str(5, 0, "[0/7]", &VCell::BLANK, 5), 5);
        let mut outer = term(10, 1);
        let mut out = Vec::new();
        VtRenderer::new(caps).render(&frame, None, &mut out);
        outer.advance(&out, &mut NoHost);
        assert_eq!(row_text(&outer, 0), "中中 [0/7]", "{caps:?}");
    }
}

/// The same at the text's right end: its last cell lands on the left half
/// of a wide character, whose right half must become a blank (left as a
/// spacer with no wide cell before it, the renderer skips it and the outer
/// terminal keeps whatever it showed there).
#[test]
fn text_ending_on_half_a_wide_character_blanks_the_other_half() {
    let mut pane = term(10, 1);
    pane.advance("中中中中中".as_bytes(), &mut NoHost);
    let mut outer = term(10, 1);
    let mut r = VtRenderer::new(Caps::XTERM_256);
    // First the outer terminal shows something else in those cells.
    let mut before = Frame::new(10, 1);
    before.put_str(0, 0, "0123456789", &VCell::BLANK, 10);
    let mut out = Vec::new();
    r.render(&before, None, &mut out);
    outer.advance(&out, &mut NoHost);
    let mut frame = Frame::new(10, 1);
    frame.put_pane(&pane, (0, 0), (10, 1));
    // Columns 0 to 2: column 2 is the left half of the second character.
    assert_eq!(frame.put_str(0, 0, "abc", &VCell::BLANK, 3), 3);
    out.clear();
    r.render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    assert_eq!(row_text(&outer, 0), "abc 中中中");
}

/// `fill` cuts wide characters at its rectangle's edges the same way.
#[test]
fn a_fill_over_half_a_wide_character_blanks_the_other_half() {
    let mut pane = term(8, 1);
    pane.advance("中中中中".as_bytes(), &mut NoHost);
    let mut frame = Frame::new(8, 1);
    frame.put_pane(&pane, (0, 0), (8, 1));
    let x = VCell { text: Text::Char('x'), ..VCell::BLANK };
    frame.fill((3, 0), (2, 1), &x);
    let mut outer = term(8, 1);
    let mut out = Vec::new();
    VtRenderer::new(Caps::XTERM_256).render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    assert_eq!(row_text(&outer, 0), "中 xx 中");
}

/// An outer terminal that draws a character two cells wide where the pane
/// counted one (East Asian Ambiguous, an emoji the pane's Unicode tables
/// do not know as wide) and gets it in its last column wraps it: the
/// character lands on the next row, over cells the renderer believes
/// untouched and never draws again. A width disagreement must stay in its
/// row.
#[test]
fn a_wider_character_in_the_last_column_stays_in_its_row() {
    let opts = TermOptions { scrollback_lines: 0, ambiguous_wide: true, ..TermOptions::default() };
    let mut outer = Terminal::new(GridSize::new(6, 3), opts);
    let mut frame = Frame::new(6, 3);
    frame.put_str(0, 0, "abcde±", &VCell::BLANK, 6);
    frame.put_str(0, 1, "second", &VCell::BLANK, 6);
    frame.put_str(0, 2, "third", &VCell::BLANK, 6);
    let mut r = VtRenderer::new(Caps::XTERM_256);
    let mut out = Vec::new();
    r.render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    // The first frame draws row 1 after row 0, which hides the damage; a
    // later change of the last column alone does not.
    assert_eq!(row_text(&outer, 1), "second");
    *frame.cell_mut(5, 0) = VCell { text: Text::Char('§'), ..VCell::BLANK };
    out.clear();
    r.render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    assert_eq!(row_text(&outer, 1), "second", "the next row was written over");
    assert_eq!(row_text(&outer, 2), "third");
}

/// The same in the bottom right cell: the outer terminal scrolls, and every
/// row of every pane is then one row off until something redraws it.
#[test]
fn a_wider_character_in_the_bottom_right_cell_does_not_scroll_the_screen() {
    let opts = TermOptions { scrollback_lines: 0, ambiguous_wide: true, ..TermOptions::default() };
    let mut outer = Terminal::new(GridSize::new(6, 3), opts);
    let mut frame = Frame::new(6, 3);
    frame.put_str(0, 0, "first", &VCell::BLANK, 6);
    frame.put_str(0, 1, "second", &VCell::BLANK, 6);
    frame.put_str(0, 2, "third", &VCell::BLANK, 6);
    let mut r = VtRenderer::new(Caps::XTERM_256);
    let mut out = Vec::new();
    r.render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    *frame.cell_mut(5, 2) = VCell { text: Text::Char('±'), ..VCell::BLANK };
    out.clear();
    r.render(&frame, None, &mut out);
    outer.advance(&out, &mut NoHost);
    assert_eq!(row_text(&outer, 0), "first", "the screen scrolled");
    assert_eq!(row_text(&outer, 1), "second");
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
    fn chance(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

const UNDERLINES: [UnderlineStyle; 6] = [
    UnderlineStyle::None,
    UnderlineStyle::Single,
    UnderlineStyle::Double,
    UnderlineStyle::Curly,
    UnderlineStyle::Dotted,
    UnderlineStyle::Dashed,
];

fn random_color(rng: &mut Rng) -> Color {
    match rng.below(4) {
        0 => Color::DEFAULT,
        1 => Color::indexed(rng.below(16) as u8),
        2 => Color::indexed(rng.below(256) as u8),
        _ => Color::rgb(rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8),
    }
}

fn random_caps(rng: &mut Rng) -> Caps {
    Caps {
        depth: [Depth::True, Depth::C256, Depth::C16][rng.below(3) as usize],
        underline_styles: rng.chance(2),
        underline_color: rng.chance(2),
        overline: rng.chance(2),
        hyperlinks: rng.chance(2),
        sync: rng.chance(2),
        same_widths: rng.chance(2),
    }
}

/// Writes `cell` at `c`, `r`, keeping wide pairs whole: the other half of
/// a pair it cuts becomes a blank that keeps nothing.
fn put(f: &mut Frame, c: usize, r: usize, cell: VCell) {
    if f.cell(c, r).spacer && c > 0 {
        *f.cell_mut(c - 1, r) = VCell::BLANK;
    }
    if f.cell(c, r).wide && c + 1 < f.cols() {
        *f.cell_mut(c + 1, r) = VCell::BLANK;
    }
    *f.cell_mut(c, r) = cell;
}

fn put_wide(f: &mut Frame, c: usize, r: usize, ch: char, style: &VCell) {
    put(f, c, r, VCell { text: Text::Char(ch), wide: true, ..style.clone() });
    put(f, c + 1, r, VCell { text: Text::Empty, spacer: true, ..style.clone() });
    // `put` at c + 1 saw the wide cell just written at c and no spacer: fine.
    f.cell_mut(c, r).wide = true;
}

/// One random change to `f`: runs of styled text with wide characters at
/// any column (the last pair of columns too), single halves of wide
/// characters overwritten, clusters, blanks with and without backgrounds,
/// whole rows cleared, rows shifted (a scroll).
fn mutate(rng: &mut Rng, f: &mut Frame, links: &[Arc<Hyperlink>]) {
    let (cols, rows) = (f.cols(), f.rows());
    let style = VCell {
        fg: random_color(rng),
        bg: if rng.chance(3) { random_color(rng) } else { Color::DEFAULT },
        attrs: if rng.chance(2) {
            let mut a = Attrs((rng.next() as u16) & ((1 << 11) - 1));
            a.set_underline(UNDERLINES[rng.below(6) as usize]);
            a.0
        } else {
            0
        },
        underline_color: if rng.chance(3) { random_color(rng) } else { Color::DEFAULT },
        link: if rng.chance(4) { Some(links[rng.below(links.len() as u64) as usize].clone()) } else { None },
        ..VCell::BLANK
    };
    let r = rng.below(rows as u64) as usize;
    match rng.below(12) {
        // A row cleared.
        0 => {
            for c in 0..cols {
                *f.cell_mut(c, r) = VCell::BLANK;
            }
        }
        // The rows from `r` move up one (a scroll); the last becomes blank.
        1 => {
            for y in r..rows - 1 {
                for c in 0..cols {
                    let below = f.cell(c, y + 1).clone();
                    *f.cell_mut(c, y) = below;
                }
            }
            for c in 0..cols {
                *f.cell_mut(c, rows - 1) = VCell::BLANK;
            }
        }
        // One cell alone (often half of a wide character).
        2 => {
            let c = rng.below(cols as u64) as usize;
            put(f, c, r, VCell { text: Text::Char('x'), ..style });
        }
        // A wide character in the last two columns.
        3 if cols >= 2 => put_wide(f, cols - 2, r, '中', &style),
        // The tail of the row from some column, ending at the last column.
        4 => {
            let from = rng.below(cols as u64) as usize;
            for c in from..cols {
                put(f, c, r, VCell { text: Text::Char('t'), ..style.clone() });
            }
        }
        // A run from some column.
        _ => {
            let mut c = rng.below(cols as u64) as usize;
            for _ in 0..1 + rng.below(20) {
                if c >= cols {
                    break;
                }
                match rng.below(8) {
                    0 | 1 if c + 1 < cols => {
                        put_wide(f, c, r, ['中', '文', '😀'][rng.below(3) as usize], &style);
                        c += 2;
                        continue;
                    }
                    2 => put(f, c, r, VCell { text: Text::Cluster("e\u{301}\u{302}".into()), ..style.clone() }),
                    3 => put(f, c, r, VCell { text: Text::Empty, ..style.clone() }),
                    4 => put(f, c, r, VCell { text: Text::Char(' '), ..style.clone() }),
                    5 => put(
                        f,
                        c,
                        r,
                        VCell {
                            text: Text::Char(['\u{85}', '\u{1b}', '\u{7}', 'é'][rng.below(4) as usize]),
                            ..style.clone()
                        },
                    ),
                    _ => {
                        put(f, c, r, VCell { text: Text::Char((b'a' + rng.below(26) as u8) as char), ..style.clone() })
                    }
                }
                c += 1;
            }
        }
    }
}

fn is_control(c: char) -> bool {
    c < ' ' || ('\u{7f}'..='\u{9f}').contains(&c)
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !is_control(*c)).collect()
}

/// `outer` shows `frame` as `caps` allow (as `oracle.rs` checks it).
fn check(outer: &Terminal, frame: &Frame, caps: Caps, cursor: Option<CursorState>, what: &str) {
    for r in 0..frame.rows() {
        let row = outer.display_row(r);
        for c in 0..frame.cols() {
            let f = frame.cell(c, r);
            let o = row.cell(c);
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
            let want = match &f.text {
                Text::Empty => String::from(" "),
                Text::Char(ch) if is_control(*ch) => String::from("\u{fffd}"),
                Text::Char(ch) => ch.to_string(),
                Text::Cluster(s) => s.to_string(),
            };
            assert_eq!(got, want, "{at}");
            let mut a = Attrs(f.attrs);
            if !caps.overline {
                a.set(Attrs::OVERLINE, false);
            }
            if !caps.underline_styles && a.underline() != UnderlineStyle::None {
                a.set_underline(UnderlineStyle::Single);
            }
            assert_eq!(o.attrs.0 & Attrs::SGR_MASK, a.0, "{at}");
            assert_eq!(o.bg, degrade(f.bg, caps.depth), "{at}");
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
            let want_link = if caps.hyperlinks { f.link.as_ref().map(|l| clean(&l.uri)) } else { None };
            assert_eq!(link, want_link, "{at}");
        }
    }
    let cur = outer.cursor();
    match cursor {
        Some(c) => {
            assert!(cur.visible, "{what}: cursor hidden");
            assert_eq!((cur.col, cur.row), (c.col, c.row), "{what}: cursor");
            // Unstyled: the outer terminal's own (a steady block, here).
            let want = if c.styled { (c.shape, c.blinking) } else { (CursorShape::Block, false) };
            assert_eq!((cur.shape, cur.blinking), want, "{what}: cursor shape and blinking");
        }
        None => assert!(!cur.visible, "{what}: cursor shown"),
    }
}

/// Random capabilities, random sizes, frames that differ a little or a
/// lot, resizes and invalidations in between: after every frame the outer
/// terminal shows it exactly, nothing is left open (link, SGR), the screen
/// never scrolled, and no control from a cell or a link got through.
#[test]
fn random_frames_caps_and_resizes_show_exactly() {
    let links: Vec<Arc<Hyperlink>> = vec![
        Arc::new(Hyperlink { id: None, uri: String::from("https://a.example/") }),
        Arc::new(Hyperlink {
            id: Some(String::from("x:1;y")),
            uri: String::from("file:///tmp/\u{1b}]evil\u{7}\u{9c}"),
        }),
        Arc::new(Hyperlink { id: Some(String::from("same")), uri: String::from("https://b.example/?q=1;2") }),
        Arc::new(Hyperlink { id: Some(String::from("same")), uri: String::from("https://c.example/") }),
    ];
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for round in 0..150 {
        let caps = random_caps(&mut rng);
        let (mut cols, mut rows) = (1 + rng.below(30) as usize, 1 + rng.below(8) as usize);
        let mut outer = Terminal::new(
            GridSize::new(cols as u16, rows as u16),
            TermOptions { scrollback_lines: 50, ..TermOptions::default() },
        );
        let mut r = VtRenderer::new(caps);
        let mut frame = Frame::new(cols, rows);
        for step in 0..60 {
            let what = format!("round {round} step {step} {cols}x{rows} {caps:?}");
            if rng.chance(15) {
                // The client's terminal is resized: the server composes a
                // frame of the new size (the renderer sees the size change).
                cols = 1 + rng.below(30) as usize;
                rows = 1 + rng.below(8) as usize;
                outer.resize(GridSize::new(cols as u16, rows as u16));
                frame = Frame::new(cols, rows);
                r.invalidate();
            } else if rng.chance(25) {
                // Something else writes to the terminal: no link was left
                // open for it by the last frame.
                outer.advance(b"\x1b[HZ", &mut NoHost);
                let z = outer.display_row(0).cell(0);
                assert!(outer.display_row(0).extra(&z).is_none_or(|e| e.link.is_none()), "{what}: a link left open");
                outer.advance(b"\x1b[31;4mjunk\r\n\r\n\r\njunk", &mut NoHost);
                r.invalidate();
            }
            for _ in 0..rng.below(5) {
                mutate(&mut rng, &mut frame, &links);
            }
            let cursor = (!rng.chance(3)).then(|| CursorState {
                col: rng.below(cols as u64) as usize,
                row: rng.below(rows as u64) as usize,
                shape: [CursorShape::Block, CursorShape::Bar, CursorShape::Underline][rng.below(3) as usize],
                blinking: rng.chance(2),
                styled: !rng.chance(4),
            });
            let history = outer.line_count();
            let mut out = Vec::new();
            r.render(&frame, cursor, &mut out);
            outer.advance(&out, &mut NoHost);
            check(&outer, &frame, caps, cursor, &what);
            let after_junk = out.windows(4).any(|w| w == b"\x1b[2J");
            assert!(after_junk || outer.line_count() == history, "{what}: the outer terminal scrolled");
            assert!(!out.contains(&0x07) && !(0..out.len()).any(|i| c1_at(&out, i)), "{what}: a control got through");
            assert!(!outer.modes().synchronized_output, "{what}: synchronized output left on");
            // An unchanged frame sends nothing.
            out.clear();
            r.render(&frame, cursor, &mut out);
            assert!(out.is_empty(), "{what}: {:?}", String::from_utf8_lossy(&out));
        }
    }
}

/// The cost of one frame at its worst. Without links a cell costs its
/// move, its SGR and its text: some 200 bytes, a megabyte or five for a
/// large screen. A link is written whole each time it opens, and a program
/// can make it 4 KiB long (the core's OSC limit) and different in every
/// cell with a few bytes per row of its own output (the first row written
/// once, then scrolled: each line feed changes every cell). One frame must
/// not be tens of megabytes for a client whose backlog is bounded at one.
#[test]
fn links_do_not_multiply_a_frame() {
    let (cols, rows) = (120, 40);
    let mut frame = Frame::new(cols, rows);
    let links: Vec<Arc<Hyperlink>> = (0..2)
        .map(|i| Arc::new(Hyperlink { id: None, uri: format!("https://example.com/{i}/{}", "x".repeat(4000)) }))
        .collect();
    for r in 0..rows {
        for c in 0..cols {
            let link = Some(links[(r + c) % 2].clone());
            *frame.cell_mut(c, r) = VCell { text: Text::Char('a'), link, ..VCell::BLANK };
        }
    }
    let mut out = Vec::new();
    VtRenderer::new(Caps::PATTER).render(&frame, None, &mut out);
    let per_cell = out.len() / (cols * rows);
    assert!(out.len() < 4 << 20, "{} bytes for one frame of {cols}x{rows}: {per_cell} a cell", out.len());
}

/// The same without links, for the record: every cell its own colors,
/// attributes and a cluster as long as the core keeps (64 bytes), to a
/// terminal that needs a cursor move after each.
#[test]
fn a_frame_at_its_worst_without_links_is_bounded() {
    let (cols, rows) = (300, 80);
    let mut frame = Frame::new(cols, rows);
    let cluster: String = std::iter::once('e').chain(std::iter::repeat_n('\u{301}', 31)).collect();
    assert!(cluster.len() <= 64);
    for r in 0..rows {
        for c in 0..cols {
            let n = (r * cols + c) as u8;
            let mut a = Attrs(if (r + c) % 2 == 0 { (1 << 11) - 1 } else { 0 });
            a.set_underline(if (r + c) % 2 == 0 { UnderlineStyle::Curly } else { UnderlineStyle::None });
            *frame.cell_mut(c, r) = VCell {
                text: Text::Cluster(cluster.as_str().into()),
                fg: Color::rgb(n, 255 - n, 200),
                bg: Color::rgb(255 - n, n, 100),
                attrs: a.0,
                underline_color: Color::rgb(n, n, 255),
                ..VCell::BLANK
            };
        }
    }
    let mut out = Vec::new();
    VtRenderer::new(Caps { same_widths: false, ..Caps::PATTER }).render(&frame, None, &mut out);
    let per_cell = out.len() / (cols * rows);
    assert!(per_cell < 200, "{per_cell} bytes a cell");
}

/// The fourth review's Later list: the cursor's style was sent again with
/// every frame drawn without synchronized output (hiding the cursor
/// while drawing forgot what was sent), and a pane's program that never
/// chose a style replaced the outer terminal's own with a blinking block
/// (`CSI 1 q`). The style is now sent when it changes, and an unstyled
/// cursor is the outer terminal's own (`CSI 0 q`).
#[test]
fn the_cursor_style_is_sent_once_and_left_alone_unless_chosen() {
    let styles = |b: &[u8]| -> Vec<String> {
        let s = String::from_utf8_lossy(b);
        s.match_indices(" q").map(|(i, _)| s[..i].rsplit('\x1b').next().unwrap_or("").to_string()).collect()
    };
    for caps in [Caps::XTERM_256, Caps::BASIC, Caps::PATTER] {
        let mut pane = term(10, 2);
        let mut r = VtRenderer::new(caps);
        let mut frame = Frame::new(10, 2);
        let mut sent = Vec::new();
        for (i, text) in ["a", "ab", "abc", "\x1b[5 qabcd", "abcde", "\x1b[0 qx"].iter().enumerate() {
            pane.advance(text.as_bytes(), &mut NoHost);
            frame.put_pane(&pane, (0, 0), (10, 2));
            let cursor = patter_render_vt::pane_cursor(&pane, (0, 0));
            let mut out = Vec::new();
            r.render(&frame, cursor, &mut out);
            assert!(!out.is_empty(), "{caps:?} frame {i}");
            sent.extend(styles(&out));
        }
        // The default first, the bar when the program chose it, the
        // default again after `CSI 0 q`: nothing more.
        assert_eq!(sent, ["[0", "[5", "[0"], "{caps:?}");
    }
}
