// text-input-unstable-v3.xml (wayland-protocols): text from an input
// method, and the text it is composing, for the window with the keyboard.

use super::super::libwayland_client::{wl_interface, wl_message, wl_surface};
use super::wayland_protocol::wl_seat_interface;
use crate::wayland_interface;

/// `set_content_type`'s hint: none.
pub const CONTENT_HINT_NONE: u32 = 0;
/// `set_content_type`'s purpose: a terminal.
pub const CONTENT_PURPOSE_TERMINAL: u32 = 13;

#[rustfmt::skip]
wayland_interface!(
    zwp_text_input_manager_v3_interface,
    zwp_text_input_manager_v3,
    1,
    [
        (destroy, "", ()),
        (get_text_input, "no", (zwp_text_input_v3_interface, wl_seat_interface))
    ],
    []
);

#[rustfmt::skip]
wayland_interface!(
    zwp_text_input_v3_interface,
    zwp_text_input_v3,
    1,
    [
        (destroy, "", ()),
        (enable, "", ()),
        (disable, "", ()),
        (set_surrounding_text, "sii", ()),
        (set_text_change_cause, "u", ()),
        (set_content_type, "uu", ()),
        (set_cursor_rectangle, "iiii", ()),
        (commit, "", ())
    ],
    [
        ("enter", "o"),
        ("leave", "o"),
        ("preedit_string", "?sii"),
        ("commit_string", "?s"),
        ("delete_surrounding_text", "uu"),
        ("done", "u")
    ]
);

crate::wl_listener!(
    zwp_text_input_v3_listener,
    zwp_text_input_v3,
    zwp_text_input_v3_dummy,
    fn enter(surface: *mut wl_surface),
    fn leave(surface: *mut wl_surface),
    fn preedit_string(text: *const core::ffi::c_char, cursor_begin: i32, cursor_end: i32),
    fn commit_string(text: *const core::ffi::c_char),
    fn delete_surrounding_text(before_length: u32, after_length: u32),
    fn done(serial: u32),
);
