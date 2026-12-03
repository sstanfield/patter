//! `texture_read_pixels` gives the texture's rows one after the other
//! (review of the copy). The read leaves `GL_PACK_ALIGNMENT` at OpenGL's
//! default of 4, so a row whose bytes are no multiple of 4 (an `Alpha`
//! texture 3 wide, as patter's R8 atlas pages and glyph rectangles can
//! be; an `RGB8` one) is followed by padding: the rows land in the wrong
//! places, and the last ones past `width * height * bytes` of the
//! caller's buffer.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test read_pixels_rows`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::{TextureAccess, TextureFormat, TextureSource};

/// Three texels by two rows, one byte each.
const WRITTEN: [u8; 6] = [10, 20, 30, 40, 50, 60];
/// What the buffer holds before the read.
const UNTOUCHED: u8 = 0xEE;

#[test]
fn rows_of_a_texture_three_bytes_wide_are_read_back_packed() {
    let Some(read) = glwin::with_context(|ctx| {
        let texture = ctx.new_texture(
            TextureAccess::Static,
            TextureSource::Bytes(&WRITTEN),
            glwin::params(TextureFormat::Alpha, 3, 2),
        );
        // Longer than the texture, so that what the bug writes past the
        // six bytes stays inside this array.
        let mut read = [UNTOUCHED; 16];
        ctx.texture_read_pixels(texture, &mut read[..6]);
        read
    }) else {
        return;
    };
    assert_eq!(read[..6], WRITTEN, "the six bytes of the texture, row after row");
    assert_eq!(read[6..], [UNTOUCHED; 10], "nothing is written past the texture's six bytes");
}
