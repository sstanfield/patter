//! What a terminal session needs besides a window: shared by patter (one
//! terminal in a window) and pitter (many terminals in a server, drawn
//! into other terminals). Nothing here knows about pixels, fonts or a
//! window system.
//!
//! - [`io`]: the threads around a terminal (PTY reader, parser, writer,
//!   timers) and what the core reports through its `Host`.
//! - [`keys`]: platform keys to bytes for the program (legacy and kitty
//!   encodings, macOS Option) or to the program's own actions.
//! - [`mouse`]: what a press does (select, report, paste) and click
//!   counting.
//! - [`gestures`]: the mouse as a state machine in cells: drags, releases,
//!   motion reports, the selection, scrolling while dragging past an edge.
//! - [`conf`]: the configuration file format (patter's and pitter's).
//! - [`terminfo`]: the `patter` terminfo entry, finding and installing it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod conf;
pub mod gestures;
pub mod io;
pub mod keys;
pub mod mouse;
pub mod terminfo;
