//! A draw's counts are checked against the buffers bound (the review of
//! the copy, its Later list). `draw` handed its counts to
//! `glDrawElementsInstanced` as they came: a count past the index buffer,
//! an index past the vertex buffer or an instance past the instance
//! buffer had OpenGL read past the buffer's end, from a safe function. Such
//! a draw now does nothing (no panic); a draw within the buffers is drawn.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test draw_counts`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{AssertUnwindSafe, catch_unwind};

use miniquad::{
    Bindings, BufferId, BufferLayout, BufferSource, BufferType, BufferUsage, PassAction, Pipeline, PipelineParams,
    RenderPass, RenderingBackend, ShaderSource, TextureFormat, TextureId, VertexAttribute, VertexFormat, VertexStep,
};

const SOLID: &str = "#version 100
precision mediump float;
void main() {
    gl_FragColor = vec4(1.0, 0.5, 0.25, 1.0);
}";

/// The unit quad moved by a per-instance offset.
const INSTANCED_VS: &str = "#version 100
attribute vec2 a_pos;
attribute vec2 a_off;
void main() {
    gl_Position = vec4((a_pos + a_off) * 2.0 - 1.0, 0.0, 1.0);
}";

const SIZE: u32 = 4;

struct Target {
    pass: RenderPass,
    texture: TextureId,
}

/// Whether `draw` put anything into the cleared target.
fn draws(ctx: &mut dyn RenderingBackend, target: &Target, draw: impl FnOnce(&mut dyn RenderingBackend)) -> bool {
    ctx.begin_pass(Some(target.pass), PassAction::clear_color(0.0, 0.0, 0.0, 0.0));
    draw(ctx);
    ctx.end_render_pass();
    let mut read = vec![0u8; (SIZE * SIZE * 4) as usize];
    ctx.texture_read_pixels(target.texture, &mut read);
    read.iter().any(|&b| b != 0)
}

fn bind(ctx: &mut dyn RenderingBackend, pipeline: &Pipeline, vertex_buffers: Vec<BufferId>, index_buffer: BufferId) {
    ctx.apply_pipeline(pipeline);
    ctx.apply_bindings(&Bindings { vertex_buffers, index_buffer, images: vec![] });
}

fn index_buffer(ctx: &mut dyn RenderingBackend, indices: &[u16]) -> BufferId {
    ctx.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(indices))
}

fn instanced(ctx: &mut dyn RenderingBackend, step_rate: i32) -> Pipeline {
    let shader = ctx
        .new_shader(ShaderSource::Glsl { vertex: INSTANCED_VS, fragment: SOLID }, glwin::images(&[]))
        .expect("the shader");
    ctx.new_pipeline(
        &[
            BufferLayout::default(),
            BufferLayout { step_func: VertexStep::PerInstance, step_rate, ..Default::default() },
        ],
        &[
            VertexAttribute::with_buffer("a_pos", VertexFormat::Float2, 0),
            VertexAttribute::with_buffer("a_off", VertexFormat::Float2, 1),
        ],
        shader,
        PipelineParams::default(),
    )
}

#[test]
fn a_draw_past_its_buffers_draws_nothing() {
    let Some(results) = glwin::with_context(|ctx| {
        let texture = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, SIZE, SIZE));
        let target = Target { pass: ctx.new_render_pass(texture, None), texture };
        let (vertices, indices) = glwin::quad(ctx);
        let pipeline = glwin::quad_pipeline(ctx, SOLID, glwin::images(&[]), PipelineParams::default());
        let far = index_buffer(ctx, &[0, 1, 2, 0, 2, 9]);
        // One instance, at no offset.
        let one = ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&[0.0f32, 0.0]));
        let per_instance = instanced(ctx, 1);
        let per_two = instanced(ctx, 2);

        let mut results: Vec<(&'static str, bool, bool)> = Vec::new();
        let mut case = |name: &'static str, want: bool, draw: &dyn Fn(&mut dyn RenderingBackend)| {
            let drawn = catch_unwind(AssertUnwindSafe(|| draws(ctx, &target, draw)));
            match drawn {
                Ok(drawn) => results.push((name, want, drawn)),
                Err(_) => results.push((name, want, !want)),
            }
        };
        let quad = |ctx: &mut dyn RenderingBackend| bind(ctx, &pipeline, vec![vertices], indices);
        case("the six indices", true, &|ctx| {
            quad(ctx);
            ctx.draw(0, 6, 1);
        });
        case("a count past the index buffer", false, &|ctx| {
            quad(ctx);
            ctx.draw(0, 600, 1);
        });
        case("a start past the index buffer", false, &|ctx| {
            quad(ctx);
            ctx.draw(3, 6, 1);
        });
        case("a negative count", false, &|ctx| {
            quad(ctx);
            ctx.draw(0, -6, 1);
        });
        case("a negative start", false, &|ctx| {
            quad(ctx);
            ctx.draw(-1, 6, 1);
        });
        case("an index past the vertex buffer", false, &|ctx| {
            bind(ctx, &pipeline, vec![vertices], far);
            ctx.draw(0, 6, 1);
        });
        case("the indices before it", true, &|ctx| {
            bind(ctx, &pipeline, vec![vertices], far);
            ctx.draw(0, 3, 1);
        });
        case("one instance of one", true, &|ctx| {
            bind(ctx, &per_instance, vec![vertices, one], indices);
            ctx.draw(0, 6, 1);
        });
        case("two instances of one", false, &|ctx| {
            bind(ctx, &per_instance, vec![vertices, one], indices);
            ctx.draw(0, 6, 2);
        });
        case("two instances of one, one element for two", true, &|ctx| {
            bind(ctx, &per_two, vec![vertices, one], indices);
            ctx.draw(0, 6, 2);
        });
        case("three instances, one element for two", false, &|ctx| {
            bind(ctx, &per_two, vec![vertices, one], indices);
            ctx.draw(0, 6, 3);
        });
        case("no index buffer bound (after a pass ended)", false, &|ctx| {
            ctx.apply_pipeline(&pipeline);
            ctx.draw(0, 6, 1);
        });
        case("the six indices again", true, &|ctx| {
            quad(ctx);
            ctx.draw(0, 6, 1);
        });
        results
    }) else {
        return;
    };
    let wrong: Vec<_> = results.iter().filter(|(_, want, got)| want != got).collect();
    assert!(wrong.is_empty(), "(case, should draw, drew or panicked): {wrong:?}");
}
