//! `TextureSource::Array` is checked as `TextureSource::Bytes` is (the
//! review of the copy, its Later list). Its slices went to `glTexImage2D`
//! unchecked, and every mipmap level was given the size of the first: a
//! short slice was read past its end, and a level 1 of the right size
//! (half the first) was read as one of the first's size, past its end too,
//! and left the texture without a usable level 1.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test texture_array_len`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{AssertUnwindSafe, catch_unwind};

use miniquad::{MipmapFilterMode, TextureAccess, TextureFormat, TextureSource};

/// One texel's worth of data, and after it what lies behind a caller's
/// short slice in memory.
const MEMORY: [u8; 16] = [1, 2, 3, 4, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102];

/// A 2 by 2 level 0, every texel the same.
const LEVEL0: [u8; 16] = [10, 20, 30, 255, 10, 20, 30, 255, 10, 20, 30, 255, 10, 20, 30, 255];

/// Level 1 of a 2 by 2 texture is 1 by 1: its texel, then what follows it.
const LEVEL1: [u8; 16] = [200, 100, 50, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn an_array_source_is_read_at_each_levels_size() {
    let Some((short, level1)) = glwin::with_context(|ctx| {
        // 2 by 2 needs 16 bytes; the slice has 4. Refusing it (a panic, as
        // for `TextureSource::Bytes`) is the right answer; a texture that
        // holds the 12 bytes behind it is not.
        let made = catch_unwind(AssertUnwindSafe(|| {
            let levels: &[&[u8]] = &[&MEMORY[..4]];
            ctx.new_texture(
                TextureAccess::Static,
                TextureSource::Array(&[levels]),
                glwin::params(TextureFormat::RGBA8, 2, 2),
            )
        }));
        let short = match made {
            Err(_) => None,
            Ok(texture) => {
                let mut texels = vec![0u8; 16];
                ctx.texture_read_pixels(texture, &mut texels);
                Some(texels)
            }
        };

        // Two levels, each its own size; drawn 1 by 1, the shader samples
        // level 1.
        let levels: &[&[u8]] = &[&LEVEL0, &LEVEL1[..4]];
        let params = miniquad::TextureParams {
            mipmap_filter: MipmapFilterMode::Nearest,
            ..glwin::params(TextureFormat::RGBA8, 2, 2)
        };
        let texture = ctx.new_texture(TextureAccess::Static, TextureSource::Array(&[levels]), params);
        let level1 = glwin::drawn(ctx, texture, 1, 1);
        (short, level1)
    }) else {
        return;
    };
    if let Some(texels) = short {
        assert!(!texels.ends_with(&MEMORY[4..]), "the texture holds the 12 bytes behind the slice: {texels:?}");
    }
    assert_eq!(level1, LEVEL1[..4], "level 1 as drawn");
}
