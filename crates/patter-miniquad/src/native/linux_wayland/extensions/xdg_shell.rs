// xdg-shell.xml

use super::{
    super::libwayland_client::{wl_array, wl_interface, wl_message},
    wayland_protocol::{wl_output_interface, wl_seat_interface},
};
use crate::wayland_interface;

wayland_interface!(
    xdg_wm_base_interface,
    xdg_wm_base,
    3,
    [
        (destroy, "", ()),
        (create_positioner, "n", (xdg_positioner_interface)),
        (get_xdg_surface, "no", (xdg_surface_interface)),
        (pong, "u", ())
    ],
    [("ping", "u")]
);

wayland_interface!(
    xdg_surface_interface,
    xdg_surface,
    3,
    [
        (destroy, "", ()),
        (get_toplevel, "n", (xdg_toplevel_interface)),
        (get_popup, "n?oo", ()),
        (set_window_geometry, "iiii", ()),
        (ack_configure, "u", ())
    ],
    [("configure", "u")]
);

wayland_interface!(
    xdg_toplevel_interface,
    xdg_toplevel,
    3,
    [
        (destroy, "", ()),
        (set_parent, "?o", (xdg_toplevel_interface)),
        (set_title, "s", ()),
        (set_app_id, "s", ()),
        (show_window_menu, "ouii", (xdg_popup_interface)),
        (r#move, "ou", (wl_seat_interface)),
        (resize, "ouu", (wl_seat_interface)),
        (set_max_size, "ii", ()),
        (set_min_size, "ii", ()),
        (set_maximized, "", ()),
        (unset_maximized, "", ()),
        (set_fullscreen, "?o", (wl_output_interface)),
        (unset_fullscreen, "", ()),
        (set_minimized, "", ())
    ],
    [("configure", "iia"), ("close", "")]
);

wayland_interface!(
    xdg_positioner_interface,
    xdg_positioner,
    3,
    [
        (destroy, "", ()),
        (set_size, "ii", ()),
        (set_anchor_rect, "iiii", ()),
        (set_anchor, "u", ()),
        (set_gravity, "u", ()),
        (set_constraint_adjustment, "u", ()),
        (set_offset, "ii", ()),
        (set_reactive, "3", ()),
        (set_parent_size, "3ii", ()),
        (set_parent_configure, "3u", ())
    ],
    []
);

wayland_interface!(
    xdg_popup_interface,
    xdg_popup,
    3,
    [(destroy, "", ()), (grab, "ou", (wl_seat_interface)), (reposition, "3ou", (xdg_positioner_interface))],
    [("configure", "iiii"), ("popup_done", "")]
);

crate::wl_listener!(
    xdg_wm_base_listener,
    xdg_wm_base,
    xdg_wm_base_dummy,
    fn ping(serial: core::ffi::c_uint),
);

crate::wl_listener!(
    xdg_surface_listener,
    xdg_surface,
    xdg_surface_dummy,
    fn configure(serial: core::ffi::c_uint),
);

crate::wl_listener!(
    xdg_toplevel_listener,
    xdg_toplevel,
    xdg_toplevel_dummy,
    fn configure(
        width: core::ffi::c_int,
        height: core::ffi::c_int,
        states: *mut wl_array,
    ),
    fn close(),
);

/// `xdg_toplevel.state`: what a configure's `states` array holds. The four
/// tiled states came with version 2.
pub const XDG_TOPLEVEL_STATE_MAXIMIZED: u32 = 1;
pub const XDG_TOPLEVEL_STATE_FULLSCREEN: u32 = 2;
pub const XDG_TOPLEVEL_STATE_RESIZING: u32 = 3;
pub const XDG_TOPLEVEL_STATE_ACTIVATED: u32 = 4;
pub const XDG_TOPLEVEL_STATE_TILED_LEFT: u32 = 5;
pub const XDG_TOPLEVEL_STATE_TILED_RIGHT: u32 = 6;
pub const XDG_TOPLEVEL_STATE_TILED_TOP: u32 = 7;
pub const XDG_TOPLEVEL_STATE_TILED_BOTTOM: u32 = 8;

/// Whether a toplevel in `states` has its size from the compositor, to
/// keep: maximized, fullscreen, tiled, or being resized by hand. Otherwise
/// the size a configure gives is a suggestion, and the window may choose
/// its own.
pub fn size_is_compositors(states: &[u32]) -> bool {
    states.iter().any(|state| {
        matches!(
            *state,
            XDG_TOPLEVEL_STATE_MAXIMIZED
                | XDG_TOPLEVEL_STATE_FULLSCREEN
                | XDG_TOPLEVEL_STATE_RESIZING
                | XDG_TOPLEVEL_STATE_TILED_LEFT
                | XDG_TOPLEVEL_STATE_TILED_RIGHT
                | XDG_TOPLEVEL_STATE_TILED_TOP
                | XDG_TOPLEVEL_STATE_TILED_BOTTOM
        )
    })
}
