//! pitter's server and protocol (the multiplexer plan,
//! `design/multiplexer-plan.md`): sessions whose programs keep running
//! while no terminal shows them, drawn into any terminal that attaches.
//!
//! - [`proto`]: the frames between client and server.
//! - [`paths`]: where the socket is, and the checks on its directory.
//! - [`pane`]: a program on a pseudo-terminal, parsed by `patter-vt`.
//! - [`layout`]: a window's tree of splits, in cells.
//! - [`model`]: sessions, windows, which pane and window are current (ids
//!   only; tested alone).
//! - [`command`]: commands, the default bindings, `pitter.conf`.
//! - [`compose`]: what pitter draws itself (dividers, the status row).
//! - [`copy`]: copy mode, with vi's keys (pure).
//! - [`overlay`]: the menu, and the pager of the Help and About (pure).
//! - [`help`]: what the menu, the Help and About say (pure).
//! - [`keys`]: keys from the outer terminal, as chords and as a pane's bytes.
//! - [`server`]: the server.
//!
//! The client (a pump between a terminal and the socket) is in the
//! `pitter` binary, which needs a terminal's raw mode.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod command;
pub mod compose;
pub mod copy;
pub mod help;
pub mod keys;
pub mod layout;
pub mod model;
pub mod overlay;
pub mod pane;
pub mod paths;
pub mod proto;
pub mod server;
