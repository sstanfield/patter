//! A pipeline whose shader was deleted (the review of the copy, its Later
//! list). `delete_shader` left the pipelines made from it, and applying
//! one panicked (the shader's table had no entry). Now such a pipeline
//! does nothing: applying it, its bindings, its uniforms and its draws
//! draw nothing, and the other pipelines draw as before.
//!
//! One test in this file (one window a process); under Xvfb:
//! `xvfb-run -a cargo test -p patter-miniquad --test deleted_shader`.
#![cfg(target_os = "linux")]

mod glwin;

use std::panic::{AssertUnwindSafe, catch_unwind};

use miniquad::{
    Bindings, BufferLayout, PassAction, PipelineParams, RenderingBackend, ShaderSource, TextureFormat,
    UniformBlockLayout, UniformDesc, UniformType, UniformsSource, VertexAttribute, VertexFormat,
};

const SOLID: &str = "#version 100
precision mediump float;
uniform vec4 u_color;
void main() {
    gl_FragColor = u_color;
}";

const SIZE: u32 = 4;

#[test]
fn a_pipeline_whose_shader_is_gone_draws_nothing() {
    let Some(results) = glwin::with_context(|ctx| {
        let texture = ctx.new_render_texture(glwin::params(TextureFormat::RGBA8, SIZE, SIZE));
        let pass = ctx.new_render_pass(texture, None);
        let (vertices, indices) = glwin::quad(ctx);
        let meta = || miniquad::ShaderMeta {
            images: vec![],
            uniforms: UniformBlockLayout { uniforms: vec![UniformDesc::new("u_color", UniformType::Float4)] },
        };
        let shader = |ctx: &mut dyn RenderingBackend| {
            ctx.new_shader(ShaderSource::Glsl { vertex: glwin::QUAD_VS, fragment: SOLID }, meta()).expect("the shader")
        };
        let attributes = [VertexAttribute::new("a_pos", VertexFormat::Float2)];
        let (gone, kept) = (shader(ctx), shader(ctx));
        let orphan = ctx.new_pipeline(&[BufferLayout::default()], &attributes, gone, PipelineParams::default());
        let live = ctx.new_pipeline(&[BufferLayout::default()], &attributes, kept, PipelineParams::default());

        // Drawn with the orphan first, so its program is the one in use.
        let draw = |ctx: &mut dyn RenderingBackend, pipeline| {
            ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 0.0, 0.0, 0.0));
            ctx.apply_pipeline(&pipeline);
            ctx.apply_bindings(&Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![] });
            ctx.apply_uniforms(UniformsSource::table(&[1.0f32, 0.5, 0.25, 1.0]));
            ctx.draw(0, 6, 1);
            ctx.end_render_pass();
            let mut read = vec![0u8; (SIZE * SIZE * 4) as usize];
            ctx.texture_read_pixels(texture, &mut read);
            read.iter().any(|&b| b != 0)
        };
        let mut results: Vec<(&'static str, Result<bool, ()>)> = Vec::new();
        results.push(("the orphan before", catch_unwind(AssertUnwindSafe(|| draw(ctx, orphan))).map_err(|_| ())));
        ctx.delete_shader(gone);
        results.push(("the orphan after", catch_unwind(AssertUnwindSafe(|| draw(ctx, orphan))).map_err(|_| ())));
        results.push(("the other pipeline", catch_unwind(AssertUnwindSafe(|| draw(ctx, live))).map_err(|_| ())));
        // A pipeline made from the deleted shader is one more orphan.
        let late = catch_unwind(AssertUnwindSafe(|| {
            ctx.new_pipeline(&[BufferLayout::default()], &attributes, gone, PipelineParams::default())
        }));
        match late {
            Ok(late) => {
                results.push(("one made after", catch_unwind(AssertUnwindSafe(|| draw(ctx, late))).map_err(|_| ())));
                ctx.delete_pipeline(late);
            }
            Err(_) => results.push(("one made after", Err(()))),
        }
        results.push(("the other pipeline again", catch_unwind(AssertUnwindSafe(|| draw(ctx, live))).map_err(|_| ())));
        ctx.delete_pipeline(orphan);
        results
    }) else {
        return;
    };
    let want = [
        ("the orphan before", Ok(true)),
        ("the orphan after", Ok(false)),
        ("the other pipeline", Ok(true)),
        ("one made after", Ok(false)),
        ("the other pipeline again", Ok(true)),
    ];
    assert_eq!(results, want, "(case, Ok(drew) or Err: panicked)");
}
