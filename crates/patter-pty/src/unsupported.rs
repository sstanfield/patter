//! Targets without a pseudo-terminal implementation yet (Windows: ConPTY,
//! later). Everything compiles; `spawn` fails.

use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

use crate::{PtyConfig, WinSize};

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "pseudo-terminals are not implemented on this platform")
}

pub(crate) fn hostname() -> Option<String> {
    None
}

#[derive(Debug)]
pub(crate) enum Pty {}

#[derive(Debug)]
pub(crate) enum Reader {}

#[derive(Debug)]
pub(crate) enum Writer {}

impl Pty {
    pub(crate) fn spawn(_cfg: &PtyConfig) -> io::Result<Pty> {
        Err(unsupported())
    }
    pub(crate) fn reader(&self) -> io::Result<Reader> {
        match *self {}
    }
    pub(crate) fn writer(&self) -> io::Result<Writer> {
        match *self {}
    }
    pub(crate) fn resize(&self, _size: WinSize) -> io::Result<()> {
        match *self {}
    }
    pub(crate) fn child_exited(&self) -> Option<ExitStatus> {
        match *self {}
    }
    pub(crate) fn wait(&self) -> io::Result<ExitStatus> {
        match *self {}
    }
    pub(crate) fn pid(&self) -> u32 {
        match *self {}
    }
    pub(crate) fn has_foreground_process(&self) -> bool {
        match *self {}
    }
    pub(crate) fn foreground_cwd(&self) -> Option<PathBuf> {
        match *self {}
    }
}

impl Writer {
    pub(crate) fn set_nonblocking(&self, _on: bool) -> io::Result<()> {
        match *self {}
    }
}

impl io::Read for Reader {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        match *self {}
    }
}

impl io::Write for Writer {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        match *self {}
    }
    fn flush(&mut self) -> io::Result<()> {
        match *self {}
    }
}

pub(crate) fn passwd_shell() -> Option<String> {
    None
}

pub(crate) fn on_sigusr1(_f: Box<dyn Fn() + Send>) -> io::Result<()> {
    Err(unsupported())
}

pub(crate) fn on_sigwinch(_f: Box<dyn Fn() + Send>) -> io::Result<()> {
    Err(unsupported())
}

pub(crate) fn on_end(_f: Box<dyn Fn() + Send>) -> io::Result<()> {
    Err(unsupported())
}
