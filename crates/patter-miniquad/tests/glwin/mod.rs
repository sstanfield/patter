//! Shared by the GL layer's tests (the review of the copy): a small X11
//! window whose OpenGL context is current while the test's closure runs,
//! and a way to see what a texture holds without `texture_read_pixels`
//! (drawn one texel per pixel into an RGBA8 target).
//!
//! Each test file holds one test: a process opens one miniquad window.
//! They need an X server and skip without one
//! (`xvfb-run -a cargo test -p patter-miniquad --test <name>`).
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use miniquad::conf::{Conf, LinuxBackend, LinuxX11Gl, Platform};
use miniquad::{
    window, Bindings, BufferId, BufferLayout, BufferSource, BufferType, BufferUsage, EventHandler, FilterMode,
    MipmapFilterMode, PassAction, Pipeline, PipelineParams, RenderingBackend, ShaderMeta, ShaderSource, TextureFormat,
    TextureId, TextureKind, TextureParams, TextureWrap, UniformBlockLayout, VertexAttribute, VertexFormat,
};

struct Stage;

impl EventHandler for Stage {
    fn update(&mut self) {
        window::order_quit();
    }
    fn draw(&mut self) {}
}

/// Runs `f` on the GL layer of a new window (`gl`: GLX gives desktop
/// OpenGL, EGL gives OpenGL ES) and returns what it returned; `None`
/// (skipped) without a display.
pub fn with_context_on<T: 'static>(
    gl: LinuxX11Gl,
    f: impl FnOnce(&mut dyn RenderingBackend) -> T + 'static,
) -> Option<T> {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("skipped: no DISPLAY (run under xvfb-run)");
        return None;
    }
    let conf = Conf {
        window_title: String::from("patter-miniquad GL test"),
        window_width: 64,
        window_height: 64,
        platform: Platform { linux_backend: LinuxBackend::X11Only, linux_x11_gl: gl, ..Default::default() },
        ..Default::default()
    };
    let out = Rc::new(RefCell::new(None));
    let slot = out.clone();
    miniquad::start(conf, move || {
        // The window's GL context is current here.
        let mut ctx = window::new_rendering_backend();
        *slot.borrow_mut() = Some(f(&mut *ctx));
        Box::new(Stage)
    });
    let got = out.borrow_mut().take();
    assert!(got.is_some(), "the window never ran the test");
    got
}

/// [`with_context_on`] with GLX: what patter's window on X11 has.
pub fn with_context<T: 'static>(f: impl FnOnce(&mut dyn RenderingBackend) -> T + 'static) -> Option<T> {
    with_context_on(LinuxX11Gl::GLXOnly, f)
}

/// Texture parameters as patter's renderer sets them: no filtering, no
/// mipmaps, clamped.
pub fn params(format: TextureFormat, width: u32, height: u32) -> TextureParams {
    TextureParams {
        kind: TextureKind::Texture2D,
        format,
        wrap: TextureWrap::Clamp,
        min_filter: FilterMode::Nearest,
        mag_filter: FilterMode::Nearest,
        mipmap_filter: MipmapFilterMode::None,
        width,
        height,
        allocate_mipmaps: false,
        sample_count: 1,
    }
}

pub const QUAD_VS: &str = "#version 100
attribute vec2 a_pos;
varying vec2 v_uv;
void main() {
    gl_Position = vec4(a_pos * 2.0 - 1.0, 0.0, 1.0);
    v_uv = a_pos;
}";

const TEXTURE_FS: &str = "#version 100
precision mediump float;
varying vec2 v_uv;
uniform sampler2D u_tex;
void main() {
    gl_FragColor = texture2D(u_tex, v_uv);
}";

/// A unit quad (`a_pos` from 0 to 1) and its indices.
pub fn quad(ctx: &mut dyn RenderingBackend) -> (BufferId, BufferId) {
    let corners: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let vertices = ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&corners));
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
    let indices = ctx.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(&indices));
    (vertices, indices)
}

/// A pipeline over [`quad`] with [`QUAD_VS`] and `fragment`.
pub fn quad_pipeline(
    ctx: &mut dyn RenderingBackend,
    fragment: &str,
    meta: ShaderMeta,
    params: PipelineParams,
) -> Pipeline {
    let shader = ctx.new_shader(ShaderSource::Glsl { vertex: QUAD_VS, fragment }, meta).expect("the shader");
    ctx.new_pipeline(&[BufferLayout::default()], &[VertexAttribute::new("a_pos", VertexFormat::Float2)], shader, params)
}

/// A shader's description with no uniforms but these images.
pub fn images(names: &[&str]) -> ShaderMeta {
    ShaderMeta {
        images: names.iter().map(|n| n.to_string()).collect(),
        uniforms: UniformBlockLayout { uniforms: vec![] },
    }
}

/// What a shader sees of `texture` (`width` by `height`, not filtered):
/// drawn texel for pixel into an RGBA8 target, which is read back. Four
/// bytes a texel, in the order of the upload (OpenGL's first row is the
/// first row of the data).
pub fn drawn(ctx: &mut dyn RenderingBackend, texture: TextureId, width: u32, height: u32) -> Vec<u8> {
    let (vertices, indices) = quad(ctx);
    let pipeline = quad_pipeline(ctx, TEXTURE_FS, images(&["u_tex"]), PipelineParams::default());
    let target = ctx.new_render_texture(params(TextureFormat::RGBA8, width, height));
    let pass = ctx.new_render_pass(target, None);
    ctx.begin_pass(Some(pass), PassAction::clear_color(0.0, 0.0, 0.0, 0.0));
    ctx.apply_pipeline(&pipeline);
    ctx.apply_bindings(&Bindings { vertex_buffers: vec![vertices], index_buffer: indices, images: vec![texture] });
    ctx.draw(0, 6, 1);
    ctx.end_render_pass();
    let mut read = vec![0u8; (width * height * 4) as usize];
    ctx.texture_read_pixels(target, &mut read);
    ctx.delete_render_pass(pass);
    ctx.delete_buffer(vertices);
    ctx.delete_buffer(indices);
    read
}
