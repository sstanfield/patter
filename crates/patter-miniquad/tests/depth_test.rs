//! A pipeline's `depth_test` is applied whether or not it writes depth
//! (review of the copy). `apply_pipeline` turns `GL_DEPTH_TEST` on only
//! when `depth_write` is set and off otherwise, and never sets
//! `glDepthMask`: a pipeline that tests and does not write (what is drawn
//! over a scene without hiding it from later draws) is not tested at all.
//! patter draws without depth; this is the layer's contract only.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test depth_test`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::{
    Bindings, BufferLayout, Comparison, PassAction, PipelineParams, ShaderMeta, ShaderSource, TextureFormat,
    UniformBlockLayout, UniformDesc, UniformType, UniformsSource, VertexAttribute, VertexFormat,
};

const VERTEX: &str = "#version 100
attribute vec2 a_pos;
uniform float u_z;
void main() {
    gl_Position = vec4(a_pos * 2.0 - 1.0, u_z, 1.0);
}";

const FRAGMENT: &str = "#version 100
precision mediump float;
uniform vec4 u_color;
void main() {
    gl_FragColor = u_color;
}";

#[repr(C)]
struct Uniforms {
    z: f32,
    color: [f32; 4],
}

#[test]
fn a_pipeline_that_tests_depth_without_writing_it_is_tested() {
    let Some(pixel) = glwin::with_context(|ctx| {
        let (vertices, indices) = glwin::quad(ctx);
        let bindings = Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![] };
        let meta = ShaderMeta {
            images: vec![],
            uniforms: UniformBlockLayout {
                uniforms: vec![
                    UniformDesc::new("u_z", UniformType::Float1),
                    UniformDesc::new("u_color", UniformType::Float4),
                ],
            },
        };
        let shader = ctx.new_shader(ShaderSource::Glsl { vertex: VERTEX, fragment: FRAGMENT }, meta).expect("shader");
        let mut pipeline = |depth_write| {
            ctx.new_pipeline(
                &[BufferLayout::default()],
                &[VertexAttribute::new("a_pos", VertexFormat::Float2)],
                shader,
                PipelineParams { depth_test: Comparison::LessOrEqual, depth_write, ..Default::default() },
            )
        };
        let (writing, testing) = (pipeline(true), pipeline(false));
        let color = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 1, 1));
        let depth = ctx.new_render_texture(glwin::params(TextureFormat::Depth, 1, 1));
        let pass = ctx.new_render_pass(color, Some(depth));
        // Depth is cleared to 1, the far end.
        ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 0.0, 0.0, 1.0));
        // Red, near (z = -0.5 is depth 0.25), written to the depth buffer.
        ctx.apply_pipeline(&writing);
        ctx.apply_bindings(&bindings);
        ctx.apply_uniforms(UniformsSource::table(&Uniforms { z: -0.5, color: [1.0, 0.0, 0.0, 1.0] }));
        ctx.draw(0, 6, 1);
        // Green, behind it (z = 0.5 is depth 0.75): fails "less or equal".
        ctx.apply_pipeline(&testing);
        ctx.apply_bindings(&bindings);
        ctx.apply_uniforms(UniformsSource::table(&Uniforms { z: 0.5, color: [0.0, 1.0, 0.0, 1.0] }));
        ctx.draw(0, 6, 1);
        ctx.end_render_pass();
        let mut pixel = [0u8; 4];
        ctx.texture_read_pixels(color, &mut pixel);
        pixel
    }) else {
        return;
    };
    assert_eq!(pixel, [255, 0, 0, 255], "the near red quad, with a green one drawn behind it afterwards");
}
