//! The terminal emulation core of patter.
//!
//! `no_std` + `alloc`, no dependencies except `patter-unicode`, no fonts,
//! pixels, PTYs or windows: a [`Terminal`] takes the bytes a program writes and
//! keeps the screen, scrollback, cursor and modes; the [`input`] functions turn
//! keys, mouse, paste and focus events into the bytes the program expects.
//! Everything that leaves the terminal (replies, title, bell, clipboard) goes
//! through the [`Host`] trait. A headless user (a test harness, a multiplexer,
//! the `shim` example) needs nothing else.
//!
//! ```
//! use patter_vt::{GridSize, NoHost, TermOptions, Terminal};
//!
//! let mut term = Terminal::new(GridSize::new(20, 3), TermOptions::default());
//! term.advance(b"\x1b[1mhello\x1b[m world", &mut NoHost);
//! assert_eq!(term.screen().row(0).to_text(), "hello world");
//! ```
//!
//! The supported escape sequences are listed in `design/escape-sequences.md`.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

mod cell;
pub mod debug;
pub mod input;
pub mod links;
mod modes;
mod palette;
pub mod parser;
mod reflow;
mod row;
mod screen;
pub mod search;
mod selection;
mod store;
mod term;

pub use cell::{Attrs, Cell, CellChar, Color, ColorKind, UnderlineStyle};
pub use modes::{BitSet, CursorShape, CursorView, Damage, KEY_PASSTHROUGH, Modes, MouseEncoding, MouseTracking};
pub use palette::{Palette, Rgb, parse_color_spec};
/// The Unicode version of the width and segmentation tables.
pub use patter_unicode::UNICODE_VERSION;
pub use row::{CellExtra, CellText, Hyperlink, Row, RowId, RowMarks};
pub use screen::{Screen, Scrollback};
pub use selection::{Anchor, DEFAULT_WORD_SEPARATORS, Resolved, Selection, SelectionKind};
pub use term::{
    ClipboardKind, GridSize, Host, NoHost, Osc52, ScrollDelta, Stats, StoredCells, TermOptions, Terminal, VERSION,
    osc52_reply,
};
