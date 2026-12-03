//! `apply_uniforms` reads no more than the bytes it is given (review of
//! the copy). Its check, `offset <= size - words`, compares an offset
//! counted in 4-byte words with a size counted in bytes, and leaves out
//! arrays: a block shorter than the shader's layout passes it, and the
//! uniforms behind the block's end are read from whatever follows it in
//! memory.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test uniforms_len`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{catch_unwind, AssertUnwindSafe};

use miniquad::{
    Bindings, PassAction, PipelineParams, ShaderMeta, TextureFormat, UniformBlockLayout, UniformDesc, UniformType,
};

const FRAGMENT: &str = "#version 100
precision mediump float;
uniform vec4 u_first;
uniform vec4 u_second;
void main() {
    gl_FragColor = u_first * 0.0 + u_second;
}";

/// The 16 bytes the caller hands over (`u_first`), and after them what
/// lies behind in memory: were it read as `u_second`, the pixel would be
/// this color, (255, 0, 255, 255).
const MEMORY: [f32; 8] = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0];

#[test]
fn uniforms_are_not_read_from_behind_the_block() {
    let Some((pixel, refused)) = glwin::with_context(|ctx| {
        let (vertices, indices) = glwin::quad(ctx);
        let meta = ShaderMeta {
            images: vec![],
            uniforms: UniformBlockLayout {
                uniforms: vec![
                    UniformDesc::new("u_first", UniformType::Float4),
                    UniformDesc::new("u_second", UniformType::Float4),
                ],
            },
        };
        let pipeline = glwin::quad_pipeline(ctx, FRAGMENT, meta, PipelineParams::default());
        let target = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 1, 1));
        let pass = ctx.new_render_pass(target, None);
        ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 0.0, 0.0, 0.0));
        ctx.apply_pipeline(&pipeline);
        ctx.apply_bindings(&Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![] });
        // The layout is 32 bytes; the block is said to be 16. Refusing it
        // (the layer's "does not match shader uniforms layout" panic) is
        // the right answer; so is leaving `u_second` as it was, zero.
        let block = MEMORY.as_ptr().cast::<u8>();
        let refused = catch_unwind(AssertUnwindSafe(|| ctx.apply_uniforms_from_bytes(block, 16))).is_err();
        ctx.draw(0, 6, 1);
        ctx.end_render_pass();
        let mut pixel = [0u8; 4];
        ctx.texture_read_pixels(target, &mut pixel);
        (pixel, refused)
    }) else {
        return;
    };
    assert_ne!(pixel, [255, 0, 255, 255], "u_second was read from behind the 16-byte block (refused: {refused})");
}
