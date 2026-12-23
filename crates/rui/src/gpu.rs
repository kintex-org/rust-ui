//! GPU types for applications sharing a wgpu device with rust-ui.
//!
//! This module re-exports the wgpu types that applications need when they
//! render their own content into textures displayed through the `Viewport`
//! or `Surface` types. Applications should use these re-exports
//! instead of depending on wgpu directly, so the wgpu version stays aligned
//! with the renderer.
//!
//! # Sharing a device
//!
//! Pass a [`GpuContext`](crate::render::GpuContext) to
//! [`App::with_gpu_context`](crate::app::App::with_gpu_context) to share the
//! device and queue between the application and the UI renderer. Textures
//! created with this device can be registered via
//! [`WgpuRenderer::register_surface`](crate::render::WgpuRenderer::register_surface)
//! and displayed with `SceneItem::Surface`.
//!
//! # Synchronization
//!
//! wgpu executes queue submissions in order. The application must submit its
//! rendering commands before the renderer submits the frame that displays the
//! texture. The application signals a new frame by changing a signal or
//! calling `TreeHandle::request_frame`.
//!
//! # Formats
//!
//! Surface textures must use a filterable float format (for example
//! `Rgba8Unorm`), be single-sampled 2D textures with one array layer, and
//! include `TEXTURE_BINDING` in their usage flags. They must hold
//! **premultiplied** sRGB values (color channels already multiplied by alpha),
//! because the image pipeline samples them directly. For sRGB formats the
//! renderer creates a non-sRGB view, which wgpu only allows when the texture
//! lists the non-sRGB format in `view_formats`; using the non-sRGB format
//! directly needs no entry.
//!
//! # Example
//!
//! ```no_run
//! use rui::gpu::{Device, Texture, TextureDescriptor, TextureFormat, TextureUsages, Extent3d, TextureDimension};
//!
//! fn create_texture(device: &Device) -> Texture {
//!     device.create_texture(&TextureDescriptor {
//!         label: Some("app texture"),
//!         size: Extent3d { width: 256, height: 256, depth_or_array_layers: 1 },
//!         mip_level_count: 1,
//!         sample_count: 1,
//!         dimension: TextureDimension::D2,
//!         format: TextureFormat::Rgba8Unorm,
//!         usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
//!         view_formats: &[],
//!         texture_binding_view_dimension: None,
//!     })
//! }
//! ```

pub use rui_render::GpuContext;
pub use rui_render::wgpu::{
    Adapter, BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResource, BindingType, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferBinding, BufferBindingType,
    BufferDescriptor, BufferUsages, Color, ColorTargetState, ColorWrites, CommandEncoder,
    CommandEncoderDescriptor, CompareFunction, CompositeAlphaMode, DepthBiasState,
    DepthStencilState, Device, DeviceDescriptor, Extent3d, Features, FilterMode, FragmentState,
    FrontFace, IndexFormat, Instance, InstanceDescriptor, Limits, LoadOp, MultisampleState,
    Operations, Origin3d, PipelineCompilationOptions, PipelineLayout, PipelineLayoutDescriptor,
    PollType, PowerPreference, PresentMode, PrimitiveState, PrimitiveTopology, Queue, RenderPass,
    RenderPassColorAttachment, RenderPassDepthStencilAttachment, RenderPassDescriptor,
    RenderPipeline, RenderPipelineDescriptor, RequestAdapterOptions, Sampler, SamplerBindingType,
    SamplerDescriptor, ShaderModule, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    StencilState, StoreOp, Surface, SurfaceConfiguration, SurfaceTexture, TexelCopyBufferInfo,
    TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView,
    TextureViewDescriptor, TextureViewDimension, VertexAttribute, VertexBufferLayout, VertexFormat,
    VertexState, VertexStepMode,
};
