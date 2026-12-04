//! patter's GPU backend on macOS (decision D-52): a `Renderer` on Metal,
//! through the `objc2-metal` bindings.
//!
//! Three instanced draws per frame over a four-vertex strip: cell
//! backgrounds, glyphs (one draw per atlas page), decorations. The shaders
//! read the instance arrays as structs (`patter-render`'s `#[repr(C)]` types)
//! and reproduce `patter-render-soft`, the specification, in integer
//! arithmetic: the same geometry, gamma table, blending and decoration
//! patterns. `tests/check.rs` compares the two on every golden scene; it
//! needs a Metal device but no window, so it is an ordinary test.
//!
//! Instance data goes into one of three buffer sets per frame; a set is
//! reused only once the GPU has finished the last command buffer that read
//! it, so the CPU never writes what a frame in flight is reading.
//!
//! Everything here is macOS only; on other targets the crate is empty.

#![cfg(target_os = "macos")]
#![warn(missing_docs)]
// The rule for this crate: every `unsafe` block says why it is sound.
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlendFactor, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandEncoder,
    MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLDrawable, MTLLibrary, MTLLoadAction, MTLOrigin,
    MTLPixelFormat, MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResource, MTLResourceOptions, MTLSize, MTLStorageMode,
    MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage, MTLViewport,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use patter_platform::MetalSurface;
use patter_render::{
    AtlasFormat, AtlasUpdate, BgInstance, Frame, GlyphInstance, RectInstance, Renderer, Rgba, Size, UiBatch,
    UiBitmapOp, UiFrame, UiQuad, WindowRenderer,
};

/// The shaders (Metal Shading Language, compiled when the renderer starts;
/// the system caches the result).
const SHADERS: &str = r#"
#include <metal_stdlib>
using namespace metal;

struct U { float2 viewport; int2 cell; int2 pad; };
struct Bg { ushort col; ushort row; ushort span; ushort flags; uchar4 color; };
struct Glyph { short2 pos; ushort2 size; ushort2 uv; uchar4 color; uchar page; uchar kind; uchar2 pad_; };
struct Rect { short2 pos; ushort2 size; uchar4 color; uchar style; uchar pad_[3]; };

static float4 clip(float2 p, float2 vp) {
    return float4(p.x / vp.x * 2.0 - 1.0, 1.0 - p.y / vp.y * 2.0, 0.0, 1.0);
}
static float2 corner(uint vid) { return float2(float(vid & 1), float(vid >> 1)); }

struct BgOut { float4 pos [[position]]; float4 color [[flat]]; };

vertex BgOut bg_vs(uint vid [[vertex_id]], uint iid [[instance_id]],
                   constant U& u [[buffer(0)]], const device Bg* inst [[buffer(1)]]) {
    Bg b = inst[iid];
    int2 p0 = u.pad + int2(b.col, b.row) * u.cell;
    int x1 = (b.flags & 1) != 0 ? int(u.viewport.x) : p0.x + int(b.span) * u.cell.x;
    int y1 = (b.flags & 2) != 0 ? int(u.viewport.y) : p0.y + u.cell.y;
    BgOut o;
    o.pos = clip(mix(float2(p0), float2(x1, y1), corner(vid)), u.viewport);
    o.color = float4(b.color) / 255.0;
    return o;
}

fragment float4 bg_fs(BgOut in [[stage_in]]) { return in.color; }

struct GlyphOut { float4 pos [[position]]; float4 color [[flat]]; int2 origin [[flat]]; int2 uv [[flat]]; };

vertex GlyphOut glyph_vs(uint vid [[vertex_id]], uint iid [[instance_id]],
                         constant U& u [[buffer(0)]], const device Glyph* inst [[buffer(1)]]) {
    Glyph g = inst[iid];
    GlyphOut o;
    o.pos = clip(float2(g.pos) + corner(vid) * float2(g.size), u.viewport);
    o.color = float4(g.color) / 255.0;
    o.origin = int2(g.pos);
    o.uv = int2(g.uv);
    return o;
}

// Coverage through the gamma table (`patter_render::gamma_table`), then
// `color × coverage` premultiplied in whole bytes (the soft renderer's
// mul255), blended (One, OneMinusSourceAlpha).
fragment float4 glyph_fs(GlyphOut in [[stage_in]], texture2d<float, access::read> tex [[texture(0)]],
                         constant uchar* gamma [[buffer(0)]]) {
    int2 p = int2(floor(in.pos.xy));
    uint c = uint(tex.read(uint2(in.uv + p - in.origin)).r * 255.0 + 0.5);
    uint a = gamma[c];
    uint3 s = uint3(in.color.rgb * 255.0 + 0.5) * a + 128;
    s = (s + (s >> 8)) >> 8;
    return float4(float3(s), float(a)) / 255.0;
}

// A color glyph: its premultiplied texel as it is, blended (One,
// OneMinusSourceAlpha) like UI quads.
fragment float4 color_glyph_fs(GlyphOut in [[stage_in]], texture2d<float, access::read> tex [[texture(0)]]) {
    int2 p = int2(floor(in.pos.xy));
    uint4 t = uint4(tex.read(uint2(in.uv + p - in.origin)) * 255.0 + 0.5);
    return float4(t) / 255.0;
}

struct RectOut { float4 pos [[position]]; float4 color [[flat]]; int y0 [[flat]]; int h [[flat]]; int style [[flat]]; };

vertex RectOut rect_vs(uint vid [[vertex_id]], uint iid [[instance_id]],
                       constant U& u [[buffer(0)]], const device Rect* inst [[buffer(1)]]) {
    Rect r = inst[iid];
    RectOut o;
    o.pos = clip(float2(r.pos) + corner(vid) * float2(r.size), u.viewport);
    o.color = float4(r.color) / 255.0;
    o.y0 = int(r.pos.y);
    o.h = int(r.size.y);
    o.style = int(r.style);
    return o;
}

// `rect_covers` of the software renderer. Fragments are inside the target,
// so x and dy are never negative and `/` and `%` are its Euclidean ones.
fragment float4 rect_fs(RectOut in [[stage_in]]) {
    int2 p = int2(floor(in.pos.xy));
    int x = p.x;
    int dy = p.y - in.y0;
    int h = in.h;
    bool on = true;
    if (in.style == 1) {
        int t = max(h / 3, 1);
        on = dy < t || dy >= h - t;
    } else if (in.style == 2) {
        int t = max(h / 3, 1);
        int period = 4 * t;
        int half_ = period / 2;
        int q = x % period;
        int tri = q < half_ ? q : period - q;
        int off = (h - t) * tri / half_;
        on = dy >= off && dy < off + t;
    } else if (in.style == 3) {
        on = (x / max(h, 1)) % 2 == 0;
    } else if (in.style == 4) {
        int u = max(h, 2);
        on = x % (5 * u) < 3 * u;
    }
    if (!on) { discard_fragment(); }
    return in.color;
}

// The UI (Turbo Ferret's quads): `patter_render`'s `ui` module docs and the
// soft renderer's `draw_ui_quad` are the specification.
struct UiQ { short dst[4]; short src[4]; short clip[4]; uchar4 color; };

struct UiOut {
    float4 pos [[position]];
    int4 dst [[flat]];
    int4 src [[flat]];
    int4 clip [[flat]];
    uint4 color [[flat]];
};

vertex UiOut ui_vs(uint vid [[vertex_id]], uint iid [[instance_id]],
                   constant U& u [[buffer(0)]], const device UiQ* inst [[buffer(1)]]) {
    UiQ q = inst[iid];
    UiOut o;
    float2 p = float2(q.dst[0], q.dst[1]) + corner(vid) * float2(q.dst[2], q.dst[3]);
    o.pos = clip(p, u.viewport);
    o.dst = int4(q.dst[0], q.dst[1], q.dst[2], q.dst[3]);
    o.src = int4(q.src[0], q.src[1], q.src[2], q.src[3]);
    o.clip = int4(q.clip[0], q.clip[1], q.clip[2], q.clip[3]);
    o.color = uint4(q.color);
    return o;
}

// floor((2·sx·dw + (2i + 1)·sw) / (2·dw)), clamped to the bitmap.
static int ui_texel(int i, int sx, int sw, int dw, int size) {
    int d = 2 * max(dw, 1);
    int num = 2 * sx * dw + (2 * i + 1) * sw;
    int t = num >= 0 ? num / d : -((-num + d - 1) / d);
    return clamp(t, 0, size - 1);
}

fragment float4 ui_fs(UiOut in [[stage_in]], texture2d<float, access::read> tex [[texture(0)]]) {
    int2 p = int2(floor(in.pos.xy));
    if (p.x < in.clip.x || p.y < in.clip.y || p.x >= in.clip.z || p.y >= in.clip.w) { discard_fragment(); }
    int tx = ui_texel(p.x - in.dst.x, in.src.x, in.src.z, in.dst.z, int(tex.get_width()));
    int ty = ui_texel(p.y - in.dst.y, in.src.y, in.src.w, in.dst.w, int(tex.get_height()));
    uint4 t = uint4(tex.read(uint2(tx, ty)) * 255.0 + 0.5);
    // round(t · c / 255), exactly as the soft renderer's mul255.
    uint4 s = t * in.color + 128;
    s = (s + (s >> 8)) >> 8;
    return float4(s) / 255.0;
}
"#;

/// The drawable and offscreen pixel format.
const FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;

/// Uniforms, as the shaders' `U`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Uniforms {
    viewport: [f32; 2],
    cell: [i32; 2],
    pad: [i32; 2],
}

type Device = ProtocolObject<dyn MTLDevice>;
type Buffer = ProtocolObject<dyn MTLBuffer>;
type Texture = ProtocolObject<dyn MTLTexture>;
type Pipeline = ProtocolObject<dyn MTLRenderPipelineState>;
type CommandBuffer = ProtocolObject<dyn MTLCommandBuffer>;
type Encoder = ProtocolObject<dyn MTLRenderCommandEncoder>;

/// A growable shared-memory buffer.
#[derive(Default)]
struct Instances {
    buffer: Option<Retained<Buffer>>,
}

impl Instances {
    /// Copies `data` to the start of the buffer, growing it if needed.
    fn upload<T: Copy>(&mut self, device: &Device, data: &[T]) {
        let bytes = std::mem::size_of_val(data);
        if bytes == 0 {
            return;
        }
        if self.buffer.as_ref().is_none_or(|b| b.length() < bytes) {
            let size = bytes.next_power_of_two().max(4096);
            self.buffer = device.newBufferWithLength_options(size, MTLResourceOptions::StorageModeShared);
        }
        let Some(b) = &self.buffer else { return };
        // SAFETY: the buffer is shared memory of at least `bytes` bytes
        // (checked above), `data` is `bytes` long, and they do not overlap.
        // No command buffer in flight reads this buffer: the caller waited
        // for the last one that did (`Slot::wait`).
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), b.contents().as_ptr().cast::<u8>(), bytes);
        }
    }
}

/// One frame's instance buffers.
#[derive(Default)]
struct Slot {
    ui: Instances,
    bg: Instances,
    glyphs: Instances,
    rects: Instances,
    /// The last command buffer that read these buffers.
    busy: Option<Retained<CommandBuffer>>,
}

impl Slot {
    fn wait(&mut self) {
        if let Some(cb) = self.busy.take() {
            cb.waitUntilCompleted();
        }
    }
}

const SLOTS: usize = 3;

struct Page {
    texture: Retained<Texture>,
    size: u32,
    format: AtlasFormat,
}

/// The draws of the last frame: its slot still holds the data.
#[derive(Clone, Default)]
struct Last {
    uniforms: Uniforms,
    slot: usize,
    bg: usize,
    /// (page, first instance, instances) per glyph draw: coverage pages,
    /// then color pages.
    glyphs: Vec<(usize, usize, usize)>,
    rects: usize,
    /// The UI's batches (quads in the slot's `ui` buffer).
    ui: Vec<UiBatch>,
}

struct Pipelines {
    bg: Retained<Pipeline>,
    glyph: Retained<Pipeline>,
    color_glyph: Retained<Pipeline>,
    rect: Retained<Pipeline>,
    flash: Retained<Pipeline>,
    ui: Retained<Pipeline>,
}

/// The renderer.
pub struct MetalRenderer {
    device: Retained<Device>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    /// The window's layer (none when headless).
    layer: Option<Retained<CAMetalLayer>>,
    /// False while the window is hidden: frames are prepared but not drawn
    /// (asking for a drawable then can block for a second).
    visible: Arc<AtomicBool>,
    /// True during a live resize: present inside AppKit's transaction.
    live_resize: Arc<AtomicBool>,
    /// The layer's `presentsWithTransaction`, as last set.
    transaction: bool,
    pipes: Pipelines,
    slots: [Slot; SLOTS],
    pages: Vec<Option<Page>>,
    offscreen: Option<(Retained<Texture>, Size)>,
    viewport: Size,
    clear: Rgba,
    /// `draw_grid` ran in this frame (else only the clear is drawn).
    drew: bool,
    last: Last,
    scratch: Vec<GlyphInstance>,
    flash: Option<Rgba>,
    /// UI bitmaps by id ([`UiFrame::WHITE`] is 1×1 white).
    ui_textures: Vec<Option<Retained<Texture>>>,
    gamma: [u8; 256],
    gamma_of: f32,
}

fn pipeline(
    device: &Device,
    library: &ProtocolObject<dyn MTLLibrary>,
    vs: &str,
    fs: &str,
    blend: Option<(MTLBlendFactor, MTLBlendFactor)>,
) -> Result<Retained<Pipeline>, String> {
    let function = |name: &str| {
        library.newFunctionWithName(&NSString::from_str(name)).ok_or_else(|| format!("no shader function {name}"))
    };
    let desc = MTLRenderPipelineDescriptor::new();
    let (v, f) = (function(vs)?, function(fs)?);
    desc.setVertexFunction(Some(&v));
    desc.setFragmentFunction(Some(&f));
    // SAFETY: index 0 is within the array of color attachments (Metal
    // guarantees at least 8).
    let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(FORMAT);
    if let Some((src, dst)) = blend {
        color.setBlendingEnabled(true);
        color.setSourceRGBBlendFactor(src);
        color.setDestinationRGBBlendFactor(dst);
        color.setSourceAlphaBlendFactor(src);
        color.setDestinationAlphaBlendFactor(dst);
    }
    device.newRenderPipelineStateWithDescriptor_error(&desc).map_err(|e| format!("{vs}/{fs}: {e}"))
}

impl MetalRenderer {
    /// A renderer drawing into the window's layer.
    pub fn new(surface: MetalSurface) -> Result<MetalRenderer, String> {
        let mut r = MetalRenderer::headless()?;
        surface.layer.setDevice(Some(&r.device));
        surface.layer.setPixelFormat(FORMAT);
        r.layer = Some(surface.layer);
        r.visible = surface.visible;
        r.live_resize = surface.live_resize;
        Ok(r)
    }

    /// A renderer without a window: only offscreen drawing
    /// ([`WindowRenderer::set_offscreen`]). For the checks.
    pub fn headless() -> Result<MetalRenderer, String> {
        let device = MTLCreateSystemDefaultDevice().ok_or("no Metal device")?;
        let queue = device.newCommandQueue().ok_or("no Metal command queue")?;
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(SHADERS), None)
            .map_err(|e| format!("the shaders did not compile: {e}"))?;
        let premultiplied = Some((MTLBlendFactor::One, MTLBlendFactor::OneMinusSourceAlpha));
        let pipes = Pipelines {
            bg: pipeline(&device, &library, "bg_vs", "bg_fs", None)?,
            glyph: pipeline(&device, &library, "glyph_vs", "glyph_fs", premultiplied)?,
            color_glyph: pipeline(&device, &library, "glyph_vs", "color_glyph_fs", premultiplied)?,
            rect: pipeline(&device, &library, "rect_vs", "rect_fs", None)?,
            // The flash's color comes premultiplied (`flash_premultiplied`).
            flash: pipeline(&device, &library, "bg_vs", "bg_fs", premultiplied)?,
            ui: pipeline(&device, &library, "ui_vs", "ui_fs", premultiplied)?,
        };
        Ok(MetalRenderer {
            device,
            queue,
            layer: None,
            visible: Arc::new(AtomicBool::new(true)),
            live_resize: Arc::new(AtomicBool::new(false)),
            transaction: false,
            pipes,
            slots: Default::default(),
            pages: Vec::new(),
            offscreen: None,
            viewport: Size::default(),
            clear: [0, 0, 0, 255],
            drew: false,
            last: Last::default(),
            scratch: Vec::new(),
            flash: None,
            gamma: patter_render::gamma_table(1.0),
            gamma_of: 1.0,
            ui_textures: Vec::new(),
        })
        .map(|mut r| {
            let white = r.texture(MTLPixelFormat::RGBA8Unorm, Size::new(1, 1), MTLTextureUsage::ShaderRead);
            if let Some(t) = &white {
                replace(t, 0, 0, 1, 1, 4, &[255; 4]);
            }
            r.ui_textures.push(white);
            r
        })
    }

    /// Waits until the GPU has finished everything submitted.
    fn wait_idle(&mut self) {
        for s in &mut self.slots {
            s.wait();
        }
    }

    fn texture(&self, format: MTLPixelFormat, size: Size, usage: MTLTextureUsage) -> Option<Retained<Texture>> {
        // SAFETY: a plain 2D descriptor; the sizes are non-zero and within
        // Metal's limits (callers pass atlas pages and viewports).
        let desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                format,
                size.w.max(1) as usize,
                size.h.max(1) as usize,
                false,
            )
        };
        desc.setUsage(usage);
        self.device.newTextureWithDescriptor(&desc)
    }

    /// Encodes the frame (clear, then the last frame's draws if `drew`) into
    /// the drawable or the offscreen texture, and submits it.
    fn submit(&mut self) {
        let offscreen = self.offscreen.as_ref().map(|(t, _)| t.clone());
        let drawable = match (&offscreen, &self.layer) {
            (Some(_), _) | (None, None) => None,
            (None, Some(layer)) => {
                if !self.visible.load(Ordering::Acquire) {
                    return;
                }
                let live = self.live_resize.load(Ordering::Acquire);
                if live != self.transaction {
                    layer.setPresentsWithTransaction(live);
                    self.transaction = live;
                }
                match layer.nextDrawable() {
                    Some(d) => Some(d),
                    None => return,
                }
            }
        };
        let target = match (&offscreen, &drawable) {
            (Some(t), _) => t.clone(),
            (None, Some(d)) => d.texture(),
            (None, None) => return,
        };
        let Some(cb) = self.queue.commandBuffer() else { return };
        let pass = MTLRenderPassDescriptor::new();
        // SAFETY: index 0 is within the array of color attachments.
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setTexture(Some(&target));
        color.setLoadAction(MTLLoadAction::Clear);
        color.setStoreAction(MTLStoreAction::Store);
        let c = |v: u8| f64::from(v) / 255.0;
        color.setClearColor(MTLClearColor {
            red: c(self.clear[0]),
            green: c(self.clear[1]),
            blue: c(self.clear[2]),
            alpha: 1.0,
        });
        let Some(enc) = cb.renderCommandEncoderWithDescriptor(&pass) else { return };
        enc.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: f64::from(self.viewport.w),
            height: f64::from(self.viewport.h),
            znear: 0.0,
            zfar: 1.0,
        });
        if self.drew {
            self.encode_last(&enc);
        }
        if let Some(color) = self.flash {
            let inst = BgInstance {
                col: 0,
                row: 0,
                span: 1,
                flags: BgInstance::EXTEND_RIGHT | BgInstance::EXTEND_DOWN,
                color: patter_render::flash_premultiplied(color),
            };
            let vp = [self.viewport.w as f32, self.viewport.h as f32];
            let cell = [self.viewport.w as i32, self.viewport.h as i32];
            let u = Uniforms { viewport: vp, cell, pad: [0; 2] };
            enc.setRenderPipelineState(&self.pipes.flash);
            set_vertex_bytes(&enc, &u, 0);
            set_vertex_bytes(&enc, &inst, 1);
            draw(&enc, 1);
        }
        enc.endEncoding();
        if let Some(t) = &offscreen
            && t.storageMode() == MTLStorageMode::Managed
            && let Some(blit) = cb.blitCommandEncoder()
        {
            // Discrete GPUs: copy the result back to the CPU's side.
            blit.synchronizeResource(ProtocolObject::from_ref(&**t));
            blit.endEncoding();
        }
        let drawable = drawable.as_deref().map(ProtocolObject::<dyn MTLDrawable>::from_ref);
        match drawable {
            // During a live resize: presented with AppKit's own changes, once
            // the GPU has the work (Apple's recipe for `presentsWithTransaction`).
            Some(d) if self.transaction => {
                cb.commit();
                cb.waitUntilScheduled();
                d.present();
            }
            Some(d) => {
                cb.presentDrawable(d);
                cb.commit();
            }
            None => cb.commit(),
        }
        if self.drew {
            self.slots[self.last.slot].busy = Some(cb.clone());
        }
        if offscreen.is_some() {
            cb.waitUntilCompleted();
        }
    }

    fn encode_last(&self, enc: &Encoder) {
        let last = &self.last;
        let slot = &self.slots[last.slot];
        let u = last.uniforms;
        if let (n @ 1.., Some(b)) = (last.bg, &slot.bg.buffer) {
            enc.setRenderPipelineState(&self.pipes.bg);
            set_vertex_bytes(enc, &u, 0);
            set_vertex_buffer(enc, b, 0);
            draw(enc, n);
        }
        if let (false, Some(b)) = (last.glyphs.is_empty(), &slot.glyphs.buffer) {
            enc.setRenderPipelineState(&self.pipes.glyph);
            set_vertex_bytes(enc, &u, 0);
            // SAFETY: 256 bytes, the size of the shader's `gamma` table,
            // copied by Metal before this returns.
            unsafe {
                enc.setFragmentBytes_length_atIndex(NonNull::from(&self.gamma).cast::<c_void>(), 256, 0);
            }
            let mut color = false;
            for &(pi, first, n) in &last.glyphs {
                let Some(Some(page)) = self.pages.get(pi) else { continue };
                let is_color = page.format == AtlasFormat::Rgba8;
                if is_color != color {
                    color = is_color;
                    enc.setRenderPipelineState(if color { &self.pipes.color_glyph } else { &self.pipes.glyph });
                }
                // SAFETY: the texture is an atlas page of the format the
                // pipeline's fragment shader reads at index 0 (R8 for
                // coverage, RGBA8 for color); the instances' regions lie
                // inside it (the frame builder's atlas allocated them there).
                unsafe { enc.setFragmentTexture_atIndex(Some(&page.texture), 0) };
                set_vertex_buffer(enc, b, first * std::mem::size_of::<GlyphInstance>());
                draw(enc, n);
            }
        }
        if let (n @ 1.., Some(b)) = (last.rects, &slot.rects.buffer) {
            enc.setRenderPipelineState(&self.pipes.rect);
            set_vertex_bytes(enc, &u, 0);
            set_vertex_buffer(enc, b, 0);
            draw(enc, n);
        }
        if let (false, Some(b)) = (last.ui.is_empty(), &slot.ui.buffer) {
            enc.setRenderPipelineState(&self.pipes.ui);
            set_vertex_bytes(enc, &u, 0);
            for batch in &last.ui {
                let Some(Some(tex)) = self.ui_textures.get(batch.bitmap as usize) else { continue };
                // SAFETY: an RGBA8 texture the UI shader reads at index 0;
                // texel indices are clamped to its size in the shader.
                unsafe { enc.setFragmentTexture_atIndex(Some(tex), 0) };
                set_vertex_buffer(enc, b, batch.first as usize * std::mem::size_of::<UiQuad>());
                draw(enc, batch.count as usize);
            }
        }
    }
}

/// Binds a small value (at most 4 KiB) as vertex buffer `index`.
fn set_vertex_bytes<T: Copy>(enc: &Encoder, value: &T, index: usize) {
    const { assert!(std::mem::size_of::<T>() <= 4096) };
    // SAFETY: `value` is a live `T` of `size_of::<T>()` bytes (under the
    // 4 KiB limit), copied by Metal before this returns; the shaders read a
    // struct of the same layout at `index`.
    unsafe {
        enc.setVertexBytes_length_atIndex(NonNull::from(value).cast::<c_void>(), std::mem::size_of::<T>(), index);
    }
}

/// Binds the instance buffer at `offset` bytes as vertex buffer 1.
fn set_vertex_buffer(enc: &Encoder, buffer: &Buffer, offset: usize) {
    // SAFETY: `offset` lies within the buffer (callers pass the start of
    // instances they uploaded) and the instance count drawn stays inside it.
    unsafe { enc.setVertexBuffer_offset_atIndex(Some(buffer), offset, 1) };
}

/// Draws `instances` quads (a four-vertex strip each).
fn draw(enc: &Encoder, instances: usize) {
    // SAFETY: the pipeline and its buffers are bound; the shaders read
    // instance `instance_id` < `instances`, which the bound buffer holds.
    unsafe {
        enc.drawPrimitives_vertexStart_vertexCount_instanceCount(MTLPrimitiveType::TriangleStrip, 0, 4, instances);
    }
}

/// Copies tightly packed `data` into a region of `texture`.
fn replace(texture: &Texture, x: u32, y: u32, w: u32, h: u32, bytes_per_pixel: usize, data: &[u8]) {
    let row = w as usize * bytes_per_pixel;
    // Data that is not the region's size is not written, as in the soft
    // renderer.
    if w == 0 || h == 0 || data.len() != row * h as usize {
        return;
    }
    let region = MTLRegion {
        origin: MTLOrigin { x: x as usize, y: y as usize, z: 0 },
        size: MTLSize { width: w as usize, height: h as usize, depth: 1 },
    };
    // SAFETY: `data` is `h` rows of `row` bytes (checked above); callers
    // check the region lies inside the texture, whose format has
    // `bytes_per_pixel` bytes per pixel. (What the GPU sees of a texel a
    // frame in flight also reads: dirty regions rewrite such texels with the
    // same bytes, and a refilled page is written after `wait_idle`.)
    unsafe {
        let ptr = NonNull::new(data.as_ptr().cast_mut()).expect("slice pointer").cast::<c_void>();
        texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(region, 0, ptr, row);
    }
}

impl WindowRenderer for MetalRenderer {
    fn info(&self) -> String {
        format!("Metal {}", self.device.name())
    }

    fn redraw_last(&mut self) {
        self.drew = true;
        self.submit();
    }

    fn set_flash(&mut self, color: Option<Rgba>) {
        self.flash = color;
    }

    fn set_offscreen(&mut self, size: Option<Size>) {
        if let (Some((_, old)), Some(new)) = (&self.offscreen, size)
            && *old == new
        {
            return;
        }
        self.offscreen = size.and_then(|s| {
            let t = self.texture(FORMAT, s, MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead)?;
            Some((t, s))
        });
    }

    fn read_offscreen(&mut self) -> Option<Vec<u8>> {
        let (t, size) = self.offscreen.as_ref()?;
        let row = size.w as usize * 4;
        let mut data = vec![0u8; row * size.h as usize];
        let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size: MTLSize { width: size.w as usize, height: size.h as usize, depth: 1 },
        };
        // SAFETY: `data` has room for the whole BGRA8 texture (`h` rows of
        // `w × 4` bytes), and the frame that drew it was waited for in
        // `submit` (with the CPU copy synchronized where storage is managed).
        unsafe {
            let ptr = NonNull::new(data.as_mut_ptr()).expect("vec pointer").cast::<c_void>();
            t.getBytes_bytesPerRow_fromRegion_mipmapLevel(ptr, row, region, 0);
        }
        for p in data.as_chunks_mut::<4>().0 {
            p.swap(0, 2); // BGRA to RGBA
        }
        Some(data)
    }
}

impl Renderer for MetalRenderer {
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
                let t = self.texture(MTLPixelFormat::RGBA8Unorm, Size::new(*w, *h), MTLTextureUsage::ShaderRead);
                if let Some(t) = &t {
                    replace(t, 0, 0, *w, *h, 4, data);
                }
                // A frame in flight keeps the texture it was given alive.
                self.ui_textures[i] = t;
            }
            UiBitmapOp::Update { id, data } => {
                if *id != UiFrame::WHITE
                    && let Some(Some(t)) = self.ui_textures.get(*id as usize)
                {
                    let (w, h) = (t.width() as u32, t.height() as u32);
                    // Turbo Ferret only adds to a bitmap mid-use: texels a
                    // frame in flight reads keep their values.
                    replace(t, 0, 0, w, h, 4, data);
                }
            }
            UiBitmapOp::Destroy { id } => {
                if *id != UiFrame::WHITE
                    && let Some(slot) = self.ui_textures.get_mut(*id as usize)
                {
                    *slot = None;
                }
            }
        }
    }

    fn begin_frame(&mut self, viewport: Size, clear: Rgba) {
        self.viewport = viewport;
        self.clear = clear;
        self.drew = false;
    }

    fn create_atlas_page(&mut self, page: u8, format: AtlasFormat, size: u32) {
        let i = page as usize;
        if self.pages.len() <= i {
            self.pages.resize_with(i + 1, || None);
        }
        // A page is replaced when the atlas is emptied: frames in flight may
        // still read the old one.
        self.wait_idle();
        let zeros = vec![0u8; (size * size) as usize * format.bytes()];
        if let Some(old) = self.pages[i].take()
            && old.size == size
            && old.format == format
        {
            replace(&old.texture, 0, 0, size, size, format.bytes(), &zeros);
            self.pages[i] = Some(old);
            return;
        }
        let pf = match format {
            AtlasFormat::R8 => MTLPixelFormat::R8Unorm,
            AtlasFormat::Rgba8 => MTLPixelFormat::RGBA8Unorm,
        };
        if let Some(texture) = self.texture(pf, Size::new(size, size), MTLTextureUsage::ShaderRead) {
            replace(&texture, 0, 0, size, size, format.bytes(), &zeros);
            self.pages[i] = Some(Page { texture, size, format });
        }
    }

    fn update_atlas(&mut self, u: &AtlasUpdate) {
        let Some(Some(p)) = self.pages.get(u.page as usize) else { return };
        let size = u64::from(p.size);
        if u64::from(u.x) + u64::from(u.w) > size || u64::from(u.y) + u64::from(u.h) > size {
            return;
        }
        // A whole page rewritten is an emptied atlas refilled (the frame
        // builder keeps its pages): frames in flight still read the old
        // glyphs there, so they finish first.
        if u.x == 0 && u.y == 0 && u.w == p.size && u.h == p.size {
            self.wait_idle();
        }
        let Some(Some(p)) = self.pages.get(u.page as usize) else { return };
        replace(&p.texture, u.x, u.y, u.w, u.h, p.format.bytes(), &u.data);
    }

    fn draw_grid(&mut self, f: &Frame<'_>) {
        if f.font_gamma != self.gamma_of {
            self.gamma_of = f.font_gamma;
            self.gamma = patter_render::gamma_table(f.font_gamma);
        }
        let si = (self.last.slot + 1) % SLOTS;
        let mut last = Last {
            uniforms: Uniforms {
                viewport: [f.viewport.w as f32, f.viewport.h as f32],
                cell: [f.cell.width as i32, f.cell.height as i32],
                pad: [f.padding.left as i32, f.padding.top as i32],
            },
            slot: si,
            bg: f.bg.len(),
            glyphs: Vec::new(),
            rects: f.decorations.len(),
            ui: f.ui.map(|ui| ui.batches.clone()).unwrap_or_default(),
        };
        // Coverage glyphs, then color glyphs, each in the frame's order
        // (overlapping glyphs blend as in the soft renderer), one draw per
        // run of the same page.
        self.scratch.clear();
        for (kind, format) in [(GlyphInstance::MASK, AtlasFormat::R8), (GlyphInstance::COLOR, AtlasFormat::Rgba8)] {
            for g in f.glyphs.iter().filter(|g| g.kind == kind) {
                let pi = g.page as usize;
                if !matches!(self.pages.get(pi), Some(Some(p)) if p.format == format) {
                    continue;
                }
                match last.glyphs.last_mut() {
                    Some((page, _, n)) if *page == pi => *n += 1,
                    _ => last.glyphs.push((pi, self.scratch.len(), 1)),
                }
                self.scratch.push(*g);
            }
        }
        let slot = &mut self.slots[si];
        slot.wait();
        slot.bg.upload(&self.device, f.bg);
        slot.glyphs.upload(&self.device, &self.scratch);
        slot.rects.upload(&self.device, f.decorations);
        if let Some(ui) = f.ui {
            slot.ui.upload(&self.device, &ui.quads);
        }
        self.last = last;
        self.drew = true;
    }

    fn end_frame(&mut self) {
        self.submit();
    }
}

/// Sizes the shaders' structs assume.
const _: () = assert!(std::mem::size_of::<Uniforms>() == 24);
const _: () = assert!(std::mem::size_of::<BgInstance>() == 12);
const _: () = assert!(std::mem::size_of::<GlyphInstance>() == 20);
const _: () = assert!(std::mem::size_of::<RectInstance>() == 16);
const _: () = assert!(std::mem::size_of::<UiQuad>() == 28);
