//! The server (the plan's sections 1, 5, 7 and 8): sessions of windows of
//! panes, kept while no terminal shows them; any number of clients, each a
//! terminal the server draws into with escape sequences.
//!
//! The arrangement (sessions, windows, layouts, what is current) is the
//! [`Model`]; this file owns the panes, the clients
//! and the sockets, and applies the model's sizes to the panes.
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

use patter_keys::{Chord, KeyCode, Sequence, SequenceMatcher, Step};
use patter_pty::{PtyConfig, WinSize};
use patter_render_vt::{Caps, CursorState, Frame, VCell, VtRenderer, pane_cursor};
use patter_session::gestures::{AUTOSCROLL, Outcome as GestureOutcome, Pointer};
use patter_vt::input::decode::{Decoder, Input};
use patter_vt::input::{
    Key, KeyAction, Mods as VtMods, MouseButton, MouseEvent, MouseEventKind, encode_focus, encode_key, encode_mouse,
    encode_paste,
};
use patter_vt::links::text_links;
use patter_vt::search::{Match, Search};
use patter_vt::{
    Attrs, ClipboardKind, CursorShape, Hyperlink, MouseTracking, Osc52, ScrollDelta, TermOptions, Terminal, osc52_reply,
};

use crate::command::{Command, Config, TerminalColors, clean_name};
use crate::compose::{Colors, Status, WindowLabel, draw_dividers, draw_outside, draw_prompt, draw_status, pane_colors};
use crate::copy::{CopyMode, Outcome as CopyOutcome};
use crate::keys::{chord_of, encode_for_pane, key_input};
use crate::layout::{Divider, Placed, Rect, Split};
use crate::model::{Model, Removed, SessionId, Window};
use crate::pane::{Pane, PaneId};
use crate::proto::{Create, Hello, Kind, MAJOR, Msg, read_msg};

/// What the server runs with.
#[derive(Clone, Debug)]
pub struct ServerOptions {
    /// The socket to listen on (its directory is checked: `paths`).
    pub socket: PathBuf,
    /// pitter's version (XTVERSION in panes, `TERM_PROGRAM_VERSION`).
    pub version: String,
    /// The configuration file given on the command line (else the default
    /// places are looked in).
    pub config: Option<PathBuf>,
}

/// After the last frame, the next is drawn at once; under a flood of
/// output, at most one per this interval.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);
/// Frames drawn at once, whatever the interval, after a client's input:
/// the echo of a key shows without waiting (keys come faster than the
/// interval when held down). Two: the key itself may draw a frame before
/// its echo comes (P7 measurements).
const PROMPT_FRAMES: u8 = 2;
/// Output queued for a client, at most, before frames wait for it to
/// drain: a slow terminal skips frames, it never slows a program.
const BACKLOG: usize = 1 << 20;
/// With no session ever made, the server leaves after this long.
const STARTUP_GRACE: Duration = Duration::from_secs(10);
/// Sessions at most (a bound on what a peer can make the server allocate).
const MAX_SESSIONS: usize = 1000;
/// Panes at most, all sessions together.
const MAX_PANES: usize = 2000;
/// How long a message stays in the status row.
const MESSAGE_TIME: Duration = Duration::from_secs(4);
/// Lines the wheel scrolls per notch (patter's).
const WHEEL_LINES: usize = 3;
/// Most matches a search keeps (patter's).
const MAX_MATCHES: usize = 20_000;

/// Sent to the outer terminal on attach: save the title, the alternate
/// screen, bracketed paste, focus reports, a fresh kitty flags entry, key
/// pass-through (patter then sends its session chords and Cmd: D-91)
/// (`pitter`'s client undoes all of it on leaving), and XTVERSION: what the
/// terminal is ([`Caps::refine`], D-93).
const SETUP: &[u8] = b"\x1b[22;0t\x1b[?1049h\x1b[?2004h\x1b[?1004h\x1b[>0u\x1b[?7288h\x1b[>0q";

type ClientId = u64;

enum Event {
    Connected(UnixStream),
    Msg(ClientId, Msg),
    Gone(ClientId),
    Pane(PaneId),
    Drained(ClientId),
    Reload,
}

/// Runs a server on `opts.socket` until its last session ends.
pub fn run(opts: ServerOptions) -> io::Result<()> {
    let listener = bind(&opts.socket)?;
    // Up: what would go to standard error now has nowhere to go (it was a
    // pipe to the client that started the server, which stops reading once
    // it answers; a print there panicked the server: test
    // `the_server_outlives_its_standard_error`).
    patter_pty::stderr_to_null()?;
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
    let reload_tx = tx.clone();
    let _ = patter_pty::on_sigusr1(move || {
        let _ = reload_tx.send(Event::Reload);
    });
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

/// What the server has set in a client's terminal, to follow the panes.
#[derive(Default)]
struct Outer {
    mouse: MouseTracking,
    kitty: u8,
    title: Option<String>,
    /// XTSHIFTESCAPE asked for (Shift+drag reaches pitter).
    shift_escape: bool,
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
    /// Frames left to draw at once ([`PROMPT_FRAMES`]).
    prompt: u8,
    outer: Outer,
    /// Bytes to send before the next frame (setup, bell, OSC 52).
    pending: Vec<u8>,
    /// A divider being dragged.
    drag: Option<Divider>,
    /// The pane a button went down in: it gets the motion and the release.
    mouse_pane: Option<PaneId>,
    /// Where each window's label is in the status row.
    status_spans: Vec<(u16, u16, u32)>,
    /// A message for the status row, until then.
    message: Option<(String, Instant)>,
    /// The find prompt, while it is open.
    find: Option<Find>,
    /// A drag selecting beyond a pane's edge: the pane, where the pointer
    /// is, when the view scrolls next.
    autoscroll: Option<(PaneId, Pointer, Instant)>,
}

impl Client {
    /// When its next frame may be drawn: at once (`now`) after a quiet
    /// spell or input, else an interval after the last.
    fn frame_due(&self, now: Instant) -> Instant {
        match self.last_frame {
            Some(l) if self.prompt == 0 => l + FRAME_INTERVAL,
            _ => now,
        }
    }
}

/// A search a client is making in a pane (the find prompt).
struct Find {
    pane: PaneId,
    search: Search,
    /// Opened by copy mode's `/` (down) or `?` (up): Enter moves its cursor.
    copy: Option<bool>,
}

/// A pane and what the server knows of it.
struct PaneEntry {
    pane: Pane,
    /// The title its program set (OSC 0/2).
    title: String,
    /// What it runs (its window's name when it sets no title).
    program: String,
    /// The mouse in it: the selection, drags, reports to its program.
    gestures: patter_session::gestures::Gestures,
    /// Its program asked for pitter's keys (mode 7288: a pitter inside),
    /// but `toggle_inner` keeps them here.
    keys_outer: bool,
    /// Copy mode, while it is on (D-94).
    copy: Option<CopyMode>,
}

/// Bookkeeping per session that is not the model's.
struct Meta {
    /// The client whose size the session has (S-4).
    active: Option<ClientId>,
    /// Last attached or typed into (for `attach` without a name).
    used: Instant,
    /// Where it was started (new panes start there when no better is known).
    cwd: Option<PathBuf>,
}

/// Who a command acts for: a session and one of its panes.
#[derive(Clone, Copy, Debug)]
struct Target {
    sid: SessionId,
    pane: PaneId,
}

struct Server {
    opts: ServerOptions,
    tx: mpsc::Sender<Event>,
    cfg: Config,
    /// Problems in the configuration, shown to each client that attaches.
    problems: Vec<String>,
    clients: BTreeMap<ClientId, Client>,
    /// Writers of clients that are gone, still sending their last messages
    /// (the server must not exit before they are out).
    closing: Vec<Out>,
    model: Model,
    meta: BTreeMap<SessionId, Meta>,
    panes: BTreeMap<PaneId, PaneEntry>,
    /// The bindings, as indexes into `commands` (the matcher wants `Copy`).
    bindings: Vec<(Sequence, usize)>,
    commands: Vec<Command>,
    /// The last selection made (what a middle click pastes).
    primary: String,
    next_client: ClientId,
    next_pane: PaneId,
    started: Instant,
    had_session: bool,
    quit: bool,
}

impl Server {
    fn new(opts: ServerOptions, tx: mpsc::Sender<Event>) -> Server {
        let (cfg, _, problems) = crate::command::load(opts.config.as_deref());
        let mut s = Server {
            opts,
            tx,
            model: Model::new(cfg.status),
            cfg,
            problems,
            clients: BTreeMap::new(),
            closing: Vec::new(),
            meta: BTreeMap::new(),
            panes: BTreeMap::new(),
            bindings: Vec::new(),
            commands: Vec::new(),
            primary: String::new(),
            next_client: 1,
            next_pane: 0,
            started: Instant::now(),
            had_session: false,
            quit: false,
        };
        s.model.renumber = s.cfg.renumber_windows;
        s.take_bindings();
        s
    }

    fn take_bindings(&mut self) {
        self.commands = self.cfg.bindings.iter().map(|(_, c)| c.clone()).collect();
        self.bindings = self.cfg.bindings.iter().enumerate().map(|(i, (k, _))| (k.clone(), i)).collect();
    }

    fn run(&mut self, rx: &mpsc::Receiver<Event>) {
        loop {
            let now = Instant::now();
            let next = self.next_deadline(now);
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
                || (self.model.sessions.is_empty()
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

    /// The earliest deadline, `now` if something is due at once.
    fn next_deadline(&self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut at = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        for c in self.clients.values() {
            if let Some(t) = c.esc_at {
                at(t);
            }
            if let Some((_, t)) = &c.message {
                at(*t);
            }
            if let Some((_, _, t)) = &c.autoscroll {
                at(*t);
            }
            if c.dirty && !c.out.waiting.load(Ordering::Acquire) {
                at(c.frame_due(now));
            }
        }
        if !self.had_session && self.model.sessions.is_empty() {
            at(self.started + STARTUP_GRACE);
        }
        next
    }

    fn deadlines(&mut self, now: Instant) {
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        for id in ids {
            let Some(c) = self.clients.get_mut(&id) else { continue };
            if c.message.as_ref().is_some_and(|(_, t)| *t <= now) {
                c.message = None;
                c.dirty = true;
            }
            if let Some((pane, ptr, t)) = c.autoscroll
                && t <= now
            {
                c.autoscroll = None;
                self.autoscroll(id, pane, ptr);
            }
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
            if c.dirty && now >= c.frame_due(now) {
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
            Event::Reload => {
                let text = self.reload();
                self.tell_all(&text);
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
            prompt: 0,
            outer: Outer::default(),
            pending: Vec::new(),
            drag: None,
            mouse_pane: None,
            status_spans: Vec::new(),
            message: None,
            find: None,
            autoscroll: None,
        };
        self.clients.insert(id, client);
    }

    /// Ends a connection, after `last` if given.
    fn finish(&mut self, id: ClientId, last: Option<Msg>) {
        let Some(mut c) = self.clients.remove(&id) else { return };
        if let Some(m) = last {
            c.out.send(&m);
        }
        c.out.close();
        self.closing.retain(|o| !o.done.load(Ordering::Acquire));
        self.closing.push(c.out);
        // The session takes the size of another client still on it.
        if let State::Attached(sid) = c.state
            && self.meta.get(&sid).is_some_and(|m| m.active == Some(id))
        {
            if let Some(m) = self.meta.get_mut(&sid) {
                m.active = None;
            }
            let other = self.clients.iter().rev().find(|(_, o)| o.state == State::Attached(sid)).map(|(k, _)| *k);
            if let Some(o) = other {
                self.activate(o);
            }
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
                if self.meta.get(&sid).is_some_and(|m| m.active == Some(id)) {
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
        let found = if h.session.is_empty() { self.last_used() } else { self.session_named(&h.session) };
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
        let caps = with_colors(Caps::from_env(&h.term, &h.colorterm), self.cfg.terminal_colors);
        let name = self.model.sessions[&sid].name.clone();
        let message = (!self.problems.is_empty()).then(|| self.problems.join("; "));
        let Some(c) = self.clients.get_mut(&id) else { return };
        c.state = State::Attached(sid);
        c.cols = h.cols.max(1);
        c.rows = h.rows.max(1);
        c.frame = Frame::new(c.cols as usize, c.rows as usize);
        c.renderer = VtRenderer::new(caps);
        c.pending.extend_from_slice(SETUP);
        c.dirty = true;
        c.message = message.map(|m| (m, Instant::now() + MESSAGE_TIME * 2));
        c.out.send(&Msg::Welcome { session: name });
        self.activate(id);
    }

    fn last_used(&self) -> Option<SessionId> {
        self.meta.iter().max_by_key(|(_, m)| m.used).map(|(k, _)| *k)
    }

    fn session_named(&self, name: &str) -> Option<SessionId> {
        self.model.sessions.iter().find(|(_, s)| s.name == name).map(|(k, _)| *k)
    }

    /// Starts a program (`program`, else the configured shell) in a new pane
    /// of `size`, for session `sid`.
    fn spawn_pane(
        &mut self,
        sid: SessionId,
        size: (u16, u16),
        cwd: Option<PathBuf>,
        program: &[String],
    ) -> Result<PaneId, String> {
        if self.panes.len() >= MAX_PANES {
            return Err(String::from("too many panes"));
        }
        let pid = self.next_pane;
        let ws = WinSize::new(size.0.max(2), size.1.max(1));
        let mut cfg = match (program.split_first(), &self.cfg.shell) {
            (Some((p, args)), _) => PtyConfig::command(p, args.iter().cloned(), ws),
            (None, Some(shell)) => PtyConfig::command(shell, std::iter::empty::<String>(), ws),
            (None, None) => PtyConfig::shell(ws),
        };
        cfg.cwd = cwd.or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        let term = self.pane_term();
        cfg.env = vec![
            (String::from("TERM"), term.to_string()),
            (String::from("TERM_PROGRAM"), String::from("pitter")),
            (String::from("TERM_PROGRAM_VERSION"), self.opts.version.clone()),
            // socket,server,session,pane (tmux's TMUX has the first three).
            (String::from("PITTER"), format!("{},{},{},{}", self.opts.socket.display(), std::process::id(), sid, pid)),
        ];
        let opts = self.pane_options(&term);
        let tx = self.tx.clone();
        let pane = Pane::spawn(pid, &cfg, opts, move || {
            let _ = tx.send(Event::Pane(pid));
        })
        .map_err(|e| format!("{}: {e}", cfg.program))?;
        let name = Path::new(&cfg.program).file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        self.next_pane += 1;
        let program = name.trim_start_matches('-').into();
        let gestures = Default::default();
        self.panes
            .insert(pid, PaneEntry { pane, title: String::new(), program, gestures, keys_outer: false, copy: None });
        Ok(pid)
    }

    /// `TERM` for a new pane: the `term` setting, else `patter` if its
    /// entry is installed, else `xterm-256color`.
    fn pane_term(&self) -> String {
        self.cfg.term.clone().unwrap_or_else(|| patter_session::terminfo::detect().to_string())
    }

    /// A pane terminal's options. The panes' colors of `[colors]` are its
    /// default colors (OSC 10 and 11 answer them: vim's `background`).
    fn pane_options(&self, term: &str) -> TermOptions {
        let mut palette = patter_vt::Palette::default();
        let rgb = |c: patter_vt::Color| match c.kind() {
            patter_vt::ColorKind::Rgb(r, g, b) => Some(patter_vt::Rgb { r, g, b }),
            patter_vt::ColorKind::Indexed(i) => Some(palette.colors[i as usize]),
            patter_vt::ColorKind::Default => None,
        };
        let (fg, bg) = (rgb(self.cfg.colors.pane.0), rgb(self.cfg.colors.pane.1));
        palette.foreground = fg.unwrap_or(palette.foreground);
        palette.background = bg.unwrap_or(palette.background);
        TermOptions {
            term_name: term.to_string(),
            version: self.opts.version.clone(),
            program: String::from("pitter"),
            scrollback_lines: self.cfg.scrollback_lines,
            osc52: if self.cfg.osc52 { Osc52::Copy } else { Osc52::Off },
            palette,
            ..TermOptions::default()
        }
    }

    /// Starts a session; its id, or an error for the user.
    fn new_session(
        &mut self,
        name: &str,
        program: &[String],
        cwd: &str,
        size: (u16, u16),
    ) -> Result<SessionId, String> {
        if self.model.sessions.len() >= MAX_SESSIONS {
            return Err(String::from("too many sessions"));
        }
        let name = clean_name(name).map_err(|_| format!("bad session name: {name:?}"))?;
        let name = if name.is_empty() {
            // The lowest free number, as tmux names them.
            (0..).map(|n: u32| n.to_string()).find(|n| self.session_named(n).is_none()).unwrap_or_default()
        } else {
            name
        };
        let size = if size.0 == 0 || size.1 == 0 { (80, 24) } else { size };
        let area = self.model.area_for(size);
        let cwd = if cwd.is_empty() { None } else { Some(PathBuf::from(cwd)) };
        let sid = self.model.next_session_id();
        let pid = self.spawn_pane(sid, (area.w, area.h), cwd.clone(), program)?;
        let got = self.model.add_session(name, size, pid);
        debug_assert_eq!(got, sid);
        self.meta.insert(sid, Meta { active: None, used: Instant::now(), cwd });
        self.had_session = true;
        Ok(sid)
    }

    /// `id` is now its session's active client: the session takes its size.
    fn activate(&mut self, id: ClientId) {
        let Some(State::Attached(sid)) = self.clients.get(&id).map(|c| c.state) else { return };
        let Some(m) = self.meta.get_mut(&sid) else { return };
        m.used = Instant::now();
        if m.active != Some(id) {
            m.active = Some(id);
            self.size_session(sid, id);
        }
    }

    fn size_session(&mut self, sid: SessionId, id: ClientId) {
        let Some((cols, rows)) = self.clients.get(&id).map(|c| (c.cols, c.rows)) else { return };
        self.model.set_size(sid, (cols, rows));
        self.changed(sid, None);
    }

    /// After the model changed: panes take their sizes, a pane that lost
    /// or gained the focus is told (if it asked), the clients redraw.
    fn changed(&mut self, sid: SessionId, before: Option<PaneId>) {
        for (pid, (w, h)) in self.model.sizes(sid) {
            if let Some(e) = self.panes.get_mut(&pid) {
                e.pane.resize(w, h);
            }
        }
        let now = self.model.active(sid);
        if let Some(b) = before
            && now != Some(b)
        {
            self.to_pane(b, |m, out| encode_focus(false, m, out));
            if let Some(n) = now {
                self.to_pane(n, |m, out| encode_focus(true, m, out));
            }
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

    /// Bytes for a pane, made with its modes.
    fn to_pane(&self, pid: PaneId, f: impl FnOnce(&patter_vt::Modes, &mut Vec<u8>)) {
        let Some(e) = self.panes.get(&pid) else { return };
        let mut out = Vec::new();
        f(e.pane.shared.lock_main().term.modes(), &mut out);
        if !out.is_empty() {
            e.pane.send(out);
        }
    }

    fn input(&mut self, id: ClientId, bytes: &[u8]) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        c.prompt = PROMPT_FRAMES;
        let mut evs = Vec::new();
        c.decoder.feed(bytes, &mut evs);
        c.esc_at = c.decoder.pending().then(|| Instant::now() + self.cfg.escape_time);
        self.activate(id);
        for ev in evs {
            self.input_event(id, ev);
        }
    }

    fn input_event(&mut self, id: ClientId, ev: Input) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let State::Attached(sid) = c.state else { return };
        if c.find.is_some() {
            match &ev {
                Input::Key(k) if k.action != KeyAction::Release => return self.find_key(id, k),
                Input::Key(_) => return,
                Input::Paste(b) => {
                    let text = String::from_utf8_lossy(b);
                    let line = text.lines().next().unwrap_or_default().to_string();
                    return self.find_edit(id, |t| t.push_str(&line));
                }
                _ => {}
            }
        }
        if let Input::Key(k) = &ev
            && k.action != KeyAction::Release
        {
            let (code, mods) = chord_of(k);
            let was_pending = !c.matcher.pending().is_empty();
            // A pitter inside the active pane asked for the keys (9.3): a
            // chord bound here by itself goes to it, but for toggle_inner;
            // the leader's sequences stay here (the leader twice sends it in).
            if !was_pending
                && let Some(pid) = self.model.active(sid)
                && self.keys_inward(pid)
                && let Some(cmd) = self.direct_binding(code, mods)
                && *cmd != Command::ToggleInner
                && !(*cmd == Command::Copy && self.panes.get(&pid).is_some_and(|e| e.gestures.selection().is_some()))
            {
                let out = patter_session::keys::passthrough(code, mods);
                if let Some(e) = self.panes.get(&pid) {
                    e.pane.send(out);
                }
                return;
            }
            let Some(c) = self.clients.get_mut(&id) else { return };
            match c.matcher.key(&self.bindings, code, mods) {
                Step::Action(i) => {
                    c.dirty |= was_pending;
                    let cmd = self.commands[i].clone();
                    if let Some(pane) = self.model.active(sid)
                        && let Err(e) = self.run_command(Some(id), Target { sid, pane }, &cmd)
                        && let Some(c) = self.clients.get_mut(&id)
                    {
                        c.message = Some((e, Instant::now() + MESSAGE_TIME));
                        c.dirty = true;
                    }
                    return;
                }
                Step::Pending => {
                    c.dirty = true; // the status row shows the keys so far
                    return;
                }
                // The leader, then a key bound to nothing: both are dropped
                // (as tmux does), not typed.
                Step::NoMatch if was_pending => {
                    c.dirty = true;
                    return;
                }
                Step::NoMatch => {}
            }
            if let Some(pid) = self.model.active(sid)
                && self.panes.get(&pid).is_some_and(|e| e.copy.is_some())
            {
                return self.copy_key(id, sid, pid, code, mods);
            }
        }
        let Some(pid) = self.model.active(sid) else { return };
        match ev {
            Input::Mouse(m) => self.mouse(id, sid, m),
            Input::Key(k) => {
                let Some(e) = self.panes.get(&pid) else { return };
                let mut out = Vec::new();
                let scrolled = {
                    let mut g = e.pane.shared.lock_main();
                    // Typing returns a scrolled-back pane to the live screen.
                    let scrolled = k.action != KeyAction::Release && g.term.display_offset() > 0;
                    if scrolled {
                        g.term.scroll_display(ScrollDelta::Bottom);
                    }
                    if g.term.modes().key_passthrough && k.mods.has(VtMods::SUPER) {
                        // Cmd goes on only to a program that asked (as patter).
                        if k.action != KeyAction::Release {
                            let (code, mods) = chord_of(&k);
                            out = patter_session::keys::passthrough(code, mods);
                        }
                    } else {
                        encode_for_pane(&k, g.term.modes(), &mut out);
                    }
                    scrolled
                };
                e.pane.send(out);
                if scrolled {
                    self.mark_dirty(sid);
                }
            }
            // Checked again for the pane, bracketed or not (D-79).
            Input::Paste(b) => self.to_pane(pid, |m, out| encode_paste(&String::from_utf8_lossy(&b), m, true, out)),
            Input::Focus(f) => self.to_pane(pid, |m, out| encode_focus(f, m, out)),
            Input::Reply(r) => {
                // XTVERSION's answer: what the terminal is.
                if self.cfg.terminal_colors == TerminalColors::Auto
                    && let Some(text) = r.strip_prefix(b"\x1bP>|")
                    && let Some(c) = self.clients.get_mut(&id)
                {
                    let text = String::from_utf8_lossy(text);
                    let text = text.trim_end_matches(['\x1b', '\\', '\x07', '\u{9c}']);
                    let caps = c.renderer.caps().refine(text);
                    if caps != c.renderer.caps() {
                        c.renderer.set_caps(caps);
                        c.dirty = true;
                    }
                }
            }
        }
    }

    /// The outer terminal's mouse (the plan's section 8): the status row
    /// chooses windows; with `mouse` on, a press focuses the pane under it,
    /// a drag on a divider moves it, the wheel scrolls; a program that asked
    /// for the mouse gets it in its own cells. With `mouse` off the active
    /// pane alone gets it.
    fn mouse(&mut self, id: ClientId, sid: SessionId, m: MouseEvent) {
        let Some(c) = self.clients.get(&id) else { return };
        if self.model.status_row(c.rows) == Some(m.row) {
            if m.kind == MouseEventKind::Press && m.button == MouseButton::Left {
                let hit = c.status_spans.iter().find(|(a, b, _)| (*a..*b).contains(&m.col)).map(|s| s.2);
                let before = self.model.active(sid);
                if let Some(index) = hit
                    && self.model.select_window(sid, index)
                {
                    self.changed(sid, before);
                }
            }
            return;
        }
        let placed = self.model.placed(sid);
        if !self.cfg.mouse {
            if let Some(a) = self.model.active(sid) {
                self.mouse_to(&placed, a, m, false);
            }
            return;
        }
        let wheel = matches!(m.button, MouseButton::WheelUp | MouseButton::WheelDown);
        let Some(c) = self.clients.get_mut(&id) else { return };
        match m.kind {
            MouseEventKind::Press if wheel => {
                if let Some(p) = placed.pane_at(m.col, m.row) {
                    self.wheel(&placed, p, m);
                }
            }
            MouseEventKind::Press => {
                if m.button == MouseButton::Left
                    && let Some(d) = placed.divider_at(m.col, m.row)
                {
                    c.drag = Some(d.clone());
                    return;
                }
                let Some(p) = placed.pane_at(m.col, m.row) else { return };
                c.mouse_pane = Some(p);
                let before = self.model.active(sid);
                if self.model.focus_pane(p) {
                    self.changed(sid, before);
                }
                self.pane_mouse(id, &placed, p, m);
            }
            MouseEventKind::Motion => {
                if let Some(d) = &c.drag {
                    let pos = if d.split == Split::Right { m.col } else { m.row };
                    let (path, area) = (d.path.clone(), d.area);
                    self.model.place_divider(sid, &path, area, pos);
                    self.changed(sid, None);
                } else if let Some(p) = c.mouse_pane {
                    self.pane_mouse(id, &placed, p, m);
                } else if let Some(p) = placed.pane_at(m.col, m.row) {
                    self.pane_mouse(id, &placed, p, m);
                }
            }
            MouseEventKind::Release => {
                if c.drag.take().is_some() {
                    return;
                }
                c.autoscroll = None;
                match c.mouse_pane.take() {
                    Some(p) => self.pane_mouse(id, &placed, p, m),
                    None => {
                        if let Some(p) = placed.pane_at(m.col, m.row) {
                            self.pane_mouse(id, &placed, p, m);
                        }
                    }
                }
            }
        }
    }

    /// A mouse event to pane `p`, in its cells, if its program asked for
    /// the mouse (`clamp`: a drag that left the pane is reported at its
    /// edge, as a terminal reports one that left its window).
    fn mouse_to(&self, placed: &Placed, p: PaneId, m: MouseEvent, clamp: bool) {
        let Some(r) = placed.rect(p) else { return };
        if !clamp && !r.contains(m.col, m.row) {
            return;
        }
        let ev = MouseEvent {
            col: m.col.saturating_sub(r.x).min(r.w.saturating_sub(1)),
            row: m.row.saturating_sub(r.y).min(r.h.saturating_sub(1)),
            px: 0,
            py: 0,
            ..m
        };
        self.to_pane(p, |modes, out| {
            encode_mouse(ev, modes, out);
        });
    }

    /// Pane `p`'s program asked for pitter's keys and they are not kept
    /// here (`toggle_inner`).
    fn keys_inward(&self, p: PaneId) -> bool {
        self.panes.get(&p).is_some_and(|e| !e.keys_outer && e.pane.shared.lock_main().term.modes().key_passthrough)
    }

    /// The command bound to this chord alone (not a sequence), if any.
    fn direct_binding(&self, code: KeyCode, mods: patter_keys::Mods) -> Option<&Command> {
        let chord = Chord { key: code, mods };
        let i = self.bindings.iter().rev().find(|(s, _)| s.0.len() == 1 && s.0[0] == chord)?.1;
        Some(&self.commands[i]).filter(|c| **c != Command::None)
    }

    /// A press, motion or release in (or dragged from) pane `p`: patter's
    /// gestures, in the pane's cells (`patter_session::gestures`).
    fn pane_mouse(&mut self, id: ClientId, placed: &Placed, p: PaneId, m: MouseEvent) {
        let Some(r) = placed.rect(p) else { return };
        let below = |v: u16, start: u16, len: u16| -> i32 {
            if v < start {
                -i32::from(start - v)
            } else if v >= start + len {
                i32::from(v - (start + len)) + 1
            } else {
                0
            }
        };
        let ptr = Pointer {
            outside: below(m.row, r.y, r.h),
            ..Pointer::cell(
                usize::from(m.row.saturating_sub(r.y).min(r.h.saturating_sub(1))),
                usize::from(m.col.saturating_sub(r.x).min(r.w.saturating_sub(1))),
            )
        };
        let mods = key_mods(m.mods);
        let Some(e) = self.panes.get_mut(&p) else { return };
        let out = {
            let g = e.pane.shared.lock_main();
            match (m.kind, key_button(m.button)) {
                (MouseEventKind::Press, Some(b)) => e.gestures.press(&g.term, b, ptr, mods, Instant::now()),
                (MouseEventKind::Release, Some(b)) => e.gestures.release(&g.term, b, ptr, mods),
                (MouseEventKind::Motion, _) => e.gestures.motion(&g.term, ptr, mods),
                _ => GestureOutcome::default(),
            }
        };
        self.gesture(id, p, ptr, out);
    }

    /// Acts on what the gestures of pane `p` asked for.
    fn gesture(&mut self, id: ClientId, p: PaneId, ptr: Pointer, out: GestureOutcome) {
        if let Some(e) = self.panes.get(&p)
            && !out.to_program.is_empty()
        {
            e.pane.send(out.to_program);
        }
        if out.paste_primary && !self.primary.is_empty() {
            let text = self.primary.clone();
            self.to_pane(p, |m, o| encode_paste(&text, m, true, o));
        }
        if out.selected {
            self.selected(id, p);
        }
        if let Some(c) = self.clients.get_mut(&id) {
            c.dirty |= out.redraw;
            c.autoscroll = match c.autoscroll {
                _ if !out.autoscroll => None,
                Some((_, _, t)) => Some((p, ptr, t)),
                None => Some((p, ptr, Instant::now() + AUTOSCROLL)),
            };
        }
        if out.redraw
            && let Some((sid, _)) = self.model.find_pane(p)
        {
            self.mark_dirty(sid);
        }
    }

    /// A drag beyond pane `p`'s edge: its view scrolls a step.
    fn autoscroll(&mut self, id: ClientId, p: PaneId, ptr: Pointer) {
        let Some(e) = self.panes.get_mut(&p) else { return };
        let out = e.gestures.autoscroll(&mut e.pane.shared.lock_main().term, ptr);
        self.gesture(id, p, ptr, out);
    }

    /// A selection was made in pane `p` (a drag ended, select all): it is
    /// what a middle click pastes, and goes to the terminal's primary
    /// selection (and its clipboard with `copy_on_select`).
    fn selected(&mut self, id: ClientId, p: PaneId) {
        let Some(e) = self.panes.get(&p) else { return };
        let text = e.gestures.text(&e.pane.shared.lock_main().term, &self.cfg.word_separators);
        if text.is_empty() {
            return;
        }
        let Some(c) = self.clients.get_mut(&id) else { return };
        c.pending.extend_from_slice(&osc52_reply(ClipboardKind::Primary, text.as_bytes()));
        if self.cfg.copy_on_select {
            c.pending.extend_from_slice(&osc52_reply(ClipboardKind::Clipboard, text.as_bytes()));
        }
        c.dirty = true;
        self.primary = text;
    }

    /// A key in copy mode (pane `pid`'s): its cursor moves, its selection
    /// is shown, copied, or it ends.
    fn copy_key(&mut self, id: ClientId, sid: SessionId, pid: PaneId, code: KeyCode, mods: patter_keys::Mods) {
        let Some(e) = self.panes.get_mut(&pid) else { return };
        let Some(m) = e.copy.as_mut() else { return };
        let out = {
            let mut g = e.pane.shared.lock_main();
            let out = m.key(&mut g.term, code, mods);
            copy_selection(m, &mut e.gestures, &g.term, out);
            out
        };
        self.copy_outcome(id, sid, pid, out);
    }

    /// Acts on what a key in copy mode asked for.
    fn copy_outcome(&mut self, id: ClientId, sid: SessionId, pid: PaneId, out: CopyOutcome) {
        match out {
            CopyOutcome::Moved | CopyOutcome::Cleared => {}
            CopyOutcome::Copy => {
                if let Some(e) = self.panes.get(&pid) {
                    let text = e.gestures.text(&e.pane.shared.lock_main().term, &self.cfg.word_separators);
                    if !text.is_empty() {
                        self.selected(id, pid);
                        if let Some(c) = self.clients.get_mut(&id) {
                            c.pending.extend_from_slice(&osc52_reply(ClipboardKind::Clipboard, text.as_bytes()));
                        }
                    }
                }
                self.leave_copy(pid);
            }
            CopyOutcome::Leave => self.leave_copy(pid),
            CopyOutcome::Prompt { down } => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.find = Some(Find { pane: pid, search: Search::new(MAX_MATCHES), copy: Some(down) });
                }
            }
            CopyOutcome::Message(text) => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.message = Some((text.to_string(), Instant::now() + MESSAGE_TIME));
                }
            }
        }
        if let Some(c) = self.clients.get_mut(&id) {
            c.dirty = true;
        }
        self.mark_dirty(sid);
    }

    /// Copy mode ends in pane `pid`: no selection, the view back at the
    /// bottom (as tmux).
    fn leave_copy(&mut self, pid: PaneId) {
        let Some(e) = self.panes.get_mut(&pid) else { return };
        if e.copy.take().is_some() {
            e.gestures.clear();
            e.pane.shared.lock_main().term.scroll_display(ScrollDelta::Bottom);
        }
    }

    /// A key while the find prompt is open: typing searches, Enter (and Up)
    /// goes to the next older match, Shift+Enter (and Down) the next newer,
    /// Escape closes it.
    fn find_key(&mut self, id: ClientId, k: &patter_vt::input::decode::KeyInput) {
        let (code, mods) = chord_of(k);
        match code {
            KeyCode::Escape => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.find = None;
                    c.dirty = true;
                }
            }
            KeyCode::Enter | KeyCode::KpEnter
                if self.clients.get(&id).is_some_and(|c| c.find.as_ref().is_some_and(|f| f.copy.is_some())) =>
            {
                self.copy_search(id)
            }
            KeyCode::Enter | KeyCode::KpEnter => self.find_step(id, mods.shift),
            KeyCode::Up => self.find_step(id, false),
            KeyCode::Down => self.find_step(id, true),
            KeyCode::Backspace => self.find_edit(id, |t| {
                t.pop();
            }),
            KeyCode::Char('u') if mods.ctrl => self.find_edit(id, String::clear),
            _ if !k.text.is_empty() && !k.text.chars().any(char::is_control) => {
                let text = k.text.clone();
                self.find_edit(id, |t| t.push_str(&text));
            }
            _ => {}
        }
    }

    /// Enter in the prompt copy mode opened: the prompt closes, and copy
    /// mode's cursor goes to the first match from it (`n` repeats).
    fn copy_search(&mut self, id: ClientId) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let Some(f) = c.find.take() else { return };
        c.dirty = true;
        let State::Attached(sid) = c.state else { return };
        let Some(e) = self.panes.get_mut(&f.pane) else { return };
        let Some(m) = e.copy.as_mut() else { return };
        let out = {
            let mut g = e.pane.shared.lock_main();
            let out = m.search(&mut g.term, f.search.text(), f.copy.unwrap_or(true));
            copy_selection(m, &mut e.gestures, &g.term, out);
            out
        };
        self.copy_outcome(id, sid, f.pane, out);
    }

    /// The find prompt's text changed: the matches are found again and the
    /// newest one at or above the bottom of the view is shown.
    fn find_edit(&mut self, id: ClientId, f: impl FnOnce(&mut String)) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let Some(find) = &mut c.find else { return };
        c.dirty = true;
        let mut text = find.search.text().to_string();
        f(&mut text);
        if text.chars().count() > 200 {
            return;
        }
        find.search.set_text(&text);
        let Some(e) = self.panes.get(&find.pane) else { return };
        let mut g = e.pane.shared.lock_main();
        find.search.update(&g.term);
        let bottom = g.term.view_top() + g.term.size().rows as usize;
        let ms = find.search.matches();
        let at = ms.iter().rposition(|m| m.start.0 < bottom).or_else(|| ms.len().checked_sub(1));
        find.search.set_current(at);
        if let Some(m) = find.search.current_match() {
            show_match(&mut g.term, m);
        }
    }

    fn find_step(&mut self, id: ClientId, newer: bool) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let Some(find) = &mut c.find else { return };
        c.dirty = true;
        let Some(e) = self.panes.get(&find.pane) else { return };
        let mut g = e.pane.shared.lock_main();
        find.search.update(&g.term);
        find.search.step(newer);
        if let Some(m) = find.search.current_match() {
            show_match(&mut g.term, m);
        }
    }

    /// The wheel over pane `p`: to its program if it asked for the mouse,
    /// as arrows on the alternate screen, else its scrollback (patter's).
    fn wheel(&mut self, placed: &Placed, p: PaneId, m: MouseEvent) {
        let Some(e) = self.panes.get(&p) else { return };
        let up = m.button == MouseButton::WheelUp;
        let mut g = e.pane.shared.lock_main();
        let modes = *g.term.modes();
        if modes.mouse != MouseTracking::None {
            drop(g);
            return self.mouse_to(placed, p, m, false);
        }
        if modes.alt_screen {
            let mut out = Vec::new();
            for _ in 0..WHEEL_LINES {
                encode_key(if up { Key::Up } else { Key::Down }, VtMods::NONE, &modes, &mut out);
            }
            drop(g);
            e.pane.send(out);
            return;
        }
        let n = WHEEL_LINES as isize;
        g.term.scroll_display(ScrollDelta::Lines(if up { n } else { -n }));
        drop(g);
        if let Some((sid, _)) = self.model.find_pane(p) {
            self.mark_dirty(sid);
        }
    }

    /// Runs a command for the pane in `t` (`client`: from its keys).
    fn run_command(&mut self, client: Option<ClientId>, t: Target, cmd: &Command) -> Result<String, String> {
        let Target { sid, pane } = t;
        let before = self.model.active(sid);
        // The commands that act through the active pane make the pane
        // named active first (a command line's; keys name the active pane).
        // The others act on the pane named, or on its window or session,
        // without moving the focus: a script in a pane steals nothing.
        let through_active = matches!(
            cmd,
            Command::Focus(_)
                | Command::NextPane
                | Command::PreviousPane
                | Command::LastPane
                | Command::Zoom
                | Command::Resize(..)
        );
        if through_active && before != Some(pane) {
            self.model.focus_pane(pane);
        }
        match cmd {
            Command::SplitRight => self.split(sid, pane, Split::Right)?,
            Command::SplitDown => self.split(sid, pane, Split::Down)?,
            Command::ClosePane => {
                self.close_pane(pane);
                return Ok(String::new());
            }
            Command::Focus(d) => {
                self.model.focus(sid, *d);
            }
            Command::NextPane => {
                self.model.cycle_pane(sid, true);
            }
            Command::PreviousPane => {
                self.model.cycle_pane(sid, false);
            }
            Command::LastPane => {
                self.model.last_pane(sid);
            }
            Command::NewWindow => {
                let area = self.model.area(sid);
                let cwd = self.pane_cwd(sid, pane);
                let p = self.spawn_pane(sid, (area.w, area.h), cwd, &[])?;
                self.model.add_window(sid, p);
            }
            Command::NextWindow => {
                self.model.cycle_window(sid, true);
            }
            Command::PreviousWindow => {
                self.model.cycle_window(sid, false);
            }
            Command::LastWindow => {
                self.model.last_window(sid);
            }
            Command::SelectWindow(n) => {
                if !self.model.sessions[&sid].windows.iter().any(|w| w.index == *n) {
                    return Err(format!("no window {n}"));
                }
                self.model.select_window(sid, *n);
            }
            Command::SwapWindowLeft | Command::SwapWindowRight => {
                let by = if *cmd == Command::SwapWindowLeft { -1 } else { 1 };
                if !self.model.swap_window(sid, by) {
                    return Err(String::from("no window there"));
                }
            }
            Command::KillWindow => {
                for p in self.model.panes_beside(pane) {
                    self.close_pane(p);
                }
                return Ok(String::new());
            }
            Command::Zoom => {
                self.model.toggle_zoom(sid);
            }
            Command::Resize(d, n) => {
                self.model.resize(sid, *d, *n);
            }
            Command::RenameWindow(name) => {
                self.model.rename_window(pane, name);
            }
            Command::RenameSession(name) => {
                if self.session_named(name).is_some_and(|s| s != sid) {
                    return Err(format!("duplicate session: {name}"));
                }
                if let Some(s) = self.model.sessions.get_mut(&sid) {
                    s.name = name.clone();
                }
            }
            Command::Detach => {
                let name = self.model.sessions.get(&sid).map(|s| s.name.clone()).unwrap_or_default();
                let reason = format!("detached (from session {name})");
                let ids: Vec<ClientId> = match client {
                    Some(c) => vec![c],
                    None => {
                        self.clients.iter().filter(|(_, c)| c.state == State::Attached(sid)).map(|(k, _)| *k).collect()
                    }
                };
                for id in ids {
                    self.close(id, Some(&reason));
                }
                return Ok(String::new());
            }
            Command::KillSession => {
                self.end_session(sid, "killed");
                return Ok(String::new());
            }
            Command::SendLeader => {
                if let Some(k) = Chord::parse(&self.cfg.leader).as_ref().and_then(key_input) {
                    self.to_pane(pane, |modes, out| encode_for_pane(&k, modes, out));
                }
                return Ok(String::new());
            }
            Command::ReloadConfig => {
                let text = self.reload();
                if client.is_some() {
                    self.tell_all(&text);
                }
                return if self.problems.is_empty() { Ok(format!("{text}\n")) } else { Err(text) };
            }
            Command::ScrollPageUp => self.scroll(pane, ScrollDelta::PageUp),
            Command::ScrollPageDown => self.scroll(pane, ScrollDelta::PageDown),
            Command::ScrollLineUp => self.scroll(pane, ScrollDelta::Lines(1)),
            Command::ScrollLineDown => self.scroll(pane, ScrollDelta::Lines(-1)),
            Command::ScrollTop => self.scroll(pane, ScrollDelta::Top),
            Command::ScrollBottom => self.scroll(pane, ScrollDelta::Bottom),
            Command::PreviousPrompt | Command::NextPrompt => {
                let up = *cmd == Command::PreviousPrompt;
                if let Some(e) = self.panes.get(&pane) {
                    let mut g = e.pane.shared.lock_main();
                    let top = g.term.view_top();
                    match g.term.prompt_line(top, up) {
                        Some(line) => g.term.scroll_to_line(line),
                        None if !up => g.term.scroll_display(ScrollDelta::Bottom),
                        None => {}
                    }
                }
            }
            Command::ClearScrollback => {
                if let Some(e) = self.panes.get(&pane) {
                    e.pane.shared.lock_main().term.clear_scrollback();
                }
            }
            Command::Reset => {
                if let Some(e) = self.panes.get(&pane) {
                    let mut g = e.pane.shared.lock_main();
                    let patter_session::io::Shared { term, host, .. } = &mut *g;
                    term.reset(host);
                }
            }
            Command::Copy => {
                let Some(e) = self.panes.get(&pane) else { return Ok(String::new()) };
                let text = e.gestures.text(&e.pane.shared.lock_main().term, &self.cfg.word_separators);
                if text.is_empty() {
                    return Err(String::from("nothing selected"));
                }
                let to = client.or_else(|| self.meta.get(&sid).and_then(|m| m.active));
                let Some(c) = to.and_then(|id| self.clients.get_mut(&id)) else {
                    return Err(String::from("no terminal to copy to"));
                };
                c.pending.extend_from_slice(&osc52_reply(ClipboardKind::Clipboard, text.as_bytes()));
                c.dirty = true;
                return Ok(String::new());
            }
            Command::SelectAll => {
                let Some(e) = self.panes.get_mut(&pane) else { return Ok(String::new()) };
                if e.gestures.select_all(&e.pane.shared.lock_main().term)
                    && let Some(id) = client.or_else(|| self.meta.get(&sid).and_then(|m| m.active))
                {
                    self.selected(id, pane);
                }
            }
            Command::ToggleInner => {
                let Some(e) = self.panes.get_mut(&pane) else { return Ok(String::new()) };
                e.keys_outer = !e.keys_outer;
                let asked = e.pane.shared.lock_main().term.modes().key_passthrough;
                let text = match (asked, e.keys_outer) {
                    (false, _) => "this pane's program does not ask for pitter's keys",
                    (true, true) => "keys: this pitter",
                    (true, false) => "keys: the pitter inside",
                };
                if let Some(c) = client.and_then(|id| self.clients.get_mut(&id)) {
                    c.message = Some((text.to_string(), Instant::now() + MESSAGE_TIME));
                }
                self.mark_dirty(sid);
                return Ok(format!("{text}\n"));
            }
            Command::Find => {
                let to = client.or_else(|| self.meta.get(&sid).and_then(|m| m.active));
                let Some(c) = to.and_then(|id| self.clients.get_mut(&id)) else {
                    return Err(String::from("no terminal to search in"));
                };
                c.find = Some(Find { pane, search: Search::new(MAX_MATCHES), copy: None });
            }
            Command::CopyMode => {
                let Some(e) = self.panes.get_mut(&pane) else { return Ok(String::new()) };
                if e.copy.is_none() {
                    e.copy = CopyMode::new(&e.pane.shared.lock_main().term);
                }
            }
            Command::None => {}
        }
        self.changed(sid, before);
        Ok(String::new())
    }

    fn scroll(&self, pane: PaneId, d: ScrollDelta) {
        if let Some(e) = self.panes.get(&pane) {
            e.pane.shared.lock_main().term.scroll_display(d);
        }
    }

    /// Where a pane made from `pane` starts: its foreground program's
    /// directory, else where the session started.
    fn pane_cwd(&self, sid: SessionId, pane: PaneId) -> Option<PathBuf> {
        self.panes.get(&pane).and_then(|e| e.pane.cwd()).or_else(|| self.meta.get(&sid).and_then(|m| m.cwd.clone()))
    }

    fn split(&mut self, sid: SessionId, pane: PaneId, split: Split) -> Result<(), String> {
        let size = self.model.split_size(pane, split).ok_or_else(|| String::from("no room to split this pane"))?;
        let cwd = self.pane_cwd(sid, pane);
        let new = self.spawn_pane(sid, size, cwd, &[])?;
        self.model.split(pane, split, new);
        Ok(())
    }

    /// Closes a pane (its program is hung up), and its window and session
    /// if it was their last.
    fn close_pane(&mut self, pid: PaneId) {
        let before = self.model.find_pane(pid).and_then(|(sid, _)| self.model.active(sid));
        let removed = self.model.remove_pane(pid);
        self.panes.remove(&pid); // hangs the program up if it is still there
        match removed {
            Some(Removed::Pane(sid) | Removed::Window(sid)) => self.changed(sid, before.filter(|b| *b != pid)),
            Some(Removed::Session(sid)) => self.end_session(sid, "exited"),
            None => {}
        }
    }

    /// A pane's program wrote something (or ended).
    fn pane_output(&mut self, pid: PaneId) {
        let Some(e) = self.panes.get_mut(&pid) else { return };
        e.pane.queued.store(false, Ordering::Release);
        let (title, bell, clips, eof) = {
            let mut g = e.pane.shared.lock_main();
            let h = &mut g.host;
            let r = (h.title.take(), std::mem::take(&mut h.bell), std::mem::take(&mut h.clipboard), g.eof);
            g.host.clipboard_queries.clear(); // reads stay off
            r
        };
        if let Some(t) = title {
            e.title = t.chars().filter(|c| !c.is_control()).collect();
        }
        if eof {
            return self.close_pane(pid);
        }
        let Some((sid, _)) = self.model.find_pane(pid) else { return };
        for c in self.clients.values_mut() {
            if c.state != State::Attached(sid) {
                continue;
            }
            c.dirty = true;
            if bell {
                c.pending.push(0x07);
            }
            for (kind, data) in &clips {
                c.pending.extend_from_slice(&osc52_reply(*kind, data));
            }
        }
    }

    fn end_session(&mut self, sid: SessionId, reason: &str) {
        let panes = self.model.remove_session(sid);
        self.meta.remove(&sid);
        let ids: Vec<ClientId> =
            self.clients.iter().filter(|(_, c)| c.state == State::Attached(sid)).map(|(id, _)| *id).collect();
        for id in ids {
            self.close(id, Some(reason));
        }
        for p in panes {
            self.panes.remove(&p); // hangs the programs up
        }
    }

    /// Reads the configuration again; what to tell the user.
    fn reload(&mut self) -> String {
        let (cfg, path, problems) = crate::command::load(self.opts.config.as_deref());
        let status_moved = cfg.status != self.cfg.status;
        self.cfg = cfg;
        self.problems = problems;
        self.model.renumber = self.cfg.renumber_windows;
        // New colors for what the panes answer (OSC 10, 11); the scrollback
        // size applies to new panes only.
        let opts = self.pane_options(&self.pane_term());
        for e in self.panes.values() {
            e.pane.shared.lock_main().term.set_options(opts.clone());
        }
        self.take_bindings();
        for c in self.clients.values_mut() {
            c.matcher.reset();
            c.dirty = true;
        }
        if status_moved {
            self.model.status = self.cfg.status;
            let sids: Vec<SessionId> = self.model.sessions.keys().copied().collect();
            for sid in sids {
                self.changed(sid, None);
            }
        }
        match (path, self.problems.is_empty()) {
            (_, false) => self.problems.join("; "),
            (Some(p), true) => format!("read {}", p.display()),
            (None, true) => String::from("no configuration file: the defaults"),
        }
    }

    /// A message in every attached client's status row.
    fn tell_all(&mut self, text: &str) {
        let until = Instant::now() + MESSAGE_TIME;
        for c in self.clients.values_mut() {
            if matches!(c.state, State::Attached(_)) {
                c.message = Some((text.to_string(), until));
                c.dirty = true;
            }
        }
    }

    /// What a pane is called: its program's title, else the program.
    fn pane_name(&self, p: PaneId) -> String {
        self.panes
            .get(&p)
            .map_or_else(String::new, |e| if e.title.is_empty() { e.program.clone() } else { e.title.clone() })
    }

    /// A window's name: the one given, else its active pane's.
    fn window_name(&self, w: &Window) -> String {
        w.name.clone().unwrap_or_else(|| self.pane_name(w.active))
    }

    /// Draws what changed for client `id`.
    fn render(&mut self, id: ClientId) {
        let Some(c) = self.clients.get(&id) else { return };
        let State::Attached(sid) = c.state else { return };
        let Some(s) = self.model.sessions.get(&sid) else { return };
        if c.out.queued.load(Ordering::Acquire) > BACKLOG {
            c.out.waiting.store(true, Ordering::Release);
            return;
        }
        let (cols, rows) = (c.cols, c.rows);
        let placed = self.model.placed(sid);
        let area = self.model.area(sid);
        let status_row = self.model.status_row(rows);
        // The client's rows for windows.
        let region = self.model.area_for((cols, rows));
        let active = s.window().active;
        let mut status = status_row.map(|_| Status {
            session: s.name.clone(),
            windows: s
                .windows
                .iter()
                .map(|w| WindowLabel {
                    index: w.index,
                    name: self.window_name(w),
                    current: w.id == s.current,
                    last: Some(w.id) == s.last_window,
                    zoomed: w.zoomed,
                })
                .collect(),
            right: String::new(),
            message: false,
        });
        let title = self.pane_name(active);
        // Where the keys go when a pitter runs in the active pane.
        let inner = self.panes.get(&active).map(|e| {
            let modes = *e.pane.shared.lock_main().term.modes();
            (modes.key_passthrough.then_some(!e.keys_outer), modes.shift_escape)
        });
        let (keys_inner, active_shift) = inner.unwrap_or((None, false));
        let Some(c) = self.clients.get_mut(&id) else { return };
        let mut cursor = None;
        let mut any_motion = false;
        let (mut active_mouse, mut active_kitty) = (MouseTracking::None, 0);
        let links = c.renderer.caps().hyperlinks;
        if c.find.as_ref().is_some_and(|f| !self.panes.contains_key(&f.pane)) {
            c.find = None;
        }
        c.frame.clear();
        for (pid, r) in &placed.panes {
            let Some(e) = self.panes.get_mut(pid) else { continue };
            let g = e.pane.shared.lock_main();
            let (at, size) = ((r.x as usize, r.y as usize), (r.w as usize, r.h as usize));
            c.frame.put_pane(&g.term, at, size);
            pane_colors(&mut c.frame, *r, self.cfg.colors.pane(*pid == active));
            let selection = e.gestures.spans(&g.term, &self.cfg.word_separators);
            let search = c.find.as_mut().filter(|f| f.pane == *pid).map(|f| &mut f.search);
            overlays(&mut c.frame, &g.term, *r, links, &selection, search, &self.cfg.colors);
            // Copy mode: its cursor, and where the view is in the history.
            let copy_at = e.copy.as_mut().map(|m| m.in_view(&g.term));
            if copy_at.is_some() {
                let history = g.term.line_count() - g.term.size().rows as usize;
                let text = format!("[{}/{history}]", g.term.display_offset());
                let (fg, bg) = self.cfg.colors.message();
                let w = text.len().min(r.w as usize);
                let x = (r.x + r.w) as usize - w;
                c.frame.put_str(x, r.y as usize, &text, &VCell::styled(' ', fg, bg, 0), w);
            }
            let modes = g.term.modes();
            any_motion |= modes.mouse == MouseTracking::AnyMotion;
            if *pid == active
                && let Some((row, col)) = copy_at
            {
                let (row, col) = ((r.y as usize + row), (r.x as usize + col));
                cursor = Some(CursorState { col, row, shape: CursorShape::Block, blinking: false });
                active_mouse = modes.mouse;
                active_kitty = modes.kitty_keyboard;
            } else if *pid == active {
                cursor = pane_cursor(&g.term, (r.x as usize, r.y as usize));
                active_mouse = modes.mouse;
                active_kitty = modes.kitty_keyboard;
            }
        }
        let active_rect = if placed.panes.len() > 1 { placed.rect(active) } else { None };
        draw_dividers(&mut c.frame, &placed, active_rect, &self.cfg.colors);
        draw_outside(&mut c.frame, region, area);
        // The cursor only where this client sees the session.
        let seen =
            |col: usize, row: usize| region.contains(col as u16, row as u16) && area.contains(col as u16, row as u16);
        cursor = cursor.filter(|k| seen(k.col, k.row));
        if let Some(f) = &c.find {
            // The prompt, on the status row (or the last row without one).
            let row = status_row.unwrap_or(rows.saturating_sub(1)) as usize;
            let n = f.search.matches().len();
            let right = match (f.search.text().is_empty(), f.search.current()) {
                (true, _) => String::new(),
                (false, _) if n == 0 => String::from("no matches"),
                (false, Some(i)) => format!("{}/{n}", i + 1),
                (false, None) => format!("{n}"),
            };
            let label = match f.copy {
                Some(true) => "search down: ",
                Some(false) => "search up: ",
                None => "find: ",
            };
            let col = draw_prompt(&mut c.frame, row, label, f.search.text(), &right, &self.cfg.colors);
            cursor = Some(CursorState { col, row, shape: CursorShape::Bar, blinking: false });
            status = None;
        }
        if let (Some(row), Some(st)) = (status_row, status.as_mut()) {
            st.message = c.matcher.pending().is_empty() && c.message.is_some();
            st.right = if !c.matcher.pending().is_empty() {
                Sequence(c.matcher.pending().to_vec()).label(false)
            } else {
                c.message.as_ref().map(|(m, _)| m.clone()).unwrap_or_else(|| match keys_inner {
                    Some(true) => String::from("keys: inner"),
                    Some(false) => String::from("keys: here"),
                    None => String::new(),
                })
            };
            c.status_spans = draw_status(&mut c.frame, row as usize, st, &self.cfg.colors);
        }
        let mut out = std::mem::take(&mut c.pending);
        // The outer terminal reports the mouse as pitter needs it (presses
        // and drags; all motion while a program shown wants it), or as the
        // active pane wants it when pitter leaves the mouse alone.
        let mouse = match (self.cfg.mouse, any_motion) {
            (true, true) => MouseTracking::AnyMotion,
            (true, false) => MouseTracking::ButtonMotion,
            (false, _) => active_mouse,
        };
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
        // Keys as the active pane wants them, always told apart (flag 1) so
        // that the direct chords (ctrl+shift+d) can be recognised; they are
        // encoded again for each pane.
        let kitty = active_kitty | 1;
        if c.outer.kitty != kitty {
            out.extend_from_slice(format!("\x1b[={kitty};1u").as_bytes());
            c.outer.kitty = kitty;
        }
        // Shift+drag is pitter's when it has the mouse (its panes apply the
        // same rule one level down); else as the active pane asked.
        let shift_escape = self.cfg.mouse || active_shift;
        if c.outer.shift_escape != shift_escape {
            out.extend_from_slice(if shift_escape { b"\x1b[>1s" } else { b"\x1b[>0s" });
            c.outer.shift_escape = shift_escape;
        }
        if c.outer.title.as_deref() != Some(title.as_str()) {
            out.extend_from_slice(b"\x1b]2;");
            out.extend_from_slice(title.as_bytes());
            out.extend_from_slice(b"\x1b\\");
            c.outer.title = Some(title);
        }
        c.renderer.render(&c.frame, cursor, &mut out);
        c.dirty = false;
        c.prompt = c.prompt.saturating_sub(1);
        c.last_frame = Some(Instant::now());
        if !out.is_empty() {
            c.out.send(&Msg::Output(out));
        }
    }

    /// Where a command line's `-t` points: `%N` a pane, `name:N` a session's
    /// window, `name` a session; none: the last used session.
    fn resolve(&self, target: Option<&str>) -> Result<Target, String> {
        let at_session = |sid: SessionId| -> Result<Target, String> {
            let pane = self.model.active(sid).ok_or_else(|| String::from("can't find session"))?;
            Ok(Target { sid, pane })
        };
        let Some(t) = target else {
            return self.last_used().ok_or_else(|| String::from("no sessions")).and_then(at_session);
        };
        if let Some(n) = t.strip_prefix('%') {
            let pane = n.parse::<PaneId>().ok();
            let (sid, _) = pane.and_then(|p| self.model.find_pane(p)).ok_or_else(|| format!("can't find pane: {t}"))?;
            return Ok(Target { sid, pane: pane.unwrap_or_default() });
        }
        if let Some((name, index)) = t.rsplit_once(':')
            && let Ok(index) = index.parse::<u32>()
            && let Some(sid) = self.session_named(name)
        {
            let w = self.model.sessions[&sid].windows.iter().find(|w| w.index == index);
            let w = w.ok_or_else(|| format!("can't find window: {t}"))?;
            return Ok(Target { sid, pane: w.active });
        }
        let sid = self.session_named(t).ok_or_else(|| format!("can't find session: {t}"))?;
        at_session(sid)
    }

    /// A command from the command line: status and text.
    fn command(&mut self, args: &[String]) -> (u8, String) {
        let Some(verb) = args.first() else { return (1, String::from("no command")) };
        if verb == "new-session" {
            return match self.new_session_command(&args[1..]) {
                Ok(text) => (0, text),
                Err(text) => (1, text),
            };
        }
        // `-t target` anywhere after the verb; the rest is the argument.
        let mut target = None;
        let mut rest = Vec::new();
        let mut i = 1;
        while i < args.len() {
            if args[i] == "-t" {
                target = args.get(i + 1).cloned();
                i += 2;
            } else {
                rest.push(args[i].clone());
                i += 1;
            }
        }
        let result = match verb.as_str() {
            "list-sessions" | "ls" => self.list_sessions(),
            "list-windows" => self.resolve(target.as_deref()).map(|t| self.list_windows(t)),
            "list-panes" => self.resolve(target.as_deref()).map(|t| self.list_panes(t)),
            "has-session" => self.resolve(target.as_deref()).map(|_| String::new()),
            "kill-server" => {
                let ids: Vec<SessionId> = self.model.sessions.keys().copied().collect();
                for sid in ids {
                    self.end_session(sid, "server exited");
                }
                self.quit = true;
                Ok(String::new())
            }
            _ => {
                let text = std::iter::once(verb.clone()).chain(rest).collect::<Vec<_>>().join(" ");
                Command::parse(&text).and_then(|cmd| {
                    let t = self.resolve(target.as_deref())?;
                    self.run_command(None, t, &cmd)
                })
            }
        };
        match result {
            Ok(text) => (0, text),
            Err(text) => (1, text),
        }
    }

    fn list_sessions(&self) -> Result<String, String> {
        let mut text = String::new();
        for (sid, s) in &self.model.sessions {
            let (cols, rows) = s.size;
            let attached = self.clients.values().any(|c| c.state == State::Attached(*sid));
            let a = if attached { " (attached)" } else { "" };
            let n = s.windows.len();
            let windows = if n == 1 { "window" } else { "windows" };
            text.push_str(&format!("{}: {n} {windows} ({cols}x{rows}){a}\n", s.name));
        }
        if text.is_empty() { Err(String::from("no sessions")) } else { Ok(text) }
    }

    fn list_windows(&self, t: Target) -> String {
        let s = &self.model.sessions[&t.sid];
        let area = self.model.area(t.sid);
        let mut text = String::new();
        for w in &s.windows {
            let flag = if w.id == s.current {
                "*"
            } else if Some(w.id) == s.last_window {
                "-"
            } else {
                ""
            };
            let z = if w.zoomed { "Z" } else { "" };
            let n = w.layout.panes().len();
            let panes = if n == 1 { "pane" } else { "panes" };
            let name = self.window_name(w);
            text.push_str(&format!("{}: {name}{flag}{z} ({n} {panes}) [{}x{}]\n", w.index, area.w, area.h));
        }
        text
    }

    /// The panes of the target's window: id, size, where.
    fn list_panes(&self, t: Target) -> String {
        let Some((_, wid)) = self.model.find_pane(t.pane) else { return String::new() };
        let s = &self.model.sessions[&t.sid];
        let Some(w) = s.windows.iter().find(|w| w.id == wid) else { return String::new() };
        let placed = w.layout.layout(self.model.area(t.sid));
        let mut text = String::new();
        for (p, r) in &placed.panes {
            let (cols, rows) = self.panes.get(p).map_or((0, 0), |e| e.pane.size());
            let a = if *p == w.active { " (active)" } else { "" };
            text.push_str(&format!("%{p}: [{cols}x{rows}] at {},{}{a}\n", r.x, r.y));
        }
        text
    }

    /// `new-session [-s name] [-x cols] [-y rows] [-c dir] [-- program args]`
    fn new_session_command(&mut self, args: &[String]) -> Result<String, String> {
        let mut name = String::new();
        let (mut cols, mut rows, mut cwd) = (80u16, 24u16, String::new());
        let mut i = 0;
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
                other => return Err(format!("new-session: unknown option {other}")),
            }
            i += 2;
        }
        if !name.is_empty() && self.session_named(&name).is_some() {
            return Err(format!("duplicate session: {name}"));
        }
        let sid = self.new_session(&name, &program, &cwd, (cols, rows))?;
        Ok(format!("{}\n", self.model.sessions[&sid].name))
    }
}

/// What pitter shows over a pane at `at` of `size` cells: the URLs in its
/// text as links (`links`: the terminal takes OSC 8), the selection
/// (`selection`: view rows and columns) in reverse video, the matches of a
/// search in the find colours.
fn overlays(
    frame: &mut Frame,
    term: &Terminal,
    r: Rect,
    links: bool,
    selection: &[(usize, usize, usize)],
    search: Option<&mut Search>,
    colors: &Colors,
) {
    let (at, size) = ((r.x as usize, r.y as usize), (r.w as usize, r.h as usize));
    let cols = term.size().cols as usize;
    let rows = (term.size().rows as usize).min(size.1);
    let w = size.0.min(cols);
    let top = term.view_top();
    let mut each = |m: &Match, f: &mut dyn FnMut(&mut patter_render_vt::VCell)| {
        for vr in 0..rows {
            if let Some((c0, c1)) = m.columns(top + vr, cols) {
                for x in c0..c1.min(w) {
                    f(frame.cell_mut(at.0 + x, at.1 + vr));
                }
            }
        }
    };
    if links && rows > 0 {
        for l in text_links(term, top, top + rows - 1) {
            let link = Arc::new(Hyperlink { id: None, uri: l.uri });
            each(&l.range, &mut |c| {
                if c.link.is_none() {
                    c.link = Some(link.clone());
                }
            });
        }
    }
    for &(vr, c0, c1) in selection {
        let m = Match { start: (top + vr, c0), end: (top + vr, c1) };
        each(&m, &mut |c| match colors.selection {
            (None, None) => c.attrs ^= Attrs::INVERSE,
            (fg, bg) => {
                c.fg = fg.unwrap_or(c.fg);
                c.bg = bg.unwrap_or(c.bg);
                c.attrs &= !Attrs::INVERSE;
            }
        });
    }
    if let Some(search) = search {
        search.update(term);
        let current = search.current_match();
        for m in search.visible(top, rows) {
            let (fg, bg) = if Some(*m) == current { colors.find_current } else { colors.find };
            each(m, &mut |c| {
                c.fg = fg;
                c.bg = bg;
                c.attrs &= !Attrs::INVERSE;
            });
        }
    }
}

/// Scrolls `term`'s view so that match `m` shows, a third of the way down
/// if it was out of view (patter's search bar does the same).
fn show_match(term: &mut Terminal, m: Match) {
    let rows = term.size().rows as usize;
    let top = term.view_top();
    if m.start.0 < top || m.start.0 >= top + rows {
        let sb = term.line_count() - rows;
        let want = m.start.0.saturating_sub(rows / 3).min(sb);
        term.scroll_display(ScrollDelta::Lines(top as isize - want as isize));
    }
}

/// The outer terminal's mouse modifiers as key modifiers.
fn key_mods(m: VtMods) -> patter_keys::Mods {
    patter_keys::Mods {
        shift: m.has(VtMods::SHIFT),
        alt: m.has(VtMods::ALT),
        ctrl: m.has(VtMods::CTRL),
        logo: m.has(VtMods::SUPER),
        ..patter_keys::Mods::default()
    }
}

/// A button the gestures know (the wheel is handled apart).
fn key_button(b: MouseButton) -> Option<patter_keys::MouseButton> {
    match b {
        MouseButton::Left => Some(patter_keys::MouseButton::Left),
        MouseButton::Middle => Some(patter_keys::MouseButton::Middle),
        MouseButton::Right => Some(patter_keys::MouseButton::Right),
        _ => None,
    }
}

/// `caps` with the colors `terminal_colors` sets (`Auto`: as found).
fn with_colors(caps: Caps, colors: TerminalColors) -> Caps {
    let depth = match colors {
        TerminalColors::Auto => return caps,
        TerminalColors::True => patter_render_vt::Depth::True,
        TerminalColors::C256 => patter_render_vt::Depth::C256,
        TerminalColors::C16 => patter_render_vt::Depth::C16,
    };
    Caps { depth, ..caps }
}

/// Copy mode's selection, shown as the pane's (a key dropped it: none).
fn copy_selection(
    m: &mut CopyMode,
    gestures: &mut patter_session::gestures::Gestures,
    term: &Terminal,
    out: CopyOutcome,
) {
    match m.selection(term) {
        Some(s) => gestures.set_selection(s),
        None if out == CopyOutcome::Cleared => {
            gestures.clear();
        }
        None => {}
    }
}
