//! ScrollArea primitive.
//!
//! - Role: none (structural container)
//! - Keyboard: platform-typical scrolling (arrows, page up/down, home/end)
//! - Custom scrollbars with draggable thumb
//!
//! The ScrollArea composes four parts:
//!
//! - `Root`: outer container that establishes the scroll context.
//! - `Viewport`: the scrollable element; carries `overflow: auto` and the
//!   content children. Wheel, trackpad, and keyboard scrolling are handled by
//!   the core tree. On mount it publishes its node id and the tree's
//!   `ScrollMetrics` signal into the context.
//! - `Scrollbar`: a styleable track for one axis. Exposes `data-state`
//!   (`visible`/`hidden`) and `data-orientation` attributes. Clicking the
//!   track pages by 90 % of the viewport toward the pointer.
//! - `Thumb`: the draggable indicator inside a `Scrollbar`. Dragging it
//!   scrolls the viewport via `TreeHandle::scroll_to`; its position and
//!   size reflect the scroll state. The thumb takes its orientation from the
//!   enclosing scrollbar.
//!
//! Scroll metrics have a single source: the tree publishes them after each
//! layout and paint pass, and the context distributes the signal to the
//! scrollbar and thumb. The context works regardless of mount order — a
//! scrollbar mounted before the viewport reactively picks up the metrics
//! signal once the viewport publishes it.
//!
//! While the tree-wide scroll lock (`UiTree::lock_scroll`) is active, thumb
//! drags and track clicks are ignored. Programmatic
//! `TreeHandle::scroll_to` requests are still applied; the lock only
//! suppresses input-driven scrolling.

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{Event, EventCtx, InputEvent, MouseButton, PointerKind};
use rui_core::geom::{Point, Size};
use rui_core::reactive::{Signal, effect, on_cleanup, provide_context, signal, use_context};
use rui_core::scroll::ScrollMetrics;
use rui_core::tree::{BuildCx, NodeId};
use rui_core::view::{Children, SourceLocation, View, component, div};
use rui_style::{Class, InlineStyle, Length, Overflow, Position, Prop as StyleProp};

/// Orientation of a scrollbar.
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::ScrollbarOrientation;
///
/// assert_ne!(ScrollbarOrientation::Horizontal, ScrollbarOrientation::Vertical);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollbarOrientation {
    /// Horizontal scrollbar along the bottom edge.
    Horizontal,
    /// Vertical scrollbar along the trailing edge.
    #[default]
    Vertical,
}

/// Minimum thumb size in logical pixels.
const MIN_THUMB_SIZE: f32 = 20.0;

/// Returns the thumb geometry for one axis as `(position, size)` in pixels
/// along a scrollbar track of length `track_length`.
///
/// The thumb size is proportional to the viewport/content ratio, clamped to a
/// minimum of 20 px and never larger than the track. The position maps the
/// scroll offset onto the scrollable track range.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Size};
/// use rui_core::scroll::ScrollMetrics;
/// use rui_primitives::scroll_area::{ScrollbarOrientation, thumb_geometry};
///
/// let metrics = ScrollMetrics {
///     offset: Point::new(0.0, 200.0),
///     viewport: Size::new(100.0, 100.0),
///     content: Size::new(100.0, 500.0),
/// };
/// let (pos, size) = thumb_geometry(&metrics, ScrollbarOrientation::Vertical, 100.0);
/// assert!(size > 0.0 && size <= 100.0);
/// assert!(pos >= 0.0);
/// ```
pub fn thumb_geometry(
    metrics: &ScrollMetrics,
    orientation: ScrollbarOrientation,
    track_length: f32,
) -> (f32, f32) {
    let (offset, viewport_extent, content_extent) = match orientation {
        ScrollbarOrientation::Horizontal => (
            metrics.offset.x,
            metrics.viewport.width,
            metrics.content.width,
        ),
        ScrollbarOrientation::Vertical => (
            metrics.offset.y,
            metrics.viewport.height,
            metrics.content.height,
        ),
    };
    let max = match orientation {
        ScrollbarOrientation::Horizontal => metrics.max_offset().x,
        ScrollbarOrientation::Vertical => metrics.max_offset().y,
    };
    if content_extent <= viewport_extent || content_extent <= 0.0 || track_length <= 0.0 {
        return (0.0, track_length);
    }
    let thumb_size = (track_length * viewport_extent / content_extent)
        .max(MIN_THUMB_SIZE)
        .min(track_length);
    let scrollable_track = track_length - thumb_size;
    let thumb_pos = if max > 0.0 {
        scrollable_track * offset / max
    } else {
        0.0
    };
    (thumb_pos, thumb_size)
}

/// Context shared between ScrollArea parts.
///
/// The viewport publishes its node id and the tree's `ScrollMetrics`
/// signal when it mounts. Scrollbars and thumbs read these signals
/// reactively, so mount order does not matter: a scrollbar mounted before
/// the viewport starts hidden and lights up once the viewport publishes.
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::ScrollAreaContext;
///
/// let ctx = ScrollAreaContext::new();
/// let _ = ctx.metrics();
/// ```
#[derive(Clone)]
pub struct ScrollAreaContext {
    viewport_node: Signal<Option<NodeId>>,
    metrics: Signal<Option<Signal<ScrollMetrics>>>,
}

impl ScrollAreaContext {
    /// Creates a new scroll area context.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ScrollAreaContext;
    ///
    /// let ctx = ScrollAreaContext::new();
    /// let _ = ctx.metrics();
    /// ```
    pub fn new() -> Self {
        Self {
            viewport_node: signal(None),
            metrics: signal(None),
        }
    }

    /// Publishes the viewport node and its tree metrics signal. Called by
    /// [`Viewport`] during mount.
    pub(crate) fn bind_viewport(&self, node: NodeId, metrics: Signal<ScrollMetrics>) {
        self.viewport_node.set(Some(node));
        self.metrics.set(Some(metrics));
    }

    /// Clears the viewport binding when that viewport node unmounts. Ignores
    /// stale cleanups from a viewport that was already replaced by a newer one.
    pub(crate) fn unbind_viewport(&self, node: NodeId) {
        if self.viewport_node.get_untracked() == Some(node) {
            self.viewport_node.set(None);
            self.metrics.set(None);
        }
    }

    /// Returns the viewport node signal. `None` until the viewport mounts.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ScrollAreaContext;
    ///
    /// let ctx = ScrollAreaContext::new();
    /// assert_eq!(ctx.viewport_node().get(), None);
    /// ```
    pub fn viewport_node(&self) -> Signal<Option<NodeId>> {
        self.viewport_node
    }

    /// Returns the metrics signal-of-signal. The outer signal is `None`
    /// until the viewport mounts; the inner signal is the tree's live
    /// `ScrollMetrics` signal for the viewport node.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ScrollAreaContext;
    ///
    /// let ctx = ScrollAreaContext::new();
    /// assert!(ctx.metrics().get().is_none());
    /// ```
    pub fn metrics(&self) -> Signal<Option<Signal<ScrollMetrics>>> {
        self.metrics
    }
}

impl Default for ScrollAreaContext {
    fn default() -> Self {
        Self::new()
    }
}

/// Context key carrying the orientation of the enclosing scrollbar and its
/// track size signal. Each [`Scrollbar`] provides this so a child [`Thumb`]
/// can inherit both without repeating them. The nearest provider wins, so
/// horizontal and vertical scrollbars can coexist.
///
/// The track size signal starts as `None` and is set by the scrollbar after
/// its own mount (when the node id is known). Thumbs read it reactively.
#[derive(Clone, Copy, Debug)]
struct OrientationContext {
    /// Orientation of the enclosing scrollbar.
    orientation: ScrollbarOrientation,
    /// Track size signal of the enclosing scrollbar; `None` until the
    /// scrollbar has mounted and published its size signal.
    track_size: Signal<Option<Signal<Size>>>,
    /// Track node id; `None` until the scrollbar has mounted.
    track_node: Signal<Option<NodeId>>,
}

/// Reads the scroll metrics from the context, returning `None` when the
/// viewport has not mounted yet. Tracks both the outer context signal and
/// the inner tree metrics signal.
fn read_metrics(context: &ScrollAreaContext) -> Option<ScrollMetrics> {
    context.metrics().get()?.try_get()
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::RootProps;
///
/// let props = RootProps::builder().build();
/// let _ = props;
/// ```
#[derive(Default)]
pub struct RootProps {
    /// Optional class applied to the root element.
    pub class: Option<Class>,
    /// Child views (typically [`Viewport`] and [`Scrollbar`] parts).
    pub children: Children,
}

/// Builder for [`RootProps`].
#[derive(Default)]
pub struct RootPropsBuilder {
    class: Option<Class>,
    children: Children,
}

impl RootProps {
    /// Creates a builder for [`RootProps`].
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::RootProps;
    ///
    /// let props = RootProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the class applied to the root element.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::RootProps;
    /// use rui_style::Class;
    ///
    /// let props = RootProps::builder().class(Class::EMPTY).build();
    /// let _ = props;
    /// ```
    pub fn class(mut self, class: Class) -> Self {
        self.class = Some(class);
        self
    }

    /// Appends a child view.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::{RootProps, Viewport, ViewportProps};
    ///
    /// let props = RootProps::builder()
    ///     .child(Viewport(ViewportProps::builder().build()))
    ///     .build();
    /// let _ = props;
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        self.children.push(child);
        self
    }

    /// Sets the children collection.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::RootProps;
    /// use rui_core::view::Children;
    ///
    /// let props = RootProps::builder()
    ///     .children(Children::new())
    ///     .build();
    /// let _ = props;
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = children;
        self
    }

    /// Builds the props.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::RootProps;
    ///
    /// let props = RootProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            class: self.class,
            children: self.children,
        }
    }
}

/// Root part of the ScrollArea. Establishes the scroll context and lays out
/// the viewport and scrollbars.
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::{Root, RootProps};
///
/// let root = Root(RootProps::builder().build());
/// let _ = root;
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "ScrollArea.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || RootView {
            context: ScrollAreaContext::new(),
            class: props.class,
            children: props.children,
        },
    )
}

/// View that provides the scroll area context during mount so children
/// resolve it from the correct owner.
struct RootView {
    context: ScrollAreaContext,
    class: Option<Class>,
    children: Children,
}

impl View for RootView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        provide_context(self.context);
        let element = div().attr("data-scroll-area-root", "").child(self.children);
        let element = match self.class {
            Some(class) => element.class(class),
            None => element,
        };
        element.mount(cx)
    }
}

/// Props for [`Viewport`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::ViewportProps;
///
/// let props = ViewportProps::builder().build();
/// let _ = props;
/// ```
#[derive(Default)]
pub struct ViewportProps {
    /// Optional class applied to the viewport element.
    pub class: Option<Class>,
    /// Accessible name of the tab stop the viewport becomes while its content
    /// overflows; without a name it is no tab stop.
    pub tab_stop: Option<String>,
    /// Content children placed inside the scrollable viewport.
    pub children: Children,
}

/// Builder for [`ViewportProps`].
#[derive(Default)]
pub struct ViewportPropsBuilder {
    class: Option<Class>,
    tab_stop: Option<String>,
    children: Children,
}

impl ViewportProps {
    /// Creates a builder for [`ViewportProps`].
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ViewportProps;
    ///
    /// let props = ViewportProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn builder() -> ViewportPropsBuilder {
        ViewportPropsBuilder::default()
    }
}

impl ViewportPropsBuilder {
    /// Sets the class applied to the viewport element.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ViewportProps;
    /// use rui_style::Class;
    ///
    /// let props = ViewportProps::builder().class(Class::EMPTY).build();
    /// let _ = props;
    /// ```
    pub fn class(mut self, class: Class) -> Self {
        self.class = Some(class);
        self
    }

    /// Makes the viewport a tab stop with this accessible name while its
    /// content overflows.
    ///
    /// Keyboard scrolling starts at the focused element, so content without
    /// focusable elements is out of reach for the keyboard otherwise.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ViewportProps;
    ///
    /// let props = ViewportProps::builder().tab_stop("License text").build();
    /// assert_eq!(props.tab_stop.as_deref(), Some("License text"));
    /// ```
    pub fn tab_stop(mut self, label: impl Into<String>) -> Self {
        self.tab_stop = Some(label.into());
        self
    }

    /// Appends a content child.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ViewportProps;
    /// use rui_core::view::text;
    ///
    /// let props = ViewportProps::builder().child(text("hello")).build();
    /// let _ = props;
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        self.children.push(child);
        self
    }

    /// Sets the children collection.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ViewportProps;
    /// use rui_core::view::Children;
    ///
    /// let props = ViewportProps::builder()
    ///     .children(Children::new())
    ///     .build();
    /// let _ = props;
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = children;
        self
    }

    /// Builds the props.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ViewportProps;
    ///
    /// let props = ViewportProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn build(self) -> ViewportProps {
        ViewportProps {
            class: self.class,
            tab_stop: self.tab_stop,
            children: self.children,
        }
    }
}

/// View that mounts the viewport element and publishes its node and metrics
/// signal into the context.
struct ViewportView {
    class: Option<Class>,
    tab_stop: Option<String>,
    children: Children,
}

impl View for ViewportView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let context = use_context::<ScrollAreaContext>().unwrap_or_default();
        let handle = cx.handle();
        let element = div()
            .attr("data-scroll-area-viewport", "")
            .style(|s| {
                s.prop(StyleProp::OverflowX(Overflow::Auto))
                    .prop(StyleProp::OverflowY(Overflow::Auto))
            })
            .child(self.children);
        let element = match self.class {
            Some(class) => element.class(class),
            None => element,
        };
        // The metrics belong to the node, which only exists after the mount.
        let published: Signal<Option<Signal<ScrollMetrics>>> = signal(None);
        let element = match self.tab_stop {
            Some(label) => {
                element
                    .role(AccessRole::Group)
                    .label(label)
                    .attr("tabindex", move || {
                        let metrics = published.get()?.try_get()?;
                        let overflows = metrics.content.height > metrics.viewport.height
                            || metrics.content.width > metrics.viewport.width;
                        overflows.then(|| String::from("0"))
                    })
            }
            None => element,
        };
        let node = element.mount(cx);
        let metrics = handle.scroll_metrics(node);
        published.set(Some(metrics));
        context.bind_viewport(node, metrics);
        let cleanup_context = context.clone();
        on_cleanup(move || cleanup_context.unbind_viewport(node));
        node
    }
}

/// Viewport part of the ScrollArea. This is the scrollable element that
/// contains the content. It carries `overflow: auto` so the core tree handles
/// wheel, trackpad, and keyboard scrolling natively. On mount it publishes
/// its node id and the tree's `ScrollMetrics` signal into the context.
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::{Viewport, ViewportProps};
/// use rui_core::view::text;
///
/// let viewport = Viewport(ViewportProps::builder().child(text("content")).build());
/// let _ = viewport;
/// ```
#[allow(non_snake_case)]
pub fn Viewport(props: ViewportProps) -> impl View {
    component(
        "ScrollArea.Viewport",
        SourceLocation::new(file!(), line!(), column!()),
        move || ViewportView {
            class: props.class,
            tab_stop: props.tab_stop,
            children: props.children,
        },
    )
}

/// Props for [`Scrollbar`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::{ScrollbarOrientation, ScrollbarProps};
///
/// let props = ScrollbarProps::builder()
///     .orientation(ScrollbarOrientation::Vertical)
///     .build();
/// let _ = props;
/// ```
pub struct ScrollbarProps {
    /// Orientation of this scrollbar.
    pub orientation: ScrollbarOrientation,
    /// Optional class applied to the scrollbar track.
    pub class: Option<Class>,
    /// Child views (typically a [`Thumb`]).
    pub children: Children,
}

/// Builder for [`ScrollbarProps`].
#[derive(Default)]
pub struct ScrollbarPropsBuilder {
    orientation: ScrollbarOrientation,
    class: Option<Class>,
    children: Children,
}

impl ScrollbarProps {
    /// Creates a builder for [`ScrollbarProps`].
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ScrollbarProps;
    ///
    /// let props = ScrollbarProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn builder() -> ScrollbarPropsBuilder {
        ScrollbarPropsBuilder::default()
    }
}

impl ScrollbarPropsBuilder {
    /// Sets the orientation of the scrollbar.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::{ScrollbarOrientation, ScrollbarProps};
    ///
    /// let props = ScrollbarProps::builder()
    ///     .orientation(ScrollbarOrientation::Horizontal)
    ///     .build();
    /// let _ = props;
    /// ```
    pub fn orientation(mut self, orientation: ScrollbarOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets the class applied to the scrollbar track.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ScrollbarProps;
    /// use rui_style::Class;
    ///
    /// let props = ScrollbarProps::builder().class(Class::EMPTY).build();
    /// let _ = props;
    /// ```
    pub fn class(mut self, class: Class) -> Self {
        self.class = Some(class);
        self
    }

    /// Appends a child view (typically a [`Thumb`]).
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::{ScrollbarProps, Thumb, ThumbProps};
    ///
    /// let props = ScrollbarProps::builder()
    ///     .child(Thumb(ThumbProps::builder().build()))
    ///     .build();
    /// let _ = props;
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        self.children.push(child);
        self
    }

    /// Sets the children collection.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ScrollbarProps;
    /// use rui_core::view::Children;
    ///
    /// let props = ScrollbarProps::builder()
    ///     .children(Children::new())
    ///     .build();
    /// let _ = props;
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = children;
        self
    }

    /// Builds the props.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ScrollbarProps;
    ///
    /// let props = ScrollbarProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn build(self) -> ScrollbarProps {
        ScrollbarProps {
            orientation: self.orientation,
            class: self.class,
            children: self.children,
        }
    }
}

/// View that mounts the scrollbar track, provides the orientation context,
/// and handles track clicks for paging.
struct ScrollbarView {
    orientation: ScrollbarOrientation,
    class: Option<Class>,
    children: Children,
}

impl View for ScrollbarView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let context = use_context::<ScrollAreaContext>().unwrap_or_default();
        let orientation = self.orientation;
        let track_size: Signal<Option<Signal<Size>>> = signal(None);
        let track_node: Signal<Option<NodeId>> = signal(None);
        provide_context(OrientationContext {
            orientation,
            track_size,
            track_node,
        });

        let handle = cx.handle();

        let orientation_str = match orientation {
            ScrollbarOrientation::Horizontal => "horizontal",
            ScrollbarOrientation::Vertical => "vertical",
        };

        let context_for_state = context.clone();
        let orientation_for_state = orientation;

        // Track click pages by 90 % of the viewport toward the pointer.
        let context_for_click = context.clone();
        let handle_for_click = handle.clone();
        let track_node_for_click = track_node;
        let orientation_for_click = orientation;

        let element = div()
            .attr("data-scroll-area-scrollbar", "")
            .attr("data-orientation", orientation_str)
            .attr("data-state", move || {
                let visible = match read_metrics(&context_for_state) {
                    Some(m) => match orientation_for_state {
                        ScrollbarOrientation::Horizontal => m.content.width > m.viewport.width,
                        ScrollbarOrientation::Vertical => m.content.height > m.viewport.height,
                    },
                    None => false,
                };
                Some(String::from(if visible { "visible" } else { "hidden" }))
            })
            .on(Event::Click, move |cx: &mut EventCtx<'_>| {
                // Only page when the track itself was clicked, not the thumb.
                if cx.target() != cx.current_target() {
                    return;
                }
                if handle_for_click.is_scroll_locked() {
                    return;
                }
                let Some(viewport) = context_for_click
                    .viewport_node()
                    .try_get_untracked()
                    .flatten()
                else {
                    return;
                };
                let Some(metrics_sig) = context_for_click.metrics().try_get_untracked().flatten()
                else {
                    return;
                };
                let Some(m) = metrics_sig.try_get_untracked() else {
                    return;
                };
                let Some(pos) = cx.pointer_position() else {
                    return;
                };
                let Some(track_node) = track_node_for_click.get_untracked() else {
                    return;
                };
                let Some(content_box) = handle_for_click.content_box(track_node) else {
                    return;
                };
                let track_len = match orientation_for_click {
                    ScrollbarOrientation::Horizontal => content_box.size.width,
                    ScrollbarOrientation::Vertical => content_box.size.height,
                };
                if track_len <= 0.0 {
                    return;
                }
                let (thumb_pos, thumb_size) = thumb_geometry(&m, orientation_for_click, track_len);
                let pointer_along = match orientation_for_click {
                    ScrollbarOrientation::Horizontal => pos.x - content_box.origin.x,
                    ScrollbarOrientation::Vertical => pos.y - content_box.origin.y,
                };
                let page = match orientation_for_click {
                    ScrollbarOrientation::Horizontal => m.viewport.width * 0.9,
                    ScrollbarOrientation::Vertical => m.viewport.height * 0.9,
                };
                let direction = if pointer_along < thumb_pos {
                    -1.0
                } else if pointer_along > thumb_pos + thumb_size {
                    1.0
                } else {
                    return;
                };
                let current = match orientation_for_click {
                    ScrollbarOrientation::Horizontal => m.offset.x,
                    ScrollbarOrientation::Vertical => m.offset.y,
                };
                let max = match orientation_for_click {
                    ScrollbarOrientation::Horizontal => m.max_offset().x,
                    ScrollbarOrientation::Vertical => m.max_offset().y,
                };
                let target = (current + direction * page).clamp(0.0, max);
                let offset = match orientation_for_click {
                    ScrollbarOrientation::Horizontal => Point::new(target, m.offset.y),
                    ScrollbarOrientation::Vertical => Point::new(m.offset.x, target),
                };
                handle_for_click.scroll_to(viewport, offset);
                cx.prevent_default();
            })
            .child(self.children);
        let element = match self.class {
            Some(class) => element.class(class),
            None => element,
        };
        let node = element.mount(cx);
        // Now that the node id is known, create the track size signal and
        // share it with the click handler and the thumb.
        track_node.set(Some(node));
        track_size.set(Some(handle.size_signal(node)));
        node
    }
}

/// Scrollbar part of the ScrollArea. Renders a styleable track for one axis
/// and hosts the [`Thumb`]. Clicking the track pages by 90 % of the viewport
/// toward the pointer; clicking the thumb does not page. Hidden scrollbars
/// (content fits) report `data-state="hidden"`.
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::{
///     Scrollbar, ScrollbarOrientation, ScrollbarProps, Thumb, ThumbProps,
/// };
///
/// let scrollbar = Scrollbar(
///     ScrollbarProps::builder()
///         .orientation(ScrollbarOrientation::Vertical)
///         .child(Thumb(ThumbProps::builder().build()))
///         .build(),
/// );
/// let _ = scrollbar;
/// ```
#[allow(non_snake_case)]
pub fn Scrollbar(props: ScrollbarProps) -> impl View {
    component(
        "ScrollArea.Scrollbar",
        SourceLocation::new(file!(), line!(), column!()),
        move || ScrollbarView {
            orientation: props.orientation,
            class: props.class,
            children: props.children,
        },
    )
}

/// Props for [`Thumb`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::ThumbProps;
///
/// let props = ThumbProps::builder().build();
/// let _ = props;
/// ```
#[derive(Default)]
pub struct ThumbProps {
    /// Optional class applied to the thumb element.
    pub class: Option<Class>,
}

/// Builder for [`ThumbProps`].
#[derive(Default)]
pub struct ThumbPropsBuilder {
    class: Option<Class>,
}

impl ThumbProps {
    /// Creates a builder for [`ThumbProps`].
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ThumbProps;
    ///
    /// let props = ThumbProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn builder() -> ThumbPropsBuilder {
        ThumbPropsBuilder::default()
    }
}

impl ThumbPropsBuilder {
    /// Sets the class applied to the thumb element.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ThumbProps;
    /// use rui_style::Class;
    ///
    /// let props = ThumbProps::builder().class(Class::EMPTY).build();
    /// let _ = props;
    /// ```
    pub fn class(mut self, class: Class) -> Self {
        self.class = Some(class);
        self
    }

    /// Builds the props.
    ///
    /// ```rust
    /// use rui_primitives::scroll_area::ThumbProps;
    ///
    /// let props = ThumbProps::builder().build();
    /// let _ = props;
    /// ```
    pub fn build(self) -> ThumbProps {
        ThumbProps { class: self.class }
    }
}

/// Thumb part of the ScrollArea. The draggable indicator inside a
/// [`Scrollbar`]. Its position and size reflect the current scroll state, and
/// dragging it scrolls the viewport via `TreeHandle::scroll_to`. The thumb
/// inherits its orientation from the enclosing scrollbar.
///
/// Only the primary mouse button and touch/pen input start a drag. The drag
/// ends on pointer up, cancel, and capture loss. While the tree-wide scroll
/// lock is active, drags are ignored; programmatic `TreeHandle::scroll_to`
/// remains allowed.
///
/// # Example
///
/// ```rust
/// use rui_primitives::scroll_area::{Thumb, ThumbProps};
///
/// let thumb = Thumb(ThumbProps::builder().build());
/// let _ = thumb;
/// ```
#[allow(non_snake_case)]
pub fn Thumb(props: ThumbProps) -> impl View {
    ThumbView { class: props.class }
}

/// View that mounts the thumb element with reactive position, size, and drag
/// handling.
struct ThumbView {
    class: Option<Class>,
}

impl View for ThumbView {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let context = use_context::<ScrollAreaContext>().unwrap_or_default();
        let orientation_ctx = use_context::<OrientationContext>();
        let orientation = orientation_ctx.map(|o| o.orientation).unwrap_or_default();
        // Track size signal provided by the enclosing scrollbar. Starts as
        // `None` and is set by the scrollbar after its own mount.
        let track_size: Signal<Option<Signal<Size>>> = orientation_ctx
            .map(|o| o.track_size)
            .unwrap_or_else(|| signal(None));
        let track_node: Signal<Option<NodeId>> = orientation_ctx
            .map(|o| o.track_node)
            .unwrap_or_else(|| signal(None));
        let handle = cx.handle();

        let orientation_str = match orientation {
            ScrollbarOrientation::Horizontal => "horizontal",
            ScrollbarOrientation::Vertical => "vertical",
        };

        // Dragging state as a signal so `data-state` stays reactive.
        let dragging = signal(false);
        let drag_start_pointer = Rc::new(RefCell::new(Point::ZERO));
        let drag_start_offset = Rc::new(RefCell::new(Point::ZERO));
        let drag_source = Rc::new(RefCell::new(None::<NodeId>));

        // Removing the viewport during a drag must end the drag cleanly.
        let context_for_effect = context.clone();
        let dragging_effect = dragging;
        effect(move || {
            if context_for_effect.viewport_node().get().is_none() {
                dragging_effect.set(false);
            }
        });

        // Reactive positioning class: reads metrics, the track size trigger,
        // and the track's content box; produces a class carrying the thumb's
        // position and size as inline-style declarations. The track's content
        // box (bounds minus border and padding) is the scrollable length.
        let context_for_class = context.clone();
        let handle_for_class = handle.clone();
        let track_size_for_class = track_size;
        let track_node_for_class = track_node;
        let orientation_for_class = orientation;
        let position_class = move || {
            let Some(m) = read_metrics(&context_for_class) else {
                return Class::EMPTY;
            };
            // The boxes below are not reactive; the size is, and it changes when
            // a track that was hidden until now gets laid out.
            let Some(track_size) = track_size_for_class.get() else {
                return Class::EMPTY;
            };
            let _ = track_size.try_get();
            let Some(track_node) = track_node_for_class.get() else {
                return Class::EMPTY;
            };
            let Some(content_box) = handle_for_class.content_box(track_node) else {
                return Class::EMPTY;
            };
            let Some(padding_box) = handle_for_class.padding_box(track_node) else {
                return Class::EMPTY;
            };
            let offset = content_box.origin - padding_box.origin;
            let track_len = match orientation_for_class {
                ScrollbarOrientation::Horizontal => content_box.size.width,
                ScrollbarOrientation::Vertical => content_box.size.height,
            };
            let (pos, size) = thumb_geometry(&m, orientation_for_class, track_len);
            match orientation_for_class {
                ScrollbarOrientation::Horizontal => InlineStyle::new()
                    .prop(StyleProp::Position(Position::Absolute))
                    .prop(StyleProp::InsetLeft(Length::Px(offset.x + pos)))
                    .prop(StyleProp::InsetTop(Length::Px(offset.y)))
                    .prop(StyleProp::Width(Length::Px(size)))
                    .prop(StyleProp::Height(Length::Px(content_box.size.height)))
                    .into_class(),
                ScrollbarOrientation::Vertical => InlineStyle::new()
                    .prop(StyleProp::Position(Position::Absolute))
                    .prop(StyleProp::InsetTop(Length::Px(offset.y + pos)))
                    .prop(StyleProp::InsetLeft(Length::Px(offset.x)))
                    .prop(StyleProp::Height(Length::Px(size)))
                    .prop(StyleProp::Width(Length::Px(content_box.size.width)))
                    .into_class(),
            }
        };

        let dragging_attr = dragging;
        let context_for_attr = context.clone();
        let handle_for_attr = handle.clone();
        let drag_source_attr = Rc::clone(&drag_source);

        let context_for_down = context.clone();
        let handle_for_down = handle.clone();
        let dragging_down = dragging;
        let drag_start_pointer_down = Rc::clone(&drag_start_pointer);
        let drag_start_offset_down = Rc::clone(&drag_start_offset);
        let drag_source_down = Rc::clone(&drag_source);

        let context_for_drag = context.clone();
        let handle_for_drag = handle.clone();
        let dragging_drag = dragging;
        let drag_start_pointer_drag = Rc::clone(&drag_start_pointer);
        let drag_start_offset_drag = Rc::clone(&drag_start_offset);
        let drag_source_drag = Rc::clone(&drag_source);
        let track_node_for_drag = track_node;
        let orientation_for_drag = orientation;

        let dragging_end = dragging;
        let drag_source_dragend = Rc::clone(&drag_source);
        let drag_source_release = Rc::clone(&drag_source);

        let element = div()
            .attr("data-scroll-area-thumb", "")
            .attr("data-orientation", orientation_str)
            .attr("data-state", move || {
                let active = dragging_attr.get()
                    && context_for_attr.viewport_node().get().is_some()
                    && drag_source_attr
                        .borrow()
                        .is_some_and(|source| handle_for_attr.pointer_capture() == Some(source));
                Some(String::from(if active { "dragging" } else { "idle" }))
            })
            .class(position_class)
            .on(Event::Press, move |cx: &mut EventCtx<'_>| {
                // Only primary mouse button and touch/pen start a drag.
                if let InputEvent::Pointer(pointer) = cx.input() {
                    let allowed = match pointer.kind {
                        PointerKind::Mouse => {
                            pointer.button.is_none()
                                || matches!(pointer.button, Some(MouseButton::Left))
                        }
                        PointerKind::Touch | PointerKind::Pen => true,
                    };
                    if !allowed {
                        return;
                    }
                }
                if handle_for_down.is_scroll_locked() {
                    return;
                }
                let Some(metrics_sig) = context_for_down.metrics().try_get_untracked().flatten()
                else {
                    return;
                };
                let Some(start_offset) = metrics_sig.try_get_untracked().map(|m| m.offset) else {
                    return;
                };
                *drag_source_down.borrow_mut() = Some(cx.current_target());
                dragging_down.set(true);
                if let Some(pos) = cx.pointer_position() {
                    *drag_start_pointer_down.borrow_mut() = pos;
                }
                *drag_start_offset_down.borrow_mut() = start_offset;
                cx.capture_pointer();
                cx.prevent_default();
            })
            .on(Event::Drag, move |cx: &mut EventCtx<'_>| {
                if !dragging_drag.get_untracked() {
                    return;
                }
                // Losing pointer capture ends the drag instead of leaving a
                // stuck dragging state.
                let source = *drag_source_drag.borrow();
                if source.is_none() || handle_for_drag.pointer_capture() != source {
                    dragging_drag.set(false);
                    return;
                }
                if handle_for_drag.is_scroll_locked() {
                    return;
                }
                let Some(pos) = cx.pointer_position() else {
                    return;
                };
                let Some(viewport) = context_for_drag
                    .viewport_node()
                    .try_get_untracked()
                    .flatten()
                else {
                    dragging_drag.set(false);
                    cx.release_pointer();
                    return;
                };
                if handle_for_drag.bounds(viewport).is_none() {
                    dragging_drag.set(false);
                    cx.release_pointer();
                    return;
                }
                let Some(metrics_sig) = context_for_drag.metrics().try_get_untracked().flatten()
                else {
                    dragging_drag.set(false);
                    return;
                };
                let Some(m) = metrics_sig.try_get_untracked() else {
                    return;
                };
                let track_len = {
                    let Some(track_node) = track_node_for_drag.get_untracked() else {
                        return;
                    };
                    let Some(content_box) = handle_for_drag.content_box(track_node) else {
                        dragging_drag.set(false);
                        return;
                    };
                    match orientation_for_drag {
                        ScrollbarOrientation::Horizontal => content_box.size.width,
                        ScrollbarOrientation::Vertical => content_box.size.height,
                    }
                };
                let (_thumb_pos, thumb_size) = thumb_geometry(&m, orientation_for_drag, track_len);
                let scrollable_track = track_len - thumb_size;
                if scrollable_track <= 0.0 {
                    return;
                }
                let start = *drag_start_pointer_drag.borrow();
                let start_offset = *drag_start_offset_drag.borrow();
                let delta = pos - start;
                let max = m.max_offset();
                let new_offset = match orientation_for_drag {
                    ScrollbarOrientation::Horizontal => Point::new(
                        start_offset.x + delta.x * max.x / scrollable_track,
                        m.offset.y,
                    ),
                    ScrollbarOrientation::Vertical => Point::new(
                        m.offset.x,
                        start_offset.y + delta.y * max.y / scrollable_track,
                    ),
                };
                let clamped = Point::new(
                    new_offset.x.clamp(0.0, max.x),
                    new_offset.y.clamp(0.0, max.y),
                );
                handle_for_drag.scroll_to(viewport, clamped);
                cx.prevent_default();
            })
            .on(Event::DragEnd, move |cx: &mut EventCtx<'_>| {
                dragging_end.set(false);
                *drag_source_dragend.borrow_mut() = None;
                cx.release_pointer();
            })
            .on(Event::Release, move |_cx: &mut EventCtx<'_>| {
                dragging_end.set(false);
                *drag_source_release.borrow_mut() = None;
            });
        let element = match self.class {
            Some(class) => element.class(class),
            None => element,
        };
        element.mount(cx)
    }
}
