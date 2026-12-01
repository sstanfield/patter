//! The X11 PRIMARY selection (`PLAN.md` 10.3, decision D-7): select in
//! patter, middle-click in another X11 program, and the other way round.
//! miniquad only does CLIPBOARD, so patter keeps a second, private X
//! connection with an unmapped window on a thread of its own, which owns
//! PRIMARY while patter's selection is the latest and answers other
//! programs' requests for it; reading asks the current owner.
//!
//! libX11 is loaded at run time (as miniquad does), so patter starts
//! without it; then PRIMARY stays in memory only.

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
/// INCR protocol); they stay in memory, for pasting into patter.
const MAX_OWNED: usize = 256 * 1024;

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
        })
    }
}

enum Cmd {
    Own(String),
    Read(Sender<Option<String>>),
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
        // SAFETY: XOpenDisplay with NULL opens $DISPLAY; the connection is
        // used only by the thread it is moved to.
        let dpy = unsafe { (x.open_display)(std::ptr::null()) };
        if dpy.is_null() {
            return None;
        }
        let mut fds = [0 as c_int; 2];
        // SAFETY: pipe() fills two descriptors into the array.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return None;
        }
        let (tx, rx) = channel();
        let conn = Conn::new(x, dpy);
        std::thread::Builder::new().name("patter-x11-primary".into()).spawn(move || conn.run(rx, fds[0])).ok()?;
        Some(X11Primary { tx, wake: fds[1] })
    }

    fn send(&self, cmd: Cmd) {
        if self.tx.send(cmd).is_ok() {
            // SAFETY: writes one byte from a live buffer to our own pipe.
            unsafe { libc::write(self.wake, [1u8].as_ptr().cast(), 1) };
        }
    }

    /// Makes `text` the PRIMARY selection of the display.
    pub fn set(&self, text: &str) {
        if text.len() <= MAX_OWNED {
            self.send(Cmd::Own(text.to_string()));
        }
    }

    /// The PRIMARY selection, from whichever program owns it (waits for it
    /// briefly); `None` if there is none or it did not answer.
    pub fn get(&self) -> Option<String> {
        let (tx, rx) = channel();
        self.send(Cmd::Read(tx));
        rx.recv_timeout(READ_TIMEOUT).ok().flatten()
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
    reading: Option<Sender<Option<String>>>,
}

// SAFETY: the connection is created on one thread and then used only by
// the thread it is moved to (Xlib connections may move between threads;
// they must not be used by two at once, which this ensures).
unsafe impl Send for Conn {}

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
                return; // the X11Primary is gone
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
            Cmd::Read(tx) => {
                if let Some(text) = &self.owned {
                    let _ = tx.send(Some(text.clone()));
                    return;
                }
                if let Some(old) = self.reading.replace(tx) {
                    let _ = old.send(None);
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
            SELECTION_CLEAR => self.owned = None,
            // SAFETY: Xlib put a selection request there (its type says so).
            SELECTION_REQUEST => self.answer(unsafe { ev.request }),
            SELECTION_NOTIFY => {
                // SAFETY: a selection notify, by its type.
                let n = unsafe { ev.notify };
                if n.requestor == self.win
                    && let Some(tx) = self.reading.take()
                {
                    let text = if n.property == 0 { None } else { self.read_property() };
                    let _ = tx.send(text);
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
                    let kind = if req.target == self.string { self.string } else { self.utf8 };
                    (self.x.change_property)(
                        self.dpy,
                        req.requestor,
                        prop,
                        kind,
                        8,
                        PROP_MODE_REPLACE,
                        text.as_ptr(),
                        text.len() as c_int,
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
            // INCR (a selection too big for one property) is not read.
            let text = (kind != self.incr && format == 8)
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
    #[test]
    fn primary_between_two_clients() {
        let (Some(a), Some(b)) = (X11Primary::connect(), X11Primary::connect()) else {
            eprintln!("no X display: skipped");
            return;
        };
        a.set("from a: ünïcödé 中文");
        assert_eq!(b.get().as_deref(), Some("from a: ünïcödé 中文"));
        assert_eq!(a.get().as_deref(), Some("from a: ünïcödé 中文"), "the owner answers itself");
        b.set("from b");
        assert_eq!(a.get().as_deref(), Some("from b"), "a lost PRIMARY to b");
        let big = "x".repeat(100_000);
        a.set(&big);
        assert_eq!(b.get().map(|s| s.len()), Some(big.len()));
    }
}
