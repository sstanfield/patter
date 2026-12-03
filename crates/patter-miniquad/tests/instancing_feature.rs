//! `info().features.instancing` is true only where instanced draws work
//! (review of the copy). The layer takes it from the version string: any
//! context whose version does not begin with "2" or "OpenGL ES 2" is said
//! to have it. Instanced arrays (`glVertexAttribDivisor`) are part of
//! OpenGL 3.3, and before that the extension ARB_instanced_arrays; a 3.0,
//! 3.1 or 3.2 context need not have them (the window asks GLX for "2.1 or
//! later"), and neither does anything that calls itself 1.x.
//!
//! Mesa is told to leave the extension out
//! (`MESA_EXTENSION_OVERRIDE=-GL_ARB_instanced_arrays`); it then offers
//! OpenGL 3.2, a context as an older driver gives. With another driver the
//! variable does nothing and the test holds trivially.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test instancing_feature`.
#![cfg(target_os = "linux")]

mod glwin;

use miniquad::{
    Bindings, BlendFactor, BlendState, BufferLayout, BufferSource, BufferType, BufferUsage, Equation, PassAction,
    PipelineParams, ShaderSource, TextureFormat, VertexAttribute, VertexFormat, VertexStep,
};

const VERTEX: &str = "#version 100
attribute vec2 a_pos;
attribute vec4 a_color;
varying vec4 v_color;
void main() {
    gl_Position = vec4(a_pos * 2.0 - 1.0, 0.0, 1.0);
    v_color = a_color / 255.0;
}";

const FRAGMENT: &str = "#version 100
precision mediump float;
varying vec4 v_color;
void main() {
    gl_FragColor = v_color;
}";

#[test]
fn where_instancing_is_claimed_two_instances_are_drawn() {
    // SAFETY: the one test of this process, before it starts a thread:
    // nothing else reads the environment.
    unsafe { std::env::set_var("MESA_EXTENSION_OVERRIDE", "-GL_ARB_instanced_arrays") };
    let Some((version, pixel)) = glwin::with_context(|ctx| {
        let info = ctx.info();
        if !info.features.instancing {
            // Said not to work: nothing to hold the layer to.
            return (info.gl_version_string, None);
        }
        let (vertices, indices) = glwin::quad(ctx);
        // One color for each instance: red, then green. Two more entries,
        // so that a draw that takes the colors by vertex (the divisor not
        // set) stays inside the buffer.
        let colors: [[u8; 4]; 4] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 0, 0], [0, 0, 0, 0]];
        let instances = ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&colors));
        let shader = ctx
            .new_shader(ShaderSource::Glsl { vertex: VERTEX, fragment: FRAGMENT }, glwin::images(&[]))
            .expect("the shader");
        // The instances are added up.
        let added = PipelineParams {
            color_blend: Some(BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::One)),
            ..Default::default()
        };
        let pipeline = ctx.new_pipeline(
            &[BufferLayout::default(), BufferLayout { stride: 4, step_func: VertexStep::PerInstance, step_rate: 1 }],
            &[
                VertexAttribute::with_buffer("a_pos", VertexFormat::Float2, 0),
                VertexAttribute::with_buffer("a_color", VertexFormat::Byte4, 1),
            ],
            shader,
            added,
        );
        let target = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, 1, 1));
        let pass = ctx.new_render_pass(target, None);
        ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 0.0, 0.0, 0.0));
        ctx.apply_pipeline(&pipeline);
        ctx.apply_bindings(&Bindings {
            vertex_buffers: vec![vertices, instances],
            index_buffer: indices,
            images: vec![],
        });
        ctx.draw(0, 6, 2);
        ctx.end_render_pass();
        let mut pixel = [0u8; 4];
        ctx.texture_read_pixels(target, &mut pixel);
        (info.gl_version_string, Some(pixel))
    }) else {
        return;
    };
    if let Some(pixel) = pixel {
        // A red quad and a green quad over the whole target, added.
        assert_eq!(pixel, [255, 255, 0, 255], "two instances drawn on {version:?}, which claims instancing");
    }
}
