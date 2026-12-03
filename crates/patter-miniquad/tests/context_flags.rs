//! The window's OpenGL context is not a debug context (review of the
//! copy). `glx.rs` gives `GLX_CONTEXT_FLAGS_ARB` the value
//! `GLX_CONTEXT_CORE_PROFILE_BIT_ARB`, which is a bit of
//! `GLX_CONTEXT_PROFILE_MASK_ARB`; in the flags the same bit (1) is
//! `GLX_CONTEXT_DEBUG_BIT_ARB` (GLX_ARB_create_context). Nothing in `Conf`
//! asks for a debug context, and a driver may do more checking and keep a
//! message log in one.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test context_flags`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::gl::{glGetIntegerv, GLint};

/// `GL_CONTEXT_FLAGS` (OpenGL 3.0 and later).
const GL_CONTEXT_FLAGS: u32 = 0x821E;
/// `GL_CONTEXT_FLAG_DEBUG_BIT` (OpenGL 4.3, KHR_debug).
const GL_CONTEXT_FLAG_DEBUG_BIT: GLint = 0x2;

#[test]
fn the_window_context_is_not_a_debug_context() {
    let Some(flags) = glwin::with_context(|_| {
        // Left at 0 where the context is older than 3.0 and has no flags.
        let mut flags: GLint = 0;
        // SAFETY: the context is current; one integer is written.
        unsafe { glGetIntegerv(GL_CONTEXT_FLAGS, &mut flags) };
        flags
    }) else {
        return;
    };
    assert_eq!(flags & GL_CONTEXT_FLAG_DEBUG_BIT, 0, "GL_CONTEXT_FLAGS is {flags:#x}: a debug context");
}
