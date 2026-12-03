//! A pass's clear clears, whatever the last pipeline wrote (review of the
//! copy). The color mask is pipeline state the layer caches
//! (`set_color_write`) and never puts back; `glClear` obeys it. After a
//! pipeline that writes no color (or no alpha: `PipelineParams`'s own
//! example for windows), the next `begin_pass` clears nothing of what the
//! mask holds back, and the last frame's picture stays.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test clear_mask`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::{Bindings, PassAction, PipelineParams, TextureFormat};

const BLUE: &str = "#version 100
precision mediump float;
void main() {
    gl_FragColor = vec4(0.0, 0.0, 1.0, 1.0);
}";

#[test]
fn a_clear_is_not_held_back_by_the_last_pipelines_color_mask() {
    let Some(pixel) = glwin::with_context(|ctx| {
        let (vertices, indices) = glwin::quad(ctx);
        let silent = PipelineParams { color_write: (false, false, false, false), ..Default::default() };
        let pipeline = glwin::quad_pipeline(ctx, BLUE, glwin::images(&[]), silent);
        let target = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 1, 1));
        let pass = ctx.new_render_pass(target, None);
        // One frame: cleared to red, then a draw that writes no color.
        ctx.begin_pass(Some(pass), PassAction::clear_color(1.0, 0.0, 0.0, 1.0));
        ctx.apply_pipeline(&pipeline);
        ctx.apply_bindings(&Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![] });
        ctx.draw(0, 6, 1);
        ctx.end_render_pass();
        // The next frame: cleared to green.
        ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 1.0, 0.0, 1.0));
        ctx.end_render_pass();
        let mut pixel = [0u8; 4];
        ctx.texture_read_pixels(target, &mut pixel);
        pixel
    }) else {
        return;
    };
    assert_eq!(pixel, [0, 255, 0, 255], "the target after it was cleared to green");
}
