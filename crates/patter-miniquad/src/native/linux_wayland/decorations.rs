//! Window decorations(borders, titlebards, close/minimize buttons) are optional
//! Most importantly they are not implemented on Gnome so we need to do some
//! extra work.
//!
//! We use `libdecor` which is also used by `xwayland` so we will get the same
//! decorations as the X11 backend. If it's not available then no decorations
//! will be drawn at all.

use super::*;
use crate::{wl_request, wl_request_constructor};
use core::ffi::{c_char, c_int, c_void};
use extensions::libdecor::*;
use extensions::xdg_decoration::*;
use extensions::xdg_shell::*;

/// Window decorations, whether they should be done by the compositor or by us.
/// In the later case we use `libdecor` so it needs to be loaded.
/// If it's not available then no decorations will be drawn at all.
pub(super) enum Decorations {
    None,
    Server,
    LibDecor { libdecor: LibDecor, context: *mut libdecor, frame: *mut libdecor_frame },
    Fallback(fallback::Decorations),
}

// If we use client decorations, `libdecor` will handle the creation for us.
// So this is used for either server or no decorations. False, with
// `display.xdg_toplevel` null, where the window cannot be made (the
// compositor has no `xdg_wm_base`, or no memory was left for the objects):
// `run` then ends without a window (upstream asserted).
unsafe fn create_xdg_toplevel(display: &mut WaylandPayload) -> bool {
    if display.xdg_wm_base.is_null() || display.surface.is_null() {
        return false;
    }
    let xdg_surface: *mut xdg_surface = wl_request_constructor!(
        display.client,
        display.xdg_wm_base,
        extensions::xdg_shell::xdg_wm_base::get_xdg_surface,
        &xdg_surface_interface,
        display.surface
    );
    if xdg_surface.is_null() {
        return false;
    }
    (display.client.wl_proxy_add_listener)(
        xdg_surface as _,
        &XDG_SURFACE_LISTENER as *const _ as _,
        display as *mut _ as _,
    );

    display.xdg_toplevel = wl_request_constructor!(
        display.client,
        xdg_surface,
        extensions::xdg_shell::xdg_surface::get_toplevel,
        &extensions::xdg_shell::xdg_toplevel_interface
    );
    if display.xdg_toplevel.is_null() {
        return false;
    }
    (display.client.wl_proxy_add_listener)(
        display.xdg_toplevel as _,
        &XDG_TOPLEVEL_LISTENER as *const _ as _,
        display as *mut _ as _,
    );
    true
}

impl Decorations {
    /// Makes the window's `xdg_toplevel` (`display.xdg_toplevel`; still
    /// null afterwards where there can be no window) and whatever
    /// decorates it.
    pub(super) fn new(display: &mut WaylandPayload, conf: &crate::conf::Conf) -> Self {
        use crate::conf::WaylandDecorations::*;
        // SAFETY: the display's proxies are live or null, and each
        // function here looks before it uses one.
        unsafe {
            if !display.decoration_manager.is_null() {
                Decorations::server(display)
            } else {
                match conf.platform.wayland_decorations {
                    ServerOnly => Decorations::none(display),
                    ServerWithLibDecorFallback => Decorations::try_libdecor(display, conf.window_resizable),
                    ServerWithMiniquadFallback => Decorations::fallback(display),
                }
            }
        }
    }

    pub(super) unsafe fn set_title(
        &mut self,
        client: &mut LibWaylandClient,
        xdg_toplevel: *mut xdg_toplevel,
        title: &str,
    ) {
        let title = crate::title_c(title);
        match self {
            Decorations::None | Decorations::Server | Decorations::Fallback(..) => {
                wl_request!(client, xdg_toplevel, extensions::xdg_shell::xdg_toplevel::set_title, title.as_ptr());
            }
            Decorations::LibDecor { libdecor, frame, .. } => {
                (libdecor.libdecor_frame_set_title)(*frame, title.as_ptr());
            }
        }
    }

    unsafe fn none(display: &mut WaylandPayload) -> Self {
        create_xdg_toplevel(display);
        Decorations::None
    }

    unsafe fn fallback(display: &mut WaylandPayload) -> Self {
        // The borders are subsurfaces with a buffer of shared memory,
        // stretched: without any of the three there are none.
        if !create_xdg_toplevel(display)
            || display.subcompositor.is_null()
            || display.viewporter.is_null()
            || display.shm.is_null()
        {
            return Decorations::None;
        }
        let (width, height) = display.size;
        let decorations = fallback::Decorations::new(display, width, height);
        Decorations::Fallback(decorations)
    }

    unsafe fn server(display: &mut WaylandPayload) -> Self {
        if !create_xdg_toplevel(display) {
            return Decorations::None;
        }

        let server_decoration: *mut extensions::xdg_decoration::zxdg_toplevel_decoration_v1 = wl_request_constructor!(
            display.client,
            display.decoration_manager,
            extensions::xdg_decoration::zxdg_decoration_manager_v1::get_toplevel_decoration,
            &extensions::xdg_decoration::zxdg_toplevel_decoration_v1_interface,
            display.xdg_toplevel
        );
        if server_decoration.is_null() {
            return Decorations::None;
        }
        (display.client.wl_proxy_add_listener)(
            server_decoration as _,
            &TOPLEVEL_DECORATION_LISTENER as *const _ as _,
            display as *mut _ as _,
        );

        wl_request!(
            display.client,
            server_decoration,
            extensions::xdg_decoration::zxdg_toplevel_decoration_v1::set_mode,
            extensions::xdg_decoration::ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE
        );
        Decorations::Server
    }

    unsafe fn try_libdecor(display: &mut WaylandPayload, resizable: bool) -> Self {
        let libdecor = match LibDecor::try_load() {
            Ok(libdecor) => libdecor,
            Err(_) => return Decorations::none(display),
        };
        let context = (libdecor.libdecor_new)(display.display, &LIBDECOR_INTERFACE as *const _ as *mut _);
        if context.is_null() {
            return Decorations::none(display);
        }
        let frame = (libdecor.libdecor_decorate)(
            context,
            display.surface,
            &LIBDECOR_FRAME_INTERFACE as *const _ as *mut _,
            display as *mut _ as _,
        );
        if frame.is_null() {
            (libdecor.libdecor_unref)(context);
            return Decorations::none(display);
        }
        // libdecor's callbacks look for it here, and one may come before
        // this function returns.
        display.decorations = Decorations::LibDecor { libdecor: libdecor.clone(), context, frame };
        (libdecor.libdecor_frame_map)(frame);
        display.xdg_toplevel = (libdecor.libdecor_frame_get_xdg_toplevel)(frame);
        if display.xdg_toplevel.is_null() {
            // libdecor makes the toplevel once its own first sync with the
            // compositor is done. Its plugins happen to wait for that when
            // they are loaded; with no plugin (it then decorates nothing)
            // nobody has waited yet. The sync was asked for before this
            // one, so this one's answer comes after it.
            (display.client.wl_display_roundtrip)(display.display);
            display.xdg_toplevel = (libdecor.libdecor_frame_get_xdg_toplevel)(frame);
        }
        if display.xdg_toplevel.is_null() {
            // No window from libdecor: one without it, undecorated.
            display.decorations = Decorations::None;
            (libdecor.libdecor_frame_unref)(frame);
            (libdecor.libdecor_unref)(context);
            return Decorations::none(display);
        }
        use extensions::libdecor::LIBDECOR_ACTION_RESIZE as RESIZE;
        if resizable {
            (libdecor.libdecor_frame_set_capabilities)(frame, RESIZE);
        } else {
            (libdecor.libdecor_frame_unset_capabilities)(frame, RESIZE);
        }
        Decorations::LibDecor { libdecor, context, frame }
    }

    fn libdecor(&mut self) -> Option<&mut LibDecor> {
        if let Decorations::LibDecor { libdecor, .. } = self { Some(libdecor) } else { None }
    }
}

unsafe extern "C" fn xdg_surface_handle_configure(
    data: *mut std::ffi::c_void,
    xdg_surface: *mut extensions::xdg_shell::xdg_surface,
    serial: u32,
) {
    if data.is_null() {
        return;
    }
    let payload: &mut WaylandPayload = &mut *(data as *mut _);

    wl_request!(payload.client, xdg_surface, extensions::xdg_shell::xdg_surface::ack_configure, serial);
    // The surface's scale is not sent here but with the buffer drawn for
    // it (`before_swap`): this commit carries the buffer the surface
    // already has, and a scale that buffer's size is no multiple of ends
    // the connection.
    wl_request!(payload.client, payload.surface, WL_SURFACE_COMMIT)
}

// The compositor says who draws the title bar and the borders. Asked for
// its own, it may still leave them to the window (`client_side`): there is
// then nobody to draw them, the toplevel being made already.
unsafe extern "C" fn toplevel_decoration_handle_configure(
    data: *mut std::ffi::c_void,
    _decoration: *mut zxdg_toplevel_decoration_v1,
    mode: core::ffi::c_uint,
) {
    if data.is_null() {
        return;
    }
    let payload: &mut WaylandPayload = &mut *(data as *mut _);
    let by_server = mode == ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE;
    if !by_server && payload.server_side_decorations != Some(false) {
        eprintln!("Wayland: the compositor leaves the window's decorations to the window, which has none");
    }
    payload.server_side_decorations = Some(by_server);
}

unsafe fn handle_configure(data: *mut std::ffi::c_void, width: i32, height: i32) {
    if data.is_null() {
        return;
    }
    let payload: &mut WaylandPayload = &mut *(data as *mut _);
    // Zero is "the size is yours to choose": the one the window has.
    if width > 0 && height > 0 {
        let scale = payload.scale;
        payload.resize(width, height, scale);
    }
}

// The toplevel's size, and its states: whether the size is the
// compositor's to keep (`WaylandPayload::set_window_size`).
unsafe extern "C" fn xdg_toplevel_handle_configure(
    data: *mut std::ffi::c_void,
    _toplevel: *mut extensions::xdg_shell::xdg_toplevel,
    width: i32,
    height: i32,
    states: *mut wl_array,
) {
    if data.is_null() {
        return;
    }
    let payload: &mut WaylandPayload = &mut *(data as *mut _);
    let states: &[u32] = match states.as_ref() {
        // An array of u32 (wayland.xml), aligned as libwayland's arrays are.
        Some(array) if !array.data.is_null() && array.size >= 4 => {
            std::slice::from_raw_parts(array.data as *const u32, array.size / 4)
        }
        _ => &[],
    };
    payload.size_is_compositors = size_is_compositors(states);
    handle_configure(data, width, height);
}

unsafe extern "C" fn libdecor_frame_handle_configure(
    frame: *mut libdecor_frame,
    configuration: *mut libdecor_configuration,
    data: *mut c_void,
) {
    if data.is_null() {
        return;
    }
    let display: &mut WaylandPayload = &mut *(data as *mut _);
    let libdecor = match display.decorations.libdecor() {
        Some(libdecor) => libdecor.clone(),
        None => return,
    };

    let mut width: c_int = 0;
    let mut height: c_int = 0;

    if (libdecor.libdecor_configuration_get_content_size)(configuration, frame, &mut width, &mut height) == 0 {
        width = display.size.0;
        height = display.size.1;
    }
    let mut state: libdecor_window_state = 0;
    if (libdecor.libdecor_configuration_get_window_state)(configuration, &mut state) {
        display.size_is_compositors = state & LIBDECOR_WINDOW_STATE_SIZE_IS_COMPOSITORS != 0;
    }
    let state = (libdecor.libdecor_state_new)(width, height);
    (libdecor.libdecor_frame_commit)(frame, state, configuration);
    (libdecor.libdecor_state_free)(state);

    handle_configure(data, width, height);
}

// The close button, or the compositor's way of closing a window: told to
// the application with the other events (upstream set `quit_requested`
// from here, under the display's lock, where a loop that waits did not
// look before its next event).
unsafe extern "C" fn xdg_toplevel_handle_close(
    data: *mut std::ffi::c_void,
    _xdg_toplevel: *mut extensions::xdg_shell::xdg_toplevel,
) {
    if !data.is_null() {
        let payload: &mut WaylandPayload = &mut *(data as *mut _);
        payload.events.push(WaylandEvent::Close);
    }
}

unsafe extern "C" fn libdecor_frame_handle_close(_frame: *mut libdecor_frame, data: *mut c_void) {
    if !data.is_null() {
        let payload: &mut WaylandPayload = &mut *(data as *mut _);
        payload.events.push(WaylandEvent::Close);
    }
}

unsafe extern "C" fn libdecor_frame_handle_commit(_frame: *mut libdecor_frame, _data: *mut c_void) {}
// The window has no popups for libdecor to dismiss.
unsafe extern "C" fn libdecor_frame_handle_dismiss_popup(
    _frame: *mut libdecor_frame,
    _seat_name: *const c_char,
    _data: *mut c_void,
) {
}
unsafe extern "C" fn libdecor_handle_error(
    _context: *mut libdecor,
    _error: *mut libdecor_error,
    message: *const c_char,
) {
    if !message.is_null() {
        eprintln!("{}", core::ffi::CStr::from_ptr(message).to_string_lossy());
    }
}
// libdecor takes them as `*mut` and only reads them (it keeps the
// pointers and calls through them): statics, not `static mut`.
static LIBDECOR_INTERFACE: libdecor_interface =
    libdecor_interface { error: libdecor_handle_error, reserved: [None; 10] };
static LIBDECOR_FRAME_INTERFACE: libdecor_frame_interface = libdecor_frame_interface {
    configure: libdecor_frame_handle_configure,
    close: libdecor_frame_handle_close,
    commit: libdecor_frame_handle_commit,
    dismiss_popup: libdecor_frame_handle_dismiss_popup,
    reserved: [None; 10],
};
static XDG_TOPLEVEL_LISTENER: xdg_toplevel_listener =
    xdg_toplevel_listener { configure: xdg_toplevel_handle_configure, close: xdg_toplevel_handle_close };
static XDG_SURFACE_LISTENER: xdg_surface_listener = xdg_surface_listener { configure: xdg_surface_handle_configure };
static TOPLEVEL_DECORATION_LISTENER: zxdg_toplevel_decoration_v1_listener =
    zxdg_toplevel_decoration_v1_listener { configure: toplevel_decoration_handle_configure };

/// The border and the title bar of the decorations the window draws
/// itself, in logical pixels: what the window's content is smaller by.
pub(super) const FALLBACK_WIDTH: i32 = fallback::Decorations::WIDTH;
pub(super) const FALLBACK_BAR_HEIGHT: i32 = fallback::Decorations::BAR_HEIGHT;

/// This module is drawing some sort of a window border, just for GNOME
/// looks horrible, doesn't fit OS theme at all, but better than nothing
mod fallback {
    use crate::{
        native::linux_wayland::{
            WaylandPayload,
            extensions::viewporter::{wp_viewport, wp_viewport_interface, wp_viewporter},
            libwayland_client::*,
            shm,
        },
        wl_request, wl_request_constructor,
    };

    pub struct Decoration {
        pub surface: *mut wl_surface,
        pub subsurface: *mut wl_subsurface,
        pub viewport: *mut wp_viewport,
    }

    pub(crate) struct Decorations {
        buffer: *mut wl_buffer,
        pub top_decoration: Decoration,
        pub bottom_decoration: Decoration,
        pub left_decoration: Decoration,
        pub right_decoration: Decoration,
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn create_decoration(
        display: &mut WaylandPayload,
        compositor: *mut wl_compositor,
        subcompositor: *mut wl_subcompositor,
        parent: *mut wl_surface,
        buffer: *mut wl_buffer,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> Decoration {
        let surface = wl_request_constructor!(
            display.client,
            compositor,
            WL_COMPOSITOR_CREATE_SURFACE,
            display.client.wl_surface_interface,
        );

        let subsurface = wl_request_constructor!(
            display.client,
            subcompositor,
            WL_SUBCOMPOSITOR_GET_SUBSURFACE,
            display.client.wl_subsurface_interface,
            surface,
            parent
        );

        wl_request!(display.client, subsurface, WL_SUBSURFACE_SET_POSITION, x, y);

        let viewport = wl_request_constructor!(
            display.client,
            display.viewporter,
            wp_viewporter::get_viewport,
            &wp_viewport_interface,
            surface
        );

        wl_request!(display.client, viewport, wp_viewport::set_destination, w, h);
        wl_request!(display.client, surface, WL_SURFACE_ATTACH, buffer, 0, 0);
        wl_request!(display.client, surface, WL_SURFACE_COMMIT);

        Decoration { surface, subsurface, viewport }
    }

    impl Decorations {
        pub const WIDTH: i32 = 2;
        pub const BAR_HEIGHT: i32 = 15;

        pub(super) unsafe fn new(display: &mut WaylandPayload, width: i32, height: i32) -> Decorations {
            let buffer = shm::create_shm_buffer(&mut display.client, display.shm, 1, 1, &[200, 200, 200, 255]);

            Decorations {
                buffer,
                top_decoration: create_decoration(
                    display,
                    display.compositor,
                    display.subcompositor,
                    display.surface,
                    buffer,
                    -Self::WIDTH,
                    -Self::BAR_HEIGHT,
                    width + Self::WIDTH * Self::WIDTH,
                    Self::BAR_HEIGHT,
                ),
                left_decoration: create_decoration(
                    display,
                    display.compositor,
                    display.subcompositor,
                    display.surface,
                    buffer,
                    -Self::WIDTH,
                    -Self::BAR_HEIGHT,
                    Self::WIDTH,
                    height + Self::BAR_HEIGHT,
                ),
                right_decoration: create_decoration(
                    display,
                    display.compositor,
                    display.subcompositor,
                    display.surface,
                    buffer,
                    width,
                    -Self::BAR_HEIGHT,
                    Self::WIDTH,
                    height + Self::BAR_HEIGHT,
                ),
                bottom_decoration: create_decoration(
                    display,
                    display.compositor,
                    display.subcompositor,
                    display.surface,
                    buffer,
                    -Self::WIDTH,
                    height,
                    width + Self::WIDTH,
                    Self::WIDTH,
                ),
            }
        }

        pub unsafe fn resize(&self, client: &mut LibWaylandClient, width: i32, height: i32) {
            wl_request!(client, self.top_decoration.viewport, wp_viewport::set_destination, width, Self::BAR_HEIGHT);
            wl_request!(client, self.top_decoration.surface, WL_SURFACE_COMMIT);

            wl_request!(client, self.left_decoration.viewport, wp_viewport::set_destination, Self::WIDTH, height);
            wl_request!(client, self.left_decoration.surface, WL_SURFACE_COMMIT);

            wl_request!(
                client,
                self.right_decoration.subsurface,
                WL_SUBSURFACE_SET_POSITION,
                width - Self::WIDTH * 2,
                -Self::BAR_HEIGHT
            );
            wl_request!(client, self.right_decoration.viewport, wp_viewport::set_destination, Self::WIDTH, height);
            wl_request!(client, self.right_decoration.surface, WL_SURFACE_COMMIT);

            wl_request!(
                client,
                self.bottom_decoration.subsurface,
                WL_SUBSURFACE_SET_POSITION,
                0,
                height - Self::BAR_HEIGHT - Self::WIDTH
            );
            wl_request!(
                client,
                self.bottom_decoration.viewport,
                wp_viewport::set_destination,
                width - Self::WIDTH * 2,
                Self::WIDTH
            );
            wl_request!(client, self.bottom_decoration.surface, WL_SURFACE_COMMIT);
        }
    }
}
