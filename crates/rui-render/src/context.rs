//! GPU device, queue, window surface, and headless target context.
//!
//! [`GpuContext`] owns the wgpu [`wgpu::Device`] and [`wgpu::Queue`]. A renderer creates
//! its own context in [`WgpuRenderer::try_new`](crate::WgpuRenderer::try_new);
//! an application that already renders with wgpu can share its device through
//! [`GpuContext::from_parts`] and [`WgpuRenderer::with_context`](crate::WgpuRenderer::with_context).
//!
//! # Color space
//!
//! Blending happens in sRGB space like in a browser. Scene colors are
//! straight-alpha sRGB and shaders premultiply them in sRGB; image and color
//! glyph textures are uploaded premultiplied and sampled directly. Everything
//! blends with `One` / `OneMinusSrcAlpha` into non-sRGB (`Unorm`) targets
//! without automatic sRGB conversion. Offscreen targets use
//! [`OFFSCREEN_FORMAT`] (`Rgba8Unorm`),
//! and window surfaces prefer a non-sRGB format from the surface capabilities
//! (or a non-sRGB view format). If neither is offered, the sRGB format is used
//! as a fallback so window creation still succeeds; that fallback is subject to
//! the backend's automatic sRGB conversion. Readback unpremultiplies in sRGB and
//! returns straight-alpha RGBA8 pixels in the layout documented by
//! [`rui_core::scene::Image`].

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::task::{Context as TaskContext, Poll, Wake, Waker};
use std::thread;

use raw_window_handle::{HandleError, HasDisplayHandle, HasWindowHandle};
use rui_core::scene::Image;
use rui_core::traits::{RenderError, WindowHandle};
use wgpu::{
    BufferAsyncError, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, CompositeAlphaMode,
    DeviceDescriptor, DownlevelFlags, Extent3d, InstanceDescriptor, MapMode, Origin3d, PollType,
    RequestAdapterOptions, SurfaceConfiguration, TexelCopyBufferInfo, TexelCopyBufferLayout,
    TexelCopyTextureInfo, TextureAspect, TextureDescriptor, TextureDimension, TextureFormat,
    TextureUsages, TextureView, TextureViewDescriptor,
};

/// Texture format of offscreen targets (headless capture and layer textures).
pub const OFFSCREEN_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Minimal executor for the immediately-ready futures used during wgpu setup
/// and error-scope pops.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    struct ThreadWaker(thread::Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = TaskContext::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

/// Owned wgpu device and queue plus the instance used for surface creation.
/// Cloning shares the same instance, adapter, device, and queue.
///
/// # Example
///
/// ```no_run
/// use rui_render::GpuContext;
///
/// let context = GpuContext::new().expect("a GPU adapter is available");
/// let _device = context.device();
/// let _queue = context.queue();
/// ```
#[derive(Clone)]
pub struct GpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Set by the device-lost callback when the GPU device is lost (driver
    /// reset, TDR, eGPU removal, or an explicit `Device::destroy`). Shared
    /// across clones so every handle observes the loss.
    device_lost: Arc<AtomicBool>,
    /// Whether this context created its own device (`new`) or wraps one owned
    /// by the application (`from_parts`). The app runner only rebuilds the
    /// renderer when the context owns the device.
    owns_device: bool,
}

impl GpuContext {
    /// Requests an adapter and creates a device without a window.
    ///
    /// Returns an error when no wgpu adapter is available on this machine.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// let context = GpuContext::new().unwrap();
    /// let _adapter = context.adapter();
    /// ```
    pub fn new() -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|error| RenderError::Other(format!("no wgpu adapter: {error}")))?;
        let required_limits = adapter.limits();
        let (device, queue) = block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("rui-render device"),
            required_features: wgpu::Features::empty(),
            required_limits,
            ..Default::default()
        }))
        .map_err(|error| RenderError::Other(format!("device request failed: {error}")))?;
        let device_lost = Arc::new(AtomicBool::new(false));
        let lost_flag = Arc::clone(&device_lost);
        device.set_device_lost_callback(move |_reason, _message| {
            lost_flag.store(true, Ordering::SeqCst);
        });
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            device_lost,
            owns_device: true,
        })
    }

    /// Creates a context from an instance, adapter, device, and queue owned by
    /// the application.
    ///
    /// The application must pass the same instance and adapter that created the
    /// surface and device; a surface from another instance cannot be used with
    /// the shared device.
    ///
    /// This installs a device-lost callback on the device, replacing any
    /// callback the application registered itself (wgpu keeps only one). Use
    /// [`GpuContext::is_device_lost`] to observe the loss; applications running
    /// through `rui::app::App` are notified through `App::on_device_lost`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// fn share(
    ///     instance: wgpu::Instance,
    ///     adapter: wgpu::Adapter,
    ///     device: wgpu::Device,
    ///     queue: wgpu::Queue,
    /// ) -> GpuContext {
    ///     GpuContext::from_parts(instance, adapter, device, queue)
    /// }
    /// ```
    pub fn from_parts(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Self {
        let device_lost = Arc::new(AtomicBool::new(false));
        let lost_flag = Arc::clone(&device_lost);
        device.set_device_lost_callback(move |_reason, _message| {
            lost_flag.store(true, Ordering::SeqCst);
        });
        Self {
            instance,
            adapter,
            device,
            queue,
            device_lost,
            owns_device: false,
        }
    }

    /// Returns the wgpu device.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// fn device(context: &GpuContext) -> &wgpu::Device {
    ///     context.device()
    /// }
    /// ```
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Returns the wgpu queue.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// fn queue(context: &GpuContext) -> &wgpu::Queue {
    ///     context.queue()
    /// }
    /// ```
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Returns the wgpu instance used for surface creation.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// fn instance(context: &GpuContext) -> &wgpu::Instance {
    ///     context.instance()
    /// }
    /// ```
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    /// Returns the adapter belonging to the instance and device of this context.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// fn adapter(context: &GpuContext) -> &wgpu::Adapter {
    ///     context.adapter()
    /// }
    /// ```
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// Returns whether the GPU device was lost (driver reset, TDR, eGPU
    /// removal, or an explicit `Device::destroy`).
    ///
    /// The flag is set by wgpu's device-lost callback and shared across clones
    /// of this context. Once set it stays set; the context must not be used for
    /// rendering anymore.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// let context = GpuContext::new().unwrap();
    /// assert!(!context.is_device_lost());
    /// ```
    pub fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::SeqCst)
    }

    /// Returns whether this context created its own device ([`GpuContext::new`])
    /// or wraps a device owned by the application ([`GpuContext::from_parts`]).
    ///
    /// The app runner uses this to decide whether it may rebuild the renderer
    /// after a device loss: contexts that own their device are rebuilt,
    /// application-owned devices are left under the application's control.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::GpuContext;
    ///
    /// let context = GpuContext::new().unwrap();
    /// assert!(context.owns_device());
    /// ```
    pub fn owns_device(&self) -> bool {
        self.owns_device
    }
}

/// Forwards raw-window-handle traits from a shared [`WindowHandle`] to wgpu.
struct HandleWrapper(Arc<dyn WindowHandle>);

impl HasWindowHandle for HandleWrapper {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        self.0.window_handle()
    }
}

impl HasDisplayHandle for HandleWrapper {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
        self.0.display_handle()
    }
}

/// Result of polling a window surface for the next frame.
pub(crate) enum SurfacePoll<T> {
    Frame(T),
    Skipped,
    Occluded,
    Outdated,
    Lost,
    Error(RenderError),
}

/// Surface operations needed to recover from outdated, lost, or occluded surfaces.
pub(crate) trait SurfaceControl {
    type Frame;
    fn acquire(&mut self) -> SurfacePoll<Self::Frame>;
    fn reconfigure(&mut self);
    fn drop_surface(&mut self);
    fn recreate(&mut self) -> Result<(), RenderError>;
    /// Recreates an occluded surface while preserving the old one for presentation.
    /// Returns `false` when this occlusion episode already has a parked surface.
    fn recreate_after_occluded(&mut self) -> Result<bool, RenderError>;
}

/// Drives surface acquisition, reconfiguring on `Outdated`, recreating on
/// `Lost` after the old surface has been dropped, and retrying `Occluded` once
/// with a replacement surface.
pub(crate) fn drive_surface<C: SurfaceControl>(
    control: &mut C,
) -> Result<Option<C::Frame>, RenderError> {
    let mut reconfigured = false;
    let mut recreated = false;
    let mut occluded_retried = false;
    loop {
        match control.acquire() {
            SurfacePoll::Frame(frame) => return Ok(Some(frame)),
            SurfacePoll::Skipped => return Ok(None),
            SurfacePoll::Occluded => {
                if occluded_retried {
                    return Ok(None);
                }
                occluded_retried = true;
                if !control.recreate_after_occluded()? {
                    return Ok(None);
                }
            }
            SurfacePoll::Error(error) => return Err(error),
            SurfacePoll::Outdated => {
                if reconfigured {
                    return Err(RenderError::SurfaceLost);
                }
                reconfigured = true;
                control.reconfigure();
            }
            SurfacePoll::Lost => {
                if recreated {
                    return Err(RenderError::SurfaceLost);
                }
                recreated = true;
                control.drop_surface();
                control.recreate()?;
            }
        }
    }
}

/// Chooses a non-sRGB surface format (or a non-sRGB view format) for sRGB-space
/// browser-like blending.
///
/// Returns `(surface_format, view_format, view_formats)` for the surface
/// configuration. When no non-sRGB format is offered and view formats are not
/// supported, the sRGB format is used as a documented fallback.
fn choose_surface_format(
    formats: &[TextureFormat],
    supports_view_formats: bool,
) -> Result<(TextureFormat, TextureFormat, Vec<TextureFormat>), RenderError> {
    if formats.is_empty() {
        return Err(RenderError::Other(String::from(
            "surface offers no compatible formats for this adapter",
        )));
    }
    if let Some(format) = formats
        .iter()
        .copied()
        .find(|format| !format.has_srgb_suffix())
    {
        return Ok((format, format, Vec::new()));
    }
    let format = formats[0];
    let non_srgb = format.remove_srgb_suffix();
    if non_srgb != format && supports_view_formats {
        return Ok((format, non_srgb, vec![non_srgb]));
    }
    // No non-sRGB surface and no view-format support: fall back to the only
    // available format instead of failing to create a window.
    Ok((format, format, Vec::new()))
}

/// Chooses the composite alpha mode for a window surface.
///
/// Opaque windows keep `Auto`, the wgpu default. Transparent windows need a
/// mode whose alpha channel the compositor respects. The renderer's shaders
/// premultiply scene colors and blend with `One`/`OneMinusSrcAlpha` into a
/// target cleared to alpha 0, so the presented frame already holds
/// premultiplied alpha and `PreMultiplied` matches that output directly.
///
/// `PostMultiplied` expects straight alpha. Converting would require an extra
/// present pass (unpremultiply shader + intermediate texture), which is not
/// implemented; `PostMultiplied` is therefore never selected. This conversion
/// is **untested** on macOS (no surface offers PostMultiplied there).
/// `Inherit` leaves the convention to the platform. When no usable mode exists
/// the surface stays opaque and the caller logs once.
pub(crate) fn choose_alpha_mode(
    modes: &[CompositeAlphaMode],
    transparent: bool,
) -> CompositeAlphaMode {
    if !transparent {
        return CompositeAlphaMode::Auto;
    }
    if modes.contains(&CompositeAlphaMode::PreMultiplied) {
        return CompositeAlphaMode::PreMultiplied;
    }
    // PostMultiplied is deliberately not selected: the renderer outputs
    // premultiplied alpha and has no conversion pass to straight alpha.
    if modes.contains(&CompositeAlphaMode::Opaque) {
        CompositeAlphaMode::Opaque
    } else {
        CompositeAlphaMode::Auto
    }
}

/// A cached window surface together with its current configuration.
pub(crate) struct WindowSurface {
    surface: wgpu::Surface<'static>,
    pub(crate) config: SurfaceConfiguration,
    /// Format used for rendering and pipelines (non-sRGB view format).
    pub(crate) format: TextureFormat,
    /// Format the swapchain itself is configured with.
    pub(crate) surface_format: TextureFormat,
}

impl WindowSurface {
    /// Creates and configures a surface for the given window handle.
    pub(crate) fn create(
        context: &GpuContext,
        handle: Arc<dyn WindowHandle>,
        width: u32,
        height: u32,
        transparent: bool,
    ) -> Result<Self, RenderError> {
        let surface = context
            .instance
            .create_surface(HandleWrapper(handle))
            .map_err(|error| RenderError::Other(format!("surface creation failed: {error}")))?;
        let capabilities = surface.get_capabilities(&context.adapter);
        let supports_view_formats = context
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(DownlevelFlags::SURFACE_VIEW_FORMATS);
        let (surface_format, view_format, view_formats) =
            choose_surface_format(&capabilities.formats, supports_view_formats)?;
        let alpha_mode = choose_alpha_mode(&capabilities.alpha_modes, transparent);
        if transparent && alpha_mode != CompositeAlphaMode::PreMultiplied {
            eprintln!(
                "rust-ui: transparent window requested, but the surface offers no premultiplied alpha mode; staying opaque"
            );
        }
        let adapter = &context.adapter;
        let mut config = surface
            .get_default_config(adapter, width.max(1), height.max(1))
            .ok_or(RenderError::SurfaceLost)?;
        config.width = width.max(1);
        config.height = height.max(1);
        config.format = surface_format;
        config.view_formats = view_formats;
        config.alpha_mode = alpha_mode;
        // Backdrop blurs copy out of the current window texture when the
        // format allows it; request COPY_SRC when the surface supports it.
        if capabilities.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        surface.configure(&context.device, &config);
        Ok(Self {
            surface,
            config,
            format: view_format,
            surface_format,
        })
    }

    /// Reconfigures the surface when the physical size changed.
    pub(crate) fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.config.width == width && self.config.height == height {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(device, &self.config);
    }

    /// Reconfigures the existing surface (used for `Outdated`).
    pub(crate) fn reconfigure(&mut self, device: &wgpu::Device) {
        self.surface.configure(device, &self.config);
    }

    /// Detaches the platform layer on the window's UI thread before the
    /// surface is dropped.
    #[cfg(target_os = "macos")]
    #[allow(unsafe_code)]
    pub(crate) fn remove_platform_layer(&self) {
        // SAFETY: this macOS window surface uses the Metal backend. The guard
        // borrows the live surface and is dropped before the surface itself;
        // no raw resource is destroyed through the guard.
        let hal = unsafe { self.surface.as_hal::<wgpu::hal::api::Metal>() };
        if let Some(hal) = hal {
            hal.render_layer().lock().removeFromSuperlayer();
        }
    }

    /// Detaches the platform layer before the surface is dropped. Other
    /// platforms do not attach a separate layer per surface.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn remove_platform_layer(&self) {}

    /// Creates a view with the render format, using the non-sRGB view format
    /// when the swapchain itself is sRGB.
    pub(crate) fn texture_view(&self, texture: &wgpu::Texture) -> TextureView {
        if self.format != self.surface_format {
            texture.create_view(&TextureViewDescriptor {
                format: Some(self.format),
                ..Default::default()
            })
        } else {
            texture.create_view(&TextureViewDescriptor::default())
        }
    }

    /// Polls the next frame without recovering the surface.
    pub(crate) fn acquire(&self) -> SurfacePoll<wgpu::SurfaceTexture> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => SurfacePoll::Frame(texture),
            wgpu::CurrentSurfaceTexture::Timeout => SurfacePoll::Skipped,
            wgpu::CurrentSurfaceTexture::Occluded => SurfacePoll::Occluded,
            wgpu::CurrentSurfaceTexture::Outdated => SurfacePoll::Outdated,
            wgpu::CurrentSurfaceTexture::Lost => SurfacePoll::Lost,
            wgpu::CurrentSurfaceTexture::Validation => SurfacePoll::Error(RenderError::Other(
                String::from("surface validation error while acquiring the next frame"),
            )),
        }
    }
}

/// Offscreen render target with a readback path to RGBA8 and PNG.
///
/// `HeadlessTarget` owns a non-sRGB `Rgba8Unorm` texture (sRGB-space blending)
/// and the staging buffer used to read it back. It is used by [`Renderer::capture`](rui_core::traits::Renderer::capture)
/// and can be created directly when an application wants to render into an
/// offscreen texture through a renderer.
///
/// # Example
///
/// ```no_run
/// use rui_render::{GpuContext, HeadlessTarget};
/// use rui_render::image_to_png;
///
/// let context = GpuContext::new().unwrap();
/// let target = HeadlessTarget::new(context.device(), 64, 64).unwrap();
/// assert_eq!(target.width, 64);
/// let image = target.read_rgba(context.device(), context.queue()).unwrap();
/// let png = image_to_png(&image).unwrap();
/// assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
/// ```
pub struct HeadlessTarget {
    /// Width of the target texture in physical pixels.
    pub width: u32,
    /// Height of the target texture in physical pixels.
    pub height: u32,
    texture: wgpu::Texture,
    view: TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
}

impl HeadlessTarget {
    /// Creates an offscreen target of the given physical pixel size.
    ///
    /// Zero dimensions are clamped to one pixel. Sizes above the device's
    /// `max_texture_dimension_2d` return a clear error instead of reaching wgpu
    /// validation.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{GpuContext, HeadlessTarget};
    ///
    /// let context = GpuContext::new().unwrap();
    /// let target = HeadlessTarget::new(context.device(), 32, 16).unwrap();
    /// assert_eq!((target.width, target.height), (32, 16));
    /// ```
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Result<Self, RenderError> {
        let width = width.max(1);
        let height = height.max(1);
        let max = device.limits().max_texture_dimension_2d;
        if width > max || height > max {
            return Err(RenderError::Other(format!(
                "target size {width}x{height} exceeds max texture dimension {max}"
            )));
        }
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("rui-render headless target"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        let bytes_per_row = padded_bytes_per_row(width);
        let readback = device.create_buffer(&BufferDescriptor {
            label: Some("rui-render readback"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Ok(Self {
            width,
            height,
            texture,
            view,
            readback,
            bytes_per_row,
        })
    }

    /// Returns the render target view.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{GpuContext, HeadlessTarget};
    ///
    /// let context = GpuContext::new().unwrap();
    /// let target = HeadlessTarget::new(context.device(), 8, 8).unwrap();
    /// let _view = target.view();
    /// ```
    pub fn view(&self) -> &TextureView {
        &self.view
    }

    /// Returns the backing texture.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{GpuContext, HeadlessTarget};
    ///
    /// let context = GpuContext::new().unwrap();
    /// let target = HeadlessTarget::new(context.device(), 8, 8).unwrap();
    /// let _texture = target.texture();
    /// ```
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// Reads the current texture contents back as straight-alpha RGBA8.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{GpuContext, HeadlessTarget};
    ///
    /// let context = GpuContext::new().unwrap();
    /// let target = HeadlessTarget::new(context.device(), 4, 4).unwrap();
    /// let image = target.read_rgba(context.device(), context.queue()).unwrap();
    /// assert_eq!((image.width, image.height), (4, 4));
    /// ```
    pub fn read_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Image, RenderError> {
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("rui-render readback encoder"),
        });
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);

        let (sender, receiver) = mpsc::channel::<Result<(), BufferAsyncError>>();
        self.readback.map_async(MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(PollType::wait_indefinitely())
            .map_err(|error| RenderError::Other(format!("readback poll failed: {error}")))?;
        let map_result = receiver
            .recv()
            .map_err(|_| RenderError::Other(String::from("readback callback dropped")))?;
        if let Err(error) = map_result {
            return Err(RenderError::Other(format!(
                "readback buffer mapping failed: {error}"
            )));
        }

        let view = self
            .readback
            .slice(..)
            .get_mapped_range()
            .map_err(|error| {
                RenderError::Other(format!("mapped readback range failed: {error}"))
            })?;
        let row_bytes = self.width as usize * 4;
        let stride = self.bytes_per_row as usize;
        let mut data = Vec::with_capacity(row_bytes * self.height as usize);
        for row in 0..self.height as usize {
            let start = row * stride;
            data.extend_from_slice(&view[start..start + row_bytes]);
        }
        drop(view);
        self.readback.unmap();

        unpremultiply(&mut data);
        Ok(Image::new(self.width, self.height, data))
    }

    /// Reads the current texture back and encodes it as PNG.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_render::{GpuContext, HeadlessTarget};
    ///
    /// let context = GpuContext::new().unwrap();
    /// let target = HeadlessTarget::new(context.device(), 4, 4).unwrap();
    /// let png = target.read_png(context.device(), context.queue()).unwrap();
    /// assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
    /// ```
    pub fn read_png(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<u8>, RenderError> {
        let image = self.read_rgba(device, queue)?;
        image_to_png(&image)
    }
}

/// Encodes a straight-alpha RGBA8 image as PNG.
///
/// The encoder goes through `tiny-skia`: pixels are premultiplied for the pixmap
/// and demultiplied again by `tiny-skia`'s PNG writer. Opaque pixels round-trip
/// exactly; translucent pixels may differ by one or two steps per channel.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_render::image_to_png;
///
/// let image = Image::new(1, 1, vec![255, 0, 0, 255]);
/// let png = image_to_png(&image).unwrap();
/// assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
/// ```
pub fn image_to_png(image: &Image) -> Result<Vec<u8>, RenderError> {
    let expected = image.width as usize * image.height as usize * 4;
    if image.data.len() != expected {
        return Err(RenderError::Other(format!(
            "image data length {} does not match {}x{} RGBA8",
            image.data.len(),
            image.width,
            image.height
        )));
    }
    let mut premultiplied = image.data.clone();
    for pixel in premultiplied.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for value in &mut pixel[..3] {
            *value = ((u32::from(*value) * alpha + 127) / 255) as u8;
        }
    }
    let size = tiny_skia::IntSize::from_wh(image.width, image.height)
        .ok_or_else(|| RenderError::Other(String::from("image dimensions out of range")))?;
    let pixmap = tiny_skia::Pixmap::from_vec(premultiplied, size)
        .ok_or_else(|| RenderError::Other(String::from("invalid pixmap data")))?;
    pixmap
        .encode_png()
        .map_err(|error| RenderError::Other(format!("png encoding failed: {error}")))
}

/// Decodes PNG bytes into a straight-alpha RGBA8 image.
///
/// Opaque pixels round-trip through [`image_to_png`] and this function
/// exactly; translucent pixels may differ by one or two steps per channel
/// because PNG stores straight alpha while `tiny-skia` works premultiplied.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_render::{image_to_png, png_to_image};
///
/// let image = Image::new(1, 1, vec![12, 34, 56, 255]);
/// let png = image_to_png(&image).unwrap();
/// let decoded = png_to_image(&png).unwrap();
/// assert_eq!((decoded.width, decoded.height), (1, 1));
/// assert_eq!(decoded.data, image.data);
/// ```
pub fn png_to_image(bytes: &[u8]) -> Result<Image, RenderError> {
    let pixmap = tiny_skia::Pixmap::decode_png(bytes)
        .map_err(|error| RenderError::Other(format!("png decoding failed: {error}")))?;
    let width = pixmap.width();
    let height = pixmap.height();
    let data = pixmap.take_demultiplied();
    Ok(Image::new(width, height, data))
}

/// Bytes per row for texture to buffer copies, aligned to 256 bytes.
fn padded_bytes_per_row(width: u32) -> u32 {
    let unpadded = width * 4;
    unpadded.div_ceil(256) * 256
}

/// Converts premultiplied sRGB readback pixels into straight-alpha RGBA8.
fn unpremultiply(data: &mut [u8]) {
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            *pixel = [0, 0, 0, 0];
            continue;
        }
        if alpha == 255 {
            continue;
        }
        for value in &mut pixel[..3] {
            let straight = (u32::from(*value) * 255 + alpha / 2) / alpha;
            *value = straight.min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formats(list: &[TextureFormat]) -> Vec<TextureFormat> {
        list.to_vec()
    }

    #[test]
    fn surface_format_prefers_a_non_srgb_format() {
        let available = formats(&[
            TextureFormat::Bgra8UnormSrgb,
            TextureFormat::Bgra8Unorm,
            TextureFormat::Rgba8UnormSrgb,
        ]);
        let (surface, view, extra) = choose_surface_format(&available, false).unwrap();
        assert_eq!(surface, TextureFormat::Bgra8Unorm);
        assert_eq!(view, TextureFormat::Bgra8Unorm);
        assert!(extra.is_empty());
    }

    #[test]
    fn surface_format_uses_a_non_srgb_view_when_supported() {
        let available = formats(&[TextureFormat::Bgra8UnormSrgb]);
        let (surface, view, extra) = choose_surface_format(&available, true).unwrap();
        assert_eq!(surface, TextureFormat::Bgra8UnormSrgb);
        assert_eq!(view, TextureFormat::Bgra8Unorm);
        assert_eq!(extra, vec![TextureFormat::Bgra8Unorm]);
    }

    #[test]
    fn surface_format_falls_back_to_srgb_without_view_formats() {
        let available = formats(&[TextureFormat::Bgra8UnormSrgb]);
        let (surface, view, extra) = choose_surface_format(&available, false).unwrap();
        assert_eq!(surface, TextureFormat::Bgra8UnormSrgb);
        assert_eq!(view, TextureFormat::Bgra8UnormSrgb);
        assert!(extra.is_empty());
    }

    #[test]
    fn surface_format_rejects_empty_capabilities() {
        assert!(choose_surface_format(&[], true).is_err());
    }

    #[test]
    fn alpha_mode_keeps_auto_for_opaque_windows() {
        let modes = [
            CompositeAlphaMode::Opaque,
            CompositeAlphaMode::PreMultiplied,
        ];
        assert_eq!(choose_alpha_mode(&modes, false), CompositeAlphaMode::Auto);
        assert_eq!(choose_alpha_mode(&[], false), CompositeAlphaMode::Auto);
    }

    #[test]
    fn alpha_mode_prefers_premultiplied_for_transparent_windows() {
        // macOS metal offers exactly these two modes.
        let modes = [
            CompositeAlphaMode::Opaque,
            CompositeAlphaMode::PreMultiplied,
        ];
        assert_eq!(
            choose_alpha_mode(&modes, true),
            CompositeAlphaMode::PreMultiplied
        );
        // Windows DXGI offers several; premultiplied still wins because it
        // matches the renderer's output convention.
        let modes = [
            CompositeAlphaMode::Auto,
            CompositeAlphaMode::Inherit,
            CompositeAlphaMode::Opaque,
            CompositeAlphaMode::PostMultiplied,
            CompositeAlphaMode::PreMultiplied,
        ];
        assert_eq!(
            choose_alpha_mode(&modes, true),
            CompositeAlphaMode::PreMultiplied
        );
    }

    #[test]
    fn alpha_mode_stays_opaque_without_a_usable_mode() {
        // PostMultiplied expects straight alpha and Inherit leaves the
        // convention to the platform; neither matches the renderer's
        // premultiplied output, so the surface stays opaque.
        let modes = [
            CompositeAlphaMode::Opaque,
            CompositeAlphaMode::PostMultiplied,
            CompositeAlphaMode::Inherit,
        ];
        assert_eq!(choose_alpha_mode(&modes, true), CompositeAlphaMode::Opaque);
        assert_eq!(
            choose_alpha_mode(&[CompositeAlphaMode::PostMultiplied], true),
            CompositeAlphaMode::Auto
        );
        assert_eq!(choose_alpha_mode(&[], true), CompositeAlphaMode::Auto);
    }

    struct FakeSurface {
        polls: Vec<SurfacePoll<u32>>,
        log: Vec<&'static str>,
        recreate_error: bool,
    }

    impl SurfaceControl for FakeSurface {
        type Frame = u32;

        fn acquire(&mut self) -> SurfacePoll<u32> {
            self.log.push("acquire");
            if self.polls.is_empty() {
                SurfacePoll::Skipped
            } else {
                self.polls.remove(0)
            }
        }

        fn reconfigure(&mut self) {
            self.log.push("reconfigure");
        }

        fn drop_surface(&mut self) {
            self.log.push("drop");
        }

        fn recreate(&mut self) -> Result<(), RenderError> {
            self.log.push("recreate");
            if self.recreate_error {
                Err(RenderError::OutOfMemory)
            } else {
                Ok(())
            }
        }

        fn recreate_after_occluded(&mut self) -> Result<bool, RenderError> {
            self.log.push("recreate-occluded");
            if self.recreate_error {
                Err(RenderError::OutOfMemory)
            } else {
                Ok(true)
            }
        }
    }

    #[test]
    fn drive_surface_reconfigures_outdated_without_recreating() {
        let mut surface = FakeSurface {
            polls: vec![SurfacePoll::Outdated, SurfacePoll::Frame(7)],
            log: Vec::new(),
            recreate_error: false,
        };
        let frame = drive_surface(&mut surface).unwrap();
        assert_eq!(frame, Some(7));
        assert_eq!(surface.log, vec!["acquire", "reconfigure", "acquire"]);
    }

    #[test]
    fn drive_surface_drops_old_surface_before_recreating_on_lost() {
        let mut surface = FakeSurface {
            polls: vec![SurfacePoll::Lost, SurfacePoll::Frame(9)],
            log: Vec::new(),
            recreate_error: false,
        };
        let frame = drive_surface(&mut surface).unwrap();
        assert_eq!(frame, Some(9));
        assert_eq!(surface.log, vec!["acquire", "drop", "recreate", "acquire"]);
    }

    #[test]
    fn drive_surface_returns_surface_lost_when_recovery_repeats() {
        let mut surface = FakeSurface {
            polls: vec![SurfacePoll::Lost, SurfacePoll::Lost],
            log: Vec::new(),
            recreate_error: false,
        };
        let result = drive_surface(&mut surface);
        assert!(matches!(result, Err(RenderError::SurfaceLost)));
        assert_eq!(surface.log, vec!["acquire", "drop", "recreate", "acquire"]);

        let mut outdated = FakeSurface {
            polls: vec![SurfacePoll::Outdated, SurfacePoll::Outdated],
            log: Vec::new(),
            recreate_error: false,
        };
        let result = drive_surface(&mut outdated);
        assert!(matches!(result, Err(RenderError::SurfaceLost)));
        assert_eq!(outdated.log, vec!["acquire", "reconfigure", "acquire"]);
    }

    #[test]
    fn drive_surface_recreates_an_occluded_surface_once() {
        let mut surface = FakeSurface {
            polls: vec![SurfacePoll::Occluded, SurfacePoll::Frame(11)],
            log: Vec::new(),
            recreate_error: false,
        };
        assert_eq!(drive_surface(&mut surface).unwrap(), Some(11));
        assert_eq!(surface.log, vec!["acquire", "recreate-occluded", "acquire"]);

        let mut occluded = FakeSurface {
            polls: vec![SurfacePoll::Occluded, SurfacePoll::Occluded],
            log: Vec::new(),
            recreate_error: false,
        };
        assert_eq!(drive_surface(&mut occluded).unwrap(), None);
        assert_eq!(
            occluded.log,
            vec!["acquire", "recreate-occluded", "acquire"]
        );
    }

    #[test]
    fn drive_surface_skips_timeout_and_reports_errors() {
        let mut skipped = FakeSurface {
            polls: vec![SurfacePoll::Skipped],
            log: Vec::new(),
            recreate_error: false,
        };
        assert_eq!(drive_surface(&mut skipped).unwrap(), None);
        assert_eq!(skipped.log, vec!["acquire"]);

        let mut failed = FakeSurface {
            polls: vec![SurfacePoll::Error(RenderError::Other("boom".into()))],
            log: Vec::new(),
            recreate_error: false,
        };
        assert!(matches!(
            drive_surface(&mut failed),
            Err(RenderError::Other(_))
        ));
    }
}
