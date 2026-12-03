#![allow(non_camel_case_types, dead_code)]

use super::super::libwayland_client::*;
use super::xdg_shell::*;
use crate::declare_module;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct libdecor {
    _unused: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct libdecor_frame {
    _unused: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct libdecor_configuration {
    _unused: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct libdecor_state {
    _unused: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct libdecor_error {
    _unused: [u8; 0],
}

/// A slot libdecor keeps for callbacks of later versions: null here.
pub type Reserved = Option<unsafe extern "C" fn()>;

// The two structs are as long as libdecor.h has them, reserved slots and
// all: libdecor keeps the pointer for the frame's life and reads the whole
// struct (0.2.5 calls `dismiss_popup` without looking; later versions read
// a reserved slot as `bounds` and call it if it is not null). Upstream's
// ended after the callbacks it used, and libdecor read what lay behind.
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct libdecor_interface {
    pub error: unsafe extern "C" fn(*mut libdecor, *mut libdecor_error, *const c_char),
    pub reserved: [Reserved; 10],
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct libdecor_frame_interface {
    pub configure: unsafe extern "C" fn(*mut libdecor_frame, *mut libdecor_configuration, *mut c_void),
    pub close: unsafe extern "C" fn(*mut libdecor_frame, *mut c_void),
    pub commit: unsafe extern "C" fn(*mut libdecor_frame, *mut c_void),
    pub dismiss_popup: unsafe extern "C" fn(*mut libdecor_frame, *const c_char, *mut c_void),
    pub reserved: [Reserved; 10],
}

use core::ffi::{c_char, c_int, c_void};

pub const LIBDECOR_ACTION_RESIZE: c_int = 1 << 1;

/// `enum libdecor_window_state` (libdecor.h), a set of flags.
pub type libdecor_window_state = c_int;
pub const LIBDECOR_WINDOW_STATE_MAXIMIZED: libdecor_window_state = 1 << 1;
pub const LIBDECOR_WINDOW_STATE_FULLSCREEN: libdecor_window_state = 1 << 2;
pub const LIBDECOR_WINDOW_STATE_TILED_LEFT: libdecor_window_state = 1 << 3;
pub const LIBDECOR_WINDOW_STATE_TILED_RIGHT: libdecor_window_state = 1 << 4;
pub const LIBDECOR_WINDOW_STATE_TILED_TOP: libdecor_window_state = 1 << 5;
pub const LIBDECOR_WINDOW_STATE_TILED_BOTTOM: libdecor_window_state = 1 << 6;

/// What `size_is_compositors` is for an `xdg_toplevel`'s states, for
/// libdecor's: the window's size is the compositor's to keep.
pub const LIBDECOR_WINDOW_STATE_SIZE_IS_COMPOSITORS: libdecor_window_state = LIBDECOR_WINDOW_STATE_MAXIMIZED
    | LIBDECOR_WINDOW_STATE_FULLSCREEN
    | LIBDECOR_WINDOW_STATE_TILED_LEFT
    | LIBDECOR_WINDOW_STATE_TILED_RIGHT
    | LIBDECOR_WINDOW_STATE_TILED_TOP
    | LIBDECOR_WINDOW_STATE_TILED_BOTTOM;

declare_module! {
    LibDecor,
    "libdecor-0.so",
    "libdecor-0.so.0",
    ...
    ...
    pub fn libdecor_new(*mut wl_display, *mut libdecor_interface) -> *mut libdecor,
    pub fn libdecor_unref(*mut libdecor),
    pub fn libdecor_frame_unref(*mut libdecor_frame),
    pub fn libdecor_decorate(
        *mut libdecor,
        *mut wl_surface,
        *mut libdecor_frame_interface,
        *mut c_void
    ) -> *mut libdecor_frame,
    pub fn libdecor_frame_set_app_id(*mut libdecor_frame, *const c_char),
    pub fn libdecor_frame_set_title(*mut libdecor_frame, *const c_char),
    pub fn libdecor_frame_set_capabilities(*mut libdecor_frame, c_int),
    pub fn libdecor_frame_unset_capabilities(*mut libdecor_frame, c_int),
    pub fn libdecor_frame_map(*mut libdecor_frame),
    pub fn libdecor_state_new(c_int, c_int) -> *mut libdecor_state,
    pub fn libdecor_frame_commit(
        *mut libdecor_frame,
        *mut libdecor_state,
        *mut libdecor_configuration,
    ),
    pub fn libdecor_state_free(*mut libdecor_state),
    pub fn libdecor_configuration_get_content_size(
        *mut libdecor_configuration,
        *mut libdecor_frame,
        *mut c_int,
        *mut c_int,
    ) -> c_int,
    pub fn libdecor_configuration_get_window_state(
        *mut libdecor_configuration,
        *mut libdecor_window_state,
    ) -> bool,
    pub fn libdecor_frame_get_xdg_surface(*mut libdecor_frame) -> *mut xdg_surface,
    pub fn libdecor_frame_get_xdg_toplevel(*mut libdecor_frame) -> *mut xdg_toplevel,
    ...
    ...
}
