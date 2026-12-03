//! `texture_read_pixels` writes no more than the slice it is given holds
//! (review of the copy). It hands the slice's pointer to `glReadPixels`
//! with the texture's size and never looks at the slice's length: a safe
//! call that writes past a short buffer.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test read_pixels_len`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{catch_unwind, AssertUnwindSafe};

/// What the buffer holds before the read.
const UNTOUCHED: u8 = 0xEE;

#[test]
fn a_read_into_a_short_slice_stays_inside_it() {
    let Some((read, refused)) = glwin::with_context(|ctx| {
        // 2 by 2, RGBA: 16 bytes.
        let texture = ctx.new_texture_from_rgba8(2, 2, &[7; 16]);
        // The slice handed over is 4 bytes of this array; the 12 after it
        // stand for whatever follows a caller's short buffer.
        let mut read = [UNTOUCHED; 16];
        // Refusing a slice of the wrong length (a panic) is a right answer.
        let refused = catch_unwind(AssertUnwindSafe(|| ctx.texture_read_pixels(texture, &mut read[..4]))).is_err();
        (read, refused)
    }) else {
        return;
    };
    assert_eq!(read[4..], [UNTOUCHED; 12], "bytes past the 4-byte slice were written (refused: {refused})");
}
