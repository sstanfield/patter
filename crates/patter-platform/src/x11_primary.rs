//! The X11 PRIMARY selection (`PLAN.md` 10.3, decision D-7): select in
//! patter, middle-click in another X11 program, and the other way round.
//! miniquad only does CLIPBOARD, so patter keeps a second, private X
//! connection with an unmapped window on a thread of its own, which owns
//! PRIMARY while patter's selection is the latest and answers other
//! programs' requests for it; reading asks the current owner.
//!
//! libX11 is loaded at run time (as miniquad does), so patter starts
//! without it; then PRIMARY stays in memory only.
//!
//! Two things this relies on. Xlib is used from two threads (miniquad's
//! connection on the main thread, this one on its own), which is safe
//! because miniquad calls `XInitThreads` before patter connects, and each
//! connection is used by one thread only. And if the X server goes away,
//! Xlib's default I/O error handler exits the process from this thread:
//! the same end the window's own connection meets.

use std::ffi::{CStr, c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

type Display = c_void;
type Window = c_ulong;
type Atom = c_ulong;
type Time = c_ulong;

const SELECTION_CLEAR: c_int = 29;
const SELECTION_REQUEST: c_int = 30;
const SELECTION_NOTIFY: c_int = 31;
const PROPERTY_NOTIFY: c_int = 28;
/// A `PropertyNotify`'s states.
const PROPERTY_NEW_VALUE: c_int = 0;
const PROPERTY_DELETE: c_int = 1;
const PROPERTY_CHANGE_MASK: c_long = 1 << 22;
const XA_ATOM: Atom = 4;
const PROP_MODE_REPLACE: c_int = 0;
const ANY_PROPERTY_TYPE: Atom = 0;
const CURRENT_TIME: Time = 0;
/// How long a read waits for the selection's owner, and then for each
/// piece of a selection sent in pieces (ICCCM 2.7.2, INCR).
const READ_TIMEOUT: Duration = Duration::from_millis(300);
/// How long a read waits in all (it holds up the window).
const READ_ALL: Duration = Duration::from_secs(5);
/// The most a read takes; more is nothing.
const READ_MAX: usize = 64 << 20;
/// Bigger selections are not offered to other programs (they would not read
/// them either: `READ_MAX` is as much as any reader sensibly takes); patter
/// gives up PRIMARY instead, and pastes them from memory itself.
const MAX_OFFERED: usize = READ_MAX;
/// What is sent in one piece: one request must hold it on servers without
/// BIG-REQUESTS (256 KiB less the header). Bigger is sent in pieces of
/// `PIECE` (ICCCM 2.7.2, INCR).
const ONE_REQUEST: usize = 192 * 1024;
const PIECE: usize = 64 * 1024;
/// How long a reader of a selection sent in pieces may take to ask for the
/// next one before it is given up.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);
/// How many properties reads take turns with: each read has its own, so a
/// late answer to a read given up is not taken for the next one's.
const READ_PROPERTIES: usize = 8;

#[repr(C)]
#[derive(Clone, Copy)]
struct SelectionRequest {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    owner: Window,
    requestor: Window,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: Time,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SelectionNotify {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    requestor: Window,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: Time,
}

/// Xlib's `XPropertyEvent`.
#[repr(C)]
#[derive(Clone, Copy)]
struct PropertyEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    window: Window,
    atom: Atom,
    time: Time,
    state: c_int,
}

/// Xlib's `XEvent`: a union padded to 24 longs.
#[repr(C)]
union XEvent {
    kind: c_int,
    request: SelectionRequest,
    notify: SelectionNotify,
    property: PropertyEvent,
    pad: [c_long; 24],
}

// The Xlib functions used (signatures from Xlib.h).
type OpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut Display;
type DefaultRootWindow = unsafe extern "C" fn(*mut Display) -> Window;
type CreateSimpleWindow =
    unsafe extern "C" fn(*mut Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window;
type InternAtom = unsafe extern "C" fn(*mut Display, *const c_char, c_int) -> Atom;
type SetSelectionOwner = unsafe extern "C" fn(*mut Display, Atom, Window, Time) -> c_int;
type GetSelectionOwner = unsafe extern "C" fn(*mut Display, Atom) -> Window;
type ConvertSelection = unsafe extern "C" fn(*mut Display, Atom, Atom, Atom, Window, Time) -> c_int;
type NextEvent = unsafe extern "C" fn(*mut Display, *mut XEvent) -> c_int;
type Pending = unsafe extern "C" fn(*mut Display) -> c_int;
type SendEvent = unsafe extern "C" fn(*mut Display, Window, c_int, c_long, *mut XEvent) -> c_int;
type ChangeProperty =
    unsafe extern "C" fn(*mut Display, Window, Atom, Atom, c_int, c_int, *const c_uchar, c_int) -> c_int;
type GetWindowProperty = unsafe extern "C" fn(
    *mut Display,
    Window,
    Atom,
    c_long,
    c_long,
    c_int,
    Atom,
    *mut Atom,
    *mut c_int,
    *mut c_ulong,
    *mut c_ulong,
    *mut *mut c_uchar,
) -> c_int;
type DeleteProperty = unsafe extern "C" fn(*mut Display, Window, Atom) -> c_int;
type SelectInput = unsafe extern "C" fn(*mut Display, Window, c_long) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void) -> c_int;
type Flush = unsafe extern "C" fn(*mut Display) -> c_int;
type ConnectionNumber = unsafe extern "C" fn(*mut Display) -> c_int;
type CloseDisplay = unsafe extern "C" fn(*mut Display) -> c_int;
type ErrorHandler = unsafe extern "C" fn(*mut Display, *mut c_void) -> c_int;
type SetErrorHandler = unsafe extern "C" fn(Option<ErrorHandler>) -> Option<ErrorHandler>;

/// The Xlib functions used, from the loaded library.
struct Xlib {
    open_display: OpenDisplay,
    default_root_window: DefaultRootWindow,
    create_simple_window: CreateSimpleWindow,
    intern_atom: InternAtom,
    set_selection_owner: SetSelectionOwner,
    get_selection_owner: GetSelectionOwner,
    convert_selection: ConvertSelection,
    next_event: NextEvent,
    pending: Pending,
    send_event: SendEvent,
    change_property: ChangeProperty,
    get_window_property: GetWindowProperty,
    delete_property: DeleteProperty,
    select_input: SelectInput,
    free: Free,
    flush: Flush,
    connection_number: ConnectionNumber,
    close_display: CloseDisplay,
    set_error_handler: SetErrorHandler,
}

impl Xlib {
    fn load() -> Option<Xlib> {
        // SAFETY: dlopen with a NUL-terminated name; the handle is never
        // closed, so the function pointers stay valid for the process.
        let lib = unsafe { libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if lib.is_null() {
            return None;
        }
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                // SAFETY: looks up a NUL-terminated symbol name in a loaded
                // library; checked for null below.
                let p = unsafe { libc::dlsym(lib, concat!($name, "\0").as_ptr().cast()) };
                if p.is_null() {
                    return None;
                }
                // SAFETY: the symbol is the Xlib function of that name, whose
                // C signature `$ty` restates (Xlib.h).
                unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
            }};
        }
        Some(Xlib {
            open_display: sym!("XOpenDisplay", OpenDisplay),
            default_root_window: sym!("XDefaultRootWindow", DefaultRootWindow),
            create_simple_window: sym!("XCreateSimpleWindow", CreateSimpleWindow),
            intern_atom: sym!("XInternAtom", InternAtom),
            set_selection_owner: sym!("XSetSelectionOwner", SetSelectionOwner),
            get_selection_owner: sym!("XGetSelectionOwner", GetSelectionOwner),
            convert_selection: sym!("XConvertSelection", ConvertSelection),
            next_event: sym!("XNextEvent", NextEvent),
            pending: sym!("XPending", Pending),
            send_event: sym!("XSendEvent", SendEvent),
            change_property: sym!("XChangeProperty", ChangeProperty),
            get_window_property: sym!("XGetWindowProperty", GetWindowProperty),
            delete_property: sym!("XDeleteProperty", DeleteProperty),
            select_input: sym!("XSelectInput", SelectInput),
            free: sym!("XFree", Free),
            flush: sym!("XFlush", Flush),
            connection_number: sym!("XConnectionNumber", ConnectionNumber),
            close_display: sym!("XCloseDisplay", CloseDisplay),
            set_error_handler: sym!("XSetErrorHandler", SetErrorHandler),
        })
    }
}

/// Xlib's default error handler exits the process. A requestor whose window
/// went away before we answered (BadWindow) must not take patter with it.
/// The handler is process-wide; miniquad leaves the default in place after
/// creating its window, so this covers its connection too.
unsafe extern "C" fn ignore_x_error(_dpy: *mut Display, _event: *mut c_void) -> c_int {
    0
}

enum Cmd {
    Own(String),
    /// A selection too big to offer: stop owning PRIMARY.
    Disown,
    Read(Sender<Step>),
}

/// What the thread tells a read as it goes.
enum Step {
    /// A piece of a selection sent in pieces arrived: more to wait for.
    Piece,
    Done(Primary),
}

/// What reading PRIMARY gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Primary {
    /// The selection's text.
    Text(String),
    /// No program owns PRIMARY.
    NoOwner,
    /// A program owns it and gave nothing usable: no answer in time, not
    /// text, more than `READ_MAX`. Nothing is pasted then, not an older
    /// text.
    Failed,
}

/// PRIMARY through a private X connection (see the module docs).
pub(crate) struct X11Primary {
    tx: Sender<Cmd>,
    /// Write end of the pipe that wakes the thread.
    wake: c_int,
}

impl X11Primary {
    /// Connects to `$DISPLAY`; `None` without X (no libX11, no display).
    pub fn connect() -> Option<X11Primary> {
        std::env::var_os("DISPLAY").filter(|d| !d.is_empty())?;
        let x = Xlib::load()?;
        let mut fds = [0 as c_int; 2];
        // SAFETY: pipe2() fills two descriptors into the array; close-on-exec
        // so the children patter starts do not inherit them.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return None;
        }
        let close_pipe = || {
            // SAFETY: our own two descriptors, closed once.
            unsafe {
                libc::close(fds[0]);
                libc::close(fds[1]);
            }
        };
        // SAFETY: XSetErrorHandler with a handler that only returns; then
        // XOpenDisplay with NULL opens $DISPLAY. The connection is used only
        // by the thread it is moved to.
        let dpy = unsafe {
            (x.set_error_handler)(Some(ignore_x_error));
            (x.open_display)(std::ptr::null())
        };
        if dpy.is_null() {
            close_pipe();
            return None;
        }
        let (tx, rx) = channel();
        let conn = Conn::new(x, dpy);
        let spawned = std::thread::Builder::new().name("patter-x11-primary".into()).spawn(move || conn.run(rx, fds[0]));
        if spawned.is_err() {
            // The connection went down with the closure; nothing more to do
            // than give back the pipe.
            close_pipe();
            return None;
        }
        Some(X11Primary { tx, wake: fds[1] })
    }

    fn send(&self, cmd: Cmd) {
        // (Drop closes `wake`, which ends the thread.)
        if self.tx.send(cmd).is_ok() {
            // SAFETY: writes one byte from a live buffer to our own pipe.
            unsafe { libc::write(self.wake, [1u8].as_ptr().cast(), 1) };
        }
    }

    /// Makes `text` the PRIMARY selection of the display; or, if it is too
    /// big to offer, makes sure patter no longer offers an older one and
    /// returns false (the caller keeps it, for pasting inside patter).
    pub fn set(&self, text: &str) -> bool {
        let offered = text.len() <= MAX_OFFERED;
        self.send(if offered { Cmd::Own(text.to_string()) } else { Cmd::Disown });
        offered
    }

    /// The PRIMARY selection, from whichever program owns it (waits for it
    /// briefly: `READ_TIMEOUT` for the answer and for each piece of one
    /// sent in pieces, `READ_ALL` in all).
    pub fn get(&self) -> Primary {
        let (tx, rx) = channel();
        self.send(Cmd::Read(tx));
        let end = Instant::now() + READ_ALL;
        loop {
            let wait = READ_TIMEOUT.min(end.saturating_duration_since(Instant::now()));
            match rx.recv_timeout(wait) {
                Ok(Step::Done(primary)) => return primary,
                // (Gone with `rx`, the thread stops reading.)
                Ok(Step::Piece) if Instant::now() < end => continue,
                _ => return Primary::Failed,
            }
        }
    }
}

impl Drop for X11Primary {
    fn drop(&mut self) {
        // SAFETY: our write end, closed once: the thread sees POLLHUP and ends.
        unsafe { libc::close(self.wake) };
    }
}

/// The thread's side: the connection, its window and atoms.
struct Conn {
    x: Xlib,
    dpy: *mut Display,
    win: Window,
    primary: Atom,
    utf8: Atom,
    string: Atom,
    text: Atom,
    targets: Atom,
    /// The properties reads take turns with (`READ_PROPERTIES`), and the
    /// next one's.
    properties: [Atom; READ_PROPERTIES],
    next_property: usize,
    incr: Atom,
    /// What patter offers while it owns PRIMARY.
    /// The text owned, shared with what is being sent of it (a reader
    /// sent the text in pieces had a copy of its own: the review of
    /// 2026-12-04, 64 readers of 2 MiB held 128 MiB).
    owned: Option<std::sync::Arc<str>>,
    /// It as Latin-1, made at the first request for `STRING`.
    owned_latin1: Option<std::sync::Arc<[u8]>>,
    /// A read waiting for the owner's answer.
    reading: Option<Reading>,
    /// What patter sends to other programs in pieces.
    sending: Vec<Sending>,
}

/// A read of PRIMARY under way.
struct Reading {
    tx: Sender<Step>,
    /// The property of our window the owner is asked to answer in.
    property: Atom,
    /// What came so far, once the owner sends in pieces (INCR).
    pieces: Option<Vec<u8>>,
    /// When it is given up if nothing more comes.
    deadline: Instant,
}

// SAFETY: the connection is created on one thread and then used only by
// the thread it is moved to (Xlib connections may move between threads;
// they must not be used by two at once, which this ensures).
unsafe impl Send for Conn {}

impl Drop for Conn {
    /// Closes the connection: when its thread ends, and when the thread
    /// could not be started (the connection was left open then, for as
    /// long as patter ran).
    fn drop(&mut self) {
        // SAFETY: our display, open since `connect` and closed only here;
        // nothing uses it after (its one user is going away with it).
        unsafe { (self.x.close_display)(self.dpy) };
    }
}

impl Conn {
    fn new(x: Xlib, dpy: *mut Display) -> Conn {
        let atom = |name: &CStr| {
            // SAFETY: a live display and a NUL-terminated name.
            unsafe { (x.intern_atom)(dpy, name.as_ptr(), 0) }
        };
        let (primary, utf8, string, text) = (atom(c"PRIMARY"), atom(c"UTF8_STRING"), atom(c"STRING"), atom(c"TEXT"));
        let (targets, incr) = (atom(c"TARGETS"), atom(c"INCR"));
        let properties = std::array::from_fn(|n| {
            let name = std::ffi::CString::new(format!("PATTER_SELECTION_{n}")).expect("no NUL");
            atom(&name)
        });
        // SAFETY: a 1×1 unmapped child of the root window on a live display,
        // whose property changes are heard: a selection sent in pieces
        // comes as new values of its property.
        let win = unsafe {
            let root = (x.default_root_window)(dpy);
            let win = (x.create_simple_window)(dpy, root, 0, 0, 1, 1, 0, 0, 0);
            (x.select_input)(dpy, win, PROPERTY_CHANGE_MASK);
            win
        };
        Conn {
            x,
            dpy,
            win,
            primary,
            utf8,
            string,
            text,
            targets,
            properties,
            next_property: 0,
            incr,
            owned: None,
            owned_latin1: None,
            reading: None,
            sending: Vec::new(),
        }
    }

    fn run(mut self, rx: Receiver<Cmd>, wake: c_int) {
        // SAFETY: a live display.
        let xfd = unsafe { (self.x.connection_number)(self.dpy) };
        loop {
            // SAFETY: a live display.
            while unsafe { (self.x.pending)(self.dpy) } > 0 {
                let mut ev = XEvent { pad: [0; 24] };
                // SAFETY: a live display; `ev` is a full XEvent to fill.
                unsafe { (self.x.next_event)(self.dpy, &mut ev) };
                self.event(&ev);
            }
            let mut fds = [
                libc::pollfd { fd: xfd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: wake, events: libc::POLLIN, revents: 0 },
            ];
            // A read is given up when its owner stops sending, a sending
            // when its reader stops asking.
            let now = Instant::now();
            if self.reading.as_ref().is_some_and(|r| r.deadline <= now) {
                self.done(Primary::Failed);
            }
            for n in (0..self.sending.len()).rev() {
                if self.sending[n].deadline <= now {
                    self.stop_sending(n);
                }
            }
            let deadline = self.reading.iter().map(|r| r.deadline).chain(self.sending.iter().map(|s| s.deadline)).min();
            let timeout = match deadline {
                Some(d) => (d.saturating_duration_since(now).as_millis() + 1).min(c_int::MAX as u128) as c_int,
                None => -1,
            };
            // SAFETY: two valid pollfd entries.
            if unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) } < 0 {
                continue;
            }
            if fds[1].revents != 0 {
                let mut buf = [0u8; 64];
                // SAFETY: reads into a live buffer of its length from our pipe.
                unsafe { libc::read(wake, buf.as_mut_ptr().cast(), buf.len()) };
                while let Ok(cmd) = rx.try_recv() {
                    self.command(cmd);
                }
            }
            if fds[1].revents & libc::POLLHUP != 0 {
                // The X11Primary is gone: close what this thread owns (the
                // display when `self` is dropped, on return).
                // SAFETY: our read end, closed once and not used after.
                unsafe { libc::close(wake) };
                return;
            }
        }
    }

    fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Own(text) => {
                self.owned = Some(text.into());
                self.owned_latin1 = None;
                // SAFETY: a live display, our window, an interned atom.
                unsafe {
                    (self.x.set_selection_owner)(self.dpy, self.primary, self.win, CURRENT_TIME);
                    if (self.x.get_selection_owner)(self.dpy, self.primary) != self.win {
                        self.owned = None;
                    }
                    (self.x.flush)(self.dpy);
                }
            }
            Cmd::Disown => {
                if self.owned.take().is_some() {
                    // SAFETY: a live display; None (0) gives up the selection.
                    unsafe {
                        (self.x.set_selection_owner)(self.dpy, self.primary, 0, CURRENT_TIME);
                        (self.x.flush)(self.dpy);
                    }
                }
            }
            Cmd::Read(tx) => {
                // Patter's own text only while the server says patter still
                // owns PRIMARY: the `SelectionClear` that says another
                // program took it may not have been read yet (commands are
                // handled as they come, events when the connection is
                // polled), and a middle click then pasted patter's older
                // selection instead of what was just selected elsewhere.
                // SAFETY: a live display and an interned atom.
                if self.owned.is_some() && unsafe { (self.x.get_selection_owner)(self.dpy, self.primary) } != self.win {
                    self.owned = None;
                }
                if let Some(text) = &self.owned {
                    let _ = tx.send(Step::Done(Primary::Text(text.to_string())));
                    return;
                }
                // SAFETY: a live display and an interned atom.
                if unsafe { (self.x.get_selection_owner)(self.dpy, self.primary) } == 0 {
                    let _ = tx.send(Step::Done(Primary::NoOwner));
                    return;
                }
                self.done(Primary::Failed);
                // A property of its own: an owner that answers a read given
                // up answers in that read's property, and its answer is not
                // taken for this one's (it was).
                let property = self.properties[self.next_property];
                self.next_property = (self.next_property + 1) % READ_PROPERTIES;
                self.reading = Some(Reading { tx, property, pieces: None, deadline: Instant::now() + READ_TIMEOUT });
                // SAFETY: a live display, our window, interned atoms.
                unsafe {
                    // Nothing of a read given up.
                    (self.x.delete_property)(self.dpy, self.win, property);
                    (self.x.convert_selection)(self.dpy, self.primary, self.utf8, property, self.win, CURRENT_TIME);
                    (self.x.flush)(self.dpy);
                }
            }
        }
    }

    fn event(&mut self, ev: &XEvent) {
        // SAFETY: `kind` is the first field of every event.
        match unsafe { ev.kind } {
            SELECTION_CLEAR => {
                // Unless patter owns it again already: a Clear from before a
                // later `Own` (commands are handled before queued events)
                // would leave patter owning PRIMARY with nothing to offer,
                // refusing every request, its own included.
                // SAFETY: a live display and an interned atom.
                if unsafe { (self.x.get_selection_owner)(self.dpy, self.primary) } != self.win {
                    self.owned = None;
                }
            }
            // SAFETY: Xlib put a selection request there (its type says so).
            SELECTION_REQUEST => self.answer(unsafe { ev.request }),
            SELECTION_NOTIFY => {
                // SAFETY: a selection notify, by its type.
                let n = unsafe { ev.notify };
                // Only an answer in the read's own property, or a refusal
                // (which names none: a late refusal of a read given up
                // fails this one, which pastes nothing, never older text).
                let wanted = |r: &Reading| r.pieces.is_none() && (n.property == 0 || n.property == r.property);
                if n.requestor != self.win || !self.reading.as_ref().is_some_and(wanted) {
                    return;
                }
                let Some(Taken { kind, format, bytes }) = (n.property != 0).then(|| self.take_property()).flatten()
                else {
                    return self.done(Primary::Failed);
                };
                if kind == self.incr {
                    // In pieces (ICCCM 2.7.2): the property was deleted as
                    // it was read, which asks for the first. Each comes as
                    // a new value of the property; an empty one is the end.
                    self.piece(Vec::new());
                } else if format == 8 {
                    self.done(Primary::Text(String::from_utf8_lossy(&bytes).into_owned()));
                } else {
                    self.done(Primary::Failed);
                }
            }
            PROPERTY_NOTIFY => {
                // SAFETY: a property notify, by its type.
                let p = unsafe { ev.property };
                if p.window != self.win {
                    return self.send_next(p);
                }
                let ours = self.reading.as_ref().is_some_and(|r| r.pieces.is_some() && r.property == p.atom);
                if p.state != PROPERTY_NEW_VALUE || !ours {
                    return;
                }
                let piece = match self.take_property() {
                    Some(Taken { format: 8, bytes, .. }) => bytes,
                    // Not text, or not readable.
                    Some(_) | None => return self.done(Primary::Failed),
                };
                let mut all = self.reading.as_mut().and_then(|r| r.pieces.take()).unwrap_or_default();
                if piece.is_empty() {
                    return self.done(Primary::Text(String::from_utf8_lossy(&all).into_owned()));
                }
                if all.len() + piece.len() > READ_MAX {
                    // Nothing rather than a part (the owner waits for its
                    // timeout: there is no way to tell it to stop).
                    return self.done(Primary::Failed);
                }
                all.extend_from_slice(&piece);
                self.piece(all);
            }
            _ => {}
        }
    }

    /// The read has `pieces` so far, and waits for the next. It is given up
    /// if whoever asked for it no longer waits.
    fn piece(&mut self, pieces: Vec<u8>) {
        let Some(reading) = self.reading.as_mut() else { return };
        reading.pieces = Some(pieces);
        reading.deadline = Instant::now() + READ_TIMEOUT;
        if reading.tx.send(Step::Piece).is_err() {
            self.reading = None;
        }
    }

    /// Ends the read under way, if any, with `primary`.
    fn done(&mut self, primary: Primary) {
        if let Some(reading) = self.reading.take() {
            let _ = reading.tx.send(Step::Done(primary));
        }
    }

    /// Another program asks for PRIMARY.
    fn answer(&mut self, req: SelectionRequest) {
        // Old clients leave the property out: use the target's name.
        let prop = if req.property == 0 { req.target } else { req.property };
        let mut ok = false;
        if let (Some(text), true) = (self.owned.clone(), req.selection == self.primary) {
            // SAFETY: a live display; the data pointers and counts describe
            // live buffers (format 32 data is an array of C longs).
            unsafe {
                if req.target == self.targets {
                    let list: [c_ulong; 4] = [self.targets, self.utf8, self.string, self.text];
                    (self.x.change_property)(
                        self.dpy,
                        req.requestor,
                        prop,
                        XA_ATOM,
                        32,
                        PROP_MODE_REPLACE,
                        list.as_ptr().cast(),
                        list.len() as c_int,
                    );
                    ok = true;
                } else if [self.utf8, self.string, self.text].contains(&req.target) {
                    // STRING is Latin-1 (ICCCM); TEXT and UTF8_STRING get UTF-8.
                    let (kind, bytes): (Atom, std::sync::Arc<[u8]>) = if req.target == self.string {
                        let latin1 = self.owned_latin1.get_or_insert_with(|| {
                            text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
                        });
                        (self.string, latin1.clone())
                    } else {
                        (self.utf8, text.into())
                    };
                    if bytes.len() <= ONE_REQUEST {
                        (self.x.change_property)(
                            self.dpy,
                            req.requestor,
                            prop,
                            kind,
                            8,
                            PROP_MODE_REPLACE,
                            bytes.as_ptr(),
                            bytes.len() as c_int,
                        );
                    } else {
                        // In pieces (ICCCM 2.7.2): a property of type INCR
                        // with the size; each time the reader deletes the
                        // property, the next piece; an empty one ends it.
                        // A reader asking again with the same property
                        // starts again.
                        self.sending.retain(|s| (s.requestor, s.property) != (req.requestor, prop));
                        let size = [bytes.len() as c_ulong];
                        // (This connection hears nothing else of any
                        // window but its own, which hears this too.)
                        (self.x.select_input)(self.dpy, req.requestor, PROPERTY_CHANGE_MASK);
                        (self.x.change_property)(
                            self.dpy,
                            req.requestor,
                            prop,
                            self.incr,
                            32,
                            PROP_MODE_REPLACE,
                            size.as_ptr().cast(),
                            1,
                        );
                        self.sending.push(Sending {
                            requestor: req.requestor,
                            property: prop,
                            kind,
                            bytes,
                            sent: 0,
                            deadline: Instant::now() + SEND_TIMEOUT,
                        });
                    }
                    ok = true;
                }
            }
        }
        let mut reply = XEvent {
            notify: SelectionNotify {
                kind: SELECTION_NOTIFY,
                serial: 0,
                send_event: 1,
                display: self.dpy,
                requestor: req.requestor,
                selection: req.selection,
                target: req.target,
                property: if ok { prop } else { 0 },
                time: req.time,
            },
        };
        // SAFETY: a live display; `reply` is a full XEvent.
        unsafe {
            (self.x.send_event)(self.dpy, req.requestor, 0, 0, &mut reply);
            (self.x.flush)(self.dpy);
        }
    }

    /// A property of another program's window changed: if it is one patter
    /// sends a selection in, and the reader deleted it, the next piece.
    fn send_next(&mut self, p: PropertyEvent) {
        let Some(n) = self.sending.iter().position(|s| s.requestor == p.window && s.property == p.atom) else {
            return;
        };
        if p.state != PROPERTY_DELETE {
            return;
        }
        let s = &mut self.sending[n];
        let piece = &s.bytes[s.sent..(s.sent + PIECE).min(s.bytes.len())];
        // SAFETY: a live display; `piece` is live for the call. The window
        // may be gone (its errors are ignored, D-115; the deadline ends it).
        unsafe {
            (self.x.change_property)(
                self.dpy,
                s.requestor,
                s.property,
                s.kind,
                8,
                PROP_MODE_REPLACE,
                piece.as_ptr(),
                piece.len() as c_int,
            );
            (self.x.flush)(self.dpy);
        }
        s.sent += piece.len();
        s.deadline = Instant::now() + SEND_TIMEOUT;
        if piece.is_empty() {
            // The empty piece is the end: nothing more to hear from it.
            self.stop_sending(n);
        }
    }

    /// Ends the sending `n`, and stops hearing its reader's window unless
    /// another sending is to it.
    fn stop_sending(&mut self, n: usize) {
        let s = self.sending.swap_remove(n);
        if !self.sending.iter().any(|o| o.requestor == s.requestor) {
            // Its own window keeps hearing its properties (a reader may
            // name it): its reads in pieces need them.
            let keep = if s.requestor == self.win { PROPERTY_CHANGE_MASK } else { 0 };
            // SAFETY: a live display; the window may be gone (errors ignored).
            unsafe {
                (self.x.select_input)(self.dpy, s.requestor, keep);
                (self.x.flush)(self.dpy);
            }
        }
    }

    /// What the owner put in our property, which is deleted as it is read:
    /// its type, its format, and its bytes if it is of format 8. `None` if
    /// there is none, or more than `READ_MAX` (nothing rather than a part).
    fn take_property(&mut self) -> Option<Taken> {
        let property = self.reading.as_ref()?.property;
        let (mut kind, mut format, mut items, mut after) = (0 as Atom, 0 as c_int, 0 as c_ulong, 0 as c_ulong);
        let mut data: *mut c_uchar = std::ptr::null_mut();
        // SAFETY: a live display and our window; Xlib fills the out
        // parameters, and `data` (when not null) is freed with XFree after
        // copying `items` bytes of format-8 data.
        unsafe {
            let status = (self.x.get_window_property)(
                self.dpy,
                self.win,
                property,
                0,
                (READ_MAX / 4) as c_long,
                1,
                ANY_PROPERTY_TYPE,
                &mut kind,
                &mut format,
                &mut items,
                &mut after,
                &mut data,
            );
            if status != 0 || data.is_null() {
                return None;
            }
            let bytes =
                if format == 8 { std::slice::from_raw_parts(data, items as usize).to_vec() } else { Vec::new() };
            (self.x.free)(data.cast());
            (kind != 0 && after == 0).then_some(Taken { kind, format, bytes })
        }
    }
}

/// A selection patter sends to another program in pieces (INCR).
struct Sending {
    requestor: Window,
    property: Atom,
    /// The type of the text (UTF8_STRING or STRING).
    kind: Atom,
    /// Shared with the text owned (`Conn::owned`).
    bytes: std::sync::Arc<[u8]>,
    /// How much was sent; the last piece is empty.
    sent: usize,
    /// When it is given up if the reader asks for nothing more.
    deadline: Instant,
}

/// A property taken (`Conn::take_property`).
struct Taken {
    kind: Atom,
    format: c_int,
    bytes: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two connections (as two programs): what one selects, the other reads,
    /// both ways (ownership moves). Needs an X server (CI runs it under
    /// Xvfb); without `$DISPLAY` it says so and passes.
    ///
    /// `set` only queues the request for the connection's thread, so each
    /// one is followed by a `get` on the same connection (handled after it)
    /// before the other connection is asked: the server then has the new
    /// owner, and what the other side answers is not a matter of timing.
    /// The tests own PRIMARY on one display, and run at once: one at a time.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// One test at a time, on a display that stays up between them.
    ///
    /// Xlib is made safe for threads first, as miniquad does before patter
    /// connects: each test has connections on two threads. And one
    /// connection is kept open for the life of the tests: Xvfb (as
    /// `xvfb-run` starts it) resets when its last client leaves, and a
    /// test that connected during the reset found no display and skipped
    /// (one in three runs, once these tests were three).
    fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        static KEEP: std::sync::Once = std::sync::Once::new();
        KEEP.call_once(|| {
            // SAFETY: dlopen and dlsym with NUL-terminated names; the
            // symbol, when found, is XInitThreads (`Status (void)`), called
            // before this process's first other Xlib call (every test
            // comes through here first).
            unsafe {
                let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                if !lib.is_null() {
                    let f = libc::dlsym(lib, c"XInitThreads".as_ptr());
                    if !f.is_null() {
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> c_int>(f)();
                    }
                }
            }
            let (Some(x), true) = (Xlib::load(), std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty())) else {
                return;
            };
            // The previous test binary may just have left: a moment for the
            // reset. The connection is never closed (it ends with the tests).
            for _ in 0..100 {
                // SAFETY: a null name opens $DISPLAY.
                if !unsafe { (x.open_display)(std::ptr::null()) }.is_null() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn primary_between_two_clients() {
        let _one = one_at_a_time();
        let (Some(a), Some(b)) = (X11Primary::connect(), X11Primary::connect()) else {
            eprintln!("no X display: skipped");
            return;
        };
        let text = |s: &str| Primary::Text(s.to_string());
        assert!(a.set("from a: ünïcödé 中文"));
        assert_eq!(a.get(), text("from a: ünïcödé 中文"), "the owner answers itself");
        assert_eq!(b.get(), text("from a: ünïcödé 中文"));
        // b takes PRIMARY. a is asked at once, before it can have read the
        // `SelectionClear` that tells it: it must not answer with its own
        // older text (it did: commands were handled before events).
        for round in 0..50 {
            let (from_a, from_b) = (format!("from a, {round}"), format!("from b, {round}"));
            assert!(b.set(&from_b));
            assert_eq!(b.get(), text(&from_b));
            assert_eq!(a.get(), text(&from_b), "a lost PRIMARY to b");
            assert!(a.set(&from_a));
            assert_eq!(a.get(), text(&from_a));
            assert_eq!(b.get(), text(&from_a), "b lost PRIMARY to a");
        }
        let big = "x".repeat(100_000);
        a.set(&big);
        assert_eq!(a.get(), text(&big));
        assert_eq!(b.get(), text(&big));
        // Bigger than one request: sent in pieces (INCR). It was refused
        // over 192 KiB (patter gave PRIMARY up), twice in a row here, the
        // second time while nothing of the first is left behind.
        let mut huge = String::new();
        for n in 0..60_000 {
            huge.push_str(&format!("line {n}, ünïcödé\n"));
        }
        assert!(huge.len() > 4 * ONE_REQUEST);
        assert!(a.set(&huge), "offered");
        assert_eq!(a.get(), text(&huge));
        for _ in 0..2 {
            assert!(b.get() == text(&huge), "{} bytes sent in pieces", huge.len());
        }
        // Too big to offer: a gives PRIMARY up rather than keep offering the
        // older text, and says so; nobody owns it then.
        assert!(!a.set(&"y".repeat(MAX_OFFERED + 1)));
        assert_eq!(a.get(), Primary::NoOwner);
        assert_eq!(b.get(), Primary::NoOwner);
        drop(a);
    }

    /// Another program's PRIMARY, as it sends a big one: in pieces (ICCCM
    /// 2.7.2, INCR). Runs on its own thread with a connection of its own;
    /// gives how many pieces were taken, or what went wrong.
    fn incr_owner(text: Vec<u8>, piece: usize, ready: Sender<()>) -> Result<usize, String> {
        let x = Xlib::load().ok_or("no libX11")?;
        // SAFETY: a null name opens $DISPLAY; the connection is this
        // thread's, and closed at the end.
        let dpy = unsafe { (x.open_display)(std::ptr::null()) };
        if dpy.is_null() {
            return Err(String::from("no display"));
        }
        let atom = |name: &CStr| {
            // SAFETY: a live display and a NUL-terminated name.
            unsafe { (x.intern_atom)(dpy, name.as_ptr(), 0) }
        };
        let (primary, utf8, incr) = (atom(c"PRIMARY"), atom(c"UTF8_STRING"), atom(c"INCR"));
        // The next event, waiting up to two seconds.
        let next = || {
            let end = std::time::Instant::now() + Duration::from_secs(2);
            // SAFETY: a live display; an event waits before it is taken.
            unsafe {
                while (x.pending)(dpy) == 0 {
                    if std::time::Instant::now() > end {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                let mut ev = XEvent { pad: [0; 24] };
                (x.next_event)(dpy, &mut ev);
                Some(ev)
            }
        };
        let result = (|| {
            // SAFETY: a live display; a 1×1 window of this connection that
            // then owns PRIMARY.
            unsafe {
                let w = (x.create_simple_window)(dpy, (x.default_root_window)(dpy), 0, 0, 1, 1, 0, 0, 0);
                (x.set_selection_owner)(dpy, primary, w, CURRENT_TIME);
                // A round trip: the server has made it the owner before the
                // reader is told (a flush only sent the request, and a
                // reader on another connection could get there first and
                // find no owner: the test failed once so).
                if (x.get_selection_owner)(dpy, primary) != w {
                    return Err(String::from("PRIMARY was not taken"));
                }
            }
            let _ = ready.send(());
            let req = loop {
                let ev = next().ok_or("nobody asked for PRIMARY")?;
                // SAFETY: the type says which structure Xlib wrote.
                if unsafe { ev.kind } == SELECTION_REQUEST {
                    // SAFETY: a selection request, by its type.
                    break unsafe { ev.request };
                }
            };
            // The requestor's property changes are heard from here on.
            let length = [text.len() as c_ulong];
            // SAFETY: a live display; one C long for format 32; the notify
            // is a full XEvent.
            unsafe {
                (x.select_input)(dpy, req.requestor, PROPERTY_CHANGE_MASK);
                (x.change_property)(
                    dpy,
                    req.requestor,
                    req.property,
                    incr,
                    32,
                    PROP_MODE_REPLACE,
                    length.as_ptr().cast(),
                    1,
                );
                let mut reply = XEvent {
                    notify: SelectionNotify {
                        kind: SELECTION_NOTIFY,
                        serial: 0,
                        send_event: 1,
                        display: dpy,
                        requestor: req.requestor,
                        selection: req.selection,
                        target: req.target,
                        property: req.property,
                        time: req.time,
                    },
                };
                (x.send_event)(dpy, req.requestor, 0, 0, &mut reply);
                (x.flush)(dpy);
            }
            // Each deletion asks for the next piece; the last is empty.
            let mut pieces = text.chunks(piece).chain(std::iter::once(&[][..]));
            let mut taken = 0;
            loop {
                let ev = next().ok_or(format!("the reader stopped after {taken} pieces"))?;
                // SAFETY: the type says which structure Xlib wrote.
                if unsafe { ev.kind } != PROPERTY_NOTIFY {
                    continue;
                }
                // SAFETY: as above.
                let p = unsafe { ev.property };
                if p.window != req.requestor || p.atom != req.property || p.state != PROPERTY_DELETE {
                    continue;
                }
                let Some(bytes) = pieces.next() else { break };
                // SAFETY: a live display; `bytes` is live for the call.
                unsafe {
                    (x.change_property)(
                        dpy,
                        req.requestor,
                        req.property,
                        utf8,
                        8,
                        PROP_MODE_REPLACE,
                        bytes.as_ptr(),
                        bytes.len() as c_int,
                    );
                    (x.flush)(dpy);
                }
                if bytes.is_empty() {
                    break;
                }
                taken += 1;
            }
            Ok(taken)
        })();
        // SAFETY: the connection is not used after.
        unsafe { (x.close_display)(dpy) };
        result
    }

    /// Another program's PRIMARY, answering each request in turn after
    /// its delay with its text. Gives how many it answered.
    fn slow_owner(answers: Vec<(Duration, &'static str)>, ready: Sender<()>) -> Result<usize, String> {
        let x = Xlib::load().ok_or("no libX11")?;
        // SAFETY: a null name opens $DISPLAY; the connection is this
        // thread's, and closed at the end.
        let dpy = unsafe { (x.open_display)(std::ptr::null()) };
        if dpy.is_null() {
            return Err(String::from("no display"));
        }
        // SAFETY: a live display and NUL-terminated names.
        let (primary, utf8) =
            unsafe { ((x.intern_atom)(dpy, c"PRIMARY".as_ptr(), 0), (x.intern_atom)(dpy, c"UTF8_STRING".as_ptr(), 0)) };
        let result = (|| {
            // SAFETY: a live display; a 1×1 window of this connection that
            // then owns PRIMARY.
            unsafe {
                let w = (x.create_simple_window)(dpy, (x.default_root_window)(dpy), 0, 0, 1, 1, 0, 0, 0);
                (x.set_selection_owner)(dpy, primary, w, CURRENT_TIME);
                // A round trip: the server has made it the owner before the
                // reader is told (a flush only sent the request, and a
                // reader on another connection could get there first and
                // find no owner: the test failed once so).
                if (x.get_selection_owner)(dpy, primary) != w {
                    return Err(String::from("PRIMARY was not taken"));
                }
            }
            let _ = ready.send(());
            let mut answered = 0;
            for (delay, answer) in answers {
                let end = Instant::now() + Duration::from_secs(3);
                let req = loop {
                    // SAFETY: a live display; an event waits before it is taken.
                    let ev = unsafe {
                        while (x.pending)(dpy) == 0 {
                            if Instant::now() > end {
                                return Err(format!("no request after {answered}"));
                            }
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        let mut ev = XEvent { pad: [0; 24] };
                        (x.next_event)(dpy, &mut ev);
                        ev
                    };
                    // SAFETY: the type says which structure Xlib wrote.
                    if unsafe { ev.kind } == SELECTION_REQUEST {
                        // SAFETY: a selection request, by its type.
                        break unsafe { ev.request };
                    }
                };
                std::thread::sleep(delay);
                // SAFETY: a live display; `answer` is live for the call; the
                // notify is a full XEvent.
                unsafe {
                    (x.change_property)(
                        dpy,
                        req.requestor,
                        req.property,
                        utf8,
                        8,
                        PROP_MODE_REPLACE,
                        answer.as_ptr(),
                        answer.len() as c_int,
                    );
                    let mut reply = XEvent {
                        notify: SelectionNotify {
                            kind: SELECTION_NOTIFY,
                            serial: 0,
                            send_event: 1,
                            display: dpy,
                            requestor: req.requestor,
                            selection: req.selection,
                            target: req.target,
                            property: req.property,
                            time: req.time,
                        },
                    };
                    (x.send_event)(dpy, req.requestor, 0, 0, &mut reply);
                    (x.flush)(dpy);
                }
                answered += 1;
            }
            Ok(answered)
        })();
        // SAFETY: the connection is not used after.
        unsafe { (x.close_display)(dpy) };
        result
    }

    /// An answer that comes after its read was given up is not the next
    /// read's: that one waits for its own. It was taken for it (both used
    /// one property), and a middle click pasted the older selection.
    #[test]
    fn a_late_answer_is_not_the_next_reads() {
        let _one = one_at_a_time();
        let Some(reader) = X11Primary::connect() else {
            eprintln!("no X display: skipped");
            return;
        };
        let (ready, is_ready) = channel();
        let late = READ_TIMEOUT + Duration::from_millis(150);
        // The second answer apart from the first: in one property, both
        // at once, the late notify read the fresh text by luck.
        let second = Duration::from_millis(100);
        let owner = std::thread::spawn(move || slow_owner(vec![(late, "stale"), (second, "fresh")], ready));
        is_ready.recv_timeout(Duration::from_secs(5)).expect("the owner is ready");
        assert_eq!(reader.get(), Primary::Failed, "the first read is given up");
        assert_eq!(reader.get(), Primary::Text(String::from("fresh")));
        assert_eq!(owner.join().unwrap(), Ok(2));
    }

    /// This process's resident memory, in bytes (Linux).
    fn resident() -> usize {
        let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
        let pages: usize = statm.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
        pages * 4096
    }

    /// Review (app, D-142): what patter sends in pieces is bounded per
    /// sending (64 MiB), but not how many sendings there are. Every request
    /// for a big PRIMARY with another property (or another window) starts a
    /// `Sending` with a copy of the whole text (`bytes.to_vec()`), kept for
    /// as long as its reader asks for a piece every 5 s. Another X client,
    /// hostile or only buggy, that asks 64 times for a 2 MiB selection and
    /// never reads makes patter hold 64 copies (128 MiB; at the 64 MiB a
    /// selection may be, 4 GiB); asking again within the 5 s keeps them.
    /// The text could be shared, and sendings bounded. (Fails on main:
    /// resident memory grows by about 128 MiB.)
    #[test]
    fn many_readers_of_a_big_primary_do_not_each_get_a_copy() {
        let _one = one_at_a_time();
        let Some(owner) = X11Primary::connect() else {
            eprintln!("no X display: skipped");
            return;
        };
        let Some(x) = Xlib::load() else { return };
        // SAFETY: a null name opens $DISPLAY; this thread's connection,
        // closed at the end.
        let dpy = unsafe { (x.open_display)(std::ptr::null()) };
        assert!(!dpy.is_null());
        let big = "z".repeat(2 << 20);
        assert!(owner.set(&big));
        // The owner's thread has handled `Own` once it answers a read.
        assert_eq!(owner.get(), Primary::Text(big.clone()));
        let before = resident();
        const ASKS: usize = 64;
        // SAFETY: a live display and NUL-terminated names; a 1×1 window of
        // this connection asks for PRIMARY in properties of its own, and
        // never deletes them (it reads nothing).
        let answered = unsafe {
            let (primary, utf8) =
                ((x.intern_atom)(dpy, c"PRIMARY".as_ptr(), 0), (x.intern_atom)(dpy, c"UTF8_STRING".as_ptr(), 0));
            let w = (x.create_simple_window)(dpy, (x.default_root_window)(dpy), 0, 0, 1, 1, 0, 0, 0);
            for n in 0..ASKS {
                let name = std::ffi::CString::new(format!("HOSTILE_{n}")).unwrap();
                let prop = (x.intern_atom)(dpy, name.as_ptr(), 0);
                (x.convert_selection)(dpy, primary, utf8, prop, w, CURRENT_TIME);
            }
            (x.flush)(dpy);
            let end = Instant::now() + Duration::from_secs(4);
            let mut answered = 0;
            while answered < ASKS && Instant::now() < end {
                if (x.pending)(dpy) == 0 {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                let mut ev = XEvent { pad: [0; 24] };
                (x.next_event)(dpy, &mut ev);
                if ev.kind == SELECTION_NOTIFY && ev.notify.property != 0 {
                    answered += 1;
                }
            }
            answered
        };
        let grown = resident().saturating_sub(before);
        // SAFETY: the connection is not used after.
        unsafe { (x.close_display)(dpy) };
        drop(owner);
        assert_eq!(answered, ASKS, "every request was answered (in pieces)");
        assert!(grown < 16 << 20, "{} MiB more held for {ASKS} readers of 2 MiB that read nothing", grown >> 20);
    }

    /// A PRIMARY sent in pieces is read whole. It was refused once its
    /// owner had been told to start (the property of type INCR was read
    /// and deleted): nothing pasted, and the owner waited for its timeout
    /// with the first piece.
    #[test]
    fn primary_sent_in_pieces_is_read_whole() {
        let _one = one_at_a_time();
        let Some(reader) = X11Primary::connect() else {
            eprintln!("no X display: skipped");
            return;
        };
        let mut text = String::new();
        for n in 0.. {
            if text.len() > 600_000 {
                break;
            }
            text.push_str(&format!("line {n}, ünïcödé\n"));
        }
        let (ready, is_ready) = channel();
        let sent = text.clone().into_bytes();
        let owner = std::thread::spawn(move || incr_owner(sent, 64 * 1024, ready));
        is_ready.recv_timeout(Duration::from_secs(5)).expect("the owner is ready");
        let got = reader.get();
        let pieces = owner.join().unwrap();
        assert_eq!(pieces, Ok(text.len().div_ceil(64 * 1024)), "the owner's side");
        assert!(
            got == Primary::Text(text.clone()),
            "{} bytes sent in pieces; the read gave {:?}",
            text.len(),
            match got {
                Primary::Text(t) => format!("{} bytes", t.len()),
                other => format!("{other:?}"),
            }
        );
    }
}
