#![allow(non_upper_case_globals, non_snake_case)]

//! The CLIPBOARD selection on X11: reading what another program owns, and
//! answering for what the window owns.
//!
//! A selection is a conversation with another program through the server
//! (ICCCM 2), and the other program may be slow, stopped, gone or hostile.
//! So a read waits a bounded time for each step (`READ_WAIT`), takes a
//! bounded amount (`READ_MAX`), and takes from the window's event queue
//! only the events of the conversation: every other event stays where it
//! is for the event loop. (Upstream read with `XNextEvent` in a loop: no
//! end to the wait, and every key, resize and close request met on the way
//! was thrown away.)

use std::convert::TryFrom;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::libx11::*;

/// How long a read waits for the owner's answer, and then for each piece
/// of an answer sent in pieces. The window does nothing else meanwhile.
const READ_WAIT: Duration = Duration::from_millis(1000);

/// The most a read takes (text for a paste). An owner that sends more is
/// left alone and the read gives nothing.
const READ_MAX: usize = 64 << 20;

/// The predefined atoms `ATOM` and `STRING`.
const XA_ATOM: Atom = 4;
const XA_STRING: Atom = 31;

/// The first event of type `kind` for `window`, waiting for it until
/// `deadline`. Events of other types are not touched.
unsafe fn wait_event(
    libx11: &mut LibX11,
    display: *mut Display,
    window: Window,
    kind: libc::c_int,
    deadline: Instant,
) -> Option<XEvent> {
    let mut event = XEvent { type_0: 0 };
    loop {
        // SAFETY (the caller's): `display` is the live connection and
        // `event` is an XEvent to write to. The call sends what is
        // buffered, reads what has arrived and searches the queue.
        if (libx11.XCheckTypedWindowEvent)(display, window, kind, &mut event) != 0 {
            return Some(event);
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        let mut fd = libc::pollfd { fd: (*(display as _XPrivDisplay)).fd, events: libc::POLLIN, revents: 0 };
        let ms = left.as_millis().clamp(1, 60_000) as libc::c_int;
        if libc::poll(&mut fd, 1, ms) < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return None;
        }
    }
}

/// What `take_property` found.
enum Taken {
    /// No such property (not yet, or no more).
    Absent,
    Is {
        kind: Atom,
        format: libc::c_int,
        bytes: Vec<u8>,
    },
}

/// Reads a property of the window and deletes it. `None`: the read failed
/// or the property holds more than `READ_MAX`.
unsafe fn take_property(libx11: &mut LibX11, display: *mut Display, window: Window, property: Atom) -> Option<Taken> {
    let mut buf = std::ptr::null_mut::<libc::c_uchar>();
    let mut items: libc::c_ulong = 0;
    let mut kind = 0 as Atom;
    let mut format: libc::c_int = 0;
    let mut after: libc::c_ulong = 0;
    // The length is in 4-byte units.
    let status = (libx11.XGetWindowProperty)(
        display,
        window,
        property,
        0,
        (READ_MAX / 4 + 1) as libc::c_long,
        true as _,
        AnyPropertyType,
        &mut kind,
        &mut format,
        &mut items,
        &mut after,
        &mut buf,
    );
    let taken = if status != 0 {
        None
    } else if kind == 0 {
        Some(Taken::Absent)
    } else if after != 0 {
        // More than a read takes: the server kept it. Not on our window.
        (libx11.XDeleteProperty)(display, window, property);
        None
    } else {
        let len = items as usize * item_bytes(format);
        let bytes = if buf.is_null() || len == 0 {
            Vec::new()
        } else {
            // SAFETY: Xlib returned `items` items of `format` at `buf`,
            // which is `len` bytes (`item_bytes`), and one byte more.
            std::slice::from_raw_parts(buf, len).to_vec()
        };
        Some(Taken::Is { kind, format, bytes })
    };
    if !buf.is_null() {
        (libx11.XFree)(buf as *mut libc::c_void);
    }
    taken
}

/// The text of a taken property: bytes (format 8) only. An owner chooses
/// the format; 16 and 32 are arrays of C shorts and longs, never text.
fn text_of(taken: Taken) -> Option<Vec<u8>> {
    match taken {
        Taken::Is { format: 8, bytes, .. } => Some(bytes),
        _ => None,
    }
}

unsafe fn get_clipboard(libx11: &mut LibX11, display: *mut Display, window: Window, format: Atom) -> Option<Vec<u8>> {
    let (clipboard, place, incr) = (libx11.extensions.clipboard, libx11.extensions.xsel_data, libx11.extensions.incr);
    // Our own: no need to ask ourselves through the server (and the
    // answer would have to be given by the event loop this call holds up).
    let owner = (libx11.XGetSelectionOwner)(display, clipboard);
    if owner == window {
        return owned().map(String::into_bytes);
    }
    if owner == 0 {
        return None;
    }
    // Nothing of an earlier read that was given up.
    (libx11.XDeleteProperty)(display, window, place);
    (libx11.XConvertSelection)(display, clipboard, format, place, window, CurrentTime as Time);

    let deadline = Instant::now() + READ_WAIT;
    let answer = loop {
        let event = wait_event(libx11, display, window, SelectionNotify, deadline)?;
        if event.xselection.selection == clipboard {
            break event.xselection;
        }
    };
    // Property None: the owner cannot give text.
    if answer.property != place {
        return None;
    }
    let first = match take_property(libx11, display, window, place)? {
        Taken::Absent => return None,
        first @ Taken::Is { .. } => first,
    };
    if !matches!(first, Taken::Is { kind, .. } if kind == incr) {
        return text_of(first);
    }
    // In pieces (ICCCM 2.7.2, INCR). Deleting the property, as the read
    // just did, asks for the next piece; each arrives as a new value of
    // the property, and an empty one is the end. Only a change of this
    // property counts (a window manager changes others at any time), and
    // a change may be an old one (of the INCR property itself): then the
    // property is absent, which is not the end.
    let mut bytes = Vec::new();
    let mut deadline = Instant::now() + READ_WAIT;
    loop {
        let event = wait_event(libx11, display, window, PropertyNotify, deadline)?;
        if event.xproperty.atom != place || event.xproperty.state != PropertyNewValue {
            continue;
        }
        let piece = match take_property(libx11, display, window, place)? {
            Taken::Absent => continue,
            piece => text_of(piece)?,
        };
        if piece.is_empty() {
            return Some(bytes);
        }
        if bytes.len() + piece.len() > READ_MAX {
            return None;
        }
        bytes.extend_from_slice(&piece);
        deadline = Instant::now() + READ_WAIT;
    }
}

/// The bytes Xlib holds for each item of a property of the given format:
/// chars, shorts and longs (so 8 for format 32 on a 64-bit system, and 2,
/// not 4, for format 16: upstream read twice what Xlib had allocated).
pub(crate) fn item_bytes(format: libc::c_int) -> usize {
    match format {
        8 => std::mem::size_of::<libc::c_char>(),
        16 => std::mem::size_of::<libc::c_short>(),
        32 => std::mem::size_of::<libc::c_long>(),
        _ => 0,
    }
}

// The text the window owns CLIPBOARD with. Behind a lock: it is set by
// whichever thread sets the clipboard and read by the event loop (upstream
// had a `static mut` here). Shared with the transfers in pieces that send
// it (`Sends`), which go on with it after a newer copy.
static MESSAGE: std::sync::Mutex<Option<Arc<str>>> = std::sync::Mutex::new(None);

fn owned() -> Option<String> {
    MESSAGE.lock().unwrap_or_else(|e| e.into_inner()).as_deref().map(String::from)
}

/// Another program has taken CLIPBOARD (`SelectionClear`): the text is no
/// longer asked for.
pub(crate) fn forget_owned() {
    *MESSAGE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Claim that our app is X11 clipboard owner
/// Now when some other linux app will ask X11 for clipboard content - it will be redirected to our app
unsafe fn claim_clipboard_ownership(libx11: &mut LibX11, display: *mut Display, window: Window, message: &str) {
    *MESSAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::from(message));
    (libx11.XSetSelectionOwner)(display, libx11.extensions.clipboard, window, CurrentTime as Time);
}

/// The most bytes one request to the server carries as a property's
/// value. A text that is more is sent in pieces (`Sends`).
unsafe fn one_request_max(libx11: &mut LibX11, display: *mut Display) -> usize {
    let units = (libx11.XExtendedMaxRequestSize)(display).max((libx11.XMaxRequestSize)(display));
    // 4-byte units, less the request's own header.
    (units.max(0) as usize * 4).saturating_sub(64)
}

/// How long the window waits for an asker to take each piece of a text
/// sent in pieces; then it gives the transfer up.
const SEND_WAIT: Duration = Duration::from_secs(5);

/// The most transfers in pieces at once: one more asker is refused.
const SENDS_MAX: usize = 8;

/// The most bytes in one piece.
const PIECE_MAX: usize = 1 << 20;

/// A text sent in pieces to one asker (ICCCM 2.7.2, INCR).
struct Transfer {
    requestor: Window,
    property: Atom,
    /// The type of the pieces (`UTF8_STRING`, `STRING`, ...).
    kind: Atom,
    bytes: Arc<[u8]>,
    /// How many of `bytes` were sent; past their end once the empty
    /// piece that ends the transfer was.
    sent: usize,
    /// When the asker must have taken the last piece.
    deadline: Instant,
}

/// The texts being sent in pieces, by the event loop. The asker deletes
/// the property to ask for the next piece: the window hears that
/// (`PropertyNotify` on the asker's window, which it listens to for the
/// transfer's time) and writes the next, until a piece of length zero. An
/// asker that stops taking pieces is given up after `SEND_WAIT`, and the
/// text it held is let go: the loop never waits for an asker.
#[derive(Default)]
pub(crate) struct Sends {
    list: Vec<Transfer>,
    /// For each asker's window listened to, the events this client chose
    /// on it before: put back when its transfers end. An asker may name
    /// any window, the window's own or the root included, and a client has
    /// one set of events a window: setting `PropertyChangeMask` alone
    /// took the window's keys, pointer and focus, or the root's property
    /// changes (`Xft.dpi`), for good (the review of 2026-12-04).
    masks: Vec<(Window, libc::c_long)>,
}

impl Sends {
    /// Starts sending `bytes` to the asker of `request`: tells it the
    /// transfer is in pieces. False if it cannot be started (too many).
    unsafe fn start(
        &mut self,
        libx11: &mut LibX11,
        display: *mut Display,
        request: &XSelectionRequestEvent,
        property: Atom,
        kind: Atom,
        bytes: Arc<[u8]>,
    ) -> bool {
        // An asker that asks again into the same place starts over.
        self.list.retain(|s| (s.requestor, s.property) != (request.requestor, property));
        if self.list.len() >= SENDS_MAX {
            return false;
        }
        if !self.masks.iter().any(|&(w, _)| w == request.requestor) {
            let mut attributes: XWindowAttributes = std::mem::zeroed();
            // A window that is gone has none (its error is ignored, D-115).
            let mask = if (libx11.XGetWindowAttributes)(display, request.requestor, &mut attributes) != 0 {
                attributes.your_event_mask
            } else {
                NoEventMask
            };
            self.masks.push((request.requestor, mask));
        }
        let before = self.masks.iter().find(|&&(w, _)| w == request.requestor).map_or(NoEventMask, |&(_, m)| m);
        (libx11.XSelectInput)(display, request.requestor, before | PropertyChangeMask);
        // The type INCR, and a lower bound of the size (ICCCM 2.7.2).
        let size: [libc::c_ulong; 1] = [bytes.len() as libc::c_ulong];
        (libx11.XChangeProperty)(
            display,
            request.requestor,
            property,
            libx11.extensions.incr,
            32,
            PropModeReplace,
            size.as_ptr() as *const libc::c_uchar,
            1,
        );
        let deadline = Instant::now() + SEND_WAIT;
        self.list.push(Transfer { requestor: request.requestor, property, kind, bytes, sent: 0, deadline });
        true
    }

    /// A property changed on a window the window does not own: when it is
    /// an asker deleting a piece's property, the next piece.
    pub(crate) unsafe fn property_changed(
        &mut self,
        libx11: &mut LibX11,
        display: *mut Display,
        event: &XPropertyEvent,
    ) {
        const PROPERTY_DELETE: libc::c_int = 1;
        if event.state != PROPERTY_DELETE {
            return;
        }
        let Some(at) = self.list.iter().position(|s| s.requestor == event.window && s.property == event.atom) else {
            return;
        };
        let send = &mut self.list[at];
        let piece_max = one_request_max(libx11, display).clamp(1, PIECE_MAX);
        let piece = &send.bytes[send.sent.min(send.bytes.len())..];
        let piece = &piece[..piece.len().min(piece_max)];
        (libx11.XChangeProperty)(
            display,
            send.requestor,
            send.property,
            send.kind,
            8,
            PropModeReplace,
            piece.as_ptr(),
            piece.len() as libc::c_int,
        );
        if piece.is_empty() {
            // That was the end.
            let send = self.list.swap_remove(at);
            self.stop_listening(libx11, display, send.requestor);
        } else {
            send.sent += piece.len();
            send.deadline = Instant::now() + SEND_WAIT;
        }
    }

    /// Gives up the transfers whose asker took no piece in time; when the
    /// next one is due if none is taken meanwhile.
    pub(crate) unsafe fn expire(
        &mut self,
        libx11: &mut LibX11,
        display: *mut Display,
        now: Instant,
    ) -> Option<Instant> {
        for gone in expired(&mut self.list, now) {
            self.stop_listening(libx11, display, gone);
        }
        self.list.iter().map(|s| s.deadline).min()
    }

    /// Hears of `requestor`'s window what it did before its transfers,
    /// unless another transfer to it goes on. (Its window may be gone: the
    /// error is ignored.)
    unsafe fn stop_listening(&mut self, libx11: &mut LibX11, display: *mut Display, requestor: Window) {
        if self.list.iter().any(|s| s.requestor == requestor) {
            return;
        }
        let Some(at) = self.masks.iter().position(|&(w, _)| w == requestor) else { return };
        let (_, before) = self.masks.swap_remove(at);
        (libx11.XSelectInput)(display, requestor, before);
    }
}

/// Takes the transfers past their deadline out of `list`: their askers.
fn expired(list: &mut Vec<Transfer>, now: Instant) -> Vec<Window> {
    let mut gone = Vec::new();
    list.retain(|s| {
        let keep = s.deadline > now;
        if !keep {
            gone.push(s.requestor);
        }
        keep
    });
    gone
}

/// The text as ICCCM's `STRING`: Latin-1, with `?` for what it lacks.
fn latin1(text: &str) -> Vec<u8> {
    text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
}

/// Another program asks for a selection of the window's
/// (`SelectionRequest`): the text as `UTF8_STRING`,
/// `text/plain;charset=utf-8`, `TEXT` or `STRING`, or the list of those
/// for `TARGETS`, which every owner must answer (ICCCM 2.6.2) and which
/// many programs ask first: upstream refused it, and they saw an empty
/// clipboard. Anything else is refused. A text too big for one request is
/// sent in pieces (`Sends`; it was refused).
pub(crate) unsafe fn respond_to_clipboard_request(
    libx11: &mut LibX11,
    display: *mut Display,
    event: *const XEvent,
    sends: &mut Sends,
) {
    assert!((*event).type_0 == SelectionRequest); // is it really SelectionRequest

    let request = (*event).xselectionrequest;
    let x = &libx11.extensions;
    let (clipboard, targets, utf8, text, plain) = (x.clipboard, x.targets, x.utf8_string, x.text, x.text_plain_utf8);
    // A client from before ICCCM leaves the property out: the target's
    // name is used.
    let property = if request.property == 0 { request.target } else { request.property };
    let mut given = false;
    let message = MESSAGE.lock().unwrap_or_else(|e| e.into_inner());
    if let (Some(message), true) = (message.as_ref(), request.selection == clipboard) {
        if request.target == targets {
            // Format 32 is an array of C longs.
            let list: [libc::c_ulong; 5] = [targets, utf8, plain, text, XA_STRING];
            (libx11.XChangeProperty)(
                display,
                request.requestor,
                property,
                XA_ATOM,
                32,
                PropModeReplace,
                list.as_ptr() as *const libc::c_uchar,
                list.len() as libc::c_int,
            );
            given = true;
        } else if [utf8, plain, text, XA_STRING].contains(&request.target) {
            let (kind, bytes): (Atom, Arc<[u8]>) = if request.target == XA_STRING {
                (XA_STRING, Arc::from(latin1(message)))
            } else if request.target == plain {
                (plain, Arc::from(Arc::clone(message)))
            } else {
                (utf8, Arc::from(Arc::clone(message)))
            };
            if bytes.len() > one_request_max(libx11, display) {
                given = sends.start(libx11, display, &request, property, kind, bytes);
            } else {
                (libx11.XChangeProperty)(
                    display,
                    request.requestor,
                    property,
                    kind,
                    8,
                    PropModeReplace,
                    bytes.as_ptr(),
                    bytes.len() as libc::c_int,
                );
                given = true;
            }
        }
    }
    drop(message);

    let mut answer = XSelectionEvent {
        type_0: SelectionNotify,
        serial: 0,
        send_event: 0,
        display: request.display,
        requestor: request.requestor,
        selection: request.selection,
        target: request.target,
        // None says the request is refused.
        property: if given { property } else { 0 },
        time: request.time,
    };
    // The requestor's window may be gone by now: the error that makes is
    // ignored (`ignore_x_error`; Xlib's own handler ends the process).
    (libx11.XSendEvent)(
        display,
        answer.requestor,
        false as _,
        NoEventMask,
        &mut answer as *mut XSelectionEvent as *mut XEvent,
    );
}

pub struct X11Clipboard {
    libx11: LibX11,
    display: *mut Display,
    window: Window,
}
// SAFETY: the display may be used from any thread: `run` calls
// XInitThreads before anything else, so Xlib locks the connection for
// each call. The clipboard is kept in a `Mutex` (lib.rs, `CLIPBOARD`), so
// one thread at a time is in it, and `run` takes it out of there before
// it closes the connection (`drop_clipboard`, which waits for that lock).
unsafe impl Send for X11Clipboard {}
// SAFETY: as above; it has no method that takes `&self`.
unsafe impl Sync for X11Clipboard {}

impl X11Clipboard {
    pub fn new(libx11: LibX11, display: *mut Display, window: Window) -> X11Clipboard {
        X11Clipboard { libx11, display, window }
    }
}
impl crate::native::Clipboard for X11Clipboard {
    fn get(&mut self) -> Option<String> {
        let utf8_string = self.libx11.extensions.utf8_string;
        // SAFETY: the display is open and the window is its own for as
        // long as this clipboard exists (see `Send` above).
        let bytes = unsafe { get_clipboard(&mut self.libx11, self.display, self.window, utf8_string)? };
        String::from_utf8(bytes).ok()
    }

    fn set(&mut self, data: &str) {
        // SAFETY: as in `get`.
        unsafe {
            claim_clipboard_ownership(&mut self.libx11, self.display, self.window, data);
        };
    }
}

#[cfg(test)]
mod tests {
    use super::{item_bytes, latin1};

    /// Review of the copy. Xlib's manual, `XGetWindowProperty`: "If the
    /// returned format is 8, the returned data is represented as a char
    /// array. If the returned format is 16, the returned data is
    /// represented as a short array [...]. If the returned format is 32,
    /// the returned data is represented as a long array". Xlib allocates
    /// that much (and one byte); `get_property_bytes` copies
    /// `item_bytes(format)` bytes for each item out of it. With four
    /// bytes for a format 16 item it reads as much again past the end of
    /// Xlib's buffer, and the format is whatever the selection's owner (or
    /// the source of a drag) chose.
    #[test]
    fn a_propertys_items_are_chars_shorts_and_longs() {
        assert_eq!(item_bytes(8), 1);
        assert_eq!(item_bytes(16), std::mem::size_of::<libc::c_short>(), "format 16 is an array of short");
        assert_eq!(item_bytes(32), std::mem::size_of::<libc::c_long>());
    }

    #[test]
    fn an_unknown_format_has_no_bytes() {
        // A property that is not there has format 0.
        assert_eq!(item_bytes(0), 0);
        assert_eq!(item_bytes(7), 0);
    }

    #[test]
    fn string_is_latin_1() {
        assert_eq!(latin1("caf\u{e9} \u{20ac}5 \u{4e2d}"), b"caf\xe9 ?5 ?");
    }

    /// An asker that stops taking pieces holds the text it was being sent
    /// until its piece's deadline, and no longer; the others go on.
    #[test]
    fn a_transfer_whose_asker_stopped_is_given_up() {
        use super::{Transfer, expired};
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let text: Arc<[u8]> = Arc::from(vec![b'x'; 1000]);
        let send =
            |requestor, deadline| Transfer { requestor, property: 1, kind: 2, bytes: text.clone(), sent: 0, deadline };
        let mut list =
            vec![send(10, now + Duration::from_secs(1)), send(11, now), send(12, now + Duration::from_secs(5))];
        assert_eq!(expired(&mut list, now - Duration::from_millis(1)), Vec::<super::Window>::new());
        assert_eq!(expired(&mut list, now), vec![11]);
        assert_eq!(expired(&mut list, now + Duration::from_secs(2)), vec![10]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].requestor, 12);
        drop(list);
        assert_eq!(Arc::strong_count(&text), 1, "the text is let go with the transfers");
    }
}
