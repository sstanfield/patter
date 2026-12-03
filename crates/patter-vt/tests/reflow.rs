//! Reflow (`PLAN.md` 3.7, M8 acceptance): shrinking then growing the width
//! gives back the original logical lines, cell for cell (text, colors,
//! attributes, links), and the cursor; on random content.

mod common;
use common::*;
use patter_vt::{Anchor, Attrs, CellText, GridSize, NoHost, Selection, SelectionKind, TermOptions, Terminal};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "hello",
    "world",
    " ",
    "  ",
    "a",
    "xyz",
    "中文",
    "字",
    "e\u{301}",
    "👍",
    "🇺🇸",
    "\x1b[31m",
    "\x1b[44m",
    "\x1b[1;4m",
    "\x1b[m",
    "\x1b[38;2;1;2;3m",
    "\x1b[4:3;58;5;9m",
    "\x1b]8;;http://x\x07",
    "\x1b]8;;\x07",
    "\x1b[K",
    "\r\n",
    "\r\n",
    "\r\n\r\n",
    "0123456789",
];

/// A logical line: its cells (trailing blanks left out) and the background
/// those blanks had (its fill).
type Line = (Vec<C>, String);

/// One cell of a logical line: its text and everything else it carries.
#[derive(Debug, PartialEq)]
struct C {
    text: String,
    fg: String,
    bg: String,
    attrs: u16,
    link: Option<String>,
    underline: String,
}

/// The logical lines of the primary screen (scrollback, then the grid):
/// soft-wrapped rows joined, spacers and wrap padding left out, trailing
/// blank cells trimmed and their background kept as the line's fill.
fn logical_lines(t: &Terminal) -> Vec<Line> {
    let s = t.primary_screen();
    let rows: Vec<_> = s.scrollback().iter().chain(s.rows()).collect();
    let default = format!("{:?}", patter_vt::Color::DEFAULT);
    let mut lines: Vec<Line> = vec![(Vec::new(), default.clone())];
    for row in &rows {
        let mut n = row.len();
        if row.wrapped() && n > 0 && row.cell(n - 1).attrs.has(Attrs::WRAP_PAD) {
            n -= 1;
        }
        let (line, fill) = lines.last_mut().unwrap();
        if !row.wrapped() {
            // The fill: the background of a blank last cell.
            *fill = row
                .cells()
                .last()
                .filter(|c| c.ch.is_empty() && c.attrs.0 == 0 && c.extra == 0)
                .map_or(default.clone(), |c| format!("{:?}", c.bg));
        }
        for cell in &row.cells()[..n] {
            if cell.is_spacer() {
                continue;
            }
            let text = match row.text_of(cell.ch) {
                CellText::Empty => String::new(),
                CellText::Char(c) => c.to_string(),
                CellText::Cluster(t) => t.to_string(),
            };
            let extra = row.extra(cell);
            line.push(C {
                text,
                fg: format!("{:?}", cell.fg),
                bg: format!("{:?}", cell.bg),
                attrs: cell.attrs.0 & Attrs::SGR_MASK,
                link: extra.and_then(|e| e.link.as_ref()).map(|l| l.uri.clone()),
                underline: format!("{:?}", extra.map(|e| e.underline_color)),
            });
        }
        if !row.wrapped() {
            lines.push((Vec::new(), default.clone()));
        }
    }
    let blank = |c: &C| c.text.is_empty() && c.attrs == 0 && c.link.is_none() && c.underline == "None";
    for (l, _) in &mut lines {
        while l.last().is_some_and(blank) {
            l.pop();
        }
    }
    // Empty lines at the end (blank rows below the content) are not text.
    while lines.last().is_some_and(|(l, f)| l.is_empty() && *f == default) {
        lines.pop();
    }
    lines
}

/// Compares logical lines, reporting the first one that differs.
fn same(got: &[Line], want: &[Line], what: &str) {
    let text =
        |l: &[C]| l.iter().map(|c| if c.text.is_empty() { " ".into() } else { c.text.clone() }).collect::<String>();
    for (i, ((g, gf), (w, wf))) in got.iter().zip(want).enumerate() {
        // A fill is lost when the text ends exactly at a row's end (no blank
        // cell is left to carry it); it is never wrong.
        let default = format!("{:?}", patter_vt::Color::DEFAULT);
        assert!(gf == wf || *gf == default, "line {i}'s fill {gf} for {wf} ({:?}): {what}", text(w));
        if g != w {
            let k = g.iter().zip(w).position(|(a, b)| a != b).unwrap_or(g.len().min(w.len()));
            panic!(
                "line {i} differs at cell {k}:\n got  {:?}\n want {:?}\n got cell  {:?}\n want cell {:?}\n{what}",
                text(g),
                text(w),
                g.get(k),
                w.get(k)
            );
        }
    }
    assert_eq!(got.len(), want.len(), "number of lines: {what}");
}

#[test]
fn shrink_then_grow_gives_back_the_logical_lines() {
    let runs = std::env::var("REFLOW_RUNS").ok().and_then(|s| s.parse().ok()).unwrap_or(400);
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for run in 0..runs {
        let (w, h) = (4 + rng.below(40), 1 + rng.below(12));
        let opts = TermOptions { scrollback_lines: 100_000, ..TermOptions::default() };
        let mut t = Terminal::new(GridSize::new(w as u16, h as u16), opts);
        let mut input = String::new();
        for _ in 0..rng.below(80) {
            input.push_str(PIECES[rng.below(PIECES.len())]);
        }
        t.advance(input.as_bytes(), &mut NoHost);
        let before = logical_lines(&t);
        let cursor = t.cursor();
        // A cursor past the end of its line's text (after an erase) is
        // clamped in a narrower row and cannot get its distance back: only
        // its row is kept then.
        let past_text = {
            let row = t.screen().row(cursor.row);
            let text_end = row
                .cells()
                .iter()
                .rposition(|c| !c.ch.is_empty() || c.attrs.0 & Attrs::SGR_MASK != 0 || c.extra != 0)
                .map_or(0, |i| i + 1);
            cursor.col > text_end
        };
        // Narrower (at least two columns: one cannot hold a wide character),
        // possibly shorter or taller, then back.
        let narrow = GridSize::new(2 + rng.below(w - 1) as u16, 1 + rng.below(12) as u16);
        t.resize(narrow);
        let mid = logical_lines(&t);
        t.resize(GridSize::new(w as u16, h as u16));
        let after = logical_lines(&t);
        let what = format!("run {run}: {w}x{h} -> {narrow:?} -> back, input {input:?}");
        same(&mid, &before, &format!("narrowed: {what}"));
        same(&after, &before, &what);
        let c = t.cursor();
        if past_text {
            assert_eq!(c.row, cursor.row, "cursor row: {what}");
        } else {
            assert_eq!((c.row, c.col, c.wrap_pending), (cursor.row, cursor.col, cursor.wrap_pending), "cursor: {what}");
        }
    }
}

/// The cursor keeps its place in the text through a reflow: after a shell
/// prompt and some typing, narrowing puts it after the same character.
#[test]
fn the_cursor_keeps_its_place_in_the_text() {
    let mut t = term(10, 3);
    t.advance(b"$ echo hello", &mut NoHost);
    // "$ echo hel" + "lo": the cursor after "lo".
    check(patter_vt::debug::snapshot(&t), "|$ echo hel|\\\n|lo········|\n|··········|\ncursor 2,1 visible block");
    t.resize(GridSize::new(5, 3));
    check(patter_vt::debug::snapshot(&t), "|$ ech|\\\n|o hel|\\\n|lo···|\ncursor 2,2 visible block");
    t.advance(b"!", &mut NoHost);
    t.resize(GridSize::new(20, 3));
    check(
        patter_vt::debug::snapshot(&t),
        "|$ echo hello!·······|\n|····················|\n|····················|\ncursor 13,0 visible block",
    );
}

/// The alternate screen is not reflowed (full-screen programs redraw), but
/// the primary screen behind it is, with its saved cursor.
#[test]
fn the_alternate_screen_is_not_reflowed_but_the_primary_is() {
    let mut t = term(6, 2);
    t.advance(b"abcdefgh\x1b[?1049h\x1b[HALTERN", &mut NoHost);
    t.resize(GridSize::new(3, 2));
    check(patter_vt::debug::snapshot(&t), "|ALT|\n|···|\ncursor 2,0 visible block");
    t.advance(b"\x1b[?1049l", &mut NoHost);
    // "abcdef" + "gh" rewrapped at three: "abc", "def", "gh"; the saved
    // cursor (after "gh") came along.
    check(patter_vt::debug::snapshot(&t), "|def|\\\n|gh·|\ncursor 2,1 visible block");
}

/// A one-row line whose text fits the new width is kept, not rebuilt: its
/// `RowId` (and so the renderer's cache of it) survives the resize; a line
/// that has to wrap again is new.
#[test]
fn rows_that_fit_keep_their_identity() {
    let mut t = term(10, 4);
    t.advance(b"short\r\nlong line!\r\n", &mut NoHost);
    let ids: Vec<_> = t.screen().rows().map(|r| r.id()).collect();
    t.resize(GridSize::new(8, 4));
    assert_eq!(t.screen().row(0).id(), ids[0], "\"short\" fits in 8: kept");
    assert_ne!(t.screen().row(1).id(), ids[1], "\"long line!\" wraps: rebuilt");
    check(patter_vt::debug::snapshot(&t), "|short···|\n|long lin|\\\n|e!······|\n|········|\ncursor 0,3 visible block");
}

/// Without scrollback, rows pushed above the screen by narrowing are gone;
/// the rest still wraps and the cursor stays with its text.
#[test]
fn without_scrollback_rows_above_the_screen_are_dropped() {
    let opts = TermOptions { scrollback_lines: 0, ..TermOptions::default() };
    let mut t = Terminal::new(GridSize::new(6, 2), opts);
    t.advance(b"abcdef\r\ngh", &mut NoHost);
    t.resize(GridSize::new(3, 2));
    check(patter_vt::debug::snapshot(&t), "|def|\n|gh·|\ncursor 2,1 visible block");
    assert_eq!(t.primary_screen().scrollback().len(), 0);
    t.resize(GridSize::new(6, 2));
    check(patter_vt::debug::snapshot(&t), "|def···|\n|gh····|\ncursor 2,1 visible block");
}

/// Every row of the primary screen (scrollback, then the grid), as text.
fn rows_text(t: &patter_vt::Terminal) -> Vec<String> {
    let s = t.primary_screen();
    s.scrollback().iter().chain(s.rows()).map(|r| r.to_text()).collect()
}

/// Review (2026-12-01): a wide character written with the cursor on the
/// spacer of another wide character in the last column wraps; the spacer
/// was marked as padding and a reflow then deleted the first character.
#[test]
fn wide_char_before_a_wrap_survives_reflow() {
    let mut t = term(4, 3);
    // "ab中" fills the row; CHA 4 puts the cursor on 中's spacer; 日 wraps.
    t.advance("ab中\x1b[4G日".as_bytes(), &mut NoHost);
    assert_eq!(rows_text(&t)[..2], ["ab中", "日"]);
    t.resize(GridSize::new(6, 3));
    assert_eq!(rows_text(&t)[0], "ab中日");
}

/// Review: DCH moves a padding cell into the middle of the row, where it is
/// a real empty cell; a shrink and grow dropped it (a space lost).
#[test]
fn shifted_wrap_pad_is_not_dropped_by_reflow() {
    let mut t = term(4, 3);
    t.advance("abc日\x1b[1;1H\x1b[P".as_bytes(), &mut NoHost);
    let copy = |t: &patter_vt::Terminal| {
        let at = |row: usize, col: usize| Anchor { row: t.screen().row(row).id(), col };
        let mut s = Selection::new(SelectionKind::Cells, at(0, 0));
        s.extend(at(1, 4));
        s.text(t, patter_vt::DEFAULT_WORD_SEPARATORS)
    };
    let before = copy(&t);
    t.resize(GridSize::new(3, 3));
    t.resize(GridSize::new(4, 3));
    assert_eq!(copy(&t), before);
}

/// Review: while the alternate screen (mode 47, no cursor save) is active, a
/// stale DECSC position of the primary screen held the placement up and the
/// newest primary lines were dropped.
#[test]
fn stale_saved_cursor_does_not_drop_primary_lines() {
    let mut t = term(10, 4);
    t.advance(b"\x1b7l1\r\nl2\r\nl3\r\nl4\r\nl5\r\nl6\x1b[?47h", &mut NoHost);
    t.resize(GridSize::new(10, 2));
    t.advance(b"\x1b[?47l", &mut NoHost);
    let text = rows_text(&t);
    assert!(text.iter().any(|l| l == "l6"), "{text:?}");
}

/// Review: a cursor on the spacer of a wide character that becomes a blank
/// in a one-column grid kept its old position instead of moving with it.
#[test]
fn cursor_on_spacer_placed_in_one_column() {
    let mut t = term(4, 3);
    // Lines of text, then 中 with the cursor moved back onto its spacer.
    t.advance("ab中\x1b[4G".as_bytes(), &mut NoHost);
    assert_eq!((t.cursor().row, t.cursor().col), (0, 3));
    t.resize(GridSize::new(1, 3));
    // The blank that replaced 中 is the last row; the cursor is on it.
    let c = t.cursor();
    assert_eq!((c.row, c.col), (2, 0));
}

/// One long logical line with an OSC 133 mark on every row: placing the
/// marks was a pass over all of them per cell (3 s to resize 10,000 rows).
/// The marks still land on the rows where their text starts.
#[test]
fn reflow_with_a_mark_on_every_row_of_a_long_line_is_not_quadratic() {
    let (cols, rows) = (80u16, 10_000usize);
    let build = |marks: bool| {
        // Room for every row, also after the resize: line 0 stays cell 0.
        let opts = TermOptions { scrollback_lines: 20_000, ..TermOptions::default() };
        let mut t = Terminal::new(GridSize::new(cols, 24), opts);
        let mut s = Vec::new();
        for _ in 0..rows {
            if marks {
                s.extend_from_slice(b"\x1b]133;A\x07");
            }
            s.extend(std::iter::repeat_n(b'x', cols as usize));
        }
        t.advance(&s, &mut NoHost);
        t
    };
    let time = |mut t: Terminal| {
        let start = std::time::Instant::now();
        t.resize(GridSize::new(cols - 1, 24));
        (start.elapsed(), t)
    };
    let (plain, _) = time(build(false));
    let (marked, t) = time(build(true));
    assert!(marked < plain * 10 + std::time::Duration::from_millis(100), "{marked:?} against {plain:?}");
    // Old row k started at cell 80k: now on new row floor(80k / 79).
    let marked_rows: Vec<usize> = (0..t.line_count()).filter(|&l| t.line(l).unwrap().marks().0 != 0).take(4).collect();
    assert_eq!(marked_rows, [0, 1, 2, 3]);
    let has = |l: usize| t.line(l).unwrap().marks().0 != 0;
    assert!(has(78) && has(80) && !has(79), "row 79 holds cells 6241..6320: no old row starts there");
}

/// Review (fourth): after `clear` (the prompt on the top row, nothing below
/// it, history in the scrollback) a resize that does not make the window
/// taller must leave the screen as it is. D-69 says growing brings rows
/// back from scrollback; but placement always showed "the last rows", so
/// narrowing by one column, or losing rows, filled the cleared screen
/// with the old output again and put the prompt on the bottom row
/// (Alacritty keeps the prompt where it is in both cases).
#[test]
fn a_cleared_screen_stays_cleared_when_the_window_narrows_or_shrinks() {
    let cleared = || {
        let mut t = term(10, 5);
        for i in 0..20 {
            t.advance(format!("line{i}\r\n").as_bytes(), &mut NoHost);
        }
        t.advance(b"\x1b[H\x1b[2J$ ", &mut NoHost);
        t
    };
    // One column narrower, the same height: nothing rewraps.
    let mut t = cleared();
    let history = t.screen().scrollback().len();
    t.resize(GridSize::new(9, 5));
    check(
        patter_vt::debug::snapshot(&t),
        "
        |$ ·······|
        |·········|
        |·········|
        |·········|
        |·········|
        cursor 2,0 visible block
        ",
    );
    assert_eq!(t.screen().scrollback().len(), history, "no row came back from the scrollback");
    // Two rows shorter: the blank rows below the prompt go, nothing else.
    let mut t = cleared();
    t.resize(GridSize::new(10, 3));
    check(
        patter_vt::debug::snapshot(&t),
        "
        |$ ········|
        |··········|
        |··········|
        cursor 2,0 visible block
        ",
    );
    assert_eq!(t.screen().scrollback().len(), history, "no row came back from the scrollback");
}

/// A terminal of 10 columns and 5 rows after 20 lines (`line0` to `line15`
/// in the scrollback) and a `clear`.
fn cleared() -> Terminal {
    let mut t = term(10, 5);
    for i in 0..20 {
        t.advance(format!("line{i}\r\n").as_bytes(), &mut NoHost);
    }
    t.advance(b"\x1b[H\x1b[2J", &mut NoHost);
    t
}

/// The same when the window gets wider and a wrapped line above the prompt
/// joins again: the grid starts where it did, the prompt moves up a row,
/// and nothing comes back from the scrollback.
#[test]
fn a_cleared_screen_stays_cleared_when_the_window_widens() {
    let mut t = cleared();
    t.advance(b"0123456789abcde\r\n$ ", &mut NoHost);
    let history = t.screen().scrollback().len();
    t.resize(GridSize::new(20, 5));
    check(
        patter_vt::debug::snapshot(&t),
        "
        |0123456789abcde·····|
        |$ ··················|
        |····················|
        |····················|
        |····················|
        cursor 2,1 visible block
        ",
    );
    assert_eq!(t.screen().scrollback().len(), history, "no row came back from the scrollback");
}

/// A taller window brings back as many rows as it gained (D-69), also on a
/// cleared screen: what was on the grid moves down by them.
#[test]
fn a_taller_window_brings_back_the_rows_it_gained() {
    let mut t = cleared();
    t.advance(b"$ ", &mut NoHost);
    t.resize(GridSize::new(10, 7));
    check(
        patter_vt::debug::snapshot(&t),
        "
        |line14····|
        |line15····|
        |$ ········|
        |··········|
        |··········|
        |··········|
        |··········|
        cursor 2,2 visible block
        ",
    );
    assert_eq!(t.screen().scrollback().len(), 14);
}

/// A cursor on the bottom row stays there: narrowing a full screen pushes
/// rows into the scrollback to keep it on the grid, and widening again
/// brings them back (the screen is as it was, the M8 property).
#[test]
fn a_full_screen_narrowed_and_widened_is_as_it_was() {
    let mut t = term(10, 3);
    t.advance(b"aaaaaaaa\r\nbbbbbbbb\r\ncccccccc\r\ndddddddd", &mut NoHost);
    let full = "|bbbbbbbb··|\n|cccccccc··|\n|dddddddd··|\ncursor 8,2 visible block";
    check(patter_vt::debug::snapshot(&t), full);
    assert_eq!(patter_vt::debug::scrollback_text(&t), "aaaaaaaa\n");
    // Every line is two rows at five columns; the last three are shown.
    t.resize(GridSize::new(5, 3));
    check(patter_vt::debug::snapshot(&t), "|ccc··|\n|ddddd|\\\n|ddd··|\ncursor 3,2 visible block");
    assert_eq!(patter_vt::debug::scrollback_text(&t), "aaaaa\\\naaa\nbbbbb\\\nbbb\nccccc\\\n");
    t.resize(GridSize::new(10, 3));
    check(patter_vt::debug::snapshot(&t), full);
    assert_eq!(patter_vt::debug::scrollback_text(&t), "aaaaaaaa\n");
}

/// The grid moves down only as far as the cursor needs: with the cursor in
/// the second row, a row lost at the bottom is the last one's, not the
/// first one's (as st and xterm; the program redraws on the size change).
#[test]
fn a_shorter_window_moves_the_grid_only_as_far_as_the_cursor_needs() {
    let mut t = term(3, 4);
    t.advance(b"1\r\n2\r\n3\r\n4\x1b[2;1H", &mut NoHost);
    t.resize(GridSize::new(3, 3));
    check(patter_vt::debug::snapshot(&t), "|1··|\n|2··|\n|3··|\ncursor 0,1 visible block");
    assert_eq!(patter_vt::debug::scrollback_text(&t), "");
    t.resize(GridSize::new(3, 1));
    check(patter_vt::debug::snapshot(&t), "|2··|\ncursor 0,0 visible block");
    assert_eq!(patter_vt::debug::scrollback_text(&t), "1\n");
}

/// Behind the alternate screen the primary screen is placed by the same
/// rule: a cleared one stays cleared, and one whose text reached the
/// bottom row keeps its end on the grid (nothing of it is dropped).
#[test]
fn the_primary_screen_behind_the_alternate_one_is_placed_alike() {
    let mut t = cleared();
    t.advance(b"$ \x1b[?1049h", &mut NoHost);
    let history = t.primary_screen().scrollback().len();
    t.resize(GridSize::new(9, 4));
    t.advance(b"\x1b[?1049l", &mut NoHost);
    check(
        patter_vt::debug::snapshot(&t),
        "
        |$ ·······|
        |·········|
        |·········|
        |·········|
        cursor 2,0 visible block
        ",
    );
    assert_eq!(t.screen().scrollback().len(), history, "no row came back from the scrollback");
    // Text to the bottom row, no cursor saved (mode 47): its end stays.
    let mut t = term(3, 4);
    t.advance(b"1\r\n2\r\n3\r\n4\x1b[H\x1b[?47h", &mut NoHost);
    t.resize(GridSize::new(3, 2));
    t.advance(b"\x1b[?47l", &mut NoHost);
    assert_eq!(rows_text(&t), ["1", "2", "3", "4"]);
}
