//! pitter's server and protocol (the multiplexer plan,
//! `design/multiplexer-plan.md`): sessions whose programs keep running
//! while no terminal shows them, drawn into any terminal that attaches.
//!
//! - [`proto`]: the frames between client and server.
//! - [`paths`]: where the socket is, and the checks on its directory.
//! - [`pane`]: a program on a pseudo-terminal, parsed by `patter-vt`.
//! - [`keys`]: keys from the outer terminal, as chords and as a pane's bytes.
//! - [`server`]: the server.
//!
//! The client (a pump between a terminal and the socket) is in the
//! `pitter` binary, which needs a terminal's raw mode.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod keys;
pub mod pane;
pub mod paths;
pub mod proto;
pub mod server;
