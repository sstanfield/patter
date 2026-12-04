//! A Wayland client in a few lines, over the socket and the wire format
//! directly (no libwayland, no dependency): what a test needs to act on a
//! real compositor as another program would, where no tool does it. A
//! virtual pointer scrolls (`zwlr_virtual_pointer_v1`; no tool scrolls on
//! sway) and an input method composes (`zwp_input_method_v2`; none is
//! installed). Requests are sent as they are made; events are read by
//! [`Wire::roundtrip`] and [`Wire::events_for`].
#![allow(dead_code)]

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// An argument of a request.
pub enum Arg<'a> {
    Uint(u32),
    Int(i32),
    /// A fixed-point number (24.8).
    Fixed(f64),
    Str(&'a str),
    /// An object, or a new one (its id).
    Object(u32),
}

/// An event: the object it is for, its opcode and its arguments' bytes.
pub struct Event {
    pub object: u32,
    pub opcode: u16,
    pub body: Vec<u8>,
}

impl Event {
    /// The 32-bit word `n` of the arguments.
    pub fn word(&self, n: usize) -> u32 {
        u32::from_ne_bytes(self.body[4 * n..4 * n + 4].try_into().unwrap())
    }
    /// A string starting at word `n`, and the word after it.
    pub fn string(&self, n: usize) -> (String, usize) {
        let len = self.word(n) as usize;
        let start = 4 * (n + 1);
        let text = String::from_utf8_lossy(&self.body[start..start + len.saturating_sub(1)]).into_owned();
        (text, n + 1 + len.div_ceil(4))
    }
}

/// A connection to the compositor at `WAYLAND_DISPLAY`.
pub struct Wire {
    stream: UnixStream,
    next: u32,
    read: Vec<u8>,
    /// Events read and not yet taken.
    pub events: Vec<Event>,
    /// The globals: name, interface, version.
    pub globals: Vec<(u32, String, u32)>,
    registry: u32,
}

impl Wire {
    /// Connects and reads the globals.
    pub fn connect() -> Result<Wire, String> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("no XDG_RUNTIME_DIR")?;
        let name = std::env::var_os("WAYLAND_DISPLAY").ok_or("no WAYLAND_DISPLAY")?;
        let stream = UnixStream::connect(PathBuf::from(dir).join(name)).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
        let mut w = Wire { stream, next: 2, read: Vec::new(), events: Vec::new(), globals: Vec::new(), registry: 0 };
        w.registry = w.new_id();
        w.request(1, 1, &[Arg::Object(w.registry)])?; // wl_display.get_registry
        w.roundtrip()?;
        let registry = w.registry;
        for e in w.events_for(registry) {
            if e.opcode == 0 {
                let (interface, next) = e.string(1);
                w.globals.push((e.word(0), interface, e.word(next)));
            }
        }
        Ok(w)
    }

    /// A new object's id.
    pub fn new_id(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    /// Sends request `opcode` of `object`.
    pub fn request(&mut self, object: u32, opcode: u16, args: &[Arg]) -> Result<(), String> {
        let mut body = Vec::new();
        for a in args {
            match a {
                Arg::Uint(v) | Arg::Object(v) => body.extend(v.to_ne_bytes()),
                Arg::Int(v) => body.extend(v.to_ne_bytes()),
                Arg::Fixed(v) => body.extend(((v * 256.0).round() as i32).to_ne_bytes()),
                Arg::Str(s) => {
                    body.extend((s.len() as u32 + 1).to_ne_bytes());
                    body.extend(s.as_bytes());
                    body.push(0);
                    while body.len() % 4 != 0 {
                        body.push(0);
                    }
                }
            }
        }
        let mut msg = object.to_ne_bytes().to_vec();
        msg.extend((((8 + body.len()) as u32) << 16 | u32::from(opcode)).to_ne_bytes());
        msg.extend(body);
        self.stream.write_all(&msg).map_err(|e| e.to_string())
    }

    /// Binds the global `interface` at `version` (at most what it has).
    pub fn bind(&mut self, interface: &str, version: u32) -> Result<u32, String> {
        let &(name, _, has) =
            self.globals.iter().find(|g| g.1 == interface).ok_or(format!("no {interface} on the compositor"))?;
        let id = self.new_id();
        let args = [Arg::Uint(name), Arg::Str(interface), Arg::Uint(version.min(has)), Arg::Object(id)];
        self.request(self.registry, 0, &args)?;
        Ok(id)
    }

    /// Waits until the compositor has answered every request so far, and
    /// reads the events that came meanwhile.
    pub fn roundtrip(&mut self) -> Result<(), String> {
        let callback = self.new_id();
        self.request(1, 0, &[Arg::Object(callback)])?; // wl_display.sync
        loop {
            self.fill()?;
            if let Some(i) = self.events.iter().position(|e| e.object == callback) {
                self.events.remove(i);
                return Ok(());
            }
            if let Some(e) = self.events.iter().find(|e| e.object == 1 && e.opcode == 0) {
                let (text, _) = e.string(2);
                return Err(format!("protocol error on object {}: {}", e.word(0), text));
            }
        }
    }

    /// Takes the events read for `object`.
    pub fn events_for(&mut self, object: u32) -> Vec<Event> {
        let (mine, rest) = std::mem::take(&mut self.events).into_iter().partition(|e| e.object == object);
        self.events = rest;
        mine
    }

    /// Reads what has come, at least one message.
    fn fill(&mut self) -> Result<(), String> {
        let mut buf = [0u8; 4096];
        let n = self.stream.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(String::from("the compositor closed the connection"));
        }
        self.read.extend(&buf[..n]);
        while self.read.len() >= 8 {
            let word = |i: usize| u32::from_ne_bytes(self.read[i..i + 4].try_into().unwrap());
            let (object, size_op) = (word(0), word(4));
            let size = (size_op >> 16) as usize;
            if size < 8 || self.read.len() < size {
                break;
            }
            let body = self.read[8..size].to_vec();
            self.read.drain(..size);
            self.events.push(Event { object, opcode: (size_op & 0xffff) as u16, body });
        }
        Ok(())
    }
}
