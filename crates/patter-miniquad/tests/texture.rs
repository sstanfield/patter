//! A texture made after another was deleted gets its own pixels (patter's:
//! tf-updates.md M-7). OpenGL gives a deleted texture's name to the next
//! one; upstream's binding cache still said the name was bound and skipped
//! the bind, so the new texture's storage and pixels went elsewhere.
//!
//! One test in this file: a process opens one miniquad window. It needs
//! an X server and skips without one; CI runs it under Xvfb
//! (`xvfb-run -a cargo test -p patter-miniquad --test texture`).
#![cfg(target_os = "linux")]

use std::sync::Mutex;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{
    window, Bindings, BufferLayout, BufferSource, BufferType, BufferUsage, EventHandler, PipelineParams, ShaderMeta,
    ShaderSource, UniformBlockLayout, VertexAttribute, VertexFormat,
};

const VERTEX: &str = "#version 100
attribute vec2 a_pos;
varying lowp vec2 v_uv;
void main() {
    gl_Position = vec4(a_pos, 0.0, 1.0);
    v_uv = a_pos;
}";

const FRAGMENT: &str = "#version 100
varying lowp vec2 v_uv;
uniform sampler2D u_tex;
void main() {
    gl_FragColor = texture2D(u_tex, v_uv);
}";

/// The second texture's pixels as written, 2 by 2, each different.
const WRITTEN: [u8; 16] = [10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255];

/// The second texture's pixels as read back.
static READ: Mutex<Option<Vec<u8>>> = Mutex::new(None);

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

/// Draws with one texture, so that it is the one bound; deletes it; makes
/// another and reads that one back.
fn delete_and_make() -> Vec<u8> {
    let mut ctx = window::new_rendering_backend();
    let first = ctx.new_texture_from_rgba8(1, 1, &[255, 0, 0, 255]);
    let meta = ShaderMeta { images: vec![String::from("u_tex")], uniforms: UniformBlockLayout { uniforms: vec![] } };
    let shader = ctx.new_shader(ShaderSource::Glsl { vertex: VERTEX, fragment: FRAGMENT }, meta).expect("the shader");
    let corners: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let vertices = ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&corners));
    let indices = ctx.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(&[0u16, 1, 2]));
    let pipeline = ctx.new_pipeline(
        &[BufferLayout::default()],
        &[VertexAttribute::new("a_pos", VertexFormat::Float2)],
        shader,
        PipelineParams::default(),
    );
    ctx.begin_default_pass(Default::default());
    ctx.apply_pipeline(&pipeline);
    ctx.apply_bindings(&Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![first] });
    ctx.draw(0, 3, 1);
    ctx.end_render_pass();

    ctx.delete_texture(first);
    let second = ctx.new_texture_from_rgba8(2, 2, &WRITTEN);
    let mut read = vec![0u8; WRITTEN.len()];
    ctx.texture_read_pixels(second, &mut read);
    read
}

#[test]
fn a_texture_made_after_a_deletion_holds_its_own_pixels() {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return;
    }
    let conf = Conf {
        window_title: String::from("patter-miniquad texture test"),
        window_width: 64,
        window_height: 64,
        platform: Platform { linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || {
        // The window's GL context is current here.
        *READ.lock().unwrap() = Some(delete_and_make());
        Box::new(Stage)
    });
    assert_eq!(READ.lock().unwrap().as_deref(), Some(&WRITTEN[..]));
}
