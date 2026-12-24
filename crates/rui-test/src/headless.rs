//! Windowless, GPU-backed application harness with a fixed size, scale, and clock.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rui_core::FrameServices;
// rui-test does not depend on rui-style directly; `__rt::style` is the
// re-export through which crates that only know rui-core reach style types.
use rui_core::__rt::style::Overflow;
use rui_core::access::AccessNode;
use rui_core::dialog::{DialogQueueGuard, DialogRequest, take_dialog_requests};
use rui_core::events::{
    InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton, MouseButtons, PointerEvent,
    PointerKind, PointerPhase, ScrollEvent, WindowEvent,
};
use rui_core::geom::{Point, Rect, Size};
use rui_core::reactive::run_ready_tasks;
use rui_core::scene::{Image, Scene};
use rui_core::traits::{PlatformError, Renderer, TextSystem};
use rui_core::tree::{NodeId, NodeKind, UiTree};
use rui_core::view::View;
use rui_layout::TaffyLayoutEngine;
use rui_render::{GpuContext, ImageLoadingMode, WgpuRenderer, image_to_png, png_to_image};
use rui_text::ParleyTextSystem;

use crate::command::{
    Command, CommandResult, Element, ModifierState, Query, Target, parse_key_name,
};

// lavapipe can crash in the Vulkan loader when independent headless renderers
// create devices and pipelines concurrently. Share one device per process and
// serialize renderer construction; tests and frame rendering still run in parallel.
static RENDERER_INIT: Mutex<()> = Mutex::new(());
static SHARED_GPU_CONTEXT: OnceLock<Result<GpuContext, String>> = OnceLock::new();

fn shared_gpu_context() -> Result<GpuContext, TestError> {
    SHARED_GPU_CONTEXT
        .get_or_init(|| GpuContext::new().map_err(|error| error.to_string()))
        .clone()
        .map_err(TestError::Render)
}

/// Failure while constructing or driving a [`HeadlessApp`].
///
/// # Example
///
/// ```rust
/// use rui_test::TestError;
///
/// let error = TestError::UnknownKey(String::from("nope"));
/// assert!(error.to_string().contains("nope"));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum TestError {
    /// The GPU renderer could not be initialized or failed to capture.
    Render(String),
    /// A size, scale, point, or command argument was invalid.
    InvalidArgument(String),
    /// No visible element matched the query.
    NotFound(Query),
    /// A query target resolved to an element whose center cannot receive
    /// pointer input: it lies outside the window or is clipped away by an
    /// ancestor scroll container.
    UnreachableTarget {
        /// The query that resolved to the unreachable element.
        query: Query,
        /// The element's center in window logical pixels.
        center: Point,
        /// Why the center cannot receive pointer input.
        reason: &'static str,
    },
    /// More than one visible element matched where exactly one was required.
    Ambiguous {
        /// The query that matched several elements.
        query: Query,
        /// Number of matching elements.
        matches: usize,
    },
    /// Waiting for a query exceeded the virtual timeout.
    Timeout {
        /// The query that never matched exactly one element.
        query: Query,
        /// Timeout in virtual milliseconds.
        timeout_ms: u64,
    },
    /// A key name could not be translated into a logical key.
    UnknownKey(String),
    /// Reading or writing a file failed.
    Io {
        /// Path involved in the operation.
        path: PathBuf,
        /// Operating-system error message.
        message: String,
    },
    /// Encoding or decoding PNG data failed.
    Png(String),
    /// A command returned a result variant the typed API did not expect.
    Protocol(String),
}

impl fmt::Display for TestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Render(message) => write!(f, "headless render error: {message}"),
            Self::InvalidArgument(message) => write!(f, "invalid argument: {message}"),
            Self::NotFound(query) => write!(f, "no element matches {query}"),
            Self::UnreachableTarget {
                query,
                center,
                reason,
            } => write!(
                f,
                "{query} resolved to a center at ({}, {}) that is {reason}; scroll the element into view or enlarge the window",
                center.x, center.y
            ),
            Self::Ambiguous { query, matches } => {
                write!(f, "{matches} elements match {query}; narrow the query")
            }
            Self::Timeout { query, timeout_ms } => {
                write!(f, "timed out after {timeout_ms} ms waiting for {query}")
            }
            Self::UnknownKey(key) => write!(f, "unknown key name {key:?}"),
            Self::Io { path, message } => write!(f, "I/O error at {}: {message}", path.display()),
            Self::Png(message) => write!(f, "PNG error: {message}"),
            Self::Protocol(message) => write!(f, "unexpected command result: {message}"),
        }
    }
}

impl std::error::Error for TestError {}

/// Headless application with fixed logical size, scale factor, virtual clock,
/// and the bundled fonts of `rui-text`.
///
/// The harness drives a real [`UiTree`] through [`TaffyLayoutEngine`],
/// [`ParleyTextSystem`] without system fonts, and [`WgpuRenderer`] capture.
/// Frames are only rendered when the tree reports pending work, which makes idle
/// behavior measurable and deterministic.
///
/// # Example
///
/// ```no_run
/// use rui_core::geom::Size;
/// use rui_core::view::{div, text};
/// use rui_test::HeadlessApp;
///
/// let mut app = HeadlessApp::new(Size::new(320.0, 200.0), 1.0, div().child(text("Hello")))
///     .expect("a wgpu adapter is available");
/// let image = app.screenshot().expect("screenshot");
/// assert_eq!(image.width, 320);
/// ```
pub struct HeadlessApp {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    renderer: WgpuRenderer,
    size: Size,
    scale: f32,
    origin: Instant,
    elapsed: Duration,
    access: BTreeMap<NodeId, AccessNode>,
    scene: Scene,
    frames: u64,
    next_wakeup: Option<Instant>,
    ime_area: Option<Rect>,
    initialized: bool,
    dialogs: VecDeque<DialogRequest>,
    _dialog_guard: DialogQueueGuard,
    buttons: MouseButtons,
}

impl HeadlessApp {
    /// Creates a headless app and renders its initial frame.
    ///
    /// The text backend registers only the bundled fonts so shaping and
    /// rasterization stay deterministic across machines. The renderer returns an
    /// error when no wgpu adapter is available.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(400.0, 300.0), 2.0, div()).unwrap();
    /// assert_eq!(app.size(), Size::new(400.0, 300.0));
    /// assert_eq!(app.scale(), 2.0);
    /// ```
    pub fn new(size: Size, scale: f32, root: impl View) -> Result<Self, TestError> {
        Self::new_with_dark_mode(size, scale, root, false)
    }

    /// Creates a headless app with additional font families registered on the
    /// bundled-font text system.
    ///
    /// Each family name is the value used by `font-[Family]` classes and theme
    /// `font` tokens. Invalid font data returns [`TestError::InvalidArgument`]
    /// before initialization proceeds.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let font = std::fs::read("Display.ttf").unwrap_or_default();
    /// let app = HeadlessApp::new_with_fonts(
    ///     Size::new(400.0, 300.0),
    ///     1.0,
    ///     div(),
    ///     [("Display", font)],
    /// )
    /// .unwrap();
    /// assert_eq!(app.size(), Size::new(400.0, 300.0));
    /// ```
    pub fn new_with_fonts<N, D, I>(
        size: Size,
        scale: f32,
        root: impl View,
        fonts: I,
    ) -> Result<Self, TestError>
    where
        N: Into<String>,
        D: Into<Vec<u8>>,
        I: IntoIterator<Item = (N, D)>,
    {
        let fonts = fonts
            .into_iter()
            .map(|(name, data)| (name.into(), data.into()))
            .collect();
        Self::new_inner(size, scale, root, false, fonts)
    }

    /// Creates a headless app with the theme selected before the first frame.
    ///
    /// Unlike calling [`HeadlessApp::set_dark_mode`] after construction, this
    /// applies `dark` before the initial frame is resolved, so elements with
    /// `transition-colors` do not start a transition from the light colors.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new_with_dark_mode(Size::new(400.0, 300.0), 2.0, div(), true)
    ///     .unwrap();
    /// assert_eq!(app.size(), Size::new(400.0, 300.0));
    /// ```
    pub fn new_with_dark_mode(
        size: Size,
        scale: f32,
        root: impl View,
        dark: bool,
    ) -> Result<Self, TestError> {
        Self::new_inner(size, scale, root, dark, Vec::new())
    }

    fn new_inner(
        size: Size,
        scale: f32,
        root: impl View,
        dark: bool,
        fonts: Vec<(String, Vec<u8>)>,
    ) -> Result<Self, TestError> {
        if !size.width.is_finite()
            || !size.height.is_finite()
            || size.width <= 0.0
            || size.height <= 0.0
        {
            return Err(TestError::InvalidArgument(format!(
                "headless size must be positive and finite, got {}x{}",
                size.width, size.height
            )));
        }
        if !scale.is_finite() || scale <= 0.0 {
            return Err(TestError::InvalidArgument(format!(
                "scale must be positive and finite, got {scale}"
            )));
        }
        let mut text = ParleyTextSystem::without_system_fonts();
        for (family, data) in fonts {
            text.register_font(&family, data)
                .map_err(|error| TestError::InvalidArgument(format!("font '{family}': {error}")))?;
        }
        let renderer = {
            let _guard = RENDERER_INIT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let context = shared_gpu_context()?;
            let mut renderer = WgpuRenderer::with_context(context);
            renderer.set_image_loading_mode(ImageLoadingMode::Sync);
            renderer
        };
        // Activate the dialog queue before mounting so view constructors and
        // event handlers can queue file dialog requests; the guard fails
        // requests that are still queued when the app is dropped.
        let dialog_guard = DialogQueueGuard::new();
        let mut tree = UiTree::new();
        tree.set_editor_factory(text.editor_factory());
        tree.set_image_sizer(rui_render::image_size::image_sizer());
        let _root = tree.mount_view(root);
        let mut app = Self {
            tree,
            layout: TaffyLayoutEngine::new(),
            text,
            renderer,
            size,
            scale,
            origin: Instant::now(),
            elapsed: Duration::ZERO,
            access: BTreeMap::new(),
            scene: Scene::new(),
            frames: 0,
            next_wakeup: None,
            ime_area: None,
            initialized: false,
            dialogs: VecDeque::new(),
            _dialog_guard: dialog_guard,
            buttons: MouseButtons::default(),
        };
        if dark {
            let now = app.now();
            app.tree
                .handle_event_at(InputEvent::Window(WindowEvent::ThemeChanged(true)), now);
        }
        app.pump();
        Ok(app)
    }

    /// Returns the fixed window size in logical pixels.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(200.0, 100.0), 1.0, div()).unwrap();
    /// assert_eq!(app.size().width, 200.0);
    /// ```
    pub fn size(&self) -> Size {
        self.size
    }

    /// Returns the device scale factor used for layout and capture.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.5, div()).unwrap();
    /// assert_eq!(app.scale(), 1.5);
    /// ```
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Returns the current virtual time.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// let _now = app.now();
    /// ```
    pub fn now(&self) -> Instant {
        self.origin + self.elapsed
    }

    /// Returns the number of frames rendered since creation.
    ///
    /// A frame is counted whenever the tree reported pending work and was
    /// advanced. Idle calls to `advance_time` do not increment this counter.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert_eq!(app.frames(), 1);
    /// ```
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Returns the next wakeup instant reported by the last frame, if any.
    /// A focused text input with a visible caret reports its next blink
    /// toggle; an unfocused tree reports `None`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert_eq!(app.next_wakeup(), None);
    /// ```
    pub fn next_wakeup(&self) -> Option<Instant> {
        self.next_wakeup
    }

    /// Returns the IME candidate area reported by the last frame, if a text
    /// input is focused. The area follows the caret of the focused editor.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert_eq!(app.ime_area(), None);
    /// ```
    pub fn ime_area(&self) -> Option<Rect> {
        self.ime_area
    }

    /// Returns whether the tree has pending work that would request a frame.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert!(!app.needs_frame());
    /// ```
    pub fn needs_frame(&self) -> bool {
        self.tree.needs_frame()
    }

    /// Returns whether no animations are currently running in the tree.
    ///
    /// Use this to assert "animation done" in tests, or combine it with
    /// [`HeadlessApp::advance_time`] to step the virtual clock until transitions
    /// and keyframe animations finish.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert!(app.animations_idle());
    /// ```
    pub fn animations_idle(&self) -> bool {
        self.tree.animations_idle()
    }

    /// Advances the virtual clock until no animations are running or `timeout`
    /// elapses. Returns the number of frames rendered while waiting.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::time::Duration;
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// app.wait_for_animations(Duration::from_secs(1)).unwrap();
    /// assert!(app.animations_idle());
    /// ```
    pub fn wait_for_animations(&mut self, timeout: Duration) -> Result<u32, TestError> {
        let deadline = self.elapsed + timeout;
        let before = self.frames;
        self.pump();
        while !self.tree.animations_idle() {
            if self.elapsed >= deadline {
                return Err(TestError::Timeout {
                    query: Query::by_test_id("animations-idle"),
                    timeout_ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
                });
            }
            let step = (deadline - self.elapsed).min(Duration::from_millis(16));
            self.elapsed += step;
            let now = self.now();
            if self.next_wakeup.is_some_and(|w| w <= now) {
                self.tree.handle().request_frame();
            }
            run_ready_tasks();
            if self.tree.needs_frame() || self.next_wakeup.is_some_and(|w| w <= now) {
                self.pump();
            }
        }
        Ok((self.frames - before) as u32)
    }

    /// Returns the underlying UI tree for inspecting computed styles or bounds.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert!(app.tree().root().is_some());
    /// ```
    pub fn tree(&self) -> &UiTree {
        &self.tree
    }

    /// Returns the accessibility nodes of the last rendered frame, keyed by
    /// tree node id.
    ///
    /// Inspect tooling walks [`HeadlessApp::tree`] alongside this map: every
    /// visible node has an entry, hidden nodes are absent, and the map holds
    /// the same roles, names, bounds, and states that [`HeadlessApp::query`]
    /// matches against. Synthetic text-run ids of focused editors are keyed
    /// alongside their field and do not correspond to tree nodes.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div().test_id("root")).unwrap();
    /// let root = app.tree().root().expect("root mounted");
    /// assert!(app.access_map().contains_key(&root));
    /// ```
    pub fn access_map(&self) -> &BTreeMap<NodeId, AccessNode> {
        &self.access
    }

    /// Returns the renderer, for registering external surface textures.
    ///
    /// Textures registered via `WgpuRenderer::register_surface` are displayed
    /// by viewport elements on the next frame; request one through
    /// [`UiTree::handle`](rui_core::tree::UiTree::handle) if nothing else
    /// pending.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// let _renderer = app.renderer();
    /// ```
    pub fn renderer(&mut self) -> &mut WgpuRenderer {
        &mut self.renderer
    }

    /// Returns the scene of the last rendered frame, for inspecting painted
    /// glyph positions.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert!(!app.scene().layers().is_empty());
    /// ```
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Returns the wrapped UI tree mutably for dispatching raw input events
    /// that no [`Command`] covers, such as touch pointers or pointer cancel.
    ///
    /// Call [`HeadlessApp::advance_time`] with a zero duration afterwards to
    /// pump a frame when the dispatch requested one.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::events::{InputEvent, PointerEvent, PointerPhase};
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// let event = InputEvent::Pointer(PointerEvent::new(PointerPhase::Move, Point::new(5.0, 5.0)));
    /// app.tree_mut().handle_event(event);
    /// ```
    pub fn tree_mut(&mut self) -> &mut UiTree {
        &mut self.tree
    }

    /// Takes the next pending file dialog request, if any.
    ///
    /// Requests queued through [`rui_core::dialog::open_file_dialog`] or
    /// [`rui_core::dialog::save_file_dialog`] are collected whenever the app
    /// pumps. Taking a request removes it from the pending list: invoke its
    /// callback yourself, or leave requests pending and answer them with
    /// [`respond_open_dialog`](Self::respond_open_dialog) and
    /// [`respond_save_dialog`](Self::respond_save_dialog).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// assert!(app.take_dialog_request().is_none());
    /// ```
    pub fn take_dialog_request(&mut self) -> Option<DialogRequest> {
        self.collect_dialog_requests();
        self.dialogs.pop_front()
    }

    /// Answers the next pending open dialog request with `result`.
    ///
    /// Returns [`TestError::Protocol`] when no request is pending or when the
    /// next pending request is a save dialog (kind mismatch); a mismatched
    /// request stays pending.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// // No dialog was requested, so answering is a protocol error:
    /// assert!(app.respond_open_dialog(Ok(None)).is_err());
    /// ```
    pub fn respond_open_dialog(
        &mut self,
        result: Result<Option<Vec<PathBuf>>, PlatformError>,
    ) -> Result<(), TestError> {
        self.collect_dialog_requests();
        match self.dialogs.pop_front() {
            Some(DialogRequest::Open(_, callback)) => {
                callback(result);
                Ok(())
            }
            Some(request @ DialogRequest::Save(..)) => {
                self.dialogs.push_front(request);
                Err(TestError::Protocol(String::from(
                    "expected an open dialog request, but the next pending request is a save dialog",
                )))
            }
            None => Err(TestError::Protocol(String::from(
                "no pending open dialog request to answer",
            ))),
        }
    }

    /// Answers the next pending save dialog request with `result`.
    ///
    /// Returns [`TestError::Protocol`] when no request is pending or when the
    /// next pending request is an open dialog (kind mismatch); a mismatched
    /// request stays pending.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// // No dialog was requested, so answering is a protocol error:
    /// assert!(app.respond_save_dialog(Ok(None)).is_err());
    /// ```
    pub fn respond_save_dialog(
        &mut self,
        result: Result<Option<PathBuf>, PlatformError>,
    ) -> Result<(), TestError> {
        self.collect_dialog_requests();
        match self.dialogs.pop_front() {
            Some(DialogRequest::Save(_, callback)) => {
                callback(result);
                Ok(())
            }
            Some(request @ DialogRequest::Open(..)) => {
                self.dialogs.push_front(request);
                Err(TestError::Protocol(String::from(
                    "expected a save dialog request, but the next pending request is an open dialog",
                )))
            }
            None => Err(TestError::Protocol(String::from(
                "no pending save dialog request to answer",
            ))),
        }
    }

    /// Executes one serializable command and returns its serializable result.
    ///
    /// Typed methods such as [`HeadlessApp::click`] are thin wrappers around
    /// this method, so the inspect server can execute exactly the same commands.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::{Command, CommandResult, HeadlessApp, Query};
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// let result = app.execute(Command::Query { query: Query::new() }).unwrap();
    /// assert!(matches!(result, CommandResult::Query { .. }));
    /// ```
    pub fn execute(&mut self, command: Command) -> Result<CommandResult, TestError> {
        match command {
            Command::Query { query } => {
                self.pump();
                let elements = self.matching(&query);
                Ok(CommandResult::Query { elements })
            }
            Command::Click { target } => {
                let point = self.resolve_target(&target)?;
                self.dispatch_pointer(PointerPhase::Move, point);
                self.dispatch_pointer(PointerPhase::Down, point);
                self.dispatch_pointer(PointerPhase::Up, point);
                self.pump();
                Ok(CommandResult::Done)
            }
            Command::TypeText { text } => {
                for ch in text.chars() {
                    let character = ch.to_string();
                    self.dispatch_character(&character, Modifiers::NONE);
                }
                self.pump();
                Ok(CommandResult::Done)
            }
            Command::Key { key, modifiers } => {
                let (logical, text) = parse_key_name(&key).map_err(TestError::UnknownKey)?;
                let modifiers: Modifiers = modifiers.into();
                self.dispatch_key(logical.clone(), text, modifiers, KeyState::Pressed);
                self.dispatch_key(logical, None, modifiers, KeyState::Released);
                self.pump();
                Ok(CommandResult::Done)
            }
            Command::Scroll { target, dx, dy } => {
                let point = self.resolve_target(&target)?;
                if !dx.is_finite() || !dy.is_finite() {
                    return Err(TestError::InvalidArgument(format!(
                        "scroll delta must be finite, got ({dx}, {dy})"
                    )));
                }
                let event = ScrollEvent::new(point, Point::new(dx, dy));
                self.tree
                    .handle_event_at(InputEvent::Scroll(event), self.now());
                self.pump();
                Ok(CommandResult::Done)
            }
            Command::Drag { from, to, steps } => {
                let start = self.resolve_target(&from)?;
                let end = self.resolve_target(&to)?;
                self.dispatch_pointer(PointerPhase::Move, start);
                self.dispatch_pointer(PointerPhase::Down, start);
                let steps = steps.max(1);
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let point = Point::new(
                        start.x + (end.x - start.x) * t,
                        start.y + (end.y - start.y) * t,
                    );
                    self.dispatch_pointer(PointerPhase::Move, point);
                }
                self.dispatch_pointer(PointerPhase::Up, end);
                self.pump();
                Ok(CommandResult::Done)
            }
            Command::Hover { target } => {
                let point = self.resolve_target(&target)?;
                self.dispatch_pointer(PointerPhase::Move, point);
                self.pump();
                Ok(CommandResult::Done)
            }
            Command::Screenshot => {
                self.pump();
                let image = Renderer::capture(
                    &mut self.renderer,
                    &self.scene,
                    self.size,
                    self.scale,
                    &mut self.text,
                )
                .map_err(|error| TestError::Render(error.to_string()))?;
                let png =
                    image_to_png(&image).map_err(|error| TestError::Png(error.to_string()))?;
                Ok(CommandResult::Screenshot {
                    width: image.width,
                    height: image.height,
                    png,
                })
            }
            Command::WaitFor { query, timeout_ms } => {
                let start = self.elapsed;
                let deadline = start + Duration::from_millis(timeout_ms);
                loop {
                    self.pump();
                    let mut matches = self.matching(&query);
                    match matches.len() {
                        1 => {
                            let element = matches.remove(0);
                            return Ok(CommandResult::Waited {
                                element,
                                elapsed_ms: (self.elapsed - start).as_millis() as u64,
                            });
                        }
                        0 => {}
                        matches => {
                            return Err(TestError::Ambiguous { query, matches });
                        }
                    }
                    if self.elapsed >= deadline {
                        return Err(TestError::Timeout { query, timeout_ms });
                    }
                    let step = (deadline - self.elapsed).min(Duration::from_millis(16));
                    self.elapsed += step;
                    // An idle tree renders nothing on its own, so a due timer
                    // or caret blink has to request its frame here.
                    let now = self.now();
                    if self.next_wakeup.is_some_and(|wakeup| wakeup <= now) {
                        self.tree.handle().request_frame();
                    }
                }
            }
            Command::AdvanceTime { ms } => {
                let before = self.frames;
                self.elapsed += Duration::from_millis(ms);
                let now = self.now();
                // A due wakeup (for example a caret blink toggle) must mark the
                // tree dirty, otherwise the pump below would skip the frame.
                if self.next_wakeup.is_some_and(|wakeup| wakeup <= now) {
                    self.tree.handle().request_frame();
                }
                run_ready_tasks();
                if self.tree.needs_frame() || self.next_wakeup.is_some_and(|wakeup| wakeup <= now) {
                    self.pump();
                }
                Ok(CommandResult::TimeAdvanced {
                    elapsed_ms: self.elapsed.as_millis() as u64,
                    frames: (self.frames - before) as u32,
                })
            }
            Command::SetDarkMode { dark } => {
                self.tree.handle_event_at(
                    InputEvent::Window(WindowEvent::ThemeChanged(dark)),
                    self.now(),
                );
                self.pump();
                Ok(CommandResult::Done)
            }
        }
    }

    /// Returns every visible element matching `query` in document order.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::{div, text};
    /// use rui_test::{HeadlessApp, Query};
    ///
    /// let mut app = HeadlessApp::new(Size::new(200.0, 100.0), 1.0, div().child(text("Hi")))
    ///     .unwrap();
    /// let texts = app.query(&Query::by_text("Hi")).unwrap();
    /// assert_eq!(texts.len(), 1);
    /// ```
    pub fn query(&mut self, query: &Query) -> Result<Vec<Element>, TestError> {
        match self.execute(Command::Query {
            query: query.clone(),
        })? {
            CommandResult::Query { elements } => Ok(elements),
            CommandResult::Done
            | CommandResult::Screenshot { .. }
            | CommandResult::Waited { .. }
            | CommandResult::TimeAdvanced { .. } => Err(TestError::Protocol(String::from(
                "Query command returned a non-query result",
            ))),
        }
    }

    /// Returns the single element matching `query`, failing when zero or
    /// several elements match.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::{HeadlessApp, Query};
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div().test_id("root"))
    ///     .unwrap();
    /// let root = app.query_one(&Query::by_test_id("root")).unwrap();
    /// assert_eq!(root.test_id.as_deref(), Some("root"));
    /// ```
    pub fn query_one(&mut self, query: &Query) -> Result<Element, TestError> {
        let elements = self.query(query)?;
        match elements.len() {
            1 => Ok(elements.into_iter().next().expect("length checked")),
            0 => Err(TestError::NotFound(query.clone())),
            matches => Err(TestError::Ambiguous {
                query: query.clone(),
                matches,
            }),
        }
    }

    /// Clicks the center of a target with a pointer press and release.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// app.click(Point::new(20.0, 20.0)).unwrap();
    /// ```
    pub fn click(&mut self, target: impl Into<Target>) -> Result<(), TestError> {
        self.expect_done(Command::Click {
            target: target.into(),
        })
    }

    /// Moves the pointer over a target without pressing, triggering hover
    /// state and rendering the resulting frame.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::{HeadlessApp, Query};
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div().test_id("box")).unwrap();
    /// app.hover(Query::by_test_id("box")).unwrap();
    /// ```
    pub fn hover(&mut self, target: impl Into<Target>) -> Result<(), TestError> {
        self.expect_done(Command::Hover {
            target: target.into(),
        })
    }

    /// Types `text` into the currently focused element character by character.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// app.type_text("hello").unwrap();
    /// ```
    pub fn type_text(&mut self, text: impl Into<String>) -> Result<(), TestError> {
        self.expect_done(Command::TypeText { text: text.into() })
    }

    /// Presses and releases one key without modifiers.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// app.key("Tab").unwrap();
    /// ```
    pub fn key(&mut self, key: &str) -> Result<(), TestError> {
        self.key_with(key, Modifiers::NONE)
    }

    /// Presses and releases one key with the given modifiers.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::events::Modifiers;
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// app.key_with("Tab", Modifiers::new(true, false, false, false)).unwrap();
    /// ```
    pub fn key_with(&mut self, key: &str, modifiers: Modifiers) -> Result<(), TestError> {
        self.expect_done(Command::Key {
            key: key.to_string(),
            modifiers: ModifierState::from(modifiers),
        })
    }

    /// Dispatches a scroll gesture at the center of `target`.
    ///
    /// `dx`/`dy` follow the `ScrollEvent.delta` convention: positive `dy`
    /// scrolls toward the end of the content (down), negative `dy` toward the
    /// start (up).
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(200.0, 200.0), 1.0, div()).unwrap();
    /// app.scroll(Point::new(100.0, 100.0), 0.0, -40.0).unwrap();
    /// ```
    pub fn scroll(&mut self, target: impl Into<Target>, dx: f32, dy: f32) -> Result<(), TestError> {
        self.expect_done(Command::Scroll {
            target: target.into(),
            dx,
            dy,
        })
    }

    /// Presses at `from`, moves to `to` in four steps, and releases.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(200.0, 200.0), 1.0, div()).unwrap();
    /// app.drag(Point::new(10.0, 10.0), Point::new(60.0, 10.0)).unwrap();
    /// ```
    pub fn drag(
        &mut self,
        from: impl Into<Target>,
        to: impl Into<Target>,
    ) -> Result<(), TestError> {
        self.drag_steps(from, to, 4)
    }

    /// Presses at `from`, moves to `to` in `steps` moves, and releases.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(200.0, 200.0), 1.0, div()).unwrap();
    /// app.drag_steps(Point::new(10.0, 10.0), Point::new(60.0, 10.0), 8).unwrap();
    /// ```
    pub fn drag_steps(
        &mut self,
        from: impl Into<Target>,
        to: impl Into<Target>,
        steps: u32,
    ) -> Result<(), TestError> {
        self.expect_done(Command::Drag {
            from: from.into(),
            to: to.into(),
            steps,
        })
    }

    /// Dispatches a raw pointer event with the given phase, position, button,
    /// and device kind, then pumps pending frames.
    ///
    /// Use this to simulate input the typed commands do not cover, such as
    /// secondary-button clicks or pointer cancellation.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::events::{MouseButton, PointerPhase};
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 80.0), 1.0, div()).unwrap();
    /// app.pointer_event(
    ///     PointerPhase::Down,
    ///     Point::new(10.0, 10.0),
    ///     Some(MouseButton::Right),
    ///     Default::default(),
    /// )
    /// .unwrap();
    /// ```
    pub fn pointer_event(
        &mut self,
        phase: PointerPhase,
        point: Point,
        button: Option<MouseButton>,
        kind: PointerKind,
    ) -> Result<(), TestError> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Err(TestError::InvalidArgument(format!(
                "point must be finite, got ({}, {})",
                point.x, point.y
            )));
        }
        if kind == PointerKind::Mouse {
            match phase {
                PointerPhase::Down => {
                    if let Some(button) = button {
                        set_mouse_button(&mut self.buttons, button, true);
                    }
                }
                PointerPhase::Up | PointerPhase::Cancel => {
                    if let Some(button) = button {
                        set_mouse_button(&mut self.buttons, button, false);
                    } else {
                        self.buttons = MouseButtons::default();
                    }
                }
                PointerPhase::Move | PointerPhase::Enter | PointerPhase::Leave => {}
            }
        }
        let mut event = PointerEvent::new(phase, point);
        event.button = button;
        event.buttons = self.buttons;
        event.kind = kind;
        self.tree
            .handle_event_at(InputEvent::Pointer(event), self.now());
        self.pump();
        Ok(())
    }

    /// Captures the current frame as an RGBA8 image.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 80.0), 1.0, div()).unwrap();
    /// let image = app.screenshot().unwrap();
    /// assert_eq!((image.width, image.height), (100, 80));
    /// ```
    pub fn screenshot(&mut self) -> Result<Image, TestError> {
        match self.execute(Command::Screenshot)? {
            CommandResult::Screenshot { png, .. } => {
                png_to_image(&png).map_err(|error| TestError::Png(error.to_string()))
            }
            CommandResult::Done
            | CommandResult::Query { .. }
            | CommandResult::Waited { .. }
            | CommandResult::TimeAdvanced { .. } => Err(TestError::Protocol(String::from(
                "Screenshot command returned a non-screenshot result",
            ))),
        }
    }

    /// Pumps frames and advances virtual time until `query` matches exactly one
    /// element or `timeout` elapses.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::time::Duration;
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::{HeadlessApp, Query};
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div().test_id("root"))
    ///     .unwrap();
    /// let root = app.wait_for(&Query::by_test_id("root"), Duration::from_millis(100)).unwrap();
    /// assert_eq!(root.test_id.as_deref(), Some("root"));
    /// ```
    pub fn wait_for(&mut self, query: &Query, timeout: Duration) -> Result<Element, TestError> {
        let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        match self.execute(Command::WaitFor {
            query: query.clone(),
            timeout_ms,
        })? {
            CommandResult::Waited { element, .. } => Ok(element),
            CommandResult::Done
            | CommandResult::Query { .. }
            | CommandResult::Screenshot { .. }
            | CommandResult::TimeAdvanced { .. } => Err(TestError::Protocol(String::from(
                "WaitFor command returned a non-wait result",
            ))),
        }
    }

    /// Advances the virtual clock without performing any extra work when the
    /// tree is idle. Returns the number of frames rendered while advancing.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::time::Duration;
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// let frames = app.advance_time(Duration::from_secs(1)).unwrap();
    /// assert_eq!(frames, 0);
    /// ```
    pub fn advance_time(&mut self, duration: Duration) -> Result<u32, TestError> {
        let ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        match self.execute(Command::AdvanceTime { ms })? {
            CommandResult::TimeAdvanced { frames, .. } => Ok(frames),
            CommandResult::Done
            | CommandResult::Query { .. }
            | CommandResult::Screenshot { .. }
            | CommandResult::Waited { .. } => Err(TestError::Protocol(String::from(
                "AdvanceTime command returned a non-time result",
            ))),
        }
    }

    /// Switches the tree between light and dark mode and renders the resulting
    /// frame.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// app.set_dark_mode(true).unwrap();
    /// ```
    pub fn set_dark_mode(&mut self, dark: bool) -> Result<(), TestError> {
        self.expect_done(Command::SetDarkMode { dark })
    }

    /// Dispatches one raw input event through the tree and pumps pending frames.
    ///
    /// Unlike the typed helpers this accepts any [`InputEvent`], including IME
    /// preedit and commit sequences, pointer events with buttons or modifiers,
    /// and key events flagged as composing. Returns whether the tree handled
    /// the event.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::events::{ImeEvent, InputEvent};
    /// use rui_core::geom::Size;
    /// use rui_core::view::div;
    /// use rui_test::HeadlessApp;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div()).unwrap();
    /// let handled = app
    ///     .input(InputEvent::Ime(ImeEvent::Commit(String::from("日本"))))
    ///     .unwrap();
    /// ```
    pub fn input(&mut self, event: InputEvent) -> Result<bool, TestError> {
        let handled = self.tree.handle_event_at(event, self.now());
        self.pump();
        Ok(handled)
    }

    fn expect_done(&mut self, command: Command) -> Result<(), TestError> {
        match self.execute(command)? {
            CommandResult::Done => Ok(()),
            CommandResult::Query { .. }
            | CommandResult::Screenshot { .. }
            | CommandResult::Waited { .. }
            | CommandResult::TimeAdvanced { .. } => Err(TestError::Protocol(String::from(
                "command returned a payload instead of Done",
            ))),
        }
    }

    fn pump(&mut self) {
        run_ready_tasks();
        self.collect_dialog_requests();
        if self.initialized && !self.tree.needs_frame() {
            return;
        }
        let mut attempts = 0;
        loop {
            if self.initialized && !self.tree.needs_frame() {
                break;
            }
            if attempts >= 4 {
                break;
            }
            let now = self.now();
            let size = self.size;
            let scale = self.scale;
            let mut services = FrameServices::new(&mut self.layout, &mut self.text);
            let output = self.tree.frame(&mut services, size, scale, now);
            for node in &output.a11y.nodes {
                self.access.insert(node.id, node.clone());
            }
            for (id, bounds) in &output.a11y.moved {
                if let Some(node) = self.access.get_mut(id) {
                    node.bounds = *bounds;
                }
            }
            for id in &output.a11y.removed {
                self.access.remove(id);
            }
            self.scene = output.scene;
            self.next_wakeup = match (output.next_wakeup, self.renderer.next_image_wakeup()) {
                (Some(left), Some(right)) => Some(left.min(right)),
                (left, right) => left.or(right),
            };
            self.ime_area = output.ime_area;
            self.frames += 1;
            self.initialized = true;
            attempts += 1;
            let changed = self.renderer.preload_scene_images(&self.scene, self.now());
            let layout_changes = self.renderer.take_image_layout_changes();
            if !layout_changes.is_empty() {
                self.tree.invalidate_images(&layout_changes);
            }
            self.next_wakeup = match (self.next_wakeup, self.renderer.next_image_wakeup()) {
                (Some(left), Some(right)) => Some(left.min(right)),
                (left, right) => left.or(right),
            };
            if !changed && layout_changes.is_empty() {
                break;
            }
        }
    }

    /// Moves requests from the thread-local core queue into the parked list.
    fn collect_dialog_requests(&mut self) {
        self.dialogs.extend(take_dialog_requests());
    }

    fn matching(&self, query: &Query) -> Vec<Element> {
        self.collect_visible()
            .into_iter()
            .filter(|element| query.matches(element))
            .collect()
    }

    fn collect_visible(&self) -> Vec<Element> {
        let mut out = Vec::new();
        for root in self.tree.roots() {
            self.visit(*root, &mut out);
        }
        // Overlay layers (dialogs, menus, tooltips, toasts) live under their
        // own root; queries and click targets must see them like any other
        // content. Hidden layers are absent from the access map already.
        if let Some(overlay) = self.tree.overlay_root() {
            self.visit(overlay, &mut out);
        }
        out
    }

    fn visit(&self, id: NodeId, out: &mut Vec<Element>) {
        if let Some(access) = self.access.get(&id) {
            let text = self.tree.node(id).and_then(|node| match node.kind() {
                NodeKind::Text { content } => Some(content.get()),
                _ => None,
            });
            out.push(Element {
                id: access.id.0,
                role: access.role,
                name: access.label.clone(),
                text,
                value: access.value.clone(),
                text_selection: access
                    .editor_selection
                    .map(|selection| (selection.anchor, selection.focus)),
                test_id: access.test_id.clone(),
                // Read the painted bounds live so queries are exact even
                // mid-animation, when the cached accessibility bounds lag.
                bounds: self.tree.visual_bounds(id).unwrap_or(access.bounds),
                focused: access.focused,
                disabled: access.disabled,
            });
        }
        if let Some(node) = self.tree.node(id) {
            for child in node.children() {
                self.visit(*child, out);
            }
        }
    }

    fn resolve_target(&mut self, target: &Target) -> Result<Point, TestError> {
        match target {
            Target::Query(query) => {
                let element = self.query_one(query)?;
                let center = element.center();
                self.ensure_reachable(query, &element)?;
                Ok(center)
            }
            Target::Point(point) => {
                if !point.x.is_finite() || !point.y.is_finite() {
                    return Err(TestError::InvalidArgument(format!(
                        "point must be finite, got ({}, {})",
                        point.x, point.y
                    )));
                }
                Ok(*point)
            }
        }
    }

    /// Fails when the center of a query-resolved element cannot receive
    /// pointer input: it lies outside the window viewport or is clipped away
    /// by an ancestor scroll container. Hit testing applies the same clips, so
    /// a click at such a point would never reach the element. Explicit point
    /// targets skip this check.
    fn ensure_reachable(&self, query: &Query, element: &Element) -> Result<(), TestError> {
        let center = element.center();
        let size = self.size;
        if center.x < 0.0 || center.y < 0.0 || center.x >= size.width || center.y >= size.height {
            return Err(TestError::UnreachableTarget {
                query: query.clone(),
                center,
                reason: "outside the window",
            });
        }
        let mut ancestor = self
            .tree
            .node(element.node_id())
            .and_then(|node| node.parent());
        while let Some(id) = ancestor {
            let Some(node) = self.tree.node(id) else {
                break;
            };
            let style = node.computed_style();
            let clips =
                style.overflow_x != Overflow::Visible || style.overflow_y != Overflow::Visible;
            if clips {
                let handle = self.tree.handle();
                let clipped = match handle.bounds(id).zip(handle.padding_box(id)) {
                    Some((bounds, padding)) => {
                        // Map the point into the ancestor's local space so the
                        // clip test follows transforms. The local padding box
                        // is the published padding box relative to the
                        // published border box; fragments have no local space
                        // and keep the window-space test.
                        match self.tree.window_to_local(id, center) {
                            Some(local) => {
                                let local_padding = Rect::from_origin_size(
                                    Point::new(
                                        padding.origin.x - bounds.origin.x,
                                        padding.origin.y - bounds.origin.y,
                                    ),
                                    padding.size,
                                );
                                !local_padding.contains(local)
                            }
                            None => !padding.contains(center),
                        }
                    }
                    None => false,
                };
                if clipped {
                    return Err(TestError::UnreachableTarget {
                        query: query.clone(),
                        center,
                        reason: "clipped away by a scroll container",
                    });
                }
            }
            ancestor = node.parent();
        }
        Ok(())
    }

    fn dispatch_pointer(&mut self, phase: PointerPhase, point: Point) {
        match phase {
            PointerPhase::Down => self.buttons.left = true,
            PointerPhase::Up | PointerPhase::Cancel => {
                self.buttons = MouseButtons::default();
            }
            PointerPhase::Move | PointerPhase::Enter | PointerPhase::Leave => {}
        }
        let mut event = PointerEvent::new(phase, point);
        event.buttons = self.buttons;
        self.tree
            .handle_event_at(InputEvent::Pointer(event), self.now());
    }

    fn dispatch_character(&mut self, character: &str, modifiers: Modifiers) {
        let key = Key::Character(character.to_string());
        self.dispatch_key(
            key,
            Some(character.to_string()),
            modifiers,
            KeyState::Pressed,
        );
        self.dispatch_key(
            Key::Character(character.to_string()),
            None,
            modifiers,
            KeyState::Released,
        );
    }

    fn dispatch_key(
        &mut self,
        key: Key,
        text: Option<String>,
        modifiers: Modifiers,
        state: KeyState,
    ) {
        let event = KeyEvent {
            physical_key: key.clone(),
            key_without_modifiers: key.clone(),
            key,
            state,
            modifiers,
            text,
            repeat: false,
            is_composing: false,
        };
        self.tree
            .handle_event_at(InputEvent::Key(event), self.now());
    }
}

fn set_mouse_button(buttons: &mut MouseButtons, button: MouseButton, pressed: bool) {
    match button {
        MouseButton::Left => buttons.left = pressed,
        MouseButton::Right => buttons.right = pressed,
        MouseButton::Middle => buttons.middle = pressed,
        MouseButton::Back => buttons.back = pressed,
        MouseButton::Forward => buttons.forward = pressed,
        MouseButton::Other(_) => {}
    }
}

impl Drop for HeadlessApp {
    fn drop(&mut self) {
        // Answer still-parked requests with an error instead of dropping their
        // callbacks silently. The queue guard field drops afterwards and fails
        // anything these callbacks queued re-entrantly.
        for request in self.dialogs.drain(..) {
            request.fail(PlatformError::Dialog(String::from(
                "the headless app was dropped before the dialog request was answered",
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Tolerance, compare_images};
    use rui_core::events::{Event, EventCtx};
    use rui_core::overlay::Portal;
    use rui_core::reactive::signal;
    use rui_core::view::{Show, div, text};

    #[test]
    fn invalid_size_and_scale_are_rejected_before_gpu_setup() {
        assert!(matches!(
            HeadlessApp::new(Size::ZERO, 1.0, rui_core::view::div()),
            Err(TestError::InvalidArgument(_))
        ));
        assert!(matches!(
            HeadlessApp::new(Size::new(10.0, 10.0), 0.0, rui_core::view::div()),
            Err(TestError::InvalidArgument(_))
        ));
    }

    #[test]
    fn invalid_font_is_rejected_before_gpu_setup() {
        match HeadlessApp::new_with_fonts(
            Size::new(10.0, 10.0),
            1.0,
            rui_core::view::div(),
            [("Broken Family", vec![1, 2, 3, 4])],
        ) {
            Err(TestError::InvalidArgument(message)) => {
                assert!(message.contains("Broken Family"));
                assert!(message.contains("font"));
            }
            Ok(_) => panic!("expected an invalid font error, got a running app"),
            Err(other) => panic!("expected an invalid font error, got {other:?}"),
        }
    }

    /// Builds a headless app or skips the test when no adapter is available.
    fn app_or_skip(size: Size, root: impl rui_core::view::View) -> Option<HeadlessApp> {
        match HeadlessApp::new(size, 1.0, root) {
            Ok(app) => Some(app),
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("headless test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless test: {error}");
                None
            }
        }
    }

    #[test]
    fn query_and_click_reach_overlay_layers() {
        let open = signal(false);
        let target = open;
        let clicked = signal(false);
        let flag = clicked;
        let root = div()
            .child(
                div()
                    .test_id("open")
                    .child(text("open"))
                    .on(Event::Click, move |_cx: &mut EventCtx<'_>| target.set(true)),
            )
            .child(Show::new(
                open,
                move || {
                    Portal::new().child(
                        div()
                            .test_id("pop")
                            .on(Event::Click, move |_cx: &mut EventCtx<'_>| flag.set(true))
                            .child(text("overlay body")),
                    )
                },
                div,
            ));
        let Some(mut app) = app_or_skip(Size::new(320.0, 200.0), root) else {
            return;
        };
        assert_eq!(
            app.query(&Query::by_test_id("pop")).unwrap().len(),
            0,
            "the overlay is closed"
        );
        app.click(Query::by_test_id("open")).expect("open overlay");
        assert_eq!(
            app.query(&Query::by_test_id("pop")).unwrap().len(),
            1,
            "queries see overlay content"
        );
        assert_eq!(
            app.query(&Query::by_text("overlay body")).unwrap().len(),
            1,
            "overlay text is queryable"
        );
        app.click(Query::by_test_id("pop")).expect("click overlay");
        assert!(
            clicked.get_untracked(),
            "overlay content is clickable through a query"
        );
    }

    #[test]
    fn snapshot_comparison_rejects_a_changed_glyph() {
        let label = signal(String::from("Total: 100"));
        let root = div().child(text(move || label.get()));
        let Some(mut app) = app_or_skip(Size::new(800.0, 600.0), root) else {
            return;
        };
        let before = app.screenshot().expect("initial screenshot");
        label.set(String::from("Total: 700"));
        let after = app.screenshot().expect("screenshot after the text change");
        let diff = compare_images(&before, &after, Tolerance::default());
        assert!(
            diff.different_pixels > 0,
            "the glyph change must produce differing pixels"
        );
        assert!(
            !diff.is_match(),
            "a changed glyph must not match (fraction {:.6}): {diff:?}",
            diff.fraction()
        );
        assert!(compare_images(&before, &before, Tolerance::default()).is_match());
    }

    /// Builds one 20px-high line div with a `line-{index}` test id.
    fn line(index: usize) -> impl rui_core::view::View {
        use rui_core::__rt::style::Length;
        div()
            .test_id(format!("line-{index}"))
            .style(|style| style.height(Length::px(20.0)))
    }

    #[test]
    fn query_click_outside_the_window_is_rejected() {
        let root = div().children((0..40).map(line));
        let Some(mut app) = app_or_skip(Size::new(200.0, 200.0), root) else {
            return;
        };
        // Line 30 lies at y 600..620, far below the 200px-high window.
        let error = app.click(Query::by_test_id("line-30")).unwrap_err();
        match error {
            TestError::UnreachableTarget { reason, .. } => {
                assert_eq!(reason, "outside the window")
            }
            other => panic!("unexpected error: {other:?}"),
        }
        // Explicit point targets stay unchanged.
        app.click(Point::new(500.0, 500.0)).expect("point click");
        // A line inside the window still clicks.
        app.click(Query::by_test_id("line-0"))
            .expect("visible line");
    }

    #[test]
    fn query_click_clipped_by_a_scroll_container_is_rejected() {
        use rui_core::__rt::style::{Length, Prop};
        let scroller = div()
            .test_id("scroller")
            .style(|style| {
                style
                    .height(Length::px(100.0))
                    .prop(Prop::OverflowY(Overflow::Auto))
            })
            .children((0..40).map(line));
        let Some(mut app) = app_or_skip(Size::new(200.0, 200.0), scroller) else {
            return;
        };
        // Line 7 lies at y 140..160: inside the 200px-high window but below
        // the 100px-high scroll container, so it is clipped away.
        let error = app.click(Query::by_test_id("line-7")).unwrap_err();
        match error {
            TestError::UnreachableTarget { reason, .. } => {
                assert_eq!(reason, "clipped away by a scroll container")
            }
            other => panic!("unexpected error: {other:?}"),
        }
        // Scrolling the container brings the line into view.
        app.scroll(Query::by_test_id("scroller"), 0.0, 100.0)
            .expect("scroll");
        app.click(Query::by_test_id("line-7"))
            .expect("scrolled into view");
    }
}
