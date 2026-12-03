//! A render pass over a framebuffer OpenGL cannot draw into is an error
//! the caller sees (the review of the copy, its Later list). Upstream made
//! the framebuffer and never asked whether it was complete: the pass was
//! handed back, and its draws went nowhere (or were errors OpenGL kept to
//! itself). `try_new_render_pass` and `try_new_render_pass_mrt` say so.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test pass_incomplete`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{AssertUnwindSafe, catch_unwind};

use miniquad::{PassAction, RenderPassError, TextureFormat};

#[test]
fn an_incomplete_framebuffer_is_an_error() {
    let Some((depth_as_color, empty, none, resolves, good)) = glwin::with_context(|ctx| {
        // A depth texture cannot be a color attachment.
        let depth = ctx.new_render_texture(glwin::params(TextureFormat::Depth, 4, 4));
        let depth_as_color = ctx.try_new_render_pass(depth, None).map(|_| ());
        // Nor can an image with no pixels.
        let zero = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 0, 0));
        let empty = ctx.try_new_render_pass(zero, None).map(|_| ());
        // No attachment at all (upstream panicked).
        let none = catch_unwind(AssertUnwindSafe(|| ctx.try_new_render_pass_mrt(&[], None, None).map(|_| ())));
        // More resolve images than color images (upstream indexed past
        // its list of attachments).
        let color = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 4, 4));
        let (r1, r2) = (
            ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 4, 4)),
            ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 4, 4)),
        );
        let resolves =
            catch_unwind(AssertUnwindSafe(|| ctx.try_new_render_pass_mrt(&[color], Some(&[r1, r2]), None).map(|_| ())));
        // And one that works, drawn into.
        let good = ctx.try_new_render_pass(color, None).map(|pass| {
            ctx.begin_pass(Some(pass), PassAction::clear_color(1.0, 0.0, 0.0, 1.0));
            ctx.end_render_pass();
            let mut read = vec![0u8; 4 * 4 * 4];
            ctx.texture_read_pixels(color, &mut read);
            read[..4].to_vec()
        });
        (depth_as_color, empty, none, resolves, good)
    }) else {
        return;
    };
    assert!(
        matches!(depth_as_color, Err(RenderPassError::Incomplete(_))),
        "a depth texture as color: {depth_as_color:?}"
    );
    assert!(matches!(empty, Err(RenderPassError::Incomplete(_))), "an empty image: {empty:?}");
    assert!(matches!(none, Ok(Err(RenderPassError::NoAttachments))), "no attachment: {none:?}");
    assert!(matches!(resolves, Ok(Err(RenderPassError::Resolves { .. }))), "two resolves for one color: {resolves:?}");
    assert_eq!(good, Ok(vec![255, 0, 0, 255]), "a complete pass");
}
