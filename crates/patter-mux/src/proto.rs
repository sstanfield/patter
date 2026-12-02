//! The protocol between pitter's client and server (the plan's section 6):
//! frames on a Unix stream socket, `u32` length of the payload, `u8` type,
//! payload, little-endian, at most [`MAX_FRAME`] bytes. Encoded by hand.
//!
//! Compatibility: a frame of an unknown type is skipped, and fields are only
//! ever appended to a message (a decoder ignores bytes after the fields it
//! knows), so a server and a client of different minor versions work
//! together; a different [`MAJOR`] is refused with a message.

use std::io::{self, Read, Write};

/// Protocol version: a server refuses a client of another major version.
pub const MAJOR: u16 = 1;
/// Minor version: what was appended since the major one.
pub const MINOR: u16 = 0;

/// The largest payload accepted (a frame claiming more is an error).
pub const MAX_FRAME: usize = 16 << 20;

/// What a connection is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A terminal attaching to a session.
    Attach,
    /// A command (`pitter ls`), answered by one [`Msg::Reply`].
    Command,
}

/// Whether attaching may create the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Create {
    /// Attach to an existing session only (`pitter attach`).
    Never,
    /// Attach, or create it if there is none of that name.
    IfMissing,
    /// Create a new session; an existing one of that name is an error
    /// (`pitter new`).
    Always,
}

/// The first message of every connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The client's [`MAJOR`].
    pub major: u16,
    /// The client's [`MINOR`].
    pub minor: u16,
    /// What the connection is for.
    pub kind: Kind,
    /// The client's `TERM`.
    pub term: String,
    /// The client's `COLORTERM`.
    pub colorterm: String,
    /// The terminal's size in cells.
    pub cols: u16,
    /// See `cols`.
    pub rows: u16,
    /// The session wanted (empty: the most recent one, or a new name).
    pub session: String,
    /// Whether attaching may create it.
    pub create: Create,
    /// For a new session: the program and its arguments (empty: the
    /// user's shell).
    pub program: Vec<String>,
    /// For a new session: the directory to start in (empty: the server's
    /// choice, the home directory).
    pub cwd: String,
}

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    /// Client to server, first.
    Hello(Hello),
    /// Server to an attaching client: it is attached to this session.
    Welcome {
        /// The session's name.
        session: String,
    },
    /// Server to client: no (a version, a session that does not exist).
    Refuse {
        /// Why, for the user.
        reason: String,
    },
    /// Client to server: bytes from the terminal.
    Input(Vec<u8>),
    /// Client to server: the terminal's new size.
    Resize {
        /// Columns.
        cols: u16,
        /// Rows.
        rows: u16,
    },
    /// Client to server: the client is leaving.
    Detach,
    /// Server to client: bytes for the terminal.
    Output(Vec<u8>),
    /// Server to client: the end (detached, the session ended); the
    /// client restores its terminal and says why.
    Exit {
        /// For the user: `detached`, `exited`, ...
        reason: String,
    },
    /// Client to server (after a [`Kind::Command`] hello): a command and
    /// its arguments, as on pitter's command line.
    Command(Vec<String>),
    /// Server to client: the command's result.
    Reply {
        /// 0: done; anything else: failed.
        status: u8,
        /// What to print (to standard output on success, else to standard
        /// error).
        text: String,
    },
}

const T_HELLO: u8 = 1;
const T_WELCOME: u8 = 2;
const T_REFUSE: u8 = 3;
const T_INPUT: u8 = 4;
const T_RESIZE: u8 = 5;
const T_DETACH: u8 = 6;
const T_OUTPUT: u8 = 7;
const T_EXIT: u8 = 8;
const T_COMMAND: u8 = 9;
const T_REPLY: u8 = 10;

struct Enc(Vec<u8>);

impl Enc {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn list(&mut self, l: &[String]) {
        self.u32(l.len() as u32);
        for s in l {
            self.str(s);
        }
    }
}

struct Dec<'a> {
    b: &'a [u8],
}

impl Dec<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.b.len() < n {
            return None;
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = self.u32()? as usize;
        self.take(n).map(<[u8]>::to_vec)
    }
    fn str(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?).ok()
    }
    fn list(&mut self) -> Option<Vec<String>> {
        let n = self.u32()? as usize;
        // Each string takes at least its 4-byte length: a count beyond what
        // the payload can hold is a lie, not a reason to allocate.
        if n > self.b.len() / 4 {
            return None;
        }
        (0..n).map(|_| self.str()).collect()
    }
}

impl Msg {
    /// The frame for this message: length, type, payload.
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc(Vec::new());
        let t = match self {
            Msg::Hello(h) => {
                e.u16(h.major);
                e.u16(h.minor);
                e.u8(match h.kind {
                    Kind::Attach => 0,
                    Kind::Command => 1,
                });
                e.str(&h.term);
                e.str(&h.colorterm);
                e.u16(h.cols);
                e.u16(h.rows);
                e.str(&h.session);
                e.u8(match h.create {
                    Create::Never => 0,
                    Create::IfMissing => 1,
                    Create::Always => 2,
                });
                e.list(&h.program);
                e.str(&h.cwd);
                T_HELLO
            }
            Msg::Welcome { session } => {
                e.str(session);
                T_WELCOME
            }
            Msg::Refuse { reason } => {
                e.str(reason);
                T_REFUSE
            }
            Msg::Input(b) => {
                e.0.extend_from_slice(b);
                T_INPUT
            }
            Msg::Resize { cols, rows } => {
                e.u16(*cols);
                e.u16(*rows);
                T_RESIZE
            }
            Msg::Detach => T_DETACH,
            Msg::Output(b) => {
                e.0.extend_from_slice(b);
                T_OUTPUT
            }
            Msg::Exit { reason } => {
                e.str(reason);
                T_EXIT
            }
            Msg::Command(args) => {
                e.list(args);
                T_COMMAND
            }
            Msg::Reply { status, text } => {
                e.u8(*status);
                e.str(text);
                T_REPLY
            }
        };
        let mut out = Vec::with_capacity(5 + e.0.len());
        out.extend_from_slice(&(e.0.len() as u32).to_le_bytes());
        out.push(t);
        out.extend_from_slice(&e.0);
        out
    }

    /// The message of type `t` with this payload; `None` for a type this
    /// version does not know (skipped) or a payload that does not decode.
    fn decode(t: u8, payload: &[u8]) -> Result<Option<Msg>, ()> {
        let mut d = Dec { b: payload };
        let m = match t {
            T_HELLO => (|| {
                Some(Msg::Hello(Hello {
                    major: d.u16()?,
                    minor: d.u16()?,
                    kind: match d.u8()? {
                        0 => Kind::Attach,
                        1 => Kind::Command,
                        _ => return None,
                    },
                    term: d.str()?,
                    colorterm: d.str()?,
                    cols: d.u16()?,
                    rows: d.u16()?,
                    session: d.str()?,
                    create: match d.u8()? {
                        0 => Create::Never,
                        1 => Create::IfMissing,
                        2 => Create::Always,
                        _ => return None,
                    },
                    program: d.list()?,
                    cwd: d.str()?,
                }))
            })(),
            T_WELCOME => d.str().map(|session| Msg::Welcome { session }),
            T_REFUSE => d.str().map(|reason| Msg::Refuse { reason }),
            T_INPUT => Some(Msg::Input(payload.to_vec())),
            T_RESIZE => (|| Some(Msg::Resize { cols: d.u16()?, rows: d.u16()? }))(),
            T_DETACH => Some(Msg::Detach),
            T_OUTPUT => Some(Msg::Output(payload.to_vec())),
            T_EXIT => d.str().map(|reason| Msg::Exit { reason }),
            T_COMMAND => d.list().map(Msg::Command),
            T_REPLY => (|| Some(Msg::Reply { status: d.u8()?, text: d.str()? }))(),
            _ => return Ok(None),
        };
        m.map(Some).ok_or(())
    }
}

/// Writes one message.
pub fn write_msg(w: &mut impl Write, msg: &Msg) -> io::Result<()> {
    w.write_all(&msg.encode())
}

/// Reads the next message this version knows (frames of unknown types are
/// skipped). `Ok(None)`: the peer closed the connection between frames.
pub fn read_msg(r: &mut impl Read) -> io::Result<Option<Msg>> {
    loop {
        let mut head = [0u8; 5];
        // The end of the stream before a frame starts is a clean close.
        let mut got = 0;
        while got < head.len() {
            match r.read(&mut head[got..]) {
                Ok(0) if got == 0 => return Ok(None),
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if len > MAX_FRAME {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "pitter: frame too large"));
        }
        let mut payload = vec![0u8; len];
        r.read_exact(&mut payload)?;
        match Msg::decode(head[4], &payload) {
            Ok(Some(m)) => return Ok(Some(m)),
            Ok(None) => continue,
            Err(()) => return Err(io::Error::new(io::ErrorKind::InvalidData, "pitter: malformed message")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Hello {
        Hello {
            major: MAJOR,
            minor: MINOR,
            kind: Kind::Attach,
            term: String::from("xterm-256color"),
            colorterm: String::from("truecolor"),
            cols: 80,
            rows: 24,
            session: String::from("work"),
            create: Create::IfMissing,
            program: vec![String::from("vim"), String::from("a file")],
            cwd: String::from("/tmp"),
        }
    }

    fn all() -> Vec<Msg> {
        vec![
            Msg::Hello(hello()),
            Msg::Hello(Hello { kind: Kind::Command, create: Create::Always, program: vec![], ..hello() }),
            Msg::Hello(Hello { create: Create::Never, ..hello() }),
            Msg::Welcome { session: String::from("0") },
            Msg::Refuse { reason: String::from("no session") },
            Msg::Input(b"\x1b[A\x00".to_vec()),
            Msg::Input(Vec::new()),
            Msg::Resize { cols: 300, rows: 80 },
            Msg::Detach,
            Msg::Output("中文".as_bytes().to_vec()),
            Msg::Exit { reason: String::from("detached") },
            Msg::Command(vec![String::from("kill-session"), String::from("-t"), String::from("x")]),
            Msg::Reply { status: 1, text: String::from("no server") },
        ]
    }

    #[test]
    fn messages_round_trip() {
        let mut stream = Vec::new();
        for m in all() {
            write_msg(&mut stream, &m).unwrap();
        }
        let mut r = &stream[..];
        for m in all() {
            assert_eq!(read_msg(&mut r).unwrap(), Some(m));
        }
        assert_eq!(read_msg(&mut r).unwrap(), None, "clean end");
    }

    /// A newer peer's additions: an unknown frame type is skipped, fields
    /// appended to a known one are ignored.
    #[test]
    fn newer_peers_are_understood() {
        let mut stream = Vec::new();
        stream.extend_from_slice(&3u32.to_le_bytes());
        stream.push(200);
        stream.extend_from_slice(b"new");
        let mut welcome = Msg::Welcome { session: String::from("s") }.encode();
        welcome.extend_from_slice(b"more");
        let len = (welcome.len() - 5) as u32;
        welcome[..4].copy_from_slice(&len.to_le_bytes());
        stream.extend_from_slice(&welcome);
        let mut r = &stream[..];
        assert_eq!(read_msg(&mut r).unwrap(), Some(Msg::Welcome { session: String::from("s") }));
    }

    #[test]
    fn bad_frames_are_errors_not_allocations() {
        // Too large.
        let mut f = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        f.push(T_OUTPUT);
        assert!(read_msg(&mut &f[..]).is_err());
        // A list claiming four billion strings.
        let mut payload = u32::MAX.to_le_bytes().to_vec();
        payload.extend_from_slice(b"xx");
        let mut f = (payload.len() as u32).to_le_bytes().to_vec();
        f.push(T_COMMAND);
        f.extend_from_slice(&payload);
        assert!(read_msg(&mut &f[..]).is_err());
        // Cut short inside a frame.
        let whole = Msg::Exit { reason: String::from("detached") }.encode();
        assert!(read_msg(&mut &whole[..whole.len() - 1]).is_err());
        // Not UTF-8 where a string is.
        let mut f = Msg::Refuse { reason: String::from("ab") }.encode();
        let n = f.len();
        f[n - 1] = 0xff;
        assert!(read_msg(&mut &f[..]).is_err());
    }

    /// Random bytes never panic.
    #[test]
    fn random_frames_never_panic() {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..20_000 {
            let mut f = Vec::new();
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let len = (x % 40) as u32;
            f.extend_from_slice(&len.to_le_bytes());
            f.push((x >> 8) as u8 % 12);
            for i in 0..len {
                f.push((x >> (i % 56)) as u8);
            }
            let _ = read_msg(&mut &f[..]);
        }
    }
}
