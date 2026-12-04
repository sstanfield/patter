//! Misuse of the OpenGL layer that patter never makes does nothing, not a
//! panic (the review's Later list, closed for completeness): a texture
//! update whose data is not the part's size or whose part is outside the
//! texture; applying, drawing with or deleting a deleted pipeline; deleting
//! a shader, a buffer or a render pass twice. The calls after each still
//! work.
//!
//! One test in this file: a process opens one miniquad window. It needs
//! an X server and skips without one; CI runs it under Xvfb
//! (`xvfb-run -a cargo test -p patter-miniquad --test misuse`).
#![cfg(target_os = "linux")]

use std::sync::Mutex;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{
    Bindings, BufferLayout, BufferSource, BufferType, BufferUsage, EventHandler, PipelineParams, ShaderMeta,
    ShaderSource, TextureFormat, TextureParams, UniformBlockLayout, VertexAttribute, VertexFormat, window,
};

const VERTEX: &str = "#version 100
attribute vec2 a_pos;
void main() {
    gl_Position = vec4(a_pos, 0.0, 1.0);
}";

const FRAGMENT: &str = "#version 100
void main() {
    gl_FragColor = vec4(1.0);
}";

/// What a texture holds after the misuse: its pixels as written by the
/// one good update.
static READ: Mutex<Option<Vec<u8>>> = Mutex::new(None);

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

fn misuse() -> Vec<u8> {
    let mut ctx = window::new_rendering_backend();
    let params = TextureParams { width: 2, height: 2, format: TextureFormat::RGBA8, ..Default::default() };
    let texture = ctx.new_render_texture(params);
    // The data is not the part's size; the part is outside the texture.
    ctx.texture_update_part(texture, 0, 0, 2, 2, &[1; 15]);
    ctx.texture_update_part(texture, 1, 1, 2, 2, &[1; 16]);
    ctx.texture_update_part(texture, -1, 0, 1, 1, &[1; 4]);
    ctx.texture_update(texture, &[1; 3]);
    // The good one, read back below.
    let good: Vec<u8> = (0..16).collect();
    ctx.texture_update(texture, &good);

    let meta = ShaderMeta { images: vec![], uniforms: UniformBlockLayout { uniforms: vec![] } };
    let shader = ctx.new_shader(ShaderSource::Glsl { vertex: VERTEX, fragment: FRAGMENT }, meta).expect("the shader");
    let corners: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let vertices = ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&corners));
    let indices = ctx.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(&[0u16, 1, 2]));
    let layout = [BufferLayout::default()];
    let attributes = [VertexAttribute::new("a_pos", VertexFormat::Float2)];
    let pipeline = ctx.new_pipeline(&layout, &attributes, shader, PipelineParams::default());
    let bindings = Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![] };

    // A deleted pipeline: applied, drawn with, deleted again.
    ctx.delete_pipeline(pipeline);
    ctx.begin_default_pass(Default::default());
    ctx.apply_pipeline(&pipeline);
    ctx.apply_bindings(&bindings);
    ctx.apply_uniforms_from_bytes(std::ptr::null(), 0);
    ctx.draw(0, 3, 1);
    ctx.end_render_pass();
    ctx.delete_pipeline(pipeline);
    // No pipeline applied at all.
    ctx.begin_default_pass(Default::default());
    ctx.apply_bindings(&bindings);
    ctx.draw(0, 3, 1);
    ctx.end_render_pass();

    // A shader, a buffer and a render pass deleted twice.
    ctx.delete_shader(shader);
    ctx.delete_shader(shader);
    ctx.delete_buffer(vertices);
    ctx.delete_buffer(vertices);
    // A deleted buffer written, measured, bound and drawn with.
    ctx.buffer_update(vertices, BufferSource::slice(&corners));
    assert_eq!(ctx.buffer_size(vertices), 0);
    // An index buffer written with indices of another size, or too many.
    ctx.buffer_update(indices, BufferSource::slice(&[0u32, 1, 2]));
    ctx.buffer_update(indices, BufferSource::slice(&[0u16; 4]));
    let target = ctx.new_render_texture(params);
    let pass = ctx.new_render_pass(target, None);
    ctx.delete_render_pass(pass);
    ctx.delete_render_pass(pass);
    ctx.begin_pass(Some(pass), Default::default());
    ctx.end_render_pass();

    // Still working: a new pipeline draws.
    let shader = ctx.new_shader(
        ShaderSource::Glsl { vertex: VERTEX, fragment: FRAGMENT },
        ShaderMeta { images: vec![], uniforms: UniformBlockLayout { uniforms: vec![] } },
    );
    let shader = shader.expect("the shader again");
    let vertices = ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&corners));
    let pipeline = ctx.new_pipeline(&layout, &attributes, shader, PipelineParams::default());
    ctx.begin_default_pass(Default::default());
    ctx.apply_pipeline(&pipeline);
    let deleted = ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&corners));
    ctx.delete_buffer(deleted);
    ctx.apply_bindings(&Bindings { vertex_buffers: vec![deleted], index_buffer: indices, images: vec![] });
    ctx.draw(0, 3, 1);
    ctx.apply_bindings(&Bindings { vertex_buffers: vec![], index_buffer: indices, images: vec![] });
    ctx.draw(0, 3, 1);
    ctx.apply_bindings(&Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![] });
    ctx.draw(0, 3, 1);
    ctx.end_render_pass();

    let mut read = vec![0u8; 16];
    ctx.texture_read_pixels(texture, &mut read);
    read
}

#[test]
fn misuse_of_the_gl_layer_does_nothing() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let conf = Conf {
        window_title: String::from("patter-miniquad misuse test"),
        window_width: 64,
        window_height: 64,
        platform: Platform { linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || {
        *READ.lock().unwrap() = Some(misuse());
        Box::new(Stage)
    });
    let want: Vec<u8> = (0..16).collect();
    assert_eq!(READ.lock().unwrap().as_deref(), Some(&want[..]));
}
