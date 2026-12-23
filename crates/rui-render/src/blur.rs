//! GPU multi-stage blur for `blur-*` and `backdrop-blur-*`.
//!
//! The blur runs as a downsample-blur-upsample chain on the GPU. The source
//! region (the element rect plus a radius-dependent margin, clamped to the
//! target) is copied into a pooled texture, halved per stage with bilinear
//! blits, blurred at the lowest resolution with a separable Gaussian, and
//! bilinearly upsampled back. `backdrop-blur-*` composites the result back
//! into the current pass masked by the element's rounded corners;
//! `blur-*` blurs the element's own offscreen layer and composites it through
//! the normal composite run so the blur can bleed past the element bounds.
//!
//! The radius is the CSS standard deviation in logical pixels multiplied by
//! the scale factor. All chain textures come from the shared offscreen pool,
//! so they are reused across frames; scenes without blur items acquire no
//! blur textures and record no extra passes.

use std::cell::Cell;
use std::collections::HashMap;

use wgpu::{
    BindGroup, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType,
    BlendComponent, BlendFactor, BlendOperation, BlendState, BufferBindingType, CommandEncoder,
    Device, FragmentState, PipelineCompilationOptions, PipelineLayout, PipelineLayoutDescriptor,
    RenderPipeline, RenderPipelineDescriptor, ShaderModule, ShaderModuleDescriptor, ShaderSource,
    ShaderStages, TextureFormat, TextureView, VertexState,
};

use crate::context::OFFSCREEN_FORMAT;
use crate::layers::{OffscreenPool, rounded_offscreen_size};
use crate::pipelines::GpuLayouts;

/// Maximum number of downsample stages in the blur chain.
pub const MAX_BLUR_STAGES: u32 = 4;

/// Maximum Gaussian taps on each side of a blur pass.
const MAX_TAPS: i32 = 16;

/// Bytes of one blur uniform slot.
pub(crate) const BLUR_UNIFORM_BYTES: u64 = 112;

/// Computes the number of downsample stages for a blur sigma in pixels.
///
/// A sigma below 2 pixels needs no downsampling; each doubling of the sigma
/// adds one stage, up to [`MAX_BLUR_STAGES`].
///
/// # Example
///
/// ```rust
/// use rui_render::blur::stages_for_radius;
///
/// assert_eq!(stages_for_radius(0.0), 0);
/// assert_eq!(stages_for_radius(1.0), 0);
/// assert_eq!(stages_for_radius(4.0), 1);
/// assert_eq!(stages_for_radius(16.0), 3);
/// assert_eq!(stages_for_radius(1000.0), rui_render::blur::MAX_BLUR_STAGES);
/// ```
pub fn stages_for_radius(radius_px: f32) -> u32 {
    if !radius_px.is_finite() || radius_px < 2.0 {
        return 0;
    }
    let stages = (radius_px.log2().floor() as u32).saturating_sub(1);
    stages.min(MAX_BLUR_STAGES)
}

/// Returns the blur margin in physical pixels for a sigma.
///
/// The margin extends the copied region past the element bounds so edge
/// pixels blur with real content instead of clamped edges.
pub(crate) fn blur_margin_px(sigma_px: f32) -> f32 {
    (sigma_px * 3.0).ceil().max(1.0)
}

/// Number of Gaussian taps on each side for a sigma.
pub(crate) fn taps_for_sigma(sigma: f32) -> i32 {
    ((3.0 * sigma).ceil() as i32).clamp(1, MAX_TAPS)
}

/// UV rect of a logical image of `width` x `height` inside its aligned pool
/// texture. Pool textures are rounded up, so sampling must stay within the
/// logical area.
pub(crate) fn level_uv(width: u32, height: u32) -> [f32; 4] {
    let scale = uv_scale(width, height);
    [0.0, 0.0, scale[0], scale[1]]
}

/// Ratio of logical size to aligned pool texture size.
fn uv_scale(width: u32, height: u32) -> [f32; 2] {
    let (alloc_w, alloc_h) = rounded_offscreen_size(width, height);
    [
        width as f32 / alloc_w as f32,
        height as f32 / alloc_h as f32,
    ]
}

/// UV bounds half a texel inside the logical region of a pooled texture of
/// `width` x `height` logical pixels, as `[low_x, low_y, high_x, high_y]`.
///
/// Pool textures are rounded up to the pool alignment and only the logical
/// region is written, so every sampling pass clamps its UVs to these bounds:
/// bilinear filtering then never blends with the unwritten padding, which
/// would darken edges and leak pixels of previous frames.
pub(crate) fn texel_clamp_uv(width: u32, height: u32) -> [f32; 4] {
    let (alloc_w, alloc_h) = rounded_offscreen_size(width, height);
    [
        0.5 / alloc_w as f32,
        0.5 / alloc_h as f32,
        (width as f32 - 0.5) / alloc_w as f32,
        (height as f32 - 0.5) / alloc_h as f32,
    ]
}

/// Aligned pool texture size as floats, for vertex NDC mapping.
fn aligned_size(width: u32, height: u32) -> [f32; 2] {
    let (alloc_w, alloc_h) = rounded_offscreen_size(width, height);
    [alloc_w as f32, alloc_h as f32]
}

/// One pass of a resolved blur chain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BlurPass {
    /// Whether this pass is a Gaussian blur (otherwise a bilinear blit).
    pub(crate) gaussian: bool,
    /// Pool slot of the source texture.
    pub(crate) src_slot: usize,
    /// Pool slot of the destination texture.
    pub(crate) dst_slot: usize,
    /// Uniform slot of this pass.
    pub(crate) uniform_slot: u32,
}

/// The masked composite that draws a blur result back into the current pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BlurComposite {
    /// Uniform slot of the composite draw.
    pub(crate) uniform_slot: u32,
    /// Scissor for the composite draw.
    pub(crate) scissor: [u32; 4],
}

/// A fully planned blur operation attached to a pass.
#[derive(Clone, Debug)]
pub(crate) struct BlurCommand {
    /// Region of the current pass texture to copy into `copy_target_slot`
    /// before the chain runs (backdrop blur). `None` for own-layer blurs.
    pub(crate) copy: Option<([u32; 4], usize)>,
    /// Resolved chain passes in recording order.
    pub(crate) passes: Vec<BlurPass>,
    /// Pool slot holding the chain result.
    pub(crate) result_slot: usize,
    /// Composite back into the current pass (backdrop blur only).
    pub(crate) composite: Option<BlurComposite>,
}

/// Uniform data of one blur pass, encoded little-endian into 112 bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BlurUniform {
    pub(crate) src_rect: [f32; 4],
    pub(crate) dst_rect: [f32; 4],
    pub(crate) viewport: [f32; 4],
    pub(crate) dir: [f32; 4],
    pub(crate) mask_rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    /// UV clamp bounds half a texel inside the logical region of the sampled
    /// pool texture, as `[low_x, low_y, high_x, high_y]`.
    pub(crate) texel_clamp: [f32; 4],
}

impl BlurUniform {
    /// Encodes the uniform as little-endian bytes.
    pub(crate) fn encode(&self, out: &mut [u8]) {
        debug_assert!(out.len() >= BLUR_UNIFORM_BYTES as usize);
        let mut offset = 0;
        for value in self
            .src_rect
            .iter()
            .chain(self.dst_rect.iter())
            .chain(self.viewport.iter())
            .chain(self.dir.iter())
            .chain(self.mask_rect.iter())
            .chain(self.radii.iter())
            .chain(self.texel_clamp.iter())
        {
            out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            offset += 4;
        }
    }
}

/// Uniform of a blit pass (downsample or upsample).
fn blit_uniform(src: (u32, u32), dst_rect: [f32; 4], pass_size: [f32; 2]) -> BlurUniform {
    BlurUniform {
        src_rect: level_uv(src.0, src.1),
        dst_rect,
        viewport: [pass_size[0], pass_size[1], 0.0, 0.0],
        dir: [0.0; 4],
        mask_rect: [0.0; 4],
        radii: [0.0; 4],
        texel_clamp: texel_clamp_uv(src.0, src.1),
    }
}

/// Uniform of a Gaussian pass.
///
/// `size` is the logical size of both the source and the destination; pool
/// textures are aligned larger, so the uniform maps logical UVs onto the
/// source texture and uses the aligned size for the vertex NDC mapping.
fn gaussian_uniform(horizontal: bool, sigma: f32, taps: i32, size: (u32, u32)) -> BlurUniform {
    let src_size = [size.0 as f32, size.1 as f32];
    let src_uv_scale = uv_scale(size.0, size.1);
    let dst_aligned = aligned_size(size.0, size.1);
    BlurUniform {
        src_rect: [0.0; 4],
        dst_rect: [0.0, 0.0, src_size[0], src_size[1]],
        viewport: [dst_aligned[0], dst_aligned[1], sigma, taps as f32],
        dir: [
            if horizontal { 1.0 } else { 0.0 },
            if horizontal { 0.0 } else { 1.0 },
            src_size[0],
            src_size[1],
        ],
        mask_rect: [src_uv_scale[0], src_uv_scale[1], src_size[0], src_size[1]],
        radii: [0.0; 4],
        texel_clamp: texel_clamp_uv(size.0, size.1),
    }
}

/// Uniform of the masked composite back into the current pass.
pub(crate) fn composite_uniform(
    uv: [f32; 4],
    dst: [f32; 4],
    pass_size: [f32; 2],
    mask: [f32; 4],
    radii_px: [f32; 4],
    texel_clamp: [f32; 4],
) -> BlurUniform {
    BlurUniform {
        src_rect: uv,
        dst_rect: dst,
        viewport: [pass_size[0], pass_size[1], 0.0, 0.0],
        dir: [1.0, 0.0, 0.0, 0.0],
        mask_rect: mask,
        radii: radii_px,
        texel_clamp,
    }
}

/// Appends one uniform slot and returns its index.
pub(crate) fn push_uniform(
    uniforms: &mut Vec<u8>,
    stride: u64,
    next_slot: &mut u32,
    uniform: &BlurUniform,
) -> u32 {
    let slot = *next_slot;
    *next_slot += 1;
    let offset = slot as usize * stride as usize;
    let end = offset + BLUR_UNIFORM_BYTES as usize;
    if uniforms.len() < end {
        uniforms.resize(end, 0);
    }
    uniform.encode(&mut uniforms[offset..end]);
    slot
}

/// WGSL for the blur chain: blit, Gaussian, and masked composite entry points.
const BLUR_WGSL: &str = r#"
struct BlurUniforms {
    src_rect: vec4<f32>,
    dst_rect: vec4<f32>,
    viewport: vec4<f32>,
    dir: vec4<f32>,
    mask_rect: vec4<f32>,
    radii: vec4<f32>,
    texel_clamp: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: BlurUniforms;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var tex_sampler: sampler;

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

struct BlitVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) vertex_index: u32) -> BlitVarying {
    let corner = quad_corner(vertex_index);
    let p = u.dst_rect.xy + corner * u.dst_rect.zw;
    var out: BlitVarying;
    out.position = vec4<f32>(
        p.x / u.viewport.x * 2.0 - 1.0,
        1.0 - p.y / u.viewport.y * 2.0,
        0.0,
        1.0,
    );
    out.uv = u.src_rect.xy + corner * (u.src_rect.zw - u.src_rect.xy);
    return out;
}

@fragment
fn fs_blit(in: BlitVarying) -> @location(0) vec4<f32> {
    let uv = clamp(in.uv, u.texel_clamp.xy, u.texel_clamp.zw);
    return textureSample(tex, tex_sampler, uv);
}

@fragment
fn fs_gaussian(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let src_size = u.dir.zw;
    let uv_scale = u.mask_rect.xy;
    let dst_size = u.mask_rect.zw;
    let center = position.xy / dst_size * src_size;
    let sigma = max(u.viewport.z, 0.001);
    let taps = i32(u.viewport.w);
    var sum = vec4<f32>(0.0);
    var weight_sum = 0.0;
    for (var i = -taps; i <= taps; i = i + 1) {
        let fi = f32(i);
        let weight = exp(-0.5 * fi * fi / (sigma * sigma));
        let offset = u.dir.xy * fi;
        let uv = clamp(
            (center + offset) / src_size * uv_scale,
            u.texel_clamp.xy,
            u.texel_clamp.zw,
        );
        sum = sum + textureSampleLevel(tex, tex_sampler, uv, 0.0) * weight;
        weight_sum = weight_sum + weight;
    }
    return sum / weight_sum;
}

@fragment
fn fs_composite(in: BlitVarying) -> @location(0) vec4<f32> {
    let uv = clamp(in.uv, u.texel_clamp.xy, u.texel_clamp.zw);
    let color = textureSample(tex, tex_sampler, uv);
    let center = u.mask_rect.xy + u.mask_rect.zw * 0.5;
    let half = u.mask_rect.zw * 0.5;
    let d = sdf_rounded_box(in.position.xy, center, half, u.radii);
    let coverage = clamp(0.5 - d, 0.0, 1.0) * u.dir.x;
    return color * coverage;
}

/// Erases the sharp backdrop inside the mask: outputs zero color with the
/// coverage as alpha, blended with (Zero, OneMinusSrcAlpha) so the target is
/// scaled by (1 - coverage) per channel.
@fragment
fn fs_erase(in: BlitVarying) -> @location(0) vec4<f32> {
    let center = u.mask_rect.xy + u.mask_rect.zw * 0.5;
    let half = u.mask_rect.zw * 0.5;
    let d = sdf_rounded_box(in.position.xy, center, half, u.radii);
    let coverage = clamp(0.5 - d, 0.0, 1.0) * u.dir.x;
    return vec4<f32>(0.0, 0.0, 0.0, coverage);
}
"#;

/// Pipelines for the blur chain.
/// The two pipelines that composite a blur result back into a pass.
pub(crate) struct BlurCompositePipelines {
    /// Scales the target by (1 - coverage) inside the mask.
    erase: RenderPipeline,
    /// Adds the blurred image scaled by coverage.
    composite: RenderPipeline,
}

pub(crate) struct BlurPipelines {
    uniform_layout: BindGroupLayout,
    pipeline_layout: PipelineLayout,
    module: ShaderModule,
    blit: RenderPipeline,
    gaussian: RenderPipeline,
    composite: HashMap<TextureFormat, BlurCompositePipelines>,
}

impl BlurPipelines {
    /// Creates the blur pipelines. Blit and Gaussian always render into pool
    /// textures (`OFFSCREEN_FORMAT`); the composite is created per target
    /// format on demand.
    pub(crate) fn new(device: &Device, layouts: &GpuLayouts) -> Self {
        let uniform_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("rui-render blur uniform layout"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("rui-render blur pipeline layout"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&layouts.texture_layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("rui-render blur shader"),
            source: ShaderSource::Wgsl(BLUR_WGSL.into()),
        });
        let blit = create_blur_pipeline(
            device,
            &pipeline_layout,
            &module,
            OFFSCREEN_FORMAT,
            "rui blur blit",
            "fs_blit",
            None,
        );
        let gaussian = create_blur_pipeline(
            device,
            &pipeline_layout,
            &module,
            OFFSCREEN_FORMAT,
            "rui blur gaussian",
            "fs_gaussian",
            None,
        );
        Self {
            uniform_layout,
            pipeline_layout,
            module,
            blit,
            gaussian,
            composite: HashMap::new(),
        }
    }

    /// Creates the composite pipelines for a target format once.
    ///
    /// The backdrop inside the mask is replaced by the blurred image, not
    /// blended over it, so semi-transparent backdrops keep their alpha. One
    /// blend pass cannot express that per-channel lerp, so it takes two
    /// passes: erase scales the target by (1 - coverage), composite adds the
    /// blurred image scaled by coverage.
    pub(crate) fn ensure_composite(&mut self, device: &Device, format: TextureFormat) {
        if self.composite.contains_key(&format) {
            return;
        }
        let erase_blend = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
        };
        let add_blend = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        let erase = create_blur_pipeline(
            device,
            &self.pipeline_layout,
            &self.module,
            format,
            "rui blur erase",
            "fs_erase",
            Some(erase_blend),
        );
        let composite = create_blur_pipeline(
            device,
            &self.pipeline_layout,
            &self.module,
            format,
            "rui blur composite",
            "fs_composite",
            Some(add_blend),
        );
        self.composite
            .insert(format, BlurCompositePipelines { erase, composite });
    }

    /// Returns the composite pipelines for a target format.
    pub(crate) fn composite(&self, format: TextureFormat) -> Option<&BlurCompositePipelines> {
        self.composite.get(&format)
    }

    /// Returns the bind group layout of the blur uniform buffer.
    pub(crate) fn uniform_layout(&self) -> &BindGroupLayout {
        &self.uniform_layout
    }
}

fn create_blur_pipeline(
    device: &Device,
    layout: &PipelineLayout,
    module: &ShaderModule,
    format: TextureFormat,
    label: &str,
    fragment_entry: &str,
    blend: Option<BlendState>,
) -> RenderPipeline {
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: VertexState {
            module,
            entry_point: Some("vs_blit"),
            compilation_options: PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(FragmentState {
            module,
            entry_point: Some(fragment_entry),
            compilation_options: PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Plans a blur chain reading `source_slot` (own-layer blur) or a freshly
/// acquired start slot (backdrop blur, `source_slot` = `None`).
///
/// Acquires the chain textures from `pool`, appends one uniform per pass to
/// `uniforms`, and returns the passes plus the result slot. The logical size
/// of the source is `width` x `height` pixels; pool textures may be larger
/// (aligned), which the uniforms account for by using logical sizes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_chain(
    pool: &mut OffscreenPool,
    device: &Device,
    layouts: &GpuLayouts,
    sampler: &wgpu::Sampler,
    uniforms: &mut Vec<u8>,
    uniform_stride: u64,
    next_uniform_slot: &mut u32,
    source_slot: Option<usize>,
    width: u32,
    height: u32,
    sigma_px: f32,
) -> (Vec<BlurPass>, usize, Option<usize>) {
    let mut stages = stages_for_radius(sigma_px) as usize;
    // Keep both bottom dimensions at least one pixel.
    while stages > 0 && ((width >> stages) == 0 || (height >> stages) == 0) {
        stages -= 1;
    }
    let mut sizes: Vec<(u32, u32)> = vec![(width.max(1), height.max(1))];
    for _ in 0..stages {
        let (w, h) = sizes.last().copied().unwrap_or((1, 1));
        sizes.push((w.div_ceil(2).max(1), h.div_ceil(2).max(1)));
    }
    // The first level is the source itself for own-layer blurs; backdrop
    // blurs copy into a fresh slot returned as the copy target.
    let mut slots: Vec<usize> = Vec::with_capacity(sizes.len() + 1);
    let mut copy_target = None;
    match source_slot {
        Some(slot) => slots.push(slot),
        None => {
            let (w, h) = sizes[0];
            let slot = pool.acquire(device, layouts, sampler, w, h);
            slots.push(slot);
            copy_target = Some(slot);
        }
    }
    for (w, h) in sizes.iter().skip(1) {
        slots.push(pool.acquire(device, layouts, sampler, *w, *h));
    }

    let mut passes: Vec<BlurPass> = Vec::new();

    if stages == 0 {
        let (w, h) = sizes[0];
        let taps = taps_for_sigma(sigma_px);
        let scratch = pool.acquire(device, layouts, sampler, w, h);
        let uniform_slot = push_uniform(
            uniforms,
            uniform_stride,
            next_uniform_slot,
            &gaussian_uniform(true, sigma_px, taps, (w, h)),
        );
        passes.push(BlurPass {
            gaussian: true,
            src_slot: slots[0],
            dst_slot: scratch,
            uniform_slot,
        });
        let uniform_slot = push_uniform(
            uniforms,
            uniform_stride,
            next_uniform_slot,
            &gaussian_uniform(false, sigma_px, taps, (w, h)),
        );
        passes.push(BlurPass {
            gaussian: true,
            src_slot: scratch,
            dst_slot: slots[0],
            uniform_slot,
        });
        return (passes, slots[0], copy_target);
    }

    // Downsample chain.
    for level in 0..stages {
        let (dst_w, dst_h) = sizes[level + 1];
        let dst_size = [dst_w as f32, dst_h as f32];
        let (src_w, src_h) = sizes[level];
        let uniform_slot = push_uniform(
            uniforms,
            uniform_stride,
            next_uniform_slot,
            &blit_uniform(
                (src_w, src_h),
                [0.0, 0.0, dst_size[0], dst_size[1]],
                aligned_size(dst_w, dst_h),
            ),
        );
        passes.push(BlurPass {
            gaussian: false,
            src_slot: slots[level],
            dst_slot: slots[level + 1],
            uniform_slot,
        });
    }
    // Gaussian at the lowest resolution.
    let (bottom_w, bottom_h) = sizes[stages];
    let bottom_sigma = (sigma_px / (1u32 << stages as u32) as f32).max(0.5);
    let taps = taps_for_sigma(bottom_sigma);
    let scratch = pool.acquire(device, layouts, sampler, bottom_w, bottom_h);
    let uniform_slot = push_uniform(
        uniforms,
        uniform_stride,
        next_uniform_slot,
        &gaussian_uniform(true, bottom_sigma, taps, (bottom_w, bottom_h)),
    );
    passes.push(BlurPass {
        gaussian: true,
        src_slot: slots[stages],
        dst_slot: scratch,
        uniform_slot,
    });
    let uniform_slot = push_uniform(
        uniforms,
        uniform_stride,
        next_uniform_slot,
        &gaussian_uniform(false, bottom_sigma, taps, (bottom_w, bottom_h)),
    );
    passes.push(BlurPass {
        gaussian: true,
        src_slot: scratch,
        dst_slot: slots[stages],
        uniform_slot,
    });
    // Upsample chain, replacing each upper level with the blurred lower one.
    for level in (0..stages).rev() {
        let (dst_w, dst_h) = sizes[level];
        let dst_size = [dst_w as f32, dst_h as f32];
        let (src_w, src_h) = sizes[level + 1];
        let uniform_slot = push_uniform(
            uniforms,
            uniform_stride,
            next_uniform_slot,
            &blit_uniform(
                (src_w, src_h),
                [0.0, 0.0, dst_size[0], dst_size[1]],
                aligned_size(dst_w, dst_h),
            ),
        );
        passes.push(BlurPass {
            gaussian: false,
            src_slot: slots[level + 1],
            dst_slot: slots[level],
            uniform_slot,
        });
    }
    (passes, slots[0], copy_target)
}

/// Records a planned blur command into `encoder`.
///
/// For backdrop blurs (`copy` set), the region is first copied from
/// `pass_texture` into the copy target slot. The chain passes render into
/// pool textures. When a composite is planned, it draws the result back into
/// `pass_view` with `LoadOp::Load`, preserving everything drawn before.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_blur_command(
    encoder: &mut CommandEncoder,
    cmd: &BlurCommand,
    pass_texture: &wgpu::Texture,
    pass_view: &TextureView,
    pass_format: TextureFormat,
    pool: &OffscreenPool,
    pipelines: &BlurPipelines,
    uniform_bind_group: &BindGroup,
    uniform_stride: u64,
    pass_count: &Cell<u32>,
) {
    if let Some((region, target_slot)) = cmd.copy {
        let Some(target) = pool.get(target_slot) else {
            return;
        };
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: pass_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: region[0],
                    y: region[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: region[2],
                height: region[3],
                depth_or_array_layers: 1,
            },
        );
    }
    for pass in &cmd.passes {
        let (Some(src), Some(dst)) = (pool.get(pass.src_slot), pool.get(pass.dst_slot)) else {
            continue;
        };
        let pipeline = if pass.gaussian {
            &pipelines.gaussian
        } else {
            &pipelines.blit
        };
        pass_count.set(pass_count.get() + 1);
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rui-render blur chain"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &dst.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(
            0,
            uniform_bind_group,
            &[pass.uniform_slot * uniform_stride as u32],
        );
        render_pass.set_bind_group(1, &src.bind_group, &[]);
        render_pass.draw(0..6, 0..1);
    }
    let Some(composite) = cmd.composite else {
        return;
    };
    let Some(result) = pool.get(cmd.result_slot) else {
        return;
    };
    let Some(pipelines) = pipelines.composite(pass_format) else {
        return;
    };
    // Replace the backdrop inside the mask with the blurred image:
    // dst = dst * (1 - coverage) + blurred * coverage, per channel.
    for (label, pipeline) in [
        ("rui-render blur erase", &pipelines.erase),
        ("rui-render blur composite", &pipelines.composite),
    ] {
        pass_count.set(pass_count.get() + 1);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: pass_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(
            0,
            uniform_bind_group,
            &[composite.uniform_slot * uniform_stride as u32],
        );
        pass.set_bind_group(1, &result.bind_group, &[]);
        pass.set_scissor_rect(
            composite.scissor[0],
            composite.scissor[1],
            composite.scissor[2],
            composite.scissor[3],
        );
        pass.draw(0..6, 0..1);
    }
}
