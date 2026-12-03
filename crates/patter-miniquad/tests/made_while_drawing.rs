//! Making a shader or a render pass does not change what the next draw
//! uses (review of the copy). `new_buffer` and `new_texture` put the
//! binding they borrowed back; `new_shader` leaves its new program
//! current and `new_render_pass` leaves the window's framebuffer bound,
//! while the layer's cache still names the pipeline and the pass that
//! were applied: the draw that follows goes through the wrong program, or
//! into the window.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test made_while_drawing`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::{Bindings, PassAction, PipelineParams, TextureFormat};

const RED: &str = "#version 100
precision mediump float;
void main() {
    gl_FragColor = vec4(1.0, 0.0, 0.0, 1.0);
}";

const GREEN: &str = "#version 100
precision mediump float;
void main() {
    gl_FragColor = vec4(0.0, 1.0, 0.0, 1.0);
}";

#[test]
fn a_shader_or_a_pass_made_between_begin_and_draw_leaves_the_draw_alone() {
    let Some((after_shader, after_pass)) = glwin::with_context(|ctx| {
        let (vertices, indices) = glwin::quad(ctx);
        let bindings = Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![] };
        let red = glwin::quad_pipeline(ctx, RED, glwin::images(&[]), PipelineParams::default());
        let single = glwin::params(TextureFormat::RGBA8, 1, 1);

        // A shader made after the pipeline was applied.
        let target = ctx.new_render_texture(single);
        let pass = ctx.new_render_pass(target, None);
        ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 0.0, 0.0, 1.0));
        ctx.apply_pipeline(&red);
        let _green = glwin::quad_pipeline(ctx, GREEN, glwin::images(&[]), PipelineParams::default());
        ctx.apply_bindings(&bindings);
        ctx.draw(0, 6, 1);
        ctx.end_render_pass();
        let mut after_shader = [0u8; 4];
        ctx.texture_read_pixels(target, &mut after_shader);

        // A pass made after this one was begun.
        let target = ctx.new_render_texture(single);
        let pass = ctx.new_render_pass(target, None);
        ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 0.0, 0.0, 1.0));
        let other = ctx.new_render_texture(single);
        let _other = ctx.new_render_pass(other, None);
        ctx.apply_pipeline(&red);
        ctx.apply_bindings(&bindings);
        ctx.draw(0, 6, 1);
        ctx.end_render_pass();
        let mut after_pass = [0u8; 4];
        ctx.texture_read_pixels(target, &mut after_pass);

        (after_shader, after_pass)
    }) else {
        return;
    };
    // Both are the red quad: drawn with the pipeline that was applied (a
    // shader having been made since), and into the pass that was begun
    // (another pass having been made since).
    let red = [255, 0, 0, 255];
    assert_eq!((after_shader, after_pass), (red, red), "(after a shader was made, after a pass was made)");
}
