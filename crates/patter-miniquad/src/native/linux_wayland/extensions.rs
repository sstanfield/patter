#![allow(unused_variables, dead_code, non_upper_case_globals)]

use super::wl_interface;

/// The interfaces of a request's arguments, as libwayland reads them
/// (`wl_message.types`).
#[repr(transparent)]
pub struct ArgumentTypes<const N: usize>(pub [*const wl_interface; N]);

// SAFETY: the pointers are to the interfaces `wayland_interface!` makes,
// statics that nothing writes (libwayland reads them): as shareable
// between threads as the statics themselves. Upstream made every table a
// `static mut` and took their addresses in `unsafe` blocks, for the same
// reason, and nothing wrote to them either.
unsafe impl<const N: usize> Sync for ArgumentTypes<N> {}

/// The interfaces of an event's arguments: none named, which libwayland
/// takes as "any object" for an object argument. It reads the entry of
/// each object argument (`wl_closure_lookup_objects`), so the table must be
/// there: a null table, as upstream gave every event, crashed on the first
/// event with an object (text-input's `enter`). As long as the longest
/// event (`wl_output.geometry`). An event that makes an object (`n`) would
/// need its interface named: no event here makes one.
pub static NO_TYPES: ArgumentTypes<8> = ArgumentTypes([std::ptr::null(); 8]);

pub mod cursor;
pub mod libdecor;
pub mod text_input;
pub mod viewporter;
pub mod xdg_decoration;
pub mod xdg_shell;

#[macro_export]
macro_rules! count {
    () => (0usize);
    ( $x:tt $($xs:tt)* ) => (1usize + $crate::count!($($xs)*));
}

#[macro_export]
macro_rules! method_consts {
    ($x:expr, ()) => {
    };
    ($x:expr, ($next:ident, $($rest:ident,)*)) => {
        pub const $next: u32 = $x;
        $crate::method_consts!(($x + 1), ($($rest,)*));
    };
}

#[macro_export]
macro_rules! wayland_interface {
    ($name:ident, $struct_name:ident, $version:expr,
     [
         $(
             ($method_name:ident, $method_sign:expr, ($($method_argument_name:expr),*))
         ),*
     ],
     [
         $(
             ($event_name:expr, $event_sign:expr)
         ),*
     ]) => {
        mod $name {
            use super::*;

            $(
                mod $method_name {
                    // The arguments' interfaces, where it has any.
                    #[allow(unused_imports)]
                    use super::*;

                    pub static METHOD_ARGUMENTS_TYPES:
                        $crate::native::linux_wayland::extensions::ArgumentTypes<
                            { $crate::count!($($method_argument_name)*) }
                        > = $crate::native::linux_wayland::extensions::ArgumentTypes(
                            [$(&$method_argument_name as *const _,)*]
                        );

                }
            )*

            static requests: [wl_message; $crate::count!($($method_name)*)] = [$(wl_message {
                name: concat!(stringify!($method_name), '\0').as_ptr() as _,
                signature: concat!($method_sign, '\0').as_ptr() as _,
                types: $method_name::METHOD_ARGUMENTS_TYPES.0.as_ptr() as _
            }), *];

            static events: [wl_message; $crate::count!($($event_name)*)] = [$(wl_message {
                name: concat!($event_name, '\0').as_ptr() as _,
                signature: concat!($event_sign, '\0').as_ptr() as _,
                types: $crate::native::linux_wayland::extensions::NO_TYPES.0.as_ptr() as _
            }),*];

            pub static $name: wl_interface = wl_interface {
                name: concat!(stringify!($struct_name), '\0').as_ptr() as *const _,
                version: $version,
                method_count: $crate::count!($($method_name)*) as i32,
                methods: requests.as_ptr(),
                event_count: $crate::count!($($event_name)*) as i32,
                events: events.as_ptr(),
            };
        }

        #[repr(C)]
        #[derive(Debug, Copy, Clone)]
        pub struct $struct_name {
            _unused: [u8; 0],
        }

        impl $struct_name {
            $crate::method_consts!(0, ($($method_name,)*));
        }
        pub use $name::$name;
    };
}

/// Redifinition some interfaces from wayland-protocol.c, to have them available
/// in compile time, to allow other interfaces use them as their arguments.
pub mod wayland_protocol {
    use super::super::{wl_interface, wl_message};

    wayland_interface!(
        wl_output_interface,
        wl_output,
        3,
        [(release, "3", ())],
        [("geometry", "iiiiissi"), ("mode", "uiii"), ("done", "2"), ("scale", "2i")]
    );

    wayland_interface!(
        wl_seat_interface,
        wl_seat,
        7,
        [(get_pointer, "n", ()), (get_keyboard, "n", ()), (get_touch, "n", ()), (release, "5", ())],
        [("capabilities", "u"), ("name", "2s")]
    );
}
