//! Every color attachment of a multisampled pass is resolved into its
//! texture at `end_render_pass` (review of the copy). `new_render_pass_mrt`
//! attaches resolve texture `i` to its own framebuffer at
//! `GL_COLOR_ATTACHMENT0 + i` and then names `GL_COLOR_ATTACHMENT0` as
//! that framebuffer's draw buffer: for every attachment but the first the
//! blit has nothing to draw into.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test resolve_second`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::{PassAction, TextureFormat, TextureParams};

const SIDE: u32 = 4;
const TEXELS: usize = (SIDE * SIDE) as usize;

#[test]
fn the_second_attachment_of_a_multisampled_pass_is_resolved() {
    let Some((first, second)) = glwin::with_context(|ctx| {
        if !ctx.info().features.resolve_attachments {
            return None;
        }
        let single = glwin::params(TextureFormat::RGBA8, SIDE, SIDE);
        let multi = TextureParams { sample_count: 4, ..single };
        let colors = [ctx.new_render_texture(multi), ctx.new_render_texture(multi)];
        let resolves = [ctx.new_render_texture(single), ctx.new_render_texture(single)];
        // Both resolve textures start blue.
        for texture in resolves {
            ctx.texture_update(texture, &[0, 0, 255, 255].repeat(TEXELS));
        }
        let pass = ctx.new_render_pass_mrt(&colors, Some(&resolves), None);
        // The pass is cleared to red: every attachment of it.
        ctx.begin_pass(Some(pass), PassAction::clear_color(1.0, 0.0, 0.0, 1.0));
        ctx.end_render_pass();
        let mut read = [vec![0u8; TEXELS * 4], vec![0u8; TEXELS * 4]];
        ctx.texture_read_pixels(resolves[0], &mut read[0]);
        ctx.texture_read_pixels(resolves[1], &mut read[1]);
        let [first, second] = read;
        Some((first, second))
    })
    .flatten() else {
        return;
    };
    let red = [255, 0, 0, 255].repeat(TEXELS);
    assert_eq!(first, red, "the first attachment's resolve texture");
    assert_eq!(second, red, "the second attachment's resolve texture");
}
