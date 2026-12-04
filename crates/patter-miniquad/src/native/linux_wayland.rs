#![allow(dead_code)]

mod libwayland_client;
mod libwayland_egl;
mod libxkbcommon;

mod clipboard;
mod decorations;
mod extensions;
mod keycodes;
mod shm;

use crate::{wl_request, wl_request_constructor};
use libwayland_client::*;
use libwayland_egl::*;
use libxkbcommon::*;

use crate::{
    event::{EventHandler, KeyCode, KeyMods, MouseButton},
    native::{
        NativeDisplayData, Request,
        compose::{Compose, Composed},
        egl,
    },
};

use core::time::Duration;
use std::collections::HashMap;
use std::time::Instant;

fn wl_fixed_to_double(f: i32) -> f32 {
    (f as f32) / 256.0
}

// The versions of the globals this backend was written for. Each is bound
// at the lesser of this and what the compositor announces: asking for more
// than it has ends the connection.
const WL_COMPOSITOR_WANTED: u32 = 3;
const WL_OUTPUT_WANTED: u32 = 3;
// The seat at 8: from 5 the pointer's events come in frames, with the
// wheel's notches (`axis_discrete`, which 8 replaces with
// `axis_value120`). Its 9 adds an event the window has no use for.
// Every event of these versions has its place in the listeners (the
// devices' listener structs are as long as wayland.xml's interfaces).
const WL_SEAT_WANTED: u32 = 8;
const WL_DATA_DEVICE_MANAGER_WANTED: u32 = 3;
// 2 for the toplevel's tiled states, which say that its size is the
// compositor's (`set_window_size`); 1 has no word for tiled.
const XDG_WM_BASE_WANTED: u32 = 2;

/// `wl_pointer.frame` and the wheel's notches came with version 5.
const POINTER_FRAMES_SINCE: u32 = 5;
/// What a wheel's notch is worth in `wl_pointer.axis`, where the
/// compositor does not count notches (a seat before version 5, and
/// smooth scrolling, a touchpad's): most compositors send 10, some 15.
const AXIS_PER_NOTCH: f32 = 10.0;
/// `wl_pointer.axis_value120`: 120 a notch.
const VALUE120_PER_NOTCH: f32 = 120.0;

/// `wl_surface.set_buffer_scale` and the devices' `release` came with
/// version 3 of their interfaces.
const SINCE_3: u32 = 3;

/// What a compositor may say of sizes and scales, at most: what it says
/// beyond is cut to this (the products are sizes of buffers).
const SCALE_MOST: i32 = 16;
const SIDE_MOST: i32 = 16384;

/// `wl_keyboard.keymap_format.xkb_v1`, and xkbcommon's
/// `XKB_KEYMAP_FORMAT_TEXT_V1`.
const KEYMAP_XKB_V1: u32 = 1;
/// A keyboard map longer than this is not read (they are some 60 KiB).
const KEYMAP_MOST: usize = 16 << 20;

/// How long the compositor may take to ask for the next frame before the
/// window is taken to be out of sight (another workspace, minimized): no
/// compositor that shows a window waits this long between its frames.
/// From then on a frame the application asks for is drawn without being
/// shown, this often at most, and shown once the compositor asks.
const FRAME_STALL: Duration = Duration::from_millis(100);

/// What a turn of the loop does about the window's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// Draw, and hand the frame to the compositor.
    Present,
    /// Draw, and keep the frame: the compositor has not asked for one,
    /// and the window is out of sight. The application's work in its
    /// drawing goes on (patter's: the title, the bell, the end of the
    /// session), and the frame is shown when the compositor asks.
    Unseen,
    /// Nothing.
    Not,
}

/// What to do about drawing, and how long the loop may wait for events
/// before it comes back to do it (`None`: until there are some).
/// `waits`: the loop waits for events (otherwise it draws every frame the
/// compositor asks for); `update`: the application asked for a frame;
/// `unseen`: a frame was drawn that has not been shown; `waited`: how long
/// the compositor has been asked for the next frame without answering
/// (`None`: it answered, or was never asked).
///
/// EGL is told not to wait for the compositor (its swap interval is 0) and
/// the window waits itself, here, where it goes on taking events: Mesa's
/// wait was in `eglSwapBuffers`, which a compositor that does not show the
/// window never ends, and the window then answered nothing, its close
/// button and the compositor's pings included, until it was shown again.
fn plan(waits: bool, update: bool, unseen: bool, waited: Option<Duration>) -> (Frame, Option<Duration>) {
    match waited {
        None if !waits || update || unseen => (Frame::Present, Some(Duration::ZERO)),
        None => (Frame::Not, None),
        Some(waited) if update && waited >= FRAME_STALL => (Frame::Unseen, Some(Duration::ZERO)),
        Some(waited) if update => (Frame::Not, Some(FRAME_STALL - waited)),
        Some(_) => (Frame::Not, None),
    }
}

/// A monitor, as the compositor announced it.
struct Output {
    proxy: *mut wl_output,
    /// The name of its global, by which the registry takes it away.
    name: u32,
    scale: i32,
}

/// A thing to pass around within *void pointer of wayland's event handler
struct WaylandPayload {
    client: LibWaylandClient,
    display: *mut wl_display,
    registry: *mut wl_registry,
    // this is libwayland-egl.so, a library with ~4 functions
    // not the libEGL.so(which will be loaded, but not here)
    egl: LibWaylandEgl,
    xkb: LibXkbCommon,
    compositor: *mut wl_compositor,
    subcompositor: *mut wl_subcompositor,
    xdg_toplevel: *mut extensions::xdg_shell::xdg_toplevel,
    xdg_wm_base: *mut extensions::xdg_shell::xdg_wm_base,
    surface: *mut wl_surface,
    viewporter: *mut extensions::viewporter::wp_viewporter,
    shm: *mut wl_shm,
    seat: *mut wl_seat,
    data_device_manager: *mut wl_data_device_manager,
    data_device: *mut wl_data_device,
    xkb_context: *mut xkb_context,
    xkb_state: *mut xkb_state,
    keymap: XkbKeymap,
    /// Compose sequences and dead keys; `None` where xkbcommon has none.
    compose: Option<Compose>,

    egl_window: *mut wl_egl_window,
    pointer_context: PointerContext,
    keyboard: *mut wl_keyboard,
    touch: *mut wl_touch,
    touch_positions: HashMap<core::ffi::c_int, (f32, f32)>,
    focused_window: *mut wl_surface,
    decoration_manager: *mut extensions::xdg_decoration::zxdg_decoration_manager_v1,
    decorations: decorations::Decorations,
    /// Who draws the decorations, once the compositor has said (it is
    /// asked to; `Some(false)` is its leaving them to the window).
    server_side_decorations: Option<bool>,

    /// The monitors there are, and those the window is on.
    outputs: Vec<Output>,
    entered: Vec<*mut wl_output>,
    /// Whether the window has been on a monitor yet.
    ever_entered: bool,
    high_dpi: bool,
    /// Whether the surface can be told a scale (`set_buffer_scale`).
    surface_scales: bool,
    /// The window's size as the compositor counts it, and how many of the
    /// buffer's pixels each of those units is. The application draws
    /// `size * scale` pixels.
    size: (i32, i32),
    scale: i32,
    /// The scale the surface was last told; the protocol starts at 1.
    buffer_scale_sent: i32,
    /// The compositor holds the window to the size it gave (maximized,
    /// fullscreen, tiled, resized by hand), as its last configure said.
    size_is_compositors: bool,

    /// Whether frames wait for the compositor to ask for them (`plan`):
    /// all but a swap interval of 0.
    paced: bool,
    /// The compositor's word that it wants the next frame, asked for with
    /// the last frame shown; null when it has come.
    frame_callback: *mut wl_callback,
    /// Since when the window has waited for that word, or since the last
    /// frame drawn unseen; `None` when a frame may be shown.
    frame_waited_since: Option<Instant>,
    /// A frame was drawn that has not been shown.
    unseen: bool,

    events: Vec<WaylandEvent>,
    /// The list `deliver` hands out of, kept for its memory.
    delivering: Vec<WaylandEvent>,
    keyboard_context: KeyboardContext,
    /// The serial of the last key, button or keyboard focus: what a
    /// compositor wants to see before it lets a window set the clipboard.
    last_serial: Option<core::ffi::c_uint>,
    selection: clipboard::Selection,
    update_requested: bool,
    /// An input method's text, where the compositor has text-input v3.
    text_input: TextInput,
}

/// The window's end of text-input v3: an input method (one the compositor
/// runs, for Chinese or Japanese, say) composes text and gives it to the
/// window with the keyboard. The window turns it on while it has the
/// keyboard, says it is a terminal, and says where the cursor is, for the
/// method's window of candidates.
struct TextInput {
    manager: *mut extensions::text_input::zwp_text_input_manager_v3,
    proxy: *mut extensions::text_input::zwp_text_input_v3,
    /// Turned on (`enable`): between the compositor's `enter` and `leave`.
    enabled: bool,
    /// The `commit` requests made: what a `done` names when it answers
    /// the last of them.
    commits: u32,
    /// Where the cursor is, in the window's pixels (`set_ime_area`).
    area: Option<(i32, i32, i32, i32)>,
    /// What the method sent before its `done`: applied together then.
    preedit: Option<String>,
    commit: Option<String>,
    /// The composition the application was last told of.
    shown: String,
}

impl TextInput {
    fn new() -> TextInput {
        TextInput {
            manager: std::ptr::null_mut(),
            proxy: std::ptr::null_mut(),
            enabled: false,
            commits: 0,
            area: None,
            preedit: None,
            commit: None,
            shown: String::new(),
        }
    }
}

impl WaylandPayload {
    /// The state of a window that is to be `width` by `height`, on the
    /// connection `wdisplay`. `None` if the registry cannot be asked for.
    /// The listeners are given this structure's address (`listen`): it
    /// must be where it stays before that is called.
    unsafe fn new(
        client: LibWaylandClient,
        egl: LibWaylandEgl,
        xkb: LibXkbCommon,
        wdisplay: *mut wl_display,
        (width, height): (i32, i32),
        high_dpi: bool,
    ) -> Option<WaylandPayload> {
        let registry: *mut wl_registry =
            wl_request_constructor!(client, wdisplay, WL_DISPLAY_GET_REGISTRY, client.wl_registry_interface);
        if registry.is_null() {
            return None;
        }
        let xkb_context = (xkb.xkb_context_new)(0);
        Some(WaylandPayload {
            client,
            display: wdisplay,
            registry,
            egl,
            xkb,
            compositor: std::ptr::null_mut(),
            subcompositor: std::ptr::null_mut(),
            xdg_toplevel: std::ptr::null_mut(),
            xdg_wm_base: std::ptr::null_mut(),
            surface: std::ptr::null_mut(),
            viewporter: std::ptr::null_mut(),
            shm: std::ptr::null_mut(),
            seat: std::ptr::null_mut(),
            data_device_manager: std::ptr::null_mut(),
            data_device: std::ptr::null_mut(),
            xkb_context,
            keymap: Default::default(),
            xkb_state: std::ptr::null_mut(),
            compose: Compose::new(),
            egl_window: std::ptr::null_mut(),
            keyboard: std::ptr::null_mut(),
            touch: std::ptr::null_mut(),
            touch_positions: HashMap::new(),
            focused_window: std::ptr::null_mut(),
            decoration_manager: std::ptr::null_mut(),
            decorations: decorations::Decorations::None,
            server_side_decorations: None,
            outputs: Vec::new(),
            entered: Vec::new(),
            ever_entered: false,
            high_dpi,
            surface_scales: false,
            size: (width.clamp(1, SIDE_MOST), height.clamp(1, SIDE_MOST)),
            scale: 1,
            buffer_scale_sent: 1,
            size_is_compositors: false,
            paced: true,
            frame_callback: std::ptr::null_mut(),
            frame_waited_since: None,
            unseen: false,
            events: Vec::new(),
            delivering: Vec::new(),
            pointer_context: PointerContext::new(),
            keyboard_context: KeyboardContext::new(),
            last_serial: None,
            selection: clipboard::Selection::new(),
            update_requested: true,
            text_input: TextInput::new(),
        })
    }

    /// Starts listening to the registry, and through it to everything.
    unsafe fn listen(&mut self) {
        (self.client.wl_proxy_add_listener)(
            self.registry as _,
            &REGISTRY_LISTENER as *const _ as _,
            self as *mut _ as _,
        );
    }

    /// Takes in what the compositor has: its globals, and what they say of
    /// themselves at once (the seat's devices, the monitors' scales). Each
    /// is a round trip, which ends when the compositor has answered
    /// everything asked before it (upstream read the connection twice and
    /// took what had happened to arrive). True if a window can be made
    /// here: the connection lives, and there are a compositor and an
    /// `xdg_wm_base`. All else may be missing.
    unsafe fn meet_compositor(&mut self) -> bool {
        for _ in 0..2 {
            if (self.client.wl_display_roundtrip)(self.display) < 0 {
                return false;
            }
        }
        self.init_data_device();
        self.init_pointer_context();
        !self.compositor.is_null() && !self.surface.is_null() && !self.xdg_wm_base.is_null()
    }

    /// Takes new events, waiting for them at most `wait` (`None`: until
    /// there are some). False when the connection to the compositor is
    /// over (it says why on standard error): there is no window any more.
    // needs to combine both the Wayland events and the key repeat events
    // the implementation is translated from glfw
    unsafe fn poll_new_event(&mut self, wait: Option<Duration>) -> bool {
        // The third descriptor is the wake pipe (`wake.rs`): a wait ends
        // when another thread asks for an update or hands in a request.
        let (wake, forever) = super::wake::pollfd();
        let mut fds = [
            libc::pollfd { fd: (self.client.wl_display_get_fd)(self.display), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: self.keyboard_context.timerfd, events: libc::POLLIN, revents: 0 },
            wake,
        ];
        while (self.client.wl_display_prepare_read)(self.display) != 0 {
            // Events that are there already (EGL reads the connection
            // too, while it waits for a frame). A display that has failed
            // dispatches none of them, for ever.
            if (self.client.wl_display_dispatch_pending)(self.display) < 0 {
                return self.alive();
            }
        }
        // What the listeners asked of the compositor (an answer to its
        // ping among them) goes out before the wait, not after it.
        (self.client.wl_display_flush)(self.display);
        // Events those dispatches queued are handled before any wait.
        let timeout = match wait {
            _ if !self.events.is_empty() => 0,
            None => forever,
            // Rounded up: a wait cut short comes back for nothing.
            Some(wait) => wait.as_micros().div_ceil(1000).min(core::ffi::c_int::MAX as u128) as core::ffi::c_int,
        };
        if libc::poll(fds.as_mut_ptr(), 3, timeout) > 0 {
            // if the Wayland display has events available (or is gone:
            // the read says so)
            if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                (self.client.wl_display_read_events)(self.display);
                (self.client.wl_display_dispatch_pending)(self.display);
            } else {
                (self.client.wl_display_cancel_read)(self.display);
            }
            // if key repeat takes place
            if fds[1].revents & libc::POLLIN != 0 {
                self.repeat_keys();
            }
        } else {
            (self.client.wl_display_cancel_read)(self.display);
        }
        self.alive()
    }

    /// The repeats the timer has counted since they were last taken.
    unsafe fn repeat_keys(&mut self) {
        // The timer does not block: the events just dispatched may have
        // stopped or restarted it (the key's release, another key), which
        // clears its count, and a read that waited for the next expiry
        // then never returned (upstream's did).
        let mut ticks: u64 = 0;
        let size = core::mem::size_of::<u64>();
        if libc::read(self.keyboard_context.timerfd, &mut ticks as *mut u64 as *mut _, size) != size as isize {
            return;
        }
        if let Some(key) = self.keyboard_context.repeated_key {
            for _ in 0..ticks {
                self.key_events(key, true);
            }
        }
    }

    /// Whether the connection lives. A compositor that has gone, or has
    /// ended the connection over an error, is said on standard error; the
    /// caller ends its loop (upstream panicked).
    unsafe fn alive(&mut self) -> bool {
        let errno = (self.client.wl_display_get_error)(self.display);
        if errno == 0 {
            return true;
        }
        if errno == libc::EPROTO {
            let mut interface: *const wl_interface = std::ptr::null();
            let mut id = 0;
            let code = (self.client.wl_display_get_protocol_error)(self.display, &mut interface, &mut id);
            let name = if interface.is_null() || (*interface).name.is_null() {
                std::borrow::Cow::Borrowed("an object")
            } else {
                core::ffi::CStr::from_ptr((*interface).name).to_string_lossy()
            };
            eprintln!("Wayland: protocol error {} at {}#{}: the connection is over", code, name, id);
        } else {
            let why = std::io::Error::from_raw_os_error(errno);
            eprintln!("Wayland: the connection to the compositor is over ({})", why);
        }
        false
    }

    /// The cursor's shapes by name, where the compositor has them and the
    /// seat has a pointer; called whenever either may have come.
    unsafe fn init_pointer_context(&mut self) {
        let p = &mut self.pointer_context;
        if p.cursor_shape_manager.is_null() || p.pointer.is_null() || !p.cursor_shape_device.is_null() {
            return;
        }
        p.cursor_shape_device = wl_request_constructor!(
            self.client,
            p.cursor_shape_manager,
            extensions::cursor::CURSOR_SHAPE_MANAGER_GET_POINTER,
            &extensions::cursor::wp_cursor_shape_device_v1_interface,
            p.pointer
        );
    }

    /// The text input of the window's seat, once both the seat and the
    /// compositor's text-input manager are there.
    unsafe fn init_text_input(&mut self) {
        let t = &mut self.text_input;
        if t.manager.is_null() || self.seat.is_null() || !t.proxy.is_null() {
            return;
        }
        t.proxy = wl_request_constructor!(
            self.client,
            t.manager,
            extensions::text_input::zwp_text_input_manager_v3::get_text_input,
            &extensions::text_input::zwp_text_input_v3_interface,
            self.seat
        );
        if !t.proxy.is_null() {
            (self.client.wl_proxy_add_listener)(
                t.proxy as _,
                &TEXT_INPUT_LISTENER as *const _ as _,
                self as *mut WaylandPayload as _,
            );
        }
    }

    /// Sends the text input's state (what `commit` makes current): on,
    /// with where the cursor is, or off.
    unsafe fn commit_text_input(&mut self) {
        use extensions::text_input::*;
        let t = &mut self.text_input;
        if t.proxy.is_null() {
            return;
        }
        if t.enabled
            && let Some((x, y, w, h)) = t.area
        {
            // The window's pixels, in the surface's units.
            let s = self.scale.max(1);
            wl_request!(self.client, t.proxy, zwp_text_input_v3::set_cursor_rectangle, x / s, y / s, w / s, h / s);
        }
        wl_request!(self.client, t.proxy, zwp_text_input_v3::commit);
        t.commits = t.commits.wrapping_add(1);
    }

    /// Where the cursor is, in the window's pixels; the input method is
    /// told at once while the window has it.
    unsafe fn set_ime_area(&mut self, area: (i32, i32, i32, i32)) {
        if self.text_input.area != Some(area) {
            self.text_input.area = Some(area);
            if self.text_input.enabled {
                self.commit_text_input();
            }
        }
    }

    /// The composition is now `preedit`: the application is told if it
    /// changed.
    fn show_preedit(&mut self, preedit: String) {
        if preedit != self.text_input.shown {
            self.text_input.shown = preedit.clone();
            self.events.push(WaylandEvent::Preedit(preedit));
        }
    }

    unsafe fn set_fullscreen(&mut self, full: bool) {
        if full {
            wl_request!(
                self.client,
                self.xdg_toplevel,
                extensions::xdg_shell::xdg_toplevel::set_fullscreen,
                std::ptr::null_mut::<wl_output>()
            );
        } else {
            wl_request!(self.client, self.xdg_toplevel, extensions::xdg_shell::xdg_toplevel::unset_fullscreen);
        }
    }

    /// Gives up a device the seat no longer has (`release`, where the
    /// seat's version has it).
    unsafe fn release_device(&mut self, proxy: *mut wl_proxy, release: u32) {
        if (self.client.wl_proxy_get_version)(proxy) >= SINCE_3 {
            (self.client.wl_proxy_marshal)(proxy, release);
        }
        (self.client.wl_proxy_destroy)(proxy);
    }

    /// The seat says what devices it has, at the start and again whenever
    /// that changes, each time with all of them. The window has one object
    /// for each kind: one that is there is kept, and one the seat has lost
    /// is released. (Upstream made new ones every time and kept the old:
    /// a compositor sends input to every such object, so after a device
    /// was plugged in every key came twice.)
    unsafe fn set_capabilities(&mut self, caps: wl_seat_capability) {
        let data = self as *mut WaylandPayload as *mut std::ffi::c_void;

        let has = caps & wl_seat_capability_WL_SEAT_CAPABILITY_POINTER != 0;
        if has && self.pointer_context.pointer.is_null() {
            let pointer: *mut wl_pointer =
                wl_request_constructor!(self.client, self.seat, WL_SEAT_GET_POINTER, self.client.wl_pointer_interface);
            if !pointer.is_null() {
                (self.client.wl_proxy_add_listener)(pointer as _, &POINTER_LISTENER as *const _ as _, data);
                self.pointer_context.pointer = pointer;
                self.pointer_context.frames = (self.client.wl_proxy_get_version)(pointer as _) >= POINTER_FRAMES_SINCE;
                self.pointer_context.axes = Default::default();
                self.init_pointer_context();
            }
        } else if !has && !self.pointer_context.pointer.is_null() {
            let shape = std::mem::replace(&mut self.pointer_context.cursor_shape_device, std::ptr::null_mut());
            if !shape.is_null() {
                wl_request!(self.client, shape, extensions::cursor::CURSOR_SHAPE_DEVICE_DESTROY);
                (self.client.wl_proxy_destroy)(shape as _);
            }
            let pointer = std::mem::replace(&mut self.pointer_context.pointer, std::ptr::null_mut());
            self.release_device(pointer as _, WL_POINTER_RELEASE);
            self.pointer_context.enter_serial = None;
        }

        let has = caps & wl_seat_capability_WL_SEAT_CAPABILITY_KEYBOARD != 0;
        if has && self.keyboard.is_null() {
            let keyboard: *mut wl_keyboard = wl_request_constructor!(
                self.client,
                self.seat,
                WL_SEAT_GET_KEYBOARD,
                self.client.wl_keyboard_interface
            );
            if !keyboard.is_null() {
                (self.client.wl_proxy_add_listener)(keyboard as _, &KEYBOARD_LISTENER as *const _ as _, data);
                self.keyboard = keyboard;
            }
        } else if !has && !self.keyboard.is_null() {
            let keyboard = std::mem::replace(&mut self.keyboard, std::ptr::null_mut());
            self.release_device(keyboard as _, WL_KEYBOARD_RELEASE);
            self.keyboard_leaves();
        }

        let has = caps & wl_seat_capability_WL_SEAT_CAPABILITY_TOUCH != 0;
        if has && self.touch.is_null() {
            let touch: *mut wl_touch =
                wl_request_constructor!(self.client, self.seat, WL_SEAT_GET_TOUCH, self.client.wl_touch_interface);
            if !touch.is_null() {
                (self.client.wl_proxy_add_listener)(touch as _, &TOUCH_LISTENER as *const _ as _, data);
                self.touch = touch;
            }
        } else if !has && !self.touch.is_null() {
            let touch = std::mem::replace(&mut self.touch, std::ptr::null_mut());
            self.release_device(touch as _, WL_TOUCH_RELEASE);
            self.cancel_touches();
        }
    }

    fn cancel_touches(&mut self) {
        for (id, (x, y)) in self.touch_positions.drain() {
            self.events.push(WaylandEvent::Touch(crate::TouchPhase::Cancelled, id as _, x, y));
        }
    }

    /// The keyboard is no longer the window's (it left, or the seat has
    /// none now): no key is held as far as the window knows.
    unsafe fn keyboard_leaves(&mut self) {
        if !self.xkb_state.is_null() {
            // Clear modifiers
            (self.xkb.xkb_state_update_mask)(self.xkb_state, 0, 0, 0, 0, 0, 0);
        }
        // The key's release goes to whoever has the keyboard now: without
        // this the timer ran on at the repeat rate, for nothing.
        self.keyboard_context.stop_repeat();
        if let Some(compose) = self.compose.as_mut() {
            compose.reset();
        }
        if self.keyboard_context.enter_serial.take().is_some() {
            self.events.push(WaylandEvent::Focus(false));
        }
    }

    fn has_keymap(&self) -> bool {
        !self.keymap.xkb_keymap.is_null() && !self.xkb_state.is_null()
    }

    unsafe fn drop_keymap(&mut self) {
        (self.xkb.xkb_state_unref)(self.xkb_state);
        (self.xkb.xkb_keymap_unref)(self.keymap.xkb_keymap);
        self.xkb_state = std::ptr::null_mut();
        self.keymap = Default::default();
    }

    /// The compositor's keyboard map: `size` bytes of text in `fd`. One
    /// that cannot be used (too long for its file, or text this xkbcommon
    /// does not compile: the compositor's may be newer) leaves the map
    /// there was, so keys type what they typed; with no map at all, and
    /// where the compositor says there is none, keys are told without a
    /// name and type nothing. (Upstream asserted, and handed xkbcommon a
    /// null map.) The caller closes `fd`.
    unsafe fn take_keymap(&mut self, format: u32, fd: core::ffi::c_int, size: usize) {
        if format != KEYMAP_XKB_V1 {
            self.drop_keymap();
            return;
        }
        let mut stat: libc::stat = std::mem::zeroed();
        if size == 0
            || size > KEYMAP_MOST
            || self.xkb_context.is_null()
            || libc::fstat(fd, &mut stat) != 0
            || (stat.st_size as u64) < size as u64
        {
            eprintln!("Wayland: the compositor's keyboard map cannot be read");
            return;
        }
        let text = libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ, libc::MAP_PRIVATE, fd, 0);
        if text == libc::MAP_FAILED {
            eprintln!("Wayland: the compositor's keyboard map cannot be read");
            return;
        }
        let keymap =
            (self.xkb.xkb_keymap_new_from_buffer)(self.xkb_context, text as *const _, size, KEYMAP_XKB_V1 as _, 0);
        libc::munmap(text, size);
        let state = if keymap.is_null() { std::ptr::null_mut() } else { (self.xkb.xkb_state_new)(keymap) };
        if state.is_null() {
            (self.xkb.xkb_keymap_unref)(keymap);
            eprintln!("Wayland: the compositor's keyboard map is not one xkbcommon understands");
            return;
        }
        self.drop_keymap();
        self.keymap.xkb_keymap = keymap;
        self.keymap.cache_mod_indices(&mut self.xkb);
        self.xkb_state = state;
    }

    /// A key is down (`repeat`: again, by the timer): the key, then what
    /// it types, which with a dead key or the compose key before it is
    /// nothing yet, or the composed character in the key's place.
    unsafe fn key_events(&mut self, key: core::ffi::c_uint, repeat: bool) {
        if !self.has_keymap() {
            self.events.push(WaylandEvent::KeyDown(KeyCode::Unknown, KeyMods::default(), repeat));
            return;
        }
        let keymods = self.keymap.get_keymods(&mut self.xkb, self.xkb_state);

        // https://wayland-book.com/seat/keyboard.html
        // To translate this to an XKB scancode, you must add 8 to the evdev scancode.
        // The keycodes in Miniquad are obtained without modifiers
        let keysym = self.xkb.keymap_key_get_sym_without_mod(self.keymap.xkb_keymap, key + 8);
        let keycode = keycodes::translate_keysym(keysym);

        // To obtain the underlying character, we do need to provide the modifiers
        let keysym = (self.xkb.xkb_state_key_get_one_sym)(self.xkb_state, key + 8);
        // (and to say what a keypad key does now: Num Lock)
        let keycode = super::keypad_now(keycode, keysym);
        self.events.push(WaylandEvent::KeyDown(keycode, keymods, repeat));

        let composed = match self.compose.as_mut() {
            Some(compose) if keysym != 0 => compose.feed(keysym),
            _ => Composed::NotComposing,
        };
        match composed {
            Composed::NotComposing => {
                let chr = (self.xkb.xkb_keysym_to_utf32)(keysym);
                if chr > 0
                    && let Some(chr) = char::from_u32(chr)
                {
                    self.events.push(WaylandEvent::Char(chr, keymods, repeat));
                }
            }
            Composed::Text(text) => {
                for chr in text.chars() {
                    self.events.push(WaylandEvent::Char(chr, keymods, repeat));
                }
            }
            Composed::Composing | Composed::Cancelled => {}
        }
    }

    /// The scale the window should be drawn at: the greatest of the
    /// monitors it is on. Before it has been on any, the greatest there
    /// is (with one monitor that is the right one from the first frame);
    /// while it is on none, the one it has.
    fn wanted_scale(&self) -> i32 {
        if !self.high_dpi || !self.surface_scales {
            return 1;
        }
        let scale_of = |proxy: &*mut wl_output| self.outputs.iter().find(|o| o.proxy == *proxy).map(|o| o.scale);
        match self.entered.iter().filter_map(scale_of).max() {
            Some(scale) => scale,
            None if self.ever_entered => self.scale,
            None => self.outputs.iter().map(|o| o.scale).max().unwrap_or(1),
        }
    }

    /// A monitor came, went or changed, or the window moved between them.
    unsafe fn rescale(&mut self) {
        let scale = self.wanted_scale();
        if scale != self.scale {
            let (width, height) = self.size;
            self.resize(width, height, scale);
        }
    }

    /// The window is `width` by `height` (as the compositor counts) at
    /// `scale` from now on: the one place that says so, to the
    /// application (`window::screen_size`, `dpi_scale`, a resize event)
    /// and to EGL. The surface hears of a new scale with the first buffer
    /// drawn for it (`before_swap`).
    unsafe fn resize(&mut self, width: i32, height: i32, scale: i32) {
        let (width, height) = (width.clamp(1, SIDE_MOST), height.clamp(1, SIDE_MOST));
        let scale = scale.clamp(1, SCALE_MOST);
        self.size = (width, height);
        self.scale = scale;
        // screen_width / screen_height are the actual numbers of pixels
        let (screen_width, screen_height) = (width * scale, height * scale);
        {
            let mut d = crate::native_display().lock().unwrap();
            d.screen_width = screen_width;
            d.screen_height = screen_height;
            d.dpi_scale = scale as f32;
        }

        let mut window_width = screen_width;
        let mut window_height = screen_height;
        if let decorations::Decorations::Fallback(fallback) = &self.decorations {
            window_width -= decorations::FALLBACK_WIDTH * 2 * scale;
            window_height -= (decorations::FALLBACK_BAR_HEIGHT + decorations::FALLBACK_WIDTH) * scale;
            fallback.resize(&mut self.client, width, height);
        }
        if !self.egl_window.is_null() {
            (self.egl.wl_egl_window_resize)(self.egl_window, window_width.max(1), window_height.max(1), 0, 0);
        }
        // The compositor can send multiple resizing configure during a single frame, and we
        // probably don't want to fire the resize event for every one of them
        // So if we still have a Resize event in the queue, instead of pushing a new one, we batch
        // them by modifying the dimension
        if let Some(WaylandEvent::Resize(width, height)) = self.events.last_mut() {
            *width = screen_width as _;
            *height = screen_height as _;
        } else {
            self.events.push(WaylandEvent::Resize(screen_width as _, screen_height as _));
        }
    }

    /// The application asks for the window to be `width` by `height` of
    /// the pixels it draws (`window::screen_size`'s, which on X11 are the
    /// window's own: patter asks in those). The compositor counts in those
    /// divided by the scale, rounded up so that the buffer is a whole
    /// number of its units. Taken as a configure's size is (`resize`)
    /// where the window's size is its own to choose; ignored while the
    /// compositor holds the window to the size it gave (maximized,
    /// fullscreen, tiled, resized by hand: `size_is_compositors`), whose
    /// size stands. libdecor is told too: it draws the frame around the
    /// size, and tells the compositor the window's geometry. (Upstream
    /// ignored the request on Wayland.)
    unsafe fn set_window_size(&mut self, width: u32, height: u32) {
        if self.size_is_compositors {
            return;
        }
        let scale = self.scale.clamp(1, SCALE_MOST) as u32;
        let units = |pixels: u32| pixels.div_ceil(scale).clamp(1, SIDE_MOST as u32) as i32;
        let (width, height) = (units(width), units(height));
        if (width, height) == self.size {
            return;
        }
        if let decorations::Decorations::LibDecor { libdecor, frame, .. } = &self.decorations {
            let state = (libdecor.libdecor_state_new)(width, height);
            if !state.is_null() {
                // No configuration: a commit of the window's own, which
                // acknowledges nothing.
                (libdecor.libdecor_frame_commit)(*frame, state, std::ptr::null_mut());
                (libdecor.libdecor_state_free)(state);
            }
        }
        self.resize(width, height, self.scale);
    }

    /// Between the application's drawing and the swap that hands the
    /// buffer to the compositor: a scale the surface has not been told
    /// yet is told now, so that it takes effect together with the first
    /// buffer drawn for it. Told earlier it would go with a commit that
    /// still carries the old buffer, and a buffer whose size is no
    /// multiple of the surface's scale is a protocol error that ends the
    /// connection (`wl_surface.error.invalid_size`).
    ///
    /// And the compositor is asked to say when it wants the next frame
    /// (`plan`); the swap's commit carries the request.
    unsafe fn before_swap(&mut self) {
        if self.surface_scales && self.buffer_scale_sent != self.scale {
            wl_request!(self.client, self.surface, WL_SURFACE_SET_BUFFER_SCALE, self.scale);
            self.buffer_scale_sent = self.scale;
        }
        if self.paced && self.frame_callback.is_null() {
            let callback: *mut wl_callback =
                wl_request_constructor!(self.client, self.surface, WL_SURFACE_FRAME, self.client.wl_callback_interface);
            if !callback.is_null() {
                (self.client.wl_proxy_add_listener)(
                    callback as _,
                    &FRAME_LISTENER as *const _ as _,
                    self as *mut _ as _,
                );
                self.frame_callback = callback;
                self.frame_waited_since = Some(Instant::now());
            }
        }
    }

    /// What this turn does about drawing, and how long it may wait first.
    fn plan(&self, waits: bool) -> (Frame, Option<Duration>) {
        let waited = self.frame_waited_since.map(|since| since.elapsed());
        plan(waits, self.update_requested, self.unseen, waited)
    }

    /// Tells the application what has happened. The list is taken first:
    /// a handler may come back into the backend, and anything that
    /// dispatches the display's events from there pushes into the list
    /// (upstream iterated it in place, and such events were told twice,
    /// lost, or read from memory the list had left). What is pushed while
    /// this runs is told in the next turn.
    unsafe fn deliver(&mut self, event_handler: &mut dyn EventHandler, focus: &mut super::Focus) {
        let mut events = std::mem::replace(&mut self.events, std::mem::take(&mut self.delivering));
        for event in events.drain(..) {
            match event {
                WaylandEvent::KeyDown(keycode, keymods, repeat) => {
                    event_handler.key_down_event(keycode, keymods, repeat)
                }
                WaylandEvent::KeyUp(keycode, keymods) => event_handler.key_up_event(keycode, keymods),
                WaylandEvent::Char(chr, keymods, repeat) => event_handler.char_event(chr, keymods, repeat),
                WaylandEvent::PointerMotion(x, y) => {
                    event_handler.mouse_motion_event(x, y);
                }
                WaylandEvent::PointerButton(button, state, x, y) => {
                    if state {
                        event_handler.mouse_button_down_event(button, x, y);
                    } else {
                        event_handler.mouse_button_up_event(button, x, y);
                    }
                }
                WaylandEvent::PointerAxis(x, y) => event_handler.mouse_wheel_event(x, y),
                WaylandEvent::Touch(phase, id, x, y) => event_handler.touch_event(phase, id, x, y),
                WaylandEvent::Resize(width, height) => event_handler.resize_event(width, height),
                WaylandEvent::Focus(now) => {
                    if let Some(focused) = focus.set(now) {
                        event_handler.window_focus_event(focused);
                    }
                }
                WaylandEvent::Close => {
                    crate::native_display().lock().unwrap().quit_requested = true;
                }
                WaylandEvent::Preedit(text) => event_handler.ime_preedit_event(&text),
                WaylandEvent::Commit(text) => event_handler.ime_commit_event(&text),
            }
        }
        self.delivering = events;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RepeatInfo {
    Repeat { delay: Duration, gap: Duration },
    NoRepeat,
}

impl Default for RepeatInfo {
    // default value copied from winit
    fn default() -> Self {
        Self::Repeat { delay: Duration::from_millis(200), gap: Duration::from_millis(40) }
    }
}

// key repeat in Wayland needs to be handled by the client
// `KeyboardContext` is mostly for tracking the currently repeated key
// Note that apparently `timerfd` is not unix compliant and only available on linux
struct KeyboardContext {
    enter_serial: Option<core::ffi::c_uint>,
    repeat_info: RepeatInfo,
    /// This is the actual key being sent by Wayland, not `keysym` or Miniquad `Keycode`
    repeated_key: Option<core::ffi::c_uint>,
    timerfd: core::ffi::c_int,
}

fn new_itimerspec() -> libc::itimerspec {
    libc::itimerspec {
        it_interval: libc::timespec { tv_sec: 0, tv_nsec: 0 },
        it_value: libc::timespec { tv_sec: 0, tv_nsec: 0 },
    }
}

impl KeyboardContext {
    fn new() -> Self {
        Self {
            enter_serial: None,
            repeat_info: Default::default(),
            repeated_key: None,
            // SAFETY: no pointers. Not blocking: see `repeat_keys`. A
            // descriptor that could not be made is -1, which `poll` and
            // the timer calls pass over: keys then do not repeat.
            timerfd: unsafe { libc::timerfd_create(libc::CLOCK_MONOTONIC, libc::TFD_CLOEXEC | libc::TFD_NONBLOCK) },
        }
    }
    fn track_key_down(&mut self, key: core::ffi::c_uint) {
        let mut timer = new_itimerspec();
        match self.repeat_info {
            RepeatInfo::Repeat { delay, gap } => {
                self.repeated_key = Some(key);
                // A timer whose first expiry is "after 0" is one that is
                // off: with no delay the first repeat comes a gap later.
                let first = if delay.is_zero() { gap } else { delay };
                timer.it_interval.tv_sec = gap.as_secs() as _;
                timer.it_interval.tv_nsec = gap.subsec_nanos() as _;
                timer.it_value.tv_sec = first.as_secs() as _;
                timer.it_value.tv_nsec = first.subsec_nanos() as _;
            }
            RepeatInfo::NoRepeat => self.repeated_key = None,
        }
        // SAFETY: the context's own descriptor and a live itimerspec.
        unsafe {
            libc::timerfd_settime(self.timerfd, 0, &timer, core::ptr::null_mut());
        }
    }
    fn track_key_up(&mut self, key: core::ffi::c_uint) {
        if self.repeated_key == Some(key) {
            self.stop_repeat();
        }
    }
    /// No key repeats, and the timer is off.
    fn stop_repeat(&mut self) {
        self.repeated_key = None;
        // SAFETY: the context's own descriptor and a live itimerspec.
        unsafe {
            libc::timerfd_settime(self.timerfd, 0, &new_itimerspec(), core::ptr::null_mut());
        }
    }
}

struct PointerContext {
    pointer: *mut wl_pointer,
    enter_serial: Option<core::ffi::c_uint>,
    position: (f32, f32),
    /// Wayland does not remember what cursor icon a window has; if the cursor leaves and comes
    /// back, it will not be reset to what icon it had unless we keep track of it.
    cursor_icon: Option<crate::CursorIcon>,
    /// Wayland requires that only the window with focus can set the cursor. So if we don't have
    /// the focus yet, we queue the cursor icon and apply it once we regain focus.
    queued_cursor_icon: Option<Option<crate::CursorIcon>>,
    cursor_shape_manager: *mut extensions::cursor::wp_cursor_shape_manager_v1,
    cursor_shape_device: *mut extensions::cursor::wp_cursor_shape_device_v1,
    /// The pointer's events come in frames (version 5 on): the wheel's
    /// motion is told at the end of each, in the notches it says.
    frames: bool,
    /// The wheel's motion in the frame so far: vertical, horizontal.
    axes: [Axis; 2],
}

/// What a frame of the pointer's events says of the wheel on one axis.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Axis {
    /// `wl_pointer.axis`: in the compositor's units, about 10 or 15 a
    /// notch, or a touchpad's smooth motion.
    value: Option<f32>,
    /// `wl_pointer.axis_discrete` (versions 5 to 7): notches.
    discrete: Option<i32>,
    /// `wl_pointer.axis_value120` (version 8 on): 120 a notch.
    value120: Option<i32>,
}

impl Axis {
    /// The motion in notches: as the compositor counted them where it did
    /// (a wheel's), else the value at `AXIS_PER_NOTCH` (smooth scrolling).
    fn notches(&self) -> Option<f32> {
        match (self.value120, self.discrete, self.value) {
            (Some(value120), _, _) => Some(value120 as f32 / VALUE120_PER_NOTCH),
            (None, Some(discrete), _) => Some(discrete as f32),
            (None, None, Some(value)) => Some(value / AXIS_PER_NOTCH),
            (None, None, None) => None,
        }
    }
}

/// The wheel event for a frame's axes, (dx, dy) in notches, if the wheel
/// moved. Wayland's vertical axis grows downwards, the application's up.
fn wheel([vertical, horizontal]: [Axis; 2]) -> Option<(f32, f32)> {
    match (horizontal.notches(), vertical.notches()) {
        (None, None) => None,
        (dx, dy) => Some((dx.unwrap_or(0.0), dy.map_or(0.0, |dy| -dy))),
    }
}

impl PointerContext {
    fn new() -> Self {
        Self {
            pointer: std::ptr::null_mut(),
            enter_serial: None,
            position: (0., 0.),
            cursor_icon: Some(crate::CursorIcon::Default),
            queued_cursor_icon: None,
            cursor_shape_manager: std::ptr::null_mut(),
            cursor_shape_device: std::ptr::null_mut(),
            frames: false,
            axes: [Axis::default(); 2],
        }
    }

    /// The axis `axis` of the frame so far (`wl_pointer.axis`'s enum),
    /// `None` for one this window does not know.
    fn axis(&mut self, axis: wl_pointer_axis) -> Option<&mut Axis> {
        self.axes.get_mut(axis as usize)
    }
    unsafe fn set_cursor_with_serial(
        &mut self,
        client: &mut LibWaylandClient,
        icon: Option<crate::CursorIcon>,
        serial: core::ffi::c_uint,
    ) {
        self.cursor_icon = icon;
        if self.pointer.is_null() {
            return;
        }
        if let Some(icon) = icon {
            if !self.cursor_shape_device.is_null() {
                wl_request!(
                    client,
                    self.cursor_shape_device,
                    extensions::cursor::CURSOR_SHAPE_DEVICE_SET_SHAPE,
                    serial,
                    extensions::cursor::translate_cursor(icon)
                );
            }
        } else {
            wl_request!(client, self.pointer, WL_POINTER_SET_CURSOR, serial, std::ptr::null_mut::<wl_surface>(), 0, 0);
        }
    }
    fn handle_enter(&mut self, client: &mut LibWaylandClient, serial: core::ffi::c_uint) {
        self.enter_serial = Some(serial);
        let change = self.queued_cursor_icon.take().unwrap_or(self.cursor_icon);
        // SAFETY: the pointer, where there is one, and its shape device
        // are live proxies of `client`'s display.
        unsafe {
            self.set_cursor_with_serial(client, change, serial);
        }
    }
    /// Change the cursor to the given icon (or hide it if `None` is passed)
    /// If the window currently does not have focus, the change will be queued and applied once the
    /// window regains focus
    fn set_cursor(&mut self, client: &mut LibWaylandClient, icon: Option<crate::CursorIcon>) {
        if let Some(serial) = self.enter_serial {
            // SAFETY: as in `handle_enter`.
            unsafe {
                self.set_cursor_with_serial(client, icon, serial);
            }
        } else {
            self.queued_cursor_icon = Some(icon);
        }
    }
}

// The listeners: what is not named is libwayland's to drop (`dummy`).
static REGISTRY_LISTENER: wl_registry_listener =
    wl_registry_listener { global: registry_add_object, global_remove: registry_remove_object };
static SEAT_LISTENER: wl_seat_listener =
    wl_seat_listener { capabilities: seat_handle_capabilities, ..wl_seat_listener::dummy() };
static KEYBOARD_LISTENER: wl_keyboard_listener = wl_keyboard_listener {
    keymap: keyboard_handle_keymap,
    enter: keyboard_handle_enter,
    leave: keyboard_handle_leave,
    key: keyboard_handle_key,
    modifiers: keyboard_handle_modifiers,
    repeat_info: keyboard_handle_repeat_info,
};
static POINTER_LISTENER: wl_pointer_listener = wl_pointer_listener {
    enter: pointer_handle_enter,
    leave: pointer_handle_leave,
    motion: pointer_handle_motion,
    button: pointer_handle_button,
    axis: pointer_handle_axis,
    frame: pointer_handle_frame,
    axis_discrete: pointer_handle_axis_discrete,
    axis_value120: pointer_handle_axis_value120,
    // `axis_source`, `axis_stop`: the notches say what the window needs;
    // `axis_relative_direction` is version 9's, not bound.
    ..wl_pointer_listener::dummy()
};
static TOUCH_LISTENER: wl_touch_listener = wl_touch_listener {
    down: touch_handle_down,
    up: touch_handle_up,
    motion: touch_handle_motion,
    cancel: touch_handle_cancel,
    ..wl_touch_listener::dummy()
};
static OUTPUT_LISTENER: wl_output_listener =
    wl_output_listener { scale: output_handle_scale, ..wl_output_listener::dummy() };
static SURFACE_LISTENER: wl_surface_listener =
    wl_surface_listener { enter: surface_handle_enter, leave: surface_handle_leave, ..wl_surface_listener::dummy() };
static XDG_WM_BASE_LISTENER: extensions::xdg_shell::xdg_wm_base_listener =
    extensions::xdg_shell::xdg_wm_base_listener { ping: xdg_wm_base_handle_ping };
static FRAME_LISTENER: wl_callback_listener = wl_callback_listener { done: frame_handle_done };
static TEXT_INPUT_LISTENER: extensions::text_input::zwp_text_input_v3_listener =
    extensions::text_input::zwp_text_input_v3_listener {
        enter: text_input_handle_enter,
        leave: text_input_handle_leave,
        preedit_string: text_input_handle_preedit_string,
        commit_string: text_input_handle_commit_string,
        delete_surrounding_text: text_input_handle_delete_surrounding_text,
        done: text_input_handle_done,
    };

// text-input v3. The compositor gives the window the input method with
// the keyboard (`enter`) and takes it away (`leave`); the method's text
// comes in groups, each applied whole at its `done`.
use extensions::text_input::zwp_text_input_v3;

unsafe extern "C" fn text_input_handle_enter(
    data: *mut std::ffi::c_void,
    _: *mut zwp_text_input_v3,
    surface: *mut wl_surface,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if surface != display.surface || display.text_input.proxy.is_null() {
        return;
    }
    use extensions::text_input::*;
    let proxy = display.text_input.proxy;
    wl_request!(display.client, proxy, zwp_text_input_v3::enable);
    wl_request!(
        display.client,
        proxy,
        zwp_text_input_v3::set_content_type,
        CONTENT_HINT_NONE,
        CONTENT_PURPOSE_TERMINAL
    );
    display.text_input.enabled = true;
    display.commit_text_input();
}

unsafe extern "C" fn text_input_handle_leave(
    data: *mut std::ffi::c_void,
    _: *mut zwp_text_input_v3,
    _: *mut wl_surface,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if !display.text_input.enabled {
        return;
    }
    display.text_input.enabled = false;
    wl_request!(display.client, display.text_input.proxy, zwp_text_input_v3::disable);
    display.commit_text_input();
    // What was being composed is gone with the method.
    display.text_input.preedit = None;
    display.text_input.commit = None;
    display.show_preedit(String::new());
}

/// A string of an event: `None` for a null one.
unsafe fn event_text(text: *const core::ffi::c_char) -> Option<String> {
    (!text.is_null()).then(|| std::ffi::CStr::from_ptr(text).to_string_lossy().into_owned())
}

unsafe extern "C" fn text_input_handle_preedit_string(
    data: *mut std::ffi::c_void,
    _: *mut zwp_text_input_v3,
    text: *const core::ffi::c_char,
    _cursor_begin: i32,
    _cursor_end: i32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    // The cursor within the composition is not drawn: patter draws the
    // composition at the terminal's cursor, as on macOS.
    display.text_input.preedit = event_text(text);
}

unsafe extern "C" fn text_input_handle_commit_string(
    data: *mut std::ffi::c_void,
    _: *mut zwp_text_input_v3,
    text: *const core::ffi::c_char,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.text_input.commit = event_text(text);
}

// The window never says what text surrounds the cursor (a terminal's line
// is the program's, not the window's), so a method has none to delete:
// a request to delete is dropped.
unsafe extern "C" fn text_input_handle_delete_surrounding_text(
    _: *mut std::ffi::c_void,
    _: *mut zwp_text_input_v3,
    _: u32,
    _: u32,
) {
}

/// The group is whole: the composition is taken away, the text typed,
/// and the new composition shown, in the protocol's order. What the group
/// did not name is empty (the protocol's state is new with each `done`).
unsafe extern "C" fn text_input_handle_done(data: *mut std::ffi::c_void, _: *mut zwp_text_input_v3, _serial: u32) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    let preedit = display.text_input.preedit.take().unwrap_or_default();
    let commit = display.text_input.commit.take().unwrap_or_default();
    if !display.text_input.enabled {
        return;
    }
    if !commit.is_empty() {
        display.show_preedit(String::new());
        display.events.push(WaylandEvent::Commit(commit));
    }
    display.show_preedit(preedit);
}

// The compositor wants the next frame: one may be shown now.
unsafe extern "C" fn frame_handle_done(data: *mut std::ffi::c_void, callback: *mut wl_callback, _time: u32) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if callback == display.frame_callback {
        display.frame_callback = std::ptr::null_mut();
        display.frame_waited_since = None;
    }
    // The compositor destroys it after this event.
    (display.client.wl_proxy_destroy)(callback as _);
}

unsafe extern "C" fn seat_handle_capabilities(
    data: *mut std::ffi::c_void,
    seat: *mut wl_seat,
    caps: wl_seat_capability,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if seat == display.seat {
        display.set_capabilities(caps);
    }
}

enum WaylandEvent {
    KeyDown(KeyCode, KeyMods, bool),
    KeyUp(KeyCode, KeyMods),
    Char(char, KeyMods, bool),
    PointerMotion(f32, f32),
    /// A button, down (`true`) or up, and where the pointer was.
    PointerButton(MouseButton, bool, f32, f32),
    PointerAxis(f32, f32),
    Touch(crate::TouchPhase, u64, f32, f32),
    Resize(f32, f32),
    /// The keyboard entered (`true`) or left the window.
    Focus(bool),
    /// The text an input method is composing; empty when it ends.
    Preedit(String),
    /// Text an input method typed.
    Commit(String),
    /// The window was asked to close.
    Close,
}

unsafe extern "C" fn keyboard_handle_keymap(
    data: *mut ::core::ffi::c_void,
    _wl_keyboard: *mut wl_keyboard,
    format: u32,
    fd: i32,
    size: u32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.take_keymap(format, fd, size as usize);
    libc::close(fd);
}
unsafe extern "C" fn keyboard_handle_enter(
    data: *mut ::core::ffi::c_void,
    _wl_keyboard: *mut wl_keyboard,
    serial: ::core::ffi::c_uint,
    _surface: *mut wl_surface,
    _keys: *mut wl_array,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.keyboard_context.enter_serial = Some(serial);
    // Needed for setting the clipboard
    display.last_serial = Some(serial);
    display.claim_unclaimed(serial);
    display.events.push(WaylandEvent::Focus(true));
}
unsafe extern "C" fn keyboard_handle_leave(
    data: *mut ::core::ffi::c_void,
    _wl_keyboard: *mut wl_keyboard,
    _serial: u32,
    _surface: *mut wl_surface,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    // The application is told of the focus as before, whether or not an
    // enter came first.
    display.keyboard_context.enter_serial = Some(0);
    display.keyboard_leaves();
}
unsafe extern "C" fn keyboard_handle_key(
    data: *mut ::core::ffi::c_void,
    _wl_keyboard: *mut wl_keyboard,
    serial: u32,
    _time: u32,
    key: u32,
    state: wl_keyboard_key_state,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.last_serial = Some(serial);
    match state {
        0 => {
            display.keyboard_context.track_key_up(key);
            let (keycode, keymods) = if display.has_keymap() {
                let libxkb = &mut display.xkb;
                let keysym = libxkb.keymap_key_get_sym_without_mod(display.keymap.xkb_keymap, key + 8);
                let keycode = keycodes::translate_keysym(keysym);
                let now = (libxkb.xkb_state_key_get_one_sym)(display.xkb_state, key + 8);
                (super::keypad_now(keycode, now), display.keymap.get_keymods(libxkb, display.xkb_state))
            } else {
                (KeyCode::Unknown, KeyMods::default())
            };
            display.events.push(WaylandEvent::KeyUp(keycode, keymods));
        }
        1 | 2 => {
            let repeat = state == 2;
            let should_repeat =
                display.has_keymap() && (display.xkb.xkb_keymap_key_repeats)(display.keymap.xkb_keymap, key + 8) == 1;
            if !repeat && should_repeat {
                display.keyboard_context.track_key_down(key);
            }
            display.key_events(key, repeat);
        }
        _ => {
            eprintln!("Unknown wl_keyboard::key_state");
        }
    };
}
unsafe extern "C" fn keyboard_handle_modifiers(
    data: *mut ::core::ffi::c_void,
    _wl_keyboard: *mut wl_keyboard,
    _serial: u32,
    mods_depressed: u32,
    mods_latched: u32,
    mods_locked: u32,
    group: u32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if !display.xkb_state.is_null() {
        (display.xkb.xkb_state_update_mask)(display.xkb_state, mods_depressed, mods_latched, mods_locked, 0, 0, group);
    }
}
unsafe extern "C" fn keyboard_handle_repeat_info(
    data: *mut ::core::ffi::c_void,
    _wl_keyboard: *mut wl_keyboard,
    rate: i32,
    delay: i32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    // "A rate of zero will disable any repeating"; a negative one says
    // nothing more. The gap is never 0, which would be a timer that fires
    // once.
    display.keyboard_context.repeat_info = if rate <= 0 {
        RepeatInfo::NoRepeat
    } else {
        RepeatInfo::Repeat {
            delay: Duration::from_millis(delay.max(0) as u64),
            gap: Duration::from_micros((1_000_000 / rate as u64).max(1000)),
        }
    };
}

unsafe extern "C" fn pointer_handle_enter(
    data: *mut ::core::ffi::c_void,
    _wl_pointer: *mut wl_pointer,
    serial: u32,
    surface: *mut wl_surface,
    surface_x: i32,
    surface_y: i32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.focused_window = surface;
    if surface == display.surface {
        // Where the pointer is: a click may come before it moves
        // (upstream kept the place of the last motion, (0, 0) at first).
        let scale = display.scale as f32;
        display.pointer_context.position =
            (wl_fixed_to_double(surface_x) * scale, wl_fixed_to_double(surface_y) * scale);
        display.pointer_context.handle_enter(&mut display.client, serial);
    }
}

unsafe extern "C" fn pointer_handle_leave(
    data: *mut ::core::ffi::c_void,
    _wl_pointer: *mut wl_pointer,
    _serial: u32,
    _surface: *mut wl_surface,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.pointer_context.enter_serial = None;
}

unsafe extern "C" fn pointer_handle_motion(
    data: *mut ::core::ffi::c_void,
    _wl_pointer: *mut wl_pointer,
    _time: u32,
    surface_x: i32,
    surface_y: i32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if display.focused_window == display.surface {
        // From wl_fixed_to_double(), it simply divides by 256
        let scale = display.scale as f32;
        let x = wl_fixed_to_double(surface_x) * scale;
        let y = wl_fixed_to_double(surface_y) * scale;
        display.pointer_context.position = (x, y);
        display.events.push(WaylandEvent::PointerMotion(x, y));
    }
}
unsafe extern "C" fn pointer_handle_button(
    data: *mut ::core::ffi::c_void,
    _wl_pointer: *mut wl_pointer,
    serial: u32,
    _time: u32,
    button: u32,
    state: u32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.last_serial = Some(serial);
    if display.focused_window == display.surface {
        // The code is defined in the kernel's linux/input-event-codes.h header file, e.g. BTN_LEFT
        let button = match button {
            272 => MouseButton::Left,
            273 => MouseButton::Right,
            274 => MouseButton::Middle,
            _ => MouseButton::Unknown,
        };
        let (x, y) = display.pointer_context.position;
        display.events.push(WaylandEvent::PointerButton(button, state == 1, x, y));
    }
}
// The wheel, in notches as X11's (one a notch; upstream told the axis
// value, which patter took at 10 a notch, and compositors send 10 or 15).
// From version 5 the value comes in a frame with the notches the
// compositor counted, and the frame's end tells it; before, each value is
// told as it comes (https://wayland-book.com/seat/pointer.html).
unsafe extern "C" fn pointer_handle_axis(
    data: *mut ::core::ffi::c_void,
    wl_pointer: *mut wl_pointer,
    _time: u32,
    axis: wl_pointer_axis,
    value: wl_fixed_t,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    let frames = display.pointer_context.frames;
    let Some(sum) = display.pointer_context.axis(axis) else { return };
    *sum.value.get_or_insert(0.0) += wl_fixed_to_double(value);
    if !frames {
        pointer_handle_frame(data, wl_pointer);
    }
}

unsafe extern "C" fn pointer_handle_axis_discrete(
    data: *mut ::core::ffi::c_void,
    _wl_pointer: *mut wl_pointer,
    axis: wl_pointer_axis,
    discrete: core::ffi::c_int,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if let Some(sum) = display.pointer_context.axis(axis) {
        let notches = sum.discrete.get_or_insert(0);
        *notches = notches.saturating_add(discrete);
    }
}

unsafe extern "C" fn pointer_handle_axis_value120(
    data: *mut ::core::ffi::c_void,
    _wl_pointer: *mut wl_pointer,
    axis: wl_pointer_axis,
    value120: core::ffi::c_int,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if let Some(sum) = display.pointer_context.axis(axis) {
        let parts = sum.value120.get_or_insert(0);
        *parts = parts.saturating_add(value120);
    }
}

// The end of a frame of the pointer's events: the wheel's motion in it is
// told, if it moved (a touchpad's `axis_stop` alone moves nothing).
unsafe extern "C" fn pointer_handle_frame(data: *mut ::core::ffi::c_void, _wl_pointer: *mut wl_pointer) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    let axes = std::mem::take(&mut display.pointer_context.axes);
    // Only over the window itself, as clicks and motion: over a decoration
    // the wheel is not the application's (it scrolled the terminal).
    if display.focused_window != display.surface {
        return;
    }
    if let Some((dx, dy)) = wheel(axes) {
        display.events.push(WaylandEvent::PointerAxis(dx, dy));
    }
}

// A monitor's scale. It is the window's only if the window is on that
// monitor (`wanted_scale`): upstream wrote the scale of whichever monitor
// was announced last into the window's size, and told nobody.
unsafe extern "C" fn output_handle_scale(
    data: *mut std::ffi::c_void,
    output: *mut wl_output,
    factor: core::ffi::c_int,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if let Some(known) = display.outputs.iter_mut().find(|o| o.proxy == output) {
        known.scale = factor.clamp(1, SCALE_MOST);
    }
    display.rescale();
}

// The window is now (also) on this monitor, or no longer.
unsafe extern "C" fn surface_handle_enter(
    data: *mut std::ffi::c_void,
    surface: *mut wl_surface,
    output: *mut wl_output,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if surface != display.surface || output.is_null() {
        return;
    }
    if !display.entered.contains(&output) {
        display.entered.push(output);
    }
    display.ever_entered = true;
    display.rescale();
}

unsafe extern "C" fn surface_handle_leave(
    data: *mut std::ffi::c_void,
    surface: *mut wl_surface,
    output: *mut wl_output,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if surface != display.surface {
        return;
    }
    display.entered.retain(|o| *o != output);
    display.rescale();
}

unsafe extern "C" fn touch_handle_down(
    data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    serial: core::ffi::c_uint,
    _time: core::ffi::c_uint,
    surface: *mut wl_surface,
    id: core::ffi::c_int,
    x: wl_fixed_t,
    y: wl_fixed_t,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.last_serial = Some(serial);
    // A touch is the window's from a down on its surface to its end; one
    // on another (libdecor's title bar, the fallback borders) is not. The
    // pointer's surface is the pointer's: a touch set it, and the window
    // then heard no motion of the pointer, and no end of a touch while the
    // pointer was elsewhere.
    if surface == display.surface {
        let scale = display.scale as f32;
        let x = wl_fixed_to_double(x) * scale;
        let y = wl_fixed_to_double(y) * scale;
        display.touch_positions.insert(id, (x, y));
        display.events.push(WaylandEvent::Touch(crate::TouchPhase::Started, id as _, x, y));
    }
}

unsafe extern "C" fn touch_handle_motion(
    data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    _time: core::ffi::c_uint,
    id: core::ffi::c_int,
    x: wl_fixed_t,
    y: wl_fixed_t,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    let scale = display.scale as f32;
    // A touch that went down on the window (`touch_handle_down`).
    if let Some(place) = display.touch_positions.get_mut(&id) {
        let (x, y) = (wl_fixed_to_double(x) * scale, wl_fixed_to_double(y) * scale);
        *place = (x, y);
        display.events.push(WaylandEvent::Touch(crate::TouchPhase::Moved, id as _, x, y));
    }
}

unsafe extern "C" fn touch_handle_up(
    data: *mut std::ffi::c_void,
    _touch: *mut wl_touch,
    _serial: core::ffi::c_uint,
    _time: core::ffi::c_uint,
    id: core::ffi::c_int,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if let Some((x, y)) = display.touch_positions.remove(&id) {
        display.events.push(WaylandEvent::Touch(crate::TouchPhase::Ended, id as _, x, y));
    }
}

unsafe extern "C" fn touch_handle_cancel(data: *mut std::ffi::c_void, _touch: *mut wl_touch) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    display.cancel_touches();
}

// A global the compositor has. Whatever cannot be bound is left null, and
// everything that uses a global looks first: a compositor may lack any of
// them, and which of them a window cannot do without is `meet_compositor`'s
// to say (upstream asserted here, in a function libwayland calls).
unsafe extern "C" fn registry_add_object(
    data: *mut std::ffi::c_void,
    registry: *mut wl_registry,
    name: u32,
    interface: *const ::core::ffi::c_char,
    version: u32,
) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if interface.is_null() {
        return;
    }

    match std::ffi::CStr::from_ptr(interface).to_bytes() {
        b"wl_output" => {
            let wl_output: *mut wl_output = display.client.wl_registry_bind(
                registry,
                name,
                display.client.wl_output_interface,
                WL_OUTPUT_WANTED.min(version),
            ) as _;
            if !wl_output.is_null() {
                (display.client.wl_proxy_add_listener)(wl_output as _, &OUTPUT_LISTENER as *const _ as _, data);
                display.outputs.push(Output { proxy: wl_output, name, scale: 1 });
            }
        }
        b"wl_compositor" if display.compositor.is_null() => {
            display.compositor = display.client.wl_registry_bind(
                registry,
                name,
                display.client.wl_compositor_interface,
                WL_COMPOSITOR_WANTED.min(version),
            ) as _;
            if display.compositor.is_null() {
                return;
            }
            display.surface = wl_request_constructor!(
                display.client,
                display.compositor,
                WL_COMPOSITOR_CREATE_SURFACE,
                display.client.wl_surface_interface
            );
            if !display.surface.is_null() {
                (display.client.wl_proxy_add_listener)(display.surface as _, &SURFACE_LISTENER as *const _ as _, data);
                display.surface_scales = (display.client.wl_proxy_get_version)(display.surface as _) >= SINCE_3;
            }
        }
        b"wl_subcompositor" if display.subcompositor.is_null() => {
            display.subcompositor =
                display.client.wl_registry_bind(registry, name, display.client.wl_subcompositor_interface, 1) as _;
        }
        b"xdg_wm_base" if display.xdg_wm_base.is_null() => {
            display.xdg_wm_base = display.client.wl_registry_bind(
                registry,
                name,
                &extensions::xdg_shell::xdg_wm_base_interface,
                XDG_WM_BASE_WANTED.min(version),
            ) as _;
            if !display.xdg_wm_base.is_null() {
                (display.client.wl_proxy_add_listener)(
                    display.xdg_wm_base as _,
                    &XDG_WM_BASE_LISTENER as *const _ as _,
                    data,
                );
            }
        }
        b"zxdg_decoration_manager" | b"zxdg_decoration_manager_v1" if display.decoration_manager.is_null() => {
            display.decoration_manager = display.client.wl_registry_bind(
                registry,
                name,
                &extensions::xdg_decoration::zxdg_decoration_manager_v1_interface,
                1,
            ) as _;
        }
        b"wp_viewporter" if display.viewporter.is_null() => {
            display.viewporter =
                display.client.wl_registry_bind(registry, name, &extensions::viewporter::wp_viewporter_interface, 1)
                    as _;
        }
        b"wp_cursor_shape_manager_v1" if display.pointer_context.cursor_shape_manager.is_null() => {
            display.pointer_context.cursor_shape_manager = display.client.wl_registry_bind(
                registry,
                name,
                &extensions::cursor::wp_cursor_shape_manager_v1_interface as _,
                1,
            ) as _;
            display.init_pointer_context();
        }
        b"zwp_text_input_manager_v3" if display.text_input.manager.is_null() => {
            display.text_input.manager = display.client.wl_registry_bind(
                registry,
                name,
                &extensions::text_input::zwp_text_input_manager_v3_interface as _,
                1,
            ) as _;
            display.init_text_input();
        }
        b"wl_shm" if display.shm.is_null() => {
            display.shm = display.client.wl_registry_bind(registry, name, display.client.wl_shm_interface, 1) as _;
        }
        // The first seat is the window's.
        b"wl_seat" if display.seat.is_null() => {
            display.seat = display.client.wl_registry_bind(
                registry,
                name,
                display.client.wl_seat_interface,
                WL_SEAT_WANTED.min(version),
            ) as _;
            if !display.seat.is_null() {
                (display.client.wl_proxy_add_listener)(display.seat as _, &SEAT_LISTENER as *const _ as _, data);
                display.init_data_device();
                display.init_text_input();
            }
        }
        b"wl_data_device_manager" if display.data_device_manager.is_null() => {
            display.data_device_manager = display.client.wl_registry_bind(
                registry,
                name,
                display.client.wl_data_device_manager_interface,
                WL_DATA_DEVICE_MANAGER_WANTED.min(version),
            ) as _;
            display.init_data_device();
        }

        _ => {}
    }
}

// A global is gone. Of those kept here a monitor is the one that goes
// while a window lives.
unsafe extern "C" fn registry_remove_object(data: *mut std::ffi::c_void, _registry: *mut wl_registry, name: u32) {
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    if let Some(at) = display.outputs.iter().position(|o| o.name == name) {
        let output = display.outputs.remove(at);
        display.entered.retain(|o| *o != output.proxy);
        display.release_device(output.proxy as _, WL_OUTPUT_RELEASE);
        display.rescale();
    }
}

unsafe extern "C" fn xdg_wm_base_handle_ping(
    data: *mut std::ffi::c_void,
    toplevel: *mut extensions::xdg_shell::xdg_wm_base,
    serial: u32,
) {
    if data.is_null() {
        return;
    }
    let payload: &mut WaylandPayload = &mut *(data as *mut _);

    wl_request!(payload.client, toplevel, extensions::xdg_shell::xdg_wm_base::pong, serial);
}

pub fn run<F>(conf: &crate::conf::Conf, f: &mut Option<F>) -> Option<()>
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    // SAFETY: the libraries' functions as their headers declare them, on
    // objects made here and looked at before they are used (a global or a
    // library that is missing is `None`, not a null pointer handed on);
    // `display` stays where it is for as long as its listeners and the
    // clipboard have its address, which is until this function returns.
    unsafe {
        let client = LibWaylandClient::try_load().ok()?;
        let egl = LibWaylandEgl::try_load().ok()?;
        let xkb = LibXkbCommon::try_load().ok()?;

        let wdisplay = (client.wl_display_connect)(std::ptr::null_mut());
        if wdisplay.is_null() {
            return None;
        }
        crate::set_window_system(crate::WindowSystem::Wayland);
        // Whether the loop waits for events, on Wayland.
        let waits = conf.platform.wayland_blocking_event_loop.unwrap_or(conf.platform.blocking_event_loop);

        let disconnect = client.wl_display_disconnect;
        let mut display = match WaylandPayload::new(
            client,
            egl,
            xkb,
            wdisplay,
            (conf.window_width, conf.window_height),
            conf.high_dpi,
        ) {
            Some(display) => display,
            None => {
                disconnect(wdisplay);
                return None;
            }
        };
        display.listen();

        let (tx, rx) = std::sync::mpsc::channel();
        let clipboard = Box::new(clipboard::WaylandClipboard::new(&mut display as *mut _));
        // Whichever way this function ends, the clipboard forgets `display`.
        let _detach = clipboard::Detach;
        crate::set_display(NativeDisplayData {
            high_dpi: conf.high_dpi,
            dpi_scale: 1., // At this point dpi_scale is not known to us
            blocking_event_loop: waits,
            ..NativeDisplayData::new(conf.window_width, conf.window_height, tx, clipboard)
        });

        // No window on a compositor without `wl_compositor` or
        // `xdg_wm_base`, or one that has gone already: the caller may have
        // another window system to try.
        if !display.meet_compositor() {
            disconnect(wdisplay);
            return None;
        }
        if display.pointer_context.cursor_shape_manager.is_null() {
            eprintln!("Wayland compositor does not support cursor shape");
        }

        // From here on EGL may hold the connection, so a failure leaves
        // it open (to a compositor that sees a client without a window).
        let mut libegl = match egl::LibEgl::try_load() {
            Ok(libegl) => libegl,
            Err(_) => {
                disconnect(wdisplay);
                return None;
            }
        };
        let (context, config, egl_display) = egl::create_egl_context(
            &mut libegl,
            wdisplay as *mut _,
            conf.platform.framebuffer_alpha,
            conf.sample_count,
        )
        .ok()?;

        {
            // At this point we have been told the dpi_scale
            let (width, height) = (display.size.0 * display.scale, display.size.1 * display.scale);
            display.egl_window = (display.egl.wl_egl_window_create)(display.surface as _, width, height);
        }
        if display.egl_window.is_null() {
            return None;
        }

        let egl_surface =
            (libegl.eglCreateWindowSurface)(egl_display, config, display.egl_window as _, std::ptr::null_mut());

        if egl_surface.is_null() {
            // == EGL_NO_SURFACE
            eprintln!("Wayland: EGL made no surface for the window");
            return None;
        }
        if (libegl.eglMakeCurrent)(egl_display, egl_surface, egl_surface, context) == 0 {
            eprintln!("Wayland: eglMakeCurrent failed");
            return None;
        }

        // The window waits for the compositor itself (`plan`), so EGL
        // never does; a swap interval of 0 is no waiting at all.
        display.paced = conf.platform.swap_interval.unwrap_or(1) != 0;
        if (libegl.eglSwapInterval)(egl_display, 0) == 0 {
            eprintln!("eglSwapInterval failed");
        }

        crate::native::gl::load_gl_funcs(|proc| {
            let name = std::ffi::CString::new(proc).unwrap();
            (libegl.eglGetProcAddress)(name.as_ptr() as _)
        });

        display.decorations = decorations::Decorations::new(&mut display, conf);
        if display.xdg_toplevel.is_null() {
            eprintln!("Wayland: the compositor gave the window no toplevel");
            return None;
        }

        display.decorations.set_title(&mut display.client, display.xdg_toplevel, conf.window_title.as_str());

        let wm_class = std::ffi::CString::new(conf.platform.linux_wm_class).unwrap_or_default();
        wl_request!(
            display.client,
            display.xdg_toplevel,
            extensions::xdg_shell::xdg_toplevel::set_app_id,
            wm_class.as_ptr()
        );

        if !conf.window_resizable {
            for set_size in
                [extensions::xdg_shell::xdg_toplevel::set_max_size, extensions::xdg_shell::xdg_toplevel::set_min_size]
            {
                wl_request!(display.client, display.xdg_toplevel, set_size, conf.window_width, conf.window_height);
            }
        }

        if conf.fullscreen {
            display.set_fullscreen(true);
        }

        // The window is asked for (a commit without a buffer), and the
        // compositor's first word on its size is waited for.
        wl_request!(display.client, display.surface, WL_SURFACE_COMMIT);
        if (display.client.wl_display_roundtrip)(display.display) < 0 {
            display.alive();
            return None;
        }

        super::wake::init();
        let mut event_handler = (f.take().unwrap())();

        // track cursor visibility and icon separately, so that we can show/hide cursor without resetting icon
        let mut cursor_icon = crate::CursorIcon::Default;
        let mut cursor_visible = true;
        let mut focus = super::Focus::default();

        loop {
            // First: what a wake stands for is looked at after
            // (`wake::drain`).
            super::wake::drain();
            if crate::native_display().lock().unwrap().quit_ordered {
                break;
            }
            while let Ok(request) = rx.try_recv() {
                match request {
                    Request::SetFullscreen(full) => {
                        display.set_fullscreen(full);
                    }
                    Request::SetWindowSize { new_width, new_height } => {
                        display.set_window_size(new_width, new_height);
                    }
                    Request::SetWindowTitle(title) => {
                        display.decorations.set_title(&mut display.client, display.xdg_toplevel, &title);
                    }
                    Request::SetMouseCursor(icon) => {
                        cursor_icon = icon;
                        display.pointer_context.set_cursor(&mut display.client, cursor_visible.then_some(cursor_icon));
                    }
                    Request::ShowMouse(show) => {
                        cursor_visible = show;
                        display.pointer_context.set_cursor(&mut display.client, cursor_visible.then_some(cursor_icon));
                    }
                    Request::SetImeArea { x, y, w, h } => display.set_ime_area((x, y, w, h)),
                    // The window always takes an input method's text: a
                    // terminal has no keys that are not for typing.
                    Request::SetImeEnabled(_) | Request::SetWindowPosition { .. } => (),
                }
            }

            // An update is asked for through `wake.rs` (from any thread);
            // the pipe is emptied at the turn's start, so it never fills. The loop waits
            // for events as long as it has nothing to draw (`plan`).
            display.update_requested |= super::wake::take_update();
            let (_, wait) = display.plan(waits);
            if !display.poll_new_event(wait) {
                // The compositor is gone and the window with it: the loop
                // ends as it does for a window that was closed.
                break;
            }
            // With a blocking loop a turn that handled events draws, as on
            // X11 (upstream drew only when asked).
            display.update_requested |= !display.events.is_empty();

            display.deliver(&mut *event_handler, &mut focus);

            {
                let d = crate::native_display().lock().unwrap();
                if d.quit_requested && !d.quit_ordered {
                    drop(d);
                    event_handler.quit_requested_event();
                    let mut d = crate::native_display().lock().unwrap();
                    if d.quit_requested {
                        d.quit_ordered = true
                    }
                }
            }

            match display.plan(waits).0 {
                Frame::Present => {
                    display.update_requested = false;
                    // A frame drawn unseen is drawn again: the application
                    // draws the whole window each time.
                    display.unseen = false;
                    event_handler.update();
                    event_handler.draw();
                    display.before_swap();
                    (libegl.eglSwapBuffers)(egl_display, egl_surface);
                }
                Frame::Unseen => {
                    display.update_requested = false;
                    display.unseen = true;
                    display.frame_waited_since = Some(Instant::now());
                    event_handler.update();
                    event_handler.draw();
                }
                Frame::Not => {}
            }
        }
    }

    Some(())
}

#[cfg(test)]
mod tests {
    //! The backend against a compositor that is the test (the review of the
    //! copy, 2026-12-03: these tests were written to fail, each for a
    //! finding; the ones that pass pin what was found sound).
    //!
    //! No compositor runs. The client's end of a socket pair is a real
    //! `wl_display` of libwayland's (`wl_display_connect_to_fd`); the other
    //! end is read and written here in the wire format, by hand from
    //! `wayland.xml`. `run` itself needs EGL and a compositor that shows
    //! buffers, so each test does what `run` does up to the point it is
    //! about, with `run`'s own functions and handlers, and says where it
    //! stands in for `run`.
    //!
    //! Every test runs in a process of its own (`alone`): the backend keeps
    //! one window's state in statics, and as the code stands several of
    //! these tests end in a wait that never ends or in a signal.

    use super::*;
    use crate::native::module::Module;
    use core::ffi::{c_char, c_int};
    use std::collections::VecDeque;
    use std::ffi::{CStr, CString};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    /// How long a test's process may run before it counts as hung.
    const LIMIT: Duration = Duration::from_secs(10);
    /// Set to the test's name in the process that runs its body.
    const CHILD: &str = "PATTER_WAYLAND_TEST";

    /// Runs `body` in a process of its own (this test binary again, with
    /// only the test `name`), and fails with what it said if it does not
    /// end well, or does not end.
    fn alone(name: &str, body: fn()) {
        if std::env::var(CHILD).ok().as_deref() == Some(name) {
            body();
            return;
        }
        let path = format!("{}::{}", module_path!().split_once("::").unwrap().1, name);
        let log = std::env::temp_dir().join(format!("patter-wayland-test-{}-{}.log", name, std::process::id()));
        let out = std::fs::File::create(&log).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([path.as_str(), "--exact", "--nocapture", "--test-threads=1"])
            .env(CHILD, name)
            // No real display: libdecor's plugins must not find one either.
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .stdin(std::process::Stdio::null())
            .stdout(out.try_clone().unwrap())
            .stderr(out)
            .spawn()
            .unwrap();
        let end = Instant::now() + LIMIT;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break Some(status);
            }
            if Instant::now() >= end {
                // This child only, by its handle.
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        let said: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
        let said = said[said.len().saturating_sub(12)..].join("\n    ");
        match status {
            None => panic!("{}: still running after {:?} (it hangs). It said:\n    {}", name, LIMIT, said),
            Some(status) if !status.success() => panic!("{}: {}. It said:\n    {}", name, status, said),
            Some(_) => {}
        }
    }

    // wl_seat.capability.
    const POINTER: u32 = 1;
    const KEYBOARD: u32 = 2;
    const TOUCH: u32 = 4;
    // linux/input-event-codes.h.
    const KEY_E: u32 = 18;
    const KEY_A: u32 = 30;
    const KEY_APOSTROPHE: u32 = 40;
    const KEY_KP7: u32 = 71;
    /// The first object id a compositor gives to what it makes
    /// (`WL_SERVER_ID_START`).
    const SERVER_ID: u32 = 0xff00_0000;
    /// What `run` needs for the clipboard.
    const CLIPBOARD_GLOBALS: &[(&str, u32)] = &[("wl_compositor", 4), ("wl_seat", 7), ("wl_data_device_manager", 3)];

    /// An argument of an event, as `wayland.xml` types them.
    enum Arg<'a> {
        U(u32),
        I(i32),
        Fixed(f32),
        Str(&'a str),
        Array(&'a [u8]),
        Fd(c_int),
    }
    use Arg::*;

    /// A request as the client sent it.
    struct Request {
        object: u32,
        opcode: u16,
        body: Vec<u8>,
    }

    impl Request {
        fn word(&self, i: usize) -> u32 {
            let mut w = [0u8; 4];
            w.copy_from_slice(&self.body[i * 4..i * 4 + 4]);
            u32::from_ne_bytes(w)
        }

        /// The string that starts at word `i`, and the word after it.
        fn string(&self, i: usize) -> (String, usize) {
            let len = self.word(i) as usize; // with its NUL
            let start = (i + 1) * 4;
            (String::from_utf8_lossy(&self.body[start..start + len - 1]).into_owned(), i + 1 + len.div_ceil(4))
        }

        /// `wl_display.sync`: what a roundtrip waits for.
        fn is_sync(&self) -> bool {
            self.object == 1 && self.opcode == 0
        }
    }

    /// The compositor's end of the connection.
    struct Compositor {
        fd: c_int,
        unread: Vec<u8>,
        /// Descriptors the client sent, in order.
        fds: VecDeque<c_int>,
    }

    impl Compositor {
        /// Sends the event `opcode` of `object`.
        fn event(&self, object: u32, opcode: u16, args: &[Arg]) {
            fn pad(body: &mut Vec<u8>) {
                while !body.len().is_multiple_of(4) {
                    body.push(0);
                }
            }
            let mut body: Vec<u8> = Vec::new();
            let mut fds: Vec<c_int> = Vec::new();
            for arg in args {
                match arg {
                    U(v) => body.extend_from_slice(&v.to_ne_bytes()),
                    I(v) => body.extend_from_slice(&v.to_ne_bytes()),
                    Fixed(v) => body.extend_from_slice(&((v * 256.0) as i32).to_ne_bytes()),
                    Str(s) => {
                        body.extend_from_slice(&(s.len() as u32 + 1).to_ne_bytes());
                        body.extend_from_slice(s.as_bytes());
                        body.push(0);
                        pad(&mut body);
                    }
                    Array(a) => {
                        body.extend_from_slice(&(a.len() as u32).to_ne_bytes());
                        body.extend_from_slice(a);
                        pad(&mut body);
                    }
                    Fd(fd) => fds.push(*fd),
                }
            }
            let mut message = Vec::with_capacity(8 + body.len());
            message.extend_from_slice(&object.to_ne_bytes());
            message.extend_from_slice(&((((8 + body.len()) as u32) << 16) | opcode as u32).to_ne_bytes());
            message.extend_from_slice(&body);
            // SAFETY: one live buffer of the length given, and a control
            // buffer (aligned as a cmsghdr wants) big enough for the
            // descriptors, written through libc's own CMSG accessors.
            unsafe {
                let mut iov = libc::iovec { iov_base: message.as_mut_ptr().cast(), iov_len: message.len() };
                let mut control = [0u64; 8];
                let mut msg: libc::msghdr = std::mem::zeroed();
                msg.msg_iov = &mut iov;
                msg.msg_iovlen = 1;
                if !fds.is_empty() {
                    let bytes = (fds.len() * std::mem::size_of::<c_int>()) as u32;
                    msg.msg_control = control.as_mut_ptr().cast();
                    msg.msg_controllen = libc::CMSG_SPACE(bytes) as _;
                    let c = libc::CMSG_FIRSTHDR(&msg);
                    (*c).cmsg_level = libc::SOL_SOCKET;
                    (*c).cmsg_type = libc::SCM_RIGHTS;
                    (*c).cmsg_len = libc::CMSG_LEN(bytes) as _;
                    std::ptr::copy_nonoverlapping(fds.as_ptr(), libc::CMSG_DATA(c).cast::<c_int>(), fds.len());
                }
                assert_eq!(libc::sendmsg(self.fd, &msg, libc::MSG_NOSIGNAL), message.len() as isize);
            }
        }

        /// Answers a `wl_display.sync`: the callback is done and gone.
        fn done(&self, sync: &Request) {
            let callback = sync.word(0);
            self.event(callback, 0, &[U(0)]);
            self.event(1, 1, &[U(callback)]);
        }

        /// What the client has sent (and flushed) since the last call,
        /// waiting at most `wait_ms` for it to begin.
        fn requests(&mut self, wait_ms: c_int) -> Vec<Request> {
            // SAFETY: live buffers of the lengths given; the control
            // buffer is read through libc's CMSG accessors.
            unsafe {
                let mut p = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
                if libc::poll(&mut p, 1, wait_ms) > 0 {
                    loop {
                        let mut bytes = [0u8; 4096];
                        let mut control = [0u64; 32];
                        let mut iov = libc::iovec { iov_base: bytes.as_mut_ptr().cast(), iov_len: bytes.len() };
                        let mut msg: libc::msghdr = std::mem::zeroed();
                        msg.msg_iov = &mut iov;
                        msg.msg_iovlen = 1;
                        msg.msg_control = control.as_mut_ptr().cast();
                        msg.msg_controllen = std::mem::size_of_val(&control) as _;
                        let n = libc::recvmsg(self.fd, &mut msg, libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC);
                        if n <= 0 {
                            break;
                        }
                        self.unread.extend_from_slice(&bytes[..n as usize]);
                        let mut c = libc::CMSG_FIRSTHDR(&msg);
                        while !c.is_null() {
                            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                                let count = ((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize)
                                    / std::mem::size_of::<c_int>();
                                let data = libc::CMSG_DATA(c).cast::<c_int>();
                                for i in 0..count {
                                    self.fds.push_back(data.add(i).read_unaligned());
                                }
                            }
                            c = libc::CMSG_NXTHDR(&msg, c);
                        }
                    }
                }
            }
            let mut out = Vec::new();
            while self.unread.len() >= 8 {
                let mut w = [0u8; 4];
                w.copy_from_slice(&self.unread[0..4]);
                let object = u32::from_ne_bytes(w);
                w.copy_from_slice(&self.unread[4..8]);
                let second = u32::from_ne_bytes(w);
                let size = (second >> 16) as usize;
                if size < 8 || self.unread.len() < size {
                    break;
                }
                out.push(Request { object, opcode: second as u16, body: self.unread[8..size].to_vec() });
                self.unread.drain(..size);
            }
            out
        }

        /// Answers the client from a thread of its own from here on, for
        /// the client's calls that wait for the compositor (a roundtrip).
        fn serve(mut self, mut answer: impl FnMut(&mut Compositor, &Request) + Send + 'static) {
            std::thread::spawn(move || {
                loop {
                    for r in self.requests(20) {
                        answer(&mut self, &r);
                    }
                }
            });
        }
    }

    /// The object a `wl_registry.bind` in `requests` made for `interface`.
    fn bound(requests: &[Request], registry: u32, interface: &str) -> Option<u32> {
        requests.iter().filter(|r| r.object == registry && r.opcode == 0).find_map(|r| {
            let (name, next) = r.string(1);
            if name == interface { Some(r.word(next + 1)) } else { None }
        })
    }

    /// The version a `wl_registry.bind` in `requests` asked for `interface`.
    fn bound_version(requests: &[Request], registry: u32, interface: &str) -> Option<u32> {
        requests.iter().filter(|r| r.object == registry && r.opcode == 0).find_map(|r| {
            let (name, next) = r.string(1);
            if name == interface { Some(r.word(next)) } else { None }
        })
    }

    /// The client: the backend's state on a display that is the socket.
    struct Client {
        p: Box<WaylandPayload>,
        get_id: unsafe extern "C" fn(*mut wl_proxy) -> u32,
        xkb: Module,
        _wayland: Module,
    }

    impl Client {
        /// The object id of a proxy, as the compositor knows it.
        fn id<T>(&self, proxy: *mut T) -> u32 {
            assert!(!proxy.is_null(), "no such object yet");
            // SAFETY: a live proxy of this display.
            unsafe { (self.get_id)(proxy.cast()) }
        }

        /// One turn of the loop's reading, without waiting.
        fn turn(&mut self) {
            // SAFETY: the payload is set up as `run` sets it up.
            unsafe {
                self.p.poll_new_event(Some(Duration::ZERO));
            }
        }

        fn flush(&mut self) {
            // SAFETY: a live display.
            unsafe {
                (self.p.client.wl_display_flush)(self.p.display);
            }
        }

        /// The display's fatal error, 0 while it has none.
        fn error(&mut self) -> c_int {
            // SAFETY: a live display.
            unsafe { (self.p.client.wl_display_get_error)(self.p.display) }
        }

        /// What `run` does after its first two dispatches.
        fn start(&mut self) {
            // SAFETY: as `run` calls them.
            unsafe {
                self.p.init_data_device();
                self.p.init_pointer_context();
            }
        }

        /// The events waiting for the application, by name; they are taken.
        fn told(&mut self) -> Vec<String> {
            let told = self
                .p
                .events
                .iter()
                .map(|e| match e {
                    WaylandEvent::KeyDown(k, _, false) => format!("down {:?}", k),
                    WaylandEvent::KeyDown(k, _, true) => format!("repeat {:?}", k),
                    WaylandEvent::KeyUp(k, _) => format!("up {:?}", k),
                    WaylandEvent::Char(c, _, _) => format!("char {}", c),
                    WaylandEvent::PointerMotion(x, y) => format!("motion {} {}", x, y),
                    WaylandEvent::PointerButton(_, down, ..) => format!("button {}", down),
                    WaylandEvent::Resize(w, h) => format!("resize {} {}", w, h),
                    WaylandEvent::Focus(f) => format!("focus {}", f),
                    WaylandEvent::PointerAxis(x, y) => format!("wheel {} {}", x, y),
                    WaylandEvent::Touch(phase, id, x, y) => format!("touch {:?} {} {} {}", phase, id, x, y),
                    WaylandEvent::Preedit(text) => format!("preedit {}", text),
                    WaylandEvent::Commit(text) => format!("commit {}", text),
                    _ => "other".to_string(),
                })
                .collect();
            self.p.events.clear();
            told
        }

        /// The application says where the cursor is (`set_ime_area`).
        fn ime_area(&mut self, area: (i32, i32, i32, i32)) {
            // SAFETY: the payload is set up as `run` sets it up.
            unsafe { self.p.set_ime_area(area) }
        }

        /// The seat says what it has: the handler makes the devices.
        fn seat(&mut self, comp: &Compositor, capabilities: u32) {
            comp.event(self.id(self.p.seat), 0, &[U(capabilities)]);
            self.turn();
        }

        /// The compositor sends the keyboard its map: xkbcommon's own text
        /// for `layout` and `variant`, in a file, as compositors do.
        fn keymap(&mut self, comp: &Compositor, layout: &str, variant: &str) {
            #[repr(C)]
            struct Names {
                rules: *const c_char,
                model: *const c_char,
                layout: *const c_char,
                variant: *const c_char,
                options: *const c_char,
            }
            type FromNames = unsafe extern "C" fn(*mut xkb_context, *const Names, c_int) -> *mut xkb_keymap;
            type AsString = unsafe extern "C" fn(*mut xkb_keymap, c_int) -> *mut c_char;
            // SAFETY: xkbcommon's functions as xkbcommon.h declares them;
            // the string it returns is the caller's to free.
            let text = unsafe {
                let from_names: FromNames = self.xkb.get_symbol("xkb_keymap_new_from_names").unwrap();
                let as_string: AsString = self.xkb.get_symbol("xkb_keymap_get_as_string").unwrap();
                let (l, v) = (CString::new(layout).unwrap(), CString::new(variant).unwrap());
                let null = std::ptr::null();
                let names = Names { rules: null, model: null, layout: l.as_ptr(), variant: v.as_ptr(), options: null };
                let map = from_names(self.p.xkb_context, &names, 0);
                assert!(!map.is_null(), "no keymap for {} {} (xkeyboard-config is needed)", layout, variant);
                let text = as_string(map, 1);
                let bytes = CStr::from_ptr(text).to_bytes_with_nul().to_vec();
                libc::free(text.cast());
                (self.p.xkb.xkb_keymap_unref)(map);
                bytes
            };
            self.keymap_text(comp, &text);
        }

        /// The `wl_keyboard.keymap` event for `text` (xkb_v1).
        fn keymap_text(&mut self, comp: &Compositor, text: &[u8]) {
            // SAFETY: a new descriptor, written from a live slice.
            let fd = unsafe {
                let fd = libc::memfd_create(c"keymap".as_ptr(), libc::MFD_CLOEXEC);
                assert!(fd >= 0);
                assert_eq!(libc::write(fd, text.as_ptr().cast(), text.len()), text.len() as isize);
                fd
            };
            comp.event(self.id(self.p.keyboard), 0, &[U(1), Fd(fd), U(text.len() as u32)]);
            // SAFETY: the test's copy; the client has its own.
            unsafe { libc::close(fd) };
            self.turn();
        }
    }

    /// Connects as `run` does, to a compositor that has `globals` (the
    /// interface and its version), and takes them in.
    fn connect(globals: &[(&str, u32)]) -> (Client, Compositor) {
        type ConnectToFd = unsafe extern "C" fn(c_int) -> *mut wl_display;
        // SAFETY: libwayland's functions as wayland-client-core.h declares
        // them; what follows is `run`'s own beginning, on this display.
        unsafe {
            let mut pair = [0 as c_int; 2];
            assert_eq!(
                libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0, pair.as_mut_ptr()),
                0
            );
            let wayland = Module::load("libwayland-client.so.0").unwrap();
            let connect_to_fd: ConnectToFd = wayland.get_symbol("wl_display_connect_to_fd").unwrap();
            let get_id = wayland.get_symbol("wl_proxy_get_id").unwrap();
            let xkb_module = Module::load("libxkbcommon.so.0").unwrap();

            let client = LibWaylandClient::try_load().unwrap();
            let egl = LibWaylandEgl::try_load().unwrap();
            let xkb = LibXkbCommon::try_load().unwrap();
            let wdisplay = connect_to_fd(pair[0]);
            assert!(!wdisplay.is_null());
            // As `run`: the state, then the listeners on it, where it stays.
            let mut p = Box::new(WaylandPayload::new(client, egl, xkb, wdisplay, (800, 600), true).unwrap());
            p.listen();

            // The receiver is kept for the process's life: requests are
            // sent, nobody takes them.
            let (tx, rx) = std::sync::mpsc::channel();
            std::mem::forget(rx);
            let clipboard = Box::new(clipboard::WaylandClipboard::new(&mut *p as *mut _));
            crate::set_display(NativeDisplayData {
                high_dpi: true,
                dpi_scale: 1.,
                blocking_event_loop: false,
                ..NativeDisplayData::new(800, 600, tx, clipboard)
            });

            let comp = Compositor { fd: pair[1], unread: Vec::new(), fds: VecDeque::new() };
            let mut c = Client { p, get_id, xkb: xkb_module, _wayland: wayland };
            let registry = c.id(c.p.registry);
            for (name, (interface, version)) in globals.iter().enumerate() {
                comp.event(registry, 0, &[U(name as u32 + 1), Str(interface), U(*version)]);
            }
            c.turn();
            (c, comp)
        }
    }

    /// The compositor tells the client what the clipboard holds, as it
    /// does when the window gets the keyboard: a new `wl_data_offer` with
    /// the id `offer`, its types, and `wl_data_device.selection`.
    fn offer_selection(c: &mut Client, comp: &Compositor, offer: u32, types: &[&str]) {
        let device = c.id(c.p.data_device);
        comp.event(device, 0, &[U(offer)]);
        for t in types {
            comp.event(offer, 0, &[Str(t)]);
        }
        comp.event(device, 5, &[U(offer)]);
        c.turn();
    }

    /// The window gets the keyboard (`wl_keyboard.enter`, no keys held).
    fn give_keyboard(c: &mut Client, comp: &Compositor) {
        comp.event(c.id(c.p.keyboard), 1, &[U(1), U(c.id(c.p.surface)), Array(&[])]);
        c.turn();
    }

    /// Sound, and pinned: a key comes before its text (things that bite,
    /// 11), Shift is in the text and not in the key, the keypad is Home
    /// without Num Lock and types with it (D-109, which was "written and
    /// not run" on Wayland), and the keyboard's coming and going is the
    /// focus (D-108).
    #[test]
    fn a_key_is_told_before_its_text_and_the_keypad_follows_num_lock() {
        alone("a_key_is_told_before_its_text_and_the_keypad_follows_num_lock", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, KEYBOARD);
            c.keymap(&comp, "us", "");
            let (kbd, surface) = (c.id(c.p.keyboard), c.id(c.p.surface));
            let key = |code: u32, down: bool| comp.event(kbd, 3, &[U(0), U(0), U(code), U(down as u32)]);
            let modifiers = |held: u32, locked: u32| comp.event(kbd, 4, &[U(0), U(held), U(0), U(locked), U(0)]);

            give_keyboard(&mut c, &comp);
            key(KEY_A, true);
            key(KEY_A, false);
            c.turn();
            assert_eq!(c.told(), ["focus true", "down A", "char a", "up A"]);

            modifiers(1, 0); // Shift
            key(KEY_A, true);
            key(KEY_A, false);
            modifiers(0, 0);
            c.turn();
            assert_eq!(c.told(), ["down A", "char A", "up A"]);

            key(KEY_KP7, true);
            key(KEY_KP7, false);
            modifiers(0, 0x10); // Num Lock (Mod2) locked
            key(KEY_KP7, true);
            key(KEY_KP7, false);
            c.turn();
            assert_eq!(c.told(), ["down Home", "up Home", "down Kp7", "char 7", "up Kp7"]);

            comp.event(kbd, 2, &[U(0), U(surface)]);
            c.turn();
            assert_eq!(c.told(), ["focus false"]);
        });
    }

    /// The loop reads the repeat timer after it has dispatched the
    /// display's events (`poll_new_event`). A key's release among those
    /// events disarms the timer, which also clears its count, and the
    /// timer is a blocking descriptor: the read then waits for an expiry
    /// that never comes, and the window is dead. It takes a release that
    /// arrives in the same turn as a repeat: with the loop drawing every
    /// vsync that is a third to a half of all releases of a repeating key.
    #[test]
    fn a_key_released_as_it_repeats_does_not_stop_the_loop() {
        alone("a_key_released_as_it_repeats_does_not_stop_the_loop", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, KEYBOARD);
            c.keymap(&comp, "us", "");
            let kbd = c.id(c.p.keyboard);
            comp.event(kbd, 5, &[I(50), I(30)]); // repeat_info: 50 a second after 30 ms
            give_keyboard(&mut c, &comp);
            comp.event(kbd, 3, &[U(0), U(0), U(KEY_A), U(1)]);
            c.turn();
            assert_eq!(c.told(), ["focus true", "down A", "char a"]);

            // The key is held until it repeats; then its release and a
            // repeat are both there when the loop comes round.
            std::thread::sleep(Duration::from_millis(100));
            comp.event(kbd, 3, &[U(0), U(100), U(KEY_A), U(0)]);
            c.turn();
            assert_eq!(c.told().last().map(String::as_str), Some("up A"));
        });
    }

    /// When the keyboard leaves while a key repeats (its release goes to
    /// the other window), the repeats stop but the timer runs on: a loop
    /// that waits is woken at the repeat rate for nothing, until the next
    /// key is pressed and released here.
    #[test]
    fn the_repeat_timer_stops_when_the_keyboard_leaves() {
        alone("the_repeat_timer_stops_when_the_keyboard_leaves", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, KEYBOARD);
            c.keymap(&comp, "us", "");
            let (kbd, surface) = (c.id(c.p.keyboard), c.id(c.p.surface));
            comp.event(kbd, 5, &[I(50), I(30)]);
            give_keyboard(&mut c, &comp);
            comp.event(kbd, 3, &[U(0), U(0), U(KEY_A), U(1)]);
            comp.event(kbd, 2, &[U(0), U(surface)]);
            c.turn();
            let mut timer = new_itimerspec();
            // SAFETY: the context's own descriptor and a live itimerspec.
            unsafe { libc::timerfd_gettime(c.p.keyboard_context.timerfd, &mut timer) };
            let armed = timer.it_value.tv_sec != 0 || timer.it_value.tv_nsec != 0;
            assert!(
                !armed,
                "the keyboard left, and the repeat timer still fires every {} ns",
                timer.it_interval.tv_nsec
            );
        });
    }

    /// A compositor sends `wl_seat.capabilities` again whenever the seat's
    /// devices change, with everything the seat still has. The handler
    /// makes a new `wl_keyboard` and `wl_pointer` each time and keeps the
    /// old ones, with their listeners: compositors send input to every
    /// such object of the focused client (wlroots, weston), so after a
    /// touch screen or a second kind of device is plugged in every key
    /// types twice and every click is two.
    #[test]
    fn a_seat_that_tells_its_capabilities_again_has_one_keyboard() {
        alone("a_seat_that_tells_its_capabilities_again_has_one_keyboard", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, POINTER | KEYBOARD);
            c.keymap(&comp, "us", "");
            let first = c.id(c.p.keyboard);
            give_keyboard(&mut c, &comp);
            assert_eq!(c.told(), ["focus true"]);
            c.flush();
            comp.requests(100);

            // A touch screen appears: the keyboard and the pointer stay.
            c.seat(&comp, POINTER | KEYBOARD | TOUCH);
            c.flush();
            let released = comp.requests(100).iter().any(|r| r.object == first && r.opcode == 0);
            let now = c.id(c.p.keyboard);
            let mut keyboards = vec![now];
            if now != first && !released {
                keyboards.push(first);
            }
            // The key goes to every wl_keyboard the client holds.
            for k in &keyboards {
                comp.event(*k, 3, &[U(0), U(0), U(KEY_A), U(1)]);
            }
            c.turn();
            assert_eq!(
                c.told(),
                ["down A", "char a"],
                "one key press, with {} wl_keyboard objects alive",
                keyboards.len()
            );
        });
    }

    /// `wl_pointer.enter` says where the pointer is. The handler drops
    /// that, so a click before the pointer moves (a window that opens
    /// under the pointer, or comes to it with a workspace) is told with
    /// the position of the last motion: (0, 0) in a new window.
    #[test]
    fn a_click_right_after_the_pointer_enters_is_where_the_pointer_is() {
        alone("a_click_right_after_the_pointer_enters_is_where_the_pointer_is", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, POINTER);
            let (pointer, surface) = (c.id(c.p.pointer_context.pointer), c.id(c.p.surface));
            comp.event(pointer, 0, &[U(1), U(surface), Fixed(40.0), Fixed(30.0)]);
            comp.event(pointer, 3, &[U(2), U(0), U(272), U(1)]); // BTN_LEFT, pressed
            c.turn();
            assert_eq!(c.told(), ["button true"]);
            // `run` tells a button with this position.
            assert_eq!(c.p.pointer_context.position, (40.0, 30.0));
        });
    }

    /// `window::clipboard_get` holds the display's lock while the backend
    /// waits for the compositor (`data_offer_receive`: a roundtrip, which
    /// dispatches whatever else arrived). `pointer_handle_motion` takes
    /// the same lock: a paste while the pointer moves over the window
    /// waits for itself, for ever. The first paste here, with the pointer
    /// still, shows the test's compositor is one a paste works against.
    #[test]
    fn a_paste_while_the_pointer_moves_ends() {
        alone("a_paste_while_the_pointer_moves_ends", || {
            let (mut c, comp) = connect(CLIPBOARD_GLOBALS);
            c.seat(&comp, POINTER | KEYBOARD);
            c.start();
            let (pointer, surface) = (c.id(c.p.pointer_context.pointer), c.id(c.p.surface));
            comp.event(pointer, 0, &[U(1), U(surface), Fixed(10.0), Fixed(10.0)]);
            offer_selection(&mut c, &comp, SERVER_ID, &["UTF8_STRING"]);
            let mut pastes = 0;
            comp.serve(move |comp, r| {
                if r.object == SERVER_ID && r.opcode == 1 {
                    // wl_data_offer.receive: the owner writes and closes.
                    pastes += 1;
                    let fd = comp.fds.pop_front().expect("receive comes with a descriptor");
                    // SAFETY: the descriptor the client sent; a live slice.
                    unsafe {
                        libc::write(fd, b"pasted".as_ptr().cast(), 6);
                        libc::close(fd);
                    }
                } else if r.is_sync() {
                    if pastes == 2 {
                        // The pointer moved since the client last read.
                        comp.event(pointer, 2, &[U(0), Fixed(11.0), Fixed(10.0)]);
                    }
                    comp.done(r);
                }
            });
            assert_eq!(crate::window::clipboard_get().as_deref(), Some("pasted"));
            assert_eq!(crate::window::clipboard_get().as_deref(), Some("pasted"));
        });
    }

    /// The compositor of the clipboard tests below: it makes what the
    /// client sets the selection, offers it back to the client as it
    /// offers it to anyone, and passes a `receive` on to the owner (the
    /// client itself). `offered` counts the selections it has announced.
    fn clipboard_compositor(c: &Client, comp: Compositor, offered: Arc<AtomicU32>) {
        let (device, manager) = (c.id(c.p.data_device), c.id(c.p.data_device_manager));
        let (mut source, mut offer) = (0, SERVER_ID - 1);
        let mut types: Vec<String> = Vec::new();
        comp.serve(move |comp, r| {
            if r.object == manager && r.opcode == 0 {
                source = r.word(0); // create_data_source
                types.clear();
            } else if r.object == source && r.opcode == 0 {
                types.push(r.string(0).0); // wl_data_source.offer
            } else if r.object == device && r.opcode == 1 {
                offer += 1; // set_selection
                comp.event(device, 0, &[U(offer)]);
                for t in &types {
                    comp.event(offer, 0, &[Str(t)]);
                }
                comp.event(device, 5, &[U(offer)]);
                offered.fetch_add(1, Ordering::SeqCst);
            } else if r.object == offer && r.opcode == 1 {
                // receive: wl_data_source.send to the owner, with the pipe.
                let fd = comp.fds.pop_front().expect("receive comes with a descriptor");
                comp.event(source, 1, &[Str(&r.string(0).0), Fd(fd)]);
                // SAFETY: the compositor's copy of the descriptor.
                unsafe { libc::close(fd) };
            } else if r.is_sync() {
                comp.done(r);
            }
        });
    }

    /// Copies `text` and waits until the compositor has made it the
    /// selection (its `nth`) and the client has heard so.
    fn copy(c: &mut Client, offered: &AtomicU32, nth: u32, text: &str) {
        crate::window::clipboard_set(text);
        c.flush();
        let end = Instant::now() + Duration::from_secs(3);
        while offered.load(Ordering::SeqCst) < nth {
            assert!(Instant::now() < end, "the compositor saw no set_selection");
            std::thread::sleep(Duration::from_millis(5));
        }
        c.turn();
    }

    /// What patter copies and pastes back into itself goes through the
    /// compositor and comes back as `wl_data_source.send` with the pipe
    /// the paste reads from, inside the paste's own roundtrip. The handler
    /// writes the whole text with one blocking `write`; nobody reads the
    /// pipe until the handler returns, and a pipe holds 64 KiB. A line
    /// pastes back; a selection above 64 KiB hangs patter for good.
    #[test]
    fn a_large_selection_pastes_back_into_the_window_that_owns_it() {
        alone("a_large_selection_pastes_back_into_the_window_that_owns_it", || {
            let (mut c, comp) = connect(CLIPBOARD_GLOBALS);
            c.seat(&comp, KEYBOARD);
            c.start();
            give_keyboard(&mut c, &comp);
            let offered = Arc::new(AtomicU32::new(0));
            clipboard_compositor(&c, comp, offered.clone());

            copy(&mut c, &offered, 1, "a line");
            assert_eq!(crate::window::clipboard_get().as_deref(), Some("a line"));

            let big = "0123456789abcdef".repeat(100 * 1024 / 16);
            copy(&mut c, &offered, 2, &big);
            assert_eq!(crate::window::clipboard_get().map(|s| s.len()), Some(big.len()));
        });
    }

    /// Text on the Wayland clipboard is "text/plain;charset=utf-8" (and
    /// "text/plain"); "UTF8_STRING" is X11's name, which GTK and some
    /// terminals offer besides and Qt does not. patter offers only
    /// "UTF8_STRING": a Qt program (all of KDE) sees no text to paste.
    #[test]
    fn a_copy_is_offered_as_the_text_types_wayland_programs_ask_for() {
        alone("a_copy_is_offered_as_the_text_types_wayland_programs_ask_for", || {
            let (mut c, mut comp) = connect(CLIPBOARD_GLOBALS);
            c.seat(&comp, KEYBOARD);
            c.start();
            give_keyboard(&mut c, &comp);
            c.flush();
            comp.requests(100);
            crate::window::clipboard_set("copied");
            c.flush();
            let requests = comp.requests(200);
            let manager = c.id(c.p.data_device_manager);
            let source = requests.iter().find(|r| r.object == manager && r.opcode == 0).expect("a data source").word(0);
            let types: Vec<String> =
                requests.iter().filter(|r| r.object == source && r.opcode == 0).map(|r| r.string(0).0).collect();
            assert!(types.iter().any(|t| t == "text/plain;charset=utf-8"), "offered only as {:?}", types);
        });
    }

    /// And the other way: patter asks every clipboard owner for
    /// "UTF8_STRING" without looking at the types the offer named
    /// (`wl_data_offer.offer`, which has no handler). An owner that offers
    /// text as Wayland programs do, and not under X11's name, gives
    /// nothing (it closes the pipe, or the compositor does): a paste from
    /// a Qt program is empty.
    #[test]
    fn a_paste_asks_for_a_type_the_owner_offers() {
        alone("a_paste_asks_for_a_type_the_owner_offers", || {
            let (mut c, comp) = connect(CLIPBOARD_GLOBALS);
            c.seat(&comp, KEYBOARD);
            c.start();
            const TYPES: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];
            offer_selection(&mut c, &comp, SERVER_ID, &TYPES);
            comp.serve(|comp, r| {
                if r.object == SERVER_ID && r.opcode == 1 {
                    let fd = comp.fds.pop_front().expect("receive comes with a descriptor");
                    // SAFETY: the descriptor the client sent; a live slice.
                    unsafe {
                        if TYPES.contains(&r.string(0).0.as_str()) {
                            libc::write(fd, b"from Kate".as_ptr().cast(), 9);
                        }
                        libc::close(fd);
                    }
                } else if r.is_sync() {
                    comp.done(r);
                }
            });
            assert_eq!(crate::window::clipboard_get().as_deref(), Some("from Kate"));
        });
    }

    /// The paste reads the pipe until its end, on the event thread, with
    /// the display's lock held and no limit of time or size. An owner that
    /// is stopped, busy, or simply never closes its end freezes patter.
    #[test]
    fn a_paste_from_an_owner_that_never_answers_ends() {
        alone("a_paste_from_an_owner_that_never_answers_ends", || {
            let (mut c, comp) = connect(CLIPBOARD_GLOBALS);
            c.seat(&comp, KEYBOARD);
            c.start();
            offer_selection(&mut c, &comp, SERVER_ID, &["UTF8_STRING"]);
            comp.serve(|comp, r| {
                // receive: the owner holds the pipe and writes nothing.
                if r.is_sync() {
                    comp.done(r);
                }
            });
            assert_eq!(crate::window::clipboard_get(), None);
        });
    }

    /// `run` asks for the data device with whatever seat it has after two
    /// dispatches. With no seat (a compositor without input devices; a
    /// seat announced a moment later) the request carries a null object:
    /// libwayland marks the display as failed, and the loop's first turn
    /// panics ("Wayland display error with code 22").
    #[test]
    fn a_compositor_without_a_seat_is_no_fatal_error() {
        alone("a_compositor_without_a_seat_is_no_fatal_error", || {
            let (mut c, _comp) = connect(&[("wl_compositor", 4), ("wl_data_device_manager", 3)]);
            c.start();
            assert_eq!(c.error(), 0, "the display's error after `init_data_device` (22 is EINVAL)");
        });
    }

    /// And without `wl_data_device_manager` the request goes to a null
    /// proxy: a null read inside libwayland.
    #[test]
    fn a_compositor_without_a_data_device_manager_is_no_crash() {
        alone("a_compositor_without_a_data_device_manager_is_no_crash", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, POINTER | KEYBOARD);
            c.start();
            assert_eq!(c.error(), 0);
        });
    }

    /// `init_pointer_context` asks the cursor-shape manager for the shape
    /// device of a pointer that need not be there: a seat with a keyboard
    /// and a touch screen and no mouse (a tablet, a phone), or a seat
    /// whose capabilities have not arrived after `run`'s two dispatches.
    /// The null pointer is a fatal error of the display, as above.
    #[test]
    fn a_seat_without_a_pointer_is_no_fatal_error_where_cursor_shapes_exist() {
        alone("a_seat_without_a_pointer_is_no_fatal_error_where_cursor_shapes_exist", || {
            let (mut c, comp) = connect(&[
                ("wl_compositor", 4),
                ("wl_seat", 7),
                ("wl_data_device_manager", 3),
                ("wp_cursor_shape_manager_v1", 1),
            ]);
            c.seat(&comp, KEYBOARD | TOUCH);
            c.start();
            assert_eq!(c.error(), 0, "the display's error after `init_pointer_context` (22 is EINVAL)");
        });
    }

    /// A keymap xkbcommon cannot compile gives a null keymap, which
    /// `keyboard_handle_keymap` hands straight to
    /// `xkb_keymap_mod_get_index` and `xkb_state_new`: a null read. (The
    /// compositor's xkbcommon may be newer than the one patter loads.)
    #[test]
    fn a_keymap_that_does_not_compile_is_no_crash() {
        alone("a_keymap_that_does_not_compile_is_no_crash", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, KEYBOARD);
            c.keymap_text(&comp, b"xkb_keymap { not a keymap };\0");
            give_keyboard(&mut c, &comp);
            assert_eq!(c.told(), ["focus true"]);
        });
    }

    /// There is no compose: no `xkb_compose` in the bindings, and the text
    /// of a key is `xkb_keysym_to_utf32` of its keysym. A dead key types
    /// nothing and is forgotten: on "US international" and on most
    /// European layouts the accent keys are dead, and é comes out as e.
    /// (The X11 backend composes, through Xlib.)
    #[test]
    fn a_dead_key_and_a_letter_type_the_accented_letter() {
        alone("a_dead_key_and_a_letter_type_the_accented_letter", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, KEYBOARD);
            c.keymap(&comp, "us", "intl");
            let kbd = c.id(c.p.keyboard);
            give_keyboard(&mut c, &comp);
            for code in [KEY_APOSTROPHE, KEY_E] {
                comp.event(kbd, 3, &[U(0), U(0), U(code), U(1)]);
                comp.event(kbd, 3, &[U(0), U(0), U(code), U(0)]);
            }
            c.turn();
            let typed: String = c.told().iter().filter_map(|t| t.strip_prefix("char ")).collect();
            assert_eq!(typed, "é", "typed with dead_acute, then e");
        });
    }

    /// The loop flushes, then dispatches what is already queued, then
    /// waits (`poll_new_event`). Events are queued without the loop's
    /// doing while Mesa waits for a frame inside `eglSwapBuffers` (it
    /// reads the connection for its own queue). What their handlers send
    /// is then not flushed before the wait: a ping read that way is
    /// answered only when something else wakes the loop, and to the
    /// compositor the window is not responding. (The same turn does not
    /// look at `quit_requested` either before it waits: a close read that
    /// way waits for the next event.)
    #[test]
    fn a_ping_found_in_the_queue_is_answered_before_the_loop_waits() {
        alone("a_ping_found_in_the_queue_is_answered_before_the_loop_waits", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4), ("xdg_wm_base", 6)]);
            crate::native::wake::init();
            c.flush();
            comp.requests(100);
            let base = c.id(c.p.xdg_wm_base);
            comp.event(base, 0, &[U(77)]);
            // As Mesa does in eglSwapBuffers: read the connection for
            // another queue. The ping is now in the default queue.
            // SAFETY: libwayland's reading protocol, on a live display.
            unsafe {
                let queue = (c.p.client.wl_display_create_queue)(c.p.display);
                assert_eq!((c.p.client.wl_display_prepare_read_queue)(c.p.display, queue), 0);
                (c.p.client.wl_display_read_events)(c.p.display);
            }
            let watcher = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                let pong = comp.requests(0).iter().any(|r| r.object == base && r.opcode == 3 && r.word(0) == 77);
                crate::native::wake::nudge();
                pong
            });
            // The loop's wait (`blocking_event_loop`).
            // SAFETY: the payload is set up as `run` sets it up.
            unsafe { c.p.poll_new_event(None) };
            assert!(watcher.join().unwrap(), "no pong reached the compositor while the loop waited (0.4 s)");
        });
    }

    /// A compositor without `zxdg_decoration_manager_v1` (GNOME), with
    /// what libdecor's plugins ask for.
    const GNOME: &[(&str, u32)] = &[("wl_compositor", 4), ("wl_subcompositor", 1), ("wl_shm", 1), ("xdg_wm_base", 6)];

    /// `Decorations::new` as `run` calls it, against a compositor that
    /// answers libdecor: every registry it makes is told the globals, and
    /// every sync is done. True if libdecor is there and `run`'s
    /// `assert!(!display.xdg_toplevel.is_null())` would hold.
    fn decorated_by_libdecor() -> Option<bool> {
        let (mut c, comp) = connect(GNOME);
        comp.serve(|comp, r| {
            if r.object == 1 && r.opcode == 1 {
                // wl_display.get_registry
                for (name, (interface, version)) in GNOME.iter().enumerate() {
                    comp.event(r.word(0), 0, &[U(name as u32 + 1), Str(interface), U(*version)]);
                }
            } else if r.is_sync() {
                comp.done(r);
            }
        });
        let conf = crate::conf::Conf::default();
        c.p.decorations = decorations::Decorations::new(&mut c.p, &conf);
        if !matches!(c.p.decorations, decorations::Decorations::LibDecor { .. }) {
            eprintln!("libdecor is not installed: nothing to check");
            return None;
        }
        Some(!c.p.xdg_toplevel.is_null())
    }

    /// Sound, and pinned, though by luck: `Decorations::new` takes the
    /// window's `xdg_toplevel` from libdecor right after
    /// `libdecor_decorate`, and libdecor makes it there only if its own
    /// first sync is done by then (`init_done`). It is, because libdecor's
    /// cairo and GTK plugins do a roundtrip when they are loaded. (The GTK
    /// plugin refuses any thread but the main one, so this is the cairo
    /// plugin.)
    #[test]
    fn a_window_decorated_by_libdecor_has_its_toplevel() {
        alone("a_window_decorated_by_libdecor_has_its_toplevel", || {
            assert_ne!(decorated_by_libdecor(), Some(false), "libdecor_frame_get_xdg_toplevel gave null");
        });
    }

    /// Without a plugin it can load (the library installed without them:
    /// they are packages of their own on Debian and Ubuntu; or a plugin
    /// that fails) libdecor falls back on "no decorations", which does no
    /// roundtrip: the toplevel is made later, `Decorations::new` gets
    /// null, and `run` asserts that it is not. patter does not start where
    /// it should start without a title bar.
    #[test]
    fn a_libdecor_without_plugins_still_gives_a_window() {
        alone("a_libdecor_without_plugins_still_gives_a_window", || {
            let empty = std::env::temp_dir().join(format!("patter-wayland-test-no-plugins-{}", std::process::id()));
            std::fs::create_dir_all(&empty).unwrap();
            // SAFETY: `alone` runs this test by itself in a process of its own,
            // and no other thread is running yet that could read the
            // environment.
            unsafe { std::env::set_var("LIBDECOR_PLUGIN_DIR", &empty) };
            let has_toplevel = decorated_by_libdecor();
            let _ = std::fs::remove_dir(&empty);
            // `run`: assert!(!display.xdg_toplevel.is_null())
            assert_ne!(has_toplevel, Some(false), "libdecor_frame_get_xdg_toplevel gave null");
        });
    }

    /// libdecor reads its callbacks from the struct the application
    /// hands it, for as long as the frame lives. Its struct has a fourth
    /// callback (`dismiss_popup`, called without a null check) and ten
    /// reserved slots, one of which later versions read as `bounds` (if
    /// not null, on every `configure_bounds`); the struct here ends after
    /// the third, so libdecor reads whatever static follows it.
    #[test]
    fn libdecors_callback_structs_are_as_long_as_libdecors() {
        use extensions::libdecor::{libdecor_frame_interface, libdecor_interface};
        let pointer = std::mem::size_of::<usize>();
        // libdecor.h (0.2.5): configure, close, commit, dismiss_popup, reserved0 to reserved9.
        assert_eq!(std::mem::size_of::<libdecor_frame_interface>(), 14 * pointer);
        // error, reserved0 to reserved9.
        assert_eq!(std::mem::size_of::<libdecor_interface>(), 11 * pointer);
    }

    /// `Conf::sample_count` is 1 by default ("no multisampling"), and
    /// `create_egl_context` hands it to `eglChooseConfig` as
    /// `EGL_SAMPLES, 1`. EGL matches that attribute as "at least", and a
    /// config without multisampling has `EGL_SAMPLES` 0: every plain
    /// config is excluded. The window gets a multisampled framebuffer
    /// (several samples a pixel to store and to resolve at every frame,
    /// for a picture that is all pixel-aligned rectangles), or, where the
    /// driver has no such config, none at all: the known panic on zero
    /// configs. Wayland always comes this way.
    ///
    /// EGL here is Mesa's software renderer on the test's compositor
    /// (`wl_shm` is all it needs).
    #[test]
    fn a_window_that_asks_for_no_multisampling_gets_a_config_without_it() {
        alone("a_window_that_asks_for_no_multisampling_gets_a_config_without_it", || {
            const GLOBALS: &[(&str, u32)] = &[("wl_compositor", 4), ("wl_shm", 1)];
            // SAFETY: `alone` runs this test by itself in a process of its own,
            // and no other thread is running yet that could read the
            // environment.
            unsafe { std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1") };
            let (c, comp) = connect(GLOBALS);
            let mut registries: Vec<u32> = Vec::new();
            comp.serve(move |comp, r| {
                if r.object == 1 && r.opcode == 1 {
                    // wl_display.get_registry (Mesa's own)
                    registries.push(r.word(0));
                    for (name, (interface, version)) in GLOBALS.iter().enumerate() {
                        comp.event(r.word(0), 0, &[U(name as u32 + 1), Str(interface), U(*version)]);
                    }
                } else if registries.contains(&r.object) && r.opcode == 0 {
                    // wl_registry.bind: a wl_shm tells its formats.
                    let (interface, next) = r.string(1);
                    if interface == "wl_shm" {
                        comp.event(r.word(next + 1), 0, &[U(0)]); // argb8888
                        comp.event(r.word(next + 1), 0, &[U(1)]); // xrgb8888
                    }
                } else if r.is_sync() {
                    comp.done(r);
                }
            });
            // SAFETY: EGL's calls as egl.h declares them, on the display
            // and config `create_egl_context` returned.
            unsafe {
                let mut libegl = match egl::LibEgl::try_load() {
                    Ok(libegl) => libegl,
                    Err(_) => return,
                };
                let asked = crate::conf::Conf::default().sample_count;
                let (_, config, display) = egl::create_egl_context(&mut libegl, c.p.display as *mut _, false, asked)
                    .expect("EGL on a compositor that has wl_shm");
                let mut samples = -1;
                assert_eq!((libegl.eglGetConfigAttrib)(display, config, egl::EGL_SAMPLES as _, &mut samples), 1);
                assert_eq!(samples, 0, "EGL_SAMPLES of the config chosen for sample_count {}", asked);
            }
        });
    }

    /// An output that is announced after the window is up (a monitor
    /// plugged in, a laptop docked) has its scale written into the
    /// window's size and scale, whether or not the window is on it, and
    /// nothing else follows: no resize is told, the surface keeps its
    /// buffer scale and the EGL window its size. From then on the
    /// application draws for a size the window does not have, and pointer
    /// positions are multiplied by a scale the surface does not have.
    #[test]
    fn an_output_announced_later_does_not_change_the_window_behind_its_back() {
        alone("an_output_announced_later_does_not_change_the_window_behind_its_back", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            let (registry, surface) = (c.id(c.p.registry), c.id(c.p.surface));
            c.flush();
            comp.requests(100);
            assert_eq!((crate::window::screen_size(), crate::window::dpi_scale()), ((800.0, 600.0), 1.0));

            comp.event(registry, 0, &[U(50), Str("wl_output"), U(4)]);
            c.turn();
            c.flush();
            let output = bound(&comp.requests(100), registry, "wl_output").expect("the output is bound");
            comp.event(output, 3, &[I(2)]); // scale
            comp.event(output, 2, &[]); // done
            c.turn();
            // A frame is drawn for the new size. (The surface hears of a
            // scale with the first buffer drawn at it, as `run` does before
            // its swap: sent with the commit before it, the scale would
            // meet the old buffer, and a buffer whose size is no multiple
            // of the scale is a protocol error that ends the connection.
            // The review's test looked before any frame.)
            // SAFETY: the payload is set up as `run` sets it up.
            unsafe { c.p.before_swap() };
            c.flush();

            let scaled = comp.requests(100).iter().any(|r| r.object == surface && r.opcode == 8);
            let told = c.told();
            let (size, scale) = (crate::window::screen_size(), crate::window::dpi_scale());
            let unchanged = size == (800.0, 600.0) && scale == 1.0;
            let followed = scaled && told.iter().any(|t| t.starts_with("resize"));
            assert!(
                unchanged || followed,
                "the window is now {:?} at scale {}; set_buffer_scale sent: {}; the application was told {:?}",
                size,
                scale,
                scaled,
                told
            );
        });
    }

    /// F12, seen under sway once there was one (and by reading before):
    /// with a swap interval of 1 Mesa waited in `eglSwapBuffers` for the
    /// compositor to ask for the next frame, which it does not ask of a
    /// window it does not show. Hidden on another workspace, the window
    /// answered nothing, its close included, until it was shown again.
    /// The window now asks for the compositor's word itself, with each
    /// frame it shows, and does not wait for it anywhere but in `poll`.
    #[test]
    fn a_frame_shown_asks_for_the_next_and_the_answer_lets_one_be_shown() {
        alone("a_frame_shown_asks_for_the_next_and_the_answer_lets_one_be_shown", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4)]);
            let surface = c.id(c.p.surface);
            c.flush();
            comp.requests(100);
            assert_eq!(c.p.plan(true), (Frame::Present, Some(Duration::ZERO)), "an update with nothing asked yet");

            // SAFETY: the payload is set up as `run` sets it up.
            unsafe { c.p.before_swap() };
            c.flush();
            let frames: Vec<u32> =
                comp.requests(100).iter().filter(|r| r.object == surface && r.opcode == 3).map(|r| r.word(0)).collect();
            assert_eq!(frames.len(), 1, "one wl_surface.frame with the frame shown");
            assert!(c.p.frame_waited_since.is_some());
            assert_eq!(c.p.plan(false).0, Frame::Not, "no frame is shown before the compositor asks");

            // A second swap before the answer asks for nothing more.
            // SAFETY: as above.
            unsafe { c.p.before_swap() };
            c.flush();
            assert!(!comp.requests(100).iter().any(|r| r.object == surface && r.opcode == 3));

            comp.event(frames[0], 0, &[U(1234)]); // wl_callback.done
            c.turn();
            assert!(c.p.frame_waited_since.is_none() && c.p.frame_callback.is_null());
            assert_eq!(c.p.plan(false).0, Frame::Present, "the compositor asked: a frame is shown");
            assert_eq!(c.error(), 0);
        });
    }

    /// The loop's choice, by hand from what it is for: a frame is shown
    /// when the compositor has asked for one and there is something to
    /// show; one the application asks for while the compositor has not
    /// asked for `FRAME_STALL` is drawn unseen, and shown at the next ask;
    /// and the loop waits in `poll`, never in EGL, as long as it can.
    #[test]
    fn the_loop_draws_when_asked_and_waits_otherwise() {
        let zero = Some(Duration::ZERO);
        let ms = |n| Some(Duration::from_millis(n));
        // Asked (or never asked): a waiting loop shows what it has to.
        assert_eq!(plan(true, false, false, None), (Frame::Not, None));
        assert_eq!(plan(true, true, false, None), (Frame::Present, zero));
        assert_eq!(plan(true, false, true, None), (Frame::Present, zero), "a frame drawn unseen is shown");
        // A loop that does not wait shows a frame every time it is asked.
        assert_eq!(plan(false, false, false, None), (Frame::Present, zero));
        // Not asked yet: nothing is shown; an update waits for the ask, and
        // no longer than the stall; without one the loop waits for events.
        assert_eq!(plan(true, false, false, ms(5)), (Frame::Not, None));
        assert_eq!(plan(false, false, false, ms(5)), (Frame::Not, None), "no spinning between frames");
        assert_eq!(plan(true, true, false, ms(30)), (Frame::Not, ms(70)));
        assert_eq!(plan(false, true, true, ms(99)), (Frame::Not, ms(1)));
        // Out of sight: drawn unseen.
        assert_eq!(plan(true, true, false, ms(100)), (Frame::Unseen, zero));
        assert_eq!(plan(false, true, true, ms(5000)), (Frame::Unseen, zero));
        assert_eq!(plan(true, false, true, ms(5000)), (Frame::Not, None), "an unseen frame waits to be shown");
    }

    /// A toplevel's states in a configure's array.
    fn states(states: &[u32]) -> Vec<u8> {
        states.iter().flat_map(|s| s.to_ne_bytes()).collect()
    }

    /// `window::set_window_size` was ignored on Wayland: patter asks it
    /// once, to bring a window that opened before its scale was known to
    /// the grid asked for. A window whose size is its own (floating) takes
    /// the size, in the pixels the application draws (as on X11), told as
    /// a configure's would be; one the compositor holds to its size
    /// (maximized, fullscreen, tiled, resized by hand) keeps it. The tiled
    /// states need `xdg_wm_base` at version 2.
    #[test]
    fn a_size_asked_for_is_taken_unless_the_compositor_holds_the_window_to_its_own() {
        use extensions::xdg_shell::*;
        alone("a_size_asked_for_is_taken_unless_the_compositor_holds_the_window_to_its_own", || {
            let (mut c, mut comp) =
                connect(&[("wl_compositor", 4), ("xdg_wm_base", 6), ("zxdg_decoration_manager_v1", 1)]);
            c.p.decorations = decorations::Decorations::new(&mut c.p, &crate::conf::Conf::default());
            c.flush();
            let registry = c.id(c.p.registry);
            assert_eq!(bound_version(&comp.requests(100), registry, "xdg_wm_base"), Some(2));
            let toplevel = c.id(c.p.xdg_toplevel);
            let configure = |c: &mut Client, width: i32, height: i32, held: &[u32]| {
                comp.event(toplevel, 0, &[I(width), I(height), Array(&states(held))]);
                c.turn();
                c.told()
            };
            let ask = |c: &mut Client, width: u32, height: u32| {
                // SAFETY: the payload is set up as `run` sets it up.
                unsafe { c.p.set_window_size(width, height) };
                c.told()
            };

            assert_eq!(configure(&mut c, 800, 600, &[XDG_TOPLEVEL_STATE_ACTIVATED]), ["resize 800 600"]);
            assert_eq!(ask(&mut c, 1000, 700), ["resize 1000 700"]);
            assert_eq!(crate::window::screen_size(), (1000.0, 700.0));
            assert_eq!(ask(&mut c, 1000, 700), Vec::<String>::new(), "the size it has");

            for held in [
                XDG_TOPLEVEL_STATE_MAXIMIZED,
                XDG_TOPLEVEL_STATE_FULLSCREEN,
                XDG_TOPLEVEL_STATE_RESIZING,
                XDG_TOPLEVEL_STATE_TILED_LEFT,
                XDG_TOPLEVEL_STATE_TILED_RIGHT,
                XDG_TOPLEVEL_STATE_TILED_TOP,
                XDG_TOPLEVEL_STATE_TILED_BOTTOM,
            ] {
                assert_eq!(configure(&mut c, 1280, 800, &[XDG_TOPLEVEL_STATE_ACTIVATED, held]), ["resize 1280 800"]);
                assert_eq!(ask(&mut c, 640, 480), Vec::<String>::new(), "state {}", held);
                assert_eq!(c.p.size, (1280, 800));
            }

            // Floating again: "the size is yours".
            assert_eq!(configure(&mut c, 0, 0, &[]), Vec::<String>::new());
            assert_eq!(ask(&mut c, 640, 480), ["resize 640 480"]);

            // At scale 2 the compositor's units are two pixels: 1001 by
            // 701 is 501 by 351 of them, a buffer of 1002 by 702.
            // SAFETY: as above.
            unsafe { c.p.resize(640, 480, 2) };
            c.told();
            assert_eq!(ask(&mut c, 1001, 701), ["resize 1002 702"]);
            assert_eq!(c.p.size, (501, 351));
            assert_eq!(c.error(), 0);
        });
    }

    /// The same where libdecor makes the toplevel (GNOME): the states come
    /// through libdecor's configuration, and libdecor is told the size
    /// asked for, so that the window's geometry it gives the compositor
    /// (and its frame, where it draws one) follows. libdecor without its
    /// plugins here, which still does both.
    #[test]
    fn a_size_asked_for_with_libdecor_is_libdecors_too() {
        use extensions::xdg_shell::*;
        alone("a_size_asked_for_with_libdecor_is_libdecors_too", || {
            let empty = std::env::temp_dir().join(format!("patter-wayland-test-no-plugins-{}", std::process::id()));
            std::fs::create_dir_all(&empty).unwrap();
            // SAFETY: `alone` runs this test by itself in a process of its
            // own, and no other thread is running yet that could read the
            // environment.
            unsafe { std::env::set_var("LIBDECOR_PLUGIN_DIR", &empty) };
            let (mut c, comp) = connect(GNOME);
            // Events from this thread, on the connection the thread below
            // reads: the geometries libdecor sets, by object.
            let sender = Compositor { fd: comp.fd, unread: Vec::new(), fds: VecDeque::new() };
            type Geometries = std::sync::Mutex<Vec<(u32, [u32; 4])>>;
            let geometries: Arc<Geometries> = Arc::default();
            let seen = geometries.clone();
            comp.serve(move |comp, r| {
                if r.object == 1 && r.opcode == 1 {
                    for (name, (interface, version)) in GNOME.iter().enumerate() {
                        comp.event(r.word(0), 0, &[U(name as u32 + 1), Str(interface), U(*version)]);
                    }
                } else if r.is_sync() {
                    comp.done(r);
                } else if r.opcode == 3 && r.body.len() == 16 {
                    // Perhaps xdg_surface.set_window_geometry (x, y, w, h).
                    seen.lock().unwrap().push((r.object, [r.word(0), r.word(1), r.word(2), r.word(3)]));
                }
            });
            c.p.decorations = decorations::Decorations::new(&mut c.p, &crate::conf::Conf::default());
            let _ = std::fs::remove_dir(&empty);
            let (libdecor, frame) = match &c.p.decorations {
                decorations::Decorations::LibDecor { libdecor, frame, .. } => (libdecor.clone(), *frame),
                _ => {
                    eprintln!("libdecor is not installed: nothing to check");
                    return;
                }
            };
            // SAFETY: libdecor's frame, live.
            let xdg_surface = c.id(unsafe { (libdecor.libdecor_frame_get_xdg_surface)(frame) });
            let toplevel = c.id(c.p.xdg_toplevel);
            let mut serial = 10;
            let mut configure = |c: &mut Client, width: i32, height: i32, held: &[u32]| {
                sender.event(toplevel, 0, &[I(width), I(height), Array(&states(held))]);
                serial += 1;
                sender.event(xdg_surface, 0, &[U(serial)]);
                c.turn();
                c.told()
            };
            let ask = |c: &mut Client, width: u32, height: u32| {
                // SAFETY: the payload is set up as `run` sets it up.
                unsafe { c.p.set_window_size(width, height) };
                c.told()
            };

            let maximized = [XDG_TOPLEVEL_STATE_ACTIVATED, XDG_TOPLEVEL_STATE_MAXIMIZED];
            assert_eq!(configure(&mut c, 900, 700, &maximized), ["resize 900 700"]);
            assert_eq!(ask(&mut c, 500, 350), Vec::<String>::new(), "maximized");
            let tiled = [XDG_TOPLEVEL_STATE_TILED_LEFT, XDG_TOPLEVEL_STATE_TILED_TOP];
            assert_eq!(configure(&mut c, 900, 700, &tiled), ["resize 900 700"]);
            assert_eq!(ask(&mut c, 500, 350), Vec::<String>::new(), "tiled");

            assert_eq!(configure(&mut c, 900, 700, &[XDG_TOPLEVEL_STATE_ACTIVATED]), ["resize 900 700"]);
            assert_eq!(ask(&mut c, 500, 350), ["resize 500 350"], "floating");
            c.flush();
            let told_libdecor = until(|| geometries.lock().unwrap().contains(&(xdg_surface, [0, 0, 500, 350])));
            assert!(told_libdecor, "the window's geometries: {:?}", geometries.lock().unwrap());
            assert_eq!(c.error(), 0);
        });
    }

    /// Waits up to a second for `done`.
    fn until(mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        done()
    }

    // wl_pointer's events, by opcode (wayland.xml).
    const POINTER_ENTER: u16 = 0;
    const POINTER_LEAVE: u16 = 1;
    const POINTER_MOTION: u16 = 2;
    const POINTER_AXIS: u16 = 4;
    const POINTER_FRAME: u16 = 5;
    const POINTER_AXIS_SOURCE: u16 = 6;
    const POINTER_AXIS_STOP: u16 = 7;
    const POINTER_AXIS_DISCRETE: u16 = 8;
    const POINTER_AXIS_VALUE120: u16 = 9;
    // wl_pointer.axis and wl_pointer.axis_source.
    const VERTICAL: u32 = 0;
    const HORIZONTAL: u32 = 1;
    const SOURCE_WHEEL: u32 = 0;
    const SOURCE_FINGER: u32 = 1;

    /// The seat has a pointer, and it is over the window; its id.
    fn pointer_over_window(c: &mut Client, comp: &Compositor) -> u32 {
        c.seat(comp, POINTER);
        let (pointer, surface) = (c.id(c.p.pointer_context.pointer), c.id(c.p.surface));
        comp.event(pointer, POINTER_ENTER, &[U(1), U(surface), Fixed(10.0), Fixed(10.0)]);
        c.turn();
        assert_eq!(c.told(), Vec::<String>::new());
        pointer
    }

    /// The wheel is told in notches, as on X11 (one a notch). A seat
    /// before version 5 says nothing of notches: its axis value is taken
    /// at ten a notch, what most compositors send for one (some send 15).
    #[test]
    fn the_wheel_of_a_seat_before_version_5_is_ten_a_notch() {
        alone("the_wheel_of_a_seat_before_version_5_is_ten_a_notch", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4), ("wl_seat", 4)]);
            c.flush();
            let registry = c.id(c.p.registry);
            assert_eq!(bound_version(&comp.requests(100), registry, "wl_seat"), Some(4));
            let pointer = pointer_over_window(&mut c, &comp);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(VERTICAL), Fixed(10.0)]);
            c.turn();
            assert_eq!(c.told(), ["wheel 0 -1"], "a notch down");
            comp.event(pointer, POINTER_AXIS, &[U(0), U(HORIZONTAL), Fixed(-15.0)]);
            c.turn();
            assert_eq!(c.told(), ["wheel -1.5 0"], "15 to the left");
        });
    }

    /// A seat of version 5 to 7 says how many notches the wheel turned
    /// (`axis_discrete`), with the axis value, in a frame of events. The
    /// notches are told, once the frame is over, whatever the value: a
    /// compositor that sends 15 a notch scrolled a notch and a half.
    /// (The seat was bound at version 4, which has neither.)
    #[test]
    fn the_wheel_counts_the_notches_of_axis_discrete() {
        alone("the_wheel_counts_the_notches_of_axis_discrete", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.flush();
            let registry = c.id(c.p.registry);
            assert_eq!(bound_version(&comp.requests(100), registry, "wl_seat"), Some(7));
            let pointer = pointer_over_window(&mut c, &comp);

            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_WHEEL)]);
            comp.event(pointer, POINTER_AXIS_DISCRETE, &[U(VERTICAL), I(1)]);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(VERTICAL), Fixed(15.0)]);
            c.turn();
            assert_eq!(c.told(), Vec::<String>::new(), "nothing before the frame ends");
            comp.event(pointer, POINTER_FRAME, &[]);
            c.turn();
            assert_eq!(c.told(), ["wheel 0 -1"], "a notch down, sent as 15");

            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_WHEEL)]);
            comp.event(pointer, POINTER_AXIS_DISCRETE, &[U(VERTICAL), I(-2)]);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(VERTICAL), Fixed(-30.0)]);
            comp.event(pointer, POINTER_AXIS_DISCRETE, &[U(HORIZONTAL), I(1)]);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(HORIZONTAL), Fixed(15.0)]);
            comp.event(pointer, POINTER_FRAME, &[]);
            c.turn();
            assert_eq!(c.told(), ["wheel 1 2"], "two notches up and one to the right, in one frame");
        });
    }

    /// From version 8 a wheel's turn is in 120ths of a notch
    /// (`axis_value120`; `axis_discrete` is no longer sent), so a wheel
    /// that counts finer than notches scrolls by parts of one. The seat is
    /// bound at 8 where the compositor has more: 9 adds an event the
    /// window has no use for.
    #[test]
    fn the_wheel_counts_the_notches_of_axis_value120() {
        alone("the_wheel_counts_the_notches_of_axis_value120", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4), ("wl_seat", 9)]);
            c.flush();
            let registry = c.id(c.p.registry);
            assert_eq!(bound_version(&comp.requests(100), registry, "wl_seat"), Some(8));
            let pointer = pointer_over_window(&mut c, &comp);

            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_WHEEL)]);
            comp.event(pointer, POINTER_AXIS_VALUE120, &[U(VERTICAL), I(120)]);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(VERTICAL), Fixed(15.0)]);
            comp.event(pointer, POINTER_FRAME, &[]);
            c.turn();
            assert_eq!(c.told(), ["wheel 0 -1"], "a notch down, sent as 15");

            // A wheel with eight steps a notch, turned two of them.
            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_WHEEL)]);
            comp.event(pointer, POINTER_AXIS_VALUE120, &[U(VERTICAL), I(-30)]);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(VERTICAL), Fixed(-3.75)]);
            comp.event(pointer, POINTER_FRAME, &[]);
            c.turn();
            assert_eq!(c.told(), ["wheel 0 0.25"], "a quarter notch up");

            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_WHEEL)]);
            comp.event(pointer, POINTER_AXIS_VALUE120, &[U(HORIZONTAL), I(-120)]);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(HORIZONTAL), Fixed(-10.0)]);
            comp.event(pointer, POINTER_FRAME, &[]);
            c.turn();
            assert_eq!(c.told(), ["wheel -1 0"], "a notch to the left");
        });
    }

    /// A touchpad scrolls smoothly: no notches, only values, ended by
    /// `axis_stop`. It scrolls as it did before notches were counted, at
    /// ten a notch.
    #[test]
    fn a_touchpad_scrolls_smoothly_without_notches() {
        alone("a_touchpad_scrolls_smoothly_without_notches", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 8)]);
            let pointer = pointer_over_window(&mut c, &comp);
            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_FINGER)]);
            comp.event(pointer, POINTER_AXIS, &[U(0), U(VERTICAL), Fixed(4.0)]);
            comp.event(pointer, POINTER_FRAME, &[]);
            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_FINGER)]);
            comp.event(pointer, POINTER_AXIS, &[U(1), U(VERTICAL), Fixed(2.0)]);
            comp.event(pointer, POINTER_AXIS, &[U(1), U(HORIZONTAL), Fixed(3.0)]);
            comp.event(pointer, POINTER_FRAME, &[]);
            comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_FINGER)]);
            comp.event(pointer, POINTER_AXIS_STOP, &[U(2), U(VERTICAL)]);
            comp.event(pointer, POINTER_FRAME, &[]);
            c.turn();
            assert_eq!(c.told(), ["wheel 0 -0.4", "wheel 0.3 -0.2"], "the stop scrolls nothing");
        });
    }

    /// The wheel over a decoration (a border the window draws itself) is
    /// not the application's: it scrolled the terminal, where a click there
    /// moves or resizes the window and motion is not told.
    #[test]
    fn the_wheel_over_a_decoration_is_not_told() {
        alone("the_wheel_over_a_decoration_is_not_told", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 8)]);
            c.seat(&comp, POINTER);
            // SAFETY: as `run` makes its surface, on the live compositor.
            let border: *mut wl_surface = unsafe {
                wl_request_constructor!(
                    c.p.client,
                    c.p.compositor,
                    WL_COMPOSITOR_CREATE_SURFACE,
                    c.p.client.wl_surface_interface
                )
            };
            let pointer = c.id(c.p.pointer_context.pointer);
            let (surface, border) = (c.id(c.p.surface), c.id(border));
            let notch_down = || {
                comp.event(pointer, POINTER_AXIS_SOURCE, &[U(SOURCE_WHEEL)]);
                comp.event(pointer, POINTER_AXIS_VALUE120, &[U(VERTICAL), I(120)]);
                comp.event(pointer, POINTER_AXIS, &[U(0), U(VERTICAL), Fixed(10.0)]);
                comp.event(pointer, POINTER_FRAME, &[]);
            };
            comp.event(pointer, POINTER_ENTER, &[U(1), U(border), Fixed(1.0), Fixed(1.0)]);
            notch_down();
            c.turn();
            assert_eq!(c.told(), Vec::<String>::new(), "over the border");
            comp.event(pointer, POINTER_LEAVE, &[U(2), U(border)]);
            comp.event(pointer, POINTER_ENTER, &[U(3), U(surface), Fixed(10.0), Fixed(10.0)]);
            notch_down();
            c.turn();
            assert_eq!(c.told(), ["wheel 0 -1"], "over the window: one notch, nothing kept from the border");
        });
    }

    // zwp_text_input_v3's events and requests, by opcode.
    const TEXT_ENTER: u16 = 0;
    const TEXT_LEAVE: u16 = 1;
    const TEXT_PREEDIT: u16 = 2;
    const TEXT_COMMIT_STRING: u16 = 3;
    const TEXT_DELETE_SURROUNDING: u16 = 4;
    const TEXT_DONE: u16 = 5;
    const TEXT_ENABLE: u16 = 1;
    const TEXT_DISABLE: u16 = 2;
    const TEXT_SET_CONTENT_TYPE: u16 = 5;
    const TEXT_SET_CURSOR_RECTANGLE: u16 = 6;
    const TEXT_COMMIT: u16 = 7;

    /// The requests the client sent to `object`: each opcode with its
    /// arguments' words.
    fn sent_to(comp: &mut Compositor, object: u32) -> Vec<(u16, Vec<u32>)> {
        comp.requests(100)
            .iter()
            .filter(|r| r.object == object)
            .map(|r| (r.opcode, (0..r.body.len() / 4).map(|i| r.word(i)).collect()))
            .collect()
    }

    /// Sound, and pinned (text-input v3, its first use): the window asks
    /// for its seat's text input, turns it on when the compositor gives it
    /// the input method (a terminal, the cursor's cell in the surface's
    /// units), and tells the application of a group of the method's text
    /// at its `done` and not before: the composition taken away, then the
    /// text typed, then the new composition. A null string is none, and a
    /// group that names no composition ends it. The cursor's moves are
    /// told while the method is there and only then; when it goes the
    /// input is turned off and the composition ends. Nothing it sends
    /// after that is told.
    #[test]
    fn an_input_methods_text_is_told_whole_at_its_done() {
        alone("an_input_methods_text_is_told_whole_at_its_done", || {
            let globals = [("wl_compositor", 4), ("wl_seat", 7), ("zwp_text_input_manager_v3", 1)];
            let (mut c, mut comp) = connect(&globals);
            c.flush();
            let requests = comp.requests(100);
            let (manager, text) = (c.id(c.p.text_input.manager), c.id(c.p.text_input.proxy));
            let asked = requests.iter().any(|r| r.object == manager && r.opcode == 1 && r.word(0) == text);
            assert!(asked, "the seat's text input was not asked for");
            let surface = c.id(c.p.surface);
            c.ime_area((20, 40, 10, 20));
            c.flush();
            assert_eq!(sent_to(&mut comp, text), [], "told the cursor before the method came");

            comp.event(text, TEXT_ENTER, &[U(surface)]);
            c.turn();
            c.flush();
            let on = [
                (TEXT_ENABLE, vec![]),
                (TEXT_SET_CONTENT_TYPE, vec![0, 13]),
                (TEXT_SET_CURSOR_RECTANGLE, vec![20, 40, 10, 20]),
                (TEXT_COMMIT, vec![]),
            ];
            assert_eq!(sent_to(&mut comp, text), on);

            let done = |comp: &Compositor| comp.event(text, TEXT_DONE, &[U(1)]);
            comp.event(text, TEXT_PREEDIT, &[Str("ka"), I(2), I(2)]);
            c.turn();
            assert_eq!(c.told(), Vec::<String>::new(), "told before the group's done");
            done(&comp);
            c.turn();
            assert_eq!(c.told(), ["preedit ka"]);
            comp.event(text, TEXT_COMMIT_STRING, &[Str("か")]);
            comp.event(text, TEXT_DELETE_SURROUNDING, &[U(1), U(0)]);
            done(&comp);
            c.turn();
            assert_eq!(c.told(), ["preedit ", "commit か"]);

            comp.event(text, TEXT_PREEDIT, &[Str("k"), I(1), I(1)]);
            done(&comp);
            comp.event(text, TEXT_PREEDIT, &[U(0), I(0), I(0)]); // null
            comp.event(text, TEXT_COMMIT_STRING, &[U(0)]);
            done(&comp);
            comp.event(text, TEXT_PREEDIT, &[Str("n"), I(1), I(1)]);
            done(&comp);
            done(&comp); // no composition named: it ends
            c.turn();
            assert_eq!(c.told(), ["preedit k", "preedit ", "preedit n", "preedit "]);

            c.p.scale = 2;
            c.ime_area((40, 80, 20, 40));
            c.ime_area((40, 80, 20, 40));
            c.flush();
            let moved = [(TEXT_SET_CURSOR_RECTANGLE, vec![20, 40, 10, 20]), (TEXT_COMMIT, vec![])];
            assert_eq!(sent_to(&mut comp, text), moved, "the cursor moved, once");

            comp.event(text, TEXT_PREEDIT, &[Str("n"), I(1), I(1)]);
            done(&comp);
            comp.event(text, TEXT_LEAVE, &[U(surface)]);
            c.turn();
            c.flush();
            assert_eq!(c.told(), ["preedit n", "preedit "]);
            assert_eq!(sent_to(&mut comp, text), [(TEXT_DISABLE, vec![]), (TEXT_COMMIT, vec![])]);
            comp.event(text, TEXT_COMMIT_STRING, &[Str("x")]);
            done(&comp);
            c.turn();
            c.ime_area((0, 0, 20, 40));
            c.flush();
            assert_eq!(c.told(), Vec::<String>::new(), "told after the method left");
            assert_eq!(sent_to(&mut comp, text), [], "the cursor told after the method left");
        });
    }

    // wl_touch's events, by opcode.
    const TOUCH_DOWN: u16 = 0;
    const TOUCH_UP: u16 = 1;
    const TOUCH_MOTION: u16 = 2;
    const TOUCH_FRAME: u16 = 3;
    const TOUCH_CANCEL: u16 = 4;

    /// Sound, and pinned (touch has not met a real compositor: sway
    /// headless has no touch device to drive). Touches are told down,
    /// moved and up, each with its id; a cancel ends those still down,
    /// and so does a seat that no longer has a touch device, which is
    /// released.
    #[test]
    fn touches_are_told_down_moved_up_and_cancelled() {
        alone("touches_are_told_down_moved_up_and_cancelled", || {
            let (mut c, mut comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, TOUCH);
            let (touch, surface) = (c.id(c.p.touch), c.id(c.p.surface));
            comp.event(touch, TOUCH_DOWN, &[U(5), U(0), U(surface), I(1), Fixed(40.0), Fixed(30.0)]);
            comp.event(touch, TOUCH_DOWN, &[U(6), U(0), U(surface), I(2), Fixed(100.0), Fixed(50.0)]);
            comp.event(touch, TOUCH_FRAME, &[]);
            comp.event(touch, TOUCH_MOTION, &[U(1), I(1), Fixed(42.0), Fixed(31.5)]);
            comp.event(touch, TOUCH_FRAME, &[]);
            comp.event(touch, TOUCH_UP, &[U(7), U(2), I(1)]);
            comp.event(touch, TOUCH_FRAME, &[]);
            c.turn();
            assert_eq!(
                c.told(),
                ["touch Started 1 40 30", "touch Started 2 100 50", "touch Moved 1 42 31.5", "touch Ended 1 42 31.5"]
            );

            comp.event(touch, TOUCH_CANCEL, &[]);
            c.turn();
            assert_eq!(c.told(), ["touch Cancelled 2 100 50"]);
            comp.event(touch, TOUCH_UP, &[U(8), U(3), I(2)]);
            c.turn();
            assert_eq!(c.told(), Vec::<String>::new(), "a touch cancelled has no end of its own");

            comp.event(touch, TOUCH_DOWN, &[U(9), U(4), U(surface), I(3), Fixed(1.0), Fixed(2.0)]);
            c.turn();
            assert_eq!(c.told(), ["touch Started 3 1 2"]);
            c.flush();
            comp.requests(100);
            c.seat(&comp, KEYBOARD);
            assert_eq!(c.told(), ["touch Cancelled 3 1 2"], "the seat lost its touch screen");
            assert!(c.p.touch.is_null());
            c.flush();
            let released = comp.requests(100).iter().any(|r| r.object == touch && r.opcode == 0);
            assert!(released, "wl_touch.release");
            assert_eq!(c.error(), 0);
        });
    }

    /// A touch is the window's from its `down` on the window's surface to
    /// its end, wherever the pointer is; a touch down on another surface
    /// (libdecor's title bar, the fallback borders) is none of the
    /// window's. The touch handlers shared the pointer's idea of the
    /// surface it is over: a touch elsewhere made the window deaf to the
    /// pointer's motion until it left and came back, and a touch on the
    /// window ended unheard (and stayed down) when the pointer was over a
    /// border meanwhile.
    #[test]
    fn a_touch_and_the_pointer_each_keep_their_own_surface() {
        alone("a_touch_and_the_pointer_each_keep_their_own_surface", || {
            let (mut c, comp) = connect(&[("wl_compositor", 4), ("wl_seat", 7)]);
            c.seat(&comp, POINTER | TOUCH);
            // SAFETY: as `run` makes its surface, on the live compositor.
            let border: *mut wl_surface = unsafe {
                wl_request_constructor!(
                    c.p.client,
                    c.p.compositor,
                    WL_COMPOSITOR_CREATE_SURFACE,
                    c.p.client.wl_surface_interface
                )
            };
            let (pointer, touch) = (c.id(c.p.pointer_context.pointer), c.id(c.p.touch));
            let (surface, border) = (c.id(c.p.surface), c.id(border));

            comp.event(pointer, POINTER_ENTER, &[U(1), U(surface), Fixed(10.0), Fixed(10.0)]);
            comp.event(touch, TOUCH_DOWN, &[U(2), U(0), U(border), I(1), Fixed(5.0), Fixed(5.0)]);
            comp.event(touch, TOUCH_FRAME, &[]);
            comp.event(pointer, POINTER_MOTION, &[U(1), Fixed(11.0), Fixed(10.0)]);
            comp.event(touch, TOUCH_UP, &[U(3), U(2), I(1)]);
            comp.event(touch, TOUCH_FRAME, &[]);
            c.turn();
            assert_eq!(c.told(), ["motion 11 10"], "a touch on the border, the pointer moving over the window");

            comp.event(touch, TOUCH_DOWN, &[U(4), U(3), U(surface), I(2), Fixed(40.0), Fixed(30.0)]);
            comp.event(pointer, POINTER_LEAVE, &[U(5), U(surface)]);
            comp.event(pointer, POINTER_ENTER, &[U(6), U(border), Fixed(1.0), Fixed(1.0)]);
            comp.event(touch, TOUCH_MOTION, &[U(4), I(2), Fixed(41.0), Fixed(30.0)]);
            comp.event(touch, TOUCH_UP, &[U(7), U(5), I(2)]);
            comp.event(pointer, POINTER_MOTION, &[U(6), Fixed(2.0), Fixed(1.0)]);
            c.turn();
            assert_eq!(
                c.told(),
                ["touch Started 2 40 30", "touch Moved 2 41 30", "touch Ended 2 41 30"],
                "a touch on the window, the pointer over the border"
            );
        });
    }

    /// Sound, and pinned: the hand-written interface tables of the
    /// extensions say what the protocols' XML says, for the requests and
    /// events the versions bound here can carry (1, and `xdg_wm_base` at
    /// 2, whose interfaces have the same messages at 2). Written by hand
    /// from xdg-shell.xml, xdg-decoration-unstable-v1.xml, viewporter.xml
    /// cursor-shape-v1.xml and text-input-unstable-v3.xml
    /// (wayland-protocols). And every event has a table of its arguments'
    /// interfaces, which libwayland reads for an object argument.
    #[test]
    fn the_extension_tables_say_what_the_protocols_say() {
        use extensions::{cursor::*, text_input::*, viewporter::*, xdg_decoration::*, xdg_shell::*};
        use std::ptr::addr_of;
        type Messages = &'static [(&'static str, &'static str)];
        // SAFETY: the tables are statics nobody writes; their names and
        // signatures are NUL-terminated literals.
        unsafe {
            let read = |messages: *const wl_message, count: c_int| -> Vec<(String, String)> {
                (0..count as usize)
                    .map(|i| {
                        let m = &*messages.add(i);
                        let text = |p: *const c_char| CStr::from_ptr(p).to_str().unwrap().to_string();
                        (text(m.name), text(m.signature))
                    })
                    .collect()
            };
            let tables: [(*const wl_interface, &str, Messages, Messages); 11] = [
                (
                    addr_of!(xdg_wm_base_interface),
                    "xdg_wm_base",
                    &[("destroy", ""), ("create_positioner", "n"), ("get_xdg_surface", "no"), ("pong", "u")],
                    &[("ping", "u")],
                ),
                (
                    addr_of!(xdg_surface_interface),
                    "xdg_surface",
                    &[
                        ("destroy", ""),
                        ("get_toplevel", "n"),
                        ("get_popup", "n?oo"),
                        ("set_window_geometry", "iiii"),
                        ("ack_configure", "u"),
                    ],
                    &[("configure", "u")],
                ),
                (
                    addr_of!(xdg_toplevel_interface),
                    "xdg_toplevel",
                    &[
                        ("destroy", ""),
                        ("set_parent", "?o"),
                        ("set_title", "s"),
                        ("set_app_id", "s"),
                        ("show_window_menu", "ouii"),
                        // `stringify!` of the raw identifier; the XML says
                        // "move". libwayland only prints names.
                        ("r#move", "ou"),
                        ("resize", "ouu"),
                        ("set_max_size", "ii"),
                        ("set_min_size", "ii"),
                        ("set_maximized", ""),
                        ("unset_maximized", ""),
                        ("set_fullscreen", "?o"),
                        ("unset_fullscreen", ""),
                        ("set_minimized", ""),
                    ],
                    &[("configure", "iia"), ("close", "")],
                ),
                (
                    addr_of!(zxdg_decoration_manager_v1_interface),
                    "zxdg_decoration_manager_v1",
                    &[("destroy", ""), ("get_toplevel_decoration", "no")],
                    &[],
                ),
                (
                    addr_of!(zxdg_toplevel_decoration_v1_interface),
                    "zxdg_toplevel_decoration_v1",
                    &[("destroy", ""), ("set_mode", "u"), ("unset_mode", "")],
                    &[("configure", "u")],
                ),
                (addr_of!(wp_viewporter_interface), "wp_viewporter", &[("destroy", ""), ("get_viewport", "no")], &[]),
                (
                    addr_of!(wp_viewport_interface),
                    "wp_viewport",
                    &[("destroy", ""), ("set_source", "ffff"), ("set_destination", "ii")],
                    &[],
                ),
                (
                    addr_of!(wp_cursor_shape_manager_v1_interface),
                    "wp_cursor_shape_manager_v1",
                    &[("destroy", ""), ("get_pointer", "no"), ("get_tablet_tool_v2", "no")],
                    &[],
                ),
                (
                    addr_of!(wp_cursor_shape_device_v1_interface),
                    "wp_cursor_shape_device_v1",
                    &[("destroy", ""), ("set_shape", "uu")],
                    &[],
                ),
                (
                    addr_of!(zwp_text_input_manager_v3_interface),
                    "zwp_text_input_manager_v3",
                    &[("destroy", ""), ("get_text_input", "no")],
                    &[],
                ),
                (
                    addr_of!(zwp_text_input_v3_interface),
                    "zwp_text_input_v3",
                    &[
                        ("destroy", ""),
                        ("enable", ""),
                        ("disable", ""),
                        ("set_surrounding_text", "sii"),
                        ("set_text_change_cause", "u"),
                        ("set_content_type", "uu"),
                        ("set_cursor_rectangle", "iiii"),
                        ("commit", ""),
                    ],
                    &[
                        ("enter", "o"),
                        ("leave", "o"),
                        ("preedit_string", "?sii"),
                        ("commit_string", "?s"),
                        ("delete_surrounding_text", "uu"),
                        ("done", "u"),
                    ],
                ),
            ];
            for (table, name, requests, events) in tables {
                let t = &*table;
                assert_eq!(CStr::from_ptr(t.name).to_str().unwrap(), name);
                let own = |m: Messages| -> Vec<(String, String)> {
                    m.iter().map(|(n, s)| (n.to_string(), s.to_string())).collect()
                };
                assert_eq!(read(t.methods, t.method_count), own(requests), "{}'s requests", name);
                assert_eq!(read(t.events, t.event_count), own(events), "{}'s events", name);
                for i in 0..t.event_count as usize {
                    assert!(!(*t.events.add(i)).types.is_null(), "{}'s event {} has no table of interfaces", name, i);
                }
            }
            // The opcodes the backend sends by name.
            assert_eq!((xdg_wm_base::get_xdg_surface, xdg_wm_base::pong), (2, 3));
            assert_eq!((xdg_surface::get_toplevel, xdg_surface::ack_configure), (1, 4));
            assert_eq!((xdg_toplevel::set_title, xdg_toplevel::set_app_id), (2, 3));
            assert_eq!((xdg_toplevel::set_max_size, xdg_toplevel::set_min_size), (7, 8));
            assert_eq!((xdg_toplevel::set_fullscreen, xdg_toplevel::unset_fullscreen), (11, 12));
            assert_eq!(zxdg_decoration_manager_v1::get_toplevel_decoration, 1);
            assert_eq!(zxdg_toplevel_decoration_v1::set_mode, 1);
            assert_eq!((wp_viewporter::get_viewport, wp_viewport::set_destination), (1, 2));
            assert_eq!((CURSOR_SHAPE_MANAGER_GET_POINTER, CURSOR_SHAPE_DEVICE_SET_SHAPE), (1, 1));
            assert_eq!(zwp_text_input_manager_v3::get_text_input, 1);
            assert_eq!(
                (zwp_text_input_v3::enable, zwp_text_input_v3::disable),
                (TEXT_ENABLE.into(), TEXT_DISABLE.into())
            );
            assert_eq!(zwp_text_input_v3::set_content_type, TEXT_SET_CONTENT_TYPE.into());
            assert_eq!(zwp_text_input_v3::set_cursor_rectangle, TEXT_SET_CURSOR_RECTANGLE.into());
            assert_eq!(zwp_text_input_v3::commit, TEXT_COMMIT.into());
        }
    }
}
