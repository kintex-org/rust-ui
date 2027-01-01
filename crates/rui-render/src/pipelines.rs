//! Instanced render pipelines, WGSL shaders, and CPU-side instance encoding.
//!
//! Every primitive type has its own pipeline but shares three bind group layouts:
//!
//! - group 0: frame uniform (target size in physical pixels and scale factor)
//! - group 1: instance storage buffer and clip-block storage buffer
//! - group 2: texture and sampler for glyph, image, and composite pipelines
//!
//! All pipelines draw a six-vertex quad per instance with premultiplied alpha
//! blending (`One` / `OneMinusSrcAlpha`). Geometry is given in logical pixels and
//! multiplied by the frame scale; anti-aliasing uses physical pixels.
//!
//! # Texture convention
//!
//! Image and color glyph textures hold **premultiplied** sRGB values: the
//! renderer premultiplies straight-alpha pixels when uploading them
//! (`premultiply_rgba8`), and external surface textures must already contain
//! premultiplied values. The image and color glyph shaders sample these
//! textures directly without multiplying by alpha again, so bilinear filtering
//! blends color and coverage together instead of producing dark fringes at
//! transparent edges. Grayscale glyph atlases hold single-channel coverage
//! masks and are tinted by the shader.
//!
//! # Instance buffers
//!
//! Instances are serialized into packed little-endian byte buffers matching the
//! WGSL storage struct layouts exactly. The renderer keeps one persistent GPU
//! buffer per primitive kind and only reallocates when a frame needs more space.

use std::num::NonZeroU64;
use std::sync::mpsc::{Receiver, Sender, channel};

use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, BlendComponent, BlendFactor,
    BlendOperation, BlendState, BufferBinding, BufferBindingType, BufferDescriptor, BufferUsages,
    ColorWrites, FragmentState, MultisampleState, PipelineCompilationOptions, PipelineLayout,
    PipelineLayoutDescriptor, PrimitiveState, PrimitiveTopology, RenderPipeline,
    RenderPipelineDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages, TextureFormat,
    TextureSampleType, TextureView, TextureViewDimension, VertexState,
};

/// Maximum number of gradient stops encoded per quad instance.
pub(crate) const MAX_STOPS: usize = 8;

/// Maximum number of nested rounded clips per layer.
pub(crate) const MAX_CLIPS: usize = 8;

/// Encoded size of a [`ClipBlock`] in bytes.
pub(crate) const CLIP_BLOCK_BYTES: usize = 16 + MAX_CLIPS * 32;

const COMMON_WGSL: &str = r#"
struct Frame {
    viewport: vec4<f32>,
};
@group(0) @binding(0) var<uniform> frame: Frame;

struct ClipShape {
    rect: vec4<f32>,
    radii: vec4<f32>,
};
struct ClipBlock {
    count: vec4<u32>,
    shapes: array<ClipShape, 8>,
};
@group(1) @binding(1) var<storage, read> clips: array<ClipBlock>;

// Blending happens in sRGB space like in browsers: straight sRGB values are
// premultiplied by alpha and written to Unorm targets without any conversion.
fn premultiply(color: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(color.rgb * color.a, color.a);
}

fn to_clip(pos_px: vec2<f32>) -> vec4<f32> {
    let ndc = vec2<f32>(
        pos_px.x / frame.viewport.x * 2.0 - 1.0,
        1.0 - pos_px.y / frame.viewport.y * 2.0,
    );
    return vec4<f32>(ndc, 0.0, 1.0);
}

fn quad_corner(vertex_index: u32) -> vec2<f32> {
    var idx = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u);
    let c = idx[vertex_index];
    return vec2<f32>(f32(c & 1u), f32((c >> 1u) & 1u));
}

fn sdf_rounded_box(p: vec2<f32>, center: vec2<f32>, half: vec2<f32>, radii: vec4<f32>) -> f32 {
    let q = p - center;
    var r = radii.x;
    if (q.x >= 0.0) {
        if (q.y >= 0.0) {
            r = radii.z;
        } else {
            r = radii.y;
        }
    } else {
        if (q.y >= 0.0) {
            r = radii.w;
        }
    }
    let h = max(half, vec2<f32>(0.0));
    let rr = min(r, min(h.x, h.y));
    let d = vec2<f32>(abs(q.x) - (h.x - rr), abs(q.y) - (h.y - rr));
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - rr;
}

fn clip_coverage(clip_index: u32, p_px: vec2<f32>) -> f32 {
    let s = frame.viewport.z;
    let block = clips[clip_index];
    var cov = 1.0;
    let n = min(block.count.x, 8u);
    for (var i = 0u; i < n; i = i + 1u) {
        let shape = block.shapes[i];
        let rect_px = shape.rect * s;
        let center = rect_px.xy + rect_px.zw * 0.5;
        let half = rect_px.zw * 0.5;
        let d = sdf_rounded_box(p_px, center, half, shape.radii * s);
        cov = cov * clamp(0.5 - d, 0.0, 1.0);
    }
    return cov;
}
"#;

const QUAD_WGSL: &str = r#"
struct QuadInstance {
    rect: vec4<f32>,
    radii: vec4<f32>,
    border: vec4<f32>,
    border_color: vec4<f32>,
    fill_color: vec4<f32>,
    grad: vec4<f32>,
    grad_meta: vec4<f32>,
    stop_offsets: array<f32, 8>,
    stop_colors: array<vec4<f32>, 8>,
    aux: vec4<u32>,
};
@group(1) @binding(0) var<storage, read> quads: array<QuadInstance>;

struct QuadVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) index: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> QuadVarying {
    let inst = quads[instance_index];
    let corner = quad_corner(vertex_index);
    let s = frame.viewport.z;
    let pad = vec2<f32>(1.0 / s, 1.0 / s);
    let origin = inst.rect.xy - pad;
    let size = inst.rect.zw + pad * 2.0;
    let pos_logical = origin + corner * size;
    var out: QuadVarying;
    out.position = to_clip(pos_logical * s);
    out.index = instance_index;
    return out;
}

fn mix_straight_srgb(a: vec4<f32>, b: vec4<f32>, f: f32) -> vec4<f32> {
    let alpha = mix(a.a, b.a, f);
    let rgb = mix(a.rgb * a.a, b.rgb * b.a, f);
    if (alpha > 1.0e-5) {
        return vec4<f32>(rgb / alpha, alpha);
    }
    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
}

fn gradient_color(index: u32, p_logical: vec2<f32>) -> vec4<f32> {
    let inst = quads[index];
    let n = min(u32(inst.grad_meta.y), 8u);
    if (n == 0u) {
        return inst.fill_color;
    }
    if (n == 1u) {
        return inst.stop_colors[0];
    }
    let a = inst.grad.xy;
    let b = inst.grad.zw;
    let d = b - a;
    let len2 = max(dot(d, d), 1.0e-6);
    let t = clamp(dot(p_logical - a, d) / len2, 0.0, 1.0);
    var idx = 0u;
    for (var i = 1u; i < n; i = i + 1u) {
        if (t >= inst.stop_offsets[i]) {
            idx = i;
        }
    }
    let i0 = min(idx, n - 2u);
    let i1 = i0 + 1u;
    let o0 = inst.stop_offsets[i0];
    let o1 = inst.stop_offsets[i1];
    let f = clamp((t - o0) / max(o1 - o0, 1.0e-6), 0.0, 1.0);
    return mix_straight_srgb(inst.stop_colors[i0], inst.stop_colors[i1], f);
}

@fragment
fn fs_main(in: QuadVarying) -> @location(0) vec4<f32> {
    let inst = quads[in.index];
    let s = frame.viewport.z;
    let p_px = in.position.xy;
    let p_logical = p_px / s;
    let rect_px = inst.rect * s;
    let center = rect_px.xy + rect_px.zw * 0.5;
    let half = rect_px.zw * 0.5;
    let radii = inst.radii * s;
    let d_outer = sdf_rounded_box(p_px, center, half, radii);
    let cov_outer = clamp(0.5 - d_outer, 0.0, 1.0);

    let bw = inst.border * s;
    let inner_origin = rect_px.xy + vec2<f32>(bw.w, bw.x);
    let inner_size = max(rect_px.zw - vec2<f32>(bw.w + bw.y, bw.x + bw.z), vec2<f32>(0.0));
    var cov_inner = 0.0;
    if (inner_size.x > 0.0 && inner_size.y > 0.0) {
        let r_in = max(
            vec4<f32>(
                radii.x - max(bw.x, bw.w),
                radii.y - max(bw.x, bw.y),
                radii.z - max(bw.z, bw.y),
                radii.w - max(bw.z, bw.w),
            ),
            vec4<f32>(0.0),
        );
        let d_inner = sdf_rounded_box(p_px, inner_origin + inner_size * 0.5, inner_size * 0.5, r_in);
        cov_inner = min(clamp(0.5 - d_inner, 0.0, 1.0), cov_outer);
    }
    let cov_band = max(cov_outer - cov_inner, 0.0);

    var fill_srgb = inst.fill_color;
    if (inst.grad_meta.x > 0.5) {
        fill_srgb = gradient_color(in.index, p_logical);
    }
    // CSS paints the background under the border (border-box): the fill covers
    // the outer shape, the border band blends on top of it.
    let fill = premultiply(fill_srgb) * cov_outer;
    let band = premultiply(inst.border_color) * cov_band;
    let out = band + fill * (1.0 - band.a);
    return out * clip_coverage(inst.aux.x, p_px);
}
"#;

const SHADOW_WGSL: &str = r#"
struct ShadowInstance {
    rect: vec4<f32>,
    radii: vec4<f32>,
    bounds: vec4<f32>,
    offset_blur_spread: vec4<f32>,
    color: vec4<f32>,
    flags: vec4<u32>,
};
@group(1) @binding(0) var<storage, read> shadows: array<ShadowInstance>;

struct ShadowVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) index: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> ShadowVarying {
    let inst = shadows[instance_index];
    let corner = quad_corner(vertex_index);
    let s = frame.viewport.z;
    let pos_logical = inst.bounds.xy + corner * inst.bounds.zw;
    var out: ShadowVarying;
    out.position = to_clip(pos_logical * s);
    out.index = instance_index;
    return out;
}

fn erf_approx(x: f32) -> f32 {
    let sign_x = select(-1.0, 1.0, x >= 0.0);
    let ax = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let poly = (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
    let y = 1.0 - poly * exp(-ax * ax);
    return sign_x * y;
}

@fragment
fn fs_main(in: ShadowVarying) -> @location(0) vec4<f32> {
    let inst = shadows[in.index];
    let s = frame.viewport.z;
    let p_px = in.position.xy;
    let rect_px = inst.rect * s;
    var center = rect_px.xy + rect_px.zw * 0.5;
    var half = rect_px.zw * 0.5;
    var radii = inst.radii * s;
    let offset_px = inst.offset_blur_spread.xy * s;
    let blur_px = max(inst.offset_blur_spread.z, 0.0) * s;
    let spread_px = inst.offset_blur_spread.w * s;
    let inset = inst.flags.x == 1u;

    if (inset) {
        half = max(half - vec2<f32>(spread_px, spread_px), vec2<f32>(0.0));
        center = center + offset_px;
        radii = max(radii - vec4<f32>(spread_px), vec4<f32>(0.0));
    } else {
        half = half + vec2<f32>(spread_px, spread_px);
        center = center + offset_px;
        radii = max(radii + vec4<f32>(spread_px), vec4<f32>(0.0));
    }
    let d = sdf_rounded_box(p_px, center, half, radii);
    let sigma = blur_px * 0.5;
    var factor = 0.0;
    if (sigma <= 0.0001) {
        if (inset) {
            factor = clamp(0.5 + d, 0.0, 1.0);
        } else {
            factor = clamp(0.5 - d, 0.0, 1.0);
        }
    } else {
        let z = d / (sigma * 1.41421356);
        let e = erf_approx(z);
        if (inset) {
            factor = 0.5 * (1.0 + e);
        } else {
            factor = 0.5 * (1.0 - e);
        }
    }
    let elem_center = rect_px.xy + rect_px.zw * 0.5;
    let elem_half = max(rect_px.zw * 0.5, vec2<f32>(0.0));
    let d_elem = sdf_rounded_box(p_px, elem_center, elem_half, inst.radii * s);
    let elem_cov = clamp(0.5 - d_elem, 0.0, 1.0);
    if (inset) {
        factor = factor * elem_cov;
    } else if (elem_cov >= 1.0) {
        // CSS paints outer shadows only outside the border box. Fully covered
        // element pixels drop the shadow; anti-aliased edge pixels keep it
        // behind the fill so an opaque fill never shows a bright seam.
        factor = 0.0;
    }
    let color = premultiply(inst.color) * clamp(factor, 0.0, 1.0);
    return color * clip_coverage(inst.flags.y, p_px);
}
"#;

const GLYPH_GRAY_WGSL: &str = r#"
struct GlyphInstance {
    rect: vec4<f32>,
    uv: vec4<f32>,
    color: vec4<f32>,
    aux: vec4<u32>,
};
@group(1) @binding(0) var<storage, read> glyphs: array<GlyphInstance>;
@group(2) @binding(0) var tex: texture_2d<f32>;
@group(2) @binding(1) var tex_sampler: sampler;

struct GlyphVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) index: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> GlyphVarying {
    let inst = glyphs[instance_index];
    let corner = quad_corner(vertex_index);
    let pos_px = inst.rect.xy + corner * inst.rect.zw;
    var out: GlyphVarying;
    out.position = to_clip(pos_px);
    out.uv = mix(inst.uv.xy, inst.uv.zw, corner);
    out.index = instance_index;
    return out;
}

@fragment
fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
    let inst = glyphs[in.index];
    let mask = textureSample(tex, tex_sampler, in.uv).r;
    let tint = premultiply(inst.color);
    let out = tint * mask;
    return out * clip_coverage(inst.aux.x, in.position.xy);
}
"#;

const GLYPH_COLOR_WGSL: &str = r#"
struct GlyphInstance {
    rect: vec4<f32>,
    uv: vec4<f32>,
    color: vec4<f32>,
    aux: vec4<u32>,
};
@group(1) @binding(0) var<storage, read> glyphs: array<GlyphInstance>;
@group(2) @binding(0) var tex: texture_2d<f32>;
@group(2) @binding(1) var tex_sampler: sampler;

struct GlyphVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) index: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> GlyphVarying {
    let inst = glyphs[instance_index];
    let corner = quad_corner(vertex_index);
    let pos_px = inst.rect.xy + corner * inst.rect.zw;
    var out: GlyphVarying;
    out.position = to_clip(pos_px);
    out.uv = mix(inst.uv.xy, inst.uv.zw, corner);
    out.index = instance_index;
    return out;
}

@fragment
fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
    let inst = glyphs[in.index];
    let c = textureSample(tex, tex_sampler, in.uv);
    return c * clip_coverage(inst.aux.x, in.position.xy);
}
"#;

const IMAGE_WGSL: &str = r#"
struct ImageInstance {
    rect: vec4<f32>,
    radii: vec4<f32>,
    image_size: vec4<f32>,
    // extra.x: object-fit code, extra.y: opacity multiplier.
    extra: vec4<f32>,
    aux: vec4<u32>,
};
@group(1) @binding(0) var<storage, read> images: array<ImageInstance>;
@group(2) @binding(0) var tex: texture_2d<f32>;
@group(2) @binding(1) var tex_sampler: sampler;

struct ImageVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) index: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> ImageVarying {
    let inst = images[instance_index];
    let corner = quad_corner(vertex_index);
    let s = frame.viewport.z;
    let pad = vec2<f32>(1.0 / s, 1.0 / s);
    let origin = inst.rect.xy - pad;
    let size = inst.rect.zw + pad * 2.0;
    let pos_logical = origin + corner * size;
    var out: ImageVarying;
    out.position = to_clip(pos_logical * s);
    out.index = instance_index;
    return out;
}

@fragment
fn fs_main(in: ImageVarying) -> @location(0) vec4<f32> {
    let inst = images[in.index];
    let s = frame.viewport.z;
    let p_px = in.position.xy;
    let p_logical = p_px / s;
    let rect_px = inst.rect * s;
    let center = rect_px.xy + rect_px.zw * 0.5;
    let half = rect_px.zw * 0.5;
    let cov_shape = clamp(0.5 - sdf_rounded_box(p_px, center, half, inst.radii * s), 0.0, 1.0);

    let local = p_logical - inst.rect.xy;
    let size = inst.rect.zw;
    let img = max(inst.image_size.xy, vec2<f32>(1.0));
    let fit = i32(inst.extra.x);
    var drawn = size;
    var offset = vec2<f32>(0.0);
    if (fit == 1) {
        let k = min(size.x / img.x, size.y / img.y);
        drawn = img * k;
        offset = (size - drawn) * 0.5;
    } else if (fit == 2) {
        let k = max(size.x / img.x, size.y / img.y);
        drawn = img * k;
        offset = (size - drawn) * 0.5;
    } else if (fit == 3) {
        drawn = img;
        offset = (size - drawn) * 0.5;
    } else if (fit >= 4) {
        let k = min(1.0, min(size.x / img.x, size.y / img.y));
        drawn = img * k;
        offset = (size - drawn) * 0.5;
    }
    let uv = (local - offset) / max(drawn, vec2<f32>(1.0e-5));
    var img_cov = 1.0;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        img_cov = 0.0;
    }
    let c = textureSample(tex, tex_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)));
    let out = c * img_cov * inst.extra.y;
    return out * cov_shape * clip_coverage(inst.aux.x, p_px);
}
"#;

const COMPOSITE_WGSL: &str = r#"
struct CompositeInstance {
    affine: vec4<f32>,
    translate: vec4<f32>,
    size: vec4<f32>,
    aux: vec4<u32>,
};
@group(1) @binding(0) var<storage, read> composites: array<CompositeInstance>;
@group(2) @binding(0) var tex: texture_2d<f32>;
@group(2) @binding(1) var tex_sampler: sampler;

struct CompositeVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) index: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> CompositeVarying {
    let inst = composites[instance_index];
    let corner = quad_corner(vertex_index);
    let local = corner * inst.size.xy;
    let p = vec2<f32>(
        inst.affine.x * local.x + inst.affine.z * local.y + inst.translate.x,
        inst.affine.y * local.x + inst.affine.w * local.y + inst.translate.y,
    );
    var out: CompositeVarying;
    out.position = to_clip(p * frame.viewport.z);
    out.uv = corner;
    out.index = instance_index;
    return out;
}

@fragment
fn fs_main(in: CompositeVarying) -> @location(0) vec4<f32> {
    let inst = composites[in.index];
    let c = textureSample(tex, tex_sampler, in.uv);
    let out = c * inst.translate.z;
    return out * clip_coverage(inst.aux.x, in.position.xy);
}
"#;

/// Shared bind group layouts and pipeline layout.
pub(crate) struct GpuLayouts {
    pub(crate) frame_layout: BindGroupLayout,
    pub(crate) scene_layout: BindGroupLayout,
    pub(crate) texture_layout: BindGroupLayout,
    pub(crate) pipeline_layout: PipelineLayout,
}

impl GpuLayouts {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let frame_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("rui-render frame bind group layout"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(16),
                },
                count: None,
            }],
        });
        let scene_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("rui-render scene bind group layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let texture_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("rui-render texture bind group layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("rui-render pipeline layout"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&scene_layout),
                Some(&texture_layout),
            ],
            immediate_size: 0,
        });
        Self {
            frame_layout,
            scene_layout,
            texture_layout,
            pipeline_layout,
        }
    }

    /// Creates the frame bind group for the frame uniform buffer.
    pub(crate) fn frame_bind_group(
        &self,
        device: &wgpu::Device,
        frame_buffer: &wgpu::Buffer,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("rui-render frame bind group"),
            layout: &self.frame_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: BindingResource::Buffer(BufferBinding {
                    buffer: frame_buffer,
                    offset: 0,
                    size: NonZeroU64::new(16),
                }),
            }],
        })
    }

    /// Creates a scene bind group for one instance buffer and the shared clip buffer.
    pub(crate) fn scene_bind_group(
        &self,
        device: &wgpu::Device,
        instances: &wgpu::Buffer,
        clips: &wgpu::Buffer,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("rui-render scene bind group"),
            layout: &self.scene_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::Buffer(BufferBinding {
                        buffer: instances,
                        offset: 0,
                        size: None,
                    }),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Buffer(BufferBinding {
                        buffer: clips,
                        offset: 0,
                        size: None,
                    }),
                },
            ],
        })
    }

    /// Creates a texture bind group for a single texture view and sampler.
    pub(crate) fn texture_bind_group(
        &self,
        device: &wgpu::Device,
        view: &TextureView,
        sampler: &wgpu::Sampler,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("rui-render texture bind group"),
            layout: &self.texture_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(sampler),
                },
            ],
        })
    }
}

/// Render pipelines for one target texture format.
pub(crate) struct Pipelines {
    pub(crate) quad: RenderPipeline,
    pub(crate) shadow: RenderPipeline,
    pub(crate) glyph_gray: RenderPipeline,
    pub(crate) glyph_color: RenderPipeline,
    pub(crate) image: RenderPipeline,
    pub(crate) composite: RenderPipeline,
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device, layouts: &GpuLayouts, format: TextureFormat) -> Self {
        let quad = create_pipeline(device, layouts, format, "rui quad", QUAD_WGSL);
        let shadow = create_pipeline(device, layouts, format, "rui shadow", SHADOW_WGSL);
        let glyph_gray =
            create_pipeline(device, layouts, format, "rui glyph gray", GLYPH_GRAY_WGSL);
        let glyph_color =
            create_pipeline(device, layouts, format, "rui glyph color", GLYPH_COLOR_WGSL);
        let image = create_pipeline(device, layouts, format, "rui image", IMAGE_WGSL);
        let composite = create_pipeline(device, layouts, format, "rui composite", COMPOSITE_WGSL);
        Self {
            quad,
            shadow,
            glyph_gray,
            glyph_color,
            image,
            composite,
        }
    }
}

fn create_pipeline(
    device: &wgpu::Device,
    layouts: &GpuLayouts,
    format: TextureFormat,
    label: &str,
    body: &str,
) -> RenderPipeline {
    let source = format!("{COMMON_WGSL}{body}");
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some(label),
        source: ShaderSource::Wgsl(source.into()),
    });
    let blend = BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        },
    };
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layouts.pipeline_layout),
        vertex: VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: PrimitiveState {
            topology: PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: MultisampleState::default(),
        fragment: Some(FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(blend),
                write_mask: ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A GPU buffer that grows by powers of two and is rewritten when used.
#[derive(Default)]
pub(crate) struct PersistentBuffer {
    buffer: Option<wgpu::Buffer>,
    capacity: u64,
    /// Last content written, to upload only what differs from it.
    content: Vec<u8>,
}

/// Returns the range in which `new` differs from `old`, aligned for a buffer
/// write. Bytes past the end of `old` differ.
fn changed_range(old: &[u8], new: &[u8]) -> std::ops::Range<usize> {
    const BLOCK: usize = 256;
    let same = |(old, new): &(&[u8], &[u8])| old == new;
    let start = old
        .chunks(BLOCK)
        .zip(new.chunks(BLOCK))
        .take_while(same)
        .count()
        * BLOCK;
    if start >= new.len() {
        return 0..0;
    }
    if old.len() < new.len() {
        return start..new.len();
    }
    let tail = new[start..]
        .chunks(BLOCK)
        .zip(old[start..].chunks(BLOCK))
        .enumerate()
        .rfind(|(_, (new, old))| old[..new.len()] != **new);
    match tail {
        Some((index, (block, _))) => start..start + index * BLOCK + block.len(),
        None => 0..0,
    }
}

impl PersistentBuffer {
    /// Returns whether the buffer was reallocated.
    pub(crate) fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        staging: &mut UploadStaging,
        label: &str,
        data: &[u8],
    ) -> bool {
        if data.is_empty() {
            return false;
        }
        let needed = (data.len() as u64).next_multiple_of(4);
        let mut recreated = false;
        if self.capacity < needed {
            let capacity = needed.next_power_of_two().max(4096);
            self.buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: capacity,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.capacity = capacity;
            self.content.clear();
            recreated = true;
        }
        let changed = changed_range(&self.content, data);
        if let Some(buffer) = &self.buffer
            && !changed.is_empty()
        {
            staging.write(
                device,
                queue,
                buffer,
                changed.start as u64,
                &data[changed.clone()],
            );
            // Bytes past `data` stay in the buffer, so they stay here too.
            if self.content.len() < data.len() {
                self.content.resize(data.len(), 0);
            }
            self.content[changed.clone()].copy_from_slice(&data[changed]);
        }
        recreated
    }

    pub(crate) fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }
}

// --- Instance structs and encoders -------------------------------------------------

fn push_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_f32x4(out: &mut Vec<u8>, values: [f32; 4]) {
    for value in values {
        push_f32(out, value);
    }
}

fn push_u32x4(out: &mut Vec<u8>, values: [u32; 4]) {
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

/// One rounded clipping shape in logical pixels.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ClipShape {
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
}

/// Clip block referenced by instance clip indices.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClipBlock {
    pub(crate) shapes: Vec<ClipShape>,
}

impl ClipBlock {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let start = out.len();
        let count = self.shapes.len().min(MAX_CLIPS) as u32;
        push_u32x4(out, [count, 0, 0, 0]);
        for index in 0..MAX_CLIPS {
            match self.shapes.get(index) {
                Some(shape) => {
                    push_f32x4(out, shape.rect);
                    push_f32x4(out, shape.radii);
                }
                None => {
                    push_f32x4(out, [0.0; 4]);
                    push_f32x4(out, [0.0; 4]);
                }
            }
        }
        debug_assert_eq!(out.len() - start, CLIP_BLOCK_BYTES);
    }
}

/// Encodes the frame uniform: viewport width/height in physical pixels and scale.
pub(crate) fn encode_frame_uniform(width_px: u32, height_px: u32, scale: f32) -> [u8; 16] {
    let mut out = [0u8; 16];
    let values = [width_px as f32, height_px as f32, scale, 0.0];
    for (index, value) in values.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    out
}

/// Most staging buffers kept at once, counting those the GPU still reads.
const MAX_STAGING_BUFFERS: usize = 6;
/// Smallest staging buffer, so the writes of a usual frame share one.
const MIN_STAGING_BYTES: u64 = 64 * 1024;
/// Largest write that is staged; larger ones go through the queue.
const MAX_STAGING_BYTES: u64 = 8 * 1024 * 1024;
/// Submits after which a staging buffer that was not used is released.
const STAGING_RETAIN_SUBMITS: u64 = 600;

/// A mapped buffer that staged writes are copied from.
struct StagingBuffer {
    buffer: wgpu::Buffer,
    /// Bytes written since the buffer was mapped.
    used: u64,
    last_used: u64,
}

/// A copy from the staging buffer at `source` in [`UploadStaging::open`].
struct StagedCopy {
    source: usize,
    source_offset: u64,
    target: wgpu::Buffer,
    target_offset: u64,
    size: u64,
}

/// Reused upload memory for the instance buffers.
///
/// `Queue::write_buffer` creates a buffer for every call, which costs a
/// kernel call per frame. Writes are copied into buffers that stay mapped
/// instead, and [`UploadStaging::take`] returns the commands that copy them to
/// their targets. A buffer is mapped again once the GPU has read it.
pub(crate) struct UploadStaging {
    free: Vec<StagingBuffer>,
    /// Buffers that hold the writes since the last [`UploadStaging::take`].
    open: Vec<StagingBuffer>,
    copies: Vec<StagedCopy>,
    /// Buffers the GPU reads or that wait to be mapped again.
    in_flight: usize,
    submits: u64,
    returned: Receiver<Option<wgpu::Buffer>>,
    sender: Sender<Option<wgpu::Buffer>>,
    #[cfg(test)]
    pub(crate) created: usize,
    #[cfg(test)]
    pub(crate) queue_writes: usize,
}

impl Default for UploadStaging {
    fn default() -> Self {
        let (sender, returned) = channel();
        Self {
            free: Vec::new(),
            open: Vec::new(),
            copies: Vec::new(),
            in_flight: 0,
            submits: 0,
            returned,
            sender,
            #[cfg(test)]
            created: 0,
            #[cfg(test)]
            queue_writes: 0,
        }
    }
}

impl UploadStaging {
    /// Writes `data` to `target` at `offset` with the next submit.
    pub(crate) fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::Buffer,
        offset: u64,
        data: &[u8],
    ) {
        if self.stage(device, target, offset, data) {
            return;
        }
        // A submit runs queue writes before its commands, so copies staged
        // earlier have to be submitted before this write to stay older.
        if let Some(commands) = self.take(device) {
            queue.submit([commands]);
        }
        #[cfg(test)]
        {
            self.queue_writes += 1;
        }
        queue.write_buffer(target, offset, data);
    }

    /// Copies `data` into a mapped buffer. Returns false when it does not fit.
    fn stage(
        &mut self,
        device: &wgpu::Device,
        target: &wgpu::Buffer,
        offset: u64,
        data: &[u8],
    ) -> bool {
        let size = data.len() as u64;
        if size > MAX_STAGING_BYTES
            || !size.is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
            || !offset.is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
        {
            return false;
        }
        let fits = |staging: &StagingBuffer| staging.buffer.size() - staging.used >= size;
        let source = match self.open.iter().position(fits) {
            Some(index) => index,
            None => {
                self.receive();
                let staging = match self.free.iter().position(fits) {
                    Some(index) => self.free.swap_remove(index),
                    None if self.len() < MAX_STAGING_BUFFERS => {
                        #[cfg(test)]
                        {
                            self.created += 1;
                        }
                        StagingBuffer {
                            buffer: device.create_buffer(&BufferDescriptor {
                                label: Some("rui-render instance staging"),
                                size: size.next_power_of_two().max(MIN_STAGING_BYTES),
                                usage: BufferUsages::MAP_WRITE | BufferUsages::COPY_SRC,
                                mapped_at_creation: true,
                            }),
                            used: 0,
                            last_used: self.submits,
                        }
                    }
                    None => return false,
                };
                self.open.push(staging);
                self.open.len() - 1
            }
        };
        let staging = &mut self.open[source];
        let start = staging.used;
        let Ok(mut mapped) = staging.buffer.get_mapped_range_mut(start..start + size) else {
            return false;
        };
        mapped.slice(..).copy_from_slice(data);
        drop(mapped);
        staging.used = (start + size).next_multiple_of(wgpu::MAP_ALIGNMENT);
        self.copies.push(StagedCopy {
            source,
            source_offset: start,
            target: target.clone(),
            target_offset: offset,
            size,
        });
        true
    }

    /// Returns the commands that perform the staged writes, to be submitted
    /// before the commands that read the targets.
    pub(crate) fn take(&mut self, device: &wgpu::Device) -> Option<wgpu::CommandBuffer> {
        self.submits += 1;
        self.receive();
        let submits = self.submits;
        self.free
            .retain(|staging| submits - staging.last_used <= STAGING_RETAIN_SUBMITS);
        if self.copies.is_empty() {
            return None;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rui-render instance upload"),
        });
        for staging in &self.open {
            staging.buffer.unmap();
        }
        for copy in self.copies.drain(..) {
            encoder.copy_buffer_to_buffer(
                &self.open[copy.source].buffer,
                copy.source_offset,
                &copy.target,
                copy.target_offset,
                copy.size,
            );
        }
        for staging in self.open.drain(..) {
            let sender = self.sender.clone();
            let returned = staging.buffer.clone();
            // The callback runs once the GPU has read the buffer and it is
            // mapped again.
            encoder.map_buffer_on_submit(
                &staging.buffer,
                wgpu::MapMode::Write,
                ..,
                move |result| {
                    // The receiver is gone once the renderer is dropped.
                    let _ = sender.send(result.ok().map(|()| returned));
                },
            );
            self.in_flight += 1;
        }
        Some(encoder.finish())
    }

    /// Releases every buffer that holds no write.
    pub(crate) fn clear(&mut self) {
        self.receive();
        self.free.clear();
    }

    fn receive(&mut self) {
        for buffer in self.returned.try_iter() {
            self.in_flight -= 1;
            if let Some(buffer) = buffer {
                self.free.push(StagingBuffer {
                    buffer,
                    used: 0,
                    last_used: self.submits,
                });
            }
        }
    }

    fn len(&self) -> usize {
        self.free.len() + self.open.len() + self.in_flight
    }
}

/// Remembers what each slot of the frame uniform buffer holds, so a frame
/// writes only the slots whose values changed.
#[derive(Debug, Default)]
pub(crate) struct FrameUniformSlots {
    written: Vec<[u8; 16]>,
}

impl FrameUniformSlots {
    /// Records `value` for `slot` and returns whether the buffer needs it.
    pub(crate) fn store(&mut self, slot: usize, value: [u8; 16]) -> bool {
        match self.written.get_mut(slot) {
            Some(written) if *written == value => false,
            Some(written) => {
                *written = value;
                true
            }
            None => {
                // A skipped slot holds unknown bytes; no encoded value is all ones.
                self.written.resize(slot, [0xff; 16]);
                self.written.push(value);
                true
            }
        }
    }

    /// Forgets every slot, for a buffer that was created anew.
    pub(crate) fn clear(&mut self) {
        self.written.clear();
    }
}

/// Encoded size of one [`QuadInstance`].
pub(crate) const QUAD_INSTANCE_BYTES: usize = 288;
/// Encoded size of one [`ShadowInstance`].
pub(crate) const SHADOW_INSTANCE_BYTES: usize = 96;
/// Encoded size of one [`GlyphInstance`].
pub(crate) const GLYPH_INSTANCE_BYTES: usize = 64;
/// Encoded size of one [`ImageInstance`].
pub(crate) const IMAGE_INSTANCE_BYTES: usize = 80;
/// Encoded size of one [`CompositeInstance`].
pub(crate) const COMPOSITE_INSTANCE_BYTES: usize = 64;

/// Premultiplies straight-alpha RGBA8 pixels in place.
///
/// Image and color glyph textures are uploaded premultiplied so bilinear
/// filtering blends color and coverage together; the shaders sample them
/// directly. The multiplication happens in sRGB space, matching the
/// renderer's blending convention, and rounds like an unorm target write.
pub(crate) fn premultiply_rgba8(data: &mut [u8]) {
    // Going through a copy is faster than in place, which does not vectorize
    // as well.
    let mut block = [0u8; 4096];
    for part in data.chunks_mut(block.len()) {
        let block = &mut block[..part.len()];
        block.copy_from_slice(part);
        premultiply_rgba8_into(block, part);
    }
}

/// Writes the premultiplied pixels of `source` to `target`, which has the same
/// length. See [`premultiply_rgba8`].
pub(crate) fn premultiply_rgba8_into(source: &[u8], target: &mut [u8]) {
    debug_assert_eq!(source.len(), target.len());
    let source = source.as_chunks::<4>().0;
    for (target, pixel) in target.as_chunks_mut::<4>().0.iter_mut().zip(source) {
        // Without branches and 32-bit math the compiler vectorizes the loop.
        // `(n + 1 + (n >> 8)) >> 8` is exactly `n / 255` for every `u16` that
        // occurs here.
        let [red, green, blue, alpha] = *pixel;
        let scale = |value: u8| {
            let n = u16::from(value) * u16::from(alpha) + 127;
            ((n + 1 + (n >> 8)) >> 8) as u8
        };
        *target = [scale(red), scale(green), scale(blue), alpha];
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct QuadInstance {
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    pub(crate) border: [f32; 4],
    pub(crate) border_color: [f32; 4],
    pub(crate) fill_color: [f32; 4],
    pub(crate) grad: [f32; 4],
    pub(crate) grad_meta: [f32; 4],
    pub(crate) stop_offsets: [f32; MAX_STOPS],
    pub(crate) stop_colors: [[f32; 4]; MAX_STOPS],
    pub(crate) clip_index: u32,
}

impl QuadInstance {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let start = out.len();
        push_f32x4(out, self.rect);
        push_f32x4(out, self.radii);
        push_f32x4(out, self.border);
        push_f32x4(out, self.border_color);
        push_f32x4(out, self.fill_color);
        push_f32x4(out, self.grad);
        push_f32x4(out, self.grad_meta);
        for offset in self.stop_offsets {
            push_f32(out, offset);
        }
        for color in self.stop_colors {
            push_f32x4(out, color);
        }
        push_u32x4(out, [self.clip_index, 0, 0, 0]);
        debug_assert_eq!(out.len() - start, QUAD_INSTANCE_BYTES);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShadowInstance {
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    pub(crate) bounds: [f32; 4],
    pub(crate) offset_blur_spread: [f32; 4],
    pub(crate) color: [f32; 4],
    pub(crate) inset: bool,
    pub(crate) clip_index: u32,
}

impl ShadowInstance {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let start = out.len();
        push_f32x4(out, self.rect);
        push_f32x4(out, self.radii);
        push_f32x4(out, self.bounds);
        push_f32x4(out, self.offset_blur_spread);
        push_f32x4(out, self.color);
        push_u32x4(out, [u32::from(self.inset), self.clip_index, 0, 0]);
        debug_assert_eq!(out.len() - start, SHADOW_INSTANCE_BYTES);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GlyphInstance {
    pub(crate) rect: [f32; 4],
    pub(crate) uv: [f32; 4],
    pub(crate) color: [f32; 4],
    pub(crate) clip_index: u32,
}

impl GlyphInstance {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let start = out.len();
        push_f32x4(out, self.rect);
        push_f32x4(out, self.uv);
        push_f32x4(out, self.color);
        push_u32x4(out, [self.clip_index, 0, 0, 0]);
        debug_assert_eq!(out.len() - start, GLYPH_INSTANCE_BYTES);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ImageInstance {
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    pub(crate) image_size: [f32; 4],
    pub(crate) fit_code: f32,
    /// Opacity multiplier applied to the sampled premultiplied texel.
    pub(crate) opacity: f32,
    pub(crate) clip_index: u32,
}

impl ImageInstance {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let start = out.len();
        push_f32x4(out, self.rect);
        push_f32x4(out, self.radii);
        push_f32x4(out, self.image_size);
        push_f32x4(out, [self.fit_code, self.opacity, 0.0, 0.0]);
        push_u32x4(out, [self.clip_index, 0, 0, 0]);
        debug_assert_eq!(out.len() - start, IMAGE_INSTANCE_BYTES);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CompositeInstance {
    pub(crate) affine: [f32; 4],
    pub(crate) translate: [f32; 4],
    pub(crate) size: [f32; 4],
    pub(crate) clip_index: u32,
}

impl CompositeInstance {
    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let start = out.len();
        push_f32x4(out, self.affine);
        push_f32x4(out, self.translate);
        push_f32x4(out, self.size);
        push_u32x4(out, [self.clip_index, 0, 0, 0]);
        debug_assert_eq!(out.len() - start, COMPOSITE_INSTANCE_BYTES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_uniform_slot_is_written_only_when_its_value_changed() {
        let small = encode_frame_uniform(320, 200, 1.0);
        let large = encode_frame_uniform(640, 400, 2.0);
        let mut slots = FrameUniformSlots::default();

        assert!(slots.store(0, small));
        assert!(!slots.store(0, small));
        assert!(slots.store(0, large));
        assert!(!slots.store(0, large));

        // A slot behind an unwritten one is new, and so is the one it skipped.
        assert!(slots.store(2, small));
        assert!(slots.store(1, small));
        assert!(!slots.store(2, small));

        slots.clear();
        assert!(slots.store(0, large));
        assert!(slots.store(2, small));
    }

    #[test]
    fn only_the_changed_part_of_a_buffer_is_written() {
        let old = vec![1_u8; 1000];
        assert_eq!(changed_range(&old, &old), 0..0);
        assert_eq!(changed_range(&old, &old[..600]), 0..0);
        assert_eq!(changed_range(&[], &old), 0..1000);

        let mut new = old.clone();
        new[300] = 2;
        assert_eq!(changed_range(&old, &new), 256..512);
        new[999] = 2;
        assert_eq!(changed_range(&old, &new), 256..1000);

        let mut longer = old.clone();
        longer.extend([1; 24]);
        assert_eq!(changed_range(&old, &longer), 768..1024);
    }

    #[test]
    fn instance_encoders_match_declared_sizes() {
        let quad = QuadInstance {
            rect: [1.0; 4],
            radii: [0.0; 4],
            border: [0.0; 4],
            border_color: [0.0; 4],
            fill_color: [1.0; 4],
            grad: [0.0; 4],
            grad_meta: [0.0; 4],
            stop_offsets: [0.0; MAX_STOPS],
            stop_colors: [[0.0; 4]; MAX_STOPS],
            clip_index: 0,
        };
        let mut bytes = Vec::new();
        quad.encode(&mut bytes);
        assert_eq!(bytes.len(), QUAD_INSTANCE_BYTES);

        let mut bytes = Vec::new();
        ShadowInstance {
            rect: [0.0; 4],
            radii: [0.0; 4],
            bounds: [0.0; 4],
            offset_blur_spread: [0.0; 4],
            color: [0.0; 4],
            inset: false,
            clip_index: 0,
        }
        .encode(&mut bytes);
        assert_eq!(bytes.len(), SHADOW_INSTANCE_BYTES);

        let mut bytes = Vec::new();
        GlyphInstance {
            rect: [0.0; 4],
            uv: [0.0; 4],
            color: [0.0; 4],
            clip_index: 0,
        }
        .encode(&mut bytes);
        assert_eq!(bytes.len(), GLYPH_INSTANCE_BYTES);

        let mut bytes = Vec::new();
        ImageInstance {
            rect: [0.0; 4],
            radii: [0.0; 4],
            image_size: [0.0; 4],
            fit_code: 0.0,
            opacity: 1.0,
            clip_index: 0,
        }
        .encode(&mut bytes);
        assert_eq!(bytes.len(), IMAGE_INSTANCE_BYTES);

        let mut bytes = Vec::new();
        CompositeInstance {
            affine: [0.0; 4],
            translate: [0.0; 4],
            size: [0.0; 4],
            clip_index: 0,
        }
        .encode(&mut bytes);
        assert_eq!(bytes.len(), COMPOSITE_INSTANCE_BYTES);
    }

    #[test]
    fn clip_block_is_fixed_size_and_pads_missing_shapes() {
        let block = ClipBlock {
            shapes: vec![ClipShape {
                rect: [0.0, 0.0, 10.0, 10.0],
                radii: [2.0; 4],
            }],
        };
        let mut bytes = Vec::new();
        block.encode(&mut bytes);
        assert_eq!(bytes.len(), CLIP_BLOCK_BYTES);
        assert_eq!(
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            1
        );
        let block = ClipBlock::default();
        let mut bytes = Vec::new();
        block.encode(&mut bytes);
        assert_eq!(bytes.len(), CLIP_BLOCK_BYTES);
        assert_eq!(bytes[0], 0);
    }

    #[test]
    fn frame_uniform_encodes_viewport_and_scale() {
        let bytes = encode_frame_uniform(640, 480, 2.0);
        let value =
            |offset: usize| f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        assert_eq!(value(0), 640.0);
        assert_eq!(value(4), 480.0);
        assert_eq!(value(8), 2.0);
    }

    #[test]
    fn premultiply_scales_color_by_alpha() {
        let mut data = vec![
            255, 255, 255, 255, // opaque stays exact
            255, 255, 255, 128, // half-transparent white
            200, 100, 50, 128, // half-transparent color
            12, 34, 56, 0, // fully transparent
        ];
        premultiply_rgba8(&mut data);
        assert_eq!(&data[0..4], &[255, 255, 255, 255]);
        assert_eq!(&data[4..8], &[128, 128, 128, 128]);
        assert_eq!(&data[8..12], &[100, 50, 25, 128]);
        assert_eq!(&data[12..16], &[0, 0, 0, 0]);
    }

    #[test]
    fn premultiply_rounds_exactly_for_every_color_and_alpha() {
        for alpha in 0..=255u8 {
            let mut data: Vec<u8> = (0..=255u8)
                .flat_map(|value| [value, 255 - value, value, alpha])
                .collect();
            premultiply_rgba8(&mut data);
            let exact = |value: u8| ((u32::from(value) * u32::from(alpha) + 127) / 255) as u8;
            for (value, pixel) in (0..=255u8).zip(data.as_chunks::<4>().0) {
                let expected = [exact(value), exact(255 - value), exact(value), alpha];
                assert_eq!(*pixel, expected, "value {value}, alpha {alpha}");
            }
        }
    }

    #[test]
    fn image_and_color_glyph_shaders_sample_premultiplied_textures() {
        // The shaders must not multiply by alpha again: textures are uploaded
        // premultiplied, and a second multiplication would darken translucent
        // pixels. The image shader scales by the instance opacity instead.
        assert!(!IMAGE_WGSL.contains("c.rgb * c.a"));
        assert!(!GLYPH_COLOR_WGSL.contains("c.rgb * c.a"));
        assert!(IMAGE_WGSL.contains("inst.extra.y"));
    }
}
