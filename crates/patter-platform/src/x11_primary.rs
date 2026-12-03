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
use std::time::Duration;

type Display = c_void;
type Window = c_ulong;
type Atom = c_ulong;
type Time = c_ulong;

const SELECTION_CLEAR: c_int = 29;
const SELECTION_REQUEST: c_int = 30;
const SELECTION_NOTIFY: c_int = 31;
const XA_ATOM: Atom = 4;
const PROP_MODE_REPLACE: c_int = 0;
const ANY_PROPERTY_TYPE: Atom = 0;
const CURRENT_TIME: Time = 0;
/// How long a read waits for the selection's owner.
const READ_TIMEOUT: Duration = Duration::from_millis(300);
/// Bigger selections are not offered to other programs (they would need the
/// INCR protocol, and must fit one request on servers without BIG-REQUESTS:
/// 256 KiB less the header); patter gives up PRIMARY instead, and pastes them
/// from memory itself.
const MAX_OWNED: usize = 192 * 1024;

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

/// Xlib's `XEvent`: a union padded to 24 longs.
#[repr(C)]
union XEvent {
    kind: c_int,
    request: SelectionRequest,
    notify: SelectionNotify,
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
    Read(Sender<Primary>),
}

/// What reading PRIMARY gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Primary {
    /// The selection's text.
    Text(String),
    /// No program owns PRIMARY.
    NoOwner,
    /// A program owns it and gave nothing usable: no answer in time, not
    /// text, or too big (sent in pieces). Nothing is pasted then, not an
    /// older text.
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
        let offered = text.len() <= MAX_OWNED;
        self.send(if offered { Cmd::Own(text.to_string()) } else { Cmd::Disown });
        offered
    }

    /// The PRIMARY selection, from whichever program owns it (waits for it
    /// briefly).
    pub fn get(&self) -> Primary {
        let (tx, rx) = channel();
        self.send(Cmd::Read(tx));
        rx.recv_timeout(READ_TIMEOUT).unwrap_or(Primary::Failed)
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
    property: Atom,
    incr: Atom,
    /// What patter offers while it owns PRIMARY.
    owned: Option<String>,
    /// A read waiting for the owner's answer.
    reading: Option<Sender<Primary>>,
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
        let (targets, property, incr) = (atom(c"TARGETS"), atom(c"PATTER_SELECTION"), atom(c"INCR"));
        // SAFETY: a 1×1 unmapped child of the root window on a live display.
        let win = unsafe {
            let root = (x.default_root_window)(dpy);
            (x.create_simple_window)(dpy, root, 0, 0, 1, 1, 0, 0, 0)
        };
        Conn { x, dpy, win, primary, utf8, string, text, targets, property, incr, owned: None, reading: None }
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
            // SAFETY: two valid pollfd entries.
            if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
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
                self.owned = Some(text);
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
                    let _ = tx.send(Primary::Text(text.clone()));
                    return;
                }
                // SAFETY: a live display and an interned atom.
                if unsafe { (self.x.get_selection_owner)(self.dpy, self.primary) } == 0 {
                    let _ = tx.send(Primary::NoOwner);
                    return;
                }
                if let Some(old) = self.reading.replace(tx) {
                    let _ = old.send(Primary::Failed);
                }
                // SAFETY: a live display, our window, interned atoms.
                unsafe {
                    (self.x.convert_selection)(
                        self.dpy,
                        self.primary,
                        self.utf8,
                        self.property,
                        self.win,
                        CURRENT_TIME,
                    );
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
                if n.requestor == self.win
                    && let Some(tx) = self.reading.take()
                {
                    let text = if n.property == 0 { None } else { self.read_property() };
                    let _ = tx.send(text.map_or(Primary::Failed, Primary::Text));
                }
            }
            _ => {}
        }
    }

    /// Another program asks for PRIMARY.
    fn answer(&mut self, req: SelectionRequest) {
        // Old clients leave the property out: use the target's name.
        let prop = if req.property == 0 { req.target } else { req.property };
        let mut ok = false;
        if let (Some(text), true) = (&self.owned, req.selection == self.primary) {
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
                    let latin1: Vec<u8>;
                    let (kind, bytes) = if req.target == self.string {
                        latin1 = text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
                        (self.string, latin1.as_slice())
                    } else {
                        (self.utf8, text.as_bytes())
                    };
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

    /// The text the owner put in our property (deleted after reading).
    fn read_property(&mut self) -> Option<String> {
        let (mut kind, mut format, mut items, mut after) = (0 as Atom, 0 as c_int, 0 as c_ulong, 0 as c_ulong);
        let mut data: *mut c_uchar = std::ptr::null_mut();
        // SAFETY: a live display and our window; Xlib fills the out
        // parameters, and `data` (when not null) is freed with XFree after
        // copying `items` bytes of format-8 data.
        unsafe {
            let status = (self.x.get_window_property)(
                self.dpy,
                self.win,
                self.property,
                0,
                (MAX_OWNED as c_long) * 4,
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
            // INCR (a selection too big for one property) is not read, and
            // neither is a property with more than was asked for (`after`):
            // nothing rather than a part of the text.
            let text = (kind != self.incr && format == 8 && after == 0)
                .then(|| String::from_utf8_lossy(std::slice::from_raw_parts(data, items as usize)).into_owned());
            (self.x.free)(data.cast());
            text
        }
    }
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
    #[test]
    fn primary_between_two_clients() {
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
        // Too big to offer: a gives PRIMARY up rather than keep offering the
        // older text, and says so; nobody owns it then.
        assert!(!a.set(&"y".repeat(MAX_OWNED + 1)));
        assert_eq!(a.get(), Primary::NoOwner);
        assert_eq!(b.get(), Primary::NoOwner);
        drop(a);
    }
}
