//! `texture_resize` reads no more than the slice it is given holds (review
//! of the copy). `new_texture` and `texture_update_part` compare the
//! data's length with the size; `texture_resize` hands the pointer to
//! `glTexImage2D` with the new size unchecked, so the driver reads past a
//! short slice.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test resize_len`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{AssertUnwindSafe, catch_unwind};

/// One texel's worth of data, and after it what lies behind a caller's
/// short slice in memory.
const MEMORY: [u8; 16] = [1, 2, 3, 4, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102];

#[test]
fn a_resize_from_a_short_slice_reads_nothing_behind_it() {
    let Some((texels, refused)) = glwin::with_context(|ctx| {
        let texture = ctx.new_texture_from_rgba8(1, 1, &[0; 4]);
        // 2 by 2 needs 16 bytes; the slice has 4. Refusing it (a panic, as
        // `new_texture` does) is the right answer.
        let refused = catch_unwind(AssertUnwindSafe(|| ctx.texture_resize(texture, 2, 2, Some(&MEMORY[..4])))).is_err();
        let (w, h) = ctx.texture_size(texture);
        let mut texels = vec![0u8; (w * h * 4) as usize];
        ctx.texture_read_pixels(texture, &mut texels);
        (texels, refused)
    }) else {
        return;
    };
    assert!(
        !texels.ends_with(&MEMORY[4..]),
        "the texture holds the 12 bytes behind the slice: {:?} (refused: {})",
        texels,
        refused
    );
}
