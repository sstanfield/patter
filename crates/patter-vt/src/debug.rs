//! Text dumps of the screen, for tests, the `shim` example and `vtreplay`.
//!
//! ```text
//! |hello wor|\      text rows between '|'; '·' an empty cell; '›' the spacer of
//! |ld·······|       a wide character; a trailing '\' marks a soft-wrapped row
//! cursor 2,1 visible block
//! attrs  r0 c0-4 bold fg=1
//! ```

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::cell::{Attrs, Cell, UnderlineStyle};
use crate::modes::CursorShape;
use crate::row::{CellText, Row};
use crate::term::Terminal;

/// The active screen as text, with the cursor and an attribute map.
pub fn snapshot(term: &Terminal) -> String {
    let mut out = String::new();
    let rows: Vec<&Row> = term.screen().rows().collect();
    for row in &rows {
        push_row(&mut out, row, term.size().cols as usize);
    }
    let c = term.cursor();
    let shape = match c.shape {
        CursorShape::Block => "block",
        CursorShape::Underline => "underline",
        CursorShape::Bar => "bar",
    };
    out.push_str(&format!(
        "cursor {},{} {} {shape}{}\n",
        c.col,
        c.row,
        if c.visible { "visible" } else { "hidden" },
        if c.wrap_pending { " pending" } else { "" }
    ));
    for (r, row) in rows.iter().enumerate() {
        push_attrs(&mut out, r, row);
    }
    out
}

/// The scrollback rows as text, oldest first, one per line (trailing blanks
/// trimmed, `\` after soft-wrapped rows).
pub fn scrollback_text(term: &Terminal) -> String {
    let mut out = String::new();
    for row in term.screen().scrollback().iter() {
        out.push_str(&row.to_text());
        if row.wrapped() {
            out.push('\\');
        }
        out.push('\n');
    }
    out
}

fn push_row(out: &mut String, row: &Row, cols: usize) {
    out.push('|');
    for col in 0..cols.max(row.len()) {
        let cell = row.cell(col);
        if cell.is_spacer() {
            out.push('›');
            continue;
        }
        match row.text(col) {
            CellText::Empty => out.push('·'),
            CellText::Char(c) => out.push(c),
            CellText::Cluster(s) => out.push_str(s),
        }
    }
    out.push('|');
    if row.wrapped() {
        out.push('\\');
    }
    out.push('\n');
}

fn describe(row: &Row, cell: &Cell) -> String {
    let mut parts: Vec<String> = Vec::new();
    let a = cell.attrs;
    for (flag, name) in [
        (Attrs::BOLD, "bold"),
        (Attrs::DIM, "dim"),
        (Attrs::ITALIC, "italic"),
        (Attrs::BLINK, "blink"),
        (Attrs::INVERSE, "inverse"),
        (Attrs::HIDDEN, "hidden"),
        (Attrs::STRIKE, "strike"),
        (Attrs::OVERLINE, "overline"),
    ] {
        if a.has(flag) {
            parts.push(String::from(name));
        }
    }
    match a.underline() {
        UnderlineStyle::None => {}
        UnderlineStyle::Single => parts.push(String::from("underline")),
        u => parts.push(format!("underline={}", format!("{u:?}").to_lowercase())),
    }
    if !cell.fg.is_default() {
        parts.push(format!("fg={:?}", cell.fg));
    }
    if !cell.bg.is_default() {
        parts.push(format!("bg={:?}", cell.bg));
    }
    if let Some(e) = row.extra(cell) {
        if !e.underline_color.is_default() {
            parts.push(format!("ul={:?}", e.underline_color));
        }
        if let Some(l) = &e.link {
            parts.push(format!("link={}", l.uri));
        }
    }
    parts.join(" ")
}

fn push_attrs(out: &mut String, r: usize, row: &Row) {
    let mut run: Option<(usize, usize, String)> = None;
    let flush = |out: &mut String, run: &mut Option<(usize, usize, String)>| {
        if let Some((a, b, d)) = run.take() {
            if a == b {
                out.push_str(&format!("attrs  r{r} c{a} {d}\n"));
            } else {
                out.push_str(&format!("attrs  r{r} c{a}-{b} {d}\n"));
            }
        }
    };
    for col in 0..row.len() {
        let d = describe(row, &row.cell(col));
        match &mut run {
            Some((_, b, rd)) if *rd == d && *b + 1 == col => *b = col,
            _ => {
                flush(out, &mut run);
                if !d.is_empty() {
                    run = Some((col, col, d));
                }
            }
        }
    }
    flush(out, &mut run);
}
