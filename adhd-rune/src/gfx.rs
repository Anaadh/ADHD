//! The GPU half of the effects.
//!
//! Rune draws the terminal's text into a page texture, and only when the text changed. Each frame
//! then costs one instanced draw that shows the page and every light, dot, line and letter over
//! it (`fx.rs` makes that list), and Rune's own drawing of the tabs, footer and boxes. The blur
//! for the neon text is also redone only when the page changed.

use rune::compose::{CacheTrim, Compositor, DeviceKey, Frame};
use rune::gpu::{self, BufferUsages, TextureFormat, TextureUsages};
use rune::render::EffectSite;

use crate::State;
use crate::fx::{Capture, List, Quad, SLOTS, tile};
use crate::screen::BACKGROUND;

/// The effect slot after the panes: everything before it is the page.
pub const PAGE: u32 = 1;
/// The effect slot after the tab strip and the footer, for their light.
pub const CHROME: u32 = 2;

const GLOW_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
const INK_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Draws `Quad`s. The kinds are `fx::Kind`. Colours are sRGB values and are blended as such, like
/// Direct2D does for the C++ ADHD.
const QUADS: &str = "
struct Frame { size: vec2f, pad: vec2f, background: vec4f }
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var page: texture_2d<f32>;
@group(0) @binding(3) var previous: texture_2d<f32>;
@group(0) @binding(4) var glow: texture_2d<f32>;
@group(0) @binding(5) var letters: texture_2d<f32>;
@group(0) @binding(6) var cleared: texture_2d<f32>;
@group(0) @binding(7) var lit: texture_2d<f32>;

struct In {
    @location(0) center: vec2f,
    @location(1) half: vec2f,
    @location(2) turn: vec2f,
    @location(3) alpha: f32,
    @location(4) kind: u32,
    @location(5) color: vec4f,
    @location(6) clip: vec4<u32>,
    @location(7) uv: vec4f,
}
struct Out {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) half: vec2f,
    @location(2) @interpolate(flat) color: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) @interpolate(flat) clip: vec4f,
}

@vertex
fn vs(@builtin(vertex_index) i: u32, in: In) -> Out {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    // Solid shapes get a pixel around them for their soft edge.
    let grow = select(0.0, 1.0, in.kind <= 1u);
    let local = corner * (in.half + grow);
    let turned = vec2f(local.x * in.turn.x - local.y * in.turn.y, local.x * in.turn.y + local.y * in.turn.x);
    let at = (in.center + turned) / frame.size * 2.0 - 1.0;
    var out: Out;
    out.position = vec4f(at.x, -at.y, 0.0, 1.0);
    out.local = local;
    out.half = in.half;
    out.color = vec4f(in.color.rgb, in.alpha);
    out.uv = in.uv.xy + (corner * 0.5 + 0.5) * in.uv.zw;
    out.kind = in.kind;
    out.clip = vec4f(in.clip);
    return out;
}

// The gradient stops of the scene lights: 1 at the middle, .61 at .22, .14 at .58, 0 at the edge.
fn light(d: f32) -> f32 {
    if d < 0.22 { return mix(1.0, 0.61, d / 0.22); }
    if d < 0.58 { return mix(0.61, 0.14, (d - 0.22) / 0.36); }
    return mix(0.14, 0.0, min((d - 0.58) / 0.42, 1.0));
}
fn halo(d: f32) -> f32 {
    if d < 0.42 { return mix(1.0, 0.42, d / 0.42); }
    return mix(0.42, 0.0, min((d - 0.42) / 0.58, 1.0));
}

@fragment
fn fs(in: Out) -> @location(0) vec4f {
    let at = in.position.xy;
    if at.x < in.clip.x || at.y < in.clip.y || at.x >= in.clip.z || at.y >= in.clip.w {
        return vec4f(0.0);
    }
    let alpha = in.color.a;
    switch in.kind {
        case 0u: {
            let edge = min(clamp(in.half + 0.5 - abs(in.local), vec2f(0.0), vec2f(1.0)), in.half * 2.0);
            let a = alpha * edge.x * edge.y;
            return vec4f(in.color.rgb * a, a);
        }
        case 1u: {
            let edge = min(clamp(in.half.x + 0.5 - length(in.local), 0.0, 1.0), in.half.x * 2.0);
            let a = alpha * edge;
            return vec4f(in.color.rgb * a, a);
        }
        case 2u: {
            let a = alpha * light(length(in.local / in.half));
            return vec4f(in.color.rgb * a, a);
        }
        case 3u: {
            let a = alpha * halo(length(in.local / in.half));
            return vec4f(in.color.rgb * a, a);
        }
        case 4u: {
            return vec4f(textureSampleLevel(page, smooth_sampler, in.uv / frame.size, 0.0).rgb, 1.0) * alpha;
        }
        case 5u: {
            return vec4f(textureSampleLevel(previous, smooth_sampler, in.uv / frame.size, 0.0).rgb, 1.0) * alpha;
        }
        case 6u: {
            // Added to what is there: no alpha.
            let c = textureSampleLevel(glow, smooth_sampler, in.uv / frame.size, 0.0).rgb;
            let there = textureSampleLevel(page, smooth_sampler, in.uv / frame.size, 0.0).rgb;
            // Only a bright cell background is this bright after the blur. Dark text on it stays dark.
            let lit = 1.0 - smoothstep(0.6, 0.95, max(c.r, max(c.g, c.b)));
            return vec4f(max(c - frame.background.rgb, vec3f(0.0)) * (1.0 - there) * lit * alpha, 0.0);
        }
        case 7u: {
            let size = vec2f(textureDimensions(letters));
            return textureSampleLevel(letters, smooth_sampler, in.uv / size, 0.0) * alpha;
        }
        case 9u: {
            // The camera moves by whole pixels, so there is nothing to smooth.
            let last = vec2<i32>(textureDimensions(lit)) - 1;
            let at = clamp(vec2<i32>(floor(in.uv)), vec2<i32>(0), last);
            return vec4f(textureLoad(lit, at, 0).rgb, 1.0) * alpha;
        }
        default: {
            let size = vec2f(textureDimensions(cleared));
            return textureSampleLevel(cleared, smooth_sampler, in.uv / size, 0.0) * alpha;
        }
    }
}
";

/// Lifts the ink of cells off a page: how far each pixel is from the background to the ink
/// colour is the glyph's coverage. Colour emoji are neither, and are kept whole.
const CAPTURE: &str = "
@group(0) @binding(0) var page: texture_2d<f32>;
struct In {
    @location(0) src: vec4f,
    @location(1) dst: vec2f,
    @location(2) fg: vec4f,
    @location(3) bg: vec4f,
}
struct Out {
    @builtin(position) position: vec4f,
    @location(0) src: vec2f,
    @location(1) @interpolate(flat) fg: vec4f,
    @location(2) @interpolate(flat) bg: vec4f,
}
@group(0) @binding(1) var<uniform> target_size: vec4f;
@vertex
fn vs(@builtin(vertex_index) i: u32, in: In) -> Out {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    let at = (in.dst + corner * in.src.zw) / target_size.xy * 2.0 - 1.0;
    return Out(vec4f(at.x, -at.y, 0.0, 1.0), in.src.xy + corner * in.src.zw, in.fg, in.bg);
}
@fragment
fn fs(in: Out) -> @location(0) vec4f {
    let c = textureLoad(page, vec2<i32>(floor(in.src)), 0).rgb;
    let ink = in.fg.rgb - in.bg.rgb;
    let seen = c - in.bg.rgb;
    let along = clamp(dot(seen, ink) / max(dot(ink, ink), 0.0001), 0.0, 1.0);
    let off = length(seen - ink * along);
    let a = max(along, smoothstep(0.08, 0.25, off));
    return vec4f(clamp(c - in.bg.rgb * (1.0 - a), vec3f(0.0), vec3f(a)), a);
}
";

/// One direction of a Gaussian blur, or with no direction the reduction before it.
const BLUR: &str = "
struct Blur { step: vec2f, sigma: f32, pad: f32 }
@group(0) @binding(0) var<uniform> blur: Blur;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var source: texture_2d<f32>;
struct Out { @builtin(position) position: vec4f, @location(0) uv: vec2f }
@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    return Out(vec4f(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0), corner);
}
@fragment
fn fs(in: Out) -> @location(0) vec4f {
    if blur.sigma <= 0.0 {
        let d = blur.step;
        let sum = textureSampleLevel(source, smooth_sampler, in.uv + vec2f(-d.x, -d.y), 0.0)
            + textureSampleLevel(source, smooth_sampler, in.uv + vec2f(d.x, -d.y), 0.0)
            + textureSampleLevel(source, smooth_sampler, in.uv + vec2f(-d.x, d.y), 0.0)
            + textureSampleLevel(source, smooth_sampler, in.uv + d, 0.0);
        return vec4f(sum.rgb * 0.25, 1.0);
    }
    let reach = i32(ceil(blur.sigma * 3.0));
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = -reach; i <= reach; i++) {
        let x = f32(i);
        let weight = exp(-x * x / (2.0 * blur.sigma * blur.sigma));
        sum += textureSampleLevel(source, smooth_sampler, in.uv + blur.step * x, 0.0).rgb * weight;
        total += weight;
    }
    return vec4f(sum / total, 1.0);
}
";

struct Texture {
    view: gpu::TextureView,
    size: [u32; 2],
}

/// Pipelines and everything else that does not depend on the window's size.
struct Engine {
    key: DeviceKey,
    format: TextureFormat,
    quads: gpu::RenderPipeline,
    capture: gpu::RenderPipeline,
    blur: gpu::RenderPipeline,
    quad_layout: gpu::BindGroupLayout,
    capture_layout: gpu::BindGroupLayout,
    blur_layout: gpu::BindGroupLayout,
    sampler: gpu::Sampler,
    frame: gpu::Buffer,
    /// The sizes of the letter atlas and of the texture of cleared text.
    targets: [gpu::Buffer; 2],
    /// Reduce, blur across, blur down.
    blurs: [gpu::Buffer; 3],
    instances: gpu::Buffer,
    /// The two quads that make the lit page.
    lighting: gpu::Buffer,
    copies: gpu::Buffer,
    /// Stands in for the texture of cleared text while nothing is cleared.
    empty: Texture,
}

/// The textures for one window size and cell size.
struct Pages {
    size: [u32; 2],
    cell: [f32; 2],
    page: [Texture; 2],
    current: usize,
    glow: [Texture; 2],
    /// The page and its glow together, so that most frames need neither the blur nor a blend.
    lit: Texture,
    letters: Texture,
    cleared: Option<Texture>,
    group: Option<gpu::BindGroup>,
}

#[derive(Default)]
pub struct Gfx {
    engine: Option<Engine>,
    pages: Option<Pages>,
    /// The version of the text that the page shows.
    drawn: Option<u64>,
    /// The page was drawn a moment ago; it is drawn once more in case a glyph was late.
    again: bool,
    /// The strength of the glow in the lit page, 0 for none.
    glowing: f32,
    busy: bool,
}

fn uniform(device: &gpu::Device, size: u64) -> gpu::Buffer {
    buffer(device, size, BufferUsages::UNIFORM)
}

fn buffer(device: &gpu::Device, size: u64, usage: BufferUsages) -> gpu::Buffer {
    device.create_buffer(&gpu::BufferDescriptor {
        label: Some("adhd"),
        size,
        usage: usage | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn texture(device: &gpu::Device, label: &str, size: [u32; 2], format: TextureFormat) -> Texture {
    let texture = device.create_texture(&gpu::TextureDescriptor {
        label: Some(label),
        size: gpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: gpu::TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    Texture {
        view: texture.create_view(&Default::default()),
        size,
    }
}

fn layout(device: &gpu::Device, entries: &[gpu::BindingType]) -> gpu::BindGroupLayout {
    let entries: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(i, ty)| gpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: gpu::ShaderStages::VERTEX_FRAGMENT,
            ty: *ty,
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
        label: Some("adhd"),
        entries: &entries,
    })
}

fn group(
    device: &gpu::Device,
    layout: &gpu::BindGroupLayout,
    resources: &[gpu::BindingResource],
) -> gpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(i, resource)| gpu::BindGroupEntry {
            binding: i as u32,
            resource: resource.clone(),
        })
        .collect();
    device.create_bind_group(&gpu::BindGroupDescriptor {
        label: Some("adhd"),
        layout,
        entries: &entries,
    })
}

const UNIFORM: gpu::BindingType = gpu::BindingType::Buffer {
    ty: gpu::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};
const IMAGE: gpu::BindingType = gpu::BindingType::Texture {
    sample_type: gpu::TextureSampleType::Float { filterable: true },
    view_dimension: gpu::TextureViewDimension::D2,
    multisampled: false,
};
const SAMPLER: gpu::BindingType = gpu::BindingType::Sampler(gpu::SamplerBindingType::Filtering);

/// What a pipeline draws: its shader, where to, and the instances it reads.
struct Drawing<'a> {
    label: &'a str,
    shader: &'a str,
    layout: &'a gpu::BindGroupLayout,
    format: TextureFormat,
    blend: Option<gpu::BlendState>,
    /// The bytes per instance and their attributes, if any.
    instance: Option<(u64, &'a [gpu::VertexAttribute])>,
}

fn pipeline(
    device: &gpu::Device,
    cache: Option<&gpu::PipelineCache>,
    d: Drawing,
) -> gpu::RenderPipeline {
    let module = device.create_shader_module(gpu::ShaderModuleDescriptor {
        label: Some(d.label),
        source: gpu::ShaderSource::Wgsl(d.shader.into()),
    });
    let layout = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
        label: Some(d.label),
        bind_group_layouts: &[Some(d.layout)],
        immediate_size: 0,
    });
    let buffers: Vec<_> = d
        .instance
        .iter()
        .map(|(stride, attributes)| {
            Some(gpu::VertexBufferLayout {
                array_stride: *stride,
                step_mode: gpu::VertexStepMode::Instance,
                attributes,
            })
        })
        .collect();
    device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
        label: Some(d.label),
        layout: Some(&layout),
        vertex: gpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: Some(gpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(gpu::ColorTargetState {
                format: d.format,
                blend: d.blend,
                write_mask: gpu::ColorWrites::ALL,
            })],
        }),
        primitive: gpu::PrimitiveState {
            topology: gpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache,
    })
}

const fn attribute(
    format: gpu::VertexFormat,
    offset: u64,
    shader_location: u32,
) -> gpu::VertexAttribute {
    gpu::VertexAttribute {
        format,
        offset,
        shader_location,
    }
}

const QUAD_ATTRIBUTES: [gpu::VertexAttribute; 8] = [
    attribute(gpu::VertexFormat::Float32x2, 0, 0),
    attribute(gpu::VertexFormat::Float32x2, 8, 1),
    attribute(gpu::VertexFormat::Float32x2, 16, 2),
    attribute(gpu::VertexFormat::Float32, 24, 3),
    attribute(gpu::VertexFormat::Uint32, 28, 4),
    attribute(gpu::VertexFormat::Unorm8x4, 32, 5),
    attribute(gpu::VertexFormat::Uint16x4, 40, 6),
    attribute(gpu::VertexFormat::Float32x4, 48, 7),
];
const CAPTURE_ATTRIBUTES: [gpu::VertexAttribute; 4] = [
    attribute(gpu::VertexFormat::Float32x4, 0, 0),
    attribute(gpu::VertexFormat::Float32x2, 16, 1),
    attribute(gpu::VertexFormat::Unorm8x4, 24, 2),
    attribute(gpu::VertexFormat::Unorm8x4, 28, 3),
];
const _: () = assert!(size_of::<Quad>() == 64 && size_of::<Capture>() == 32);

impl Engine {
    fn new(f: &Frame<'_, State>) -> Engine {
        let (device, cache) = (f.device, f.pipeline_cache());
        gpu::register_wgsl_compiler();
        let quad_layout = layout(
            device,
            &[UNIFORM, SAMPLER, IMAGE, IMAGE, IMAGE, IMAGE, IMAGE, IMAGE],
        );
        let capture_layout = layout(device, &[IMAGE, UNIFORM]);
        let blur_layout = layout(device, &[UNIFORM, SAMPLER, IMAGE]);
        let make = |drawing| pipeline(device, cache.as_ref(), drawing);
        let engine = Engine {
            key: f.device_key(),
            format: f.format,
            quads: make(Drawing {
                label: "adhd quads",
                shader: QUADS,
                layout: &quad_layout,
                format: f.format,
                blend: Some(gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                instance: Some((size_of::<Quad>() as u64, &QUAD_ATTRIBUTES)),
            }),
            capture: make(Drawing {
                label: "adhd capture",
                shader: CAPTURE,
                layout: &capture_layout,
                format: INK_FORMAT,
                blend: None,
                instance: Some((size_of::<Capture>() as u64, &CAPTURE_ATTRIBUTES)),
            }),
            blur: make(Drawing {
                label: "adhd blur",
                shader: BLUR,
                layout: &blur_layout,
                format: GLOW_FORMAT,
                blend: None,
                instance: None,
            }),
            quad_layout,
            capture_layout,
            blur_layout,
            sampler: device.create_sampler(&gpu::SamplerDescriptor {
                mag_filter: gpu::FilterMode::Linear,
                min_filter: gpu::FilterMode::Linear,
                ..Default::default()
            }),
            frame: uniform(device, 32),
            targets: std::array::from_fn(|_| uniform(device, 16)),
            blurs: std::array::from_fn(|_| uniform(device, 16)),
            instances: buffer(
                device,
                2048 * size_of::<Quad>() as u64,
                BufferUsages::VERTEX,
            ),
            lighting: buffer(device, 2 * size_of::<Quad>() as u64, BufferUsages::VERTEX),
            copies: buffer(
                device,
                256 * size_of::<Capture>() as u64,
                BufferUsages::VERTEX,
            ),
            empty: texture(device, "adhd empty", [1, 1], INK_FORMAT),
        };
        f.note_pipeline_compiled();
        engine
    }
}

impl Pages {
    fn new(device: &gpu::Device, format: TextureFormat, size: [u32; 2], cell: [f32; 2]) -> Pages {
        // A quarter of the size loses nothing under a blur this wide.
        let by = if cell[1] >= 18.0 { 4 } else { 2 };
        let small = size.map(|v| v.div_ceil(by));
        let [tw, th] = tile(cell[0], cell[1]);
        let atlas = [(SLOTS[0] as f32 * tw) as u32, (SLOTS[1] as f32 * th) as u32];
        Pages {
            size,
            cell,
            page: std::array::from_fn(|_| texture(device, "adhd page", size, format)),
            current: 0,
            glow: std::array::from_fn(|_| texture(device, "adhd glow", small, GLOW_FORMAT)),
            lit: texture(device, "adhd lit page", size, format),
            letters: texture(device, "adhd letters", atlas, INK_FORMAT),
            cleared: None,
            group: None,
        }
    }

    /// What the quads read, with `lit` as the lit page.
    fn bind(&self, device: &gpu::Device, e: &Engine, lit: &Texture) -> gpu::BindGroup {
        let cleared = self.cleared.as_ref().unwrap_or(&e.empty);
        let view = |t| gpu::BindingResource::TextureView(t);
        group(
            device,
            &e.quad_layout,
            &[
                e.frame.as_entire_binding(),
                gpu::BindingResource::Sampler(&e.sampler),
                view(&self.page[self.current].view),
                view(&self.page[self.current ^ 1].view),
                view(&self.glow[0].view),
                view(&self.letters.view),
                view(&cleared.view),
                view(&lit.view),
            ],
        )
    }
}

fn pass<'e>(
    encoder: &'e mut gpu::CommandEncoder,
    view: &gpu::TextureView,
    clear: Option<[f32; 3]>,
) -> gpu::RenderPass<'e> {
    encoder.begin_render_pass(&gpu::RenderPassDescriptor {
        label: Some("adhd"),
        color_attachments: &[Some(gpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: gpu::Operations {
                load: clear.map_or(gpu::LoadOp::Load, |[r, g, b]| {
                    gpu::LoadOp::Clear(gpu::Color {
                        r: r as f64,
                        g: g as f64,
                        b: b as f64,
                        a: 1.0,
                    })
                }),
                store: gpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Uploads instances, in a larger buffer when the old one is full.
fn upload<T: bytemuck::Pod>(f: &mut Frame<'_, State>, to: &mut gpu::Buffer, data: &[T]) {
    let bytes: &[u8] = bytemuck::cast_slice(data);
    if bytes.len() as u64 > to.size() {
        *to = buffer(
            f.device,
            (bytes.len() as u64).next_power_of_two(),
            BufferUsages::VERTEX,
        );
    }
    if !bytes.is_empty() {
        f.write_buffer(to, 0, bytes);
    }
}

impl Gfx {
    /// Copies the ink of cells off the current page into the atlas or the texture of cleared text.
    fn copy(&self, f: &mut Frame<'_, State>, range: std::ops::Range<u32>, cleared: bool) {
        let (Some(e), Some(p)) = (&self.engine, &self.pages) else {
            return;
        };
        let target = if cleared {
            p.cleared.as_ref()
        } else {
            Some(&p.letters)
        };
        let Some(target) = target.filter(|_| !range.is_empty()) else {
            return;
        };
        let bound = group(
            f.device,
            &e.capture_layout,
            &[
                gpu::BindingResource::TextureView(&p.page[p.current].view),
                e.targets[cleared as usize].as_entire_binding(),
            ],
        );
        let mut pass = pass(f.encoder, &target.view, None);
        pass.set_pipeline(&e.capture);
        pass.set_bind_group(0, &bound, &[]);
        pass.set_vertex_buffer(0, e.copies.slice(..));
        pass.draw(0..4, range);
    }

    /// Draws the page and its glow into the lit page.
    fn light(&self, f: &mut Frame<'_, State>, glow: f32) {
        let (Some(e), Some(p)) = (&self.engine, &self.pages) else {
            return;
        };
        let quads = List::lit(p.size.map(|v| v as f32), glow);
        f.write_buffer(&e.lighting, 0, bytemuck::cast_slice(&quads));
        // A pass cannot read the texture it draws to.
        let bound = p.bind(f.device, e, &e.empty);
        let mut pass = pass(f.encoder, &p.lit.view, Some([0.0; 3]));
        pass.set_pipeline(&e.quads);
        pass.set_bind_group(0, &bound, &[]);
        pass.set_vertex_buffer(0, e.lighting.slice(..));
        pass.draw(0..4, 0..2);
    }

    /// Blurs the current page for the neon glow of its text.
    fn blur(&self, f: &mut Frame<'_, State>) {
        let (Some(e), Some(p)) = (&self.engine, &self.pages) else {
            return;
        };
        let [w, h] = p.glow[0].size.map(|v| v as f32);
        let sigma = p.cell[1] * 0.24 * w / p.size[0] as f32;
        let [pw, ph] = p.size.map(|v| v as f32);
        let steps = [
            // Four samples between pixels cover the whole block that becomes one.
            [0.25 * (pw / w) / pw, 0.25 * (ph / h) / ph, 0.0, 0.0],
            [1.0 / w, 0.0, sigma, 0.0],
            [0.0, 1.0 / h, sigma, 0.0],
        ];
        let page = &p.page[p.current].view;
        let views = [
            (page, &p.glow[0].view),
            (&p.glow[0].view, &p.glow[1].view),
            (&p.glow[1].view, &p.glow[0].view),
        ];
        for ((buffer, step), (from, to)) in e.blurs.iter().zip(steps).zip(views) {
            f.write_buffer(buffer, 0, bytemuck::cast_slice(&step));
            let bound = group(
                f.device,
                &e.blur_layout,
                &[
                    buffer.as_entire_binding(),
                    gpu::BindingResource::Sampler(&e.sampler),
                    gpu::BindingResource::TextureView(from),
                ],
            );
            let mut pass = pass(f.encoder, to, Some([0.0; 3]));
            pass.set_pipeline(&e.blur);
            pass.set_bind_group(0, &bound, &[]);
            pass.draw(0..4, 0..1);
        }
    }
}

impl Compositor<State> for Gfx {
    fn render(&mut self, f: &mut Frame<'_, State>) {
        let slot = |mark| f.effect_slot(mark).map(|slot| slot.index);
        let (Some(page_slot), Some(chrome_slot)) = (slot(PAGE), slot(CHROME)) else {
            self.busy = false;
            return f.draw_ui();
        };
        if self
            .engine
            .as_ref()
            .is_none_or(|e| e.key != f.device_key() || e.format != f.format)
        {
            self.release_gpu();
            self.engine = Some(Engine::new(f));
        }
        let size = [f.size.0, f.size.1];
        let chrome = f.rt.state.compose(f.dt, size);
        let area = f.rt.state.fx_area();
        let cell = [area.cw, area.ch];
        let count = f.rt.instances().len() as u32;
        if self
            .pages
            .as_ref()
            .is_none_or(|p| p.size != size || p.cell != cell)
        {
            self.pages = Some(Pages::new(f.device, f.format, size, cell));
            self.drawn = None;
            // Copies planned for the old page have no source any more.
            f.rt.state.fx.captured();
        }
        let version = f.rt.state.page_version;
        let glow = f.rt.state.fx.text_glow();
        let redraw = self.drawn != Some(version) || std::mem::take(&mut self.again);
        let changed = self.drawn != Some(version);

        // Letters that leave are copied from the old page, letters that arrive from the new one.
        let fx = &mut f.rt.state.fx;
        let (leaving, cleared) = (fx.leaving.len() as u32, fx.cleared.len() as u32);
        let mut copies = std::mem::take(&mut fx.leaving);
        copies.append(&mut fx.cleared);
        copies.append(&mut fx.arriving);
        let swap = fx.keep_previous && changed;
        let fading = fx.fading();
        fx.captured();
        let quads = std::mem::take(&mut fx.list.quads);

        let (Some(e), Some(p)) = (&mut self.engine, &mut self.pages) else {
            return;
        };
        if fading && p.cleared.is_none() {
            p.cleared = Some(texture(f.device, "adhd cleared", size, INK_FORMAT));
            p.group = None;
        } else if !fading && p.cleared.take().is_some() {
            p.group = None;
        }
        upload(f, &mut e.copies, &copies);
        upload(f, &mut e.instances, &quads);
        let background = BACKGROUND.map(|c| c as f32 / 255.0);
        let [r, g, b] = background;
        let (w, h) = (size[0] as f32, size[1] as f32);
        f.write_buffer(
            &e.frame,
            0,
            bytemuck::cast_slice(&[w, h, 0.0, 0.0, r, g, b, 1.0]),
        );
        if !copies.is_empty() {
            let [aw, ah] = p.letters.size.map(|v| v as f32);
            f.write_buffer(&e.targets[0], 0, bytemuck::cast_slice(&[aw, ah, 0.0, 0.0]));
            f.write_buffer(&e.targets[1], 0, bytemuck::cast_slice(&[w, h, 0.0, 0.0]));
        }
        if cleared > 0
            && let Some(target) = &p.cleared
        {
            drop(pass(f.encoder, &target.view, Some([0.0; 3])));
        }

        f.prepare_ui();
        f.ui.encode_layers(f.encoder);
        self.copy(f, 0..leaving, false);
        self.copy(f, leaving..leaving + cleared, true);
        if redraw {
            let Some(p) = &mut self.pages else { return };
            if swap {
                p.current ^= 1;
                p.group = None;
            }
            let mut pass = pass(f.encoder, &p.page[p.current].view, Some(background));
            f.ui.draw_range(&mut pass, f.format, 0..page_slot);
            drop(pass);
            f.rt.state.page_drawn();
            self.drawn = Some(version);
            self.again = changed;
        }
        if glow > 0.0 && (redraw || self.glowing != glow) {
            self.blur(f);
            self.light(f, glow);
        }
        self.glowing = glow;
        self.copy(f, leaving + cleared..copies.len() as u32, false);

        let (Some(e), Some(p)) = (&self.engine, &mut self.pages) else {
            return;
        };
        if p.group.is_none() {
            p.group = Some(p.bind(f.device, e, &p.lit));
        }
        let bound = &p.group;
        let draw = |pass: &mut gpu::RenderPass<'_>, range: std::ops::Range<u32>| {
            if !range.is_empty() {
                pass.set_pipeline(&e.quads);
                pass.set_bind_group(0, bound, &[]);
                pass.set_vertex_buffer(0, e.instances.slice(..));
                pass.draw(0..4, range);
            }
        };
        let mut pass = pass(f.encoder, f.target, Some(background));
        draw(&mut pass, 0..chrome as u32);
        f.ui.draw_range(&mut pass, f.format, page_slot + 1..chrome_slot);
        draw(&mut pass, chrome as u32..quads.len() as u32);
        let mut nothing = |_: &mut gpu::RenderPass<'_>, _: &EffectSite<'_>| {};
        f.ui.draw_range_with(&mut pass, f.format, chrome_slot + 1..count, &mut nothing);
        drop(pass);

        let state = &mut f.rt.state;
        state.fx.list.quads = quads;
        self.busy = state.busy();
        if self.again {
            f.request_redraw();
        }
    }

    fn animating(&self) -> bool {
        self.busy
    }

    fn release_gpu(&mut self) {
        self.engine = None;
        self.pages = None;
        self.drawn = None;
    }

    fn trim_caches(&mut self, trim: CacheTrim) -> bool {
        // A hidden window needs no page; the next frame draws it again.
        let hidden = matches!(
            trim,
            CacheTrim::Rest { all: true } | CacheTrim::MemoryWarning { all: true }
        );
        if hidden {
            self.drawn = None;
        }
        hidden && self.pages.take().is_some()
    }
}
