//! A window made through EGL with `Conf`'s default `sample_count` of 1 is
//! not multisampled (review of the copy). `egl.rs` hands `sample_count` to
//! `eglChooseConfig` as `EGL_SAMPLES`, which means "at least this many
//! samples a pixel" and is 0 for a framebuffer without multisampling (EGL
//! 1.5, table 3.4): 1 leaves only the multisampled configurations, and
//! the smallest of them is chosen. GLX gets it right (`glx.rs` asks for 0
//! unless `sample_count` is above 1). Every Wayland window draws through
//! this, patter's too: `mq.rs` leaves `sample_count` at its default.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test egl_samples`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::conf::LinuxX11Gl;
use miniquad::gl::{GLint, glGetIntegerv};

/// `GL_SAMPLE_BUFFERS`: 1 if the framebuffer drawn to is multisampled.
const GL_SAMPLE_BUFFERS: u32 = 0x80A8;
/// `GL_SAMPLES`: its samples a pixel.
const GL_SAMPLES: u32 = 0x80A9;

#[test]
fn an_egl_window_with_the_default_sample_count_is_not_multisampled() {
    let Some((buffers, samples)) = glwin::with_context_on(LinuxX11Gl::EGLOnly, |_| {
        let (mut buffers, mut samples): (GLint, GLint) = (0, 0);
        // SAFETY: the context is current and the window's framebuffer is
        // the bound one; each call writes one integer.
        unsafe {
            glGetIntegerv(GL_SAMPLE_BUFFERS, &mut buffers);
            glGetIntegerv(GL_SAMPLES, &mut samples);
        }
        (buffers, samples)
    }) else {
        return;
    };
    assert_eq!((buffers, samples), (0, 0), "(GL_SAMPLE_BUFFERS, GL_SAMPLES) of the window's framebuffer");
}
