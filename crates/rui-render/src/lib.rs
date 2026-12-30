//! wgpu instancing renderer implementing [`rui_core::traits::Renderer`].
//!
//! # Status (M1)
//!
//! `render-core` and `render-effects` are implemented: device and queue
//! ownership, window surfaces, headless RGBA/PNG capture, instanced quad,
//! shadow, glyph, image, and layer composite pipelines, scissor and SDF
//! clipping, offscreen layers for opacity and transforms, multi-stage blur for
//! `blur-*` and `backdrop-blur-*`, vector paths rasterized via tiny-skia with a
//! content cache, SVG icons rasterized via resvg with a pixel-size cache and
//! `currentColor` tinting, and external surface textures registered by the
//! application.
//!
//! # Color space and blending
//!
//! Blending matches browsers: scene colors are straight-alpha sRGB
//! [`rui_style::Rgba`] values, shaders premultiply them in sRGB, and blend with
//! `One` / `OneMinusSrcAlpha` into non-sRGB `Unorm` targets without automatic
//! sRGB conversion ([`OFFSCREEN_FORMAT`] for headless capture and offscreen
//! layers, a non-sRGB surface format or view format for windows; a surface that
//! offers neither falls back to sRGB so window creation still succeeds, with
//! backend conversion applying). Image and color glyph textures are uploaded
//! premultiplied and sampled directly, so bilinear filtering produces no dark
//! fringes at transparent edges; external surface textures must contain
//! premultiplied values too. Gradients interpolate premultiplied in sRGB,
//! matching CSS. Headless readback unpremultiplies in sRGB and returns
//! straight-alpha RGBA8.
//!
//! # Scale factor
//!
//! Geometry is authored in logical pixels. Every instance is scaled by the
//! target scale factor in the vertex shader; anti-aliasing, scissor rectangles,
//! and glyph rasterization requests use physical pixels.
//!
//! # Pixel snapping of pure translations
//!
//! Translation offsets of pure-translation layers are accumulated over the
//! whole layer chain and rounded once per layer to whole physical pixels before
//! anything is drawn. Geometry, text, gradients, and clips of a layer use the
//! same rounded offset. A glyph's physical pen position is therefore
//! `glyph.x * scale + integer offset`, while the four subpixel bins still come
//! from `glyph.x * scale` alone. Offscreen layers whose transform is a pure
//! translation (including an inherited translation) snap their composite
//! placement to whole physical pixels too, so fading layers at fractional
//! positions keep sharp edges.
//!
//! # Layers and clipping
//!
//! Rectangular clips intersect into the hardware scissor rectangle and rounded
//! clips are evaluated as rounded-box signed distance fields in every fragment
//! shader. Up to eight rounded clips fit into one clip block; more are resolved
//! through a chain of offscreen composites instead of rejecting the frame.
//! Layers are nested through [`SceneItem::Layer`]: items live in the layer's
//! local space, the transform maps local coordinates into the parent space, clips
//! stay in the parent space after the transform, and opacity covers the whole
//! group including child layers. Pure translations at opacity one are drawn
//! directly in the parent pass. A group that needs isolation renders into a
//! cleared Unorm texture cropped to the visible content bounds and aligned to 64
//! pixels, then composites once into the parent pass. Pooled textures are
//! released after a retention period. Adjacent items of the same kind share one
//! persistent instance buffer and one draw call. Outer shadows are clipped to
//! the rounded element shape so CSS box shadows do not paint inside the border
//! box.

/// Glyph atlas management.
pub mod atlas;
/// GPU multi-stage blur for `blur-*` and `backdrop-blur-*`.
pub mod blur;
/// GPU device, queue, window surface, and headless capture context.
pub mod context;
mod damage;
mod frame_cache;
/// File-based image loading with caching.
pub mod image_loader;
/// Intrinsic image sizes for layout measurement.
pub mod image_size;
/// Layer composition and clipping.
pub mod layers;
/// Vector path tessellation and rendering.
pub mod path;
/// Render pipelines, WGSL shaders, and instance encoding.
pub mod pipelines;
mod retained;
/// External surface textures.
pub mod surface;
/// Surface paint function registry.
pub mod surface_paint;
/// SVG rasterization.
pub mod svg;
mod upload;

pub use context::{GpuContext, HeadlessTarget, OFFSCREEN_FORMAT, image_to_png, png_to_image};
pub use image_loader::ImageLoadingMode;
pub use upload::ImageUploader;

/// Re-export of the wgpu crate so applications can name GPU types without
/// depending on wgpu directly. The version always matches the renderer.
pub use wgpu;

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::task::Waker;
use std::time::{Duration, Instant};

use rui_core::geom::{Affine, Point, Rect, Size};
use rui_core::hash::FastSet;
use rui_core::scene::{
    Brush, Clip, Gradient, GradientStop, Image, ImageLoadState, ImagePrimitive, ImageSource, Layer,
    Quad, Scene, SceneItem, Shadow, Surface, set_image_load_state,
};
use rui_core::traits::{
    GlyphRasterRequest, RenderError, Renderer, TextSystem, WindowHandle, WindowId, WindowTarget,
};
use rui_style::Rgba;
use wgpu::{
    BindGroup, BufferDescriptor, BufferUsages, CommandEncoder, CommandEncoderDescriptor, Extent3d,
    FilterMode, RenderPass, SamplerDescriptor, TexelCopyBufferLayout, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};

use crate::atlas::{AtlasKind, GlyphAtlas, GlyphKey, subpixel_level};
use crate::blur::{
    BLUR_UNIFORM_BYTES, BlurCommand, BlurComposite, BlurPipelines, blur_margin_px,
    composite_uniform, plan_chain, push_uniform, record_blur_command, texel_clamp_uv,
};
use crate::context::{SurfaceControl, SurfacePoll, WindowSurface, drive_surface};
use crate::damage::{Damage, DamageFilter, restrict_plan};
use crate::frame_cache::FrameCache;
use crate::image_loader::{ImageLoadOutcome, ImageLoadResult, ImageLoader};
use crate::layers::{
    BlurAttachment, FramePlan, Kind, OffscreenPlan, OffscreenPool, Run, SceneBindGroups,
    TextureRef, clamp_radii, clip_limit, push_run_barrier, rounded_offscreen_size,
};
use crate::path::{
    PathCache, command_bounds, pad_bounds, plan_path_raster, rasterize_path, stroke_pad,
};
use crate::pipelines::{
    ClipBlock, ClipShape, CompositeInstance, GlyphInstance, GpuLayouts, ImageInstance, MAX_STOPS,
    PersistentBuffer, Pipelines, QuadInstance, ShadowInstance, encode_frame_uniform,
};
use crate::retained::{
    FrameInputs, Picture, Redraw, RetainedPipelines, WindowHistory, supports_format,
};
use crate::surface::SurfaceRegistry;
use crate::svg::{SvgCache, rasterize_svg, svg_cache_key};

/// Texture memory for images that are not on screen.
const IMAGE_CACHE_BYTES: usize = 64 << 20;

/// Least texture memory of one image, since small textures take a whole page.
const IMAGE_ENTRY_BYTES: usize = 4096;

/// Upper bound for the negative glyph cache of missing or empty glyphs.
const MAX_MISSING_GLYPHS: usize = 8192;

/// Bind groups for the grayscale and color glyph atlas pages.
struct GlyphBindGroups {
    gray: Vec<BindGroup>,
    color: Vec<BindGroup>,
}

/// Cached GPU texture for one raster image.
struct ImageEntry {
    /// Tracks whether the CPU-side image is still alive so unused textures can
    /// be released together with their cache entries.
    image: std::sync::Weak<Image>,
    /// The GPU texture, kept so a dead entry's texture can be reused for a new
    /// image of the same size.
    texture: wgpu::Texture,
    /// Texture width in pixels, for size-matched reuse.
    width: u32,
    /// Texture height in pixels, for size-matched reuse.
    height: u32,
    bind_group: BindGroup,
}

/// Persistent instance buffers, one per primitive kind plus the clip buffer.
#[derive(Default)]
struct InstanceBuffers {
    quads: PersistentBuffer,
    shadows: PersistentBuffer,
    glyph_gray: PersistentBuffer,
    glyph_color: PersistentBuffer,
    images: PersistentBuffer,
    composites: PersistentBuffer,
    clips: PersistentBuffer,
}

/// Physical dimensions of the render pass currently being planned.
#[derive(Clone, Copy)]
struct PassSize {
    width_px: u32,
    height_px: u32,
}

/// Active clip state in the coordinate space of one render pass.
#[derive(Clone)]
struct ActiveClip {
    scissor: [u32; 4],
    rounded: Vec<ClipShape>,
    clip_index: u32,
}

/// A backdrop blur chain planned in the enclosing pass for an offscreen
/// layer, plus the mapping that draws its result into the layer's slot.
struct BackdropDraw {
    /// Pool slot holding the blurred backdrop in enclosing-pass pixels.
    result_slot: usize,
    /// Logical pixel size of the copied region in the result slot texture.
    result_size: (u32, u32),
    /// Origin of the copied region in enclosing-pass pixels.
    region_origin: (f32, f32),
    /// Element rect in enclosing-pass pixels `[x0, y0, x1, y1]`.
    parent_rect: [f32; 4],
}

/// A texture the renderer created for a registered surface paint function.
struct PaintedTexture {
    texture: Arc<wgpu::Texture>,
    width: u32,
    height: u32,
}

/// Wall-clock time the most recent window frame spent in each renderer phase.
///
/// The phases do not overlap. `acquire` is waiting time: with a vsynced
/// surface the display hands out the next texture only after it released an
/// earlier one, so it says how long the frame waited, not how much it cost.
///
/// # Example
///
/// ```
/// use rui_render::FrameTimings;
///
/// let timings = FrameTimings::default();
/// assert_eq!(timings.acquire, std::time::Duration::ZERO);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTimings {
    /// Rasterizing new glyphs and turning the scene into draw instances.
    pub plan: Duration,
    /// Writing uniforms and instance buffers.
    pub upload: Duration,
    /// Waiting for the next surface texture.
    pub acquire: Duration,
    /// Encoding, submitting, and presenting the commands.
    pub submit: Duration,
}

/// wgpu-backed UI renderer.
///
/// The renderer owns a [`GpuContext`] unless one is shared with the application
/// through [`WgpuRenderer::with_context`]. Instance buffers, glyph atlases, and
/// image textures persist across frames.
///
/// # Example
///
/// ```no_run
/// use rui_render::WgpuRenderer;
///
/// let _renderer = WgpuRenderer::new();
/// ```
pub struct WgpuRenderer {
    context: GpuContext,
    layouts: GpuLayouts,
    sampler: wgpu::Sampler,
    frame_buffer: wgpu::Buffer,
    frame_buffer_capacity: u64,
    /// Values the slots of `frame_buffer` hold.
    frame_slots: pipelines::FrameUniformSlots,
    /// Reused upload memory of the instance buffers.
    upload_staging: pipelines::UploadStaging,
    frame_bind_group: BindGroup,
    frame_slot_stride: u64,
    pipelines: HashMap<TextureFormat, Pipelines>,
    buffers: InstanceBuffers,
    scene_bind_groups: SceneBindGroups,
    atlas: GlyphAtlas,
    glyph_bind_groups: GlyphBindGroups,
    glyph_bind_group_revision: u64,
    missing_glyphs: FastSet<GlyphKey>,
    missing_order: VecDeque<GlyphKey>,
    /// Glyphs already requested this frame, so repeated lookups (bounds,
    /// pre-pass, planning) never request the same glyph twice per frame even
    /// when the bounded negative cache evicts entries mid-frame.
    requested_glyphs: FastSet<GlyphKey>,
    /// Glyphs prepared so far, for tests that bound the work of a frame.
    #[cfg(test)]
    prepared_glyphs: u64,
    images: FrameCache<usize, ImageEntry>,
    path_cache: PathCache,
    svg_cache: SvgCache,
    image_loader: ImageLoader,
    surface_registry: SurfaceRegistry,
    /// Bind groups for external surface textures used in the current frame.
    surface_bind_groups: HashMap<usize, BindGroup>,
    /// Textures created for registered surface paint functions.
    paint_textures: HashMap<rui_core::scene::SurfaceId, PaintedTexture>,
    offscreen: OffscreenPool,
    /// Reused upload memory for streams of large images.
    staging: ImageUploader,
    surfaces: HashMap<WindowId, WindowSurface>,
    /// Replaced surfaces kept until their replacement has presented a frame.
    parked: HashMap<WindowId, WindowSurface>,
    headless: Option<HeadlessTarget>,
    frame_index: u64,
    blur_pipelines: BlurPipelines,
    blur_uniform_buffer: wgpu::Buffer,
    blur_uniform_capacity: u64,
    blur_uniform_stride: u64,
    blur_uniform_bind_group: BindGroup,
    /// Render passes begun while recording the most recent frame.
    frame_pass_count: Cell<u32>,
    /// Whether the most recent `render` call skipped the frame because no
    /// surface texture was acquired.
    frame_skipped: bool,
    /// Phase times of the most recent window frame.
    frame_timings: FrameTimings,
    retained_pipelines: RetainedPipelines,
    /// Last frame of every window, for drawing only what changed.
    history: HashMap<WindowId, WindowHistory>,
    /// Version of the image availability, bumped when an image finishes
    /// loading, fails, or leaves the cache. Unlike a hash of the planned
    /// images it is known before planning, so the damage can be computed
    /// first.
    images_version: u64,
    /// Frame the image loader last stamped. Partial frames keep it frozen:
    /// items outside the damage are not planned, and the loader must still
    /// see them as used so pending jobs survive and retries stay scheduled.
    loader_frame: u64,
    /// Partial frames since the last full plan. Partial frames neither stamp
    /// nor evict cache entries, so a full plan is forced after a while.
    partials_since_full: u32,
    /// Surface IDs collected during glyph preparation, filtered before the diff.
    scene_surfaces: FastSet<rui_core::scene::SurfaceId>,
    /// Version of every surface, bumped when its content changes.
    surface_versions: HashMap<rui_core::scene::SurfaceId, u64>,
    next_surface_version: u64,
    /// Surfaces registered by the application, whose content the renderer
    /// cannot compare.
    manual_surfaces: FastSet<rui_core::scene::SurfaceId>,
    /// Whether the scene of the current frame contains a backdrop blur, which
    /// reads pixels outside its own bounds.
    scene_has_backdrop_blur: bool,
    /// Pixels the most recent window frame redrew, and pixels of the window.
    redrawn_pixels: (u64, u64),
}

impl WgpuRenderer {
    /// Creates a renderer and initializes the wgpu device and pipelines.
    ///
    /// Panics when no wgpu adapter is available; use [`WgpuRenderer::try_new`] to
    /// handle that case without panicking.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let _renderer = WgpuRenderer::new();
    /// ```
    pub fn new() -> Self {
        match Self::try_new() {
            Ok(renderer) => renderer,
            Err(error) => panic!("failed to create WgpuRenderer: {error}"),
        }
    }

    /// Creates a renderer, returning an error when no wgpu adapter is available.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// match WgpuRenderer::try_new() {
    ///     Ok(_renderer) => {}
    ///     Err(error) => eprintln!("skipping GPU test: {error}"),
    /// }
    /// ```
    pub fn try_new() -> Result<Self, RenderError> {
        let context = GpuContext::new()?;
        Ok(Self::with_context(context))
    }

    /// Creates a renderer on top of an existing [`GpuContext`].
    ///
    /// This shares the device and queue with the application, for example an
    /// engine rendering its own scene into textures that rust-ui displays.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{GpuContext, WgpuRenderer};
    ///
    /// let context = GpuContext::new().unwrap();
    /// let renderer = WgpuRenderer::with_context(context);
    /// let _device = renderer.device();
    /// ```
    pub fn with_context(context: GpuContext) -> Self {
        let device = context.device().clone();
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("rui-render sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let layouts = GpuLayouts::new(&device);
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(16));
        let frame_slot_stride = 16u64.div_ceil(alignment) * alignment;
        let frame_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("rui-render frame uniform"),
            size: frame_slot_stride,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bind_group = layouts.frame_bind_group(&device, &frame_buffer);
        let mut pipelines = HashMap::new();
        pipelines.insert(
            OFFSCREEN_FORMAT,
            Pipelines::new(&device, &layouts, OFFSCREEN_FORMAT),
        );
        let atlas = GlyphAtlas::new(&device);
        let glyph_bind_groups = build_glyph_bind_groups(&layouts, &device, &sampler, &atlas);
        let mut blur_pipelines = BlurPipelines::new(&device, &layouts);
        blur_pipelines.ensure_composite(&device, OFFSCREEN_FORMAT);
        let blur_uniform_stride = BLUR_UNIFORM_BYTES.div_ceil(alignment) * alignment;
        let blur_uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("rui-render blur uniforms"),
            size: blur_uniform_stride,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let blur_uniform_bind_group = create_blur_uniform_bind_group(
            &device,
            blur_pipelines.uniform_layout(),
            &blur_uniform_buffer,
        );
        let retained_pipelines = RetainedPipelines::new(&device);
        Self {
            context,
            layouts,
            sampler,
            frame_buffer,
            frame_buffer_capacity: frame_slot_stride,
            frame_slots: pipelines::FrameUniformSlots::default(),
            upload_staging: pipelines::UploadStaging::default(),
            frame_bind_group,
            frame_slot_stride,
            pipelines,
            buffers: InstanceBuffers::default(),
            scene_bind_groups: SceneBindGroups::default(),
            glyph_bind_group_revision: atlas.revision(),
            atlas,
            glyph_bind_groups,
            missing_glyphs: FastSet::default(),
            missing_order: VecDeque::new(),
            requested_glyphs: FastSet::default(),
            #[cfg(test)]
            prepared_glyphs: 0,
            images: FrameCache::new(IMAGE_CACHE_BYTES),
            path_cache: PathCache::default(),
            svg_cache: SvgCache::default(),
            image_loader: ImageLoader::default(),
            surface_registry: SurfaceRegistry::default(),
            surface_bind_groups: HashMap::new(),
            paint_textures: HashMap::new(),
            offscreen: OffscreenPool::default(),
            staging: ImageUploader::new(&device),
            surfaces: HashMap::new(),
            parked: HashMap::new(),
            headless: None,
            frame_index: 0,
            blur_pipelines,
            blur_uniform_buffer,
            blur_uniform_capacity: blur_uniform_stride,
            blur_uniform_stride,
            blur_uniform_bind_group,
            frame_pass_count: Cell::new(0),
            frame_skipped: false,
            frame_timings: FrameTimings::default(),
            retained_pipelines,
            history: HashMap::new(),
            images_version: 0,
            loader_frame: 0,
            partials_since_full: 0,
            scene_surfaces: FastSet::default(),
            surface_versions: HashMap::new(),
            next_surface_version: 0,
            manual_surfaces: FastSet::default(),
            scene_has_backdrop_blur: false,
            redrawn_pixels: (0, 0),
        }
    }

    /// Returns the shared GPU context (device, queue, instance, and adapter).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// let _queue = renderer.context().queue();
    /// ```
    pub fn context(&self) -> &GpuContext {
        &self.context
    }

    /// Returns a handle that prepares image uploads on another thread.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let uploader = WgpuRenderer::new().image_uploader();
    /// std::thread::spawn(move || {
    ///     // Call `uploader.prepare(&image)` for each decoded image.
    ///     let _ = uploader;
    /// });
    /// ```
    pub fn image_uploader(&self) -> ImageUploader {
        self.staging.clone()
    }

    /// Returns whether the GPU device was lost (driver reset, TDR, eGPU
    /// removal, or an explicit `Device::destroy`).
    ///
    /// When this returns `true`, every render call fails with
    /// [`RenderError::DeviceLost`] until the renderer is rebuilt.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert!(!renderer.is_device_lost());
    /// ```
    pub fn is_device_lost(&self) -> bool {
        self.context.is_device_lost()
    }

    /// Returns whether this renderer created its own GPU device or shares one
    /// owned by the application.
    ///
    /// Renderers built with [`WgpuRenderer::try_new`] own their device; the app
    /// runner rebuilds them after a device loss. Renderers built with
    /// [`WgpuRenderer::with_context`] share an application-owned device; the app
    /// runner reports the loss but does not replace the device.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert!(renderer.owns_device());
    /// ```
    pub fn owns_device(&self) -> bool {
        self.context.owns_device()
    }

    /// Returns the wgpu device used by this renderer.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// let _device = renderer.device();
    /// ```
    pub fn device(&self) -> &wgpu::Device {
        self.context.device()
    }

    /// Returns the wgpu queue used by this renderer.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// let _queue = renderer.queue();
    /// ```
    pub fn queue(&self) -> &wgpu::Queue {
        self.context.queue()
    }

    /// Registers an external wgpu texture for display via [`SceneItem::Surface`].
    ///
    /// The texture must have been created with the same device as this renderer
    /// (see [`WgpuRenderer::with_context`]) and include `TEXTURE_BINDING` in its
    /// usage flags. The renderer keeps the texture alive until it is replaced or
    /// removed with [`WgpuRenderer::remove_surface`].
    ///
    /// Returns an error instead of panicking when the texture cannot be sampled:
    /// the format is not filterable, the usage flags are missing
    /// `TEXTURE_BINDING`, the texture is not a single-sampled 2D texture with
    /// one array layer, or wgpu rejects the sampling view (an sRGB texture whose
    /// non-sRGB view format is not listed in the texture's `view_formats`).
    ///
    /// # Synchronization
    ///
    /// The application must submit its rendering commands to the shared queue
    /// before the renderer submits the frame that displays the texture. wgpu
    /// executes queue submissions in order, so no additional synchronization is
    /// needed. The application signals a new frame by requesting a redraw
    /// through the normal frame-request mechanism.
    ///
    /// # Color convention
    ///
    /// The UI blends in sRGB space with premultiplied alpha. Write
    /// **premultiplied** sRGB values into the texture (color channels already
    /// multiplied by alpha); the image pipeline samples the texture directly.
    /// For sRGB texture formats the renderer creates a non-sRGB view so the
    /// stored bytes reach the shader unchanged; create the texture with the
    /// non-sRGB format listed in `view_formats`, or use the non-sRGB format
    /// directly.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::scene::SurfaceId;
    /// use rui_render::WgpuRenderer;
    /// use std::sync::Arc;
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// let device = renderer.device().clone();
    /// let texture = Arc::new(device.create_texture(&wgpu::TextureDescriptor {
    ///     label: Some("app texture"),
    ///     size: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
    ///     mip_level_count: 1,
    ///     sample_count: 1,
    ///     dimension: wgpu::TextureDimension::D2,
    ///     format: wgpu::TextureFormat::Rgba8Unorm,
    ///     usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    ///     view_formats: &[],
    ///     texture_binding_view_dimension: None,
    /// }));
    /// renderer.register_surface(SurfaceId(1), texture).unwrap();
    /// ```
    pub fn register_surface(
        &mut self,
        id: rui_core::scene::SurfaceId,
        texture: Arc<wgpu::Texture>,
    ) -> Result<(), RenderError> {
        // Application textures cannot be compared by the renderer, so they
        // damage their own bounds in every frame.
        self.manual_surfaces.insert(id);
        self.bump_surface(id);
        self.register_surface_texture(id, texture)
    }

    /// Registers a texture without marking it as application-provided; used
    /// for the renderer's own painted surfaces.
    fn register_surface_texture(
        &mut self,
        id: rui_core::scene::SurfaceId,
        texture: Arc<wgpu::Texture>,
    ) -> Result<(), RenderError> {
        let frame = self.frame_index;
        let device = self.context.device().clone();
        let layouts = &self.layouts;
        let sampler = &self.sampler;
        self.surface_registry
            .register(id, texture, &device, layouts, sampler, frame)?;
        Ok(())
    }

    /// Marks a surface as changed, so the next damage computation redraws
    /// it.
    fn bump_surface(&mut self, id: rui_core::scene::SurfaceId) {
        self.next_surface_version += 1;
        self.surface_versions.insert(id, self.next_surface_version);
    }

    /// Removes a previously registered external texture.
    ///
    /// Returns `true` when a texture was registered under `id`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::scene::SurfaceId;
    /// use rui_render::WgpuRenderer;
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// assert!(!renderer.remove_surface(SurfaceId(1)));
    /// ```
    pub fn remove_surface(&mut self, id: rui_core::scene::SurfaceId) -> bool {
        self.manual_surfaces.remove(&id);
        self.bump_surface(id);
        self.surface_registry.remove(id)
    }

    /// Returns whether a texture is registered under `id`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::scene::SurfaceId;
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert!(!renderer.has_surface(SurfaceId(1)));
    /// ```
    pub fn has_surface(&self, id: rui_core::scene::SurfaceId) -> bool {
        self.surface_registry.contains(id)
    }

    /// Selects how image sources are decoded.
    ///
    /// The default is [`ImageLoadingMode::Async`], which decodes on a bounded
    /// worker pool and requests a redraw through the installed waker. Headless
    /// test harnesses use [`ImageLoadingMode::Sync`] so captures are
    /// deterministic without waiting for workers.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{ImageLoadingMode, WgpuRenderer};
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// renderer.set_image_loading_mode(ImageLoadingMode::Sync);
    /// ```
    pub fn set_image_loading_mode(&mut self, mode: ImageLoadingMode) {
        self.image_loader.set_mode(mode);
    }

    /// Sets the byte budget of the image caches.
    ///
    /// The budget applies separately to decoded images and to GPU textures:
    /// each side evicts least recently used entries between frames until it
    /// holds at most `bytes`. What the current frame draws always stays, even
    /// over the budget. `0` releases everything the frame did not draw, so
    /// unmounted images free their memory on the next frame. The default is
    /// 64 MiB per side, which keeps images scrolled out of view decoded.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// renderer.set_image_cache_limit(8 << 20);
    /// assert_eq!(renderer.image_cache_limit(), 8 << 20);
    /// ```
    pub fn set_image_cache_limit(&mut self, bytes: usize) {
        self.image_loader.set_limit(bytes);
        self.images.set_budget(bytes);
    }

    /// Returns the byte budget of the image caches, applied separately to
    /// decoded images and to GPU textures.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert_eq!(renderer.image_cache_limit(), 64 << 20);
    /// ```
    pub fn image_cache_limit(&self) -> usize {
        self.image_loader.limit()
    }

    /// Installs the waker used to notify the event loop when a decode finishes.
    ///
    /// The waker is cloned by the worker threads and woken after a result is
    /// queued, so the application can request a redraw on the UI thread.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::task::Waker;
    /// use rui_render::WgpuRenderer;
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// renderer.set_image_waker(Waker::noop().clone());
    /// ```
    pub fn set_image_waker(&mut self, waker: Waker) {
        self.image_loader.set_waker(waker);
    }

    /// Returns whether a background decode completed since the last call.
    ///
    /// The application requests a frame when this returns `true` so the
    /// renderer can apply completed results and update the UI load state.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert!(!renderer.take_image_wakeup());
    /// ```
    pub fn take_image_wakeup(&self) -> bool {
        self.image_loader.take_wakeup()
    }

    /// Returns whether the most recent [`Renderer::render`] call skipped the
    /// frame because no surface texture was acquired, and clears the flag.
    ///
    /// A skipped frame presented nothing. A visible window retries it after a
    /// delay; a hidden window does not arm the render-retry backoff.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// assert!(!renderer.take_frame_skipped());
    /// ```
    pub fn take_frame_skipped(&mut self) -> bool {
        std::mem::take(&mut self.frame_skipped)
    }

    /// Returns the earliest retry deadline of a failed file load, if any.
    ///
    /// The application schedules a platform wakeup for this instant; the
    /// renderer retries the file when the next frame runs after the deadline.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert!(renderer.next_image_wakeup().is_none());
    /// ```
    pub fn next_image_wakeup(&self) -> Option<Instant> {
        self.image_loader.next_retry_at()
    }

    /// Returns image sources whose load state changed and may need re-measuring.
    ///
    /// The application invalidates matching image nodes for layout when a
    /// missing file appears or a failed load changes, so intrinsic sizes are
    /// measured again.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// assert!(renderer.take_image_layout_changes().is_empty());
    /// ```
    pub fn take_image_layout_changes(&mut self) -> Vec<ImageSource> {
        self.image_loader.take_layout_changes()
    }

    /// Starts or decodes the image sources of a scene without rendering it.
    ///
    /// Returns whether any image load state changed. The headless harness calls
    /// this after each tree frame in synchronous mode so load-state signals and
    /// fallbacks settle before queries and captures. Each call advances the
    /// frame counter, so cache eviction also runs when no render happens
    /// between preloads; a following render re-stamps the images it draws.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::time::Instant;
    /// use rui_core::scene::Scene;
    /// use rui_render::WgpuRenderer;
    ///
    /// let mut renderer = WgpuRenderer::new();
    /// let changed = renderer.preload_scene_images(&Scene::new(), Instant::now());
    /// assert!(!changed);
    /// ```
    pub fn preload_scene_images(&mut self, scene: &Scene, now: Instant) -> bool {
        self.frame_index += 1;
        let frame = self.frame_index;
        // Preloading walks every image of the scene, so it stamps them all and
        // advances the loader clock like a full plan does.
        self.loader_frame = frame;
        if self.image_loader.process_completions(frame, now) {
            self.images_version += 1;
        }
        let mut sources = Vec::new();
        collect_scene_image_sources(scene, &mut sources);
        let mut changed = false;
        for source in sources {
            let state = match source {
                ImageSource::Rgba(_) => ImageLoadState::Loaded,
                ImageSource::Svg(markup) => self.preload_svg_state(source, markup, frame),
                ImageSource::File(path) => match self.image_loader.load_file(path, frame, now) {
                    ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(_)) => ImageLoadState::Loaded,
                    ImageLoadOutcome::Loaded(ImageLoadResult::Svg(text)) => {
                        self.preload_svg_state(source, &text, frame)
                    }
                    ImageLoadOutcome::Pending => ImageLoadState::Loading,
                    ImageLoadOutcome::Loaded(ImageLoadResult::Failed)
                    | ImageLoadOutcome::Failed => ImageLoadState::Failed,
                },
                ImageSource::Encoded(image) => {
                    match self.image_loader.load_encoded(image, frame, now) {
                        ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(_)) => {
                            ImageLoadState::Loaded
                        }
                        ImageLoadOutcome::Loaded(ImageLoadResult::Svg(text)) => {
                            self.preload_svg_state(source, &text, frame)
                        }
                        ImageLoadOutcome::Pending => ImageLoadState::Loading,
                        ImageLoadOutcome::Loaded(ImageLoadResult::Failed)
                        | ImageLoadOutcome::Failed => ImageLoadState::Failed,
                    }
                }
            };
            changed |= set_image_load_state(source, state);
        }
        // Rendering has not drawn this frame yet, so what the previous one drew
        // stays.
        self.svg_cache.evict_before(frame.saturating_sub(1));
        self.image_loader.finish_frame(frame);
        if changed {
            self.images_version += 1;
        }
        changed
    }

    fn preload_svg_state(
        &mut self,
        _source: &ImageSource,
        markup: &str,
        frame: u64,
    ) -> ImageLoadState {
        let key = svg_cache_key(markup, 1, 1, None);
        if self.svg_cache.is_failed(key, frame) {
            return ImageLoadState::Failed;
        }
        if self.svg_cache.get(key, frame).is_some() {
            return ImageLoadState::Loaded;
        }
        let Some(entry) = rasterize_svg(markup, 1, 1, None) else {
            self.svg_cache.record_failure(key, frame);
            return ImageLoadState::Failed;
        };
        self.svg_cache.insert(key, entry, frame);
        ImageLoadState::Loaded
    }

    fn rasterize_svg_for_scene(
        &mut self,
        source: &ImageSource,
        svg_source: &str,
        image: &ImagePrimitive,
        scale: f32,
        frame: u64,
    ) -> Option<Arc<Image>> {
        let width_px = (image.rect.size.width * scale).round().max(1.0) as u32;
        let height_px = (image.rect.size.height * scale).round().max(1.0) as u32;
        let key = svg_cache_key(svg_source, width_px, height_px, image.tint);
        if self.svg_cache.is_failed(key, frame) {
            set_image_load_state(source, ImageLoadState::Failed);
            return None;
        }
        if let Some(image) = self.svg_cache.get(key, frame) {
            let image = Arc::clone(image);
            set_image_load_state(source, ImageLoadState::Loaded);
            return Some(image);
        }
        let Some(decoded) = rasterize_svg(svg_source, width_px, height_px, image.tint) else {
            self.svg_cache.record_failure(key, frame);
            set_image_load_state(source, ImageLoadState::Failed);
            return None;
        };
        self.svg_cache.insert(key, Arc::clone(&decoded), frame);
        set_image_load_state(source, ImageLoadState::Loaded);
        Some(decoded)
    }

    /// Renders a scene headlessly and encodes the result as PNG.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::scene::Scene;
    /// use rui_core::traits::TextSystem;
    /// use rui_render::WgpuRenderer;
    ///
    /// fn screenshot(renderer: &mut WgpuRenderer, text: &mut dyn TextSystem) -> Vec<u8> {
    ///     renderer
    ///         .capture_png(&Scene::new(), Size::new(64.0, 64.0), 1.0, text)
    ///         .unwrap_or_default()
    /// }
    /// ```
    pub fn capture_png(
        &mut self,
        scene: &Scene,
        size: Size,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<Vec<u8>, RenderError> {
        let image = self.render_headless(scene, size, scale, text)?;
        image_to_png(&image)
    }

    /// Number of glyphs currently cached in the glyph atlases.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert_eq!(renderer.cached_glyph_count(), 0);
    /// ```
    pub fn cached_glyph_count(&self) -> usize {
        self.atlas.cached_len()
    }

    /// Total number of glyphs evicted from the atlases so far.
    ///
    /// Before a page grows beyond 2048 pixels or a new page is added, glyphs
    /// that were unused for at least 120 frames are evicted and the page is
    /// repacked. Glyphs used in the current frame are never evicted.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// let evicted: u64 = renderer.glyph_evictions();
    /// let _ = evicted;
    /// ```
    pub fn glyph_evictions(&self) -> u64 {
        self.atlas.evictions()
    }

    /// Number of offscreen layer textures currently pooled.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert_eq!(renderer.offscreen_layer_count(), 0);
    /// ```
    pub fn offscreen_layer_count(&self) -> usize {
        self.offscreen.len()
    }

    /// Physical pixel sizes of all pooled offscreen layer textures.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert!(renderer.offscreen_texture_sizes().is_empty());
    /// ```
    pub fn offscreen_texture_sizes(&self) -> Vec<(u32, u32)> {
        self.offscreen.sizes()
    }

    fn ensure_pipelines(&mut self, format: TextureFormat) {
        if !self.pipelines.contains_key(&format) {
            let pipelines = Pipelines::new(self.context.device(), &self.layouts, format);
            self.pipelines.insert(format, pipelines);
        }
        self.blur_pipelines
            .ensure_composite(self.context.device(), format);
    }

    /// Returns diagnostics for the most recently recorded frame: the number of
    /// render passes begun and the number of pooled offscreen textures
    /// allocated. A scene without blur or offscreen layers uses exactly one
    /// pass and no additional textures.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// let (passes, textures) = renderer.frame_diagnostics();
    /// assert_eq!((passes, textures), (0, 0));
    /// ```
    pub fn frame_diagnostics(&self) -> (u32, usize) {
        (self.frame_pass_count.get(), self.offscreen.len())
    }

    /// Returns the share of the window the most recent window frame redrew,
    /// from zero to one. A frame that only turns a spinner redraws the spinner
    /// and keeps the rest of the picture.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::WgpuRenderer;
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert_eq!(renderer.redrawn_share(), 0.0);
    /// ```
    pub fn redrawn_share(&self) -> f32 {
        let (redrawn, all) = self.redrawn_pixels;
        redrawn as f32 / all.max(1) as f32
    }

    /// Returns how long each phase of the most recent window frame took.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{FrameTimings, WgpuRenderer};
    ///
    /// let renderer = WgpuRenderer::new();
    /// assert_eq!(renderer.frame_timings(), FrameTimings::default());
    /// ```
    pub fn frame_timings(&self) -> FrameTimings {
        self.frame_timings
    }

    /// Rebuilds the glyph atlas bind groups after pages were resized or added.
    fn rebuild_glyph_bind_groups(&mut self) {
        let revision = self.atlas.revision();
        if revision == self.glyph_bind_group_revision {
            return;
        }
        let device = self.context.device().clone();
        self.glyph_bind_groups =
            build_glyph_bind_groups(&self.layouts, &device, &self.sampler, &self.atlas);
        self.glyph_bind_group_revision = revision;
    }

    /// Returns whether one glyph is available in the atlas at `scale`,
    /// rasterizing it on demand when missing. Planning calls this wherever a
    /// glyph is looked up, so every consumer (bounds, draw runs) uses the same
    /// rasterization scale and cache key.
    fn ensure_glyph(
        &mut self,
        run: &rui_core::scene::GlyphRun,
        glyph: &rui_core::scene::PositionedGlyph,
        scale: f32,
        frame: u64,
        text: &mut dyn TextSystem,
    ) -> bool {
        let size_px = run.font_size * scale;
        if size_px <= 0.0 {
            return false;
        }
        let pen_x_px = glyph.x * scale;
        let level = subpixel_level(pen_x_px);
        let key = GlyphKey::new(run.font, size_px, glyph.glyph_id, level);
        #[cfg(test)]
        {
            self.prepared_glyphs += 1;
        }
        if self.atlas.lookup(&key, frame).is_some() {
            return true;
        }
        if self.missing_glyphs.contains(&key) {
            return false;
        }
        if !self.requested_glyphs.insert(key) {
            return false;
        }
        let request = GlyphRasterRequest {
            font: run.font,
            size_px,
            glyph_id: glyph.glyph_id,
            subpixel_x: f32::from(level) * 0.25,
            synthetic_oblique: None,
            variations: &[],
        };
        match text.rasterize_glyph(&request) {
            None => {
                self.remember_missing_glyph(key);
                false
            }
            Some(bitmap) => {
                if bitmap.width == 0
                    || bitmap.height == 0
                    || bitmap.data.is_empty()
                    || !self.atlas.insert(key, &bitmap, frame)
                {
                    self.remember_missing_glyph(key);
                    false
                } else {
                    true
                }
            }
        }
    }

    /// Records a missing or empty glyph in the bounded negative cache.
    fn remember_missing_glyph(&mut self, key: GlyphKey) {
        if self.missing_glyphs.contains(&key) {
            return;
        }
        if self.missing_glyphs.len() >= MAX_MISSING_GLYPHS {
            while let Some(oldest) = self.missing_order.pop_front() {
                if self.missing_glyphs.remove(&oldest) {
                    break;
                }
            }
        }
        self.missing_glyphs.insert(key);
        self.missing_order.push_back(key);
    }

    /// Uploads an image to a cached texture and returns its cache key.
    fn ensure_image(
        &mut self,
        source: &Arc<Image>,
        frame: u64,
    ) -> Result<Option<usize>, RenderError> {
        let key = Arc::as_ptr(source) as usize;
        if let Some(entry) = self.images.get(&key, frame) {
            if entry.image.strong_count() > 0 {
                return Ok(Some(key));
            }
            self.images.remove(&key);
        }
        if source.width == 0 || source.height == 0 {
            return Ok(None);
        }
        let max = self.context.device().limits().max_texture_dimension_2d;
        if source.width > max || source.height > max {
            return Err(RenderError::Other(format!(
                "image size {}x{} exceeds max texture dimension {max}",
                source.width, source.height
            )));
        }
        let expected = source.width as usize * source.height as usize * 4;
        if source.data.len() < expected {
            return Ok(None);
        }
        // The image pipeline blends premultiplied alpha and samples the
        // texture directly, so upload premultiplied pixels: bilinear filtering
        // then blends color and coverage together instead of producing dark
        // fringes at transparent edges. `Image` data stays straight-alpha;
        // only the upload converts. An image the creator promised is opaque
        // needs no conversion.
        let pixels = &source.data[..expected];
        let premultiply = !source.is_opaque();
        // Reuse the texture and bind group of a dead image of the same size
        // that this frame did not draw. This keeps a stream of same-size images
        // (video frames) at a small set of rotating textures instead of
        // allocating one per frame.
        //
        // Overwriting the texture is safe because no unsubmitted command reads
        // it: every render call plans, records, and submits its frame before it
        // returns, so earlier frames are already submitted and run before this
        // upload. `take_unused` skips what the current frame drew, and a dead
        // image cannot be drawn later in it.
        debug_assert_eq!(frame, self.frame_index, "uploads belong to this frame");
        let width = source.width;
        let height = source.height;
        let reused = self.images.take_unused(frame, |entry| {
            entry.image.strong_count() == 0 && entry.width == width && entry.height == height
        });
        // Taking over a texture means images of this size keep being replaced,
        // so their upload memory is worth keeping too.
        let streaming = reused.is_some();
        let (texture, bind_group) = match reused {
            Some(entry) => (entry.texture, entry.bind_group),
            None => {
                let device = self.context.device();
                let texture = device.create_texture(&TextureDescriptor {
                    label: Some("rui-render image"),
                    size: Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Rgba8Unorm,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
                let view = texture.create_view(&TextureViewDescriptor::default());
                let bind_group = self
                    .layouts
                    .texture_bind_group(device, &view, &self.sampler);
                (texture, bind_group)
            }
        };
        let uploaded =
            self.staging
                .upload(self.context.queue(), &texture, source, pixels, streaming);
        if !uploaded {
            let pixels = if premultiply {
                let mut owned = pixels.to_vec();
                crate::pipelines::premultiply_rgba8(&mut owned);
                Cow::Owned(owned)
            } else {
                Cow::Borrowed(pixels)
            };
            self.context.queue().write_texture(
                texture.as_image_copy(),
                &pixels,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.images.insert(
            key,
            ImageEntry {
                image: Arc::downgrade(source),
                texture,
                width,
                height,
                bind_group,
            },
            expected.max(IMAGE_ENTRY_BYTES),
            frame,
        );
        Ok(Some(key))
    }

    /// Paints registered surface paint functions into renderer-owned textures.
    ///
    /// Runs at the start of `prepare_frame`, before the UI pass is planned, so
    /// window rendering and headless capture share the behavior without extra
    /// wiring. A surface repaints when its texture is missing, its physical
    /// size (logical rect times scale) changed, or a repaint was requested
    /// through a tracked signal change or `request_surface_repaint`. Textures
    /// whose paint registration was removed are freed. A target larger than
    /// the device texture limit is scaled down uniformly; the drawn rectangle
    /// stays the logical rect and the sampler upscales the texture.
    fn paint_surfaces(&mut self, targets: Vec<(rui_core::scene::SurfaceId, Rect)>, scale: f32) {
        let stale: Vec<rui_core::scene::SurfaceId> = self
            .paint_textures
            .keys()
            .filter(|id| !surface_paint::is_registered(**id))
            .copied()
            .collect();
        for id in stale {
            if let Some(painted) = self.paint_textures.remove(&id)
                && self.surface_registry.holds(id, &painted.texture)
            {
                self.surface_registry.remove(id);
            }
            self.bump_surface(id);
        }
        for (id, rect) in targets {
            if !surface_paint::is_registered(id) {
                continue;
            }
            let requested_width = (rect.size.width.max(0.0) * scale).round().max(1.0);
            let requested_height = (rect.size.height.max(0.0) * scale).round().max(1.0);
            // Scale the paint target down uniformly when it exceeds the device
            // texture limit; the drawn rectangle stays the logical rect and
            // the sampler upscales the texture.
            let max_dimension = self.device().limits().max_texture_dimension_2d;
            let fit = (max_dimension as f32 / requested_width.max(requested_height)).min(1.0);
            let width = ((requested_width * fit).round().max(1.0) as u32).min(max_dimension);
            let height = ((requested_height * fit).round().max(1.0) as u32).min(max_dimension);
            let size_changed = self
                .paint_textures
                .get(&id)
                .is_none_or(|painted| painted.width != width || painted.height != height);
            let requested = surface_paint::take_repaint_request(id);
            if !size_changed && !requested {
                continue;
            }
            // The content changes only when the surface is repainted, is
            // resized, or is removed, so only then does it need a redraw.
            self.bump_surface(id);
            if size_changed {
                let texture = Arc::new(self.device().create_texture(&wgpu::TextureDescriptor {
                    label: Some("surface paint target"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                }));
                if let Err(error) = self.register_surface_texture(id, Arc::clone(&texture)) {
                    eprintln!("surface paint target for {id:?} rejected: {error}");
                    continue;
                }
                self.paint_textures.insert(
                    id,
                    PaintedTexture {
                        texture,
                        width,
                        height,
                    },
                );
            }
            let Some(painted) = self.paint_textures.get(&id) else {
                continue;
            };
            let format = painted.texture.format();
            let view = painted
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let mut encoder =
                self.device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("surface paint"),
                    });
            let result = {
                let mut cx = surface_paint::SurfacePaintCx {
                    device: self.device(),
                    queue: self.queue(),
                    encoder: &mut encoder,
                    target: &view,
                    format,
                    width,
                    height,
                };
                surface_paint::paint_surface(id, &mut cx)
            };
            match result {
                Some(Ok(())) => {
                    self.queue().submit([encoder.finish()]);
                }
                Some(Err(error)) => {
                    eprintln!("surface paint for {id:?} failed: {error}");
                }
                None => {}
            }
        }
    }

    /// Validates the scene and builds all instance bytes and draw runs for a frame.
    fn prepare_frame(
        &mut self,
        scene: &Scene,
        _size: Size,
        width_px: u32,
        height_px: u32,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<FramePlan, RenderError> {
        let frame = self.begin_frame(scene, scale);
        self.prepare_glyphs(scene, scale, frame, text);
        self.loader_frame = frame;
        let pass = PassSize {
            width_px,
            height_px,
        };
        let plan = self.plan_scene(scene, pass, scale, frame, None)?;
        self.finish_frame_plan(frame, true);
        Ok(plan)
    }

    /// Starts a frame: applies completed image loads and paints the surfaces.
    /// Returns the frame index. The glyphs must be prepared before planning.
    fn begin_frame(&mut self, scene: &Scene, scale: f32) -> u64 {
        self.frame_index += 1;
        let frame = self.frame_index;
        if self
            .image_loader
            .process_completions(self.loader_frame, Instant::now())
        {
            // An image became available or failed without a scene change, so
            // the next damage computation must not compare against the last
            // frame's inputs.
            self.images_version += 1;
        }
        self.requested_glyphs.clear();
        self.offscreen.begin_frame(frame);
        self.staging.begin_frame(frame);
        self.surface_bind_groups.clear();
        let contents = surface_paint::SceneContents::of(scene);
        self.scene_surfaces.clear();
        self.scene_surfaces
            .extend(contents.surfaces.iter().map(|(id, _)| *id));
        self.scene_has_backdrop_blur = contents.backdrop_blur;
        self.paint_surfaces(contents.surfaces, scale);
        frame
    }

    /// Uploads the glyph atlas and, after a full plan, advances the caches.
    /// A partial plan leaves the caches untouched: items outside the damage
    /// are not planned, so their entries would look unused, be evicted, or
    /// have their pending image jobs cancelled even though they stay visible.
    fn finish_frame_plan(&mut self, frame: u64, full_plan: bool) {
        if full_plan {
            self.path_cache.evict_before(frame);
            self.svg_cache.evict_before(frame);
            // Evict decoded images first: a texture whose image is gone can
            // never be drawn again and drops in the same frame, even when no
            // further frame comes.
            self.image_loader.finish_frame(frame);
            self.images
                .retain_since(frame, |entry| entry.image.strong_count() > 0);
            self.images.evict_before(frame);
            self.partials_since_full = 0;
        }
        let device = self.context.device().clone();
        let queue = self.context.queue().clone();
        self.atlas.upload(&device, &queue);
        self.rebuild_glyph_bind_groups();
    }

    /// Builds the instance bytes and draw runs for one frame.
    fn plan_scene(
        &mut self,
        scene: &Scene,
        pass: PassSize,
        scale: f32,
        frame: u64,
        damage: Option<&Damage>,
    ) -> Result<FramePlan, RenderError> {
        let mut plan = FramePlan::default();
        // Clip index 0 is always the empty block without rounded clips.
        let _ = plan.push_clip_block(&ClipBlock::default());
        let root_clip = ActiveClip {
            scissor: [0, 0, pass.width_px, pass.height_px],
            rounded: Vec::new(),
            clip_index: 0,
        };
        let mut target_runs = Vec::new();
        let mut target_blurs = Vec::new();
        for layer in scene.layers() {
            self.plan_layer(
                &mut plan,
                layer,
                (0.0, 0.0),
                &root_clip,
                pass,
                scale,
                frame,
                damage,
                &mut target_runs,
                &mut target_blurs,
            )?;
        }
        plan.target_runs = target_runs;
        plan.target_blurs = target_blurs;
        Ok(plan)
    }

    /// Rasterizes every glyph at the scale planning will look it up, so the
    /// atlas stays stable while instances are encoded: a growing atlas repacks
    /// and moves earlier placements, so all inserts happen here. The first
    /// phase caches each layer's own glyphs at the unreduced scale so bounds
    /// are accurate; the second phase applies the quantized step (reduced by
    /// the texture limit) and caches at the final scale. Both phases thread
    /// the same render scale to child layers as planning does.
    fn prepare_glyphs(&mut self, scene: &Scene, scale: f32, frame: u64, text: &mut dyn TextSystem) {
        for layer in scene.layers() {
            self.prepare_layer_glyphs(layer, scale, frame, text, false);
        }
        // A scaled layer can have its scale reduced by the texture limit,
        // including a minified layer. Without one the second phase would look
        // up every glyph again at the same scale.
        if !scene.layers().iter().any(has_scaled_layer) {
            return;
        }
        for layer in scene.layers() {
            self.prepare_layer_glyphs(layer, scale, frame, text, true);
        }
    }

    /// Prepares the glyphs a partial frame plans. Text outside the damage is
    /// not planned, so looking it up every frame would only cost time.
    fn prepare_damaged_glyphs(
        &mut self,
        scene: &Scene,
        damage: &Damage,
        pass: PassSize,
        scale: f32,
        frame: u64,
        text: &mut dyn TextSystem,
    ) {
        // Scaled layers need the second phase of the full preparation.
        if scene.layers().iter().any(has_scaled_layer) {
            self.prepare_glyphs(scene, scale, frame, text);
            return;
        }
        for layer in scene.layers() {
            self.prepare_damaged_layer(layer, damage, (0.0, 0.0), 0, pass, scale, frame, text);
        }
    }

    /// Follows [`Self::plan_layer`] with looser clips, so it covers at least
    /// what planning looks up. A layer planning may draw through a texture of
    /// its own is prepared as a whole.
    #[allow(clippy::too_many_arguments)]
    fn prepare_damaged_layer(
        &mut self,
        layer: &Layer,
        damage: &Damage,
        parent_offset_px: (f32, f32),
        parent_clips: usize,
        pass: PassSize,
        scale: f32,
        frame: u64,
        text: &mut dyn TextSystem,
    ) {
        let clips = parent_clips + layer.clips.len();
        let inline = layer.opacity >= 1.0
            && is_pure_translation(layer.transform)
            && clips <= clip_limit()
            && !layer
                .items
                .iter()
                .any(|item| matches!(item, SceneItem::Blur(blur) if !blur.backdrop));
        let window = [0, 0, pass.width_px, pass.height_px];
        if !inline {
            if DamageFilter::new(damage, scale, parent_offset_px, window)
                .touches_layer(layer, scale)
            {
                self.prepare_layer_glyphs(layer, scale, frame, text, false);
            }
            return;
        }
        let offset_px = (
            parent_offset_px.0 + layer.transform.m31 * scale,
            parent_offset_px.1 + layer.transform.m32 * scale,
        );
        let filter = DamageFilter::new(damage, scale, snap_offset_px(offset_px), window);
        for item in &layer.items {
            match item {
                SceneItem::GlyphRun(run) if filter.touches_item(item, scale) => {
                    for glyph in &run.glyphs {
                        self.ensure_glyph(run, &glyph, scale, frame, text);
                    }
                }
                SceneItem::Layer(child) => self.prepare_damaged_layer(
                    child, damage, offset_px, clips, pass, scale, frame, text,
                ),
                _ => {}
            }
        }
    }

    fn prepare_layer_glyphs(
        &mut self,
        layer: &Layer,
        scale: f32,
        frame: u64,
        text: &mut dyn TextSystem,
        final_scale: bool,
    ) {
        let render_scale = if final_scale {
            let Ok((render_scale, _)) = self.layer_render_scale(layer, scale, frame) else {
                return;
            };
            render_scale
        } else {
            scale * quantize_scale_step(transform_scale(layer.transform))
        };
        for item in &layer.items {
            match item {
                SceneItem::GlyphRun(run) => {
                    for glyph in &run.glyphs {
                        self.ensure_glyph(run, &glyph, render_scale, frame, text);
                    }
                }
                SceneItem::Layer(child) => {
                    self.prepare_layer_glyphs(child, render_scale, frame, text, final_scale);
                }
                _ => {}
            }
        }
    }

    /// Computes the render scale for a layer's offscreen content: the pass
    /// scale times the quantized rasterization step of the layer transform,
    /// reduced so the layer bounds fit the device texture limit and the
    /// offscreen pool's byte budget. Returns the scale and the layer's local
    /// bounds at the unreduced scale.
    fn layer_render_scale(
        &mut self,
        layer: &Layer,
        scale: f32,
        frame: u64,
    ) -> Result<(f32, Option<[f32; 4]>), RenderError> {
        let step0 = quantize_scale_step(transform_scale(layer.transform));
        let render_scale0 = scale * step0;
        let bounds = self.layer_local_bounds(layer, render_scale0, frame)?;
        let Some(bounds) = bounds else {
            return Ok((render_scale0, None));
        };
        let max_texture = self.context.device().limits().max_texture_dimension_2d;
        let align = crate::layers::OFFSCREEN_ALIGN;
        let max_aligned = (max_texture / align * align) as f32;
        let mut step = step0;
        loop {
            let width = bounds[2] - bounds[0];
            let height = bounds[3] - bounds[1];
            let width_px = width * scale * step;
            let height_px = height * scale * step;
            let bytes = f64::from(width_px) * f64::from(height_px) * 4.0;
            if width_px <= max_aligned
                && height_px <= max_aligned
                && bytes <= crate::layers::OFFSCREEN_POOL_BUDGET_BYTES as f64
            {
                break;
            }
            let lower = lower_scale_step(step);
            if lower <= 0.0 || lower == step {
                break;
            }
            step = lower;
        }
        Ok((scale * step, Some(bounds)))
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_layer(
        &mut self,
        plan: &mut FramePlan,
        layer: &Layer,
        parent_offset_px: (f32, f32),
        parent_clip: &ActiveClip,
        pass: PassSize,
        scale: f32,
        frame: u64,
        damage: Option<&Damage>,
        runs_out: &mut Vec<Run>,
        blurs_out: &mut Vec<BlurAttachment>,
    ) -> Result<(), RenderError> {
        let opacity = layer.opacity.clamp(0.0, 1.0);
        if opacity.is_nan() || opacity <= 0.0 {
            return Ok(());
        }
        let clips_offset_px = snap_offset_px(parent_offset_px);
        let Some((clip_scissor, clip_rounded)) =
            layer_clip_in_pass(&layer.clips, scale, pass, clips_offset_px)
        else {
            return Ok(());
        };
        let Some(scissor) = intersect_scissor(parent_clip.scissor, clip_scissor) else {
            return Ok(());
        };
        // A partial frame redraws only the damage; a layer whose clip does not
        // reach it keeps its pixels in the kept picture.
        if let Some(damage) = damage
            && !DamageFilter::new(damage, scale, parent_offset_px, scissor)
                .intersects_scissor(scissor)
        {
            return Ok(());
        }
        // A lone quad cannot overlap anything else in its group, so fading its
        // color equals fading the group and saves an offscreen pass. A border
        // blends over its own fill and still needs the group.
        if opacity < 1.0
            && is_pure_translation(layer.transform)
            && let [SceneItem::Quad(quad)] = layer.items.as_slice()
            && quad.border.is_none()
        {
            let mut faded = layer.clone();
            faded.opacity = 1.0;
            faded.items = vec![SceneItem::Quad(faded_quad(quad, opacity))].into();
            return self.plan_layer(
                plan,
                &faded,
                parent_offset_px,
                parent_clip,
                pass,
                scale,
                frame,
                damage,
                runs_out,
                blurs_out,
            );
        }
        let mut combined_rounded = parent_clip.rounded.clone();
        combined_rounded.extend(clip_rounded.iter().copied());
        // A `blur-*` item blurs the layer's own content, so the layer must be
        // rendered offscreen and blurred before it is composited.
        let own_blur = layer.items.iter().find_map(|item| match item {
            SceneItem::Blur(blur) if !blur.backdrop && blur.radius * scale >= 0.5 => Some(*blur),
            _ => None,
        });
        // A backdrop blur inside an offscreen layer must sample what lies
        // behind the layer in the enclosing pass, so the layer is recorded
        // inline (see `deferred` below). The fast path draws directly into
        // the enclosing pass and needs no deferral.
        let backdrop_blur = layer.items.iter().find_map(|item| match item {
            SceneItem::Blur(blur) if blur.backdrop => Some(*blur),
            _ => None,
        });
        if opacity >= 1.0
            && is_pure_translation(layer.transform)
            && combined_rounded.len() <= clip_limit()
            && own_blur.is_none()
        {
            let layer_offset_px = (
                parent_offset_px.0 + layer.transform.m31 * scale,
                parent_offset_px.1 + layer.transform.m32 * scale,
            );
            let clip_index = if clip_rounded.is_empty() {
                parent_clip.clip_index
            } else {
                plan.push_clip_block(&ClipBlock {
                    shapes: combined_rounded.clone(),
                })
            };
            let active = ActiveClip {
                scissor,
                rounded: combined_rounded,
                clip_index,
            };
            return self.plan_items(
                plan,
                layer,
                layer_offset_px,
                &active,
                pass,
                scale,
                frame,
                damage,
                None,
                runs_out,
                blurs_out,
            );
        }

        // A layer with its own texture is planned fully or not at all: a
        // partial raster would shift the grid the composite samples. The
        // bounds include the blur margin of its own blurs.
        if let Some(damage) = damage
            && !DamageFilter::new(damage, scale, parent_offset_px, scissor)
                .touches_layer(layer, scale)
        {
            return Ok(());
        }
        // Scaled layers render offscreen at a quantized rasterization step so
        // the composite downscales instead of upscaling. The step stays
        // constant within its range, so scale animations do not re-raster.
        let unreduced_render_scale = scale * quantize_scale_step(transform_scale(layer.transform));
        let (render_scale, local_bounds) = self.layer_render_scale(layer, scale, frame)?;
        let Some(local_bounds) = local_bounds else {
            return Ok(());
        };
        let max_texture = self.context.device().limits().max_texture_dimension_2d;
        let align = crate::layers::OFFSCREEN_ALIGN;
        let max_aligned = max_texture / align * align;
        let Some(inverse) = invert_affine(layer.transform) else {
            return Ok(());
        };
        let parent_x0 = (scissor[0] as f32 - parent_offset_px.0) / scale;
        let parent_y0 = (scissor[1] as f32 - parent_offset_px.1) / scale;
        let parent_x1 = ((scissor[0] + scissor[2]) as f32 - parent_offset_px.0) / scale;
        let parent_y1 = ((scissor[1] + scissor[3]) as f32 - parent_offset_px.1) / scale;
        let Some(visible_local) =
            transform_rect_aabb(inverse, parent_x0, parent_y0, parent_x1, parent_y1)
        else {
            return Ok(());
        };
        // Own-layer blurs may bleed past the element bounds, so the crop grows
        // by the blur margin on every side. Bounds were measured at the
        // unreduced scale for glyph preparation; if the texture budget lowered
        // the step, two final-scale pixels of slack keep the final glyph
        // raster from being clipped at the crop edge.
        let blur_margin = own_blur
            .map(|blur| blur_margin_px(blur.radius * render_scale) / render_scale)
            .unwrap_or(0.0);
        let reduction_padding = if render_scale > 0.0 && render_scale < unreduced_render_scale {
            2.0 / render_scale
        } else {
            0.0
        };
        let crop_margin = blur_margin + reduction_padding;
        let min_x = local_bounds[0].max(visible_local[0]) - crop_margin;
        let min_y = local_bounds[1].max(visible_local[1]) - crop_margin;
        let max_x = local_bounds[2].min(visible_local[2]) + crop_margin;
        let max_y = local_bounds[3].min(visible_local[3]) + crop_margin;
        if max_x <= min_x || max_y <= min_y {
            return Ok(());
        }
        let origin_x = (min_x * render_scale).floor();
        let origin_y = (min_y * render_scale).floor();
        let end_x = (max_x * render_scale).ceil();
        let end_y = (max_y * render_scale).ceil();
        if !origin_x.is_finite()
            || !origin_y.is_finite()
            || !end_x.is_finite()
            || !end_y.is_finite()
        {
            return Ok(());
        }
        let raw_width = (end_x - origin_x).max(1.0) as u32;
        let raw_height = (end_y - origin_y).max(1.0) as u32;
        // Clamp to the device texture limit before rounding, so the pooled
        // allocation never exceeds the limit. The scissor already restricts
        // drawing to the visible area; content beyond the clamped texture is
        // simply not rasterized. This only matters for extreme minification
        // transforms where the visible area in local space exceeds the limit.
        let raw_width = raw_width.min(max_aligned);
        let raw_height = raw_height.min(max_aligned);
        let (alloc_w, alloc_h) = rounded_offscreen_size(raw_width, raw_height);
        let origin_logical = (origin_x / render_scale, origin_y / render_scale);
        let content_pass = PassSize {
            width_px: alloc_w,
            height_px: alloc_h,
        };
        let content_clip = ActiveClip {
            scissor: [0, 0, alloc_w, alloc_h],
            rounded: Vec::new(),
            clip_index: 0,
        };
        let content_offset_px = (-origin_x, -origin_y);
        // A backdrop blur in this layer must sample what lies behind the
        // layer in the enclosing pass, not this layer's own texture. Plan
        // the copy out of the enclosing pass and the blur chain here; the
        // content pass draws the chain result into its own slot at the blur
        // item's position, so the blurred backdrop sits at the bottom of the
        // layer's group and fades with the layer's opacity. The layer is
        // recorded inline in the enclosing pass (`deferred` below). The
        // element rect maps through the layer transform; under rotation the
        // axis-aligned bounding box approximates it (documented).
        let mut backdrop_cmd = None;
        let mut backdrop_draw = None;
        if let Some(blur) = backdrop_blur {
            let sigma_px = blur.radius * scale * transform_scale(layer.transform);
            if sigma_px >= 0.5
                && let Some([lx0, ly0, lx1, ly1]) = transform_rect_aabb(
                    layer.transform,
                    blur.rect.origin.x,
                    blur.rect.origin.y,
                    blur.rect.origin.x + blur.rect.size.width,
                    blur.rect.origin.y + blur.rect.size.height,
                )
            {
                let ex0 = lx0 * scale + parent_offset_px.0;
                let ey0 = ly0 * scale + parent_offset_px.1;
                let ex1 = lx1 * scale + parent_offset_px.0;
                let ey1 = ly1 * scale + parent_offset_px.1;
                if ex0.is_finite() && ey0.is_finite() && ex1 > ex0 && ey1 > ey0 {
                    let margin = blur_margin_px(sigma_px);
                    let rx0 = (ex0 - margin).floor().max(scissor[0] as f32).max(0.0);
                    let ry0 = (ey0 - margin).floor().max(scissor[1] as f32).max(0.0);
                    let rx1 = (ex1 + margin)
                        .ceil()
                        .min((scissor[0] + scissor[2]) as f32)
                        .min(pass.width_px as f32);
                    let ry1 = (ey1 + margin)
                        .ceil()
                        .min((scissor[1] + scissor[3]) as f32)
                        .min(pass.height_px as f32);
                    if rx1 > rx0 && ry1 > ry0 {
                        let region_w = ((rx1 - rx0) as u32).min(max_aligned);
                        let region_h = ((ry1 - ry0) as u32).min(max_aligned);
                        let mut next_uniform = plan.blur_uniform_count;
                        let (passes, result_slot, copy_target) = plan_chain(
                            &mut self.offscreen,
                            self.context.device(),
                            &self.layouts,
                            &self.sampler,
                            &mut plan.blur_uniforms,
                            self.blur_uniform_stride,
                            &mut next_uniform,
                            None,
                            region_w,
                            region_h,
                            sigma_px,
                        );
                        plan.blur_uniform_count = next_uniform;
                        if let Some(copy_target) = copy_target {
                            backdrop_cmd = Some(BlurCommand {
                                copy: Some((
                                    [rx0 as u32, ry0 as u32, region_w, region_h],
                                    copy_target,
                                )),
                                passes,
                                result_slot,
                                composite: None,
                            });
                            backdrop_draw = Some(BackdropDraw {
                                result_slot,
                                result_size: (region_w, region_h),
                                region_origin: (rx0, ry0),
                                parent_rect: [ex0, ey0, ex1, ey1],
                            });
                        }
                    }
                }
            }
        }
        let deferred = backdrop_cmd.is_some();
        let mut content_runs = Vec::new();
        let mut content_blurs = Vec::new();
        self.plan_items(
            plan,
            layer,
            content_offset_px,
            &content_clip,
            content_pass,
            render_scale,
            frame,
            None,
            backdrop_draw.as_ref(),
            &mut content_runs,
            &mut content_blurs,
        )?;
        if content_runs.is_empty() && content_blurs.is_empty() {
            return Ok(());
        }
        let slot = self.acquire_offscreen(raw_width, raw_height)?;
        // Blur the layer's own content in place after the content pass; the
        // chain result lands back in the same slot the composite reads.
        let mut post = Vec::new();
        if let Some(blur) = own_blur {
            let mut next_uniform = plan.blur_uniform_count;
            let (passes, result_slot, _) = plan_chain(
                &mut self.offscreen,
                self.context.device(),
                &self.layouts,
                &self.sampler,
                &mut plan.blur_uniforms,
                self.blur_uniform_stride,
                &mut next_uniform,
                Some(slot),
                raw_width,
                raw_height,
                blur.radius * render_scale,
            );
            plan.blur_uniform_count = next_uniform;
            debug_assert_eq!(result_slot, slot);
            post.push(BlurCommand {
                copy: None,
                passes,
                result_slot,
                composite: None,
            });
        }
        let content_index = plan.offscreen.len();
        plan.offscreen.push(OffscreenPlan {
            slot,
            width_px: alloc_w,
            height_px: alloc_h,
            scale: render_scale,
            runs: content_runs,
            blurs: content_blurs,
            post,
            inline: deferred,
            skipped: false,
        });

        let tex_size = (alloc_w as f32 / render_scale, alloc_h as f32 / render_scale);
        let parent_logical = (parent_offset_px.0 / scale, parent_offset_px.1 / scale);
        let affine = layer.transform;
        let mut pass_x = affine.m11 * origin_logical.0
            + affine.m21 * origin_logical.1
            + affine.m31
            + parent_logical.0;
        let mut pass_y = affine.m12 * origin_logical.0
            + affine.m22 * origin_logical.1
            + affine.m32
            + parent_logical.1;
        if is_pure_translation(affine) {
            // Snap pure translations (including inherited ones) so the
            // offscreen texture lands on whole physical pixels and stays sharp.
            pass_x = (pass_x * scale).round() / scale;
            pass_y = (pass_y * scale).round() / scale;
        }
        // The composite writes nothing outside its quad. Saying so lets a
        // partial frame skip the layer when the damage lies elsewhere.
        let region = transformed_quad_pixel_bounds(affine, (pass_x, pass_y), tex_size, scale);
        if combined_rounded.len() <= clip_limit() {
            let scissor = region
                .and_then(|region| {
                    let x0 = (region[0] - 1.0).floor() as u32;
                    let y0 = (region[1] - 1.0).floor() as u32;
                    let x1 = (region[2] + 1.0).ceil() as u32;
                    let y1 = (region[3] + 1.0).ceil() as u32;
                    let size = [x1.saturating_sub(x0), y1.saturating_sub(y0)];
                    intersect_scissor(scissor, [x0, y0, size[0], size[1]])
                })
                .unwrap_or(scissor);
            let clip_index = if combined_rounded.is_empty() {
                0
            } else {
                plan.push_clip_block(&ClipBlock {
                    shapes: combined_rounded,
                })
            };
            let instance =
                composite_instance(affine, (pass_x, pass_y), opacity, tex_size, clip_index);
            let start = plan.composite_count;
            instance.encode(&mut plan.composites);
            plan.composite_count += 1;
            if let Some(cmd) = backdrop_cmd {
                // Record the copy out of the enclosing pass and this layer's
                // content pass right before the composite run.
                blurs_out.push(BlurAttachment {
                    at: runs_out.len(),
                    cmd,
                    then: vec![content_index],
                });
            }
            push_run_barrier(
                runs_out,
                blurs_out,
                Kind::Composite,
                start,
                1,
                Some(TextureRef::Composite(slot)),
                scissor,
            );
            return Ok(());
        }

        // More than eight rounded clips: resolve them through an offscreen chain
        // in parent pass space, split into chunks of at most eight shapes.
        let Some(region) = region else {
            return Ok(());
        };
        let region_x0 = (region[0].floor() as i64).max(scissor[0] as i64);
        let region_y0 = (region[1].floor() as i64).max(scissor[1] as i64);
        let region_x1 = (region[2].ceil() as i64)
            .min(scissor[0] as i64 + scissor[2] as i64)
            .min(pass.width_px as i64);
        let region_y1 = (region[3].ceil() as i64)
            .min(scissor[1] as i64 + scissor[3] as i64)
            .min(pass.height_px as i64);
        if region_x1 <= region_x0 || region_y1 <= region_y0 {
            return Ok(());
        }
        let region_origin = (region_x0 as u32, region_y0 as u32);
        let raw_region_w = (region_x1 - region_x0) as u32;
        let raw_region_h = (region_y1 - region_y0) as u32;
        // Clamp before rounding so the pooled allocation never exceeds the
        // device texture limit.
        let align = crate::layers::OFFSCREEN_ALIGN;
        let max_aligned = max_texture / align * align;
        let raw_region_w = raw_region_w.min(max_aligned);
        let raw_region_h = raw_region_h.min(max_aligned);
        let (region_alloc_w, region_alloc_h) = rounded_offscreen_size(raw_region_w, raw_region_h);
        let region_logical = (
            region_origin.0 as f32 / scale,
            region_origin.1 as f32 / scale,
        );
        let rel_x0 = (scissor[0] as i64 - region_x0).max(0);
        let rel_y0 = (scissor[1] as i64 - region_y0).max(0);
        let rel_x1 = (scissor[0] as i64 + scissor[2] as i64 - region_x0).min(region_alloc_w as i64);
        let rel_y1 = (scissor[1] as i64 + scissor[3] as i64 - region_y0).min(region_alloc_h as i64);
        if rel_x1 <= rel_x0 || rel_y1 <= rel_y0 {
            return Ok(());
        }
        let rel_scissor = [
            rel_x0 as u32,
            rel_y0 as u32,
            (rel_x1 - rel_x0) as u32,
            (rel_y1 - rel_y0) as u32,
        ];
        let region_size = (region_alloc_w as f32 / scale, region_alloc_h as f32 / scale);
        let chunks: Vec<Vec<ClipShape>> = combined_rounded
            .chunks(clip_limit().max(1))
            .map(|chunk| chunk.to_vec())
            .collect();
        let chunk_count = chunks.len();
        let shift_shapes = |shapes: &[ClipShape]| -> Vec<ClipShape> {
            shapes
                .iter()
                .map(|shape| ClipShape {
                    rect: [
                        shape.rect[0] - region_logical.0,
                        shape.rect[1] - region_logical.1,
                        shape.rect[2],
                        shape.rect[3],
                    ],
                    radii: shape.radii,
                })
                .collect()
        };
        let first_clip = plan.push_clip_block(&ClipBlock {
            shapes: shift_shapes(&chunks[0]),
        });
        let first = composite_instance(
            affine,
            (pass_x - region_logical.0, pass_y - region_logical.1),
            opacity,
            tex_size,
            first_clip,
        );
        let first_start = plan.composite_count;
        first.encode(&mut plan.composites);
        plan.composite_count += 1;
        let first_slot = self.acquire_offscreen(raw_region_w, raw_region_h)?;
        let mut chain_plans = vec![OffscreenPlan {
            slot: first_slot,
            width_px: region_alloc_w,
            height_px: region_alloc_h,
            scale,
            runs: vec![Run {
                kind: Kind::Composite,
                start: first_start,
                count: 1,
                texture: Some(TextureRef::Composite(slot)),
                scissor: rel_scissor,
            }],
            blurs: Vec::new(),
            post: Vec::new(),
            inline: false,
            skipped: false,
        }];
        let mut previous_slot = first_slot;
        for chunk in &chunks[1..chunk_count - 1] {
            let clip_index = plan.push_clip_block(&ClipBlock {
                shapes: shift_shapes(chunk),
            });
            let instance =
                composite_instance(Affine::IDENTITY, (0.0, 0.0), 1.0, region_size, clip_index);
            let start = plan.composite_count;
            instance.encode(&mut plan.composites);
            plan.composite_count += 1;
            let next_slot = self.acquire_offscreen(raw_region_w, raw_region_h)?;
            chain_plans.push(OffscreenPlan {
                slot: next_slot,
                width_px: region_alloc_w,
                height_px: region_alloc_h,
                scale,
                runs: vec![Run {
                    kind: Kind::Composite,
                    start,
                    count: 1,
                    texture: Some(TextureRef::Composite(previous_slot)),
                    scissor: rel_scissor,
                }],
                blurs: Vec::new(),
                post: Vec::new(),
                inline: false,
                skipped: false,
            });
            previous_slot = next_slot;
        }
        let last_clip = plan.push_clip_block(&ClipBlock {
            shapes: chunks[chunk_count - 1].clone(),
        });
        let last = composite_instance(
            Affine::IDENTITY,
            region_logical,
            1.0,
            region_size,
            last_clip,
        );
        let last_start = plan.composite_count;
        last.encode(&mut plan.composites);
        plan.composite_count += 1;
        let chain_start = plan.offscreen.len();
        if let Some(cmd) = backdrop_cmd {
            // The chain samples this layer's slot, so it records inline right
            // after the content pass, before the final composite run.
            let mut then = vec![content_index];
            then.extend(chain_start..chain_start + chain_plans.len());
            blurs_out.push(BlurAttachment {
                at: runs_out.len(),
                cmd,
                then,
            });
        }
        for mut chain in chain_plans {
            chain.inline = deferred;
            plan.offscreen.push(chain);
        }
        push_run_barrier(
            runs_out,
            blurs_out,
            Kind::Composite,
            last_start,
            1,
            Some(TextureRef::Composite(previous_slot)),
            scissor,
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_items(
        &mut self,
        plan: &mut FramePlan,
        layer: &Layer,
        local_offset_px: (f32, f32),
        clip: &ActiveClip,
        pass: PassSize,
        scale: f32,
        frame: u64,
        damage: Option<&Damage>,
        backdrop: Option<&BackdropDraw>,
        runs_out: &mut Vec<Run>,
        blurs_out: &mut Vec<BlurAttachment>,
    ) -> Result<(), RenderError> {
        let snapped = snap_offset_px(local_offset_px);
        let offset = (snapped.0 / scale, snapped.1 / scale);
        let filter = damage.map(|damage| DamageFilter::new(damage, scale, snapped, clip.scissor));
        for item in &layer.items {
            // Child layers test their own bounds in plan_layer; every other
            // item is skipped when its conservative bounds miss the damage.
            if let Some(filter) = filter
                && !matches!(item, SceneItem::Layer(_))
                && !filter.touches_item(item, scale)
            {
                continue;
            }
            match item {
                SceneItem::Quad(quad) => {
                    let instance = quad_instance(quad, clip.clip_index, offset);
                    let start = plan.quad_count;
                    instance.encode(&mut plan.quads);
                    plan.quad_count += 1;
                    push_run_barrier(
                        runs_out,
                        blurs_out,
                        Kind::Quad,
                        start,
                        1,
                        None,
                        clip.scissor,
                    );
                }
                SceneItem::Shadow(shadow) => {
                    let Some(instance) = shadow_instance(shadow, scale, clip.clip_index, offset)
                    else {
                        continue;
                    };
                    let start = plan.shadow_count;
                    instance.encode(&mut plan.shadows);
                    plan.shadow_count += 1;
                    push_run_barrier(
                        runs_out,
                        blurs_out,
                        Kind::Shadow,
                        start,
                        1,
                        None,
                        clip.scissor,
                    );
                }
                SceneItem::GlyphRun(run) => {
                    let size_px = run.font_size * scale;
                    if size_px <= 0.0 {
                        continue;
                    }
                    let color = rgba_array(run.color);
                    for glyph in &run.glyphs {
                        let pen_x_key = glyph.x * scale;
                        let level = subpixel_level(pen_x_key);
                        let key = GlyphKey::new(run.font, size_px, glyph.glyph_id, level);
                        let Some(placement) = self.atlas.lookup(&key, frame) else {
                            continue;
                        };
                        let region = placement.region;
                        if region.width == 0 || region.height == 0 {
                            continue;
                        }
                        let glyph_x_px = pen_x_key.floor() + snapped.0 + placement.left as f32;
                        let baseline_y_px = (glyph.y * scale).round() + snapped.1;
                        let page_width = placement.page_width as f32;
                        let page_height = placement.page_height as f32;
                        let instance = GlyphInstance {
                            rect: [
                                glyph_x_px,
                                baseline_y_px + placement.top as f32,
                                region.width as f32,
                                region.height as f32,
                            ],
                            uv: [
                                region.x as f32 / page_width,
                                region.y as f32 / page_height,
                                (region.x + region.width) as f32 / page_width,
                                (region.y + region.height) as f32 / page_height,
                            ],
                            color,
                            clip_index: clip.clip_index,
                        };
                        match placement.kind {
                            AtlasKind::Grayscale => {
                                let start = plan.glyph_gray_count;
                                instance.encode(&mut plan.glyph_gray);
                                plan.glyph_gray_count += 1;
                                push_run_barrier(
                                    runs_out,
                                    blurs_out,
                                    Kind::GlyphGray,
                                    start,
                                    1,
                                    Some(TextureRef::GrayAtlas(placement.page)),
                                    clip.scissor,
                                );
                            }
                            AtlasKind::Color => {
                                let start = plan.glyph_color_count;
                                instance.encode(&mut plan.glyph_color);
                                plan.glyph_color_count += 1;
                                push_run_barrier(
                                    runs_out,
                                    blurs_out,
                                    Kind::GlyphColor,
                                    start,
                                    1,
                                    Some(TextureRef::ColorAtlas(placement.page)),
                                    clip.scissor,
                                );
                            }
                        }
                    }
                }
                SceneItem::Image(image) => {
                    let now = Instant::now();
                    let source = match &image.source {
                        ImageSource::Rgba(source) => {
                            set_image_load_state(&image.source, ImageLoadState::Loaded);
                            Arc::clone(source)
                        }
                        ImageSource::Svg(svg_source) => {
                            let Some(img) = self.rasterize_svg_for_scene(
                                &image.source,
                                svg_source,
                                image,
                                scale,
                                frame,
                            ) else {
                                continue;
                            };
                            img
                        }
                        ImageSource::File(path) => {
                            let outcome = self.image_loader.load_file(path, self.loader_frame, now);
                            match outcome {
                                ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(img)) => {
                                    set_image_load_state(&image.source, ImageLoadState::Loaded);
                                    img
                                }
                                ImageLoadOutcome::Loaded(ImageLoadResult::Svg(svg_text)) => {
                                    match self.rasterize_svg_for_scene(
                                        &image.source,
                                        &svg_text,
                                        image,
                                        scale,
                                        frame,
                                    ) {
                                        Some(img) => img,
                                        None => continue,
                                    }
                                }
                                ImageLoadOutcome::Loaded(ImageLoadResult::Failed)
                                | ImageLoadOutcome::Failed => {
                                    set_image_load_state(&image.source, ImageLoadState::Failed);
                                    continue;
                                }
                                ImageLoadOutcome::Pending => {
                                    set_image_load_state(&image.source, ImageLoadState::Loading);
                                    continue;
                                }
                            }
                        }
                        ImageSource::Encoded(encoded) => {
                            let outcome =
                                self.image_loader
                                    .load_encoded(encoded, self.loader_frame, now);
                            match outcome {
                                ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(img)) => {
                                    set_image_load_state(&image.source, ImageLoadState::Loaded);
                                    img
                                }
                                ImageLoadOutcome::Loaded(ImageLoadResult::Svg(svg_text)) => {
                                    match self.rasterize_svg_for_scene(
                                        &image.source,
                                        &svg_text,
                                        image,
                                        scale,
                                        frame,
                                    ) {
                                        Some(img) => img,
                                        None => continue,
                                    }
                                }
                                ImageLoadOutcome::Loaded(ImageLoadResult::Failed)
                                | ImageLoadOutcome::Failed => {
                                    set_image_load_state(&image.source, ImageLoadState::Failed);
                                    continue;
                                }
                                ImageLoadOutcome::Pending => {
                                    set_image_load_state(&image.source, ImageLoadState::Loading);
                                    continue;
                                }
                            }
                        }
                    };
                    let Some(key) = self.ensure_image(&source, frame)? else {
                        continue;
                    };
                    let instance = image_instance(image, &source, clip.clip_index, offset);
                    let start = plan.image_count;
                    instance.encode(&mut plan.images);
                    plan.image_count += 1;
                    push_run_barrier(
                        runs_out,
                        blurs_out,
                        Kind::Image,
                        start,
                        1,
                        Some(TextureRef::Image(key)),
                        clip.scissor,
                    );
                }
                SceneItem::Path(path) => {
                    // Visible region in path pixel space (commands times
                    // `scale`): the pass scissor minus the snapped offset.
                    let visible = [
                        clip.scissor[0] as f32 - snapped.0,
                        clip.scissor[1] as f32 - snapped.1,
                        (clip.scissor[0] + clip.scissor[2]) as f32 - snapped.0,
                        (clip.scissor[1] + clip.scissor[3]) as f32 - snapped.1,
                    ];
                    let Some(raster) = plan_path_raster(path, scale, visible) else {
                        continue;
                    };
                    let image = match self.path_cache.get(raster.key, frame) {
                        Some(entry) => Arc::clone(&entry.image),
                        None => {
                            let Some(entry) = rasterize_path(path, &raster) else {
                                continue;
                            };
                            let image = Arc::clone(&entry.image);
                            self.path_cache.insert(raster.key, entry, frame);
                            image
                        }
                    };
                    let Some(tex_key) = self.ensure_image(&image, frame)? else {
                        continue;
                    };
                    // Draw the rasterized path at its bounds origin.
                    let path_image = ImagePrimitive {
                        rect: Rect::new(
                            raster.origin_x + offset.0,
                            raster.origin_y + offset.1,
                            image.width as f32 / scale,
                            image.height as f32 / scale,
                        ),
                        radii: rui_core::geom::Corners::ZERO,
                        source: ImageSource::Rgba(Arc::clone(&image)),
                        fit: rui_style::ObjectFit::Fill,
                        tint: None,
                    };
                    let instance = image_instance(&path_image, &image, clip.clip_index, (0.0, 0.0));
                    let start = plan.image_count;
                    instance.encode(&mut plan.images);
                    plan.image_count += 1;
                    push_run_barrier(
                        runs_out,
                        blurs_out,
                        Kind::Image,
                        start,
                        1,
                        Some(TextureRef::Image(tex_key)),
                        clip.scissor,
                    );
                }
                SceneItem::Surface(surface) => {
                    let Some((bind_group, tex_width, tex_height)) =
                        self.surface_registry.get(surface.id, frame)
                    else {
                        // Surface not registered; skip drawing.
                        continue;
                    };
                    let bind_group = bind_group.clone();
                    let instance =
                        surface_instance(surface, tex_width, tex_height, clip.clip_index, offset);
                    let start = plan.image_count;
                    instance.encode(&mut plan.images);
                    plan.image_count += 1;
                    // Store the bind group key for the draw phase.
                    let key = surface.id.0 as usize;
                    self.surface_bind_groups.insert(key, bind_group);
                    push_run_barrier(
                        runs_out,
                        blurs_out,
                        Kind::Image,
                        start,
                        1,
                        Some(TextureRef::Surface(key)),
                        clip.scissor,
                    );
                }
                SceneItem::Blur(blur) => {
                    if blur.backdrop {
                        match backdrop {
                            Some(draw) => self.plan_backdrop_draw(
                                plan,
                                blur,
                                draw,
                                offset,
                                clip,
                                pass,
                                scale,
                                runs_out.len(),
                                blurs_out,
                            ),
                            None => self.plan_backdrop_blur(
                                plan,
                                blur,
                                offset,
                                clip,
                                pass,
                                scale,
                                runs_out.len(),
                                blurs_out,
                            ),
                        }
                    }
                    // Own-layer blurs are handled when planning the layer.
                    continue;
                }
                SceneItem::Layer(child) => {
                    self.plan_layer(
                        plan,
                        child,
                        local_offset_px,
                        clip,
                        pass,
                        scale,
                        frame,
                        damage,
                        runs_out,
                        blurs_out,
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Plans a backdrop blur: copies the region behind the element out of the
    /// current pass, blurs it in a chain, and attaches the command that
    /// composites the result back with the rounded element shape as mask.
    #[allow(clippy::too_many_arguments)]
    fn plan_backdrop_blur(
        &mut self,
        plan: &mut FramePlan,
        blur: &rui_core::scene::Blur,
        offset: (f32, f32),
        clip: &ActiveClip,
        pass: PassSize,
        scale: f32,
        runs_len: usize,
        blurs_out: &mut Vec<BlurAttachment>,
    ) {
        let sigma_px = blur.radius * scale;
        if sigma_px < 0.5 {
            return;
        }
        // Element rect in pass pixels.
        let ex0 = (blur.rect.origin.x + offset.0) * scale;
        let ey0 = (blur.rect.origin.y + offset.1) * scale;
        let ex1 = ex0 + blur.rect.size.width * scale;
        let ey1 = ey0 + blur.rect.size.height * scale;
        if !ex0.is_finite()
            || !ey0.is_finite()
            || !ex1.is_finite()
            || !ey1.is_finite()
            || ex1 <= ex0
            || ey1 <= ey0
        {
            return;
        }
        // Copy region: element rect plus the blur margin, clamped to the pass
        // and the active scissor.
        let margin = blur_margin_px(sigma_px);
        let scissor_x0 = clip.scissor[0] as f32;
        let scissor_y0 = clip.scissor[1] as f32;
        let scissor_x1 = scissor_x0 + clip.scissor[2] as f32;
        let scissor_y1 = scissor_y0 + clip.scissor[3] as f32;
        let rx0 = (ex0 - margin).floor().max(scissor_x0).max(0.0);
        let ry0 = (ey0 - margin).floor().max(scissor_y0).max(0.0);
        let rx1 = (ex1 + margin)
            .ceil()
            .min(scissor_x1)
            .min(pass.width_px as f32);
        let ry1 = (ey1 + margin)
            .ceil()
            .min(scissor_y1)
            .min(pass.height_px as f32);
        if rx1 <= rx0 || ry1 <= ry0 {
            return;
        }
        // Clamp before rounding so the pooled allocation never exceeds the
        // device texture limit.
        let max_texture = self.context.device().limits().max_texture_dimension_2d;
        let align = crate::layers::OFFSCREEN_ALIGN;
        let max_aligned = max_texture / align * align;
        let region_w = ((rx1 - rx0) as u32).min(max_aligned);
        let region_h = ((ry1 - ry0) as u32).min(max_aligned);
        let mut next_uniform = plan.blur_uniform_count;
        let (passes, result_slot, copy_target) = plan_chain(
            &mut self.offscreen,
            self.context.device(),
            &self.layouts,
            &self.sampler,
            &mut plan.blur_uniforms,
            self.blur_uniform_stride,
            &mut next_uniform,
            None,
            region_w,
            region_h,
            sigma_px,
        );
        let Some(copy_target) = copy_target else {
            return;
        };
        // Composite the blurred region back over the element rect, masked by
        // the rounded element shape. UVs address the aligned pool texture.
        let (alloc_w, alloc_h) = rounded_offscreen_size(region_w, region_h);
        let uv = [
            (ex0 - rx0) / alloc_w as f32,
            (ey0 - ry0) / alloc_h as f32,
            (ex1 - rx0) / alloc_w as f32,
            (ey1 - ry0) / alloc_h as f32,
        ];
        let radii = clamp_radii(blur.radii, blur.rect.size.width, blur.rect.size.height);
        let radii_px = [
            radii[0] * scale,
            radii[1] * scale,
            radii[2] * scale,
            radii[3] * scale,
        ];
        let element = [ex0, ey0, ex1 - ex0, ey1 - ey0];
        let uniform = composite_uniform(
            uv,
            element,
            [pass.width_px as f32, pass.height_px as f32],
            element,
            radii_px,
            texel_clamp_uv(region_w, region_h),
        );
        let uniform_slot = push_uniform(
            &mut plan.blur_uniforms,
            self.blur_uniform_stride,
            &mut next_uniform,
            &uniform,
        );
        plan.blur_uniform_count = next_uniform;
        blurs_out.push(BlurAttachment {
            at: runs_len,
            cmd: BlurCommand {
                copy: Some(([rx0 as u32, ry0 as u32, region_w, region_h], copy_target)),
                passes,
                result_slot,
                composite: Some(BlurComposite {
                    uniform_slot,
                    scissor: clip.scissor,
                }),
            },
            then: Vec::new(),
        });
    }

    /// Plans the draw of a pre-blurred backdrop into this pass's own slot.
    ///
    /// Used for offscreen layers with a backdrop blur: the chain result was
    /// copied out of the enclosing pass (see [`Self::plan_layer`]), and this
    /// command draws it into the layer's slot at the blur item's position,
    /// masked by the element's rounded box in the layer's local space. The
    /// layer composite then applies the transform and opacity to the whole
    /// group, so the backdrop fades with the element like in CSS. The UV to
    /// destination mapping is linear per axis, which is exact for
    /// translation and scale; under rotation the enclosing-side rect is the
    /// transformed bounding box, so the sampled image does not rotate.
    #[allow(clippy::too_many_arguments)]
    fn plan_backdrop_draw(
        &mut self,
        plan: &mut FramePlan,
        blur: &rui_core::scene::Blur,
        draw: &BackdropDraw,
        offset: (f32, f32),
        clip: &ActiveClip,
        pass: PassSize,
        scale: f32,
        runs_len: usize,
        blurs_out: &mut Vec<BlurAttachment>,
    ) {
        // Element rect in this pass's pixels.
        let ex0 = (blur.rect.origin.x + offset.0) * scale;
        let ey0 = (blur.rect.origin.y + offset.1) * scale;
        let ex1 = ex0 + blur.rect.size.width * scale;
        let ey1 = ey0 + blur.rect.size.height * scale;
        if !ex0.is_finite()
            || !ey0.is_finite()
            || !ex1.is_finite()
            || !ey1.is_finite()
            || ex1 <= ex0
            || ey1 <= ey0
        {
            return;
        }
        // Source UV rect within the chain result: the element's rect in the
        // enclosing pass, mapped onto the aligned pool texture.
        let (alloc_w, alloc_h) = rounded_offscreen_size(draw.result_size.0, draw.result_size.1);
        let uv = [
            (draw.parent_rect[0] - draw.region_origin.0) / alloc_w as f32,
            (draw.parent_rect[1] - draw.region_origin.1) / alloc_h as f32,
            (draw.parent_rect[2] - draw.region_origin.0) / alloc_w as f32,
            (draw.parent_rect[3] - draw.region_origin.1) / alloc_h as f32,
        ];
        let radii = clamp_radii(blur.radii, blur.rect.size.width, blur.rect.size.height);
        let radii_px = [
            radii[0] * scale,
            radii[1] * scale,
            radii[2] * scale,
            radii[3] * scale,
        ];
        let element = [ex0, ey0, ex1 - ex0, ey1 - ey0];
        let uniform = composite_uniform(
            uv,
            element,
            [pass.width_px as f32, pass.height_px as f32],
            element,
            radii_px,
            texel_clamp_uv(draw.result_size.0, draw.result_size.1),
        );
        let mut next_uniform = plan.blur_uniform_count;
        let uniform_slot = push_uniform(
            &mut plan.blur_uniforms,
            self.blur_uniform_stride,
            &mut next_uniform,
            &uniform,
        );
        plan.blur_uniform_count = next_uniform;
        blurs_out.push(BlurAttachment {
            at: runs_len,
            cmd: BlurCommand {
                copy: None,
                passes: Vec::new(),
                result_slot: draw.result_slot,
                composite: Some(BlurComposite {
                    uniform_slot,
                    scissor: clip.scissor,
                }),
            },
            then: Vec::new(),
        });
    }

    fn layer_local_bounds(
        &mut self,
        layer: &Layer,
        scale: f32,
        frame: u64,
    ) -> Result<Option<[f32; 4]>, RenderError> {
        let mut bounds = None;
        for item in &layer.items {
            let item_bounds = match item {
                SceneItem::Quad(quad) => rect_bounds(
                    quad.rect.origin.x,
                    quad.rect.origin.y,
                    quad.rect.size.width,
                    quad.rect.size.height,
                ),
                SceneItem::Image(image) => rect_bounds(
                    image.rect.origin.x,
                    image.rect.origin.y,
                    image.rect.size.width,
                    image.rect.size.height,
                ),
                SceneItem::Shadow(shadow) => shadow_instance(shadow, scale, 0, (0.0, 0.0))
                    .and_then(|instance| {
                        let [x, y, width, height] = instance.bounds;
                        rect_bounds(x, y, width, height)
                    }),
                SceneItem::GlyphRun(run) => self.glyph_run_bounds(run, scale, frame),
                SceneItem::Layer(child) => {
                    let opacity = child.opacity.clamp(0.0, 1.0);
                    if opacity.is_nan() || opacity <= 0.0 {
                        None
                    } else if let Some(child_bounds) = self.layer_local_bounds(
                        child,
                        scale * quantize_scale_step(transform_scale(child.transform)),
                        frame,
                    )? {
                        transform_rect_aabb(
                            child.transform,
                            child_bounds[0],
                            child_bounds[1],
                            child_bounds[2],
                            child_bounds[3],
                        )
                    } else {
                        None
                    }
                }
                SceneItem::Path(path) => {
                    // Command bounds padded for the stroke; the padding is
                    // added before the emptiness check so a lone horizontal
                    // or vertical line with a stroke still has bounds.
                    command_bounds(&path.commands).and_then(|raw| {
                        let pad = path.stroke.as_ref().map(stroke_pad).unwrap_or(0.0);
                        pad_bounds(raw, pad)
                    })
                }
                SceneItem::Surface(surface) => rect_bounds(
                    surface.rect.origin.x,
                    surface.rect.origin.y,
                    surface.rect.size.width,
                    surface.rect.size.height,
                ),
                SceneItem::Blur(blur) => rect_bounds(
                    blur.rect.origin.x,
                    blur.rect.origin.y,
                    blur.rect.size.width,
                    blur.rect.size.height,
                ),
            };
            if let Some(item_bounds) = item_bounds
                && item_bounds[2] > item_bounds[0]
                && item_bounds[3] > item_bounds[1]
            {
                bounds = Some(match bounds {
                    Some(existing) => union_bounds(existing, item_bounds),
                    None => item_bounds,
                });
            }
        }
        Ok(bounds)
    }

    fn glyph_run_bounds(
        &mut self,
        run: &rui_core::scene::GlyphRun,
        scale: f32,
        frame: u64,
    ) -> Option<[f32; 4]> {
        if scale <= 0.0 {
            return None;
        }
        let size_px = run.font_size * scale;
        if size_px <= 0.0 {
            return None;
        }
        let mut bounds = None;
        for glyph in &run.glyphs {
            let pen_x_px = glyph.x * scale;
            let level = subpixel_level(pen_x_px);
            let key = GlyphKey::new(run.font, size_px, glyph.glyph_id, level);
            let Some(placement) = self.atlas.lookup(&key, frame) else {
                continue;
            };
            let region = placement.region;
            if region.width == 0 || region.height == 0 {
                continue;
            }
            let x_px = pen_x_px.floor() + placement.left as f32;
            let y_px = (glyph.y * scale).round() + placement.top as f32;
            let glyph_bounds = [
                x_px / scale,
                y_px / scale,
                (x_px + region.width as f32) / scale,
                (y_px + region.height as f32) / scale,
            ];
            bounds = Some(match bounds {
                Some(existing) => union_bounds(existing, glyph_bounds),
                None => glyph_bounds,
            });
        }
        bounds
    }

    fn acquire_offscreen(&mut self, width: u32, height: u32) -> Result<usize, RenderError> {
        let device = self.context.device().clone();
        Ok(self
            .offscreen
            .acquire(&device, &self.layouts, &self.sampler, width, height))
    }

    /// Writes the frame uniforms, clip blocks, and instance buffers to the GPU
    /// and rebuilds the scene bind groups for the frame.
    fn upload_plan(&mut self, plan: &FramePlan, width_px: u32, height_px: u32, scale: f32) {
        let device = self.context.device().clone();
        let queue = self.context.queue().clone();
        let slots = 1 + plan.offscreen.len();
        let needed = self.frame_slot_stride * slots as u64;
        if self.frame_buffer_capacity < needed {
            let capacity = needed.next_power_of_two().max(self.frame_slot_stride);
            self.frame_buffer = device.create_buffer(&BufferDescriptor {
                label: Some("rui-render frame uniform"),
                size: capacity,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.frame_buffer_capacity = capacity;
            self.frame_slots.clear();
            self.frame_bind_group = self.layouts.frame_bind_group(&device, &self.frame_buffer);
        }
        // Every write costs a staging buffer, and most frames keep their sizes.
        let window = encode_frame_uniform(width_px, height_px, scale);
        if self.frame_slots.store(0, window) {
            queue.write_buffer(&self.frame_buffer, 0, &window);
        }
        for (index, offscreen) in plan.offscreen.iter().enumerate() {
            let value =
                encode_frame_uniform(offscreen.width_px, offscreen.height_px, offscreen.scale);
            if self.frame_slots.store(index + 1, value) {
                let offset = self.frame_slot_stride * (index as u64 + 1);
                queue.write_buffer(&self.frame_buffer, offset, &value);
            }
        }
        let blur_needed = self.blur_uniform_stride * u64::from(plan.blur_uniform_count.max(1));
        if self.blur_uniform_capacity < blur_needed {
            let capacity = blur_needed
                .next_power_of_two()
                .max(self.blur_uniform_stride);
            self.blur_uniform_buffer = device.create_buffer(&BufferDescriptor {
                label: Some("rui-render blur uniforms"),
                size: capacity,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.blur_uniform_capacity = capacity;
            self.blur_uniform_bind_group = create_blur_uniform_bind_group(
                &device,
                self.blur_pipelines.uniform_layout(),
                &self.blur_uniform_buffer,
            );
        }
        if !plan.blur_uniforms.is_empty() {
            queue.write_buffer(&self.blur_uniform_buffer, 0, &plan.blur_uniforms);
        }
        let staging = &mut self.upload_staging;
        let mut recreated = false;
        recreated |=
            self.buffers
                .clips
                .write(&device, &queue, staging, "rui-render clips", &plan.clips);
        recreated |=
            self.buffers
                .quads
                .write(&device, &queue, staging, "rui-render quads", &plan.quads);
        recreated |= self.buffers.shadows.write(
            &device,
            &queue,
            staging,
            "rui-render shadows",
            &plan.shadows,
        );
        recreated |= self.buffers.glyph_gray.write(
            &device,
            &queue,
            staging,
            "rui-render glyph gray",
            &plan.glyph_gray,
        );
        recreated |= self.buffers.glyph_color.write(
            &device,
            &queue,
            staging,
            "rui-render glyph color",
            &plan.glyph_color,
        );
        recreated |=
            self.buffers
                .images
                .write(&device, &queue, staging, "rui-render images", &plan.images);
        recreated |= self.buffers.composites.write(
            &device,
            &queue,
            staging,
            "rui-render composites",
            &plan.composites,
        );

        if !recreated {
            return;
        }
        self.scene_bind_groups = SceneBindGroups::default();
        let Some(clips) = self.buffers.clips.buffer() else {
            return;
        };
        let kinds: [(Kind, &PersistentBuffer); 6] = [
            (Kind::Quad, &self.buffers.quads),
            (Kind::Shadow, &self.buffers.shadows),
            (Kind::GlyphGray, &self.buffers.glyph_gray),
            (Kind::GlyphColor, &self.buffers.glyph_color),
            (Kind::Image, &self.buffers.images),
            (Kind::Composite, &self.buffers.composites),
        ];
        for (kind, buffer) in kinds {
            let Some(instances) = buffer.buffer() else {
                continue;
            };
            let group = self.layouts.scene_bind_group(&device, instances, clips);
            self.scene_bind_groups.set(kind, Some(group));
        }
    }

    /// Submits the uploads of a frame that is not drawn.
    ///
    /// wgpu keeps the staging buffers of queue writes until the next submit, so
    /// a covered window that keeps requesting frames would pile them up until
    /// the GPU runs out of memory.
    fn flush_uploads(&mut self) {
        self.submit_frame(None);
    }

    /// Submits the instance uploads of the frame followed by its commands.
    fn submit_frame(&mut self, encoder: Option<wgpu::CommandEncoder>) {
        let uploads = self.upload_staging.take(self.context.device());
        let frame = encoder.map(wgpu::CommandEncoder::finish);
        self.context
            .queue()
            .submit(uploads.into_iter().chain(frame));
    }

    /// Encodes all offscreen layer passes followed by the target pass.
    fn record(
        &self,
        encoder: &mut CommandEncoder,
        plan: &FramePlan,
        target_view: &TextureView,
        target_texture: &wgpu::Texture,
        target_format: TextureFormat,
    ) {
        self.frame_pass_count.set(0);
        for index in 0..plan.offscreen.len() {
            if plan.offscreen[index].skipped {
                continue;
            }
            if plan.offscreen[index].inline {
                // Recorded inline through a blur attachment of the enclosing
                // pass, after that pass's earlier draws.
                continue;
            }
            self.record_offscreen_plan(encoder, plan, index);
        }
        self.record_pass_ops(
            encoder,
            plan,
            &plan.target_runs,
            &plan.target_blurs,
            target_view,
            target_texture,
            target_format,
            0,
            "rui-render target",
        );
    }

    /// Records one offscreen pass and its own-layer blur chains.
    fn record_offscreen_plan(&self, encoder: &mut CommandEncoder, plan: &FramePlan, index: usize) {
        let offscreen = &plan.offscreen[index];
        let Some(slot) = self.offscreen.get(offscreen.slot) else {
            return;
        };
        self.record_pass_ops(
            encoder,
            plan,
            &offscreen.runs,
            &offscreen.blurs,
            &slot.view,
            &slot.texture,
            OFFSCREEN_FORMAT,
            (index + 1) as u32,
            "rui-render offscreen layer",
        );
        for cmd in &offscreen.post {
            record_blur_command(
                encoder,
                cmd,
                &slot.texture,
                &slot.view,
                OFFSCREEN_FORMAT,
                &self.offscreen,
                &self.blur_pipelines,
                &self.blur_uniform_bind_group,
                self.blur_uniform_stride,
                &self.frame_pass_count,
            );
        }
    }

    /// Records one pass worth of runs, splitting the pass around blur commands.
    ///
    /// The first segment clears the target; later segments load it so blur
    /// composites and earlier draws stay intact. Without blur commands this
    /// is exactly one pass, so scenes without blur pay nothing. After each
    /// command, the passes listed in its `then` field record inline; they
    /// sample this pass and must run after its earlier draws.
    #[allow(clippy::too_many_arguments)]
    fn record_pass_ops(
        &self,
        encoder: &mut CommandEncoder,
        plan: &FramePlan,
        runs: &[Run],
        blurs: &[BlurAttachment],
        view: &TextureView,
        texture: &wgpu::Texture,
        format: TextureFormat,
        frame_slot: u32,
        label: &str,
    ) {
        let pipelines = self
            .pipelines
            .get(&format)
            .expect("pipelines are created before recording");
        let mut run_index = 0usize;
        let mut first = true;
        for attachment in blurs {
            let stop = attachment.at.min(runs.len()).max(run_index);
            self.record_segment(
                encoder,
                plan,
                &runs[run_index..stop],
                view,
                pipelines,
                frame_slot,
                first,
                label,
            );
            first = false;
            run_index = stop;
            record_blur_command(
                encoder,
                &attachment.cmd,
                texture,
                view,
                format,
                &self.offscreen,
                &self.blur_pipelines,
                &self.blur_uniform_bind_group,
                self.blur_uniform_stride,
                &self.frame_pass_count,
            );
            for &index in &attachment.then {
                self.record_offscreen_plan(encoder, plan, index);
            }
        }
        self.record_segment(
            encoder,
            plan,
            &runs[run_index..],
            view,
            pipelines,
            frame_slot,
            first,
            label,
        );
    }

    /// Records one render pass drawing `runs`; `clear` selects the load op.
    #[allow(clippy::too_many_arguments)]
    fn record_segment(
        &self,
        encoder: &mut CommandEncoder,
        plan: &FramePlan,
        runs: &[Run],
        view: &TextureView,
        pipelines: &Pipelines,
        frame_slot: u32,
        clear: bool,
        label: &str,
    ) {
        self.frame_pass_count.set(self.frame_pass_count.get() + 1);
        // Frame slot zero belongs to the target pass.
        let damage = plan.damage.as_deref().filter(|_| clear && frame_slot == 0);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if clear && damage.is_none() {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(damage) = damage {
            self.retained_pipelines.clear(&mut pass, damage);
        }
        self.draw_runs(&mut pass, runs, pipelines, frame_slot);
    }

    fn glyph_group(&self, kind: AtlasKind, page: u32) -> Option<&BindGroup> {
        let groups = match kind {
            AtlasKind::Grayscale => &self.glyph_bind_groups.gray,
            AtlasKind::Color => &self.glyph_bind_groups.color,
        };
        groups.get(page as usize)
    }

    fn draw_runs<'a>(
        &'a self,
        pass: &mut RenderPass<'a>,
        runs: &[Run],
        pipelines: &'a Pipelines,
        uniform_slot: u32,
    ) {
        let uniform_offset = (u64::from(uniform_slot) * self.frame_slot_stride) as u32;
        pass.set_bind_group(0, &self.frame_bind_group, &[uniform_offset]);
        let mut current_scissor: Option<[u32; 4]> = None;
        for run in runs {
            let Some(scene_group) = self.scene_bind_groups.get(run.kind) else {
                continue;
            };
            let pipeline = match run.kind {
                Kind::Quad => &pipelines.quad,
                Kind::Shadow => &pipelines.shadow,
                Kind::GlyphGray => &pipelines.glyph_gray,
                Kind::GlyphColor => &pipelines.glyph_color,
                Kind::Image => &pipelines.image,
                Kind::Composite => &pipelines.composite,
            };
            let texture_group: &BindGroup = match run.texture {
                // The shared pipeline layout declares group 2 even for
                // untextured pipelines; bind the grayscale atlas as a valid
                // placeholder so every draw has all three groups set.
                None => match self.glyph_bind_groups.gray.first() {
                    Some(group) => group,
                    None => continue,
                },
                Some(TextureRef::GrayAtlas(page)) => {
                    match self.glyph_group(AtlasKind::Grayscale, page) {
                        Some(group) => group,
                        None => continue,
                    }
                }
                Some(TextureRef::ColorAtlas(page)) => {
                    match self.glyph_group(AtlasKind::Color, page) {
                        Some(group) => group,
                        None => continue,
                    }
                }
                Some(TextureRef::Image(key)) => match self.images.peek(&key) {
                    Some(entry) => &entry.bind_group,
                    None => continue,
                },
                Some(TextureRef::Composite(slot)) => match self.offscreen.get(slot) {
                    Some(entry) => &entry.bind_group,
                    None => continue,
                },
                Some(TextureRef::Surface(key)) => match self.surface_bind_groups.get(&key) {
                    Some(group) => group,
                    None => continue,
                },
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, scene_group, &[]);
            pass.set_bind_group(2, texture_group, &[]);
            if current_scissor != Some(run.scissor) {
                pass.set_scissor_rect(
                    run.scissor[0],
                    run.scissor[1],
                    run.scissor[2],
                    run.scissor[3],
                );
                current_scissor = Some(run.scissor);
            }
            pass.draw(0..6, run.start..run.start + run.count);
        }
    }

    fn render_headless(
        &mut self,
        scene: &Scene,
        size: Size,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<Image, RenderError> {
        if self.context.is_device_lost() {
            return Err(RenderError::DeviceLost);
        }
        let (width_px, height_px) = physical_size(size, scale)?;
        self.check_target_size(width_px, height_px)?;
        let plan = self.prepare_frame(scene, size, width_px, height_px, scale, text)?;
        self.upload_plan(&plan, width_px, height_px, scale);
        self.ensure_pipelines(OFFSCREEN_FORMAT);
        let needs_target = match &self.headless {
            Some(target) => target.width != width_px || target.height != height_px,
            None => true,
        };
        if needs_target {
            self.headless = Some(HeadlessTarget::new(
                self.context.device(),
                width_px,
                height_px,
            )?);
        }
        let mut encoder = self
            .context
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("rui-render capture"),
            });
        {
            let target = self
                .headless
                .as_ref()
                .expect("headless target was created above");
            self.record(
                &mut encoder,
                &plan,
                target.view(),
                target.texture(),
                OFFSCREEN_FORMAT,
            );
        }
        self.submit_frame(Some(encoder));
        let target = self
            .headless
            .as_ref()
            .expect("headless target was created above");
        target.read_rgba(self.context.device(), self.context.queue())
    }

    /// Returns an error when the physical target exceeds the device texture limit.
    fn check_target_size(&self, width_px: u32, height_px: u32) -> Result<(), RenderError> {
        let max = self.context.device().limits().max_texture_dimension_2d;
        if width_px > max || height_px > max {
            return Err(RenderError::Other(format!(
                "target size {width_px}x{height_px} exceeds max texture dimension {max}"
            )));
        }
        Ok(())
    }

    /// Acquires the next surface texture, reconfiguring or recreating the surface once.
    fn acquire_surface_texture(
        &mut self,
        window: WindowId,
        handle: &Arc<dyn WindowHandle>,
        width_px: u32,
        height_px: u32,
        transparent: bool,
    ) -> Result<Option<wgpu::SurfaceTexture>, RenderError> {
        let mut control = LiveSurfaceControl {
            surfaces: &mut self.surfaces,
            parked: &mut self.parked,
            context: &self.context,
            window,
            handle,
            width: width_px,
            height: height_px,
            transparent,
        };
        drive_surface(&mut control)
    }

    /// Drops a replaced surface after its replacement has presented a frame.
    fn retire_parked_surface(&mut self, window: WindowId) {
        if let Some(surface) = self.parked.remove(&window) {
            surface.remove_platform_layer();
        }
    }
}

/// Surface control backed by the renderer's cached window surface.
struct LiveSurfaceControl<'a> {
    surfaces: &'a mut HashMap<WindowId, WindowSurface>,
    parked: &'a mut HashMap<WindowId, WindowSurface>,
    context: &'a GpuContext,
    window: WindowId,
    handle: &'a Arc<dyn WindowHandle>,
    width: u32,
    height: u32,
    transparent: bool,
}

impl SurfaceControl for LiveSurfaceControl<'_> {
    type Frame = wgpu::SurfaceTexture;

    fn acquire(&mut self) -> SurfacePoll<Self::Frame> {
        match self.surfaces.get(&self.window) {
            Some(surface) => surface.acquire(),
            None => SurfacePoll::Lost,
        }
    }

    fn reconfigure(&mut self) {
        if let Some(surface) = self.surfaces.get_mut(&self.window) {
            surface.reconfigure(self.context.device());
        }
    }

    fn drop_surface(&mut self) {
        if let Some(surface) = self.surfaces.remove(&self.window) {
            surface.remove_platform_layer();
        }
    }

    fn recreate(&mut self) -> Result<(), RenderError> {
        let surface = WindowSurface::create(
            self.context,
            Arc::clone(self.handle),
            self.width,
            self.height,
            self.transparent,
        )?;
        self.surfaces.insert(self.window, surface);
        Ok(())
    }

    fn recreate_after_occluded(&mut self) -> Result<bool, RenderError> {
        if self.parked.contains_key(&self.window) {
            return Ok(false);
        }
        let Some(surface) = self.surfaces.remove(&self.window) else {
            return Ok(false);
        };
        match self.recreate() {
            Ok(()) => {
                self.parked.insert(self.window, surface);
                Ok(true)
            }
            Err(error) => {
                self.surfaces.insert(self.window, surface);
                Err(error)
            }
        }
    }
}

impl Default for WgpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

/// # Example
///
/// ```no_run
/// use rui_core::geom::Size;
/// use rui_core::scene::Scene;
/// use rui_core::traits::{Renderer, TextSystem};
/// use rui_render::WgpuRenderer;
///
/// fn capture(renderer: &mut WgpuRenderer, text: &mut dyn TextSystem) {
///     let image = renderer.capture(&Scene::new(), Size::new(64.0, 64.0), 1.0, text);
///     let _ = image.map(|image| (image.width, image.height));
/// }
/// ```
impl Renderer for WgpuRenderer {
    fn render(
        &mut self,
        scene: &Scene,
        target: &WindowTarget,
        text: &mut dyn TextSystem,
    ) -> Result<(), RenderError> {
        if self.context.is_device_lost() {
            return Err(RenderError::DeviceLost);
        }
        self.frame_skipped = false;
        let (width_px, height_px) = physical_size(target.size, target.scale)?;
        self.check_target_size(width_px, height_px)?;

        let device = self.context.device().clone();
        if !self.surfaces.contains_key(&target.window) {
            let surface = WindowSurface::create(
                &self.context,
                Arc::clone(&target.handle),
                width_px,
                height_px,
                target.transparent,
            )?;
            self.surfaces.insert(target.window, surface);
        }
        if let Some(surface) = self.surfaces.get_mut(&target.window) {
            surface.resize(&device, width_px, height_px);
        }
        let Some(format) = self
            .surfaces
            .get(&target.window)
            .map(|surface| surface.format)
        else {
            return Err(RenderError::SurfaceLost);
        };
        self.ensure_pipelines(format);

        let copy_src = self
            .surfaces
            .get(&target.window)
            .is_some_and(|surface| surface.config.usage.contains(TextureUsages::COPY_SRC));
        let started = Instant::now();
        let frame_size = FrameSize {
            width_px,
            height_px,
            scale: target.scale,
        };
        let prepared =
            self.prepare_window_frame(target.window, scene, format, copy_src, frame_size, text)?;
        let planned = Instant::now();
        self.upload_plan(&prepared.plan, width_px, height_px, target.scale);
        let uploaded = Instant::now();
        self.frame_timings = FrameTimings {
            plan: planned - started,
            upload: uploaded - planned,
            ..FrameTimings::default()
        };

        let acquired = self.acquire_surface_texture(
            target.window,
            &target.handle,
            width_px,
            height_px,
            target.transparent,
        );
        let acquired_at = Instant::now();
        self.frame_timings.acquire = acquired_at - uploaded;
        let Ok(Some(frame)) = acquired else {
            self.flush_uploads();
            if matches!(acquired, Ok(None)) {
                // Acquisition timed out or remained occluded after one surface
                // replacement. Report the skip so the app applies its visible
                // or hidden retry policy instead of dropping the frame.
                self.frame_skipped = true;
            }
            return acquired.map(|_| ());
        };
        let Some(surface) = self.surfaces.get(&target.window) else {
            return Err(RenderError::SurfaceLost);
        };
        let view = surface.texture_view(&frame.texture);
        let mut encoder = self
            .context
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("rui-render window frame"),
            });
        self.record_window_frame(
            &mut encoder,
            target.window,
            scene,
            &prepared,
            &view,
            &frame.texture,
            format,
        )?;
        self.submit_frame(Some(encoder));
        self.context.queue().present(frame);
        self.frame_timings.submit = acquired_at.elapsed();
        self.retire_parked_surface(target.window);
        Ok(())
    }

    fn capture(
        &mut self,
        scene: &Scene,
        size: Size,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<Image, RenderError> {
        self.render_headless(scene, size, scale, text)
    }

    fn window_closed(&mut self, window: WindowId) {
        self.retire_parked_surface(window);
        if let Some(surface) = self.surfaces.remove(&window) {
            surface.remove_platform_layer();
        }
        self.history.remove(&window);
        self.staging.clear();
        self.upload_staging.clear();
    }
}

/// Partial frames between two full plans. Partial frames skip cache
/// maintenance, so this bounds how long entries can go unstamped.
const MAX_PARTIAL_FRAMES: u32 = 120;

/// Size of a window frame in logical and physical pixels.
#[derive(Clone, Copy)]
struct FrameSize {
    width_px: u32,
    height_px: u32,
    scale: f32,
}

/// A planned window frame and how it reaches the window.
struct WindowFrame {
    plan: FramePlan,
    transfer: Option<(usize, u32)>,
    redraw: Redraw,
    small_change: bool,
    inputs: FrameInputs,
}

/// An external render target for [`WgpuRenderer::render_to_texture`]: a
/// caller-provided texture plus the properties the window path derives from
/// a surface configuration.
pub struct ExternalTarget<'a> {
    /// Texture to render into.
    pub texture: &'a wgpu::Texture,
    /// View of the texture in `format`.
    pub view: &'a wgpu::TextureView,
    /// Format of the view; drives pipeline selection and the copy check.
    pub format: wgpu::TextureFormat,
    /// Whether the target may be copied out of (the surface configuration's
    /// `COPY_SRC` usage). Backdrop blurs copy out of the current target;
    /// without this the scene renders into an intermediate texture first.
    pub copy_src: bool,
}

impl WgpuRenderer {
    /// Renders a scene into a caller-provided target texture through the same
    /// target path as [`Renderer::render`]: pipelines are selected for
    /// `target.format`, and when the scene contains a backdrop blur that copies
    /// out of the target while the target cannot be copied (its format differs
    /// from [`OFFSCREEN_FORMAT`] or `copy_src` is false), the scene renders
    /// into an intermediate texture that is transferred to the target at the
    /// end. Nothing is presented; the caller reads the target back through its
    /// own copy usage.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::scene::Scene;
    /// use rui_core::traits::{RenderError, TextSystem};
    /// use rui_render::wgpu::{Texture, TextureFormat, TextureView};
    /// use rui_render::{ExternalTarget, WgpuRenderer};
    ///
    /// fn demo(
    ///     renderer: &mut WgpuRenderer,
    ///     texture: &Texture,
    ///     view: &TextureView,
    ///     text: &mut dyn TextSystem,
    /// ) -> Result<(), RenderError> {
    ///     let target = ExternalTarget {
    ///         texture,
    ///         view,
    ///         format: TextureFormat::Bgra8Unorm,
    ///         copy_src: false,
    ///     };
    ///     renderer.render_to_texture(&Scene::new(), &target, Size::new(64.0, 64.0), 1.0, text)?;
    ///     Ok(())
    /// }
    /// ```
    pub fn render_to_texture(
        &mut self,
        scene: &Scene,
        target: &ExternalTarget<'_>,
        size: Size,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<(), RenderError> {
        if self.context.is_device_lost() {
            return Err(RenderError::DeviceLost);
        }
        let (width_px, height_px) = physical_size(size, scale)?;
        self.check_target_size(width_px, height_px)?;
        self.ensure_pipelines(target.format);
        let mut plan = self.prepare_frame(scene, size, width_px, height_px, scale, text)?;
        let transfer = self.plan_transfer(
            &mut plan,
            target.format,
            target.copy_src,
            width_px,
            height_px,
            scale,
        )?;
        self.upload_plan(&plan, width_px, height_px, scale);
        let mut encoder = self
            .context
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("rui-render external target"),
            });
        self.record_target(
            &mut encoder,
            &plan,
            transfer,
            target.view,
            target.texture,
            target.format,
            width_px,
            height_px,
        )?;
        self.submit_frame(Some(encoder));
        Ok(())
    }

    /// Renders a scene into a caller-provided target the way
    /// [`Renderer::render`] draws the window `window`: small changes since the
    /// last frame of that window redraw only the pixels they touch. The target
    /// needs no content from earlier frames and is always written completely.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::scene::Scene;
    /// use rui_core::traits::{RenderError, TextSystem, WindowId};
    /// use rui_render::{ExternalTarget, WgpuRenderer};
    ///
    /// fn demo(
    ///     renderer: &mut WgpuRenderer,
    ///     target: &ExternalTarget<'_>,
    ///     text: &mut dyn TextSystem,
    /// ) -> Result<(), RenderError> {
    ///     let size = Size::new(64.0, 64.0);
    ///     renderer.render_window_to_texture(WindowId(1), &Scene::new(), target, size, 1.0, text)
    /// }
    /// ```
    pub fn render_window_to_texture(
        &mut self,
        window: WindowId,
        scene: &Scene,
        target: &ExternalTarget<'_>,
        size: Size,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<(), RenderError> {
        if self.context.is_device_lost() {
            return Err(RenderError::DeviceLost);
        }
        let (width_px, height_px) = physical_size(size, scale)?;
        self.check_target_size(width_px, height_px)?;
        self.ensure_pipelines(target.format);
        let frame_size = FrameSize {
            width_px,
            height_px,
            scale,
        };
        let prepared = self.prepare_window_frame(
            window,
            scene,
            target.format,
            target.copy_src,
            frame_size,
            text,
        )?;
        self.upload_plan(&prepared.plan, width_px, height_px, scale);
        let mut encoder = self
            .context
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("rui-render external window frame"),
            });
        self.record_window_frame(
            &mut encoder,
            window,
            scene,
            &prepared,
            target.view,
            target.texture,
            target.format,
        )?;
        self.submit_frame(Some(encoder));
        Ok(())
    }

    /// Plans a window frame and cuts it down to what changed.
    fn prepare_window_frame(
        &mut self,
        window: WindowId,
        scene: &Scene,
        format: TextureFormat,
        copy_src: bool,
        frame: FrameSize,
        text: &mut dyn TextSystem,
    ) -> Result<WindowFrame, RenderError> {
        let FrameSize {
            width_px,
            height_px,
            scale,
            ..
        } = frame;
        let frame_index = self.begin_frame(scene, scale);
        // The damage is computed before planning, so planning can skip what it
        // does not touch. Image availability comes from a version counter
        // instead of the planned images, which do not exist yet.
        // A synchronous retry may make an image outside the damage visible
        // during planning. Invalidate retained pictures before choosing a scissor.
        if self
            .image_loader
            .next_retry_at()
            .is_some_and(|retry| retry <= Instant::now())
        {
            self.images_version += 1;
        }
        let inputs = FrameInputs {
            width_px,
            height_px,
            scale,
            images: self.images_version,
        };
        let (mut redraw, small_change) = if supports_format(format) {
            let history = self.history.entry(window).or_default();
            self.scene_surfaces.retain(|id| {
                self.manual_surfaces.contains(id)
                    || self
                        .surface_versions
                        .get(id)
                        .is_some_and(|version| *version > history.surface_version)
            });
            history.plan(scene, inputs, &self.scene_surfaces)
        } else {
            (Redraw::Direct, false)
        };
        let damage = match &redraw {
            Redraw::Partial(damage) => Some(damage.clone()),
            _ => None,
        };
        // A backdrop blur reads pixels outside its bounds. A full plan is also
        // forced when the caches need maintenance: partial frames neither
        // stamp nor evict entries, and a pending image retry must run.
        let full_plan = damage.is_none()
            || self.scene_has_backdrop_blur
            || self.partials_since_full >= MAX_PARTIAL_FRAMES
            || self.image_loader.bytes() > self.image_loader.limit();
        if full_plan {
            self.loader_frame = frame_index;
        } else {
            self.partials_since_full += 1;
        }
        let pass = PassSize {
            width_px,
            height_px,
        };
        let planned_damage = damage.as_ref().filter(|_| !full_plan);
        match planned_damage {
            Some(damage) => {
                self.prepare_damaged_glyphs(scene, damage, pass, scale, frame_index, text);
            }
            None => self.prepare_glyphs(scene, scale, frame_index, text),
        }
        let mut plan = self.plan_scene(scene, pass, scale, frame_index, planned_damage)?;
        self.finish_frame_plan(frame_index, full_plan);
        if let Redraw::Partial(damage) = &mut redraw {
            *damage = restrict_plan(&mut plan, std::mem::take(damage));
            plan.damage = Some(damage.rects().to_vec());
        }
        let transfer = if redraw == Redraw::Direct {
            self.plan_transfer(&mut plan, format, copy_src, width_px, height_px, scale)?
        } else {
            self.ensure_pipelines(OFFSCREEN_FORMAT);
            self.retained_pipelines
                .ensure_copy(self.context.device(), format);
            None
        };
        Ok(WindowFrame {
            plan,
            transfer,
            redraw,
            small_change,
            inputs,
        })
    }

    /// Records a prepared window frame and remembers it for the next one.
    #[allow(clippy::too_many_arguments)]
    fn record_window_frame(
        &mut self,
        encoder: &mut CommandEncoder,
        window: WindowId,
        scene: &Scene,
        prepared: &WindowFrame,
        view: &TextureView,
        texture: &wgpu::Texture,
        format: TextureFormat,
    ) -> Result<(), RenderError> {
        let inputs = prepared.inputs;
        let (width_px, height_px) = (inputs.width_px, inputs.height_px);
        let all = u64::from(width_px) * u64::from(height_px);
        let mut history = self.history.remove(&window).unwrap_or_default();
        if prepared.redraw == Redraw::Keep {
            history.set_picture(self.retained_pipelines.create_picture(
                self.context.device(),
                width_px,
                height_px,
            ));
        }
        self.redrawn_pixels = match &prepared.redraw {
            Redraw::Partial(damage) => (damage.area(), all),
            Redraw::Direct | Redraw::Keep => (all, all),
        };
        match (&prepared.redraw, history.picture()) {
            (Redraw::Keep | Redraw::Partial(_), Some(picture)) => {
                self.frame_pass_count.set(0);
                // Without damage the picture already shows this frame.
                if prepared
                    .plan
                    .damage
                    .as_ref()
                    .is_none_or(|damage| !damage.is_empty())
                {
                    self.record(
                        encoder,
                        &prepared.plan,
                        &picture.view,
                        &picture.texture,
                        OFFSCREEN_FORMAT,
                    );
                }
                self.record_copy(encoder, picture, view, format);
            }
            _ => self.record_target(
                encoder,
                &prepared.plan,
                prepared.transfer,
                view,
                texture,
                format,
                width_px,
                height_px,
            )?,
        }
        history.surface_version = self.next_surface_version;
        history.drawn(scene, inputs, &prepared.redraw, prepared.small_change);
        self.history.insert(window, history);
        Ok(())
    }

    /// Records the copy of the kept picture into the target.
    fn record_copy(
        &self,
        encoder: &mut CommandEncoder,
        picture: &Picture,
        view: &TextureView,
        format: TextureFormat,
    ) {
        self.frame_pass_count.set(self.frame_pass_count.get() + 1);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rui-render kept picture copy"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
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
        self.retained_pipelines.copy(&mut pass, picture, format);
    }

    /// Decides whether the scene renders into an intermediate texture first.
    ///
    /// Only backdrop blurs that copy out of the target pass itself need a
    /// copyable target; own-layer blurs and blurs inside offscreen layers read
    /// pool textures, which always allow copies. When such a copy exists and
    /// the target cannot be copied (format mismatch with [`OFFSCREEN_FORMAT`]
    /// or no `COPY_SRC`), the whole scene renders into an intermediate texture
    /// that is transferred to the target at the end. Returns the intermediate
    /// slot and the encoded transfer composite instance when a transfer is
    /// needed.
    fn plan_transfer(
        &mut self,
        plan: &mut FramePlan,
        format: TextureFormat,
        copy_src: bool,
        width_px: u32,
        height_px: u32,
        scale: f32,
    ) -> Result<Option<(usize, u32)>, RenderError> {
        let copies_from_target = plan
            .target_blurs
            .iter()
            .any(|attachment| attachment.cmd.copy.is_some());
        let copyable = format == OFFSCREEN_FORMAT && copy_src;
        if !copies_from_target || copyable {
            return Ok(None);
        }
        // The intermediate target must match the frame viewport exactly: an
        // aligned pool texture would stretch the clip-space mapping, the
        // scissors, and the blur viewports relative to the direct path.
        let device = self.context.device().clone();
        let slot = self.offscreen.acquire_exact(
            &device,
            &self.layouts,
            &self.sampler,
            width_px,
            height_px,
        );
        let instance = composite_instance(
            Affine::IDENTITY,
            (0.0, 0.0),
            1.0,
            (width_px as f32 / scale, height_px as f32 / scale),
            0,
        );
        let start = plan.composite_count;
        instance.encode(&mut plan.composites);
        plan.composite_count += 1;
        Ok(Some((slot, start)))
    }

    /// Records the plan into the target, through an intermediate texture
    /// when `transfer` is set.
    #[allow(clippy::too_many_arguments)]
    fn record_target(
        &self,
        encoder: &mut CommandEncoder,
        plan: &FramePlan,
        transfer: Option<(usize, u32)>,
        view: &TextureView,
        texture: &wgpu::Texture,
        format: TextureFormat,
        width_px: u32,
        height_px: u32,
    ) -> Result<(), RenderError> {
        match transfer {
            Some((slot, start)) => {
                let Some(entry) = self.offscreen.get(slot) else {
                    return Err(RenderError::Other(String::from(
                        "intermediate blur texture missing",
                    )));
                };
                self.record(encoder, plan, &entry.view, &entry.texture, OFFSCREEN_FORMAT);
                // Transfer the intermediate image to the target. Blending is
                // premultiplied over a cleared target, so transparent targets
                // keep their alpha.
                let pipelines = self
                    .pipelines
                    .get(&format)
                    .expect("target pipelines are created before recording");
                self.frame_pass_count.set(self.frame_pass_count.get() + 1);
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("rui-render target transfer"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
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
                let run = Run {
                    kind: Kind::Composite,
                    start,
                    count: 1,
                    texture: Some(TextureRef::Composite(slot)),
                    scissor: [0, 0, width_px, height_px],
                };
                self.draw_runs(&mut pass, &[run], pipelines, 0);
            }
            None => self.record(encoder, plan, view, texture, format),
        }
        Ok(())
    }
}

/// Converts a logical size and scale factor into physical pixels.
fn physical_size(size: Size, scale: f32) -> Result<(u32, u32), RenderError> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err(RenderError::Other(format!("invalid scale factor: {scale}")));
    }
    let width = (size.width.max(0.0) * scale).round().max(1.0) as u32;
    let height = (size.height.max(0.0) * scale).round().max(1.0) as u32;
    Ok((width, height))
}

fn rgba_array(color: Rgba) -> [f32; 4] {
    [color.r, color.g, color.b, color.a]
}

/// Builds the bind group for the blur uniform buffer. The binding size is one
/// uniform slot so dynamic offsets can address every slot in the buffer.
fn create_blur_uniform_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("rui-render blur uniform bind group"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(BLUR_UNIFORM_BYTES),
            }),
        }],
    })
}

/// Builds one texture bind group per glyph atlas page.
fn build_glyph_bind_groups(
    layouts: &GpuLayouts,
    device: &wgpu::Device,
    sampler: &wgpu::Sampler,
    atlas: &GlyphAtlas,
) -> GlyphBindGroups {
    let mut gray = Vec::with_capacity(atlas.gray_page_count());
    for page in 0..atlas.gray_page_count() {
        if let Some(view) = atlas.gray_view(page) {
            gray.push(layouts.texture_bind_group(device, view, sampler));
        }
    }
    let mut color = Vec::with_capacity(atlas.color_page_count());
    for page in 0..atlas.color_page_count() {
        if let Some(view) = atlas.color_view(page) {
            color.push(layouts.texture_bind_group(device, view, sampler));
        }
    }
    GlyphBindGroups { gray, color }
}

/// Snaps a physical pixel offset to whole physical pixels.
fn snap_offset_px(offset: (f32, f32)) -> (f32, f32) {
    (offset.0.round(), offset.1.round())
}

/// Fixed rasterization steps for scaled layers, ordered from small to large.
const SCALE_STEPS: [f32; 14] = [
    0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0,
];

/// Quantizes a layer scale to the fixed rasterization steps: the smallest
/// step covering the scale, capped at sixteen. Below the smallest table entry,
/// power-of-two steps keep very small scales from allocating at a fixed floor.
/// Within one step the rasterization scale stays constant, so a running scale
/// animation does not re-raster paths, SVGs, canvases, or glyphs.
fn quantize_scale_step(scale: f32) -> f32 {
    if !scale.is_finite() || scale <= 0.0 {
        return 1.0;
    }
    if scale < SCALE_STEPS[0] {
        let step = 2.0f64.powf(f64::from(scale).log2().ceil()) as f32;
        return if step.is_finite() && step > 0.0 {
            if step < scale { step * 2.0 } else { step }
        } else {
            SCALE_STEPS[0]
        };
    }
    for step in SCALE_STEPS {
        if scale <= step {
            return step;
        }
    }
    SCALE_STEPS[SCALE_STEPS.len() - 1]
}

/// Returns the next lower rasterization step, or the same step at the floor.
fn lower_scale_step(step: f32) -> f32 {
    if step < SCALE_STEPS[0] {
        return step * 0.5;
    }
    let mut lower = SCALE_STEPS[0];
    for candidate in SCALE_STEPS {
        if candidate < step {
            lower = candidate;
        } else {
            break;
        }
    }
    lower
}

/// Scale component of an affine transform: the longer axis length.
fn transform_scale(transform: Affine) -> f32 {
    let x = (transform.m11 * transform.m11 + transform.m12 * transform.m12).sqrt();
    let y = (transform.m21 * transform.m21 + transform.m22 * transform.m22).sqrt();
    x.max(y)
}

/// Returns whether a transform only translates.
fn is_pure_translation(transform: Affine) -> bool {
    (transform.m11 - 1.0).abs() <= 1.0e-6
        && transform.m12.abs() <= 1.0e-6
        && transform.m21.abs() <= 1.0e-6
        && (transform.m22 - 1.0).abs() <= 1.0e-6
        && transform.m31.is_finite()
        && transform.m32.is_finite()
}

/// Inverts an affine transform, returning `None` when singular or non-finite.
fn invert_affine(transform: Affine) -> Option<Affine> {
    let det = transform.m11 * transform.m22 - transform.m12 * transform.m21;
    if !det.is_finite() || det.abs() < 1.0e-9 {
        return None;
    }
    let m11 = transform.m22 / det;
    let m12 = -transform.m12 / det;
    let m21 = -transform.m21 / det;
    let m22 = transform.m11 / det;
    let m31 = -(m11 * transform.m31 + m21 * transform.m32);
    let m32 = -(m12 * transform.m31 + m22 * transform.m32);
    let inverse = Affine::new(m11, m12, m21, m22, m31, m32);
    if [
        inverse.m11,
        inverse.m12,
        inverse.m21,
        inverse.m22,
        inverse.m31,
        inverse.m32,
    ]
    .iter()
    .all(|value| value.is_finite())
    {
        Some(inverse)
    } else {
        None
    }
}

/// Axis-aligned bounding box of the transformed corners of a rectangle.
fn transform_rect_aabb(transform: Affine, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<[f32; 4]> {
    let corners = [
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x0, y1),
        Point::new(x1, y1),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for corner in corners {
        let mapped = transform.transform_point(corner);
        if !mapped.x.is_finite() || !mapped.y.is_finite() {
            return None;
        }
        min_x = min_x.min(mapped.x);
        min_y = min_y.min(mapped.y);
        max_x = max_x.max(mapped.x);
        max_y = max_y.max(mapped.y);
    }
    Some([min_x, min_y, max_x, max_y])
}

/// Pixel-space AABB of a transformed texture rectangle in pass coordinates.
fn transformed_quad_pixel_bounds(
    affine: Affine,
    translate: (f32, f32),
    size: (f32, f32),
    scale: f32,
) -> Option<[f32; 4]> {
    let corners = [(0.0, 0.0), (size.0, 0.0), (0.0, size.1), (size.0, size.1)];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in corners {
        let px = (affine.m11 * x + affine.m21 * y + translate.0) * scale;
        let py = (affine.m12 * x + affine.m22 * y + translate.1) * scale;
        if !px.is_finite() || !py.is_finite() {
            return None;
        }
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    Some([min_x, min_y, max_x, max_y])
}

/// Intersects two pixel scissor rectangles, returning `None` when empty.
fn intersect_scissor(a: [u32; 4], b: [u32; 4]) -> Option<[u32; 4]> {
    let ax0 = i64::from(a[0]);
    let ay0 = i64::from(a[1]);
    let ax1 = ax0 + i64::from(a[2]);
    let ay1 = ay0 + i64::from(a[3]);
    let bx0 = i64::from(b[0]);
    let by0 = i64::from(b[1]);
    let bx1 = bx0 + i64::from(b[2]);
    let by1 = by0 + i64::from(b[3]);
    let x0 = ax0.max(bx0);
    let y0 = ay0.max(by0);
    let x1 = ax1.min(bx1);
    let y1 = ay1.min(by1);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
    }
}

/// Converts a layer's clips from parent space into pass space and intersects
/// them into a scissor rectangle plus rounded SDF shapes.
///
/// `offset_px` is the snapped physical offset of the parent space in the pass.
fn layer_clip_in_pass(
    clips: &[Clip],
    scale: f32,
    pass: PassSize,
    offset_px: (f32, f32),
) -> Option<([u32; 4], Vec<ClipShape>)> {
    let mut x0 = 0.0f32;
    let mut y0 = 0.0f32;
    let mut x1 = pass.width_px as f32;
    let mut y1 = pass.height_px as f32;
    let mut rounded = Vec::new();
    for clip in clips {
        let width = clip.rect.size.width.max(0.0);
        let height = clip.rect.size.height.max(0.0);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let left_px = clip.rect.origin.x * scale + offset_px.0;
        let top_px = clip.rect.origin.y * scale + offset_px.1;
        let width_px = width * scale;
        let height_px = height * scale;
        x0 = x0.max(left_px.floor());
        y0 = y0.max(top_px.floor());
        x1 = x1.min((left_px + width_px).ceil());
        y1 = y1.min((top_px + height_px).ceil());
        let radii = clamp_radii(clip.radii, width, height);
        if radii.iter().any(|radius| *radius > 0.0) {
            rounded.push(ClipShape {
                rect: [left_px / scale, top_px / scale, width, height],
                radii,
            });
        }
    }
    x0 = x0.clamp(0.0, pass.width_px as f32);
    y0 = y0.clamp(0.0, pass.height_px as f32);
    x1 = x1.clamp(0.0, pass.width_px as f32);
    y1 = y1.clamp(0.0, pass.height_px as f32);
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return None;
    }
    let scissor = [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32];
    Some((scissor, rounded))
}

/// Returns bounds for a non-empty rectangle in local logical coordinates.
fn rect_bounds(x: f32, y: f32, width: f32, height: f32) -> Option<[f32; 4]> {
    if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
        return None;
    }
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some([x, y, x + width, y + height])
}

/// Union of two bounding boxes.
fn union_bounds(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Returns the quad with the alpha of its fill multiplied by `opacity`.
fn faded_quad(quad: &Quad, opacity: f32) -> Quad {
    let mut faded = quad.clone();
    match &mut faded.fill {
        Brush::Solid(color) => color.a *= opacity,
        Brush::LinearGradient(gradient) => {
            for stop in &mut gradient.stops {
                stop.color.a *= opacity;
            }
        }
    }
    faded
}

/// Returns whether the layer or a nested one uses a non-unit raster step.
fn has_scaled_layer(layer: &Layer) -> bool {
    quantize_scale_step(transform_scale(layer.transform)) != 1.0
        || layer
            .items
            .iter()
            .any(|item| matches!(item, SceneItem::Layer(child) if has_scaled_layer(child)))
}

/// Builds a composite instance with the given texture placement.
fn composite_instance(
    affine: Affine,
    translate: (f32, f32),
    opacity: f32,
    size: (f32, f32),
    clip_index: u32,
) -> CompositeInstance {
    CompositeInstance {
        affine: [affine.m11, affine.m12, affine.m21, affine.m22],
        translate: [translate.0, translate.1, opacity, 0.0],
        size: [size.0, size.1, 0.0, 0.0],
        clip_index,
    }
}

/// Builds the quad instance, resampling gradients with more than eight stops and
/// sorting stops by offset. `offset` translates geometry and gradient endpoints
/// from local space into the destination pass space.
fn quad_instance(quad: &Quad, clip_index: u32, offset: (f32, f32)) -> QuadInstance {
    let x = quad.rect.origin.x + offset.0;
    let y = quad.rect.origin.y + offset.1;
    let width = quad.rect.size.width;
    let height = quad.rect.size.height;
    let radii = clamp_radii(quad.radii, width, height);

    let mut fill_color = [0.0f32; 4];
    let mut grad = [0.0f32; 4];
    let mut grad_meta = [0.0f32; 4];
    let mut stop_offsets = [0.0f32; MAX_STOPS];
    let mut stop_colors = [[0.0f32; 4]; MAX_STOPS];
    match &quad.fill {
        Brush::Solid(color) => {
            fill_color = rgba_array(*color);
        }
        Brush::LinearGradient(gradient) => {
            grad = [
                gradient.start.x + offset.0,
                gradient.start.y + offset.1,
                gradient.end.x + offset.0,
                gradient.end.y + offset.1,
            ];
            let (offsets, colors, count) = gradient_stops(gradient);
            grad_meta = [1.0, count as f32, 0.0, 0.0];
            stop_offsets = offsets;
            stop_colors = colors;
        }
    }

    let (border, border_color) = match quad.border {
        Some(border) => (
            [
                border.widths.top.max(0.0),
                border.widths.right.max(0.0),
                border.widths.bottom.max(0.0),
                border.widths.left.max(0.0),
            ],
            rgba_array(border.color),
        ),
        None => ([0.0; 4], [0.0; 4]),
    };

    QuadInstance {
        rect: [x, y, width, height],
        radii,
        border,
        border_color,
        fill_color,
        grad,
        grad_meta,
        stop_offsets,
        stop_colors,
        clip_index,
    }
}

/// Sorts gradient stops and resamples to at most [`MAX_STOPS`] entries.
fn gradient_stops(gradient: &Gradient) -> ([f32; MAX_STOPS], [[f32; 4]; MAX_STOPS], usize) {
    let mut offsets = [0.0f32; MAX_STOPS];
    let mut colors = [[0.0f32; 4]; MAX_STOPS];
    let mut sorted: Vec<GradientStop> = gradient.stops.clone();
    sorted.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    for stop in &mut sorted {
        stop.offset = stop.offset.clamp(0.0, 1.0);
    }
    if sorted.is_empty() {
        return (offsets, colors, 0);
    }
    if sorted.len() <= MAX_STOPS {
        for (index, stop) in sorted.iter().enumerate() {
            offsets[index] = stop.offset;
            colors[index] = rgba_array(stop.color);
        }
        return (offsets, colors, sorted.len());
    }
    for index in 0..MAX_STOPS {
        let t = index as f32 / (MAX_STOPS - 1) as f32;
        offsets[index] = t;
        colors[index] = sample_stops(&sorted, t);
    }
    (offsets, colors, MAX_STOPS)
}

/// Samples a sorted gradient at `t` with premultiplied sRGB interpolation.
fn sample_stops(sorted: &[GradientStop], t: f32) -> [f32; 4] {
    let first = sorted[0];
    if t <= first.offset {
        return rgba_array(first.color);
    }
    for pair in sorted.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t <= b.offset {
            let span = b.offset - a.offset;
            let f = if span <= 1.0e-6 {
                1.0
            } else {
                ((t - a.offset) / span).clamp(0.0, 1.0)
            };
            let alpha = a.color.a + (b.color.a - a.color.a) * f;
            if alpha <= 1.0e-5 {
                return [0.0, 0.0, 0.0, 0.0];
            }
            let channel = |ca: f32, cb: f32| {
                let premul = ca * a.color.a + (cb * b.color.a - ca * a.color.a) * f;
                (premul / alpha).clamp(0.0, 1.0)
            };
            return [
                channel(a.color.r, b.color.r),
                channel(a.color.g, b.color.g),
                channel(a.color.b, b.color.b),
                alpha.clamp(0.0, 1.0),
            ];
        }
    }
    rgba_array(sorted[sorted.len() - 1].color)
}

fn shadow_instance(
    shadow: &Shadow,
    scale: f32,
    clip_index: u32,
    offset: (f32, f32),
) -> Option<ShadowInstance> {
    if shadow.color.a <= 0.0 {
        return None;
    }
    let x = shadow.rect.origin.x + offset.0;
    let y = shadow.rect.origin.y + offset.1;
    let width = shadow.rect.size.width;
    let height = shadow.rect.size.height;
    let radii = clamp_radii(shadow.radii, width, height);
    let blur = shadow.blur.max(0.0);
    let bounds = if shadow.inset {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let pad = 1.0 / scale;
        [x - pad, y - pad, width + pad * 2.0, height + pad * 2.0]
    } else {
        let sigma_px = blur * 0.5 * scale;
        let pad = (3.0 * sigma_px + 1.0) / scale;
        let shape_width = width + shadow.spread * 2.0;
        let shape_height = height + shadow.spread * 2.0;
        if shape_width <= 0.0 || shape_height <= 0.0 {
            return None;
        }
        let shape_x = x - shadow.spread + shadow.offset.x;
        let shape_y = y - shadow.spread + shadow.offset.y;
        [
            shape_x - pad,
            shape_y - pad,
            shape_width + pad * 2.0,
            shape_height + pad * 2.0,
        ]
    };
    Some(ShadowInstance {
        rect: [x, y, width, height],
        radii,
        bounds,
        offset_blur_spread: [shadow.offset.x, shadow.offset.y, blur, shadow.spread],
        color: rgba_array(shadow.color),
        inset: shadow.inset,
        clip_index,
    })
}

/// Collects image sources from a scene, including nested layers.
fn collect_scene_image_sources<'a>(scene: &'a Scene, out: &mut Vec<&'a ImageSource>) {
    fn visit_items<'a>(items: &'a [SceneItem], out: &mut Vec<&'a ImageSource>) {
        for item in items {
            match item {
                SceneItem::Image(image) => out.push(&image.source),
                SceneItem::Layer(layer) => visit_items(&layer.items, out),
                _ => {}
            }
        }
    }
    for layer in scene.layers() {
        visit_items(&layer.items, out);
    }
}

fn image_instance(
    image: &ImagePrimitive,
    source: &Image,
    clip_index: u32,
    offset: (f32, f32),
) -> ImageInstance {
    let fit_code = match image.fit {
        rui_style::ObjectFit::Fill => 0.0,
        rui_style::ObjectFit::Contain => 1.0,
        rui_style::ObjectFit::Cover => 2.0,
        rui_style::ObjectFit::None => 3.0,
        rui_style::ObjectFit::ScaleDown => 4.0,
    };
    ImageInstance {
        rect: [
            image.rect.origin.x + offset.0,
            image.rect.origin.y + offset.1,
            image.rect.size.width,
            image.rect.size.height,
        ],
        radii: clamp_radii(image.radii, image.rect.size.width, image.rect.size.height),
        image_size: [source.width as f32, source.height as f32, 0.0, 0.0],
        fit_code,
        opacity: 1.0,
        clip_index,
    }
}

/// Builds an image instance for an external surface texture.
fn surface_instance(
    surface: &Surface,
    tex_width: u32,
    tex_height: u32,
    clip_index: u32,
    offset: (f32, f32),
) -> ImageInstance {
    // Like layer opacity, an invalid (NaN) opacity draws nothing.
    let opacity = surface.opacity.clamp(0.0, 1.0);
    let opacity = if opacity.is_nan() { 0.0 } else { opacity };
    ImageInstance {
        rect: [
            surface.rect.origin.x + offset.0,
            surface.rect.origin.y + offset.1,
            surface.rect.size.width,
            surface.rect.size.height,
        ],
        radii: clamp_radii(
            surface.radii,
            surface.rect.size.width,
            surface.rect.size.height,
        ),
        image_size: [tex_width as f32, tex_height as f32, 0.0, 0.0],
        fit_code: 0.0,
        opacity,
        clip_index,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::scene::LayerId;
    use std::sync::Arc;

    #[test]
    fn raster_steps_cover_minification_without_raw_scale_leaks() {
        assert_eq!(quantize_scale_step(0.1), 0.125);
        assert_eq!(quantize_scale_step(0.06), 0.0625);
        assert_eq!(quantize_scale_step(0.13), 0.25);
        assert_eq!(quantize_scale_step(0.9), 1.0);
        assert_eq!(quantize_scale_step(20.0), 16.0);
        assert_eq!(quantize_scale_step(f32::NAN), 1.0);

        let above_power_of_two = 0.031_250_004_f32;
        assert!(above_power_of_two > 0.03125);
        assert_eq!(quantize_scale_step(above_power_of_two), 0.0625);
        assert_eq!(lower_scale_step(1.0), 0.75);
        assert_eq!(lower_scale_step(0.125), 0.125);
    }

    #[test]
    fn surface_instance_passes_opacity_through() {
        let surface = Surface {
            id: rui_core::scene::SurfaceId(1),
            rect: Rect::new(0.0, 0.0, 4.0, 4.0),
            radii: rui_core::geom::Corners::ZERO,
            opacity: 0.25,
        };
        let instance = surface_instance(&surface, 4, 4, 0, (0.0, 0.0));
        assert_eq!(instance.opacity, 0.25);
        let clamped = Surface {
            opacity: 2.0,
            ..surface
        };
        assert_eq!(surface_instance(&clamped, 4, 4, 0, (0.0, 0.0)).opacity, 1.0);
        let nan = Surface {
            opacity: f32::NAN,
            ..surface
        };
        assert_eq!(surface_instance(&nan, 4, 4, 0, (0.0, 0.0)).opacity, 0.0);
    }

    #[test]
    fn preload_scene_images_caches_inline_svg_rasterization() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let mut layer = Layer::new(LayerId::ROOT);
        layer.items.push(SceneItem::Image(ImagePrimitive {
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            radii: rui_core::geom::Corners::ZERO,
            source: ImageSource::Svg(Arc::from(
                "<svg xmlns='http://www.w3.org/2000/svg' width='8' height='8'><rect width='8' height='8' fill='red'/></svg>",
            )),
            fit: rui_style::ObjectFit::Fill,
            tint: None,
        }));
        let mut scene = Scene::new();
        scene.push_layer(layer);
        crate::svg::reset_rasterize_calls();
        let now = Instant::now();
        let _ = renderer.preload_scene_images(&scene, now);
        let _ = renderer.preload_scene_images(&scene, now);
        assert!(
            crate::svg::rasterize_calls() <= 1,
            "inline SVG validation should be cached across frames"
        );
    }

    /// Text system for scenes without text.
    struct NoText;

    impl TextSystem for NoText {
        fn register_font(
            &mut self,
            _name: &str,
            _data: Vec<u8>,
        ) -> Result<rui_core::traits::FontId, rui_core::traits::TextError> {
            Err(rui_core::traits::TextError::Layout(String::new()))
        }

        fn layout(
            &mut self,
            _spans: &[rui_core::traits::TextSpan],
            _paragraph: &rui_core::traits::ParagraphStyle,
            _max_width: Option<f32>,
            _scale: f32,
        ) -> Result<std::rc::Rc<dyn rui_core::traits::TextLayout>, rui_core::traits::TextError>
        {
            Err(rui_core::traits::TextError::Layout(String::new()))
        }

        fn rasterize_glyph(
            &mut self,
            _request: &rui_core::traits::GlyphRasterRequest<'_>,
        ) -> Option<rui_core::traits::GlyphBitmap> {
            None
        }

        fn create_editor(&mut self) -> Box<dyn rui_core::traits::TextEditor> {
            unreachable!("these scenes have no editors")
        }
    }

    /// Scene with one distinct icon per number.
    fn icon_scene(icons: std::ops::Range<usize>) -> Scene {
        let mut layer = Layer::new(LayerId::ROOT);
        for icon in icons {
            layer.items.push(SceneItem::Image(ImagePrimitive {
                rect: Rect::new((icon % 20) as f32 * 16.0, 0.0, 16.0, 16.0),
                radii: rui_core::geom::Corners::ZERO,
                source: ImageSource::Svg(Arc::from(format!(
                    "<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'>\
                     <rect width='{}' height='8' fill='red'/></svg>",
                    icon + 1
                ))),
                fit: rui_style::ObjectFit::Fill,
                tint: None,
            }));
        }
        let mut scene = Scene::new();
        scene.push_layer(layer);
        scene
    }

    #[test]
    fn visible_icons_are_rasterized_once() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let mut rasterized = |icons: std::ops::Range<usize>| {
            crate::svg::reset_rasterize_calls();
            renderer
                .render_headless(&icon_scene(icons), Size::new(320.0, 16.0), 1.0, &mut NoText)
                .unwrap();
            crate::svg::rasterize_calls()
        };
        assert_eq!(rasterized(0..200), 200);
        assert_eq!(rasterized(0..200), 0, "nothing changed");
        // One new icon must not push out icons the frame has yet to draw.
        for first in 1..6 {
            assert_eq!(rasterized(first..first + 200), 1, "frame {first}");
        }
    }

    /// Scene of `count` quads in rows of 64, each 4 px wide, moved by `shift`.
    fn quad_scene(count: usize, shift: f32) -> Scene {
        let mut layer = Layer::new(LayerId::ROOT);
        for index in 0..count {
            layer.items.push(SceneItem::Quad(rui_core::scene::Quad {
                rect: Rect::new(
                    (index % 64) as f32 * 4.0 + shift,
                    (index / 64) as f32 * 4.0,
                    3.0,
                    3.0,
                ),
                radii: rui_core::geom::Corners::ZERO,
                fill: rui_core::scene::Brush::Solid(rui_style::Rgba::BLACK),
                border: None,
            }));
        }
        let mut scene = Scene::new();
        scene.push_layer(layer);
        scene
    }

    #[test]
    fn changing_frames_reuse_their_upload_memory() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let size = Size::new(260.0, 32.0);
        let mut last = None;
        for frame in 0..60 {
            let scene = quad_scene(200 + frame, (frame % 3) as f32);
            last = Some(
                renderer
                    .render_headless(&scene, size, 1.0, &mut NoText)
                    .unwrap(),
            );
        }
        assert_eq!(renderer.upload_staging.queue_writes, 0);
        assert!(
            renderer.upload_staging.created <= 3,
            "created {} buffers",
            renderer.upload_staging.created
        );
        let fresh = WgpuRenderer::try_new()
            .unwrap()
            .render_headless(&quad_scene(259, 2.0), size, 1.0, &mut NoText)
            .unwrap();
        assert_eq!(last.unwrap().data, fresh.data);
    }

    #[test]
    fn uploads_that_were_not_submitted_arrive_in_their_order() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let size = Size::new(260.0, 400.0);
        // Every frame rewrites the same buffer and needs a staging buffer of
        // its own, so the last frames go through the queue.
        let frames = 12;
        for frame in 0..frames {
            let plan = renderer
                .prepare_frame(
                    &quad_scene(400, frame as f32),
                    size,
                    260,
                    400,
                    1.0,
                    &mut NoText,
                )
                .unwrap();
            renderer.upload_plan(&plan, 260, 400, 1.0);
        }
        assert!(renderer.upload_staging.queue_writes > 0);
        let scene = quad_scene(400, (frames - 1) as f32);
        let image = renderer
            .render_headless(&scene, size, 1.0, &mut NoText)
            .unwrap();
        let fresh = WgpuRenderer::try_new()
            .unwrap()
            .render_headless(&scene, size, 1.0, &mut NoText)
            .unwrap();
        assert_eq!(image.data, fresh.data);
        // The scene is not all background.
        assert!(image.data.chunks(4).any(|pixel| pixel[..3] == [0, 0, 0]));
    }

    #[test]
    fn an_unchanged_frame_uploads_nothing() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let scene = icon_scene(0..20);
        let size = Size::new(320.0, 16.0);
        let mut live_buffers = |width: u32| {
            for _ in 0..50 {
                let plan = renderer
                    .prepare_frame(&scene, size, 320, 16, 1.0, &mut NoText)
                    .unwrap();
                renderer.upload_plan(&plan, width, 16, 1.0);
            }
            renderer
                .device()
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            renderer.device().get_internal_counters().hal.buffers.read()
        };
        let first = live_buffers(320);
        // Without a submit every upload would stay alive as a staging buffer.
        assert_eq!(live_buffers(320), first);
        assert_eq!(live_buffers(321), first + 1, "a new size is written once");
    }

    #[test]
    fn frames_that_are_not_drawn_release_their_uploads() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let scene = icon_scene(0..20);
        let size = Size::new(320.0, 16.0);
        // An unchanged frame uploads nothing, so every frame gets another width.
        let mut width = 320;
        let mut live_buffers = |frames: usize, flush: bool| {
            for _ in 0..frames {
                let plan = renderer
                    .prepare_frame(&scene, size, 320, 16, 1.0, &mut NoText)
                    .unwrap();
                width = if width == 320 { 321 } else { 320 };
                renderer.upload_plan(&plan, width, 16, 1.0);
                if flush {
                    renderer.flush_uploads();
                }
            }
            renderer
                .device()
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            renderer.device().get_internal_counters().hal.buffers.read()
        };
        let settled = live_buffers(1, true);
        assert!(
            live_buffers(100, false) >= settled + 100,
            "uploads without a submit stay alive"
        );
        assert_eq!(live_buffers(1, true), settled);
        assert_eq!(live_buffers(100, true), settled);
    }

    #[test]
    fn textures_without_an_image_are_released_after_the_frame() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let mut render = |scene: &Scene| {
            renderer
                .render_headless(scene, Size::new(320.0, 16.0), 1.0, &mut NoText)
                .unwrap();
            renderer.images.len()
        };
        let mut layer = Layer::new(LayerId::ROOT);
        layer.items.push(SceneItem::Image(ImagePrimitive {
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            radii: rui_core::geom::Corners::ZERO,
            source: ImageSource::Rgba(Arc::new(Image::new(1, 1, vec![255; 4]))),
            fit: rui_style::ObjectFit::Fill,
            tint: None,
        }));
        let mut scene = Scene::new();
        scene.push_layer(layer);
        assert_eq!(render(&scene), 1);
        drop(scene);
        assert_eq!(render(&icon_scene(0..0)), 0);
    }

    /// Writes a solid-color PNG and returns its path.
    fn write_png_file(name: &str, width: u32, height: u32) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rui_render_cache_test_{}_{name}",
            std::process::id()
        ));
        let data = vec![255u8; (width * height * 4) as usize];
        let size = tiny_skia::IntSize::from_wh(width, height).expect("valid size");
        let pixmap = tiny_skia::Pixmap::from_vec(data, size).expect("valid pixmap");
        let png = pixmap.encode_png().expect("encode png");
        std::fs::write(&path, png).expect("write test file");
        path
    }

    /// Builds a scene drawing each image file in a small rect.
    fn file_image_scene(paths: &[std::path::PathBuf]) -> Scene {
        let mut layer = Layer::new(LayerId::ROOT);
        for (index, path) in paths.iter().enumerate() {
            layer.items.push(SceneItem::Image(ImagePrimitive {
                rect: Rect::new(0.0, index as f32 * 8.0, 8.0, 8.0),
                radii: rui_core::geom::Corners::ZERO,
                source: ImageSource::File(Arc::from(path.to_string_lossy().as_ref())),
                fit: rui_style::ObjectFit::Fill,
                tint: None,
            }));
        }
        let mut scene = Scene::new();
        scene.push_layer(layer);
        scene
    }

    /// Renders one headless frame.
    fn render_frame(renderer: &mut WgpuRenderer, scene: &Scene) {
        renderer
            .render_headless(scene, Size::new(320.0, 200.0), 1.0, &mut NoText)
            .expect("render");
    }

    #[test]
    fn textures_whose_decoded_image_was_evicted_drop_in_the_same_frame() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        // 40 images of ~2 MiB exceed the 64 MiB default, so finishing the
        // empty second frame evicts the oldest decoded images.
        let paths: Vec<_> = (0..40)
            .map(|index| write_png_file(&format!("orphan_{index}"), 736, 736))
            .collect();
        render_frame(&mut renderer, &file_image_scene(&paths));
        render_frame(&mut renderer, &icon_scene(0..0));
        assert!(
            renderer.image_loader.cache_bytes() <= 64 << 20,
            "the default limit holds: {} bytes",
            renderer.image_loader.cache_bytes()
        );
        let orphaned = renderer
            .images
            .values()
            .filter(|entry| entry.image.strong_count() == 0)
            .count();
        assert_eq!(
            orphaned, 0,
            "textures whose decoded image was evicted drop in the same frame"
        );
    }

    #[test]
    fn preload_evicts_over_limit_images_once_they_are_unmounted() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        let paths: Vec<_> = (0..40)
            .map(|index| write_png_file(&format!("preload_{index}"), 736, 736))
            .collect();
        let now = Instant::now();
        renderer.preload_scene_images(&file_image_scene(&paths), now);
        assert!(
            renderer.image_loader.cache_bytes() > 64 << 20,
            "the first preload holds every image: {} bytes",
            renderer.image_loader.cache_bytes()
        );
        // Unmounting everything must free down to the default limit even
        // when no render ever advanced the frame counter.
        renderer.preload_scene_images(&icon_scene(0..0), now);
        assert!(
            renderer.image_loader.cache_bytes() <= 64 << 20,
            "unmounted images are evicted over the default limit: {} bytes",
            renderer.image_loader.cache_bytes()
        );
    }

    #[test]
    fn image_cache_limit_zero_releases_unmounted_images() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        let paths: Vec<_> = (0..40)
            .map(|index| write_png_file(&format!("zero_{index}"), 128, 128))
            .collect();
        render_frame(&mut renderer, &file_image_scene(&paths));
        assert_eq!(renderer.images.len(), 40, "every image has a texture");
        assert!(renderer.image_loader.cache_bytes() > 0);
        renderer.set_image_cache_limit(0);
        assert_eq!(renderer.image_cache_limit(), 0);
        render_frame(&mut renderer, &icon_scene(0..0));
        assert_eq!(
            renderer.images.len(),
            0,
            "limit 0 releases every texture the frame did not draw"
        );
        assert_eq!(
            renderer.image_loader.cache_bytes(),
            0,
            "limit 0 releases every decoded image the frame did not draw"
        );
    }

    #[test]
    fn drawn_images_survive_a_zero_limit() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        renderer.set_image_cache_limit(0);
        let paths: Vec<_> = (0..3)
            .map(|index| write_png_file(&format!("drawn_{index}"), 64, 64))
            .collect();
        let scene = file_image_scene(&paths);
        render_frame(&mut renderer, &scene);
        assert_eq!(
            renderer.images.len(),
            3,
            "what the current frame draws always stays, even over the budget"
        );
        assert!(
            renderer.image_loader.cache_bytes() > 0,
            "drawn images stay decoded"
        );
        render_frame(&mut renderer, &scene);
        assert_eq!(renderer.images.len(), 3, "redrawing keeps them");
        render_frame(&mut renderer, &icon_scene(0..0));
        assert_eq!(renderer.images.len(), 0, "unmounted images are released");
        assert_eq!(renderer.image_loader.cache_bytes(), 0);
    }

    /// Renders one window frame into an offscreen texture.
    fn render_window_frame(renderer: &mut WgpuRenderer, window: WindowId, scene: &Scene) {
        let device = renderer.device().clone();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 320,
                height: 200,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let target = ExternalTarget {
            texture: &texture,
            view: &view,
            format: wgpu::TextureFormat::Rgba8Unorm,
            copy_src: false,
        };
        renderer
            .render_window_to_texture(
                window,
                scene,
                &target,
                Size::new(320.0, 200.0),
                1.0,
                &mut NoText,
            )
            .expect("render window frame");
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll window frame");
    }

    #[test]
    fn partial_frames_prepare_only_damaged_glyphs() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let run = |y: f32| {
            SceneItem::GlyphRun(rui_core::scene::GlyphRun {
                font: rui_core::traits::FontId(0),
                font_size: 10.0,
                color: Rgba::BLACK,
                glyphs: (0..20)
                    .map(|index| rui_core::scene::PositionedGlyph {
                        glyph_id: 1,
                        x: index as f32 * 8.0,
                        y,
                        advance: 8.0,
                        cluster: 0,
                    })
                    .collect(),
            })
        };
        let window = WindowId(937);
        let mut last = 0;
        for step in 0..6 {
            let mut list = Layer::new(LayerId(1));
            list.items
                .extend((0..15).map(|row| run(30.0 + row as f32 * 10.0)));
            let mut root = Layer::new(LayerId::ROOT);
            root.items.push(SceneItem::Layer(list));
            root.items.push(SceneItem::Quad(Quad {
                rect: Rect::new(200.0 + step as f32, 180.0, 10.0, 10.0),
                radii: rui_core::geom::Corners::ZERO,
                fill: Brush::Solid(Rgba::BLACK),
                border: None,
            }));
            let mut scene = Scene::new();
            scene.push_layer(root);
            let before = renderer.prepared_glyphs;
            render_window_frame(&mut renderer, window, &scene);
            last = renderer.prepared_glyphs - before;
            if step == 0 {
                assert_eq!(last, 300);
            }
        }
        assert!(renderer.redrawn_share() < 1.0);
        assert_eq!(last, 0, "no text touches the damage");
    }

    #[test]
    fn partial_frames_keep_undamaged_images_decoded() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        let paths: Vec<_> = (0..2)
            .map(|index| write_png_file(&format!("partial_{index}"), 64, 64))
            .collect();
        let image_item = |path: &std::path::PathBuf, x: f32, y: f32| {
            SceneItem::Image(ImagePrimitive {
                rect: Rect::new(x, y, 16.0, 16.0),
                radii: rui_core::geom::Corners::ZERO,
                source: ImageSource::File(Arc::from(path.to_string_lossy().as_ref())),
                fit: rui_style::ObjectFit::Fill,
                tint: None,
            })
        };
        let window = WindowId(931);
        let mut root = Layer::new(LayerId::ROOT);
        root.items.push(SceneItem::Quad(Quad {
            rect: Rect::new(0.0, 0.0, 320.0, 200.0),
            radii: rui_core::geom::Corners::ZERO,
            fill: rui_core::scene::Brush::Solid(Rgba::WHITE),
            border: None,
        }));
        root.items.push(image_item(&paths[0], 8.0, 8.0));
        root.items.push(image_item(&paths[1], 280.0, 160.0));
        root.items.push(SceneItem::Quad(Quad {
            rect: Rect::new(0.0, 40.0, 10.0, 10.0),
            radii: rui_core::geom::Corners::ZERO,
            fill: rui_core::scene::Brush::Solid(Rgba::BLACK),
            border: None,
        }));
        let moving = root.items.len() - 1;
        let mut scene = Scene::new();
        scene.push_layer(root.clone());
        // Three warmup frames bring the window to partial redraws.
        for _ in 0..3 {
            render_window_frame(&mut renderer, window, &scene);
        }
        assert_eq!(renderer.image_loader.len(), 2, "both images are decoded");
        let bytes = renderer.image_loader.cache_bytes();
        assert!(bytes > 0);
        for step in 0..130 {
            if let Some(SceneItem::Quad(quad)) = root.items.get_mut(moving) {
                quad.rect.origin.x = (step % 20) as f32;
            }
            let mut scene = Scene::new();
            scene.push_layer(root.clone());
            render_window_frame(&mut renderer, window, &scene);
            assert!(
                renderer.redrawn_share() < 1.0,
                "frame {step} should only redraw the damage"
            );
            assert_eq!(
                renderer.image_loader.len(),
                2,
                "frame {step}: the image outside the damage stays decoded"
            );
            assert_eq!(
                renderer.image_loader.cache_bytes(),
                bytes,
                "frame {step}: no image is evicted or reloaded"
            );
        }
        // Damage reaching the second image plans it again without a reload.
        if let Some(SceneItem::Quad(quad)) = root.items.get_mut(moving) {
            quad.rect.origin = Point::new(280.0, 160.0);
        }
        let mut scene = Scene::new();
        scene.push_layer(root.clone());
        render_window_frame(&mut renderer, window, &scene);
        assert_eq!(renderer.image_loader.len(), 2);
        assert_eq!(renderer.image_loader.cache_bytes(), bytes);
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
    }

    #[test]
    fn partial_frames_evict_unmounted_images_over_budget() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        let files = [
            write_png_file("budget_a", 16, 16),
            write_png_file("budget_b", 16, 16),
        ];
        let window = WindowId(934);
        let scene = file_image_scene(&files);
        for _ in 0..4 {
            render_window_frame(&mut renderer, window, &scene);
        }
        assert!(renderer.partials_since_full > 0);
        renderer.set_image_cache_limit(16 * 16 * 4);
        render_window_frame(&mut renderer, window, &file_image_scene(&files[..1]));
        assert!(renderer.redrawn_share() < 1.0);
        assert_eq!(renderer.image_loader.cache_bytes(), 16 * 16 * 4);
        assert_eq!(renderer.image_loader.len(), 1);
        for file in files {
            std::fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn due_retry_redraws_an_unchanged_image() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        let file = write_png_file("retry_partial", 16, 16);
        let scene = file_image_scene(std::slice::from_ref(&file));
        let window = WindowId(935);
        std::fs::remove_file(&file).unwrap();
        // The failure retries on a wall-clock backoff, and a due retry forces a
        // full frame. Slow first frames must not decide this test.
        for _ in 0..200 {
            render_window_frame(&mut renderer, window, &scene);
            if renderer.partials_since_full > 0 {
                break;
            }
        }
        assert!(renderer.partials_since_full > 0);
        // Seed the same failure with an expired deadline without sleeping.
        renderer.image_loader = image_loader::ImageLoader::with_mode(ImageLoadingMode::Sync);
        let past = Instant::now() - std::time::Duration::from_secs(2);
        renderer
            .image_loader
            .load_file(file.to_str().unwrap(), renderer.loader_frame, past);
        assert!(renderer.next_image_wakeup().unwrap() < Instant::now());
        write_png_file("retry_partial", 16, 16);
        render_window_frame(&mut renderer, window, &scene);
        assert_eq!(renderer.redrawn_share(), 1.0);
        assert_eq!(renderer.image_loader.cache_bytes(), 16 * 16 * 4);
        assert!(renderer.next_image_wakeup().is_none());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn completion_outside_damage_invalidates_the_picture() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let file = write_png_file("async_partial", 16, 16);
        let scene = file_image_scene(std::slice::from_ref(&file));
        let window = WindowId(936);
        let (send, receive) = std::sync::mpsc::channel();
        let gate = std::sync::Mutex::new(receive);
        renderer.image_loader.set_test_hook(Arc::new(move |_| {
            gate.lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            None
        }));
        for _ in 0..4 {
            render_window_frame(&mut renderer, window, &scene);
        }
        assert!(renderer.partials_since_full > 0);
        send.send(()).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !renderer.take_image_wakeup() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        render_window_frame(&mut renderer, window, &scene);
        assert_eq!(renderer.redrawn_share(), 1.0);
        assert_eq!(renderer.image_loader.cache_bytes(), 16 * 16 * 4);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn painted_surfaces_redraw_only_when_repainted() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let id = rui_core::scene::SurfaceId(9311);
        surface_paint::register_surface_paint(id, |_cx| Ok(()), || {});
        let window = WindowId(932);
        let mut root = Layer::new(LayerId::ROOT);
        root.items.push(SceneItem::Quad(Quad {
            rect: Rect::new(0.0, 0.0, 320.0, 200.0),
            radii: rui_core::geom::Corners::ZERO,
            fill: rui_core::scene::Brush::Solid(Rgba::WHITE),
            border: None,
        }));
        root.items
            .push(SceneItem::Surface(rui_core::scene::Surface {
                id,
                rect: Rect::new(280.0, 160.0, 16.0, 16.0),
                radii: rui_core::geom::Corners::ZERO,
                opacity: 1.0,
            }));
        root.items.push(SceneItem::Quad(Quad {
            rect: Rect::new(0.0, 40.0, 10.0, 10.0),
            radii: rui_core::geom::Corners::ZERO,
            fill: rui_core::scene::Brush::Solid(Rgba::BLACK),
            border: None,
        }));
        let moving = root.items.len() - 1;
        let mut scene = Scene::new();
        scene.push_layer(root.clone());
        for _ in 0..3 {
            render_window_frame(&mut renderer, window, &scene);
        }
        for step in 0..10 {
            if let Some(SceneItem::Quad(quad)) = root.items.get_mut(moving) {
                quad.rect.origin.x = (step % 20) as f32;
            }
            let mut scene = Scene::new();
            scene.push_layer(root.clone());
            render_window_frame(&mut renderer, window, &scene);
            assert!(
                renderer.redrawn_share() < 1.0,
                "frame {step}: an unchanged painted surface must not force a full redraw"
            );
        }
        let other = WindowId(933);
        let mut scene = Scene::new();
        scene.push_layer(root.clone());
        for _ in 0..4 {
            render_window_frame(&mut renderer, other, &scene);
        }
        surface_paint::request_surface_repaint(id);
        for target in [window, other] {
            render_window_frame(&mut renderer, target, &scene);
            let share = renderer.redrawn_share();
            assert!((0.004..0.02).contains(&share), "surface damage: {share}");
        }
        rui_core::traits::Renderer::window_closed(&mut renderer, other);
        if let Some(SceneItem::Quad(quad)) = root.items.get_mut(moving) {
            quad.rect.origin.x = 5.0;
        }
        let mut scene = Scene::new();
        scene.push_layer(root.clone());
        render_window_frame(&mut renderer, window, &scene);
        assert!(renderer.redrawn_share() < 1.0);
        assert!(surface_paint::unregister_surface_paint(id));
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
    }

    #[test]
    fn mid_size_limit_keeps_the_most_recently_used() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        // Ten images of 16 KiB decoded each; the limit fits five.
        let paths: Vec<_> = (0..10)
            .map(|index| write_png_file(&format!("mru_{index}"), 64, 64))
            .collect();
        let image_bytes = 64 * 64 * 4;
        renderer.set_image_cache_limit(5 * image_bytes);
        let now = Instant::now();
        // The first batch fills the limit; preloading the second, more recent
        // batch evicts the first one least recently used first.
        renderer.preload_scene_images(&file_image_scene(&paths[..5]), now);
        assert_eq!(renderer.image_loader.cache_bytes(), 5 * image_bytes);
        renderer.preload_scene_images(&file_image_scene(&paths[5..]), now);
        assert_eq!(
            renderer.image_loader.cache_bytes(),
            5 * image_bytes,
            "the limit holds while the recent batch is cached"
        );
        let surviving = renderer.image_loader.cached_files();
        assert_eq!(surviving.len(), 5);
        assert!(
            surviving.iter().all(|key| paths[5..]
                .iter()
                .any(|path| path.to_string_lossy() == key.as_str())),
            "the most recently used batch survives: {surviving:?}"
        );
        // Within the budget the recent batch stays cached on unmount; lowering
        // the limit to 0 releases it on the next frame boundary.
        renderer.preload_scene_images(&icon_scene(0..0), now);
        assert_eq!(
            renderer.image_loader.cache_bytes(),
            5 * image_bytes,
            "within the budget the recent batch stays cached"
        );
        renderer.set_image_cache_limit(0);
        renderer.preload_scene_images(&icon_scene(0..0), now);
        assert_eq!(
            renderer.image_loader.cache_bytes(),
            0,
            "limit 0 releases the rest"
        );
    }

    #[test]
    fn unmounted_images_stay_cached_under_the_default_limit() {
        // Documents the reported behavior: under the 64 MiB default, unmounted
        // images stay cached so scrolling back does not decode again. Apps
        // that prefer earlier release lower the limit with
        // `set_image_cache_limit`.
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        renderer.set_image_loading_mode(ImageLoadingMode::Sync);
        let paths: Vec<_> = (0..40)
            .map(|index| write_png_file(&format!("default_{index}"), 128, 128))
            .collect();
        render_frame(&mut renderer, &file_image_scene(&paths));
        let cached = renderer.image_loader.cache_bytes();
        assert!(cached > 0 && cached < 64 << 20);
        render_frame(&mut renderer, &icon_scene(0..0));
        assert_eq!(
            renderer.image_loader.cache_bytes(),
            cached,
            "under the default limit nothing is evicted on unmount"
        );
        assert_eq!(renderer.images.len(), 40);
    }

    /// Builds a scene drawing one RGBA image over the whole 320x200 target.
    fn rgba_scene(image: &Arc<Image>) -> Scene {
        let mut layer = Layer::new(LayerId::ROOT);
        layer.items.push(SceneItem::Image(ImagePrimitive {
            rect: Rect::new(0.0, 0.0, 320.0, 200.0),
            radii: rui_core::geom::Corners::ZERO,
            source: ImageSource::Rgba(Arc::clone(image)),
            fit: rui_style::ObjectFit::Fill,
            tint: None,
        }));
        let mut scene = Scene::new();
        scene.push_layer(layer);
        scene
    }

    /// Renders one window frame and reads the target back as an image.
    fn render_window_capture(
        renderer: &mut WgpuRenderer,
        window: WindowId,
        scene: &Scene,
    ) -> Image {
        let device = renderer.device().clone();
        let queue = renderer.context().queue().clone();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 320,
                height: 200,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let target = ExternalTarget {
            texture: &texture,
            view: &view,
            format: wgpu::TextureFormat::Rgba8Unorm,
            copy_src: true,
        };
        renderer
            .render_window_to_texture(
                window,
                scene,
                &target,
                Size::new(320.0, 200.0),
                1.0,
                &mut NoText,
            )
            .expect("render window frame");
        let bytes_per_row = (320u32 * 4).div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rui-render test readback"),
            size: u64::from(bytes_per_row) * 200,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rui-render test readback encoder"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(200),
                },
            },
            wgpu::Extent3d {
                width: 320,
                height: 200,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("readback poll");
        receiver
            .recv()
            .expect("readback callback dropped")
            .expect("readback mapping failed");
        let mapped = readback
            .slice(..)
            .get_mapped_range()
            .expect("mapped readback range");
        let mut data = Vec::with_capacity(320 * 200 * 4);
        for row in 0..200usize {
            let start = row * bytes_per_row as usize;
            data.extend_from_slice(&mapped[start..start + 320 * 4]);
        }
        drop(mapped);
        readback.unmap();
        Image::new(320, 200, data)
    }

    /// Reads one pixel from a captured RGBA8 image.
    fn captured_pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let offset = (y as usize * image.width as usize + x as usize) * 4;
        image.data[offset..offset + 4].try_into().expect("pixel")
    }

    #[test]
    fn streaming_same_size_images_reuses_textures_and_shows_new_pixels() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let window = WindowId(941);
        // Warm up the window path so partial redraws are active.
        let warmup = Arc::new(Image::new_opaque(8, 8, vec![0u8; 8 * 8 * 4]));
        for _ in 0..3 {
            render_window_frame(&mut renderer, window, &rgba_scene(&warmup));
        }
        drop(warmup);
        // Stream 20 frames, each with a new same-size image of a different
        // solid color. Every frame must show its own color, and the texture
        // count must stay bounded.
        for frame in 0..20u8 {
            let color = [frame.wrapping_mul(12), 100, 200, 255];
            let image = Arc::new(Image::new_opaque(8, 8, color.repeat(64).to_vec()));
            let captured = render_window_capture(&mut renderer, window, &rgba_scene(&image));
            assert_eq!(
                captured_pixel(&captured, 160, 100),
                color,
                "frame {frame} shows its own pixels"
            );
            assert!(
                renderer.images.len() <= 3,
                "frame {frame}: texture count stays bounded, got {}",
                renderer.images.len()
            );
        }
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
    }

    #[test]
    fn translucent_image_after_opaque_in_reused_texture_is_correct() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let window = WindowId(942);
        // Opaque red fills the target.
        let opaque = Arc::new(Image::new_opaque(
            8,
            8,
            [255u8, 0, 0, 255].repeat(64).to_vec(),
        ));
        render_window_frame(&mut renderer, window, &rgba_scene(&opaque));
        drop(opaque);
        // A translucent image of the same size reuses the dead texture. Its
        // pixels must still be premultiplied on upload: half-transparent red
        // (straight [255, 0, 0, 128]) uploads as premultiplied [128, 0, 0, 128]
        // and the target stores that. Skipping the premultiply would leave
        // 255 in the red channel.
        let translucent = Arc::new(Image::new(8, 8, [255u8, 0, 0, 128].repeat(64).to_vec()));
        let captured = render_window_capture(&mut renderer, window, &rgba_scene(&translucent));
        let pixel = captured_pixel(&captured, 160, 100);
        assert!(
            pixel[0] > 100 && pixel[0] < 160 && pixel[3] > 100 && pixel[3] < 160,
            "translucent pixel after opaque reuse is premultiplied: {pixel:?}"
        );
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
    }

    #[test]
    fn live_or_currently_drawn_images_are_never_overwritten() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let window = WindowId(943);
        // Image A stays alive (we hold the Arc) across the next frame.
        let image_a = Arc::new(Image::new_opaque(
            8,
            8,
            [255u8, 0, 0, 255].repeat(64).to_vec(),
        ));
        render_window_frame(&mut renderer, window, &rgba_scene(&image_a));
        assert_eq!(renderer.images.len(), 1);
        // Image B has the same size. A is still alive, so B must get a fresh
        // texture instead of overwriting A's.
        let image_b = Arc::new(Image::new_opaque(
            8,
            8,
            [0u8, 0, 255, 255].repeat(64).to_vec(),
        ));
        render_window_frame(&mut renderer, window, &rgba_scene(&image_b));
        assert_eq!(
            renderer.images.len(),
            2,
            "a live image's texture is not reused"
        );
        // Both images still show their own pixels.
        let captured = render_window_capture(&mut renderer, window, &rgba_scene(&image_a));
        assert_eq!(captured_pixel(&captured, 160, 100), [255, 0, 0, 255]);
        let captured = render_window_capture(&mut renderer, window, &rgba_scene(&image_b));
        assert_eq!(captured_pixel(&captured, 160, 100), [0, 0, 255, 255]);
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
    }

    /// Streams images through reused staging memory and checks every frame
    /// against a renderer that uploads the same image for the first time.
    fn check_streamed_pixels(window: WindowId, width: u32, opaque: bool) {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let height = 300;
        assert!((width * height * 4) as usize >= upload::MIN_POOLED_BYTES);
        for frame in 0..10u32 {
            let image = gradient(width, height, frame, opaque);
            let scene = rgba_scene(&image);
            let streamed = render_window_capture(&mut renderer, window, &scene);
            let mut fresh = WgpuRenderer::try_new().expect("second renderer");
            let expected = render_window_capture(&mut fresh, window, &scene);
            assert_eq!(fresh.staging.len(), 0, "a first upload keeps no memory");
            assert!(streamed == expected, "frame {frame} shows its own pixels");
            assert!(renderer.staging.len() <= 3, "upload memory stays bounded");
        }
        assert!(
            renderer.staging.len() > 0,
            "the stream reuses upload memory"
        );
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
        assert_eq!(renderer.staging.len(), 0, "closing releases the memory");
    }

    #[test]
    fn streamed_images_match_a_first_upload() {
        // 320 pixels give rows of 1280 bytes, which need no padding for the
        // GPU copy; 333 pixels need it.
        for (index, width) in [320, 333].into_iter().enumerate() {
            let window = 950 + index as u64 * 2;
            check_streamed_pixels(WindowId(window), width, true);
            check_streamed_pixels(WindowId(window + 1), width, false);
        }
    }

    /// An image with a gradient that depends on `seed`.
    fn gradient(width: u32, height: u32, seed: u32, opaque: bool) -> Arc<Image> {
        let data = (0..width * height)
            .flat_map(|index| {
                let (x, y) = (index % width, index / width);
                let alpha = if opaque { 255 } else { (x + y + seed) as u8 };
                [(x + seed * 20) as u8, y as u8, (x ^ y) as u8, alpha]
            })
            .collect();
        Arc::new(if opaque {
            Image::new_opaque(width, height, data)
        } else {
            Image::new(width, height, data)
        })
    }

    #[test]
    fn images_prepared_on_another_thread_match_a_direct_upload() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let mut direct = WgpuRenderer::try_new().expect("second renderer");
        let uploader = renderer.image_uploader();
        // The rendezvous channel makes the thread prepare while this one draws.
        let (sender, images) = std::sync::mpsc::sync_channel(0);
        let decoder = std::thread::spawn(move || {
            for seed in 0..12 {
                // 333 pixels need row padding, 320 do not.
                let width = if seed < 6 { 320 } else { 333 };
                let image = gradient(width, 300, seed, seed % 2 == 0);
                let prepared = uploader.prepare(&image);
                sender.send((image, prepared)).expect("send image");
            }
        });
        let window = WindowId(970);
        let mut prepared_count = 0;
        for (image, prepared) in images {
            prepared_count += usize::from(prepared);
            let scene = rgba_scene(&image);
            let actual = render_window_capture(&mut renderer, window, &scene);
            let expected = render_window_capture(&mut direct, window, &scene);
            assert!(actual == expected, "prepared pixels differ");
            assert!(renderer.staging.len() <= 4, "upload memory stays bounded");
        }
        decoder.join().expect("decoder thread");
        assert!(prepared_count >= 10, "only {prepared_count} were prepared");
    }

    #[test]
    fn preparing_is_bounded_and_reuses_memory_of_dropped_images() {
        let Ok(renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let uploader = renderer.image_uploader();
        assert!(!uploader.prepare(&gradient(8, 8, 0, true)), "too small");
        let short = Arc::new(Image::new_opaque(320, 300, vec![0; 16]));
        assert!(!uploader.prepare(&short), "missing pixels");
        assert_eq!(renderer.staging.len(), 0);

        let waiting: Vec<_> = (0..4).map(|seed| gradient(320, 300, seed, true)).collect();
        for image in &waiting {
            assert!(uploader.prepare(image));
            assert!(uploader.prepare(image), "preparing twice is harmless");
        }
        let next = gradient(320, 300, 9, true);
        assert!(!uploader.prepare(&next), "too many images wait");
        drop(waiting);
        assert!(uploader.prepare(&next), "dropped images free their memory");
        assert_eq!(renderer.staging.len(), 4);
    }

    #[test]
    fn upload_memory_is_released_after_the_stream_ends() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let window = WindowId(960);
        let mut image = Arc::new(Image::new_opaque(1, 1, vec![255; 4]));
        for frame in 0..6u8 {
            image = Arc::new(Image::new_opaque(320, 300, vec![frame; 320 * 300 * 4]));
            render_window_capture(&mut renderer, window, &rgba_scene(&image));
        }
        assert!(renderer.staging.len() > 0);
        let scene = rgba_scene(&image);
        for _ in 0..125 {
            render_window_frame(&mut renderer, window, &scene);
        }
        assert_eq!(renderer.staging.len(), 0);
    }

    #[test]
    fn different_size_image_gets_a_new_texture() {
        let Ok(mut renderer) = WgpuRenderer::try_new() else {
            return;
        };
        let window = WindowId(944);
        let small = Arc::new(Image::new_opaque(
            8,
            8,
            [255u8, 0, 0, 255].repeat(64).to_vec(),
        ));
        render_window_frame(&mut renderer, window, &rgba_scene(&small));
        drop(small);
        assert_eq!(renderer.images.len(), 1);
        // A different size cannot reuse the dead texture.
        let large = Arc::new(Image::new_opaque(
            16,
            16,
            [0u8, 0, 255, 255].repeat(256).to_vec(),
        ));
        render_window_frame(&mut renderer, window, &rgba_scene(&large));
        assert_eq!(
            renderer.images.len(),
            2,
            "a different size gets a new texture"
        );
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
    }
}
