//! What another program does to a window that owns or asks for a
//! selection: selections, properties, events sent to this connection; and
//! single key presses, the keyboard's map and the X error handler.
//! Functions are looked up in libX11 by name when they are called.

use std::ffi::{CString, c_char, c_int, c_long, c_short, c_uint, c_ulong, c_void};
use std::time::{Duration, Instant};

use super::{KeyEvent, Window, X, symbol};

/// X's `Atom`.
pub type Atom = c_ulong;

/// Xlib's `XSelectionRequestEvent`: another program asks the selection's
/// owner for it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SelectionRequest {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    pub owner: Window,
    pub requestor: Window,
    pub selection: Atom,
    pub target: Atom,
    pub property: Atom,
    pub time: c_ulong,
}

/// Xlib's `XSelectionEvent` (`SelectionNotify`): the owner's answer.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SelectionNotify {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    pub requestor: Window,
    pub selection: Atom,
    pub target: Atom,
    /// 0 (`None`): refused.
    pub property: Atom,
    pub time: c_ulong,
}

/// Xlib's `XClientMessageEvent`, of format 32: five longs of data.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ClientMessage {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    pub window: Window,
    pub message_type: Atom,
    pub format: c_int,
    pub data: [c_long; 5],
}

/// Xlib's `XPropertyEvent` (`PropertyNotify`): a property of a window
/// this connection listens to changed.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PropertyEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    pub window: Window,
    pub atom: Atom,
    pub time: c_ulong,
    /// [`NEW_VALUE`] or [`DELETED`].
    pub state: c_int,
}

/// `PropertyNewValue` and `PropertyDelete`.
pub const NEW_VALUE: c_int = 0;
pub const DELETED: c_int = 1;

/// Xlib's `XEvent`, with the structures used here.
#[repr(C)]
union Event {
    kind: c_int,
    key: KeyEvent,
    request: SelectionRequest,
    notify: SelectionNotify,
    message: ClientMessage,
    property: PropertyEvent,
    pad: [c_long; 24],
}

/// An event this connection was sent.
#[derive(Clone, Copy, Debug)]
pub enum Heard {
    Request(SelectionRequest),
    Notify(SelectionNotify),
    Message(ClientMessage),
    Property(PropertyEvent),
    /// Any other event, by its type.
    Other(c_int),
}

/// A window property's value: its type, its format (8, 16 or 32 bits an
/// item) and its items as Xlib hands them out (a `char`, a `short` or a
/// `long` each).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    pub kind: Atom,
    pub format: c_int,
    pub items: usize,
    pub bytes: Vec<u8>,
}

impl Property {
    /// A format 32 property's items (atoms, windows, numbers).
    pub fn longs(&self) -> Vec<c_ulong> {
        const SIZE: usize = std::mem::size_of::<c_ulong>();
        self.bytes.as_chunks::<SIZE>().0.iter().map(|c| c_ulong::from_ne_bytes(*c)).collect()
    }
}

/// An X error handler that only returns: Xlib's own ends the process.
unsafe extern "C" fn ignore_error(_display: *mut c_void, _event: *mut c_void) -> c_int {
    0
}

type SendEvent = unsafe extern "C" fn(*mut c_void, Window, c_int, c_long, *mut Event) -> c_int;
type InternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> Atom;
type CreateSimpleWindow =
    unsafe extern "C" fn(*mut c_void, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window;
type DestroyWindow = unsafe extern "C" fn(*mut c_void, Window) -> c_int;
type SetSelectionOwner = unsafe extern "C" fn(*mut c_void, Atom, Window, c_ulong) -> c_int;
type GetSelectionOwner = unsafe extern "C" fn(*mut c_void, Atom) -> Window;
type ConvertSelection = unsafe extern "C" fn(*mut c_void, Atom, Atom, Atom, Window, c_ulong) -> c_int;
type ChangeProperty = unsafe extern "C" fn(*mut c_void, Window, Atom, Atom, c_int, c_int, *const u8, c_int) -> c_int;
type GetWindowProperty = unsafe extern "C" fn(
    *mut c_void,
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
    *mut *mut u8,
) -> c_int;
type DeleteProperty = unsafe extern "C" fn(*mut c_void, Window, Atom) -> c_int;
type SelectInput = unsafe extern "C" fn(*mut c_void, Window, c_long) -> c_int;
type Pending = unsafe extern "C" fn(*mut c_void) -> c_int;
type NextEvent = unsafe extern "C" fn(*mut c_void, *mut Event) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void) -> c_int;
type ErrorHandler = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
type SetErrorHandler = unsafe extern "C" fn(Option<ErrorHandler>) -> Option<ErrorHandler>;
type DisplayKeycodes = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> c_int;
type GetKeyboardMapping = unsafe extern "C" fn(*mut c_void, u8, c_int, *mut c_int) -> *mut c_ulong;
type ChangeKeyboardMapping = unsafe extern "C" fn(*mut c_void, c_int, c_int, *mut c_ulong, c_int) -> c_int;

impl X {
    /// The Xlib function called `name`, as the type `F` (its C signature,
    /// by the caller). Panics if libX11 has none: a test cannot go on.
    fn function<F: Copy>(&self, name: &str) -> F {
        let p = symbol(self.lib, name).unwrap_or_else(|| panic!("libX11 has no {}", name));
        assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<*mut c_void>());
        // SAFETY: `F` is a function pointer type (the size was checked) and
        // `p` the address of the function it describes.
        unsafe { std::mem::transmute_copy::<*mut c_void, F>(&p) }
    }

    /// Asks for what a window manager is sent: the requests clients make
    /// of the root window's children, and the messages sent to the root
    /// window for it (EWMH). One client at a time may; under Xvfb there
    /// is no window manager, so this connection can.
    pub fn be_window_manager(&self) {
        let select: SelectInput = self.function("XSelectInput");
        // SAFETY: the open connection and its root window;
        // SubstructureNotifyMask | SubstructureRedirectMask.
        unsafe { select(self.display, self.root, (1 << 19) | (1 << 20)) };
        self.sync();
    }

    /// Flushes, and waits until the server has done all that was asked.
    pub fn sync(&self) {
        // SAFETY: the open connection.
        unsafe { (self.sync)(self.display, 0) };
    }

    /// X errors no longer end the process (the handler is the process's,
    /// for every connection): patter installs one like it
    /// (`x11_primary.rs`).
    pub fn ignore_errors(&self) {
        let set: SetErrorHandler = self.function("XSetErrorHandler");
        // SAFETY: a handler that only returns.
        unsafe { set(Some(ignore_error)) };
    }

    /// Sends `window` a press of the key `keycode` with the modifiers and
    /// locks of `state` (see `type_key`).
    pub fn press(&self, window: Window, keycode: c_uint, state: c_uint) {
        // KeyPress is 2, with KeyPressMask 1.
        self.key_event(2, 1, window, keycode, state);
        self.sync();
    }

    /// Sends `window` a release of the key `keycode` (see `type_key`).
    pub fn release(&self, window: Window, keycode: c_uint, state: c_uint) {
        // KeyRelease is 3, with KeyReleaseMask 2.
        self.key_event(3, 2, window, keycode, state);
        self.sync();
    }

    /// Sends one key event and does not wait for the server (`sync` does).
    fn key_event(&self, kind: c_int, mask: c_long, window: Window, keycode: c_uint, state: c_uint) {
        let send: SendEvent = self.function("XSendEvent");
        let mut event = Event { pad: [0; 24] };
        event.key = KeyEvent {
            kind,
            serial: 0,
            send_event: 1,
            display: self.display,
            window,
            root: self.root,
            subwindow: 0,
            time: 0,
            x: 1,
            y: 1,
            x_root: 1,
            y_root: 1,
            state,
            keycode,
            same_screen: 1,
        };
        // SAFETY: the open connection, and an event of the size and
        // layout Xlib reads, alive for the call.
        unsafe { send(self.display, window, 0, mask, &mut event) };
    }

    /// The atom called `name`.
    pub fn atom(&self, name: &str) -> Atom {
        let intern: InternAtom = self.function("XInternAtom");
        let name = CString::new(name).expect("an atom's name has no NUL");
        // SAFETY: the open connection and a C string.
        unsafe { intern(self.display, name.as_ptr(), 0) }
    }

    /// A new window of this connection: 1 by 1, never shown.
    pub fn window(&self) -> Window {
        let create: CreateSimpleWindow = self.function("XCreateSimpleWindow");
        // SAFETY: the open connection; a child of the root window.
        let w = unsafe { create(self.display, self.root, 0, 0, 1, 1, 0, 0, 0) };
        self.sync();
        w
    }

    /// Destroys a window made by `window`. Not flushed: `sync` sends it.
    pub fn destroy(&self, window: Window) {
        let destroy: DestroyWindow = self.function("XDestroyWindow");
        // SAFETY: the open connection.
        unsafe { destroy(self.display, window) };
    }

    /// The window that owns `selection`, 0 if none does.
    pub fn owner(&self, selection: Atom) -> Window {
        let get: GetSelectionOwner = self.function("XGetSelectionOwner");
        // SAFETY: the open connection.
        unsafe { get(self.display, selection) }
    }

    /// Makes `window` the owner of `selection`. True if the server agreed.
    pub fn own(&self, selection: Atom, window: Window) -> bool {
        let set: SetSelectionOwner = self.function("XSetSelectionOwner");
        // SAFETY: the open connection; CurrentTime (0).
        unsafe { set(self.display, selection, window, 0) };
        self.owner(selection) == window
    }

    /// Asks the owner of `selection` to put it, as `target`, into the
    /// property `property` of `requestor` (a window of this connection).
    /// Not flushed: `sync` sends it.
    pub fn convert(&self, selection: Atom, target: Atom, property: Atom, requestor: Window) {
        let convert: ConvertSelection = self.function("XConvertSelection");
        // SAFETY: the open connection; CurrentTime (0).
        unsafe { convert(self.display, selection, target, property, requestor, 0) };
    }

    fn change(&self, window: Window, property: Atom, kind: Atom, format: c_int, data: *const u8, items: usize) {
        let change: ChangeProperty = self.function("XChangeProperty");
        // SAFETY: the open connection; `data` holds `items` items of the
        // format (the callers below); PropModeReplace (0).
        unsafe { change(self.display, window, property, kind, format, 0, data, items as c_int) };
        self.sync();
    }

    /// Sets a property of bytes (format 8).
    pub fn set_bytes(&self, window: Window, property: Atom, kind: Atom, data: &[u8]) {
        self.change(window, property, kind, 8, data.as_ptr(), data.len());
    }

    /// Sets a property of 16-bit items (format 16; Xlib takes `short`s).
    pub fn set_shorts(&self, window: Window, property: Atom, kind: Atom, data: &[c_short]) {
        self.change(window, property, kind, 16, data.as_ptr().cast(), data.len());
    }

    /// Sets a property of 32-bit items (format 32; Xlib takes `long`s).
    pub fn set_longs(&self, window: Window, property: Atom, kind: Atom, data: &[c_ulong]) {
        self.change(window, property, kind, 32, data.as_ptr().cast(), data.len());
    }

    /// The value of a window's property; `None` if it has none.
    pub fn property(&self, window: Window, property: Atom) -> Option<Property> {
        let get: GetWindowProperty = self.function("XGetWindowProperty");
        let free: Free = self.function("XFree");
        let (mut kind, mut format, mut items, mut after) = (0 as Atom, 0 as c_int, 0 as c_ulong, 0 as c_ulong);
        let mut data: *mut u8 = std::ptr::null_mut();
        // SAFETY: the open connection; Xlib fills the five places, and
        // `data` (if not null) holds `items` items of `format`, each a
        // char, a short or a long, until it is freed.
        unsafe {
            let status = get(
                self.display,
                window,
                property,
                0,
                c_long::from(i32::MAX / 4),
                0,
                0,
                &mut kind,
                &mut format,
                &mut items,
                &mut after,
                &mut data,
            );
            if status != 0 || kind == 0 {
                return None;
            }
            let size = match format {
                8 => 1,
                16 => std::mem::size_of::<c_short>(),
                _ => std::mem::size_of::<c_long>(),
            };
            let bytes = if data.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(data, items as usize * size).to_vec()
            };
            free(data.cast());
            Some(Property { kind, format, items: items as usize, bytes })
        }
    }

    /// The next event sent to this connection, waiting up to `limit`.
    pub fn hear(&self, limit: Duration) -> Option<Heard> {
        let pending: Pending = self.function("XPending");
        let next: NextEvent = self.function("XNextEvent");
        let end = Instant::now() + limit;
        // SAFETY: the open connection.
        while unsafe { pending(self.display) } == 0 {
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut event = Event { pad: [0; 24] };
        // SAFETY: an event waits (so this does not block), and `event` is
        // the size Xlib writes; the type says which structure it wrote.
        unsafe {
            next(self.display, &mut event);
            Some(match event.kind {
                30 => Heard::Request(event.request),
                31 => Heard::Notify(event.notify),
                28 => Heard::Property(event.property),
                33 => Heard::Message(event.message),
                kind => Heard::Other(kind),
            })
        }
    }

    /// The root window of the screen.
    pub fn root(&self) -> Window {
        self.root
    }

    /// Hears the changes of `window`'s properties (`PropertyChangeMask`),
    /// or with `false` no longer.
    pub fn listen_to_properties(&self, window: Window, listen: bool) {
        let select: SelectInput = self.function("XSelectInput");
        // SAFETY: the open connection; PropertyChangeMask is 1 << 22.
        unsafe { select(self.display, window, if listen { 1 << 22 } else { 0 }) };
        self.sync();
    }

    /// Deletes a window's property.
    pub fn delete_property(&self, window: Window, property: Atom) {
        let delete: DeleteProperty = self.function("XDeleteProperty");
        // SAFETY: the open connection.
        unsafe { delete(self.display, window, property) };
        self.sync();
    }

    /// Waits for the next change of `property` of `window` to `state`
    /// ([`NEW_VALUE`] or [`DELETED`]); other events are dropped.
    pub fn hear_property(&self, window: Window, property: Atom, state: c_int, limit: Duration) -> Option<()> {
        let end = Instant::now() + limit;
        loop {
            match self.hear(end.saturating_duration_since(Instant::now()))? {
                Heard::Property(p) if p.window == window && p.atom == property && p.state == state => return Some(()),
                _ => continue,
            }
        }
    }

    /// The next request for a selection this connection owns.
    pub fn hear_request(&self, limit: Duration) -> Option<SelectionRequest> {
        let end = Instant::now() + limit;
        loop {
            if let Heard::Request(r) = self.hear(end.saturating_duration_since(Instant::now()))? {
                return Some(r);
            }
        }
    }

    /// The next answer to a `convert` of this connection.
    pub fn hear_notify(&self, limit: Duration) -> Option<SelectionNotify> {
        let end = Instant::now() + limit;
        loop {
            if let Heard::Notify(n) = self.hear(end.saturating_duration_since(Instant::now()))? {
                return Some(n);
            }
        }
    }

    /// Answers a selection request: `property` is where the value was
    /// put, or 0 (`None`) to refuse.
    pub fn answer(&self, request: &SelectionRequest, property: Atom) {
        let send: SendEvent = self.function("XSendEvent");
        let mut event = Event { pad: [0; 24] };
        event.notify = SelectionNotify {
            kind: 31,
            serial: 0,
            send_event: 1,
            display: self.display,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
            time: request.time,
        };
        // SAFETY: the open connection and a full event; no event mask.
        unsafe { send(self.display, request.requestor, 0, 0, &mut event) };
        self.sync();
    }

    /// Sends `to` a client message of format 32 and the type `kind`, as
    /// the drag-and-drop protocol does (no event mask: it goes to the
    /// window's own program).
    pub fn message(&self, to: Window, kind: Atom, data: [c_long; 5]) {
        let send: SendEvent = self.function("XSendEvent");
        let mut event = Event { pad: [0; 24] };
        event.message = ClientMessage {
            kind: 33,
            serial: 0,
            send_event: 1,
            display: self.display,
            window: to,
            message_type: kind,
            format: 32,
            data,
        };
        // SAFETY: the open connection and a full event; no event mask.
        unsafe { send(self.display, to, 0, 0, &mut event) };
        self.sync();
    }

    /// The next client message of the type `kind` sent to this connection.
    pub fn hear_message(&self, kind: Atom, limit: Duration) -> Option<ClientMessage> {
        let end = Instant::now() + limit;
        loop {
            match self.hear(end.saturating_duration_since(Instant::now()))? {
                Heard::Message(m) if m.message_type == kind => return Some(m),
                _ => continue,
            }
        }
    }

    /// A key code of the server's keyboard that no key uses, if any.
    pub fn free_key(&self) -> Option<c_uint> {
        let range: DisplayKeycodes = self.function("XDisplayKeycodes");
        let map: GetKeyboardMapping = self.function("XGetKeyboardMapping");
        let free: Free = self.function("XFree");
        let (mut min, mut max, mut per) = (0, 0, 0);
        // SAFETY: the open connection; the map holds `per` keysyms for
        // each of the key codes asked for, until it is freed.
        unsafe {
            range(self.display, &mut min, &mut max);
            let count = (max - min + 1) as usize;
            let syms = map(self.display, min as u8, count as c_int, &mut per);
            if syms.is_null() || per <= 0 {
                return None;
            }
            let per = per as usize;
            let all = std::slice::from_raw_parts(syms, count * per);
            // From the top: the low codes are the keyboard's.
            let found = (0..count).rev().find(|k| all[k * per..(k + 1) * per].iter().all(|s| *s == 0));
            free(syms.cast());
            found.map(|k| k as c_uint + min as c_uint)
        }
    }

    /// Makes the key `keycode` give `keysym` (0, `NoSymbol`: nothing).
    pub fn map_key(&self, keycode: c_uint, keysym: c_ulong) {
        let change: ChangeKeyboardMapping = self.function("XChangeKeyboardMapping");
        let mut syms = [keysym];
        // SAFETY: the open connection; one keysym for one key code.
        unsafe { change(self.display, keycode as c_int, 1, syms.as_mut_ptr(), 1) };
        self.sync();
    }
}
