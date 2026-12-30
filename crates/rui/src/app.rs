//! Native application bootstrap: window options, root view, and backend wiring.
//!
//! [`App`](struct.App.html) wires [`TaffyLayoutEngine`](rui_layout::TaffyLayoutEngine),
//! [`ParleyTextSystem`](rui_text::ParleyTextSystem),
//! [`WgpuRenderer`](rui_render::WgpuRenderer), and
//! [`WinitPlatform`](rui_platform::WinitPlatform) behind the `rui-core` traits.
//! An application that already owns a wgpu device can pass its
//! [`GpuContext`](rui_render::GpuContext) so textures can be shared with the UI.
//!
//! The application renders only when the tree requests a frame. Reactive
//! updates wake the event loop through the platform waker and the frame request
//! callback, so an idle window does not draw new frames.

use std::cell::RefCell;
use std::rc::Rc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rui_core::FrameServices;
use rui_core::access::AccessAction;
use rui_core::dialog::{DialogQueueGuard, drain_dialog_requests};
use rui_core::events::{AccessEvent, InputEvent, WindowEvent};
use rui_core::geom::Size;
use rui_core::reactive::{register_platform_waker, run_ready_tasks};
use rui_core::scene::Scene;
use rui_core::traits::{
    AppHandler, MenuSpec, Platform, PlatformError, RenderError, Renderer, TextSystem, TraySpec,
    WindowCommand, WindowId, WindowOptions, WindowTarget, validate_open_url,
};
use rui_core::tree::{NodeId, TreeHandle, UiTree};
use rui_core::view::View;
use rui_layout::TaffyLayoutEngine;
use rui_platform::WinitPlatform;
use rui_render::{GpuContext, WgpuRenderer};
use rui_text::ParleyTextSystem;

use crate::hot_reload::DevHook;

type MenuHandler = Box<dyn FnMut(&str) -> bool>;

/// Handler run after each rendered frame with the renderer, a tree handle,
/// and the elapsed time.
type FrameHandler = Box<dyn FnMut(&mut WgpuRenderer, &TreeHandle, Duration)>;

/// Handler run after each rendered frame with the measured frame statistics
/// and a tree handle. Returns whether the event loop keeps running.
type FrameStatsHandler = Box<dyn FnMut(FrameStats, &TreeHandle) -> bool>;

/// Per-frame timing measured by the event loop.
///
/// One value is produced per rendered frame when a handler is installed with
/// [`App::on_frame_stats`]. All durations are wall-clock measurements on the
/// UI thread.
///
/// # Example
///
/// ```rust
/// use std::time::Duration;
/// use rui::app::FrameStats;
///
/// let stats = FrameStats {
///     index: 2,
///     interval: Duration::from_millis(16),
///     work: Duration::from_millis(3),
///     wakeups: 7,
/// };
/// assert_eq!(stats.index, 2);
/// assert_eq!(stats.wakeups, 7);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct FrameStats {
    /// Index of the frame, starting at 1 for the first rendered frame.
    pub index: u64,
    /// Wall time between the start of this frame and the start of the previous
    /// one; zero for the first frame. On a vsynced display this is bounded
    /// below by the display refresh interval.
    pub interval: Duration,
    /// Time spent inside the frame: tree update, layout, paint, platform
    /// updates, and render submission, measured before application frame
    /// handlers run.
    pub work: Duration,
    /// Total number of event-loop wakeups processed since the loop started.
    pub wakeups: u64,
}

/// Accumulates per-frame timing for [`App::on_frame_stats`].
#[derive(Debug, Default)]
struct FrameMeter {
    last_start: Option<Instant>,
    frames: u64,
}

impl FrameMeter {
    fn record(&mut self, start: Instant, work: Duration, wakeups: u64) -> FrameStats {
        let interval = self
            .last_start
            .map_or(Duration::ZERO, |previous| start.duration_since(previous));
        self.last_start = Some(start);
        self.frames += 1;
        FrameStats {
            index: self.frames,
            interval,
            work,
            wakeups,
        }
    }
}

/// Builder and entry point for a native rust-ui application.
///
/// # Example
///
/// ```no_run
/// use rui::app::App;
/// use rui::{Size, div, text};
///
/// App::window("Hello", Size::new(640.0, 480.0))
///     .run(|| div().child(text("Hello")))
///     .expect("event loop");
/// ```
pub struct App {
    options: WindowOptions,
    gpu_context: Option<GpuContext>,
    system_fonts: bool,
    fonts: Vec<(String, Vec<u8>)>,
    image_cache_limit: Option<usize>,
    close_handler: Option<Box<dyn FnMut() -> bool>>,
    menu: Option<MenuSpec>,
    menu_handler: Option<MenuHandler>,
    tray: Option<TraySpec>,
    frame_handler: Option<FrameHandler>,
    frame_stats_handler: Option<FrameStatsHandler>,
    device_lost_handler: Option<Box<dyn FnMut() + 'static>>,
}

impl App {
    /// Creates an app builder with the given window options.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::app::App;
    /// use rui::WindowOptions;
    ///
    /// let app = App::new(WindowOptions::default());
    /// let _ = app;
    /// ```
    pub fn new(options: WindowOptions) -> Self {
        Self {
            options,
            gpu_context: None,
            system_fonts: true,
            fonts: Vec::new(),
            image_cache_limit: None,
            close_handler: None,
            menu: None,
            menu_handler: None,
            tray: None,
            frame_handler: None,
            frame_stats_handler: None,
            device_lost_handler: None,
        }
    }

    /// Creates an app builder with a title and initial logical size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Demo", Size::new(800.0, 600.0));
    /// let _ = app;
    /// ```
    pub fn window(title: impl Into<String>, size: Size) -> Self {
        Self::new(WindowOptions::new(title, size))
    }

    /// Shares an existing [`GpuContext`] with the renderer.
    ///
    /// The context's device and queue are used for glyph atlases, instance
    /// buffers, and window surfaces, so the application can display textures it
    /// rendered with the same device.
    ///
    /// The application keeps control of the device: when it is lost, the loss
    /// is reported through [`on_device_lost`](Self::on_device_lost) and
    /// [`GpuContext::is_device_lost`], but the runner does not replace the
    /// application-owned device. Note that [`GpuContext::from_parts`] installs
    /// a device-lost callback on the device, replacing any callback the
    /// application registered itself (wgpu keeps only one).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui::app::App;
    /// use rui::render::GpuContext;
    ///
    /// let context = GpuContext::new().expect("wgpu adapter");
    /// let app = App::window("Shared", rui::Size::new(400.0, 300.0))
    ///     .with_gpu_context(context);
    /// ```
    pub fn with_gpu_context(mut self, context: GpuContext) -> Self {
        self.gpu_context = Some(context);
        self
    }

    /// Enables or disables system font discovery.
    ///
    /// System fonts are enabled by default for native apps. Disabling them keeps
    /// rendering restricted to the bundled Inter, JetBrains Mono, and Twemoji
    /// fonts for deterministic output.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Bundled", Size::new(400.0, 300.0)).with_system_fonts(false);
    /// let _ = app;
    /// ```
    pub fn with_system_fonts(mut self, enabled: bool) -> Self {
        self.system_fonts = enabled;
        self
    }

    /// Sets the byte budget of the renderer's image caches.
    ///
    /// The budget applies separately to decoded images and to GPU textures;
    /// each side evicts least recently used entries between frames, and what
    /// the current frame draws always stays. `0` releases everything the frame
    /// did not draw. The default is 64 MiB per side. The limit applies to the
    /// background-built renderer, a renderer sharing a
    /// [`GpuContext`](Self::with_gpu_context), and every rebuild after device
    /// loss.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Demo", Size::new(400.0, 300.0)).with_image_cache_limit(8 << 20);
    /// let _ = app;
    /// ```
    pub fn with_image_cache_limit(mut self, bytes: usize) -> Self {
        self.image_cache_limit = Some(bytes);
        self
    }

    /// Registers a font family from OpenType font bytes.
    ///
    /// The family name is the value used by `font-[Family]` classes and by
    /// theme `font` tokens that map to `Family`. Call this once per face; the
    /// faces are registered in the order given. Invalid font data does not
    /// panic: [`run`](Self::run) returns an error naming the family before a
    /// window opens.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let bytes = std::fs::read("Display.ttf").unwrap_or_default();
    /// let app = App::window("Fonts", Size::new(400.0, 300.0))
    ///     .with_font("Display", bytes);
    /// let _ = app;
    /// ```
    pub fn with_font(mut self, family: impl Into<String>, data: impl Into<Vec<u8>>) -> Self {
        self.fonts.push((family.into(), data.into()));
        self
    }

    /// Sets the handler that decides whether a window close request closes the
    /// window.
    ///
    /// The platform never closes a window on its own: after `CloseRequested`
    /// reached the tree, this handler runs and the window closes only when it
    /// returns `true`. Returning `false` vetoes the close so the app can react
    /// (for example with a confirmation dialog). The default closes the window.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Demo", Size::new(320.0, 200.0)).on_close_requested(|| false);
    /// let _ = app;
    /// ```
    pub fn on_close_requested(mut self, handler: impl FnMut() -> bool + 'static) -> Self {
        self.close_handler = Some(Box::new(handler));
        self
    }

    /// Installs an application menu and sets its activation handler.
    ///
    /// The handler receives the stable item id. It returns `true` to request
    /// closing through `CloseRequested` and the configured close handler, or
    /// `false` to keep the window open. Item ids share one namespace with the
    /// tray context menu of [`tray`](Self::tray), whose activations run through
    /// the same handler.
    ///
    /// On macOS the platform installs its own application menu (About,
    /// Services, Hide, Hide Others, Show All, Quit) in front of the app's
    /// entries, also when the app sets no menu. Its Quit item sends
    /// `CloseRequested` to every window, so the configured close handler
    /// decides whether the app exits; quitting from the Dock or on logout
    /// still bypasses the close handler.
    ///
    /// On Linux/BSD winit exposes no native menu bar handle, so installing a
    /// menu reports `PlatformError::Unsupported`: [`run`](Self::run) prints a
    /// single warning to stderr and starts without a native menu bar. Draw the
    /// menu bar as a UI component on those platforms. Every other installation
    /// error stays fatal and is returned by [`run`](Self::run).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    /// use rui::MenuSpec;
    ///
    /// let app = App::window("Demo", Size::new(320.0, 200.0))
    ///     .on_menu(MenuSpec::default(), |id| id == "quit");
    /// let _ = app;
    /// ```
    pub fn on_menu(mut self, menu: MenuSpec, handler: impl FnMut(&str) -> bool + 'static) -> Self {
        self.menu = Some(menu);
        self.menu_handler = Some(Box::new(handler));
        self
    }

    /// Installs a tray icon with a context menu.
    ///
    /// Context-menu activations are delivered to the [`on_menu`](Self::on_menu)
    /// handler like application-menu ids; item ids share one namespace across
    /// both menus. Installation behaves like [`on_menu`](Self::on_menu):
    /// `PlatformError::Unsupported` prints a single warning to stderr and
    /// startup continues, while every other error is returned by
    /// [`run`](Self::run).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    /// use rui::{MenuSpec, TraySpec};
    ///
    /// let tray = TraySpec::new("Status", 1, 1, vec![0, 0, 0, 255]);
    /// let app = App::window("Demo", Size::new(320.0, 200.0))
    ///     .on_menu(MenuSpec::default(), |id| id == "quit")
    ///     .tray(tray);
    /// let _ = app;
    /// ```
    pub fn tray(mut self, spec: TraySpec) -> Self {
        self.tray = Some(spec);
        self
    }

    /// Runs a handler after each rendered frame.
    ///
    /// The handler receives the renderer, a tree handle, and the time elapsed
    /// since the app started. Applications use it to render their own content
    /// into textures displayed through viewports: render with the shared
    /// device, re-register the texture via `WgpuRenderer::register_surface`,
    /// and call `TreeHandle::request_frame` to schedule the next frame. The
    /// handler runs after the UI frame was rendered, so the registered
    /// texture is displayed from the next frame on.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Demo", Size::new(400.0, 300.0)).on_frame(
    ///     |renderer, handle, elapsed| {
    ///         let _ = (renderer, elapsed);
    ///         handle.request_frame();
    ///     },
    /// );
    /// ```
    pub fn on_frame(
        mut self,
        handler: impl FnMut(&mut WgpuRenderer, &TreeHandle, Duration) + 'static,
    ) -> Self {
        self.frame_handler = Some(Box::new(handler));
        self
    }

    /// Runs a handler after each rendered frame with measured frame timing.
    ///
    /// The handler receives the [`FrameStats`] of the frame and a tree handle,
    /// and returns whether the event loop keeps running. Returning `false`
    /// queues a window close through the regular close path after this frame,
    /// so measurement runs can exit on their own; a redraw that was already
    /// requested may still render one more frame before the close is
    /// processed.
    ///
    /// The measurements are wall-clock times on the UI thread. `interval`
    /// includes waiting for the display (vsync), so on a 60 Hz display it
    /// cannot fall below ~16.7 ms even when the frame work is fast; `work` is
    /// the display-independent measure of frame cost.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Demo", Size::new(400.0, 300.0)).on_frame_stats(
    ///     |stats, handle| {
    ///         eprintln!("frame {}: {:?} work", stats.index, stats.work);
    ///         let _ = handle;
    ///         stats.index < 60
    ///     },
    /// );
    /// ```
    pub fn on_frame_stats(
        mut self,
        handler: impl FnMut(FrameStats, &TreeHandle) -> bool + 'static,
    ) -> Self {
        self.frame_stats_handler = Some(Box::new(handler));
        self
    }

    /// Runs a handler when the GPU device is lost (driver reset, TDR, eGPU
    /// removal).
    ///
    /// The handler runs exactly once per loss episode, also when several
    /// rebuild attempts are needed; a new loss after a presented frame notifies
    /// again.
    ///
    /// When the renderer owns its device, the app runner rebuilds the renderer
    /// after the loss: all caches, atlases, and pipelines are recreated, and
    /// painted surfaces repaint on the next frame. Failed rebuilds are retried
    /// with a doubling backoff capped at 1 s, up to 10 attempts per episode, so
    /// a driver reset that takes seconds can recover; after the last attempt
    /// the runner stops scheduling wakeups and keeps the window open.
    /// Textures registered through `WgpuRenderer::register_surface` belong to
    /// the old device and are lost; the handler runs so the application can
    /// re-register them on the next frame (check `WgpuRenderer::has_surface`
    /// in `on_frame`).
    ///
    /// When the application shares its own GPU context through
    /// [`with_gpu_context`](Self::with_gpu_context), the runner does not
    /// replace the device and schedules no retries; the handler still runs once
    /// so the application can react.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Demo", Size::new(400.0, 300.0)).on_device_lost(|| {
    ///     eprintln!("GPU device lost; re-registering textures");
    /// });
    /// ```
    pub fn on_device_lost(mut self, handler: impl FnMut() + 'static) -> Self {
        self.device_lost_handler = Some(Box::new(handler));
        self
    }

    /// Opens the window, mounts `root`, and runs the event loop until the last
    /// window closes.
    ///
    /// Setting the environment variable `RUI_SMOKE_FRAMES` to a positive
    /// frame count closes the window through the regular close path after
    /// that many drawn frames, which lets smoke runs start a real window
    /// without a display and exit cleanly on their own.
    ///
    /// While `run` executes, the thread-local dialog queue of
    /// [`rui_core::dialog`] is active: [`rui_core::dialog::open_file_dialog`]
    /// and [`rui_core::dialog::save_file_dialog`] queue requests that the
    /// runner dispatches wherever it flushes window commands and after
    /// wakeups. Requests still queued when the loop exits fail with
    /// [`PlatformError::Dialog`].
    ///
    /// Font discovery and GPU initialization run on background threads and
    /// overlap with each other, with platform setup, and with window
    /// creation. The text system is awaited before the root view mounts (so
    /// no text renders with missing fonts), the renderer before the first
    /// frame. A renderer initialization failure closes the window and is
    /// returned as [`PlatformError::Other`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui::app::App;
    /// use rui::{div, text};
    ///
    /// App::window("Run", rui::Size::new(320.0, 200.0))
    ///     .run(|| div().child(text("Hello")))
    ///     .expect("event loop");
    /// ```
    pub fn run<V: View>(self, root: impl FnOnce() -> V + 'static) -> Result<(), PlatformError> {
        // Active before mounting so view constructors can queue dialogs; the
        // guard fails still-queued requests when the event loop has exited.
        let _dialog_guard = DialogQueueGuard::new();
        // Font discovery and GPU initialization are the most expensive
        // startup steps. Both start on background threads right away so they
        // overlap with each other, with platform setup, and with window
        // creation. The text system is joined before mounting (mounted views
        // may create editors), the renderer on first use in `redraw`.
        let pending_text = self
            .system_fonts
            .then(ParleyTextSystem::start_with_system_fonts);
        let shared_gpu_context = self.gpu_context.is_some();
        let image_cache_limit = self.image_cache_limit;
        let pending_renderer = self
            .gpu_context
            .is_none()
            .then(|| std::thread::spawn(renderer_factory(image_cache_limit)));
        let mut text = match pending_text {
            Some(pending) => pending.finish(),
            None => ParleyTextSystem::without_system_fonts(),
        };
        register_fonts(&mut text, self.fonts)?;
        let mut platform = WinitPlatform::new();
        let renderer = self.gpu_context.map(|context| {
            let mut renderer = WgpuRenderer::with_context(context);
            apply_image_cache_limit(&mut renderer, image_cache_limit);
            renderer
        });
        let mut tree = UiTree::new();
        tree.set_image_sizer(rui_render::image_size::image_sizer());
        tree.set_editor_factory(text.editor_factory());
        let _root = tree.mount_view(root());
        let size = self.options.size;
        let init_error = Rc::new(RefCell::new(None::<PlatformError>));
        let runner = AppRunner {
            tree,
            layout: TaffyLayoutEngine::new(),
            text,
            renderer,
            pending_renderer,
            init_error: Rc::clone(&init_error),
            window: None,
            size,
            scale: 1.0,
            options: Some(self.options),
            close_handler: self.close_handler,
            menu_handler: self.menu_handler,
            frame_handler: self.frame_handler,
            frame_stats_handler: self.frame_stats_handler,
            device_lost_handler: self.device_lost_handler,
            recovery: DeviceRecovery::new(shared_gpu_context),
            rebuild_renderer: Box::new(renderer_factory(image_cache_limit)),
            frame_meter: FrameMeter::default(),
            render_retry: RenderRetry::new(),
            wakeups: 0,
            hot_reload: DevHook::from_env(),
            started: Instant::now(),
            next_wakeup: None,
            hidden_paint_pending: false,
            smoke_frame_limit: std::env::var("RUI_SMOKE_FRAMES")
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|limit| *limit > 0),
            frames_drawn: 0,
            #[cfg(all(debug_assertions, feature = "inspect"))]
            inspect: None,
            #[cfg(all(debug_assertions, feature = "inspect"))]
            inspect_requested: crate::inspect::env_requested(),
        };
        if let Some(menu) = self.menu
            && let Err(error) = platform.set_menu(Some(menu))
        {
            warn_unsupported_or_propagate(error)?;
        }
        if let Some(tray) = self.tray
            && let Err(error) = platform.set_tray(Some(tray))
        {
            warn_unsupported_or_propagate(error)?;
        }
        platform.run(runner)?;
        match init_error.borrow_mut().take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// Registers the app's custom fonts and reports the family on failure.
fn register_fonts(
    text: &mut ParleyTextSystem,
    fonts: Vec<(String, Vec<u8>)>,
) -> Result<(), PlatformError> {
    for (family, data) in fonts {
        text.register_font(&family, data)
            .map_err(|error| PlatformError::Other(format!("font '{family}': {error}")))?;
    }
    Ok(())
}

/// Runs an app with the given window options and root view.
///
/// Shorthand for `App::new(options).run(root)`.
///
/// # Example
///
/// ```no_run
/// use rui::app;
/// use rui::{WindowOptions, div, text};
///
/// app::run(WindowOptions::new("Demo", rui::Size::new(480.0, 320.0)), || {
///     div().child(text("Hello"))
/// })
/// .expect("event loop");
/// ```
pub fn run<V: View>(
    options: WindowOptions,
    root: impl FnOnce() -> V + 'static,
) -> Result<(), PlatformError> {
    App::new(options).run(root)
}

struct AppRunner {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    /// The renderer, installed synchronously when a GPU context was shared or
    /// joined from `pending_renderer` on first use.
    renderer: Option<WgpuRenderer>,
    /// Background renderer initialization, joined on first use in `redraw` so
    /// it overlaps platform setup and window creation.
    pending_renderer: Option<JoinHandle<Result<WgpuRenderer, RenderError>>>,
    /// Renderer initialization failure, reported by `run` after the loop exits.
    init_error: Rc<RefCell<Option<PlatformError>>>,
    window: Option<WindowId>,
    size: Size,
    scale: f32,
    options: Option<WindowOptions>,
    close_handler: Option<Box<dyn FnMut() -> bool>>,
    menu_handler: Option<MenuHandler>,
    frame_handler: Option<FrameHandler>,
    frame_stats_handler: Option<FrameStatsHandler>,
    /// Handler invoked once per device-loss episode.
    device_lost_handler: Option<Box<dyn FnMut() + 'static>>,
    /// Recovery state machine for a lost GPU device.
    recovery: DeviceRecovery,
    /// Builds a replacement renderer after a device loss. Injected so tests
    /// can substitute a stub without a GPU.
    rebuild_renderer: Box<dyn FnMut() -> Result<WgpuRenderer, RenderError>>,
    frame_meter: FrameMeter,
    /// Backoff state for retried skipped or failed frames.
    render_retry: RenderRetry,
    /// Event-loop wakeups processed since the loop started.
    wakeups: u64,
    hot_reload: DevHook,
    started: Instant,
    /// Frame wakeup reported by the last frame (for example a caret blink).
    next_wakeup: Option<Instant>,
    /// Real or finite work waiting for a presentation in a hidden window.
    hidden_paint_pending: bool,
    /// Frame limit from `RUI_SMOKE_FRAMES` for smoke runs without a display.
    smoke_frame_limit: Option<u32>,
    /// Frames drawn since the event loop started.
    frames_drawn: u32,
    /// Running inspect server, started in [`AppHandler::ready`] when requested.
    #[cfg(all(debug_assertions, feature = "inspect"))]
    inspect: Option<crate::inspect::WindowInspect>,
    /// Whether `RUI_INSPECT` asked for an inspect server.
    #[cfg(all(debug_assertions, feature = "inspect"))]
    inspect_requested: bool,
}

impl Drop for AppRunner {
    fn drop(&mut self) {
        if let (Some(window), Some(renderer)) = (self.window, &mut self.renderer) {
            renderer.window_closed(window);
        }
    }
}

/// Decides whether a close request closes the window: the default closes, a
/// handler returning `false` vetoes.
fn close_allowed(handler: &mut Option<Box<dyn FnMut() -> bool>>) -> bool {
    handler.as_mut().is_none_or(|handler| handler())
}

/// Backoff state for retrying frames that were skipped or failed to render.
///
/// A skipped frame presented nothing, and a render error can be transient
/// (for example a surface timeout), so the frame is retried after a delay
/// that doubles up to a cap. The delay keeps the event loop out of a tight
/// redraw loop while a surface recovers.
#[derive(Debug)]
struct RenderRetry {
    delay: Duration,
    deadline: Option<Instant>,
    last_error: Option<String>,
}

impl RenderRetry {
    /// Delay before the first retry.
    const INITIAL_DELAY: Duration = Duration::from_millis(50);
    /// Upper bound of the backoff delay.
    const MAX_DELAY: Duration = Duration::from_secs(1);

    fn new() -> Self {
        Self {
            delay: Self::INITIAL_DELAY,
            deadline: None,
            last_error: None,
        }
    }

    /// Records a skipped or failed frame and returns the wakeup deadline for
    /// the retry. A pending deadline that is still in the future wins so a
    /// steady stream of failures cannot push the retry out indefinitely.
    fn record_failure(&mut self, now: Instant) -> Instant {
        let deadline = now + self.delay;
        self.delay = (self.delay * 2).min(Self::MAX_DELAY);
        self.deadline = Some(match self.deadline {
            Some(pending) if pending > now => pending.min(deadline),
            _ => deadline,
        });
        self.deadline.expect("deadline was just set")
    }

    /// Records a presented frame and resets the backoff.
    fn record_success(&mut self) {
        self.delay = Self::INITIAL_DELAY;
        self.deadline = None;
        self.last_error = None;
    }

    /// Returns the pending retry deadline, if any.
    fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Handles a wakeup: returns `true` when the retry is due and the frame
    /// should be requested again. A deadline still in the future is kept so
    /// the caller can re-arm it.
    fn poll(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|deadline| deadline <= now) {
            self.deadline = None;
            true
        } else {
            false
        }
    }

    /// Returns whether an error with this message should be logged, recording
    /// it so a persisting error reaches stderr only once.
    fn should_log(&mut self, message: &str) -> bool {
        if self.last_error.as_deref() == Some(message) {
            false
        } else {
            self.last_error = Some(message.to_owned());
            true
        }
    }
}

/// What the app runner should do next about a lost GPU device, as decided by
/// [`DeviceRecovery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecoveryStep {
    /// Run the app's device-lost handler, then ask again.
    Notify,
    /// Attempt a renderer rebuild now.
    Rebuild,
    /// Schedule a wakeup at this deadline and ask again when it fires.
    Wait(Instant),
    /// Do nothing more and schedule nothing. `report` asks for the one-time
    /// final log message.
    Stop { report: bool },
}

/// Recovery state for a lost GPU device, without any GPU access.
///
/// One loss episode starts when a render returns [`RenderError::DeviceLost`]
/// and ends when a frame is presented ([`DeviceRecovery::presented_frame`]) or
/// the rebuild budget is exhausted. The runner asks [`DeviceRecovery::step`]
/// what to do: notify the app (once per episode), rebuild now, wait until a
/// deadline, or stop. The first rebuild attempt is immediate; later attempts
/// back off from 50 ms, doubling up to 1 s, and are limited to
/// [`DeviceRecovery::MAX_ATTEMPTS`] per episode so a permanently broken GPU
/// does not loop. A rebuild that succeeded but was lost again before any
/// presented frame counts against the same budget. A device shared with the
/// application is never rebuilt: the episode notifies once and stops.
#[derive(Debug)]
struct DeviceRecovery {
    /// Whether the GPU device is owned by the application.
    shared: bool,
    /// Whether the app has been notified about this episode.
    notified: bool,
    /// Rebuild attempts started in this episode.
    attempts: u32,
    /// Backoff delay before the next attempt.
    delay: Duration,
    /// Deadline of the next rebuild attempt, if one is scheduled.
    deadline: Option<Instant>,
    /// Whether recovery has stopped (budget exhausted or shared device).
    stopped: bool,
}

impl DeviceRecovery {
    /// Maximum rebuild attempts per loss episode.
    const MAX_ATTEMPTS: u32 = 10;
    /// Backoff delay before the second attempt; the first is immediate.
    const INITIAL_DELAY: Duration = Duration::from_millis(50);
    /// Upper bound of the backoff delay.
    const MAX_DELAY: Duration = Duration::from_secs(1);

    fn new(shared: bool) -> Self {
        Self {
            shared,
            notified: false,
            attempts: 0,
            delay: Self::INITIAL_DELAY,
            deadline: None,
            stopped: false,
        }
    }

    /// Decides the next action for the current loss episode.
    ///
    /// The runner calls this in a loop, executing [`RecoveryStep::Notify`]
    /// and asking again, until it receives [`RecoveryStep::Rebuild`],
    /// [`RecoveryStep::Wait`], or [`RecoveryStep::Stop`]. After a rebuild
    /// attempt the runner asks again only when the attempt failed; a
    /// successful rebuild waits for the next redraw instead.
    fn step(&mut self, now: Instant) -> RecoveryStep {
        if self.stopped {
            return RecoveryStep::Stop { report: false };
        }
        if !self.notified {
            self.notified = true;
            return RecoveryStep::Notify;
        }
        if self.shared {
            // The application owns the device and keeps control; the loss was
            // already reported with the notification.
            self.stopped = true;
            return RecoveryStep::Stop { report: false };
        }
        if let Some(deadline) = self.deadline {
            if deadline > now {
                return RecoveryStep::Wait(deadline);
            }
            self.deadline = None;
        } else if self.attempts > 0 {
            // The previous attempt failed, or the rebuilt device was lost
            // again before any frame was presented: back off before the next
            // attempt so a broken GPU cannot spin in a tight loop.
            if self.attempts >= Self::MAX_ATTEMPTS {
                self.stopped = true;
                return RecoveryStep::Stop { report: true };
            }
            let deadline = now + self.delay;
            self.delay = (self.delay * 2).min(Self::MAX_DELAY);
            self.deadline = Some(deadline);
            return RecoveryStep::Wait(deadline);
        }
        self.attempts += 1;
        RecoveryStep::Rebuild
    }

    /// Ends the episode after a presented frame: the next loss notifies again
    /// and starts with a fresh rebuild budget.
    fn presented_frame(&mut self) {
        self.notified = false;
        self.attempts = 0;
        self.delay = Self::INITIAL_DELAY;
        self.deadline = None;
        self.stopped = false;
    }

    /// Returns the pending rebuild deadline, if any.
    fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Returns whether recovery has stopped and nothing will be scheduled.
    fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Returns whether a loss episode is active or has stopped, as opposed to
    /// no loss having occurred yet.
    fn in_episode(&self) -> bool {
        self.notified || self.attempts > 0 || self.stopped
    }

    /// Returns whether the episode blocks redraw requests: a rebuild wait is
    /// pending or recovery has stopped.
    fn blocking(&self) -> bool {
        self.is_stopped() || self.deadline.is_some()
    }

    /// Returns whether the GPU device is owned by the application.
    fn is_shared(&self) -> bool {
        self.shared
    }
}

fn menu_requests_close(handler: &mut Option<MenuHandler>, id: &str) -> Option<bool> {
    handler.as_mut().map(|handler| handler(id))
}

/// Maps a menu or tray installation error to a single stderr warning when the
/// platform lacks the feature, so startup continues without it. Every other
/// error stays fatal.
fn warn_unsupported_or_propagate(error: PlatformError) -> Result<(), PlatformError> {
    match error {
        PlatformError::Unsupported(message) => {
            eprintln!("rust-ui: unsupported platform operation: {message}");
            Ok(())
        }
        other => Err(other),
    }
}

/// Returns `url` without user info, query, or fragment for error messages.
fn redact_url_for_log(url: &str) -> String {
    let without_suffix = url.split(['?', '#']).next().unwrap_or(url);
    let Some((scheme, rest)) = without_suffix.split_once("://") else {
        return without_suffix.to_owned();
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    format!("{scheme}://{host}{}", &rest[authority_end..])
}

fn flush_tree_commands(tree: &mut UiTree, platform: &mut dyn Platform, window: WindowId) {
    // Dialog requests queued by event handlers and tasks are dispatched
    // wherever window commands flush.
    drain_dialog_requests(platform);
    for command in tree.take_window_commands() {
        match command {
            WindowCommand::OpenUrl(url) => match validate_open_url(&url) {
                Ok(()) => {
                    if let Err(error) = platform.open_url(&url) {
                        eprintln!(
                            "rust-ui: failed to open {}: {error}",
                            redact_url_for_log(&url)
                        );
                    }
                }
                Err(error) => eprintln!("rust-ui: refused URL command: {error}"),
            },
            command => platform.window_command(window, command),
        }
    }
}

impl AppRunner {
    fn flush_commands(&mut self, platform: &mut dyn Platform, window: WindowId) {
        flush_tree_commands(&mut self.tree, platform, window);
    }

    fn close(&mut self, platform: &mut dyn Platform, window: WindowId) {
        let _ = platform.close_window(window);
        if let Some(renderer) = &mut self.renderer {
            renderer.window_closed(window);
        }
        self.hidden_paint_pending = false;
        self.window = None;
    }

    /// Drains queued inspect tool calls into the tree and flushes their
    /// side effects (accessibility updates, redraw) to the platform.
    #[cfg(all(debug_assertions, feature = "inspect"))]
    fn poll_inspect(&mut self, platform: &mut dyn Platform) {
        // Tool calls such as `screenshot` need the renderer; join the
        // background initialization when it is still pending so the first
        // tool call does not fail spuriously. A failure records the error
        // for `run` and closes the window, exactly like the first redraw.
        if self.inspect.is_some()
            && self.renderer.is_none()
            && self.pending_renderer.is_some()
            && let Some(window) = self.window
            && !self.ensure_renderer(platform, window)
        {
            return;
        }
        let Some(inspect) = self.inspect.as_mut() else {
            return;
        };
        let mut frame = crate::inspect::WindowFrame {
            tree: &mut self.tree,
            layout: &mut self.layout,
            text: &mut self.text,
            renderer: &mut self.renderer,
            size: self.size,
            scale: self.scale,
        };
        let outcome = inspect.poll(&mut frame);
        if outcome.handled == 0 {
            return;
        }
        let Some(window) = self.window else {
            return;
        };
        if !outcome.a11y.is_empty() {
            platform.update_access(window, outcome.a11y);
        }
        if outcome.redraw {
            platform.request_redraw(window);
        }
    }

    /// Installs the renderer built on the background initialization thread.
    ///
    /// Returns false when initialization failed: the error is recorded for
    /// `run` and the window closes so the event loop exits.
    fn ensure_renderer(&mut self, platform: &mut dyn Platform, window: WindowId) -> bool {
        if self.renderer.is_some() {
            return true;
        }
        let Some(handle) = self.pending_renderer.take() else {
            return false;
        };
        match join_pending_renderer(handle) {
            Ok(mut renderer) => {
                renderer.set_image_waker(platform.waker());
                self.renderer = Some(renderer);
                true
            }
            Err(message) => {
                *self.init_error.borrow_mut() = Some(PlatformError::Other(message));
                self.close(platform, window);
                false
            }
        }
    }

    /// Drives the device-loss recovery state machine: notifies the app once
    /// per episode, attempts renderer rebuilds through the injected builder,
    /// and schedules the backoff wakeups. Once recovery has stopped, nothing
    /// is scheduled; the window and the event loop stay alive either way so
    /// the application can still save its data and close normally.
    fn drive_device_recovery(&mut self, platform: &mut dyn Platform, now: Instant) {
        loop {
            match self.recovery.step(now) {
                RecoveryStep::Notify => {
                    if let Some(handler) = &mut self.device_lost_handler {
                        handler();
                    }
                    if self.recovery.is_shared() {
                        eprintln!(
                            "rust-ui: GPU device lost (application-shared context); not rebuilding the renderer"
                        );
                    } else {
                        eprintln!("rust-ui: GPU device lost; attempting to rebuild the renderer");
                    }
                }
                RecoveryStep::Rebuild => {
                    // Drop the old renderer and build a new one. All caches,
                    // atlases, pools, and pipelines belong to the renderer and
                    // are rebuilt with it. Painted surfaces repaint on the
                    // next frame because the paint registry is thread-local
                    // and the new renderer's paint textures are empty.
                    // Textures registered through `register_surface` belong to
                    // the old device and are lost; the app was notified above
                    // and can re-register them on the next frame. Detach the
                    // old window layers before dropping their surfaces.
                    if let (Some(window), Some(renderer)) = (self.window, &mut self.renderer) {
                        renderer.window_closed(window);
                    }
                    self.renderer = None;
                    match (self.rebuild_renderer)() {
                        Ok(mut renderer) => {
                            // Reapply everything the runner installs on a
                            // fresh renderer.
                            renderer.set_image_waker(platform.waker());
                            self.renderer = Some(renderer);
                            self.tree.handle().request_frame();
                            eprintln!("rust-ui: renderer rebuilt after GPU device loss");
                            break;
                        }
                        Err(error) => {
                            eprintln!(
                                "rust-ui: failed to rebuild renderer after GPU device loss: {error}"
                            );
                            // Ask the state machine again: it backs off with a
                            // scheduled wakeup or stops after the last attempt.
                        }
                    }
                }
                RecoveryStep::Wait(deadline) => {
                    platform.schedule_wakeup(deadline);
                    break;
                }
                RecoveryStep::Stop { report } => {
                    if report {
                        eprintln!(
                            "rust-ui: GPU device lost; giving up after {} rebuild attempts; the window stays open",
                            DeviceRecovery::MAX_ATTEMPTS
                        );
                    }
                    break;
                }
            }
        }
    }

    /// Handles a recovery wakeup: attempts the pending rebuild when its
    /// deadline is due and re-arms a deadline still in the future, so a redraw
    /// or wakeup really retries although no renderer is installed.
    fn poll_device_recovery(&mut self, platform: &mut dyn Platform, now: Instant) {
        match self.recovery.deadline() {
            Some(deadline) if deadline <= now => self.drive_device_recovery(platform, now),
            Some(deadline) => platform.schedule_wakeup(deadline),
            None => {}
        }
    }

    fn request_needed_frame(&self, platform: &mut dyn Platform, window: WindowId) {
        if tree_needs_frame(&self.tree, platform, window) {
            platform.request_redraw(window);
        }
    }

    /// Returns whether the end of a redraw should request another one. Pending
    /// hidden paint participates so a skipped frame is retried through the
    /// platform's occlusion throttle, without a separate retry timer.
    fn needs_another_redraw(
        &self,
        platform: &dyn Platform,
        window: WindowId,
        smoke_pending: bool,
    ) -> bool {
        let hidden_paint = self.hidden_paint_pending && platform.window_occluded(window);
        (hidden_paint || tree_needs_frame(&self.tree, platform, window) || smoke_pending)
            && self.render_retry.deadline().is_none()
            && !self.recovery.blocking()
    }

    /// Runs one tree frame, hands its results to the platform, and returns the
    /// scene plus whether the frame applied real work. Timers run and state
    /// changes apply here, drawn or not.
    fn update_tree(
        &mut self,
        platform: &mut dyn Platform,
        window: WindowId,
        now: Instant,
    ) -> (Scene, bool) {
        let output = {
            let mut services = FrameServices::new(&mut self.layout, &mut self.text);
            self.tree.frame(&mut services, self.size, self.scale, now)
        };
        let changed = output.changed;
        if !output.a11y.is_empty() {
            #[cfg(all(debug_assertions, feature = "inspect"))]
            if let Some(inspect) = &mut self.inspect {
                // Keep the inspect map in sync with frames the app drives
                // itself, so tool calls never answer from a stale tree.
                inspect.merge_access_update(&output.a11y);
            }
            platform.update_access(window, output.a11y);
        }
        platform.set_cursor(window, output.cursor);
        drive_ime(&self.tree, platform, window, output.ime_area);
        self.next_wakeup = output.next_wakeup;
        if let Some(deadline) = output.next_wakeup {
            platform.schedule_wakeup(deadline);
        }
        (output.scene, changed)
    }

    /// Updates the tree for a redraw and returns the scene plus whether the
    /// window should present it. Hidden windows present only real or finite
    /// work; visible windows keep their existing every-redraw behavior.
    fn update_tree_for_redraw(
        &mut self,
        platform: &mut dyn Platform,
        window: WindowId,
        now: Instant,
        hidden: bool,
    ) -> (Scene, bool) {
        let (scene, changed) = self.update_tree(platform, window, now);
        self.note_hidden_work(hidden, changed);
        let paint = !hidden || self.hidden_paint_pending;
        (scene, paint)
    }

    /// Remembers real or finite work that a hidden window still has to show.
    fn note_hidden_work(&mut self, hidden: bool, changed: bool) {
        if hidden && (changed || self.tree.needs_hidden_frame()) {
            self.hidden_paint_pending = true;
        }
    }

    /// Clears hidden paint after presentation unless finite or follow-up work
    /// remains. Infinite animations and caret blink do not keep it alive.
    fn finish_presented_frame(&mut self, hidden: bool) {
        self.hidden_paint_pending = hidden && self.tree.needs_hidden_frame();
    }

    /// Handles a surface that acquired no texture. Visible skips enter backoff;
    /// hidden pending paint is re-requested by `needs_another_redraw` through
    /// the platform's occlusion throttle.
    fn handle_skipped_frame(&mut self, platform: &mut dyn Platform, now: Instant, hidden: bool) {
        if !hidden {
            let deadline = self.render_retry.record_failure(now);
            platform.schedule_wakeup(deadline);
        }
    }

    /// Draws the scene and handles skipped frames and a lost device. Returns
    /// `None` without a renderer and otherwise whether a frame was presented.
    fn render_scene(
        &mut self,
        platform: &mut dyn Platform,
        target: &WindowTarget,
        scene: &Scene,
        now: Instant,
        hidden: bool,
    ) -> Option<bool> {
        let (render, skipped, image_layout_changes) = {
            let renderer = self.renderer.as_mut()?;
            let result = renderer.render(scene, target, &mut self.text);
            let skipped = renderer.take_frame_skipped();
            if let Some(deadline) = renderer.next_image_wakeup() {
                platform.schedule_wakeup(deadline);
            }
            if renderer.take_image_wakeup() {
                self.tree.handle().request_frame();
            }
            let changes = renderer.take_image_layout_changes();
            (result, skipped, changes)
        };
        if !image_layout_changes.is_empty() {
            self.tree.invalidate_images(&image_layout_changes);
            self.tree.handle().request_frame();
        }
        let presented = match render {
            Ok(()) if !skipped => {
                self.render_retry.record_success();
                // A presented frame ends the loss episode: the next loss
                // notifies again and starts with a fresh rebuild budget.
                self.recovery.presented_frame();
                true
            }
            Ok(()) => {
                self.handle_skipped_frame(platform, now, hidden);
                false
            }
            Err(RenderError::DeviceLost) => {
                self.drive_device_recovery(platform, now);
                false
            }
            Err(error) => {
                if self.render_retry.should_log(&error.to_string()) {
                    eprintln!("rust-ui: render failed: {error}");
                }
                let deadline = self.render_retry.record_failure(now);
                platform.schedule_wakeup(deadline);
                false
            }
        };
        Some(presented)
    }
}

/// Waits for the background renderer initialization and maps its result to a
/// renderer or an error message.
fn join_pending_renderer(
    handle: JoinHandle<Result<WgpuRenderer, RenderError>>,
) -> Result<WgpuRenderer, String> {
    match handle.join() {
        Ok(Ok(renderer)) => Ok(renderer),
        Ok(Err(error)) => Err(format!("renderer: {error}")),
        Err(_) => Err(String::from("renderer: initialization thread panicked")),
    }
}

/// Applies the configured image cache limit to a renderer.
fn apply_image_cache_limit(renderer: &mut WgpuRenderer, limit: Option<usize>) {
    if let Some(limit) = limit {
        renderer.set_image_cache_limit(limit);
    }
}

/// Builds a renderer with the configured image cache limit. Used for the
/// background-built renderer and every rebuild after device loss, so the
/// limit survives both.
fn renderer_factory(
    image_cache_limit: Option<usize>,
) -> impl FnMut() -> Result<WgpuRenderer, RenderError> {
    move || {
        let mut renderer = WgpuRenderer::try_new()?;
        apply_image_cache_limit(&mut renderer, image_cache_limit);
        Ok(renderer)
    }
}

/// Forwards the focused editor's IME state to the platform after a frame.
///
/// The session id changes when focus moves to another editor, so the window
/// restarts IME for the new field; leaving a text field clears allowed and area
/// so the window disables IME. The session is recorded before area and allowed
/// because the window applies the combined state on either of those updates.
fn drive_ime(
    tree: &UiTree,
    platform: &mut dyn Platform,
    window: WindowId,
    ime_area: Option<rui_core::geom::Rect>,
) {
    let ime_allowed = tree.ime_allowed();
    if !ime_allowed {
        // Disable first so leaving an editable field for a read-only field
        // (which still reports an ime_area) cannot trigger a transient restart.
        platform.set_ime_allowed(window, false);
        platform.set_ime_session(window, 0);
        platform.set_ime_area(window, None);
        return;
    }
    let ime_session = tree.focus().focused().map_or(0, |id| id.0);
    platform.set_ime_session(window, ime_session);
    platform.set_ime_area(window, ime_area);
    platform.set_ime_allowed(window, true);
}

/// Returns whether the tree has work for another frame. An animation that is
/// running in a hidden window is none, because nobody sees it.
fn tree_needs_frame(tree: &UiTree, platform: &dyn Platform, window: WindowId) -> bool {
    if platform.window_occluded(window) {
        tree.needs_hidden_frame()
    } else {
        tree.needs_frame()
    }
}

/// Returns whether a hidden window has to update its tree right away because
/// a deadline is due; nobody would deliver a redraw for it in time.
fn drive_wakeup(
    tree: &mut UiTree,
    platform: &mut dyn Platform,
    window: Option<WindowId>,
    next_wakeup: Option<Instant>,
    now: Instant,
) -> bool {
    let due = next_wakeup.is_some_and(|deadline| deadline <= now);
    // A due frame wakeup (for example a caret blink toggle) must mark the
    // tree dirty, otherwise no redraw would be requested.
    if due {
        tree.handle().request_frame();
    } else if let Some(deadline) = next_wakeup {
        // The platform consumes its deadline when firing; restore a future one.
        platform.schedule_wakeup(deadline);
    }
    if let Some(window) = window {
        flush_tree_commands(tree, platform, window);
        if platform.window_occluded(window) {
            if due {
                return true;
            }
            if tree_needs_frame(tree, platform, window) {
                platform.request_redraw(window);
            }
            return false;
        }
        // A scheduled wakeup from `FrameOutput::next_wakeup` fires when an
        // animation delay elapses; at that point `needs_frame()` is still
        // false because the animation has not produced a new value yet.
        // `has_pending_animations()` covers that case so the redraw runs
        // and the animation starts.
        if tree.needs_frame() || tree.has_pending_animations() {
            platform.request_redraw(window);
        }
    }
    false
}

impl AppHandler for AppRunner {
    fn ready(&mut self, platform: &mut dyn Platform) {
        let options = self.options.take().unwrap_or_default();
        self.tree.set_clipboard(platform.clipboard());
        let waker = platform.waker();
        register_platform_waker(waker.clone());
        self.hot_reload.start(waker.clone());
        if let Some(renderer) = &mut self.renderer {
            renderer.set_image_waker(waker.clone());
        }
        self.tree
            .set_frame_request_callback(Rc::new(move || waker.wake_by_ref()));
        match platform.create_window(options) {
            Ok(window) => {
                self.window = Some(window);
                if let Some(size) = platform.window_size(window) {
                    self.size = size;
                }
                self.scale = platform.scale_factor(window);
                self.tree
                    .set_window_maximized(platform.window_maximized(window));
                platform.request_redraw(window);
            }
            Err(error) => eprintln!("rust-ui: failed to request window: {error}"),
        }
        // Views mounted before the event loop started may have queued dialogs.
        drain_dialog_requests(platform);
        #[cfg(all(debug_assertions, feature = "inspect"))]
        if self.inspect_requested && self.inspect.is_none() {
            self.inspect = crate::inspect::start_window_inspect(platform.waker());
        }
    }

    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent) {
        #[cfg(all(debug_assertions, feature = "inspect"))]
        self.poll_inspect(platform);
        if self.window != Some(window) {
            return;
        }
        if let InputEvent::Window(WindowEvent::CloseRequested) = &event {
            // The platform closes a window only when the app calls
            // close_window: the request reaches the tree first so handlers can
            // react, then the close handler (default: close) may veto.
            self.tree.handle_event(event);
            self.flush_commands(platform, window);
            if close_allowed(&mut self.close_handler) {
                self.close(platform, window);
            } else {
                self.request_needed_frame(platform, window);
            }
            return;
        }
        let refresh_maximized = matches!(
            &event,
            InputEvent::Window(
                WindowEvent::Resized(_)
                    | WindowEvent::ScaleFactorChanged(_)
                    | WindowEvent::Focused(_)
            )
        );
        match &event {
            InputEvent::Window(WindowEvent::CreateFailed(message)) => {
                eprintln!("rust-ui: window creation failed: {message}");
                if let Some(renderer) = &mut self.renderer {
                    renderer.window_closed(window);
                }
                self.hidden_paint_pending = false;
                self.window = None;
                return;
            }
            InputEvent::Window(WindowEvent::Resized(size)) => self.size = *size,
            InputEvent::Window(WindowEvent::ScaleFactorChanged(scale)) => self.scale = *scale,
            _ => {}
        }
        self.tree.handle_event(event);
        self.flush_commands(platform, window);
        if refresh_maximized {
            self.tree
                .set_window_maximized(platform.window_maximized(window));
        }
        self.request_needed_frame(platform, window);
    }

    fn redraw(&mut self, platform: &mut dyn Platform, target: &WindowTarget) {
        if self.window != Some(target.window) {
            return;
        }
        if self.renderer.is_none() {
            if self.pending_renderer.is_some() {
                // The renderer is joined here, on first use, so its background
                // initialization overlapped platform setup and window creation.
                if !self.ensure_renderer(platform, target.window) {
                    return;
                }
            } else if self.recovery.in_episode() {
                // A rebuild after a device loss is pending or has stopped. The
                // recovery state machine decides what happens next; the window
                // stays open either way so the app can still save and close.
                self.drive_device_recovery(platform, Instant::now());
                return;
            } else {
                return;
            }
        }
        self.size = target.size;
        self.scale = target.scale;
        let now = Instant::now();
        let hidden = platform.window_occluded(target.window);
        let (scene, paint) = self.update_tree_for_redraw(platform, target.window, now, hidden);
        if paint {
            let Some(presented) = self.render_scene(platform, target, &scene, now, hidden) else {
                return;
            };
            if presented {
                self.finish_presented_frame(hidden);
            }
        }
        if let Some(handler) = &mut self.frame_stats_handler {
            let stats = self.frame_meter.record(now, now.elapsed(), self.wakeups);
            let handle = self.tree.handle();
            if !handler(stats, &handle) {
                // Same close path as the smoke-frame limit: the platform
                // queues CloseRequested asynchronously.
                platform.window_command(target.window, WindowCommand::Close);
            }
        }
        if let Some(handler) = &mut self.frame_handler {
            let handle = self.tree.handle();
            if let Some(renderer) = &mut self.renderer {
                handler(renderer, &handle, now.duration_since(self.started));
            }
        }
        self.flush_commands(platform, target.window);
        if let Some(limit) = self.smoke_frame_limit {
            self.frames_drawn += 1;
            if self.frames_drawn >= limit {
                // Smoke runs close through the regular close path, so close
                // handlers and cleanup see the same sequence as a native
                // close. The platform queues CloseRequested asynchronously.
                platform.window_command(target.window, WindowCommand::Close);
            }
        }
        // A smoke run keeps requesting redraws until the frame limit is
        // reached, even when the tree is clean, so the run always terminates.
        let smoke_pending = self
            .smoke_frame_limit
            .is_some_and(|limit| self.frames_drawn < limit);
        // While a retry is pending the wakeup at its deadline drives the next
        // frame; requesting a redraw here as well would spin in a tight loop.
        // The same holds while a device-loss rebuild wait is pending or
        // recovery has stopped.
        if self.needs_another_redraw(platform, target.window, smoke_pending) {
            platform.request_redraw(target.window);
        }
    }

    fn wakeup(&mut self, platform: &mut dyn Platform) {
        self.wakeups = self.wakeups.wrapping_add(1);
        let now = Instant::now();
        if self.render_retry.poll(now) {
            // A skipped or failed frame is retried now.
            self.tree.handle().request_frame();
        } else if let Some(deadline) = self.render_retry.deadline() {
            // The platform consumes its deadline when firing; restore a
            // future one.
            platform.schedule_wakeup(deadline);
        }
        self.poll_device_recovery(platform, now);
        if let Some(renderer) = &self.renderer {
            let retry_due = renderer
                .next_image_wakeup()
                .is_some_and(|deadline| deadline <= Instant::now());
            if renderer.take_image_wakeup() || retry_due {
                self.tree.handle().request_frame();
            }
        }
        // Hot-reload updates wait in a queue filled by the listener threads;
        // applying them here keeps the tree on the UI thread between frames.
        self.hot_reload.poll(&mut self.tree);
        #[cfg(all(debug_assertions, feature = "inspect"))]
        self.poll_inspect(platform);
        run_ready_tasks();
        // Tasks and cross-thread signals may have queued dialog requests;
        // dispatch them even without a window so a parent-less dialog can open.
        drain_dialog_requests(platform);
        let now = Instant::now();
        let update_hidden =
            drive_wakeup(&mut self.tree, platform, self.window, self.next_wakeup, now);
        if update_hidden && let Some(window) = self.window {
            let (_, changed) = self.update_tree(platform, window, now);
            self.note_hidden_work(true, changed);
            self.flush_commands(platform, window);
            if changed {
                // The frame consumed the dirty state, so the tree alone can no
                // longer answer whether this hidden update needs presentation.
                platform.request_redraw(window);
            } else {
                self.request_needed_frame(platform, window);
            }
        }
    }

    fn menu_event(&mut self, platform: &mut dyn Platform, id: &str) {
        let Some(close) = menu_requests_close(&mut self.menu_handler, id) else {
            eprintln!("rust-ui: menu event without a handler: {id}");
            return;
        };
        if close {
            if let Some(window) = self.window {
                self.event(
                    platform,
                    window,
                    InputEvent::Window(WindowEvent::CloseRequested),
                );
            }
            return;
        }
        if let Some(window) = self.window {
            self.flush_commands(platform, window);
            self.request_needed_frame(platform, window);
        }
    }

    fn access_action(
        &mut self,
        platform: &mut dyn Platform,
        window: WindowId,
        node: NodeId,
        action: AccessAction,
    ) {
        self.event(
            platform,
            window,
            InputEvent::Access(AccessEvent::new(node, action)),
        );
    }
}

impl App {
    /// Returns the initial size the window was configured with.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::Size;
    /// use rui::app::App;
    ///
    /// let app = App::window("Size", Size::new(320.0, 180.0));
    /// assert_eq!(app.initial_size(), Size::new(320.0, 180.0));
    /// ```
    pub fn initial_size(&self) -> Size {
        self.options.size
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::task::Waker;

    use rui_core::access::AccessUpdate;
    use rui_core::events::{Event, InputEvent, PointerEvent, PointerPhase};
    use rui_core::geom::{Point, Rect};
    use rui_core::overlay::Portal;
    use rui_core::traits::{
        Cursor, OpenDialogCallback, OpenDialogOptions, SaveDialogCallback, SaveDialogOptions,
        WindowCommand,
    };
    use rui_core::view::{NodeRef, div};
    use rui_primitives::text_input::{TextInput, TextInputProps};
    use rui_style::{Theme, parse_class};

    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    enum ImeCall {
        Session(u64),
        Area(Option<Rect>),
        Allowed(bool),
    }

    #[derive(Default)]
    struct DeadlinePlatform {
        next_wakeup: Option<Instant>,
        redraws: Vec<WindowId>,
        ime: Vec<ImeCall>,
        maximized_queries: Cell<u32>,
        opened_urls: Vec<String>,
        occluded: bool,
    }

    impl DeadlinePlatform {
        fn fire_due(&mut self, now: Instant) -> bool {
            if self.next_wakeup.is_some_and(|deadline| deadline <= now) {
                self.next_wakeup = None;
                true
            } else {
                false
            }
        }
    }

    impl Platform for DeadlinePlatform {
        fn create_window(&mut self, _options: WindowOptions) -> Result<WindowId, PlatformError> {
            Ok(WindowId(1))
        }

        fn close_window(&mut self, _id: WindowId) -> Result<(), PlatformError> {
            Ok(())
        }

        fn window_ids(&self) -> Vec<WindowId> {
            Vec::new()
        }

        fn window_size(&self, _id: WindowId) -> Option<Size> {
            None
        }

        fn scale_factor(&self, _id: WindowId) -> f32 {
            1.0
        }

        fn clipboard_write(&mut self, _text: &str) -> Result<(), PlatformError> {
            Ok(())
        }

        fn clipboard_read(&mut self) -> Result<Option<String>, PlatformError> {
            Ok(None)
        }

        fn primary_selection_write(&mut self, _text: &str) -> Result<(), PlatformError> {
            Ok(())
        }

        fn primary_selection_read(&mut self) -> Result<Option<String>, PlatformError> {
            Ok(None)
        }

        fn set_cursor(&mut self, _id: WindowId, _cursor: Cursor) {}

        fn set_ime_area(&mut self, _id: WindowId, area: Option<Rect>) {
            self.ime.push(ImeCall::Area(area));
        }

        fn set_ime_allowed(&mut self, _id: WindowId, allowed: bool) {
            self.ime.push(ImeCall::Allowed(allowed));
        }

        fn set_ime_session(&mut self, _id: WindowId, session: u64) {
            self.ime.push(ImeCall::Session(session));
        }

        fn update_access(&mut self, _id: WindowId, _update: AccessUpdate) {}

        fn request_redraw(&mut self, id: WindowId) {
            self.redraws.push(id);
        }

        fn open_file_dialog(&mut self, _options: OpenDialogOptions, _callback: OpenDialogCallback) {
        }

        fn save_file_dialog(&mut self, _options: SaveDialogOptions, _callback: SaveDialogCallback) {
        }

        fn set_menu(&mut self, _menu: Option<MenuSpec>) -> Result<(), PlatformError> {
            Ok(())
        }

        fn schedule_wakeup(&mut self, deadline: Instant) {
            self.next_wakeup = Some(match self.next_wakeup {
                Some(existing) => existing.min(deadline),
                None => deadline,
            });
        }

        fn waker(&self) -> Waker {
            Waker::noop().clone()
        }

        fn window_occluded(&self, _id: WindowId) -> bool {
            self.occluded
        }

        fn window_maximized(&self, _id: WindowId) -> bool {
            self.maximized_queries
                .set(self.maximized_queries.get().saturating_add(1));
            false
        }

        fn open_url(&mut self, url: &str) -> Result<(), PlatformError> {
            self.opened_urls.push(url.to_owned());
            Ok(())
        }

        fn window_command(&mut self, _id: WindowId, _command: WindowCommand) {}
    }

    #[test]
    fn runner_flushes_queued_open_url_and_requests_redraw() {
        let mut tree = UiTree::new();
        let handle = tree.handle();
        handle
            .open_url("https://example.com/docs?token=secret")
            .unwrap();
        let mut platform = DeadlinePlatform::default();
        drive_wakeup(
            &mut tree,
            &mut platform,
            Some(WindowId(1)),
            None,
            Instant::now(),
        );
        assert_eq!(
            platform.opened_urls,
            vec![String::from("https://example.com/docs?token=secret")]
        );
        assert_eq!(platform.redraws, vec![WindowId(1)]);
    }

    #[test]
    fn runner_rejects_raw_open_url_command_without_calling_platform() {
        let target = NodeRef::new();
        let class = parse_class("w-[50px] h-[50px]", &Theme::default()).unwrap();
        let mut tree = UiTree::new();
        tree.mount_view(
            div()
                .class(class)
                .node_ref(target.clone())
                .on(Event::Click, |cx| {
                    cx.window_command(WindowCommand::OpenUrl(String::from("file:///etc/passwd")));
                }),
        );
        let mut layout = TaffyLayoutEngine::new();
        let mut text = ParleyTextSystem::without_system_fonts();
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(&mut services, Size::new(50.0, 50.0), 1.0, Instant::now());
        let bounds = tree.node(target.id().unwrap()).unwrap().bounds();
        let point = Point::new(bounds.origin.x + 5.0, bounds.origin.y + 5.0);
        let now = Instant::now();
        tree.handle_event_at(
            InputEvent::Pointer(PointerEvent::new(PointerPhase::Down, point)),
            now,
        );
        tree.handle_event_at(
            InputEvent::Pointer(PointerEvent::new(PointerPhase::Up, point)),
            now,
        );
        let mut platform = DeadlinePlatform::default();
        flush_tree_commands(&mut tree, &mut platform, WindowId(1));
        assert!(
            platform.opened_urls.is_empty(),
            "raw OpenUrl commands are validated before platform.open_url"
        );
    }

    #[test]
    fn redacted_url_removes_user_info_query_and_fragment() {
        assert_eq!(
            redact_url_for_log("https://user:pass@example.com:8443/docs?token=secret#part"),
            "https://example.com:8443/docs"
        );
        assert_eq!(
            redact_url_for_log("http://example.com?q=1"),
            "http://example.com"
        );
        assert_eq!(
            redact_url_for_log("https://example.com#frag"),
            "https://example.com"
        );
    }

    fn test_runner(tree: UiTree) -> AppRunner {
        AppRunner {
            tree,
            layout: TaffyLayoutEngine::new(),
            text: ParleyTextSystem::without_system_fonts(),
            renderer: None,
            pending_renderer: None,
            init_error: Rc::new(RefCell::new(None)),
            window: Some(WindowId(1)),
            size: Size::new(320.0, 200.0),
            scale: 1.0,
            options: None,
            close_handler: None,
            menu_handler: None,
            frame_handler: None,
            frame_stats_handler: None,
            device_lost_handler: None,
            recovery: DeviceRecovery::new(false),
            rebuild_renderer: Box::new(|| Err(RenderError::Other(String::from("no GPU in tests")))),
            frame_meter: FrameMeter::default(),
            render_retry: RenderRetry::new(),
            wakeups: 0,
            hot_reload: DevHook::from_env(),
            started: Instant::now(),
            next_wakeup: None,
            hidden_paint_pending: false,
            smoke_frame_limit: None,
            frames_drawn: 0,
            #[cfg(all(debug_assertions, feature = "inspect"))]
            inspect: None,
            #[cfg(all(debug_assertions, feature = "inspect"))]
            inspect_requested: false,
        }
    }

    /// Drives the production hidden-paint policy with successful presents and
    /// returns the number of painted frames before the tree becomes idle.
    fn paint_hidden_until_idle(
        runner: &mut AppRunner,
        platform: &mut DeadlinePlatform,
        mut now: Instant,
    ) -> usize {
        let mut paints = 0;
        for _ in 0..32 {
            now += Duration::from_millis(16);
            let (_, paint) = runner.update_tree_for_redraw(platform, WindowId(1), now, true);
            if paint {
                paints += 1;
                runner.finish_presented_frame(true);
            }
            if !runner.hidden_paint_pending {
                return paints;
            }
        }
        panic!("hidden paint did not settle");
    }

    #[test]
    fn maximized_state_is_queried_only_after_window_events() {
        let mut platform = DeadlinePlatform::default();
        let mut runner = test_runner(UiTree::new());
        let move_event =
            InputEvent::Pointer(PointerEvent::new(PointerPhase::Move, Point::new(5.0, 5.0)));
        runner.event(&mut platform, WindowId(1), move_event);
        assert_eq!(
            platform.maximized_queries.get(),
            0,
            "pointer moves do not query the window state"
        );
        assert!(platform.redraws.is_empty());

        runner.event(
            &mut platform,
            WindowId(1),
            InputEvent::Window(WindowEvent::Resized(Size::new(320.0, 200.0))),
        );
        assert_eq!(platform.maximized_queries.get(), 1);

        runner.event(
            &mut platform,
            WindowId(1),
            InputEvent::Window(WindowEvent::Focused(true)),
        );
        assert_eq!(platform.maximized_queries.get(), 2);

        runner.event(
            &mut platform,
            WindowId(1),
            InputEvent::Window(WindowEvent::ScaleFactorChanged(2.0)),
        );
        assert_eq!(platform.maximized_queries.get(), 3);
    }

    #[test]
    fn builder_keeps_window_configuration() {
        let app = App::window("Hello", Size::new(640.0, 400.0));
        assert_eq!(app.initial_size(), Size::new(640.0, 400.0));
        assert_eq!(app.options.title, "Hello");
    }

    #[test]
    fn hidden_skipped_frame_rerequests_pending_paint_without_render_retry() {
        let start = Instant::now();
        let mut runner = test_runner(UiTree::new());
        let mut platform = DeadlinePlatform {
            occluded: true,
            ..Default::default()
        };
        runner.hidden_paint_pending = true;
        runner.handle_skipped_frame(&mut platform, start, true);
        assert_eq!(runner.render_retry.deadline(), None);
        assert_eq!(platform.next_wakeup, None);
        assert_eq!(runner.render_retry.delay, RenderRetry::INITIAL_DELAY);
        assert!(runner.hidden_paint_pending);
        assert!(runner.needs_another_redraw(&platform, WindowId(1), false));
        platform.request_redraw(WindowId(1));
        assert_eq!(platform.redraws, vec![WindowId(1)]);

        runner.hidden_paint_pending = false;
        platform.redraws.clear();
        assert!(!runner.needs_another_redraw(&platform, WindowId(1), false));
        assert!(platform.redraws.is_empty());

        platform.occluded = false;
        runner.handle_skipped_frame(&mut platform, start, false);
        let deadline = start + RenderRetry::INITIAL_DELAY;
        assert_eq!(runner.render_retry.deadline(), Some(deadline));
        assert_eq!(platform.next_wakeup, Some(deadline));
        runner.finish_presented_frame(false);
        assert!(!runner.hidden_paint_pending);
    }

    #[test]
    fn render_retry_backs_off_and_resets_on_success() {
        let start = Instant::now();
        let mut retry = RenderRetry::new();
        assert_eq!(retry.deadline(), None);

        // The first failure retries after the initial delay.
        let first = retry.record_failure(start);
        assert_eq!(first, start + RenderRetry::INITIAL_DELAY);
        assert_eq!(retry.deadline(), Some(first));

        // A failure while a future deadline is pending keeps the earlier one.
        let second = retry.record_failure(start + Duration::from_millis(10));
        assert_eq!(second, first, "a pending future deadline wins");

        // A failure after the pending deadline passed replaces it with
        // now + the doubled delay.
        let third = retry.record_failure(first + Duration::from_millis(1));
        assert_eq!(
            third,
            first + Duration::from_millis(1) + Duration::from_millis(200)
        );

        // The backoff caps at MAX_DELAY.
        let mut retry = RenderRetry::new();
        let mut now = start;
        for _ in 0..16 {
            now = retry.record_failure(now) + Duration::from_millis(1);
        }
        let capped = retry.record_failure(now);
        assert_eq!(capped, now + RenderRetry::MAX_DELAY);

        // A presented frame resets the backoff and clears the deadline.
        retry.record_success();
        assert_eq!(retry.deadline(), None);
        assert_eq!(
            retry.record_failure(start),
            start + RenderRetry::INITIAL_DELAY
        );
    }

    #[test]
    fn render_retry_polls_due_deadlines_and_deduplicates_errors() {
        let start = Instant::now();
        let mut retry = RenderRetry::new();
        assert!(!retry.poll(start), "no deadline is never due");

        let deadline = retry.record_failure(start);
        assert!(!retry.poll(start), "a future deadline is not due");
        assert_eq!(retry.deadline(), Some(deadline), "kept for re-arming");
        assert!(retry.poll(deadline), "the deadline is due at its instant");
        assert_eq!(retry.deadline(), None, "a due deadline is consumed");
        assert!(!retry.poll(deadline));

        // A persisting error is logged once; a different or recovered error
        // logs again.
        assert!(retry.should_log("surface lost"));
        assert!(!retry.should_log("surface lost"));
        assert!(retry.should_log("device lost"));
        retry.record_success();
        assert!(retry.should_log("surface lost"));
    }

    #[test]
    fn device_recovery_notifies_once_then_rebuilds_immediately() {
        let start = Instant::now();
        let mut recovery = DeviceRecovery::new(false);
        assert!(!recovery.in_episode());
        assert_eq!(recovery.step(start), RecoveryStep::Notify);
        assert_eq!(recovery.step(start), RecoveryStep::Rebuild);
        // A further question right after the attempt backs off instead of
        // rebuilding in a tight loop (the attempt failed or the device was
        // lost again before any presented frame).
        assert_eq!(
            recovery.step(start),
            RecoveryStep::Wait(start + DeviceRecovery::INITIAL_DELAY)
        );
    }

    #[test]
    fn device_recovery_backs_off_and_stops_after_the_budget() {
        let start = Instant::now();
        let mut recovery = DeviceRecovery::new(false);
        assert_eq!(recovery.step(start), RecoveryStep::Notify);
        let mut now = start;
        for attempt in 1..=DeviceRecovery::MAX_ATTEMPTS {
            assert_eq!(
                recovery.step(now),
                RecoveryStep::Rebuild,
                "attempt {attempt}"
            );
            // The attempt failed; the next one is scheduled with a doubling
            // backoff capped at MAX_DELAY, except after the last attempt.
            let step = recovery.step(now);
            if attempt < DeviceRecovery::MAX_ATTEMPTS {
                let RecoveryStep::Wait(deadline) = step else {
                    panic!("attempt {attempt} must schedule a wait, got {step:?}");
                };
                assert!(deadline > now, "the wait lies in the future");
                assert!(
                    deadline - now <= DeviceRecovery::MAX_DELAY,
                    "the backoff is capped"
                );
                now = deadline;
            } else {
                assert_eq!(
                    step,
                    RecoveryStep::Stop { report: true },
                    "the last failure stops with a one-time report"
                );
            }
        }
        assert!(recovery.is_stopped());
        assert_eq!(recovery.deadline(), None, "nothing is scheduled any more");
        assert_eq!(
            recovery.step(now),
            RecoveryStep::Stop { report: false },
            "later questions stay stopped without repeating the report"
        );
    }

    #[test]
    fn device_recovery_presented_frame_resets_budget_and_notification() {
        let start = Instant::now();
        let mut recovery = DeviceRecovery::new(false);
        assert_eq!(recovery.step(start), RecoveryStep::Notify);
        assert_eq!(recovery.step(start), RecoveryStep::Rebuild);
        assert!(matches!(recovery.step(start), RecoveryStep::Wait(_)));

        recovery.presented_frame();
        assert!(!recovery.in_episode());
        assert!(!recovery.blocking());

        // A new loss after the presented frame notifies again and starts with
        // a fresh budget: the first rebuild is immediate once more.
        let later = start + Duration::from_secs(30);
        assert_eq!(recovery.step(later), RecoveryStep::Notify);
        assert_eq!(recovery.step(later), RecoveryStep::Rebuild);
    }

    #[test]
    fn device_recovery_shared_notifies_once_and_never_rebuilds() {
        let start = Instant::now();
        let mut recovery = DeviceRecovery::new(true);
        assert_eq!(recovery.step(start), RecoveryStep::Notify);
        assert_eq!(
            recovery.step(start),
            RecoveryStep::Stop { report: false },
            "a shared device is never rebuilt"
        );
        assert!(recovery.is_stopped());
        assert_eq!(recovery.deadline(), None);
        // Repeated questions about the same lost device do nothing.
        assert_eq!(recovery.step(start), RecoveryStep::Stop { report: false });
        assert_eq!(
            recovery.step(start + Duration::from_secs(60)),
            RecoveryStep::Stop { report: false }
        );
    }

    #[test]
    fn device_recovery_wait_rearms_until_the_deadline_is_due() {
        let start = Instant::now();
        let mut recovery = DeviceRecovery::new(false);
        assert_eq!(recovery.step(start), RecoveryStep::Notify);
        assert_eq!(recovery.step(start), RecoveryStep::Rebuild);
        let RecoveryStep::Wait(deadline) = recovery.step(start) else {
            panic!("a failed attempt schedules a wait");
        };
        assert_eq!(recovery.deadline(), Some(deadline));
        assert!(recovery.blocking());
        // Before the deadline the wait is re-armed, not rebuilt.
        assert_eq!(
            recovery.step(deadline - Duration::from_millis(1)),
            RecoveryStep::Wait(deadline)
        );
        // At the deadline the next attempt starts.
        assert_eq!(recovery.step(deadline), RecoveryStep::Rebuild);
        assert_eq!(recovery.deadline(), None);
    }

    /// Builds a runner whose rebuild stub always fails and counts its calls,
    /// with a device-lost handler that counts its runs.
    fn recovery_runner(
        shared: bool,
        rebuilds: Rc<Cell<u32>>,
        notifications: Rc<Cell<u32>>,
    ) -> AppRunner {
        let mut runner = test_runner(UiTree::new());
        runner.recovery = DeviceRecovery::new(shared);
        runner.rebuild_renderer = Box::new(move || {
            rebuilds.set(rebuilds.get() + 1);
            Err(RenderError::Other(String::from(
                "adapter not available yet",
            )))
        });
        runner.device_lost_handler = Some(Box::new(move || {
            notifications.set(notifications.get() + 1);
        }));
        runner
    }

    #[test]
    fn failed_rebuild_is_followed_by_another_attempt_after_the_backoff() {
        let rebuilds = Rc::new(Cell::new(0));
        let notifications = Rc::new(Cell::new(0));
        let mut runner = recovery_runner(false, Rc::clone(&rebuilds), Rc::clone(&notifications));
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();

        // The loss notifies once and attempts the first rebuild immediately.
        runner.drive_device_recovery(&mut platform, start);
        assert_eq!(rebuilds.get(), 1);
        assert_eq!(notifications.get(), 1);
        let first_deadline = start + DeviceRecovery::INITIAL_DELAY;
        assert_eq!(platform.next_wakeup, Some(first_deadline));

        // A redraw while no renderer is installed re-arms the pending wait
        // instead of freezing or rebuilding early.
        platform.next_wakeup = None;
        runner.drive_device_recovery(&mut platform, start);
        assert_eq!(rebuilds.get(), 1, "no early rebuild before the deadline");
        assert_eq!(platform.next_wakeup, Some(first_deadline));

        // The wakeup at the deadline really attempts the next rebuild.
        platform.next_wakeup = None;
        runner.poll_device_recovery(&mut platform, first_deadline);
        assert_eq!(rebuilds.get(), 2, "the due wakeup retries the rebuild");
        assert_eq!(notifications.get(), 1, "the handler still ran only once");
        assert_eq!(
            platform.next_wakeup,
            Some(first_deadline + Duration::from_millis(100)),
            "the backoff doubles"
        );
    }

    #[test]
    fn device_lost_handler_runs_once_over_several_failed_attempts() {
        let rebuilds = Rc::new(Cell::new(0));
        let notifications = Rc::new(Cell::new(0));
        let mut runner = recovery_runner(false, Rc::clone(&rebuilds), Rc::clone(&notifications));
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();

        runner.drive_device_recovery(&mut platform, start);
        for _ in 0..5 {
            let deadline = platform.next_wakeup.expect("a retry is scheduled");
            platform.next_wakeup = None;
            runner.poll_device_recovery(&mut platform, deadline);
        }
        assert_eq!(rebuilds.get(), 6, "first attempt plus five retries");
        assert_eq!(notifications.get(), 1, "one notification per loss episode");
    }

    #[test]
    fn shared_context_never_rebuilds_and_notifies_once() {
        let rebuilds = Rc::new(Cell::new(0));
        let notifications = Rc::new(Cell::new(0));
        let mut runner = recovery_runner(true, Rc::clone(&rebuilds), Rc::clone(&notifications));
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();

        runner.drive_device_recovery(&mut platform, start);
        assert_eq!(notifications.get(), 1);
        assert_eq!(rebuilds.get(), 0, "a shared device is never rebuilt");
        assert_eq!(
            platform.next_wakeup, None,
            "no retry loop on the lost device"
        );

        // Further losses on the same device neither notify nor schedule.
        runner.drive_device_recovery(&mut platform, start + Duration::from_secs(5));
        runner.poll_device_recovery(&mut platform, start + Duration::from_secs(10));
        assert_eq!(notifications.get(), 1);
        assert_eq!(rebuilds.get(), 0);
        assert_eq!(platform.next_wakeup, None);
    }

    #[test]
    fn after_the_budget_nothing_is_scheduled_any_more() {
        let rebuilds = Rc::new(Cell::new(0));
        let notifications = Rc::new(Cell::new(0));
        let mut runner = recovery_runner(false, Rc::clone(&rebuilds), Rc::clone(&notifications));
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();

        runner.drive_device_recovery(&mut platform, start);
        let mut now = start;
        for _ in 0..DeviceRecovery::MAX_ATTEMPTS {
            let Some(deadline) = platform.next_wakeup else {
                break;
            };
            platform.next_wakeup = None;
            now = deadline;
            runner.poll_device_recovery(&mut platform, now);
        }
        assert_eq!(rebuilds.get(), DeviceRecovery::MAX_ATTEMPTS);
        assert_eq!(notifications.get(), 1);
        assert!(runner.recovery.is_stopped());
        assert_eq!(
            platform.next_wakeup, None,
            "no wakeup after the last attempt"
        );

        // Later redraws and wakeups schedule nothing and do not rebuild.
        runner.drive_device_recovery(&mut platform, now + Duration::from_secs(5));
        runner.poll_device_recovery(&mut platform, now + Duration::from_secs(10));
        assert_eq!(rebuilds.get(), DeviceRecovery::MAX_ATTEMPTS);
        assert_eq!(notifications.get(), 1);
        assert_eq!(platform.next_wakeup, None);
        assert!(runner.window.is_some(), "the window stays open");
    }

    #[test]
    fn presented_frame_resets_budget_and_notification_in_the_runner() {
        let rebuilds = Rc::new(Cell::new(0));
        let notifications = Rc::new(Cell::new(0));
        let mut runner = recovery_runner(false, Rc::clone(&rebuilds), Rc::clone(&notifications));
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();

        runner.drive_device_recovery(&mut platform, start);
        assert_eq!(notifications.get(), 1);
        assert_eq!(rebuilds.get(), 1);

        // A presented frame ends the episode.
        runner.recovery.presented_frame();
        platform.next_wakeup = None;

        // The next loss notifies again and rebuilds immediately.
        let later = start + Duration::from_secs(30);
        runner.drive_device_recovery(&mut platform, later);
        assert_eq!(notifications.get(), 2, "a new loss notifies again");
        assert_eq!(rebuilds.get(), 2, "the fresh budget rebuilds immediately");
        assert_eq!(
            platform.next_wakeup,
            Some(later + DeviceRecovery::INITIAL_DELAY),
            "the backoff starts over"
        );
    }

    #[test]
    fn frame_meter_reports_index_interval_work_and_wakeups() {
        let start = Instant::now();
        let mut meter = FrameMeter::default();
        let first = meter.record(start, Duration::from_millis(3), 0);
        assert_eq!(first.index, 1);
        assert_eq!(first.interval, Duration::ZERO);
        assert_eq!(first.work, Duration::from_millis(3));
        assert_eq!(first.wakeups, 0);

        let second = meter.record(
            start + Duration::from_millis(16),
            Duration::from_millis(2),
            5,
        );
        assert_eq!(second.index, 2);
        assert_eq!(second.interval, Duration::from_millis(16));
        assert_eq!(second.work, Duration::from_millis(2));
        assert_eq!(second.wakeups, 5);
    }

    #[test]
    fn join_pending_renderer_maps_errors_to_messages() {
        let failed = std::thread::spawn(|| Err(RenderError::Other(String::from("no adapter"))));
        assert_eq!(
            join_pending_renderer(failed)
                .err()
                .expect("expected an error"),
            "renderer: renderer error: no adapter"
        );

        let panicked = std::thread::spawn(|| -> Result<WgpuRenderer, RenderError> {
            panic!("device lost");
        });
        assert_eq!(
            join_pending_renderer(panicked)
                .err()
                .expect("expected an error"),
            "renderer: initialization thread panicked"
        );
    }

    #[test]
    fn ensure_renderer_failure_records_error_and_closes_window() {
        let init_error = Rc::new(RefCell::new(None::<PlatformError>));
        let mut runner = AppRunner {
            tree: UiTree::new(),
            layout: TaffyLayoutEngine::new(),
            text: ParleyTextSystem::without_system_fonts(),
            renderer: None,
            pending_renderer: Some(std::thread::spawn(|| {
                Err(RenderError::Other(String::from("no adapter")))
            })),
            init_error: Rc::clone(&init_error),
            window: Some(WindowId(1)),
            size: Size::new(320.0, 200.0),
            scale: 1.0,
            options: None,
            close_handler: None,
            menu_handler: None,
            frame_handler: None,
            frame_stats_handler: None,
            device_lost_handler: None,
            recovery: DeviceRecovery::new(false),
            rebuild_renderer: Box::new(|| Err(RenderError::Other(String::from("no GPU in tests")))),
            frame_meter: FrameMeter::default(),
            render_retry: RenderRetry::new(),
            wakeups: 0,
            hot_reload: DevHook::from_env(),
            started: Instant::now(),
            next_wakeup: None,
            hidden_paint_pending: false,
            smoke_frame_limit: None,
            frames_drawn: 0,
            #[cfg(all(debug_assertions, feature = "inspect"))]
            inspect: None,
            #[cfg(all(debug_assertions, feature = "inspect"))]
            inspect_requested: false,
        };
        let mut platform = DeadlinePlatform::default();
        assert!(!runner.ensure_renderer(&mut platform, WindowId(1)));
        assert_eq!(runner.window, None, "the window must close on failure");
        assert!(
            matches!(&*init_error.borrow(), Some(PlatformError::Other(message)) if message == "renderer: renderer error: no adapter"),
            "the initialization error must be recorded for run"
        );
        // A second call without a pending handle stays failed without
        // overwriting the recorded error.
        assert!(!runner.ensure_renderer(&mut platform, WindowId(1)));
    }

    #[test]
    fn close_handler_defaults_to_close_and_can_veto() {
        assert!(close_allowed(&mut None));
        let mut veto: Option<Box<dyn FnMut() -> bool>> = Some(Box::new(|| false));
        assert!(!close_allowed(&mut veto));
        let mut allow: Option<Box<dyn FnMut() -> bool>> = Some(Box::new(|| true));
        assert!(close_allowed(&mut allow));
    }

    #[test]
    fn menu_handler_receives_ids_and_can_request_close() {
        let mut app = App::window("Hello", Size::new(640.0, 400.0))
            .on_menu(MenuSpec::default(), |id| id == "quit");
        assert_eq!(app.menu, Some(MenuSpec::default()));
        assert_eq!(
            menu_requests_close(&mut app.menu_handler, "open"),
            Some(false)
        );
        assert_eq!(
            menu_requests_close(&mut app.menu_handler, "quit"),
            Some(true)
        );

        let mut missing: Option<MenuHandler> = None;
        assert_eq!(menu_requests_close(&mut missing, "quit"), None);
    }

    #[test]
    fn unsupported_install_warns_and_other_errors_stay_fatal() {
        assert!(
            warn_unsupported_or_propagate(PlatformError::Unsupported(String::from("menu bar")))
                .is_ok()
        );
        let error =
            warn_unsupported_or_propagate(PlatformError::Menu(String::from("duplicate id")))
                .unwrap_err();
        assert!(matches!(error, PlatformError::Menu(message) if message == "duplicate id"));
        let error =
            warn_unsupported_or_propagate(PlatformError::Window(String::from("no display")))
                .unwrap_err();
        assert!(matches!(error, PlatformError::Window(_)));
    }

    #[test]
    fn builder_keeps_the_tray_spec() {
        let tray = TraySpec::new("Status", 1, 1, vec![0, 0, 0, 255]);
        let app = App::window("Hello", Size::new(640.0, 400.0)).tray(tray.clone());
        assert_eq!(app.tray, Some(tray));
        assert_eq!(app.menu, None);
    }

    #[test]
    fn tray_context_menu_ids_run_through_the_on_menu_handler() {
        let mut app = App::window("Hello", Size::new(640.0, 400.0))
            .on_menu(MenuSpec::default(), |id| id == "quit")
            .tray(TraySpec::new("Status", 1, 1, vec![0, 0, 0, 255]));
        assert!(app.tray.is_some());
        // Tray context-menu activations arrive as menu events with their item id:
        assert_eq!(
            menu_requests_close(&mut app.menu_handler, "tray-open"),
            Some(false)
        );
        assert_eq!(
            menu_requests_close(&mut app.menu_handler, "quit"),
            Some(true)
        );
    }

    #[test]
    fn wakeup_rearms_only_a_future_deadline() {
        let start = Instant::now();
        let first = start + Duration::from_millis(500);
        let second = start + Duration::from_millis(800);
        let window = WindowId(1);
        let mut tree = UiTree::new();
        let mut platform = DeadlinePlatform::default();

        platform.schedule_wakeup(first);
        platform.schedule_wakeup(second);
        assert_eq!(platform.next_wakeup, Some(first));

        // An unrelated task or tray wakeup must not lose the newer deadline.
        drive_wakeup(
            &mut tree,
            &mut platform,
            Some(window),
            Some(second),
            start + Duration::from_millis(400),
        );
        assert!(platform.fire_due(first));
        drive_wakeup(&mut tree, &mut platform, Some(window), Some(second), first);
        assert_eq!(
            platform.next_wakeup,
            Some(second),
            "the future frame deadline was not re-armed"
        );
        assert!(platform.redraws.is_empty());

        assert!(platform.fire_due(second));
        drive_wakeup(&mut tree, &mut platform, Some(window), Some(second), second);
        assert!(tree.needs_frame());
        assert_eq!(platform.redraws, vec![window]);
        assert_eq!(
            platform.next_wakeup, None,
            "a due deadline must not be re-armed into a busy loop"
        );
        assert!(!platform.fire_due(second));
    }

    #[test]
    fn a_hidden_window_runs_timers_but_requests_no_animation_frames() {
        let window = WindowId(1);
        let mut tree = UiTree::new();
        tree.mount_view(
            div().class(parse_class("size-4 animate-spin", &Theme::default()).unwrap()),
        );
        let mut runner = test_runner(tree);
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();
        let _ = runner.update_tree(&mut platform, window, start);
        let _ = runner.update_tree(&mut platform, window, Instant::now());
        assert!(runner.tree.needs_frame());
        runner.wakeup(&mut platform);
        assert_eq!(platform.redraws, vec![window], "a visible window animates");

        // Hidden, the running animation is no reason for a frame.
        platform.redraws.clear();
        platform.occluded = true;
        runner.wakeup(&mut platform);
        assert!(platform.redraws.is_empty());

        // A due timer runs at once instead of waiting for a redraw.
        let ran = Rc::new(Cell::new(0));
        let count = Rc::clone(&ran);
        runner
            .tree
            .handle()
            .schedule_at(start, move || count.set(count.get() + 1));
        runner.next_wakeup = Some(start);
        runner.wakeup(&mut platform);
        assert_eq!(ran.get(), 1);
        platform.redraws.clear();
        runner.wakeup(&mut platform);
        assert!(platform.redraws.is_empty());

        // Shown again, the animation goes on by itself.
        platform.occluded = false;
        runner.wakeup(&mut platform);
        assert_eq!(platform.redraws, vec![window]);
    }

    #[test]
    fn an_occluded_window_counts_no_animation_frames() {
        let window = WindowId(1);
        let state = rui_core::reactive::signal(0_u32);
        let pressed = rui_core::reactive::signal(0_u32);
        let mut tree = UiTree::new();
        let label = NodeRef::new();
        tree.mount_view(
            div()
                .class(parse_class("size-40", &Theme::default()).unwrap())
                .on(rui_core::events::Event::Press, move |_| {
                    pressed.update(|count| *count += 1);
                })
                .child(div().class(parse_class("size-4 animate-spin", &Theme::default()).unwrap()))
                .child(
                    div()
                        .node_ref(label.clone())
                        .label(move || state.get().to_string()),
                ),
        );
        let mut runner = test_runner(tree);
        let mut platform = DeadlinePlatform::default();
        let mut now = Instant::now();
        // Runs the loop for 120 display refreshes and counts the frames.
        let run = |runner: &mut AppRunner, platform: &mut DeadlinePlatform, now: &mut Instant| {
            let mut frames = 0;
            for _ in 0..120 {
                *now += Duration::from_micros(8_333);
                runner.wakeup(platform);
                if !platform.redraws.is_empty() {
                    platform.redraws.clear();
                    let _ = runner.update_tree(platform, window, *now);
                    frames += 1;
                }
            }
            frames
        };
        for _ in 0..3 {
            let _ = runner.update_tree(&mut platform, window, now);
        }
        assert_eq!(run(&mut runner, &mut platform, &mut now), 120);

        platform.occluded = true;
        assert_eq!(run(&mut runner, &mut platform, &mut now), 0);

        // A state change updates the tree once, input is handled at once, and
        // the animation still asks for nothing.
        state.set(7);
        assert_eq!(run(&mut runner, &mut platform, &mut now), 1);
        let id = label.id().expect("bound label");
        let node = runner.tree.node(id).expect("mounted label");
        assert_eq!(node.label().as_deref(), Some("7"));
        runner
            .tree
            .handle_event(InputEvent::Pointer(PointerEvent::new(
                PointerPhase::Down,
                Point::new(100.0, 100.0),
            )));
        assert_eq!(pressed.get_untracked(), 1);
        run(&mut runner, &mut platform, &mut now);
        assert_eq!(run(&mut runner, &mut platform, &mut now), 0);

        // Shown again, every refresh has its frame.
        platform.occluded = false;
        assert_eq!(run(&mut runner, &mut platform, &mut now), 120);
    }

    #[test]
    fn hidden_paint_presents_real_changes_but_not_spinners_or_noop_timers() {
        let window = WindowId(1);
        let state = rui_core::reactive::signal(0_u32);
        let clicks = rui_core::reactive::signal(0_u32);
        let button = NodeRef::new();
        let label = state;
        let click_count = clicks;
        let mut tree = UiTree::new();
        tree.mount_view(
            div()
                .class(parse_class("size-40", &Theme::default()).unwrap())
                .node_ref(button.clone())
                .on(Event::Click, move |_| {
                    click_count.update(|count| *count += 1);
                })
                .child(div().class(parse_class("size-4 animate-spin", &Theme::default()).unwrap()))
                .child(div().label(move || label.get().to_string())),
        );
        let mut runner = test_runner(tree);
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();
        let (_, paint) = runner.update_tree_for_redraw(&mut platform, window, start, false);
        assert!(paint);
        runner.finish_presented_frame(false);

        platform.occluded = true;
        assert_eq!(
            paint_hidden_until_idle(&mut runner, &mut platform, start),
            0
        );

        state.set(1);
        assert!(paint_hidden_until_idle(&mut runner, &mut platform, start) > 0);
        assert_eq!(
            paint_hidden_until_idle(&mut runner, &mut platform, start),
            0
        );

        let bounds = runner
            .tree
            .node(button.id().expect("button is mounted"))
            .expect("button node")
            .bounds();
        let point = Point::new(bounds.origin.x + 5.0, bounds.origin.y + 5.0);
        let event = |phase| {
            InputEvent::Pointer(PointerEvent {
                pointer_id: rui_core::events::PointerId(0),
                phase,
                position: point,
                delta: Point::ZERO,
                button: Some(rui_core::events::MouseButton::Left),
                buttons: rui_core::events::MouseButtons {
                    left: phase == PointerPhase::Down,
                    ..Default::default()
                },
                modifiers: Default::default(),
                kind: Default::default(),
            })
        };
        platform.redraws.clear();
        runner.event(&mut platform, window, event(PointerPhase::Down));
        runner.event(&mut platform, window, event(PointerPhase::Up));
        assert_eq!(clicks.get_untracked(), 1);
        assert!(
            !platform.redraws.is_empty(),
            "the hidden click requests paint"
        );
        platform.redraws.clear();
        assert!(paint_hidden_until_idle(&mut runner, &mut platform, start) > 0);

        let deadline = Instant::now() - Duration::from_millis(1);
        let timer_state = state;
        runner
            .tree
            .handle()
            .schedule_at(deadline, move || timer_state.set(2));
        runner.next_wakeup = Some(deadline);
        platform.redraws.clear();
        runner.wakeup(&mut platform);
        assert!(runner.hidden_paint_pending);
        assert_eq!(platform.redraws, vec![window]);
        platform.redraws.clear();
        assert!(paint_hidden_until_idle(&mut runner, &mut platform, start) > 0);

        let ran = Rc::new(Cell::new(0_u32));
        let flag = Rc::clone(&ran);
        let deadline = Instant::now() - Duration::from_millis(1);
        runner
            .tree
            .handle()
            .schedule_at(deadline, move || flag.set(flag.get() + 1));
        runner.next_wakeup = Some(deadline);
        platform.redraws.clear();
        runner.wakeup(&mut platform);
        assert_eq!(ran.get(), 1);
        assert!(platform.redraws.is_empty());
        assert!(!runner.hidden_paint_pending);
        assert_eq!(
            paint_hidden_until_idle(&mut runner, &mut platform, start),
            0
        );
    }

    #[test]
    fn hidden_paint_finishes_a_finite_transition() {
        let window = WindowId(1);
        let faded = rui_core::reactive::signal(false);
        let mut tree = UiTree::new();
        tree.mount_view(
            div()
                .class(parse_class("transition-opacity duration-100", &Theme::default()).unwrap())
                .class_if(faded, parse_class("opacity-0", &Theme::default()).unwrap()),
        );
        let mut runner = test_runner(tree);
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();
        let (_, paint) = runner.update_tree_for_redraw(&mut platform, window, start, false);
        assert!(paint);
        runner.finish_presented_frame(false);
        platform.occluded = true;

        faded.set(true);
        let (_, paint) = runner.update_tree_for_redraw(
            &mut platform,
            window,
            start + Duration::from_millis(16),
            true,
        );
        assert!(paint, "the style change paints while hidden");
        runner.finish_presented_frame(true);
        assert!(runner.hidden_paint_pending, "the transition continues");

        let (_, paint) = runner.update_tree_for_redraw(
            &mut platform,
            window,
            start + Duration::from_millis(32),
            true,
        );
        assert!(paint, "animation sampling keeps the finite paint pending");
        runner.finish_presented_frame(true);
        assert!(runner.hidden_paint_pending);

        let (_, paint) = runner.update_tree_for_redraw(
            &mut platform,
            window,
            start + Duration::from_millis(200),
            true,
        );
        assert!(paint, "the final value is presented");
        runner.finish_presented_frame(true);
        assert!(!runner.hidden_paint_pending);
        assert_eq!(
            paint_hidden_until_idle(
                &mut runner,
                &mut platform,
                start + Duration::from_millis(200)
            ),
            0
        );
    }

    #[test]
    fn caret_blink_is_not_hidden_paint_work() {
        let window = WindowId(1);
        let field = NodeRef::new();
        let mut tree = UiTree::new();
        tree.mount_view(TextInput(
            TextInputProps::builder().node_ref(field.clone()).build(),
        ));
        let mut runner = test_runner(tree);
        let editor_factory = runner.text.editor_factory();
        runner.tree.set_editor_factory(editor_factory);
        runner
            .tree
            .handle()
            .request_focus(field.id().expect("field is mounted"), true);
        let mut platform = DeadlinePlatform::default();
        let start = Instant::now();
        let (_, changed) = runner.update_tree(&mut platform, window, start);
        assert!(changed, "mounting and focusing are real work");
        runner.finish_presented_frame(false);
        platform.occluded = true;

        let (_, changed) =
            runner.update_tree(&mut platform, window, start + Duration::from_millis(500));
        assert!(!changed, "a caret phase toggle is not real work");
        let (_, paint) = runner.update_tree_for_redraw(
            &mut platform,
            window,
            start + Duration::from_millis(1000),
            true,
        );
        assert!(!paint, "caret blink does not paint a hidden window");
        assert!(!runner.hidden_paint_pending);
    }

    fn frame_focus(
        tree: &mut UiTree,
        layout: &mut TaffyLayoutEngine,
        text: &mut ParleyTextSystem,
        target: &NodeRef,
        epoch: Instant,
    ) -> rui_core::FrameOutput {
        let id = target.id().expect("node ref is bound");
        tree.handle().request_focus(id, true);
        let mut services = FrameServices::new(layout, text);
        tree.frame(
            &mut services,
            Size::new(320.0, 200.0),
            1.0,
            epoch + Duration::from_secs(1),
        )
    }

    #[test]
    fn ime_follows_focus_between_fields_buttons_and_overlay_roots() {
        let mut text = ParleyTextSystem::without_system_fonts();
        let mut layout = TaffyLayoutEngine::new();
        let mut tree = UiTree::new();
        tree.set_editor_factory(text.editor_factory());
        let first = NodeRef::new();
        let second = NodeRef::new();
        let readonly = NodeRef::new();
        let button = NodeRef::new();
        let overlay = NodeRef::new();
        let root = div()
            .child(TextInput(
                TextInputProps::builder()
                    .node_ref(first.clone())
                    .test_id("first")
                    .build(),
            ))
            .child(
                div()
                    .role(rui_core::access::AccessRole::Button)
                    .attr("tabindex", "0")
                    .node_ref(button.clone()),
            )
            .child(TextInput(
                TextInputProps::builder()
                    .node_ref(second.clone())
                    .test_id("second")
                    .build(),
            ))
            .child(TextInput(
                TextInputProps::builder()
                    .readonly(true)
                    .node_ref(readonly.clone())
                    .test_id("readonly")
                    .build(),
            ))
            .child(
                Portal::new()
                    .dismiss_on_focus_outside(false)
                    .child(TextInput(
                        TextInputProps::builder()
                            .node_ref(overlay.clone())
                            .test_id("overlay")
                            .build(),
                    )),
            );
        tree.mount_view(root);
        let epoch = Instant::now();
        {
            let mut services = FrameServices::new(&mut layout, &mut text);
            let _ = tree.frame(&mut services, Size::new(320.0, 200.0), 1.0, epoch);
        }
        let first_id = first.id().expect("first bound").0;
        let second_id = second.id().expect("second bound").0;
        let overlay_id = overlay.id().expect("overlay bound").0;
        assert_ne!(first_id, second_id);
        assert_ne!(second_id, overlay_id);
        let window = WindowId(1);
        let mut platform = DeadlinePlatform::default();

        // None -> field: enables IME for the focused field's session.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &first, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Session(first_id),
                ImeCall::Area(output.ime_area),
                ImeCall::Allowed(true),
            ]
        );
        assert!(output.ime_area.is_some());
        platform.ime.clear();

        // Field -> field: the new session restarts IME at the new caret area.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &second, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Session(second_id),
                ImeCall::Area(output.ime_area),
                ImeCall::Allowed(true),
            ],
            "moving directly between two fields changes the IME session"
        );
        assert!(output.ime_area.is_some());
        platform.ime.clear();

        // Field -> button: IME is disabled before clearing session/area.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &button, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Allowed(false),
                ImeCall::Session(0),
                ImeCall::Area(None),
            ],
            "leaving a text field disables IME"
        );
        platform.ime.clear();

        // Button -> field: IME is enabled for the field's session.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &first, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Session(first_id),
                ImeCall::Area(output.ime_area),
                ImeCall::Allowed(true),
            ]
        );
        assert!(output.ime_area.is_some());
        platform.ime.clear();

        // Main field -> field inside the Portal overlay: IME restarts for it.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &overlay, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Session(overlay_id),
                ImeCall::Area(output.ime_area),
                ImeCall::Allowed(true),
            ],
            "focus into the overlay root changes the IME session"
        );
        assert!(output.ime_area.is_some());
        platform.ime.clear();

        // Overlay field -> main field: IME restarts back on the main root.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &second, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Session(second_id),
                ImeCall::Area(output.ime_area),
                ImeCall::Allowed(true),
            ],
            "leaving the overlay root for a main field restores its session"
        );
        assert!(output.ime_area.is_some());
        platform.ime.clear();

        // Editable field -> read-only field: disables IME without emitting an area.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &readonly, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Allowed(false),
                ImeCall::Session(0),
                ImeCall::Area(None),
            ],
            "read-only fields must disable IME before clearing area"
        );
        platform.ime.clear();

        // Read-only field -> overlay field -> button: enable then disable.
        let output = frame_focus(&mut tree, &mut layout, &mut text, &overlay, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Session(overlay_id),
                ImeCall::Area(output.ime_area),
                ImeCall::Allowed(true),
            ]
        );
        platform.ime.clear();

        let output = frame_focus(&mut tree, &mut layout, &mut text, &button, epoch);
        drive_ime(&tree, &mut platform, window, output.ime_area);
        assert_eq!(
            platform.ime,
            vec![
                ImeCall::Allowed(false),
                ImeCall::Session(0),
                ImeCall::Area(None),
            ]
        );
    }

    #[test]
    fn register_fonts_accepts_valid_data_and_reports_broken_data() {
        let font = include_bytes!("../../rui-text/tests/assets/static-outline.ttf").to_vec();
        let mut text = ParleyTextSystem::without_system_fonts();
        register_fonts(
            &mut text,
            vec![(String::from("RuiTestStatic"), font.clone())],
        )
        .expect("valid fixture font");

        let mut broken = ParleyTextSystem::without_system_fonts();
        let error = register_fonts(
            &mut broken,
            vec![(String::from("Broken Family"), vec![1, 2, 3, 4])],
        )
        .expect_err("broken font data must fail");
        match error {
            PlatformError::Other(message) => {
                assert!(message.contains("font 'Broken Family'"));
                assert!(message.contains("font load error"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn registered_font_family_reaches_text_through_classes_and_theme_tokens() {
        use rui_core::traits::{ParagraphStyle, TextSpan, TextStyle};
        use rui_style::{ComputedStyle, ResolveCx, Rgba, Theme, parse_class, resolve};

        let font = include_bytes!("../../rui-text/tests/assets/static-outline.ttf").to_vec();
        let mut text = ParleyTextSystem::without_system_fonts();
        let font_id = text
            .register_font("RuiTestStatic", font)
            .expect("valid fixture font");

        let class =
            parse_class("font-[RuiTestStatic]", &Theme::default()).expect("font class parses");
        let theme = Theme::from_toml("[font]\ndisplay = \"RuiTestStatic\"\n")
            .expect("theme with font token");
        let token = parse_class("font-display", &theme).expect("theme font token parses");

        for class in [class, token] {
            let style = resolve(&[&class], &ResolveCx::default(), &ComputedStyle::default());
            assert_eq!(style.font_family, "RuiTestStatic");
            let mut span_style = TextStyle::new(16.0, Rgba::BLACK);
            span_style.font_family = Some(style.font_family.to_owned());
            let layout = text
                .layout(
                    &[TextSpan::new("A", span_style)],
                    &ParagraphStyle::default(),
                    None,
                    1.0,
                )
                .expect("layout");
            assert_eq!(layout.glyph_runs()[0].font, font_id);
        }
    }

    #[test]
    fn headless_app_accepts_custom_fonts() {
        use rui_core::view::text;
        use rui_style::{Theme, parse_class};
        use rui_test::HeadlessApp;

        let font = include_bytes!("../../rui-text/tests/assets/static-outline.ttf").to_vec();
        let class =
            parse_class("font-[RuiTestStatic]", &Theme::default()).expect("font class parses");
        let root = div().class(class).child(text("A"));
        match HeadlessApp::new_with_fonts(
            Size::new(120.0, 60.0),
            1.0,
            root,
            [("RuiTestStatic", font)],
        ) {
            Ok(app) => {
                let root = app.tree().root().expect("root mounted");
                assert_eq!(
                    app.tree().node(root).unwrap().computed_style().font_family,
                    "RuiTestStatic"
                );
                let has_custom_font = app.scene().layers().iter().any(|layer| {
                    layer.items.iter().any(|item| match item {
                        rui_core::scene::SceneItem::GlyphRun(run) => run.font.0 >= 5,
                        _ => false,
                    })
                });
                assert!(has_custom_font, "text is shaped with the registered font");
            }
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("headless test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping custom font headless test: {error}");
            }
        }
    }

    #[test]
    fn font_family_with_two_faces_and_a_space_selects_bold() {
        use rui_core::traits::{
            GlyphRasterRequest, ParagraphStyle, TextSpan, TextStyle, TextSystem,
        };
        use rui_style::{ComputedStyle, ResolveCx, Rgba, Theme, parse_class, resolve};

        let upright = include_bytes!("../../rui-text/assets/InterVariable.ttf").to_vec();
        let italic = include_bytes!("../../rui-text/assets/InterVariable-Italic.ttf").to_vec();
        let mut text = ParleyTextSystem::without_system_fonts();
        register_fonts(
            &mut text,
            vec![
                (String::from("Display Face"), upright),
                (String::from("Display Face"), italic),
            ],
        )
        .expect("both faces register under one family");

        let run_for = |text: &mut ParleyTextSystem, classes: &str| {
            let class = parse_class(classes, &Theme::default()).expect("class parses");
            let style = resolve(&[&class], &ResolveCx::default(), &ComputedStyle::default());
            assert_eq!(style.font_family, "Display Face");
            let mut span_style = TextStyle::new(24.0, Rgba::BLACK);
            span_style.font_family = Some(style.font_family.to_owned());
            span_style.font_weight = style.font_weight;
            span_style.font_style = style.font_style;
            let layout = text
                .layout(
                    &[TextSpan::new("A", span_style)],
                    &ParagraphStyle::default(),
                    None,
                    1.0,
                )
                .expect("layout");
            let run = &layout.glyph_runs()[0];
            (run.font, run.glyphs.first().unwrap().glyph_id)
        };

        let regular = run_for(&mut text, "font-[Display_Face] font-normal");
        let bold = run_for(&mut text, "font-[Display_Face] font-bold");
        let italic_regular = run_for(&mut text, "font-[Display_Face] font-normal italic");
        let italic_bold = run_for(&mut text, "font-[Display_Face] font-bold italic");
        assert_ne!(regular.0, bold.0, "bold selects a different face instance");
        assert_ne!(regular.0, italic_regular.0, "italic face is registered");
        assert_ne!(italic_regular.0, italic_bold.0);
        assert_ne!(bold.0, italic_bold.0);

        let coverage = |text: &mut ParleyTextSystem, run: (rui_core::traits::FontId, u32)| {
            let bitmap = text
                .rasterize_glyph(&GlyphRasterRequest {
                    font: run.0,
                    size_px: 32.0,
                    glyph_id: run.1,
                    subpixel_x: 0.0,
                    synthetic_oblique: None,
                    variations: &[],
                })
                .expect("glyph rasterizes");
            bitmap
                .data
                .iter()
                .map(|&value| u64::from(value))
                .sum::<u64>()
        };
        let regular_coverage = coverage(&mut text, regular);
        let bold_coverage = coverage(&mut text, bold);
        assert!(
            bold_coverage > regular_coverage,
            "font-bold must render the heavier face: {bold_coverage} vs {regular_coverage}"
        );
    }

    #[test]
    fn builder_keeps_custom_fonts() {
        let app = App::window("Fonts", Size::new(320.0, 200.0)).with_font("Display", vec![1, 2, 3]);
        assert_eq!(app.fonts.len(), 1);
        assert_eq!(app.fonts[0].0, "Display");
        assert_eq!(app.fonts[0].1, vec![1, 2, 3]);
    }

    #[test]
    fn image_cache_limit_is_applied_to_built_and_rebuilt_renderers() {
        let app = App::window("Cache", Size::new(320.0, 200.0)).with_image_cache_limit(1234);
        assert_eq!(app.image_cache_limit, Some(1234));
        // The background-built renderer and every rebuild after device loss go
        // through the same factory.
        let mut build = renderer_factory(app.image_cache_limit);
        let Ok(first) = build() else {
            return;
        };
        assert_eq!(first.image_cache_limit(), 1234);
        let Ok(rebuilt) = build() else {
            return;
        };
        assert_eq!(
            rebuilt.image_cache_limit(),
            1234,
            "the limit survives a renderer rebuild"
        );
    }
}
