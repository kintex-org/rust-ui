//! Layer planning: clipping, draw-run batching, and offscreen layer textures.
//!
//! # When an offscreen layer is allocated
//!
//! Rectangular clips are intersected into a scissor rectangle and rounded clips
//! are evaluated analytically in every fragment shader, so neither allocates a
//! texture unless more than eight rounded clips accumulate on one draw; those
//! are resolved through a chain of offscreen composites. A group layer with
//! opacity below one, a non-translation transform, or overflowing rounded clips
//! draws its items into a cleared Unorm texture cropped to the visible content
//! bounds and composites the result once into the parent pass. Pure translations
//! at opacity one are drawn directly in the parent pass.
//!
//! Blur items attach blur commands to the pass that contains them; the GPU
//! blur chain in [`crate::blur`] executes them while recording.

use rui_core::geom::Corners;
use wgpu::{
    BindGroup, Extent3d, TextureDescriptor, TextureDimension, TextureUsages, TextureView,
    TextureViewDescriptor,
};

use crate::blur::BlurCommand;
use crate::context::OFFSCREEN_FORMAT;
use crate::pipelines::{ClipBlock, GpuLayouts, MAX_CLIPS};

/// Primitive kind, selecting the pipeline and the persistent instance buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Quad,
    Shadow,
    GlyphGray,
    GlyphColor,
    Image,
    Composite,
}

/// Which texture bind group a draw run needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextureRef {
    GrayAtlas(u32),
    ColorAtlas(u32),
    Image(usize),
    Composite(usize),
    Surface(usize),
}

/// A contiguous range of instances of one kind drawn in one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) kind: Kind,
    pub(crate) start: u32,
    pub(crate) count: u32,
    pub(crate) texture: Option<TextureRef>,
    pub(crate) scissor: [u32; 4],
}

/// A blur command attached to a pass after `at` runs, optionally followed by
/// offscreen passes that must be recorded before the pass continues.
///
/// A layer with a backdrop blur renders offscreen but samples what lies
/// behind it in the enclosing pass. The copy out of the enclosing pass and
/// the layer's own content pass therefore interleave with the enclosing
/// pass's runs: the copy command attaches at the run where the layer's
/// composite will land, and `then` lists the passes (indices into
/// [`FramePlan::offscreen`]) recorded right after the command.
#[derive(Clone, Debug)]
pub(crate) struct BlurAttachment {
    /// Run index after which the command executes.
    pub(crate) at: usize,
    pub(crate) cmd: BlurCommand,
    /// Offscreen passes recorded immediately after the command.
    pub(crate) then: Vec<usize>,
}

/// Offscreen layer pass: draws runs into texture slot.
#[derive(Clone, Debug)]
pub(crate) struct OffscreenPlan {
    pub(crate) slot: usize,
    /// Physical width of the cropped offscreen texture (pass viewport width).
    pub(crate) width_px: u32,
    /// Physical height of the cropped offscreen texture (pass viewport height).
    pub(crate) height_px: u32,
    /// Pixels per logical unit in this pass; scaled layers render at a
    /// quantized rasterization step, chain passes at the parent pass scale.
    pub(crate) scale: f32,
    pub(crate) runs: Vec<Run>,
    /// Blur commands attached after the given number of runs.
    pub(crate) blurs: Vec<BlurAttachment>,
    /// Own-layer blur chains recorded after this pass.
    pub(crate) post: Vec<BlurCommand>,
    /// Whether this pass is recorded inline through a [`BlurAttachment`]
    /// instead of up front with the other offscreen passes. Inline passes
    /// sample their enclosing pass and must run after its earlier draws.
    pub(crate) inline: bool,
    /// Whether a partial frame leaves this pass out because nothing in the
    /// damage shows its result.
    pub(crate) skipped: bool,
}

/// All GPU data produced while planning one frame.
#[derive(Default)]
pub(crate) struct FramePlan {
    pub(crate) quads: Vec<u8>,
    pub(crate) quad_count: u32,
    pub(crate) shadows: Vec<u8>,
    pub(crate) shadow_count: u32,
    pub(crate) glyph_gray: Vec<u8>,
    pub(crate) glyph_gray_count: u32,
    pub(crate) glyph_color: Vec<u8>,
    pub(crate) glyph_color_count: u32,
    pub(crate) images: Vec<u8>,
    pub(crate) image_count: u32,
    pub(crate) composites: Vec<u8>,
    pub(crate) composite_count: u32,
    pub(crate) clips: Vec<u8>,
    pub(crate) clip_count: u32,
    pub(crate) target_runs: Vec<Run>,
    /// Blur commands attached after the given number of target runs.
    pub(crate) target_blurs: Vec<BlurAttachment>,
    pub(crate) offscreen: Vec<OffscreenPlan>,
    /// Rectangles of the target a partial frame clears and redraws; the rest
    /// keeps its content. `None` clears the whole target.
    pub(crate) damage: Option<Vec<[u32; 4]>>,
    /// Encoded blur uniform slots for all blur commands of this frame.
    pub(crate) blur_uniforms: Vec<u8>,
    /// Number of blur uniform slots used by this frame.
    pub(crate) blur_uniform_count: u32,
}

impl FramePlan {
    /// Appends a clip block and returns its index.
    pub(crate) fn push_clip_block(&mut self, block: &ClipBlock) -> u32 {
        let index = self.clip_count;
        block.encode(&mut self.clips);
        self.clip_count += 1;
        index
    }
}

/// Appends a run like [`push_run`], but never merges across a blur command
/// attached at the current end of `runs`: draws planned after a blur must stay
/// after it even when they would coalesce with the run before the blur.
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_run_barrier(
    runs: &mut Vec<Run>,
    blurs: &[BlurAttachment],
    kind: Kind,
    start: u32,
    count: u32,
    texture: Option<TextureRef>,
    scissor: [u32; 4],
) {
    if count == 0 {
        return;
    }
    if blurs
        .last()
        .is_some_and(|attachment| attachment.at == runs.len())
    {
        runs.push(Run {
            kind,
            start,
            count,
            texture,
            scissor,
        });
        return;
    }
    push_run(runs, kind, start, count, texture, scissor);
}

/// Appends a run, merging it with the previous run when that is adjacent and
/// uses the same kind, texture, and scissor rectangle.
pub(crate) fn push_run(
    runs: &mut Vec<Run>,
    kind: Kind,
    start: u32,
    count: u32,
    texture: Option<TextureRef>,
    scissor: [u32; 4],
) {
    if count == 0 {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.kind == kind
        && last.texture == texture
        && last.scissor == scissor
        && last.start + last.count == start
    {
        last.count += count;
        return;
    }
    runs.push(Run {
        kind,
        start,
        count,
        texture,
        scissor,
    });
}

/// Clamps corner radii the way CSS does: radii never exceed half of either side.
pub(crate) fn clamp_radii(corners: Corners, width: f32, height: f32) -> [f32; 4] {
    let width = width.max(0.0);
    let height = height.max(0.0);
    let radii = [
        corners.top_left.max(0.0),
        corners.top_right.max(0.0),
        corners.bottom_right.max(0.0),
        corners.bottom_left.max(0.0),
    ];
    let mut scale = 1.0f32;
    let mut limit = |sum: f32, max: f32| {
        if sum > 0.0 && max >= 0.0 {
            scale = scale.min(max / sum);
        }
    };
    limit(radii[0] + radii[1], width);
    limit(radii[3] + radii[2], width);
    limit(radii[0] + radii[3], height);
    limit(radii[1] + radii[2], height);
    let scale = scale.clamp(0.0, 1.0);
    radii.map(|radius| radius * scale)
}

/// Number of rounded clips supported by the clip block limit.
pub(crate) fn clip_limit() -> usize {
    MAX_CLIPS
}

/// Bind groups for each instance buffer of the current frame.
#[derive(Default)]
pub(crate) struct SceneBindGroups {
    quad: Option<BindGroup>,
    shadow: Option<BindGroup>,
    glyph_gray: Option<BindGroup>,
    glyph_color: Option<BindGroup>,
    image: Option<BindGroup>,
    composite: Option<BindGroup>,
}

impl SceneBindGroups {
    pub(crate) fn set(&mut self, kind: Kind, group: Option<BindGroup>) {
        match kind {
            Kind::Quad => self.quad = group,
            Kind::Shadow => self.shadow = group,
            Kind::GlyphGray => self.glyph_gray = group,
            Kind::GlyphColor => self.glyph_color = group,
            Kind::Image => self.image = group,
            Kind::Composite => self.composite = group,
        }
    }

    pub(crate) fn get(&self, kind: Kind) -> Option<&BindGroup> {
        match kind {
            Kind::Quad => self.quad.as_ref(),
            Kind::Shadow => self.shadow.as_ref(),
            Kind::GlyphGray => self.glyph_gray.as_ref(),
            Kind::GlyphColor => self.glyph_color.as_ref(),
            Kind::Image => self.image.as_ref(),
            Kind::Composite => self.composite.as_ref(),
        }
    }
}

/// Pixel alignment of pooled offscreen textures.
pub(crate) const OFFSCREEN_ALIGN: u32 = 64;

/// Number of unused frames before a pooled offscreen texture is released.
pub(crate) const OFFSCREEN_RETENTION_FRAMES: u64 = 30;

/// Byte budget of the offscreen pool. When the pool grows past it, the least
/// recently used textures are evicted; textures of the current frame are never
/// evicted, so a frame that alone exceeds the budget keeps what it drew.
pub(crate) const OFFSCREEN_POOL_BUDGET_BYTES: usize = 32 << 20;

/// Bytes of one pooled texture; pool textures always use [`OFFSCREEN_FORMAT`]
/// (`Rgba8Unorm`, four bytes per pixel).
fn offscreen_texture_bytes(width: u32, height: u32) -> usize {
    width as usize * height as usize * 4
}

/// Rounds requested physical dimensions up to the pool alignment.
pub(crate) fn rounded_offscreen_size(width: u32, height: u32) -> (u32, u32) {
    let round = |value: u32| {
        value
            .max(1)
            .div_ceil(OFFSCREEN_ALIGN)
            .saturating_mul(OFFSCREEN_ALIGN)
    };
    (round(width), round(height))
}

/// Offscreen texture kept by the pool with its composite bind group.
pub(crate) struct OffscreenTexture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: TextureView,
    pub(crate) bind_group: BindGroup,
    used: bool,
    last_used: u64,
    /// Selected for eviction; removed at the next [`OffscreenPool::begin_frame`]
    /// so that slot indices stay stable within a frame.
    evict: bool,
    /// Exact-size intermediate (a window-sized transfer target), as opposed to
    /// an alignment-rounded layer or blur chain texture.
    exact: bool,
}

/// Reusable pool of cropped offscreen textures.
#[derive(Default)]
pub(crate) struct OffscreenPool {
    textures: Vec<OffscreenTexture>,
    current_frame: u64,
    bytes: usize,
}

impl OffscreenPool {
    /// Releases textures flagged for eviction or unused for longer than the
    /// retention period and marks the remaining ones free for a new frame.
    ///
    /// This is the only place textures are removed: frame plans hold slot
    /// indices into the pool, so removal must happen between frames.
    pub(crate) fn begin_frame(&mut self, frame: u64) {
        self.current_frame = frame;
        let retention = OFFSCREEN_RETENTION_FRAMES;
        let bytes = &mut self.bytes;
        self.textures.retain(|texture| {
            let keep = !texture.evict && frame.saturating_sub(texture.last_used) <= retention;
            if !keep {
                *bytes -= offscreen_texture_bytes(texture.width, texture.height);
            }
            keep
        });
        for texture in &mut self.textures {
            texture.used = false;
        }
    }

    /// Acquires a cleared-on-use offscreen texture with aligned dimensions.
    ///
    /// Requested dimensions are rounded up to OFFSCREEN_ALIGN before lookup
    /// and allocation, so layers with the same cropped content size share
    /// textures across frames.
    pub(crate) fn acquire(
        &mut self,
        device: &wgpu::Device,
        layouts: &GpuLayouts,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
    ) -> usize {
        let (width, height) = rounded_offscreen_size(width, height);
        self.acquire_sized(device, layouts, sampler, width, height, false)
    }

    /// Acquires a cleared-on-use offscreen texture with exact dimensions.
    ///
    /// Unlike [`OffscreenPool::acquire`], dimensions are not rounded up.
    /// Window-sized intermediate targets must match the frame viewport
    /// exactly, so the clip-space mapping, scissors, and blur viewports stay
    /// consistent with rendering directly into the target. When the requested
    /// size matches no free texture, unused exact-size intermediates of other
    /// sizes are flagged for eviction: once the target size changes they only
    /// cost memory.
    pub(crate) fn acquire_exact(
        &mut self,
        device: &wgpu::Device,
        layouts: &GpuLayouts,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
    ) -> usize {
        self.acquire_sized(device, layouts, sampler, width, height, true)
    }

    fn acquire_sized(
        &mut self,
        device: &wgpu::Device,
        layouts: &GpuLayouts,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
        exact: bool,
    ) -> usize {
        if let Some(index) = self
            .textures
            .iter()
            .position(|entry| !entry.used && entry.width == width && entry.height == height)
        {
            let entry = &mut self.textures[index];
            entry.used = true;
            entry.last_used = self.current_frame;
            entry.evict = false;
            return index;
        }
        if exact {
            // No free texture matches: flag unused exact-size intermediates of
            // other sizes for removal at the next frame boundary, since once
            // the target size changes they only cost memory. Textures of the
            // current frame are never flagged.
            for entry in &mut self.textures {
                if entry.exact && !entry.used && (entry.width != width || entry.height != height) {
                    entry.evict = true;
                }
            }
        }
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("rui-render offscreen layer"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        let bind_group = layouts.texture_bind_group(device, &view, sampler);
        self.bytes += offscreen_texture_bytes(width, height);
        self.textures.push(OffscreenTexture {
            width,
            height,
            texture,
            view,
            bind_group,
            used: true,
            last_used: self.current_frame,
            evict: false,
            exact,
        });
        self.enforce_budget();
        self.textures.len() - 1
    }

    /// Flags the least recently used textures for eviction until the pool is
    /// back within [`OFFSCREEN_POOL_BUDGET_BYTES`]. Textures of the current
    /// frame are never flagged; flagged textures are removed at the next
    /// [`OffscreenPool::begin_frame`], which keeps slot indices stable within
    /// a frame.
    fn enforce_budget(&mut self) {
        let flagged: usize = self
            .textures
            .iter()
            .filter(|texture| texture.evict)
            .map(|texture| offscreen_texture_bytes(texture.width, texture.height))
            .sum();
        if self.bytes - flagged <= OFFSCREEN_POOL_BUDGET_BYTES {
            return;
        }
        let mut candidates: Vec<(u64, usize)> = self
            .textures
            .iter()
            .enumerate()
            .filter(|(_, texture)| !texture.evict && texture.last_used < self.current_frame)
            .map(|(index, texture)| (texture.last_used, index))
            .collect();
        candidates.sort_unstable_by_key(|&(last_used, _)| last_used);
        let mut projected = self.bytes - flagged;
        for (_, index) in candidates {
            if projected <= OFFSCREEN_POOL_BUDGET_BYTES {
                break;
            }
            let texture = &mut self.textures[index];
            texture.evict = true;
            projected -= offscreen_texture_bytes(texture.width, texture.height);
        }
    }

    pub(crate) fn get(&self, index: usize) -> Option<&OffscreenTexture> {
        self.textures.get(index)
    }

    /// Number of pooled textures currently allocated.
    pub(crate) fn len(&self) -> usize {
        self.textures.len()
    }

    /// Physical sizes of all pooled textures.
    pub(crate) fn sizes(&self) -> Vec<(u32, u32)> {
        self.textures
            .iter()
            .map(|texture| (texture.width, texture.height))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::geom::Corners;

    #[test]
    fn offscreen_sizes_round_up_to_alignment() {
        assert_eq!(rounded_offscreen_size(1, 1), (64, 64));
        assert_eq!(rounded_offscreen_size(64, 64), (64, 64));
        assert_eq!(rounded_offscreen_size(65, 130), (128, 192));
        assert_eq!(rounded_offscreen_size(0, 0), (64, 64));
    }

    #[test]
    fn radii_are_clamped_to_fit_the_box() {
        let radii = clamp_radii(Corners::new(10.0, 10.0, 0.0, 0.0), 10.0, 10.0);
        assert_eq!(radii, [5.0, 5.0, 0.0, 0.0]);
        let radii = clamp_radii(Corners::all(100.0), 20.0, 10.0);
        assert_eq!(radii, [5.0; 4]);
    }

    #[test]
    fn push_run_coalesces_adjacent_same_kind() {
        let mut runs = Vec::new();
        push_run(&mut runs, Kind::Quad, 0, 2, None, [0, 0, 10, 10]);
        push_run(&mut runs, Kind::Quad, 2, 3, None, [0, 0, 10, 10]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].count, 5);
        push_run(&mut runs, Kind::Quad, 5, 1, None, [1, 1, 5, 5]);
        push_run(&mut runs, Kind::Shadow, 0, 1, None, [1, 1, 5, 5]);
        assert_eq!(runs.len(), 3);
    }
}
