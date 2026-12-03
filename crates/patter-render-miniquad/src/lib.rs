//! The OpenGL backend (`PLAN.md` 14.3): a `Renderer` on miniquad's
//! OpenGL context (GL 3.3 / GLES 3, for instancing), for X11 and Wayland
//! (macOS draws with `patter-render-metal`).
//!
//! Three instanced draws per frame over one unit quad: cell backgrounds,
//! glyphs (one draw per atlas page), decorations. The shaders reproduce
//! `patter-render-soft` (the specification): the same geometry, coverage
//! gamma, blending and decoration patterns, in float arithmetic that is exact
//! for the integers involved. `examples/check.rs` compares the two.
//!
//! Everything here is Linux only, as miniquad is; on other targets the
//! crate is empty. `tests/patterns.rs` (the decoration shader's arithmetic,
//! restated in Rust) does not use the library and runs everywhere.

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use patter_platform::miniquad::{
    Bindings, BlendFactor, BlendState, BlendValue, BufferId, BufferLayout, BufferSource, BufferType, BufferUsage,
    Equation, FilterMode, MipmapFilterMode, PassAction, Pipeline, PipelineParams, RenderPass, RenderingBackend,
    ShaderMeta, ShaderSource, TextureAccess, TextureFormat, TextureId, TextureKind, TextureParams, TextureSource,
    TextureWrap, UniformBlockLayout, UniformDesc, UniformType, UniformsSource, VertexAttribute, VertexFormat,
    VertexStep,
};
use patter_render::{
    AtlasFormat, AtlasUpdate, BgInstance, Frame, GlyphInstance, RectInstance, Renderer, Rgba, Size, UiBatch,
    UiBitmapOp, UiFrame, UiQuad, WindowRenderer,
};

const HEADER_VS: &str = "#version 100\n";
const HEADER_FS: &str = "#version 100\n#ifdef GL_FRAGMENT_PRECISION_HIGH\nprecision highp float;\n#else\nprecision mediump float;\n#endif\n";

/// Pixel to clip space; `u_viewport` is the target size in pixels.
const COMMON_VS: &str = "
uniform vec2 u_viewport;
uniform vec2 u_cell;
uniform vec2 u_pad;
uniform float u_page;
uniform vec2 u_texsize;
vec4 clip(vec2 p) { return vec4(p.x / u_viewport.x * 2.0 - 1.0, 1.0 - p.y / u_viewport.y * 2.0, 0.0, 1.0); }
// miniquad passes 16-bit attributes unsigned: undo two's complement.
float s16(float v) { return v >= 32768.0 ? v - 65536.0 : v; }
";

const BG_VS: &str = "
attribute vec2 a_corner;
attribute vec4 a_cell;
attribute vec4 a_color;
varying vec4 v_color;
void main() {
    vec2 p0 = u_pad + a_cell.xy * u_cell;
    float right = mod(a_cell.w, 2.0);
    float down = mod(floor(a_cell.w / 2.0), 2.0);
    vec2 p1 = vec2(right > 0.5 ? u_viewport.x : p0.x + a_cell.z * u_cell.x,
                   down > 0.5 ? u_viewport.y : p0.y + u_cell.y);
    gl_Position = clip(mix(p0, p1, a_corner));
    v_color = a_color / 255.0;
}
";

const BG_FS: &str = "
varying vec4 v_color;
void main() { gl_FragColor = v_color; }
";

const GLYPH_VS: &str = "
attribute vec2 a_corner;
attribute vec2 a_pos;
attribute vec2 a_size;
attribute vec2 a_uv;
attribute vec4 a_color;
attribute vec4 a_page;
varying vec2 v_uv;
varying vec4 v_color;
void main() {
    vec2 pos = vec2(s16(a_pos.x), s16(a_pos.y));
    gl_Position = clip(pos + a_corner * a_size);
    v_uv = (a_uv + a_corner * a_size) / u_page;
    v_color = a_color / 255.0;
}
";

/// Coverage through the gamma table (`patter_render::gamma_table`, the soft
/// renderer's own, as a 256×1 texture), then `color × coverage`
/// premultiplied and rounded to whole bytes (`mul255`), blended (One,
/// OneMinusSrcAlpha): what the soft renderer does. Whole bytes, because
/// some GPUs round or dither a fractional source differently (D-77).
const GLYPH_FS: &str = "
uniform sampler2D tex;
uniform sampler2D gamma;
varying vec2 v_uv;
varying vec4 v_color;
// floor(a / b) for whole numbers a and b > 0, exact on any GPU.
float idiv(float a, float b) { return floor((a + 0.5) / b); }
void main() {
    float c = floor(texture2D(tex, v_uv).a * 255.0 + 0.5);
    float a = floor(texture2D(gamma, vec2((c + 0.5) / 256.0, 0.5)).a * 255.0 + 0.5);
    vec3 k = floor(v_color.rgb * 255.0 + 0.5);
    // round(k * a / 255), ties up: floor((2ka + 255) / 510).
    vec3 s = vec3(idiv(2.0 * k.r * a + 255.0, 510.0), idiv(2.0 * k.g * a + 255.0, 510.0),
                  idiv(2.0 * k.b * a + 255.0, 510.0));
    gl_FragColor = vec4(s, a) / 255.0;
}
";

/// A color glyph: the premultiplied texel as it is, blended (One,
/// OneMinusSrcAlpha) like UI quads.
const COLOR_GLYPH_FS: &str = "
uniform sampler2D tex;
varying vec2 v_uv;
varying vec4 v_color;
void main() { gl_FragColor = texture2D(tex, v_uv); }
";

const RECT_VS: &str = "
attribute vec2 a_corner;
attribute vec2 a_pos;
attribute vec2 a_size;
attribute vec4 a_color;
attribute vec4 a_style;
varying vec2 v_local;
varying vec4 v_color;
varying float v_style;
varying float v_x0;
varying float v_h;
void main() {
    vec2 pos = vec2(s16(a_pos.x), s16(a_pos.y));
    gl_Position = clip(pos + a_corner * a_size);
    v_local = a_corner * a_size;
    v_color = a_color / 255.0;
    v_style = a_style.x;
    v_x0 = pos.x;
    v_h = a_size.y;
}
";

/// `rect_covers` of the soft renderer. All values are whole numbers; the
/// division helpers stay exact even where a GPU computes `a / b` as
/// `a * (1 / b)`, one ulp low (the quotient is at least 0.5 / b from a whole
/// number before `floor`).
const RECT_FS: &str = "
varying vec2 v_local;
varying vec4 v_color;
varying float v_style;
varying float v_x0;
varying float v_h;
float idiv(float a, float b) { return floor((a + 0.5) / b); }
float imod(float a, float b) { return a - b * idiv(a, b); }
void main() {
    float dy = floor(v_local.y);
    float x = v_x0 + floor(v_local.x);
    float h = floor(v_h + 0.5);
    float s = floor(v_style + 0.5);
    bool on = true;
    if (s == 1.0) {
        float t = max(idiv(h, 3.0), 1.0);
        on = dy < t || dy >= h - t;
    } else if (s == 2.0) {
        float t = max(idiv(h, 3.0), 1.0);
        float period = 4.0 * t;
        float half_ = 2.0 * t;
        float p = imod(x, period);
        float tri = p < half_ ? p : period - p;
        float off = idiv((h - t) * tri, half_);
        on = dy >= off && dy < off + t;
    } else if (s == 3.0) {
        on = imod(idiv(x, max(h, 1.0)), 2.0) < 0.5;
    } else if (s == 4.0) {
        float u = max(h, 2.0);
        on = imod(x, 5.0 * u) < 3.0 * u;
    }
    if (!on) { discard; }
    gl_FragColor = v_color;
}
";

/// The UI (Turbo Ferret's quads): `patter_render`'s `ui` module docs and the
/// soft renderer's `draw_ui_quad` are the specification. Pixel positions come
/// from the quad (`v_local`), not `gl_FragCoord` (bottom-left origin).
const UI_VS: &str = "
attribute vec2 a_corner;
attribute vec4 a_dst;
attribute vec4 a_src;
attribute vec4 a_clip;
attribute vec4 a_color;
varying vec2 v_local;
varying vec4 v_dst;
varying vec4 v_src;
varying vec4 v_clip;
varying vec4 v_color;
varying vec2 v_texsize;
void main() {
    vec4 dst = vec4(s16(a_dst.x), s16(a_dst.y), s16(a_dst.z), s16(a_dst.w));
    gl_Position = clip(dst.xy + a_corner * dst.zw);
    v_local = a_corner * dst.zw;
    v_dst = dst;
    v_src = vec4(s16(a_src.x), s16(a_src.y), s16(a_src.z), s16(a_src.w));
    v_clip = vec4(s16(a_clip.x), s16(a_clip.y), s16(a_clip.z), s16(a_clip.w));
    v_color = a_color;
    v_texsize = u_texsize;
}
";

const UI_FS: &str = "
uniform sampler2D tex;
varying vec2 v_local;
varying vec4 v_dst;
varying vec4 v_src;
varying vec4 v_clip;
varying vec4 v_color;
varying vec2 v_texsize;
// floor(a / b) for whole numbers a and b > 0, exact on any GPU.
float idiv(float a, float b) { return floor((a + 0.5) / b); }
float texel(float i, float sx, float sw, float dw, float size) {
    float d = 2.0 * max(dw, 1.0);
    return clamp(idiv(2.0 * sx * dw + (2.0 * i + 1.0) * sw, d), 0.0, size - 1.0);
}
void main() {
    vec2 i = floor(v_local);
    vec2 p = floor(v_dst.xy + 0.5) + i;
    if (p.x < v_clip.x || p.y < v_clip.y || p.x >= v_clip.z || p.y >= v_clip.w) { discard; }
    float tx = texel(i.x, v_src.x, v_src.z, v_dst.z, v_texsize.x);
    float ty = texel(i.y, v_src.y, v_src.w, v_dst.w, v_texsize.y);
    vec4 t = floor(texture2D(tex, (vec2(tx, ty) + 0.5) / v_texsize) * 255.0 + 0.5);
    vec4 c = floor(v_color + 0.5);
    // round(t * c / 255), ties up: floor((2tc + 255) / 510).
    vec4 s = vec4(idiv(2.0 * t.r * c.r + 255.0, 510.0), idiv(2.0 * t.g * c.g + 255.0, 510.0),
                  idiv(2.0 * t.b * c.b + 255.0, 510.0), idiv(2.0 * t.a * c.a + 255.0, 510.0));
    gl_FragColor = s / 255.0;
}
";

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Uniforms {
    viewport: [f32; 2],
    cell: [f32; 2],
    pad: [f32; 2],
    page: f32,
    /// The UI bitmap's size (UI shader only).
    texsize: [f32; 2],
}

fn uniforms_layout() -> UniformBlockLayout {
    UniformBlockLayout {
        uniforms: vec![
            UniformDesc::new("u_viewport", UniformType::Float2),
            UniformDesc::new("u_cell", UniformType::Float2),
            UniformDesc::new("u_pad", UniformType::Float2),
            UniformDesc::new("u_page", UniformType::Float1),
            UniformDesc::new("u_texsize", UniformType::Float2),
        ],
    }
}

/// Instances the buffer of glyph run `k` starts with. A frame is one run
/// unless its text is on several atlas pages; then a run ends at every
/// change of page (thousands of runs for a screen of CJK text over three
/// pages), and each run's buffer is kept: at 1024 instances each they took
/// 42 MiB. Buffers grow to what their run needs.
fn run_capacity(k: usize) -> usize {
    if k == 0 { 1024 } else { 16 }
}

/// A growable instance buffer.
struct Instances {
    buffer: BufferId,
    capacity: usize,
}

impl Instances {
    fn new(ctx: &mut dyn RenderingBackend, item: usize) -> Instances {
        Instances::with_capacity(ctx, item, 1024)
    }

    /// A buffer for `capacity` instances to start with (it grows).
    fn with_capacity(ctx: &mut dyn RenderingBackend, item: usize, capacity: usize) -> Instances {
        let buffer =
            ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Stream, BufferSource::empty::<u8>(capacity * item));
        Instances { buffer, capacity }
    }

    fn upload<T>(&mut self, ctx: &mut dyn RenderingBackend, data: &[T]) {
        if data.len() > self.capacity {
            ctx.delete_buffer(self.buffer);
            self.capacity = data.len().next_power_of_two();
            let bytes = self.capacity * std::mem::size_of::<T>();
            self.buffer =
                ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Stream, BufferSource::empty::<u8>(bytes));
        }
        if !data.is_empty() {
            ctx.buffer_update(self.buffer, BufferSource::slice(data));
        }
    }
}

struct Page {
    texture: TextureId,
    size: u32,
    format: AtlasFormat,
}

/// The renderer.
pub struct MiniquadRenderer {
    ctx: Box<dyn RenderingBackend>,
    quad: BufferId,
    index: BufferId,
    bg_pipe: Pipeline,
    glyph_pipe: Pipeline,
    color_glyph_pipe: Pipeline,
    rect_pipe: Pipeline,
    bg: Instances,
    rects: Instances,
    /// One instance buffer per atlas page (miniquad has no base instance).
    /// Instance buffers of the glyph draws, by draw (not by page).
    glyphs: Vec<Instances>,
    pages: Vec<Option<Page>>,
    target: Option<(RenderPass, TextureId, Size)>,
    viewport: Size,
    clear: Rgba,
    scratch: Vec<GlyphInstance>,
    /// What the last `draw_grid` uploaded, for `redraw_last`.
    last: Last,
    /// The visual bell: a translucent color over everything.
    flash: Option<Rgba>,
    ui_pipe: Pipeline,
    /// One instance buffer per UI batch (no base-instance draws).
    ui_bufs: Vec<Instances>,
    /// UI bitmaps by id: texture and size ([`UiFrame::WHITE`] is 1×1 white).
    ui_textures: Vec<Option<(TextureId, u32, u32)>>,
    flash_pipe: Pipeline,
    flash_buf: BufferId,
    /// `patter_render::gamma_table` for `gamma_of`, 256×1.
    gamma_tex: TextureId,
    gamma_of: f32,
}

/// The draws of the last frame: the instance buffers still hold their data.
#[derive(Clone, Default)]
struct Last {
    uniforms: Uniforms,
    bg: usize,
    /// (page, instances) per glyph draw.
    glyphs: Vec<(usize, usize)>,
    rects: usize,
    /// The UI's batches (buffer `k` holds batch `k`'s quads).
    ui: Vec<UiBatch>,
}

/// The `w × h × 4` bytes of a UI bitmap in `data`: its first bytes, or
/// `None` if it has fewer (or the size is more than memory holds). Turbo
/// Ferret's bitmaps come with their size; anything else is refused, not a
/// panic.
fn ui_bitmap_bytes(w: u32, h: u32, data: &[u8]) -> Option<&[u8]> {
    let n = TextureFormat::RGBA8.size(w, h)?;
    data.get(..n)
}

fn shader(ctx: &mut dyn RenderingBackend, vs: &str, fs: &str, images: &[&str]) -> patter_platform::miniquad::ShaderId {
    let vertex = format!("{HEADER_VS}{COMMON_VS}{vs}");
    let fragment = format!("{HEADER_FS}{fs}");
    let meta = ShaderMeta { images: images.iter().map(|s| s.to_string()).collect(), uniforms: uniforms_layout() };
    match ctx.new_shader(ShaderSource::Glsl { vertex: &vertex, fragment: &fragment }, meta) {
        Ok(s) => s,
        Err(e) => panic!("patter: shader failed to compile: {e:?}"),
    }
}

impl MiniquadRenderer {
    /// Builds the pipelines on the window's context. Panics without
    /// instanced arrays or texture swizzle (OpenGL before 3.3 without the
    /// two extensions, GLES 2), which patter needs.
    pub fn new(mut ctx: Box<dyn RenderingBackend>) -> MiniquadRenderer {
        let info = ctx.info();
        assert!(
            info.features.instancing && info.features.alpha_swizzle,
            "patter needs OpenGL 3.3 or GLES 3 (instanced arrays, texture swizzle); this context is {}",
            info.gl_version_string
        );
        let c = &mut *ctx;
        let corners: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
        let quad = c.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&corners));
        let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
        let index = c.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(&indices));
        let per_instance =
            |stride: usize| BufferLayout { stride: stride as i32, step_func: VertexStep::PerInstance, step_rate: 1 };
        let quad_layout = BufferLayout::default();
        let opaque = PipelineParams::default();
        let blended = PipelineParams {
            color_blend: Some(BlendState::new(
                Equation::Add,
                BlendFactor::One,
                BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
            )),
            ..Default::default()
        };

        let s = shader(c, BG_VS, BG_FS, &[]);
        let bg_pipe = c.new_pipeline(
            &[quad_layout.clone(), per_instance(std::mem::size_of::<BgInstance>())],
            &[
                VertexAttribute::with_buffer("a_corner", VertexFormat::Float2, 0),
                VertexAttribute::with_buffer("a_cell", VertexFormat::Short4, 1),
                VertexAttribute::with_buffer("a_color", VertexFormat::Byte4, 1),
            ],
            s,
            opaque,
        );
        let glyph_attributes = [
            VertexAttribute::with_buffer("a_corner", VertexFormat::Float2, 0),
            VertexAttribute::with_buffer("a_pos", VertexFormat::Short2, 1),
            VertexAttribute::with_buffer("a_size", VertexFormat::Short2, 1),
            VertexAttribute::with_buffer("a_uv", VertexFormat::Short2, 1),
            VertexAttribute::with_buffer("a_color", VertexFormat::Byte4, 1),
            VertexAttribute::with_buffer("a_page", VertexFormat::Byte4, 1),
        ];
        let glyph_layout = [quad_layout.clone(), per_instance(std::mem::size_of::<GlyphInstance>())];
        let s = shader(c, GLYPH_VS, GLYPH_FS, &["tex", "gamma"]);
        let glyph_pipe = c.new_pipeline(&glyph_layout, &glyph_attributes, s, blended);
        let s = shader(c, GLYPH_VS, COLOR_GLYPH_FS, &["tex"]);
        let color_glyph_pipe = c.new_pipeline(&glyph_layout, &glyph_attributes, s, blended);
        let s = shader(c, RECT_VS, RECT_FS, &[]);
        let rect_pipe = c.new_pipeline(
            &[quad_layout, per_instance(std::mem::size_of::<RectInstance>())],
            &[
                VertexAttribute::with_buffer("a_corner", VertexFormat::Float2, 0),
                VertexAttribute::with_buffer("a_pos", VertexFormat::Short2, 1),
                VertexAttribute::with_buffer("a_size", VertexFormat::Short2, 1),
                VertexAttribute::with_buffer("a_color", VertexFormat::Byte4, 1),
                VertexAttribute::with_buffer("a_style", VertexFormat::Byte4, 1),
            ],
            s,
            PipelineParams::default(),
        );
        // The visual bell: the background shader, blended as premultiplied
        // (`flash_premultiplied`: the frame stays opaque, and the rounding
        // is the one every GPU matches), one instance covering the viewport
        // (cell = viewport, both EXTEND flags).
        let s = shader(c, BG_VS, BG_FS, &[]);
        let flash_pipe = c.new_pipeline(
            &[BufferLayout::default(), per_instance(std::mem::size_of::<BgInstance>())],
            &[
                VertexAttribute::with_buffer("a_corner", VertexFormat::Float2, 0),
                VertexAttribute::with_buffer("a_cell", VertexFormat::Short4, 1),
                VertexAttribute::with_buffer("a_color", VertexFormat::Byte4, 1),
            ],
            s,
            blended,
        );
        let s = shader(c, UI_VS, UI_FS, &["tex"]);
        let ui_pipe = c.new_pipeline(
            &[BufferLayout::default(), per_instance(std::mem::size_of::<UiQuad>())],
            &[
                VertexAttribute::with_buffer("a_corner", VertexFormat::Float2, 0),
                VertexAttribute::with_buffer("a_dst", VertexFormat::Short4, 1),
                VertexAttribute::with_buffer("a_src", VertexFormat::Short4, 1),
                VertexAttribute::with_buffer("a_clip", VertexFormat::Short4, 1),
                VertexAttribute::with_buffer("a_color", VertexFormat::Byte4, 1),
            ],
            s,
            blended,
        );
        let white = c.new_texture(
            TextureAccess::Static,
            TextureSource::Bytes(&[255; 4]),
            TextureParams {
                kind: TextureKind::Texture2D,
                format: TextureFormat::RGBA8,
                wrap: TextureWrap::Clamp,
                min_filter: FilterMode::Nearest,
                mag_filter: FilterMode::Nearest,
                mipmap_filter: MipmapFilterMode::None,
                width: 1,
                height: 1,
                allocate_mipmaps: false,
                sample_count: 1,
            },
        );
        let flash_buf = c.new_buffer(
            BufferType::VertexBuffer,
            BufferUsage::Stream,
            BufferSource::empty::<u8>(std::mem::size_of::<BgInstance>()),
        );
        let bg = Instances::new(c, std::mem::size_of::<BgInstance>());
        let rects = Instances::new(c, std::mem::size_of::<RectInstance>());
        let gamma_tex = c.new_texture(
            TextureAccess::Static,
            TextureSource::Bytes(&patter_render::gamma_table(1.0)),
            TextureParams {
                kind: TextureKind::Texture2D,
                format: TextureFormat::Alpha,
                wrap: TextureWrap::Clamp,
                min_filter: FilterMode::Nearest,
                mag_filter: FilterMode::Nearest,
                mipmap_filter: MipmapFilterMode::None,
                width: 256,
                height: 1,
                allocate_mipmaps: false,
                sample_count: 1,
            },
        );
        MiniquadRenderer {
            ctx,
            quad,
            index,
            bg_pipe,
            glyph_pipe,
            color_glyph_pipe,
            rect_pipe,
            bg,
            rects,
            glyphs: Vec::new(),
            pages: Vec::new(),
            target: None,
            viewport: Size::default(),
            clear: [0, 0, 0, 255],
            scratch: Vec::new(),
            last: Last::default(),
            flash: None,
            flash_pipe,
            flash_buf,
            gamma_tex,
            gamma_of: 1.0,
            ui_pipe,
            ui_bufs: Vec::new(),
            ui_textures: vec![Some((white, 1, 1))],
        }
    }

    fn issue_draws(&mut self) {
        let last = std::mem::take(&mut self.last);
        let mut u = last.uniforms;
        if last.bg > 0 {
            self.draw(self.bg_pipe, self.bg.buffer, None, &u, last.bg);
        }
        for (k, &(pi, n)) in last.glyphs.iter().enumerate() {
            let Some(Some(page)) = self.pages.get(pi) else { continue };
            let (texture, size, color) = (page.texture, page.size, page.format == AtlasFormat::Rgba8);
            u.page = size as f32;
            let b = Bindings {
                vertex_buffers: vec![self.quad, self.glyphs[k].buffer],
                index_buffer: self.index,
                images: if color { vec![texture] } else { vec![texture, self.gamma_tex] },
            };
            self.ctx.apply_pipeline(if color { &self.color_glyph_pipe } else { &self.glyph_pipe });
            self.ctx.apply_bindings(&b);
            self.ctx.apply_uniforms(UniformsSource::table(&u));
            self.ctx.draw(0, 6, n as i32);
        }
        if last.rects > 0 {
            self.draw(self.rect_pipe, self.rects.buffer, None, &u, last.rects);
        }
        for (k, batch) in last.ui.iter().enumerate() {
            let Some(Some((tex, w, h))) = self.ui_textures.get(batch.bitmap as usize).copied() else { continue };
            u.texsize = [w as f32, h as f32];
            self.draw(self.ui_pipe, self.ui_bufs[k].buffer, Some(tex), &u, batch.count as usize);
        }
        self.last = last;
    }

    fn draw(&mut self, pipe: Pipeline, buffer: BufferId, image: Option<TextureId>, u: &Uniforms, n: usize) {
        self.ctx.apply_pipeline(&pipe);
        let b = self.bindings(buffer, image);
        self.ctx.apply_bindings(&b);
        self.ctx.apply_uniforms(UniformsSource::table(u));
        self.ctx.draw(0, 6, n as i32);
    }

    fn bindings(&self, instances: BufferId, image: Option<TextureId>) -> Bindings {
        Bindings {
            vertex_buffers: vec![self.quad, instances],
            index_buffer: self.index,
            images: image.into_iter().collect(),
        }
    }
}

impl WindowRenderer for MiniquadRenderer {
    /// Draws the last frame again without new data (nothing changed, or
    /// synchronized output holds the screen). The window's back buffer is
    /// not kept between frames, so something must be drawn.
    fn redraw_last(&mut self) {
        self.begin_frame(self.viewport, self.clear);
        self.ctx.apply_viewport(0, 0, self.viewport.w as i32, self.viewport.h as i32);
        self.issue_draws();
        self.end_frame();
    }

    /// The visual bell: `Some(color)` (with alpha) is drawn over every
    /// frame until `None`.
    fn set_flash(&mut self, color: Option<Rgba>) {
        self.flash = color;
    }

    /// The graphics API and version, for `--version` and `check`.
    fn info(&self) -> String {
        let i = self.ctx.info();
        format!("{:?} {}", i.backend, i.gl_version_string)
    }

    /// Draws into an offscreen texture of `size` instead of the window (for
    /// `--check`); `None` draws to the window again, and so does a size
    /// OpenGL cannot draw into (said on standard error).
    fn set_offscreen(&mut self, size: Option<Size>) {
        if let Some((pass, tex, old)) = self.target.take() {
            if Some(old) == size {
                self.target = Some((pass, tex, old));
                return;
            }
            // The pass and its texture (upstream miniquad's binding cache
            // did not survive a deleted texture, and both were kept for
            // good: tf-updates.md M-7, fixed in patter's copy, D-110).
            self.ctx.delete_render_pass(pass);
        }
        if let Some(size) = size {
            let tex = self.ctx.new_render_texture(TextureParams {
                kind: TextureKind::Texture2D,
                format: TextureFormat::RGBA8,
                wrap: TextureWrap::Clamp,
                min_filter: FilterMode::Nearest,
                mag_filter: FilterMode::Nearest,
                mipmap_filter: MipmapFilterMode::None,
                width: size.w,
                height: size.h,
                allocate_mipmaps: false,
                sample_count: 1,
            });
            match self.ctx.try_new_render_pass(tex, None) {
                Ok(pass) => self.target = Some((pass, tex, size)),
                Err(e) => {
                    // No target (an image of no pixels, or one the driver
                    // will not draw into): frames go to the window, and
                    // `read_offscreen` has nothing to give.
                    eprintln!("patter: no offscreen image of {}x{}: {e}", size.w, size.h);
                    self.ctx.delete_texture(tex);
                }
            }
        }
    }

    /// The offscreen image (RGBA, top row first). Only after
    /// [`set_offscreen`](Self::set_offscreen).
    fn read_offscreen(&mut self) -> Option<Vec<u8>> {
        let (_, tex, size) = self.target?;
        let mut data = vec![0u8; (size.w * size.h * 4) as usize];
        self.ctx.texture_read_pixels(tex, &mut data);
        // GL textures are bottom row first.
        let row = (size.w * 4) as usize;
        let mut flipped = Vec::with_capacity(data.len());
        for r in (0..size.h as usize).rev() {
            flipped.extend_from_slice(&data[r * row..(r + 1) * row]);
        }
        Some(flipped)
    }
}

impl Renderer for MiniquadRenderer {
    fn ui_bitmap(&mut self, op: &UiBitmapOp) {
        match op {
            UiBitmapOp::Create { id, w, h, data } => {
                let i = *id as usize;
                if i == UiFrame::WHITE as usize {
                    return;
                }
                if self.ui_textures.len() <= i {
                    self.ui_textures.resize_with(i + 1, || None);
                }
                if let Some((old, _, _)) = self.ui_textures[i].take() {
                    self.ctx.delete_texture(old);
                }
                // Too few bytes: no bitmap (its quads are not drawn).
                let Some(data) = ui_bitmap_bytes(*w, *h, data) else { return };
                let tex = self.ctx.new_texture(
                    TextureAccess::Static,
                    TextureSource::Bytes(data),
                    TextureParams {
                        kind: TextureKind::Texture2D,
                        format: TextureFormat::RGBA8,
                        wrap: TextureWrap::Clamp,
                        min_filter: FilterMode::Nearest,
                        mag_filter: FilterMode::Nearest,
                        mipmap_filter: MipmapFilterMode::None,
                        width: *w,
                        height: *h,
                        allocate_mipmaps: false,
                        sample_count: 1,
                    },
                );
                self.ui_textures[i] = Some((tex, *w, *h));
            }
            UiBitmapOp::Update { id, data } => {
                // As the software renderer: too few bytes are ignored, the
                // first of too many taken (the GL layer panics on any
                // other length).
                if *id != UiFrame::WHITE
                    && let Some(Some((tex, w, h))) = self.ui_textures.get(*id as usize).copied()
                    && let Some(data) = ui_bitmap_bytes(w, h, data)
                {
                    self.ctx.texture_update_part(tex, 0, 0, w as i32, h as i32, data);
                }
            }
            UiBitmapOp::Destroy { id } => {
                if *id != UiFrame::WHITE
                    && let Some(slot) = self.ui_textures.get_mut(*id as usize)
                    && let Some((tex, _, _)) = slot.take()
                {
                    self.ctx.delete_texture(tex);
                }
            }
        }
    }

    fn begin_frame(&mut self, viewport: Size, clear: Rgba) {
        self.viewport = viewport;
        self.clear = clear;
        let c = |v: u8| v as f32 / 255.0;
        let action = PassAction::clear_color(c(clear[0]), c(clear[1]), c(clear[2]), 1.0);
        match self.target {
            Some((pass, _, _)) => self.ctx.begin_pass(Some(pass), action),
            None => self.ctx.begin_default_pass(action),
        }
    }

    fn create_atlas_page(&mut self, page: u8, format: AtlasFormat, size: u32) {
        let i = page as usize;
        if self.pages.len() <= i {
            self.pages.resize_with(i + 1, || None);
        }
        let zeros = vec![0u8; (size * size) as usize * format.bytes()];
        if let Some(old) = self.pages[i].take() {
            if old.size == size && old.format == format {
                // A fresh page: the same texture, cleared.
                self.ctx.texture_update_part(old.texture, 0, 0, size as i32, size as i32, &zeros);
                self.pages[i] = Some(old);
                return;
            }
            self.ctx.delete_texture(old.texture);
        }
        let tf = match format {
            AtlasFormat::R8 => TextureFormat::Alpha,
            AtlasFormat::Rgba8 => TextureFormat::RGBA8,
        };
        let texture = self.ctx.new_texture(
            TextureAccess::Static,
            TextureSource::Bytes(&zeros),
            TextureParams {
                kind: TextureKind::Texture2D,
                format: tf,
                wrap: TextureWrap::Clamp,
                min_filter: FilterMode::Nearest,
                mag_filter: FilterMode::Nearest,
                mipmap_filter: MipmapFilterMode::None,
                width: size,
                height: size,
                allocate_mipmaps: false,
                sample_count: 1,
            },
        );
        self.pages[i] = Some(Page { texture, size, format });
    }

    fn update_atlas(&mut self, u: &AtlasUpdate) {
        if let Some(Some(p)) = self.pages.get(u.page as usize)
            && u64::from(u.x) + u64::from(u.w) <= u64::from(p.size)
            && u64::from(u.y) + u64::from(u.h) <= u64::from(p.size)
            && u.w > 0
            && u.h > 0
        {
            self.ctx.texture_update_part(p.texture, u.x as i32, u.y as i32, u.w as i32, u.h as i32, &u.data);
        }
    }

    fn draw_grid(&mut self, f: &Frame<'_>) {
        let uniforms = Uniforms {
            viewport: [f.viewport.w as f32, f.viewport.h as f32],
            cell: [f.cell.width as f32, f.cell.height as f32],
            pad: [f.padding.left as f32, f.padding.top as f32],
            page: 1.0,
            texsize: [1.0; 2],
        };
        if f.font_gamma != self.gamma_of {
            self.gamma_of = f.font_gamma;
            let t = patter_render::gamma_table(f.font_gamma);
            self.ctx.texture_update_part(self.gamma_tex, 0, 0, 256, 1, &t);
        }
        self.ctx.apply_viewport(0, 0, f.viewport.w as i32, f.viewport.h as i32);
        let mut last =
            Last { uniforms, bg: f.bg.len(), glyphs: Vec::new(), rects: f.decorations.len(), ui: Vec::new() };
        self.bg.upload(&mut *self.ctx, f.bg);
        // Glyphs: coverage glyphs, then color glyphs, each in the frame's
        // order (overlapping glyphs blend as in the soft renderer), one draw
        // per run of the same page. miniquad has no base instance, so each
        // draw has its own instance buffer (kept for the next frames).
        let mut runs: Vec<(usize, usize, usize)> = Vec::new(); // (page, first, count) in scratch
        self.scratch.clear();
        for (kind, format) in [(GlyphInstance::MASK, AtlasFormat::R8), (GlyphInstance::COLOR, AtlasFormat::Rgba8)] {
            for g in f.glyphs.iter().filter(|g| g.kind == kind) {
                let pi = g.page as usize;
                if !matches!(self.pages.get(pi), Some(Some(p)) if p.format == format) {
                    continue;
                }
                match runs.last_mut() {
                    Some((page, _, n)) if *page == pi => *n += 1,
                    _ => runs.push((pi, self.scratch.len(), 1)),
                }
                self.scratch.push(*g);
            }
        }
        for (k, &(pi, first, n)) in runs.iter().enumerate() {
            while self.glyphs.len() <= k {
                let capacity = run_capacity(self.glyphs.len());
                let inst = Instances::with_capacity(&mut *self.ctx, std::mem::size_of::<GlyphInstance>(), capacity);
                self.glyphs.push(inst);
            }
            self.glyphs[k].upload(&mut *self.ctx, &self.scratch[first..first + n]);
            last.glyphs.push((pi, n));
        }
        self.rects.upload(&mut *self.ctx, f.decorations);
        if let Some(ui) = f.ui {
            for (k, b) in ui.batches.iter().enumerate() {
                while self.ui_bufs.len() <= k {
                    let inst = Instances::new(&mut *self.ctx, std::mem::size_of::<UiQuad>());
                    self.ui_bufs.push(inst);
                }
                let quads = &ui.quads[b.first as usize..(b.first + b.count) as usize];
                self.ui_bufs[k].upload(&mut *self.ctx, quads);
            }
            last.ui = ui.batches.clone();
        }
        self.last = last;
        self.issue_draws();
    }

    fn end_frame(&mut self) {
        if let Some(color) = self.flash {
            let inst = BgInstance {
                col: 0,
                row: 0,
                span: 1,
                flags: BgInstance::EXTEND_RIGHT | BgInstance::EXTEND_DOWN,
                color: patter_render::flash_premultiplied(color),
            };
            self.ctx.buffer_update(self.flash_buf, BufferSource::slice(std::slice::from_ref(&inst)));
            let vp = [self.viewport.w as f32, self.viewport.h as f32];
            let u = Uniforms { viewport: vp, cell: vp, pad: [0.0; 2], page: 1.0, texsize: [1.0; 2] };
            self.ctx.apply_viewport(0, 0, self.viewport.w as i32, self.viewport.h as i32);
            self.draw(self.flash_pipe, self.flash_buf, None, &u, 1);
        }
        self.ctx.end_render_pass();
        if self.target.is_none() {
            self.ctx.commit_frame();
        }
    }
}
