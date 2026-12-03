use super::super::libwayland_client::{wl_interface, wl_message};
use crate::wayland_interface;

pub const CURSOR_SHAPE_MANAGER_GET_POINTER: u32 = 1;
pub const CURSOR_SHAPE_DEVICE_DESTROY: u32 = 0;
pub const CURSOR_SHAPE_DEVICE_SET_SHAPE: u32 = 1;

#[rustfmt::skip]
wayland_interface!(
    wp_cursor_shape_manager_v1_interface,
    wp_cursor_shape_manager_v1,
    1,
    [
        (destroy, "", ()),
        (get_pointer, "no", (wp_cursor_shape_device_v1_interface)),
        (get_tablet_tool_v2, "no", (wp_cursor_shape_device_v1_interface))
    ],
    []
);

#[rustfmt::skip]
wayland_interface!(
    wp_cursor_shape_device_v1_interface,
    wp_cursor_shape_device_v1,
    1,
    [
        (destroy, "", ()),
        (set_shape, "uu", ())
    ],
    []
);

pub fn translate_cursor(icon: crate::CursorIcon) -> core::ffi::c_uint {
    // https://wayland.app/protocols/cursor-shape-v1#wp_cursor_shape_device_v1:enum:shape
    match icon {
        crate::CursorIcon::Default => 1,
        crate::CursorIcon::Help => 3,
        crate::CursorIcon::Pointer => 4,
        crate::CursorIcon::Wait => 6,
        crate::CursorIcon::Crosshair => 8,
        crate::CursorIcon::Text => 9,
        crate::CursorIcon::Move => 13,
        crate::CursorIcon::NotAllowed => 15,
        crate::CursorIcon::EWResize => 26,
        crate::CursorIcon::NSResize => 27,
        crate::CursorIcon::NESWResize => 28,
        crate::CursorIcon::NWSEResize => 29,
    }
}
