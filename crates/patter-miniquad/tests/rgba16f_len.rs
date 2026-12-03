//! An `RGBA16F` texture is made from as many bytes as `TextureFormat::size`
//! says it has: 8 a texel, four 16-bit floats (review of the copy). The
//! layer checks the data against that size and then uploads it as
//! `GL_FLOAT`, four 32-bit floats a texel: the driver reads twice the
//! slice, and the texels are not the caller's values.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test rgba16f_len`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{AssertUnwindSafe, catch_unwind};

use miniquad::{TextureAccess, TextureFormat, TextureSource};

/// 1.0 as a 16-bit float (IEEE 754 binary16: exponent 15, no fraction),
/// little endian.
const ONE: [u8; 2] = [0x00, 0x3C];

#[test]
fn an_rgba16f_texture_is_made_from_eight_bytes_a_texel() {
    // One texel, (1, 1, 1, 1), in 8 bytes; behind them, what follows the
    // caller's slice in memory: two 32-bit floats of 1.0.
    let mut memory = [0u8; 16];
    for half in memory[..8].as_chunks_mut::<2>().0 {
        *half = ONE;
    }
    memory[8..12].copy_from_slice(&1.0f32.to_ne_bytes());
    memory[12..].copy_from_slice(&1.0f32.to_ne_bytes());

    assert_eq!(TextureFormat::RGBA16F.size(1, 1), Some(8));
    let Some(drawn) = glwin::with_context(move |ctx| {
        // A layer that wants 16 bytes a texel must say so (`size`) and
        // refuse these 8: a panic is then the right answer.
        catch_unwind(AssertUnwindSafe(|| {
            let texture = ctx.new_texture(
                TextureAccess::Static,
                TextureSource::Bytes(&memory[..8]),
                glwin::params(TextureFormat::RGBA16F, 1, 1),
            );
            glwin::drawn(ctx, texture, 1, 1)
        }))
        .ok()
    }) else {
        return;
    };
    if let Some(texel) = drawn {
        // Read as 32-bit floats, the 8 bytes are two values near 0.008
        // (red and green: 2 of 255) and the 8 bytes behind the slice are
        // blue and alpha.
        assert_eq!(texel, [255, 255, 255, 255], "the texel made from four 16-bit floats of 1.0");
    }
}
