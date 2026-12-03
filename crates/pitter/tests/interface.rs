//! patter's interface in a pane (the multiplexer plan's P5): selection with
//! the mouse, copy through OSC 52, the primary selection pasted with the
//! middle button, select all, the find prompt, URLs passed on as links.
//! Driven through the outer terminal's bytes, as a user's terminal sends
//! them; what is expected is written by hand.

mod common;

use std::time::{Duration, Instant};

use common::*;
use patter_vt::{Attrs, Color};

const SH: &str = "shell = \"/bin/sh\"\n";

/// Pumps until `f` holds.
fn wait_until(t: &mut Tty, what: &str, f: impl Fn(&Tty) -> bool) {
    let until = Instant::now() + TIMEOUT;
    while !f(t) {
        assert!(Instant::now() < until, "waiting for {what}; the screen:\n{}", t.text());
        t.pump(Duration::from_millis(20));
    }
}

fn clips(t: &Tty) -> Vec<String> {
    t.host.clips.iter().map(|c| String::from_utf8_lossy(c).into_owned()).collect()
}

/// Cells `[c0, c1)` of the outer terminal's row `r` satisfy `f`.
fn cells(t: &Tty, r: usize, c0: usize, c1: usize, f: impl Fn(&patter_vt::Cell) -> bool) -> bool {
    let row = t.term.display_row(r);
    (c0..c1).all(|c| f(&row.cell(c)))
}

fn inverse(c: &patter_vt::Cell) -> bool {
    c.attrs.has(Attrs::INVERSE)
}

/// A drag selects (the cells pressed and released are in), the selection
/// shows in reverse video, goes to the primary selection on release, and to
/// the clipboard with copy (ctrl+shift+c, leader y); a middle click pastes
/// it; a click elsewhere clears it.
#[test]
fn select_copy_and_paste() {
    let srv = Server::with_config("select", SH);
    let mut t = srv.tty(&["new", "-s", "x"], (40, 8));
    t.wait_for("[x] 1:sh*");
    t.send(b"clear; echo hello world\r");
    t.wait_screen(&["hello world", "$", "", "", "", "", "", "[x] 1:sh*"]);

    // From "w" (column 7, 1-based) to "d" (column 11).
    t.send(b"\x1b[<0;7;1M\x1b[<32;9;1M\x1b[<32;11;1M\x1b[<0;11;1m");
    wait_until(&mut t, "the primary selection", |t| clips(t) == ["world"]);
    wait_until(&mut t, "reverse video", |t| cells(t, 0, 6, 11, inverse));
    assert!(cells(&t, 0, 0, 6, |c| !inverse(c)) && cells(&t, 0, 11, 20, |c| !inverse(c)));

    // Copy, by the direct chord (as kitty's protocol reports it) and by the
    // leader.
    t.send(b"\x1b[99;6u");
    wait_until(&mut t, "a copy", |t| clips(t).len() == 2);
    t.send(b"\x01y");
    wait_until(&mut t, "another copy", |t| clips(t).len() == 3);
    assert_eq!(clips(&t), ["world", "world", "world"]);

    // Backwards, across rows: both ends' cells are in.
    t.send(b"\x1b[<0;1;2M\x1b[<32;7;1M\x1b[<0;7;1m");
    wait_until(&mut t, "the backward selection", |t| clips(t).len() == 4);
    assert_eq!(clips(&t)[3], "world\n$");

    // The middle button pastes the last selection into the pane.
    t.send(b"\x1b[<0;1;1M\x1b[<32;5;1M\x1b[<0;5;1m");
    wait_until(&mut t, "hello", |t| clips(t).len() == 5);
    assert_eq!(clips(&t)[4], "hello");
    t.send(b"\x1b[<0;20;5M\x1b[<0;20;5m"); // a click: no selection
    wait_until(&mut t, "the selection cleared", |t| cells(t, 0, 0, 20, |c| !inverse(c)));
    t.send(b"echo '");
    t.send(b"\x1b[<1;3;4M\x1b[<1;3;4m");
    t.send(b"'\r");
    t.wait_screen(&["hello world", "$ echo 'hello'", "hello", "$", "", "", "", "[x] 1:sh*"]);
}

/// In the right pane of a split: a double click selects a word, a triple
/// click the line, in the pane's own cells; select all takes its
/// scrollback.
#[test]
fn words_lines_and_all_in_a_pane() {
    let srv = Server::with_config("words", SH);
    let mut t = srv.tty(&["new", "-s", "w"], (41, 10));
    t.wait_for("[w] 1:sh*");
    t.send(b"\x01%");
    t.wait_for_row(0, &format!("{:<20}│$", "$"));
    t.send(b"echo alpha beta\r");
    t.wait_for_row(1, &format!("{:<20}│alpha beta", ""));

    // "beta" is at the right pane's columns 6 to 9 (outer 28 to 31, 1-based).
    let click = b"\x1b[<0;29;2M\x1b[<0;29;2m";
    t.send(&[&click[..], &click[..]].concat());
    wait_until(&mut t, "the word", |t| clips(t) == ["beta"]);
    t.send(click);
    wait_until(&mut t, "the line", |t| clips(t).len() == 2);
    assert_eq!(clips(&t)[1], "alpha beta");
    wait_until(&mut t, "the line in reverse video", |t| cells(t, 1, 21, 41, inverse));
    assert!(cells(&t, 1, 0, 20, |c| !inverse(c)), "the left pane is not selected");

    // Select all (ctrl+shift+a): what the right pane holds, nothing of the
    // left.
    t.send(b"\x1b[97;6u");
    wait_until(&mut t, "everything", |t| clips(t).len() == 3);
    // (Blank rows at the end are in, as in patter.)
    assert_eq!(clips(&t)[2], "$ echo alpha beta\nalpha beta\n$\n\n\n\n\n\n");
}

/// The find prompt (leader /): matches in the find colours, the current
/// one apart, its number at the right; Enter goes to the older one,
/// Shift+Enter back; a match in the scrollback is scrolled to; Escape
/// closes the prompt and the status row comes back.
#[test]
fn the_find_prompt() {
    let srv = Server::with_config("find", SH);
    let mut t = srv.tty(&["new", "-s", "f"], (30, 8));
    t.wait_for("[f] 1:sh*");
    t.send(b"clear; printf 'apple\\nbanana\\napple pie\\n'\r");
    t.wait_screen(&["apple", "banana", "apple pie", "$", "", "", "", "[f] 1:sh*"]);
    t.send(b"\x01/");
    t.wait_for_row(7, "find:");
    t.send(b"apple");
    t.wait_for_row(7, &format!("{:<27}2/2", "find: apple"));
    let bg = |t: &Tty, r: usize, c0: usize, c1: usize, want: Color| cells(t, r, c0, c1, |c| c.bg == want);
    let (yellow, red) = (Color::indexed(3), Color::indexed(1));
    wait_until(&mut t, "the matches", |t| bg(t, 0, 0, 5, yellow) && bg(t, 2, 0, 5, red));
    assert!(bg(&t, 2, 5, 9, Color::DEFAULT), "only the match");
    // The cursor is in the prompt.
    assert_eq!((t.term.cursor().row, t.term.cursor().col), (7, 11));

    t.send(b"\r");
    t.wait_for_row(7, &format!("{:<27}1/2", "find: apple"));
    assert!(bg(&t, 0, 0, 5, red) && bg(&t, 2, 0, 5, yellow));
    t.send(b"\x1b[13;2u"); // shift+enter
    t.wait_for_row(7, &format!("{:<27}2/2", "find: apple"));
    t.send(b"\x7f\x7f\x7f\x7fx");
    t.wait_for_row(7, &format!("{:<20}no matches", "find: ax"));

    // Escape: the status row again, the highlights gone.
    t.send(b"\x1b");
    t.wait_for_row(7, "[f] 1:sh*");
    wait_until(&mut t, "no highlights", |t| bg(t, 0, 0, 5, Color::DEFAULT));

    // In the scrollback: the view goes there, the match a third down.
    t.send(b"clear; seq 1 40\r");
    t.wait_for_row(6, "$");
    t.send(b"\x01/17");
    t.wait_for_row(7, &format!("{:<27}1/1", "find: 17"));
    t.wait_screen(&["15", "16", "17", "18", "19", "20", "21", &format!("{:<27}1/1", "find: 17")]);
    t.send(b"\x1b");
    // Wait for the prompt to close before the next key: an ESC and a key
    // that arrive in one read are Alt and that key, typed into the prompt
    // (on a slow machine the two writes were one read).
    t.wait_for_row(7, "[f] 1:sh*");
    t.send(b"\x03"); // typing returns to the live screen
    t.wait_for_row(6, "$");
}

/// URLs in a pane's text reach the terminal as OSC 8 links, so it can
/// open them; the rest of the text has none.
#[test]
fn urls_become_links() {
    let srv = Server::with_config("links", SH);
    let mut t = srv.tty(&["new", "-s", "l"], (40, 6));
    t.wait_for("[l] 1:sh*");
    t.send(b"clear; echo 'see https://example.org/a, ok'\r");
    t.wait_for_row(0, "see https://example.org/a, ok");
    let link = |t: &Tty, c: usize| {
        let row = t.term.display_row(0);
        row.extra(&row.cell(c)).and_then(|e| e.link.as_ref().map(|l| l.uri.clone()))
    };
    wait_until(&mut t, "the link", |t| link(t, 4).is_some());
    for c in 4..25 {
        assert_eq!(link(&t, c).as_deref(), Some("https://example.org/a"), "column {c}");
    }
    assert_eq!(link(&t, 3), None);
    assert_eq!(link(&t, 25), None, "the comma is the sentence's");
}
