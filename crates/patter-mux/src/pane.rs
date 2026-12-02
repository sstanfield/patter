//! A pane: a terminal, the program on its pseudo-terminal, and the threads
//! between them (patter-session's, as patter has them).

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use patter_pty::{Pty, PtyConfig, WinSize};
use patter_session::io::{HostState, Shared, SharedLock, Writer, spawn_reader};
use patter_vt::{GridSize, TermOptions, Terminal};

/// A pane's id, never reused within a server.
pub type PaneId = u32;

/// A program on a pseudo-terminal, parsed into a terminal.
pub struct Pane {
    /// Its id.
    pub id: PaneId,
    /// The terminal and what its program reported.
    pub shared: Arc<SharedLock>,
    pty: Pty,
    writer: Writer,
    /// A wake for this pane is waiting in the server's queue (so a flood
    /// of output queues one, not thousands).
    pub queued: Arc<AtomicBool>,
    size: (u16, u16),
}

impl Pane {
    /// Starts `cfg`'s program. `wake` is called after each piece of output
    /// is parsed and at its end (from the parser thread), unless a wake is
    /// already queued.
    pub fn spawn(id: PaneId, cfg: &PtyConfig, opts: TermOptions, wake: impl Fn() + Send + 'static) -> io::Result<Pane> {
        let pty = Pty::spawn(cfg)?;
        let size = (cfg.size.cols.max(1), cfg.size.rows.max(1));
        let term = Terminal::new(GridSize::new(size.0, size.1), opts);
        let shared = Arc::new(SharedLock::new(Shared { term, host: HostState::default(), eof: false }));
        let writer = Writer::spawn(pty.writer()?);
        let queued = Arc::new(AtomicBool::new(false));
        let q = queued.clone();
        spawn_reader(pty.reader()?, shared.clone(), writer.clone(), move || {
            if !q.swap(true, Ordering::AcqRel) {
                wake();
            }
        });
        Ok(Pane { id, shared, pty, writer, queued, size })
    }

    /// Bytes for the program (keys, pastes).
    pub fn send(&self, bytes: Vec<u8>) {
        self.writer.send(bytes);
    }

    /// The size in cells.
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// A new size: the terminal reflows and the program is told.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        if (cols, rows) == self.size {
            return;
        }
        self.size = (cols, rows);
        self.shared.lock_main().term.resize(GridSize::new(cols, rows));
        let _ = self.pty.resize(WinSize::new(cols, rows));
    }

    /// The working directory of the program in the foreground (new panes
    /// split from this one start there), best effort.
    pub fn cwd(&self) -> Option<std::path::PathBuf> {
        self.pty.foreground_cwd()
    }

    /// The program's process id.
    pub fn pid(&self) -> u32 {
        self.pty.pid()
    }
}
