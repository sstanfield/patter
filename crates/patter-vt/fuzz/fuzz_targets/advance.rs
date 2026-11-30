//! `Terminal::advance` on arbitrary bytes, with resizes and scrollback moves
//! driven by the input, checking the core's invariants after every step.
#![no_main]

use libfuzzer_sys::fuzz_target;
use patter_vt::{CellText, GridSize, NoHost, ScrollDelta, TermOptions, Terminal};

fn check(t: &Terminal) {
    let size = t.size();
    let (cols, lines) = (size.cols as usize, size.rows as usize);
    let c = t.cursor();
    assert!(c.row < lines && c.col < cols);
    let (top, bottom) = t.scroll_region();
    assert!(top <= bottom && bottom < lines);
    for screen in [t.screen(), t.primary_screen()] {
        for row in screen.rows() {
            assert_eq!(row.len(), cols);
            let cells = row.cells();
            for (i, cell) in cells.iter().enumerate() {
                if cell.is_wide() {
                    assert!(i + 1 < cells.len() && cells[i + 1].is_spacer());
                }
                if cell.is_spacer() {
                    assert!(i > 0 && cells[i - 1].is_wide());
                }
                if !cell.ch.is_empty() && cell.ch.as_char().is_none() {
                    assert!(matches!(row.text(i), CellText::Cluster(_)));
                }
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let mut t = Terminal::new(GridSize::new(20, 6), TermOptions { scrollback_lines: 30, ..Default::default() });
    // A 0xFE byte followed by two size bytes resizes; 0xFD followed by one
    // byte moves the scrollback view. Everything else is terminal input.
    let mut i = 0;
    let mut start = 0;
    while i < data.len() {
        match data[i] {
            0xFE if i + 2 < data.len() => {
                t.advance(&data[start..i], &mut NoHost);
                t.resize(GridSize::new(1 + (data[i + 1] % 40) as u16, 1 + (data[i + 2] % 20) as u16));
                i += 3;
                start = i;
            }
            0xFD if i + 1 < data.len() => {
                t.advance(&data[start..i], &mut NoHost);
                t.scroll_display(ScrollDelta::Lines(data[i + 1] as i8 as isize));
                i += 2;
                start = i;
            }
            _ => {
                i += 1;
                continue;
            }
        }
        check(&t);
    }
    t.advance(&data[start..], &mut NoHost);
    check(&t);
    let _ = t.take_damage();
    let _ = patter_vt::debug::snapshot(&t);
});
