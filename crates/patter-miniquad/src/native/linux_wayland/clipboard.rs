//! The clipboard: the seat's selection, through `wl_data_device`.
//!
//! Nothing here waits for another program without a limit, and nothing
//! here dispatches the display's events from inside a call of the
//! application's (upstream did both: a read of the clipboard was a
//! roundtrip, which ran every listener in the middle of the event the
//! application was handling, and then a read to the end of a pipe the
//! owner might never close).

use super::*;
use crate::{wl_request, wl_request_constructor};

use core::ffi::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The names text goes by on the clipboard, best first: Wayland programs
/// say "text/plain;charset=utf-8" (GTK, Qt) and "text/plain"; the others
/// are X11's, which programs that came from there offer and ask for
/// (upstream knew only "UTF8_STRING", and a Qt program saw no text).
pub(super) const TEXT_TYPES: [&str; 5] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING", "TEXT"];

/// A paste ends when the owner has sent nothing for this long,
pub(super) const PASTE_QUIET: Duration = Duration::from_millis(1000);
/// or has not finished after this long,
pub(super) const PASTE_LONGEST: Duration = Duration::from_millis(5000);
/// or has sent more than this: then nothing is pasted.
pub(super) const PASTE_MOST: usize = 32 << 20;
/// A program reading what was copied here is given up on when it has taken
/// nothing for this long.
pub(super) const SEND_QUIET: Duration = Duration::from_millis(10_000);
/// At most this many programs are written to at once; a request beyond
/// them gets nothing.
pub(super) const SENDERS_MOST: usize = 8;
/// An offer may name this many types, each this long: more is not kept.
const TYPES_MOST: usize = 64;
const TYPE_LONGEST: usize = 256;

/// What another program (or this one) offers: a `wl_data_offer` and the
/// types it has named.
pub(super) struct Offer {
    proxy: *mut wl_data_offer,
    types: Vec<String>,
}

/// The window's side of the selection.
pub(super) struct Selection {
    /// What was last copied here.
    content: Arc<str>,
    /// The source through which `content` is offered; null before the
    /// first copy and once another program's copy has replaced it.
    source: *mut wl_data_source,
    /// A type only this window's source offers: an offer that names it is
    /// the compositor showing the window its own selection.
    marker: String,
    /// An offer the compositor has announced and is still describing.
    incoming: Option<Offer>,
    /// What the clipboard holds, as last told (while the window has the
    /// keyboard).
    selection: Option<Offer>,
    /// Text was copied before the window had any input to claim the
    /// selection with: it is claimed when the keyboard first comes.
    unclaimed: bool,
}

impl Selection {
    pub(super) fn new() -> Self {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        Selection {
            content: Arc::from(""),
            source: std::ptr::null_mut(),
            marker: format!("application/x-miniquad-window-{}-{}", std::process::id(), since),
            incoming: None,
            selection: None,
            unclaimed: false,
        }
    }
}

static DATA_DEVICE_LISTENER: wl_data_device_listener = wl_data_device_listener {
    data_offer: data_device_handle_data_offer,
    enter: data_device_handle_enter,
    selection: data_device_handle_selection,
    ..wl_data_device_listener::dummy()
};
static DATA_OFFER_LISTENER: wl_data_offer_listener =
    wl_data_offer_listener { offer: data_offer_handle_offer, ..wl_data_offer_listener::dummy() };
static DATA_SOURCE_LISTENER: wl_data_source_listener = wl_data_source_listener {
    send: data_source_handle_send,
    cancelled: data_source_handle_cancelled,
    ..wl_data_source_listener::dummy()
};

// A new offer: its types follow, then what it is for (the selection, or a
// drag, which this window does not take).
unsafe extern "C" fn data_device_handle_data_offer(
    data: *mut c_void,
    _data_device: *mut wl_data_device,
    data_offer: *mut wl_data_offer,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if let Some(stale) = display.selection.incoming.take() {
        display.destroy_offer(stale);
    }
    if data_offer.is_null() {
        return;
    }
    (display.client.wl_proxy_add_listener)(data_offer as _, &DATA_OFFER_LISTENER as *const _ as _, data);
    display.selection.incoming = Some(Offer { proxy: data_offer, types: Vec::new() });
}

unsafe extern "C" fn data_offer_handle_offer(
    data: *mut c_void,
    data_offer: *mut wl_data_offer,
    mime_type: *const c_char,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if mime_type.is_null() {
        return;
    }
    let mime_type = core::ffi::CStr::from_ptr(mime_type).to_bytes();
    let selection = &mut display.selection;
    let offer = match (&mut selection.incoming, &mut selection.selection) {
        (Some(offer), _) if offer.proxy == data_offer => offer,
        (_, Some(offer)) if offer.proxy == data_offer => offer,
        _ => return,
    };
    if offer.types.len() < TYPES_MOST && mime_type.len() <= TYPE_LONGEST {
        if let Ok(mime_type) = std::str::from_utf8(mime_type) {
            offer.types.push(mime_type.to_string());
        }
    }
}

// The clipboard has new content (or none: a null offer). The offer before
// it is of no use any more and is destroyed (upstream kept every one).
unsafe extern "C" fn data_device_handle_selection(
    data: *mut c_void,
    _data_device: *mut wl_data_device,
    data_offer: *mut wl_data_offer,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    let mut incoming = display.selection.incoming.take();
    let mut old = display.selection.selection.take();
    let is = |offer: &Option<Offer>| offer.as_ref().is_some_and(|o| o.proxy == data_offer);
    let new = if data_offer.is_null() {
        None
    } else if is(&incoming) {
        incoming.take()
    } else if is(&old) {
        old.take()
    } else {
        // An offer that was not announced: one without known types.
        Some(Offer { proxy: data_offer, types: Vec::new() })
    };
    if let Some(unused) = incoming {
        display.destroy_offer(unused);
    }
    if let Some(unused) = old {
        display.destroy_offer(unused);
    }
    display.selection.selection = new;
}

// Something is dragged over the window. Nothing is done with a drop (on
// any system), so the offer is not accepted, and not kept.
unsafe extern "C" fn data_device_handle_enter(
    data: *mut c_void,
    _data_device: *mut wl_data_device,
    _serial: core::ffi::c_uint,
    _surface: *mut wl_surface,
    _x: wl_fixed_t,
    _y: wl_fixed_t,
    data_offer: *mut wl_data_offer,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    match display.selection.incoming.take() {
        Some(offer) if offer.proxy == data_offer => display.destroy_offer(offer),
        other => display.selection.incoming = other,
    }
}

// Some program (never this one: see `paste`) asks for what was copied here.
unsafe extern "C" fn data_source_handle_send(
    data: *mut c_void,
    data_source: *mut wl_data_source,
    mime_type: *const c_char,
    fd: c_int,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    // The descriptor is this function's to close, whatever happens.
    let fd = Fd(fd);
    if mime_type.is_null() || data_source != display.selection.source {
        return;
    }
    let mime_type = core::ffi::CStr::from_ptr(mime_type).to_bytes();
    if TEXT_TYPES.iter().any(|t| t.as_bytes() == mime_type) {
        send(fd, display.selection.content.clone());
    }
}

// What was copied here has been replaced by another program's copy.
unsafe extern "C" fn data_source_handle_cancelled(data: *mut c_void, data_source: *mut wl_data_source) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if data_source == display.selection.source {
        display.destroy_source();
    }
}

impl WaylandPayload {
    /// Asks the seat for its data device, once there is a seat and a data
    /// device manager (a compositor need not have either: then nothing is
    /// copied out of the window or pasted into it, and all else works).
    pub(super) unsafe fn init_data_device(&mut self) {
        if !self.data_device.is_null() || self.data_device_manager.is_null() || self.seat.is_null() {
            return;
        }
        self.data_device = wl_request_constructor!(
            self.client,
            self.data_device_manager,
            WL_DATA_DEVICE_MANAGER_GET_DATA_DEVICE,
            self.client.wl_data_device_interface,
            self.seat
        );
        if self.data_device.is_null() {
            return;
        }
        (self.client.wl_proxy_add_listener)(
            self.data_device as _,
            &DATA_DEVICE_LISTENER as *const _ as _,
            self as *mut _ as _,
        );
    }

    unsafe fn destroy_offer(&mut self, offer: Offer) {
        wl_request!(self.client, offer.proxy, WL_DATA_OFFER_DESTROY);
        (self.client.wl_proxy_destroy)(offer.proxy as _);
    }

    unsafe fn destroy_source(&mut self) {
        if !self.selection.source.is_null() {
            wl_request!(self.client, self.selection.source, WL_DATA_SOURCE_DESTROY);
            (self.client.wl_proxy_destroy)(self.selection.source as _);
            self.selection.source = std::ptr::null_mut();
        }
    }

    /// Whether the clipboard holds what this window copied: its source is
    /// alive and the compositor's offer names the source's own type.
    fn owns_selection(&self) -> bool {
        let s = &self.selection;
        !s.source.is_null() && s.selection.as_ref().is_some_and(|offer| offer.types.contains(&s.marker))
    }

    /// Copies `text`. The selection is claimed with the serial of the last
    /// input the window had: a compositor takes that from the window that
    /// has the keyboard, and may refuse it from one that has not (then the
    /// text is this window's only, and the clipboard keeps what it had). A
    /// window that has had no input yet has nothing to claim with, and
    /// claims when the keyboard first comes to it.
    pub(super) unsafe fn copy(&mut self, text: &str) {
        self.selection.content = Arc::from(text);
        if self.data_device.is_null() {
            return;
        }
        match self.last_serial {
            Some(serial) => self.claim_selection(serial),
            None => self.selection.unclaimed = true,
        }
    }

    /// The keyboard came (`wl_keyboard.enter`): a copy that waited for it
    /// is offered now.
    pub(super) unsafe fn claim_unclaimed(&mut self, serial: core::ffi::c_uint) {
        if self.selection.unclaimed && !self.data_device.is_null() {
            self.claim_selection(serial);
        }
    }

    unsafe fn claim_selection(&mut self, serial: core::ffi::c_uint) {
        self.selection.unclaimed = false;
        self.destroy_source();
        let source: *mut wl_data_source = wl_request_constructor!(
            self.client,
            self.data_device_manager,
            WL_DATA_DEVICE_MANAGER_CREATE_DATA_SOURCE,
            self.client.wl_data_source_interface
        );
        if source.is_null() {
            return;
        }
        (self.client.wl_proxy_add_listener)(source as _, &DATA_SOURCE_LISTENER as *const _ as _, self as *mut _ as _);
        for mime_type in TEXT_TYPES.iter().copied().chain(std::iter::once(self.selection.marker.as_str())) {
            // No NUL in any of them.
            if let Ok(mime_type) = std::ffi::CString::new(mime_type) {
                wl_request!(self.client, source, WL_DATA_SOURCE_OFFER, mime_type.as_ptr());
            }
        }
        wl_request!(self.client, self.data_device, WL_DATA_DEVICE_SET_SELECTION, source, serial);
        self.selection.source = source;
    }

    /// The clipboard's text, or `None` when it has none, its owner does
    /// not answer in time, or sends too much (`PASTE_QUIET`,
    /// `PASTE_LONGEST`, `PASTE_MOST`).
    pub(super) unsafe fn paste(&mut self) -> Option<String> {
        // What this window copied comes from its own memory: asking the
        // compositor would send the request back to this very thread,
        // which is here and not at its events (upstream waited for itself
        // once the text was longer than a pipe holds).
        if self.owns_selection() || (self.data_device.is_null() && !self.selection.content.is_empty()) {
            return Some(self.selection.content.to_string());
        }
        let offer = self.selection.selection.as_ref()?;
        let mime_type = TEXT_TYPES.iter().copied().find(|t| offer.types.iter().any(|has| has == t))?;
        let proxy = offer.proxy;
        let end = Instant::now() + PASTE_LONGEST;

        let mut fds: [c_int; 2] = [-1; 2];
        if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return None;
        }
        let (read, write) = (Fd(fds[0]), Fd(fds[1]));
        let c_type = std::ffi::CString::new(mime_type).ok()?;
        (self.client.wl_proxy_marshal)(proxy as _, WL_DATA_OFFER_RECEIVE, c_type.as_ptr(), write.0);
        // The owner gets its own copy of the descriptor; with this one
        // open the read below would never see the end.
        drop(write);
        if !self.flush_until(end) {
            return None;
        }
        let bytes = read_bounded(&read, end)?;
        match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            // X11's STRING is Latin-1.
            Err(e) if mime_type == "STRING" => Some(e.into_bytes().iter().map(|b| *b as char).collect()),
            Err(_) => None,
        }
    }

    /// Sends what has been asked of the compositor, waiting for room in
    /// the connection until `end` at most. False if it could not be sent.
    unsafe fn flush_until(&mut self, end: Instant) -> bool {
        loop {
            if (self.client.wl_display_flush)(self.display) >= 0 {
                return true;
            }
            if *libc::__errno_location() != libc::EAGAIN {
                return false;
            }
            let left = end.saturating_duration_since(Instant::now());
            let mut p =
                libc::pollfd { fd: (self.client.wl_display_get_fd)(self.display), events: libc::POLLOUT, revents: 0 };
            if left.is_zero() || libc::poll(&mut p, 1, left.as_millis() as c_int) <= 0 {
                return false;
            }
        }
    }
}

/// A descriptor that is closed when its owner is done with it, on every
/// path.
struct Fd(c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: the descriptor is this value's alone, and open.
        unsafe {
            libc::close(self.0);
        }
    }
}

/// Reads `fd` to its end. `None` if the writer is quiet for `PASTE_QUIET`,
/// is not done at `end`, or sends more than `PASTE_MOST`.
fn read_bounded(fd: &Fd, end: Instant) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let left = end.saturating_duration_since(Instant::now()).min(PASTE_QUIET);
        if left.is_zero() {
            return None;
        }
        let mut p = libc::pollfd { fd: fd.0, events: libc::POLLIN, revents: 0 };
        // SAFETY: one live pollfd; the read is into a live buffer of the
        // length given, from a descriptor that is open.
        let n = unsafe {
            match libc::poll(&mut p, 1, left.as_millis().max(1) as c_int) {
                0 => return None,
                n if n < 0 && *libc::__errno_location() == libc::EINTR => continue,
                n if n < 0 => return None,
                _ => libc::read(fd.0, buf.as_mut_ptr().cast(), buf.len()),
            }
        };
        match n {
            0 => return Some(bytes),
            n if n > 0 => {
                if bytes.len() + n as usize > PASTE_MOST {
                    return None;
                }
                bytes.extend_from_slice(&buf[..n as usize]);
            }
            // SAFETY: errno of the read just made, on this thread.
            _ if unsafe { *libc::__errno_location() } == libc::EINTR => {}
            _ => return None,
        }
    }
}

/// The threads writing to other programs now.
static SENDERS: AtomicUsize = AtomicUsize::new(0);

/// Writes `text` to `fd` (a program that pastes what was copied here) on a
/// thread of its own, which owns the descriptor and its copy of the text:
/// the reader may be slow, stopped, or never read, and the event thread
/// does not wait for it (upstream wrote on the event thread, once, and
/// ignored a write that was cut short).
fn send(fd: Fd, text: Arc<str>) {
    if SENDERS.fetch_add(1, Ordering::AcqRel) >= SENDERS_MOST {
        SENDERS.fetch_sub(1, Ordering::AcqRel);
        return;
    }
    let made = std::thread::Builder::new().name(String::from("clipboard")).spawn(move || {
        write_bounded(&fd, text.as_bytes());
        SENDERS.fetch_sub(1, Ordering::AcqRel);
    });
    if made.is_err() {
        // The closure was dropped, and the descriptor with it.
        SENDERS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Writes all of `bytes`, or gives up when the reader has taken nothing
/// for `SEND_QUIET` or is gone. Either way the caller closes `fd`: a
/// reader sees the end, and a text cut short is its to discard.
fn write_bounded(fd: &Fd, mut bytes: &[u8]) {
    // SAFETY: the descriptor is open and this thread's; the writes are
    // from a live slice of the length given.
    unsafe {
        // A write that would wait returns instead, and `poll` waits for it.
        let flags = libc::fcntl(fd.0, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd.0, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        while !bytes.is_empty() {
            let mut p = libc::pollfd { fd: fd.0, events: libc::POLLOUT, revents: 0 };
            match libc::poll(&mut p, 1, SEND_QUIET.as_millis() as c_int) {
                0 => return,
                n if n < 0 && *libc::__errno_location() == libc::EINTR => continue,
                n if n < 0 => return,
                _ => {}
            }
            let n = libc::write(fd.0, bytes.as_ptr().cast(), bytes.len());
            if n > 0 {
                bytes = &bytes[n as usize..];
            } else if n < 0 && !matches!(*libc::__errno_location(), libc::EAGAIN | libc::EINTR) {
                // The reader closed its end (EPIPE), or worse.
                return;
            }
        }
    }
}

/// The window whose clipboard `WaylandClipboard` is; null before there is
/// one and after its event loop has ended.
static WINDOW: AtomicPtr<WaylandPayload> = AtomicPtr::new(std::ptr::null_mut());

/// Forgets the window when the event loop ends, on every way out of `run`:
/// `window::clipboard_get` after that finds no clipboard, and not a
/// pointer into a stack frame that is gone.
pub(super) struct Detach;

impl Drop for Detach {
    fn drop(&mut self) {
        WINDOW.store(std::ptr::null_mut(), Ordering::Release);
    }
}

pub struct WaylandClipboard {}
// SAFETY: it holds nothing; the window it reaches through `WINDOW` and
// that window's proxies belong to the event thread, and so do the calls:
// an application reads and writes the clipboard from its event handlers
// (as on X11).
unsafe impl Send for WaylandClipboard {}
// SAFETY: as for `Send`.
unsafe impl Sync for WaylandClipboard {}

impl WaylandClipboard {
    pub(super) fn new(display: *mut WaylandPayload) -> Self {
        WINDOW.store(display, Ordering::Release);
        WaylandClipboard {}
    }
}

impl crate::native::Clipboard for WaylandClipboard {
    fn get(&mut self) -> Option<String> {
        let window = WINDOW.load(Ordering::Acquire);
        if window.is_null() {
            return None;
        }
        // SAFETY: the window's state lives until `Detach` clears the
        // pointer, and is used on the event thread only (see above).
        unsafe { (*window).paste() }
    }
    fn set(&mut self, data: &str) {
        let window = WINDOW.load(Ordering::Acquire);
        if window.is_null() {
            return;
        }
        // SAFETY: as in `get`.
        unsafe { (*window).copy(data) }
    }
}
