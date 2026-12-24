//! Viewport integration for external GPU textures.
//!
//! The `Viewport` component displays a texture that the application rendered
//! with the shared wgpu device. The application registers the texture under a
//! `SurfaceId` via `WgpuRenderer::register_surface` (see the `rui::render`
//! module) and mounts a viewport with the same id; the frame pipeline emits a
//! surface scene item for the element's content box, clipped like any other
//! content (including `rounded-*` corners) and transformed like any other
//! element.
//!
//! # Requesting a new frame after new texture content
//!
//! wgpu executes queue submissions in order, so the application submits its
//! rendering before the renderer submits the frame that displays the texture.
//! After re-rendering and re-registering the texture, call
//! `TreeHandle::request_frame` (or `EventCtx::request_frame` inside an event
//! handler) to redraw: this repaints the scene without re-running layout.
//!
//! # Resize notifications
//!
//! `on:resize` handlers run on the first layout and whenever the element's
//! content-box size, border-box size (logical pixels), or the scale factor
//! changes. The handler reads content size and scale from `EventCtx::resize`
//! and the border box from the node's published bounds. Use them to recreate
//! the texture at the new physical size (`size * scale`) and re-register it.
//!
//! # Pointer input
//!
//! Pointer events hit-test against the viewport bounds and dispatch through
//! the normal capture/bubble phases. Call `EventCtx::capture_pointer` in a
//! press handler to keep receiving move and release events outside the
//! bounds, for example for camera drags.
//!
//! # Example
//!
//! ```rust
//! use rui::viewport::{Viewport, ViewportProps};
//!
//! let viewport = Viewport(ViewportProps::builder()
//!     .surface(rui::SurfaceId(1))
//!     .class(rui::tw!("w-64 h-64 rounded-lg"))
//!     .build());
//! ```

use rui_core::events::{Event, EventCtx, EventHandler};
use rui_core::reactive::{IntoProp, Prop};
use rui_core::scene::SurfaceId;
use rui_core::tree::{BuildCx, NodeId};
use rui_core::view::View;
use rui_style::Class;

/// Generates the named `on_*` event setters for [`ViewportPropsBuilder`].
macro_rules! viewport_event_setters {
    ($($method:ident => $event:ident),* $(,)?) => {
        $(
            #[doc = concat!("Sets the `", stringify!($method), "` event handler.")]
            #[doc = ""]
            #[doc = "For `on_resize` the handler reads the new content size and scale"]
            #[doc = "factor from `EventCtx::resize`."]
            #[doc = ""]
            #[doc = "# Example"]
            #[doc = ""]
            #[doc = "```rust"]
            #[doc = "use rui::viewport::ViewportProps;"]
            #[doc = concat!(
                "let props = ViewportProps::builder()\n    .surface(rui::SurfaceId(1))\n    .",
                stringify!($method),
                "(|_cx| {})\n    .build();"
            )]
            #[doc = "```"]
            pub fn $method(
                mut self,
                handler: impl for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static,
            ) -> Self {
                self.handlers.push((Event::$event, Box::new(handler)));
                self
            }
        )*
    };
}

/// Props for the [`Viewport`] component.
///
/// Built with [`ViewportProps::builder`]; `surface` is required, `class`,
/// `test_id`, `label`, and event handlers are optional.
///
/// # Example
///
/// ```rust
/// use rui::viewport::ViewportProps;
///
/// let props = ViewportProps::builder()
///     .surface(rui::SurfaceId(1))
///     .test_id("main-viewport")
///     .build();
/// ```
pub struct ViewportProps {
    surface: Prop<SurfaceId>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    label: Option<Prop<String>>,
    handlers: Vec<(Event, EventHandler)>,
}

impl ViewportProps {
    /// Returns a builder for viewport props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::viewport::ViewportProps;
    ///
    /// let props = ViewportProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .build();
    /// ```
    pub fn builder() -> ViewportPropsBuilder {
        ViewportPropsBuilder {
            surface: None,
            class: None,
            test_id: None,
            label: None,
            handlers: Vec::new(),
        }
    }
}

/// Builder for [`ViewportProps`], created by [`ViewportProps::builder`].
///
/// # Example
///
/// ```rust
/// use rui::viewport::ViewportProps;
///
/// let props = ViewportProps::builder()
///     .surface(rui::SurfaceId(1))
///     .build();
/// ```
pub struct ViewportPropsBuilder {
    surface: Option<Prop<SurfaceId>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    label: Option<Prop<String>>,
    handlers: Vec<(Event, EventHandler)>,
}

impl ViewportPropsBuilder {
    /// Sets the id of the displayed surface texture. Required.
    ///
    /// Accepts a plain [`SurfaceId`], a signal or memo of `SurfaceId`, a
    /// [`Prop`], or a closure returning `SurfaceId`; a reactive id repaints
    /// (without layout) when it changes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::viewport::ViewportProps;
    ///
    /// let props = ViewportProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .build();
    /// ```
    pub fn surface<M>(mut self, id: impl IntoProp<SurfaceId, M>) -> Self {
        self.surface = Some(id.into_prop());
        self
    }

    /// Sets the CSS class for layout and styling. Accepts a plain [`Class`],
    /// a signal or memo of `Class`, a [`Prop`], or a closure returning `Class`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::tw;
    /// use rui::viewport::ViewportProps;
    ///
    /// let props = ViewportProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .class(tw!("w-64 h-64"))
    ///     .build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets a test identifier for headless queries.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::viewport::ViewportProps;
    ///
    /// let props = ViewportProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .test_id("main-viewport")
    ///     .build();
    /// ```
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    /// Sets the accessibility label. Accepts a plain string, a signal or memo
    /// of `String`, a [`Prop`], or a closure returning `String`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::viewport::ViewportProps;
    ///
    /// let props = ViewportProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .label("3D view")
    ///     .build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Attaches an event handler for any [`Event`].
    ///
    /// The named `on_*` setters cover the common events for `view!`
    /// templates; use this method for direct construction or less common
    /// events.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::events::Event;
    /// use rui::viewport::ViewportProps;
    ///
    /// let props = ViewportProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .on(Event::Press, |_cx| {})
    ///     .build();
    /// ```
    pub fn on(
        mut self,
        event: Event,
        handler: impl for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static,
    ) -> Self {
        self.handlers.push((event, Box::new(handler)));
        self
    }

    viewport_event_setters! {
        on_press => Press,
        on_release => Release,
        on_move => Move,
        on_click => Click,
        on_double_click => DoubleClick,
        on_pointer_enter => PointerEnter,
        on_pointer_leave => PointerLeave,
        on_drag_start => DragStart,
        on_drag => Drag,
        on_drag_end => DragEnd,
        on_scroll => Scroll,
        on_key_down => KeyDown,
        on_key_up => KeyUp,
        on_focus => Focus,
        on_blur => Blur,
        on_resize => Resize,
    }

    /// Builds the props.
    ///
    /// # Panics
    ///
    /// Panics when no `surface` id was set.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::viewport::ViewportProps;
    ///
    /// let props = ViewportProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .build();
    /// ```
    pub fn build(self) -> ViewportProps {
        ViewportProps {
            surface: self.surface.expect("ViewportProps: `surface` is required"),
            class: self.class,
            test_id: self.test_id,
            label: self.label,
            handlers: self.handlers,
        }
    }
}

/// A viewport that displays an external GPU texture.
///
/// Constructed from [`ViewportProps`]; the `view!` macro builds it for
/// `<Viewport surface={id} on:resize={…} on:press={…}/>` tags. The texture
/// must be registered under the same id before the frame is rendered (see the
/// [module documentation](self)).
///
/// # Example
///
/// ```rust
/// use rui::viewport::{Viewport, ViewportProps};
///
/// let viewport = Viewport(ViewportProps::builder()
///     .surface(rui::SurfaceId(42))
///     .build());
/// ```
pub struct Viewport(pub ViewportProps);

impl View for Viewport {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let ViewportProps {
            surface,
            class,
            test_id,
            label,
            handlers,
        } = self.0;
        let mut element = rui_core::view::surface(surface);
        if let Some(class) = class {
            element = element.class(class);
        }
        if let Some(test_id) = test_id {
            element = element.test_id(test_id);
        }
        if let Some(label) = label {
            element = element.label(label);
        }
        for (event, handler) in handlers {
            element = element.on(event, handler);
        }
        element.mount(cx)
    }
}
