//! The server (the plan's sections 1, 5 and 7, P3's scope): sessions of
//! one pane each, kept while no terminal shows them; any number of
//! clients, each a terminal the server draws into with escape sequences.
//!
//! Threads: one owns everything here and takes every event from one queue
//! (`Server::run`); one accepts connections; per client one reads frames
//! and one writes them (so a slow terminal never holds up the server);
//! per pane patter's reader, parser and writer.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use patter_keys::{Sequence, SequenceMatcher, Step};
use patter_pty::{PtyConfig, WinSize};
use patter_render_vt::{Caps, Frame, VtRenderer, pane_cursor};
use patter_vt::input::decode::{Decoder, Input, KeyInput};
use patter_vt::input::{Key, KeyAction, Mods as VtMods, encode_focus, encode_mouse, encode_paste};
use patter_vt::{MouseTracking, TermOptions, osc52_reply};

use crate::keys::{chord_of, encode_for_pane};
use crate::pane::{Pane, PaneId};
use crate::proto::{Create, Hello, Kind, MAJOR, Msg, read_msg};

/// What the server runs with.
#[derive(Clone, Debug)]
pub struct ServerOptions {
    /// The socket to listen on (its directory is checked: `paths`).
    pub socket: PathBuf,
    /// pitter's version (XTVERSION in panes, `TERM_PROGRAM_VERSION`).
    pub version: String,
}

/// After the last frame, the next is drawn at once; under a flood of
/// output, at most one per this interval.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);
/// A lone ESC from the outer terminal is the Escape key after this long
/// (it may be the start of a sequence split across reads).
const ESC_WAIT: Duration = Duration::from_millis(20);
/// Output queued for a client, at most, before frames wait for it to
/// drain: a slow terminal skips frames, it never slows a program.
const BACKLOG: usize = 1 << 20;
/// With no session ever made, the server leaves after this long.
const STARTUP_GRACE: Duration = Duration::from_secs(10);
/// Sessions at most (a bound on what a peer can make the server allocate).
const MAX_SESSIONS: usize = 1000;

/// Sent to the outer terminal on attach: save the title, the alternate
/// screen, bracketed paste, focus reports, a fresh kitty flags entry
/// (`pitter`'s client undoes all of it on leaving).
const SETUP: &[u8] = b"\x1b[22;0t\x1b[?1049h\x1b[?2004h\x1b[?1004h\x1b[>0u";

type ClientId = u64;
type SessionId = u32;

enum Event {
    Connected(UnixStream),
    Msg(ClientId, Msg),
    Gone(ClientId),
    Pane(PaneId),
    Drained(ClientId),
}

/// What the bindings do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Detach,
    SendLeader,
}

/// Runs a server on `opts.socket` until its last session ends.
pub fn run(opts: ServerOptions) -> io::Result<()> {
    let listener = bind(&opts.socket)?;
    let (tx, rx) = mpsc::channel();
    let accept_tx = tx.clone();
    std::thread::Builder::new().name("pitter-accept".into()).spawn(move || {
        let me = patter_pty::uid();
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            // The directory is the user's alone, and the peer must be too.
            if patter_pty::peer_uid(&stream).ok() != Some(me) {
                continue;
            }
            if accept_tx.send(Event::Connected(stream)).is_err() {
                break;
            }
        }
    })?;
    let socket_id = file_id(&opts.socket);
    let mut s = Server::new(opts.clone(), tx);
    s.run(&rx);
    // Remove the socket only if it is still ours (not a newer server's).
    if socket_id.is_some() && file_id(&opts.socket) == socket_id {
        let _ = std::fs::remove_file(&opts.socket);
    }
    Ok(())
}

fn file_id(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()))
}

/// Listens on `path`: refused if a server answers there; a socket left by
/// one that died is replaced.
fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        crate::paths::check_private_dir(dir)?;
    }
    if UnixStream::connect(path).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, "pitter: a server is already running there"));
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    UnixListener::bind(path)
}

/// The writing half of a client: a thread and its queue.
struct Out {
    tx: Option<mpsc::Sender<Vec<u8>>>,
    queued: Arc<AtomicUsize>,
    /// The server skipped a frame for the backlog: tell it when it drains.
    waiting: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl Out {
    fn spawn(id: ClientId, mut stream: UnixStream, events: mpsc::Sender<Event>) -> io::Result<Out> {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let queued = Arc::new(AtomicUsize::new(0));
        let waiting = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let (q, w, d) = (queued.clone(), waiting.clone(), done.clone());
        std::thread::Builder::new().name("pitter-client-out".into()).spawn(move || {
            for buf in rx {
                let ok = stream.write_all(&buf).is_ok();
                let left = q.fetch_sub(buf.len(), Ordering::AcqRel) - buf.len();
                if !ok {
                    break;
                }
                if left < BACKLOG / 4 && w.swap(false, Ordering::AcqRel) {
                    let _ = events.send(Event::Drained(id));
                }
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
            d.store(true, Ordering::Release);
        })?;
        Ok(Out { tx: Some(tx), queued, waiting, done })
    }

    fn send(&self, msg: &Msg) {
        if let Some(tx) = &self.tx {
            let buf = msg.encode();
            self.queued.fetch_add(buf.len(), Ordering::AcqRel);
            let _ = tx.send(buf);
        }
    }

    /// No more messages: the thread writes what is queued, then closes.
    fn close(&mut self) {
        self.tx = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Before its hello.
    New,
    /// Showing a session.
    Attached(SessionId),
    /// Waiting for its command.
    Command,
}

/// What the server has set in a client's terminal, to follow the pane.
#[derive(Default)]
struct Outer {
    mouse: MouseTracking,
    kitty: u8,
}

struct Client {
    out: Out,
    state: State,
    cols: u16,
    rows: u16,
    renderer: VtRenderer,
    frame: Frame,
    decoder: Decoder,
    matcher: SequenceMatcher,
    /// When to decide that a lone ESC is the Escape key.
    esc_at: Option<Instant>,
    dirty: bool,
    last_frame: Option<Instant>,
    outer: Outer,
    /// Bytes to send before the next frame (setup, bell, title, OSC 52).
    pending: Vec<u8>,
}

struct Session {
    name: String,
    pane: Pane,
    /// The client whose size the session has (the plan's S-4).
    active: Option<ClientId>,
    /// Last attached or typed into (for `attach` without a name).
    used: Instant,
}

struct Server {
    opts: ServerOptions,
    tx: mpsc::Sender<Event>,
    clients: BTreeMap<ClientId, Client>,
    /// Writers of clients that are gone, still sending their last messages
    /// (the server must not exit before they are out).
    closing: Vec<Out>,
    sessions: BTreeMap<SessionId, Session>,
    /// Which session a pane is in.
    panes: BTreeMap<PaneId, SessionId>,
    bindings: Vec<(Sequence, Action)>,
    next_client: ClientId,
    next_session: SessionId,
    next_pane: PaneId,
    started: Instant,
    had_session: bool,
    quit: bool,
}

impl Server {
    fn new(opts: ServerOptions, tx: mpsc::Sender<Event>) -> Server {
        let bind = |s: &str, a| (Sequence::parse(s).expect("default binding"), a);
        Server {
            opts,
            tx,
            clients: BTreeMap::new(),
            closing: Vec::new(),
            sessions: BTreeMap::new(),
            panes: BTreeMap::new(),
            bindings: vec![bind("ctrl+a d", Action::Detach), bind("ctrl+a a", Action::SendLeader)],
            next_client: 1,
            next_session: 0,
            next_pane: 0,
            started: Instant::now(),
            had_session: false,
            quit: false,
        }
    }

    fn run(&mut self, rx: &mpsc::Receiver<Event>) {
        loop {
            let now = Instant::now();
            let next = self.next_deadline();
            let ev = match next {
                Some(t) if t <= now => None,
                Some(t) => match rx.recv_timeout(t - now) {
                    Ok(ev) => Some(ev),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(ev) => Some(ev),
                    Err(_) => break,
                },
            };
            if let Some(ev) = ev {
                self.event(ev);
                // Everything else queued before drawing.
                while let Ok(ev) = rx.try_recv() {
                    self.event(ev);
                }
            }
            self.deadlines(Instant::now());
            if self.quit
                || (self.sessions.is_empty()
                    && (self.had_session || self.started.elapsed() >= STARTUP_GRACE)
                    && !self.clients.values().any(|c| c.state == State::Command))
            {
                break;
            }
        }
        // Let the clients' last messages go out.
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        for id in ids {
            self.close(id, None);
        }
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && !self.closing.iter().all(|o| o.done.load(Ordering::Acquire)) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut at = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        for c in self.clients.values() {
            if let Some(t) = c.esc_at {
                at(t);
            }
            if c.dirty && !c.out.waiting.load(Ordering::Acquire) {
                at(c.last_frame.map_or_else(Instant::now, |l| l + FRAME_INTERVAL));
            }
        }
        if !self.had_session && self.sessions.is_empty() {
            at(self.started + STARTUP_GRACE);
        }
        next
    }

    fn deadlines(&mut self, now: Instant) {
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        for id in ids {
            let Some(c) = self.clients.get_mut(&id) else { continue };
            if c.esc_at.is_some_and(|t| t <= now) {
                c.esc_at = None;
                let mut evs = Vec::new();
                c.decoder.flush(&mut evs);
                for ev in evs {
                    self.input_event(id, ev);
                }
            }
            let Some(c) = self.clients.get(&id) else { continue };
            if c.dirty && c.last_frame.is_none_or(|l| now >= l + FRAME_INTERVAL) {
                self.render(id);
            }
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Connected(stream) => self.connected(stream),
            Event::Msg(id, msg) => self.message(id, msg),
            Event::Gone(id) => self.close(id, None),
            Event::Pane(pid) => self.pane_output(pid),
            Event::Drained(id) => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.dirty = true;
                }
            }
        }
    }

    fn connected(&mut self, stream: UnixStream) {
        let id = self.next_client;
        self.next_client += 1;
        let (Ok(reader), Ok(writer)) = (stream.try_clone(), stream.try_clone()) else { return };
        let Ok(out) = Out::spawn(id, writer, self.tx.clone()) else { return };
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new().name("pitter-client-in".into()).spawn(move || {
            let mut r = io::BufReader::new(reader);
            while let Ok(Some(msg)) = read_msg(&mut r) {
                if tx.send(Event::Msg(id, msg)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Event::Gone(id));
        });
        if spawned.is_err() {
            return;
        }
        let client = Client {
            out,
            state: State::New,
            cols: 80,
            rows: 24,
            renderer: VtRenderer::new(Caps::BASIC),
            frame: Frame::new(80, 24),
            decoder: Decoder::new(),
            matcher: SequenceMatcher::default(),
            esc_at: None,
            dirty: false,
            last_frame: None,
            outer: Outer::default(),
            pending: Vec::new(),
        };
        self.clients.insert(id, client);
    }

    /// Ends a connection, after `last` if given.
    fn finish(&mut self, id: ClientId, last: Option<Msg>) {
        if let Some(mut c) = self.clients.remove(&id) {
            if let Some(m) = last {
                c.out.send(&m);
            }
            c.out.close();
            self.closing.retain(|o| !o.done.load(Ordering::Acquire));
            self.closing.push(c.out);
        }
    }

    fn close(&mut self, id: ClientId, exit: Option<&str>) {
        self.finish(id, exit.map(|r| Msg::Exit { reason: r.to_string() }));
    }

    fn refuse(&mut self, id: ClientId, reason: String) {
        self.finish(id, Some(Msg::Refuse { reason }));
    }

    fn message(&mut self, id: ClientId, msg: Msg) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        match (c.state, msg) {
            (State::New, Msg::Hello(h)) => self.hello(id, h),
            (State::Command, Msg::Command(args)) => {
                let (status, text) = self.command(&args);
                self.finish(id, Some(Msg::Reply { status, text }));
            }
            (State::Attached(_), Msg::Input(bytes)) => self.input(id, &bytes),
            (State::Attached(sid), Msg::Resize { cols, rows }) => {
                c.cols = cols.max(1);
                c.rows = rows.max(1);
                c.frame = Frame::new(c.cols as usize, c.rows as usize);
                // The terminal rewrapped or cleared what it showed.
                c.renderer.invalidate();
                c.dirty = true;
                if self.sessions.get(&sid).is_some_and(|s| s.active == Some(id)) {
                    self.size_session(sid, id);
                }
            }
            (State::Attached(_), Msg::Detach) => self.close(id, None),
            // Anything out of order ends the connection.
            _ => self.close(id, None),
        }
    }

    fn hello(&mut self, id: ClientId, h: Hello) {
        if h.major != MAJOR {
            let reason = format!(
                "this pitter server speaks protocol {MAJOR}, the client {}: detach everywhere and run `pitter kill-server`, or use the server's pitter",
                h.major
            );
            return self.refuse(id, reason);
        }
        if h.kind == Kind::Command {
            if let Some(c) = self.clients.get_mut(&id) {
                c.state = State::Command;
            }
            return;
        }
        let found = if h.session.is_empty() {
            self.sessions.iter().max_by_key(|(_, s)| s.used).map(|(k, _)| *k)
        } else {
            self.sessions.iter().find(|(_, s)| s.name == h.session).map(|(k, _)| *k)
        };
        let sid = match (h.create, found) {
            (Create::Always, Some(_)) if !h.session.is_empty() => {
                return self.refuse(id, format!("duplicate session: {}", h.session));
            }
            (Create::Never, None) if h.session.is_empty() => return self.refuse(id, String::from("no sessions")),
            (Create::Never, None) => return self.refuse(id, format!("can't find session: {}", h.session)),
            (Create::Never | Create::IfMissing, Some(sid)) => sid,
            _ => match self.new_session(&h.session, &h.program, &h.cwd, (h.cols, h.rows)) {
                Ok(sid) => sid,
                Err(e) => return self.refuse(id, e),
            },
        };
        let caps = Caps::from_env(&h.term, &h.colorterm);
        let name = self.sessions[&sid].name.clone();
        let Some(c) = self.clients.get_mut(&id) else { return };
        c.state = State::Attached(sid);
        c.cols = h.cols.max(1);
        c.rows = h.rows.max(1);
        c.frame = Frame::new(c.cols as usize, c.rows as usize);
        c.renderer = VtRenderer::new(caps);
        c.pending.extend_from_slice(SETUP);
        c.dirty = true;
        c.out.send(&Msg::Welcome { session: name });
        self.activate(id);
    }

    /// Starts a session; its name, or an error for the user.
    fn new_session(
        &mut self,
        name: &str,
        program: &[String],
        cwd: &str,
        size: (u16, u16),
    ) -> Result<SessionId, String> {
        if self.sessions.len() >= MAX_SESSIONS {
            return Err(String::from("too many sessions"));
        }
        if name.chars().any(|c| c.is_control()) || name.len() > 64 {
            return Err(format!("bad session name: {name:?}"));
        }
        let sid = self.next_session;
        let name = if name.is_empty() {
            // The lowest free number, as tmux names them.
            (0..)
                .map(|n: u32| n.to_string())
                .find(|n| !self.sessions.values().any(|s| &s.name == n))
                .unwrap_or_default()
        } else {
            name.to_string()
        };
        let pid = self.next_pane;
        let (cols, rows) = if size.0 == 0 || size.1 == 0 { (80, 24) } else { (size.0.max(2), size.1) };
        let ws = WinSize::new(cols, rows);
        let mut cfg = match program.split_first() {
            None => PtyConfig::shell(ws),
            Some((p, args)) => PtyConfig::command(p, args.iter().cloned(), ws),
        };
        cfg.cwd = if cwd.is_empty() { std::env::var_os("HOME").map(PathBuf::from) } else { Some(PathBuf::from(cwd)) };
        let term = patter_session::terminfo::detect();
        cfg.env = vec![
            (String::from("TERM"), term.to_string()),
            (String::from("TERM_PROGRAM"), String::from("pitter")),
            (String::from("TERM_PROGRAM_VERSION"), self.opts.version.clone()),
            (String::from("PITTER"), format!("{},{},{}", self.opts.socket.display(), std::process::id(), sid)),
        ];
        let opts = TermOptions {
            term_name: term.to_string(),
            version: self.opts.version.clone(),
            program: String::from("pitter"),
            ..TermOptions::default()
        };
        let tx = self.tx.clone();
        let pane = Pane::spawn(pid, &cfg, opts, move || {
            let _ = tx.send(Event::Pane(pid));
        })
        .map_err(|e| format!("{}: {e}", cfg.program))?;
        self.next_session += 1;
        self.next_pane += 1;
        self.panes.insert(pid, sid);
        self.sessions.insert(sid, Session { name, pane, active: None, used: Instant::now() });
        self.had_session = true;
        Ok(sid)
    }

    /// `id` is now the session's active client: the session takes its size.
    fn activate(&mut self, id: ClientId) {
        let Some(State::Attached(sid)) = self.clients.get(&id).map(|c| c.state) else { return };
        let Some(s) = self.sessions.get_mut(&sid) else { return };
        s.used = Instant::now();
        if s.active != Some(id) {
            s.active = Some(id);
            self.size_session(sid, id);
        }
    }

    fn size_session(&mut self, sid: SessionId, id: ClientId) {
        let Some((cols, rows)) = self.clients.get(&id).map(|c| (c.cols, c.rows)) else { return };
        if let Some(s) = self.sessions.get_mut(&sid) {
            s.pane.resize(cols, rows);
        }
        self.mark_dirty(sid);
    }

    fn mark_dirty(&mut self, sid: SessionId) {
        for c in self.clients.values_mut() {
            if c.state == State::Attached(sid) {
                c.dirty = true;
            }
        }
    }

    fn input(&mut self, id: ClientId, bytes: &[u8]) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let mut evs = Vec::new();
        c.decoder.feed(bytes, &mut evs);
        c.esc_at = c.decoder.pending().then(|| Instant::now() + ESC_WAIT);
        self.activate(id);
        for ev in evs {
            self.input_event(id, ev);
        }
    }

    fn input_event(&mut self, id: ClientId, ev: Input) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let State::Attached(sid) = c.state else { return };
        if let Input::Key(k) = &ev
            && k.action != KeyAction::Release
        {
            let (code, mods) = chord_of(k);
            let was_pending = !c.matcher.pending().is_empty();
            match c.matcher.key(&self.bindings, code, mods) {
                Step::Action(a) => return self.action(id, a),
                Step::Pending => return,
                // The leader, then a key bound to nothing: both are dropped
                // (as tmux does), not typed.
                Step::NoMatch if was_pending => return,
                Step::NoMatch => {}
            }
        }
        let Some(s) = self.sessions.get(&sid) else { return };
        let mut out = Vec::new();
        {
            let g = s.pane.shared.lock_main();
            let modes = g.term.modes();
            match ev {
                Input::Key(k) => encode_for_pane(&k, modes, &mut out),
                Input::Mouse(m) => {
                    let (cols, rows) = s.pane.size();
                    if m.col < cols && m.row < rows {
                        encode_mouse(m, modes, &mut out);
                    }
                }
                // Checked again for the pane, bracketed or not (D-79).
                Input::Paste(b) => encode_paste(&String::from_utf8_lossy(&b), modes, true, &mut out),
                Input::Focus(f) => encode_focus(f, modes, &mut out),
                // pitter asks the outer terminal nothing yet.
                Input::Reply(_) => {}
            }
        }
        s.pane.send(out);
    }

    fn action(&mut self, id: ClientId, a: Action) {
        match a {
            Action::Detach => {
                let name = match self.clients.get(&id).map(|c| c.state) {
                    Some(State::Attached(sid)) => self.sessions.get(&sid).map(|s| s.name.clone()).unwrap_or_default(),
                    _ => String::new(),
                };
                self.close(id, Some(&format!("detached (from session {name})")));
            }
            Action::SendLeader => {
                let Some(State::Attached(sid)) = self.clients.get(&id).map(|c| c.state) else { return };
                let Some(s) = self.sessions.get(&sid) else { return };
                let leader = KeyInput {
                    key: Key::Char('a'),
                    mods: VtMods::CTRL,
                    action: KeyAction::Press,
                    shifted: None,
                    text: String::new(),
                };
                let mut out = Vec::new();
                encode_for_pane(&leader, s.pane.shared.lock_main().term.modes(), &mut out);
                s.pane.send(out);
            }
        }
    }

    /// The pane's program wrote something (or ended).
    fn pane_output(&mut self, pid: PaneId) {
        let Some(&sid) = self.panes.get(&pid) else { return };
        let Some(s) = self.sessions.get(&sid) else { return };
        s.pane.queued.store(false, Ordering::Release);
        let (title, bell, clips, eof) = {
            let mut g = s.pane.shared.lock_main();
            let h = &mut g.host;
            let r = (h.title.take(), std::mem::take(&mut h.bell), std::mem::take(&mut h.clipboard), g.eof);
            g.host.clipboard_queries.clear(); // reads stay off (osc52 default)
            r
        };
        if eof {
            return self.end_session(sid, "exited");
        }
        for c in self.clients.values_mut() {
            if c.state != State::Attached(sid) {
                continue;
            }
            c.dirty = true;
            if let Some(t) = &title {
                c.pending.extend_from_slice(b"\x1b]2;");
                c.pending.extend(t.chars().filter(|ch| !ch.is_control()).collect::<String>().bytes());
                c.pending.extend_from_slice(b"\x1b\\");
            }
            if bell {
                c.pending.push(0x07);
            }
            for (kind, data) in &clips {
                c.pending.extend_from_slice(&osc52_reply(*kind, data));
            }
        }
    }

    fn end_session(&mut self, sid: SessionId, reason: &str) {
        let Some(s) = self.sessions.remove(&sid) else { return };
        self.panes.remove(&s.pane.id);
        let ids: Vec<ClientId> =
            self.clients.iter().filter(|(_, c)| c.state == State::Attached(sid)).map(|(id, _)| *id).collect();
        for id in ids {
            // What the program drew last is shown before the end.
            self.render(id);
            self.close(id, Some(reason));
        }
        drop(s); // hangs the program up if it is still there
    }

    /// Draws what changed for client `id`.
    fn render(&mut self, id: ClientId) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let State::Attached(sid) = c.state else { return };
        let Some(s) = self.sessions.get(&sid) else { return };
        if c.out.queued.load(Ordering::Acquire) > BACKLOG {
            c.out.waiting.store(true, Ordering::Release);
            return;
        }
        let (cursor, mouse, kitty) = {
            let g = s.pane.shared.lock_main();
            let (cols, rows) = s.pane.size();
            c.frame.clear();
            c.frame.put_pane(&g.term, (0, 0), (cols as usize, rows as usize));
            let cursor = pane_cursor(&g.term, (0, 0)).filter(|k| k.col < c.cols as usize && k.row < c.rows as usize);
            let m = g.term.modes();
            (cursor, m.mouse, m.kitty_keyboard)
        };
        let mut out = std::mem::take(&mut c.pending);
        // The outer terminal reports the mouse and keys as the pane wants
        // them, so they come back as the pane's program expects.
        if c.outer.mouse != mouse {
            out.extend_from_slice(b"\x1b[?1003l\x1b[?1002l\x1b[?1000l");
            let on: &[u8] = match mouse {
                MouseTracking::None => b"",
                MouseTracking::Press => b"\x1b[?1000h\x1b[?1006h",
                MouseTracking::ButtonMotion => b"\x1b[?1002h\x1b[?1006h",
                MouseTracking::AnyMotion => b"\x1b[?1003h\x1b[?1006h",
            };
            out.extend_from_slice(on);
            c.outer.mouse = mouse;
        }
        if c.outer.kitty != kitty {
            out.extend_from_slice(format!("\x1b[={kitty};1u").as_bytes());
            c.outer.kitty = kitty;
        }
        c.renderer.render(&c.frame, cursor, &mut out);
        c.dirty = false;
        c.last_frame = Some(Instant::now());
        if !out.is_empty() {
            c.out.send(&Msg::Output(out));
        }
    }

    /// A command from the command line: status and text.
    fn command(&mut self, args: &[String]) -> (u8, String) {
        let target = |args: &[String]| -> Option<String> {
            args.iter().position(|a| a == "-t").and_then(|i| args.get(i + 1)).cloned()
        };
        let find = |s: &Server, name: Option<String>| -> Option<SessionId> {
            match name {
                Some(n) => s.sessions.iter().find(|(_, x)| x.name == n).map(|(k, _)| *k),
                None => s.sessions.iter().max_by_key(|(_, x)| x.used).map(|(k, _)| *k),
            }
        };
        let Some(cmd) = args.first() else { return (1, String::from("no command")) };
        match cmd.as_str() {
            "list-sessions" | "ls" => {
                let mut text = String::new();
                for (sid, s) in &self.sessions {
                    let (cols, rows) = s.pane.size();
                    let attached = self.clients.values().any(|c| c.state == State::Attached(*sid));
                    let a = if attached { " (attached)" } else { "" };
                    text.push_str(&format!("{}: {cols}x{rows}{a}\n", s.name));
                }
                if text.is_empty() { (1, String::from("no sessions")) } else { (0, text) }
            }
            "has-session" => match find(self, target(args)) {
                Some(_) => (0, String::new()),
                None => (1, String::from("can't find session")),
            },
            "kill-session" => match find(self, target(args)) {
                Some(sid) => {
                    self.end_session(sid, "killed");
                    (0, String::new())
                }
                None => (1, String::from("can't find session")),
            },
            "kill-server" => {
                let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
                for sid in ids {
                    self.end_session(sid, "server exited");
                }
                self.quit = true;
                (0, String::new())
            }
            "new-session" => {
                // new-session [-s name] [-x cols] [-y rows] [-c dir] [-- program args]
                let mut name = String::new();
                let (mut cols, mut rows, mut cwd) = (80u16, 24u16, String::new());
                let mut i = 1;
                let mut program = Vec::new();
                while i < args.len() {
                    let v = args.get(i + 1).cloned().unwrap_or_default();
                    match args[i].as_str() {
                        "-s" => name = v,
                        "-x" => cols = v.parse().unwrap_or(80),
                        "-y" => rows = v.parse().unwrap_or(24),
                        "-c" => cwd = v,
                        "--" => {
                            program = args[i + 1..].to_vec();
                            break;
                        }
                        other => return (1, format!("new-session: unknown option {other}")),
                    }
                    i += 2;
                }
                if !name.is_empty() && self.sessions.values().any(|s| s.name == name) {
                    return (1, format!("duplicate session: {name}"));
                }
                match self.new_session(&name, &program, &cwd, (cols, rows)) {
                    Ok(sid) => (0, format!("{}\n", self.sessions[&sid].name)),
                    Err(e) => (1, e),
                }
            }
            other => (1, format!("unknown command: {other}")),
        }
    }
}
