//! Scroll state and limits for scrollable containers.

use crate::geom::{Point, Rect, Size};

/// Axis along which a scroll container can scroll.
///
/// # Example
///
/// ```rust
/// use rui_core::scroll::ScrollAxis;
///
/// assert_ne!(ScrollAxis::Horizontal, ScrollAxis::Vertical);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScrollAxis {
    /// Horizontal scrolling along the x axis.
    Horizontal,
    /// Vertical scrolling along the y axis.
    Vertical,
}

/// Result of applying a scroll delta to a scroll container.
///
/// The consumed delta is applied to the container's offset; the remaining
/// delta is passed to the parent scroll container for scroll chaining.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_core::scroll::ScrollApply;
///
/// let result = ScrollApply {
///     consumed: Point::new(0.0, 40.0),
///     remaining: Point::new(0.0, 10.0),
/// };
/// assert_eq!(result.remaining.y, 10.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollApply {
    /// Portion of the delta that was applied to this container.
    pub consumed: Point,
    /// Portion of the delta that was not consumed and chains to the parent.
    pub remaining: Point,
}

/// Computes how much of `delta` a scroll container with the given metrics
/// consumes, returning the applied and remaining portions.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Size};
/// use rui_core::scroll::apply_scroll_delta;
///
/// let viewport = Size::new(100.0, 100.0);
/// let content = Size::new(100.0, 200.0);
/// let offset = Point::new(0.0, 90.0);
/// let result = apply_scroll_delta(offset, viewport, content, Point::new(0.0, 20.0));
/// assert_eq!(result.consumed.y, 10.0);
/// assert_eq!(result.remaining.y, 10.0);
/// ```
pub fn apply_scroll_delta(
    offset: Point,
    viewport: Size,
    content: Size,
    delta: Point,
) -> ScrollApply {
    let max_x = (content.width - viewport.width).max(0.0);
    let max_y = (content.height - viewport.height).max(0.0);
    let new_x = (offset.x + delta.x).clamp(0.0, max_x);
    let new_y = (offset.y + delta.y).clamp(0.0, max_y);
    ScrollApply {
        consumed: Point::new(new_x - offset.x, new_y - offset.y),
        remaining: Point::new(delta.x - (new_x - offset.x), delta.y - (new_y - offset.y)),
    }
}

/// Computes the scroll offset adjustment needed to bring `target` into view
/// within a scroll container whose viewport starts at `viewport_origin`.
///
/// Returns the delta to add to the current scroll offset. A zero delta means
/// the target is already fully visible.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Rect, Size};
/// use rui_core::scroll::scroll_into_view_delta;
///
/// let viewport = Rect::from_origin_size(Point::new(0.0, 0.0), Size::new(100.0, 100.0));
/// let target = Rect::from_origin_size(Point::new(0.0, 150.0), Size::new(100.0, 20.0));
/// let delta = scroll_into_view_delta(viewport, target, Point::ZERO);
/// assert!(delta.y > 0.0);
/// ```
pub fn scroll_into_view_delta(viewport: Rect, target: Rect, current_offset: Point) -> Point {
    // Target position relative to the viewport's content origin.
    let target_in_content = Point::new(
        target.origin.x - viewport.origin.x + current_offset.x,
        target.origin.y - viewport.origin.y + current_offset.y,
    );
    let mut delta = Point::ZERO;
    // Horizontal: align the nearest edge.
    if target_in_content.x < current_offset.x {
        delta.x = target_in_content.x - current_offset.x;
    } else if target_in_content.x + target.size.width > current_offset.x + viewport.size.width {
        delta.x = target_in_content.x + target.size.width - current_offset.x - viewport.size.width;
    }
    // Vertical: align the nearest edge.
    if target_in_content.y < current_offset.y {
        delta.y = target_in_content.y - current_offset.y;
    } else if target_in_content.y + target.size.height > current_offset.y + viewport.size.height {
        delta.y =
            target_in_content.y + target.size.height - current_offset.y - viewport.size.height;
    }
    delta
}

/// Keyed scroll state for one scroll container.
///
/// Offsets are stored in logical pixels and always clamped to the scrollable range.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Size};
/// use rui_core::scroll::ScrollState;
///
/// let mut scroll = ScrollState::new(Size::new(300.0, 200.0), Size::new(300.0, 600.0));
/// scroll.scroll_by(Point::new(0.0, 100.0));
/// assert_eq!(scroll.offset, Point::new(0.0, 100.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollState {
    /// Scroll offset from the content origin.
    pub offset: Point,
    /// Visible viewport size.
    pub viewport: Size,
    /// Size of the scrollable content.
    pub content: Size,
}

impl ScrollState {
    /// Creates a scroll state at offset zero.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::scroll::ScrollState;
    ///
    /// let state = ScrollState::new(Size::new(100.0, 100.0), Size::new(100.0, 200.0));
    /// assert_eq!(state.offset, Point::ZERO);
    /// ```
    pub const fn new(viewport: Size, content: Size) -> Self {
        Self {
            offset: Point::ZERO,
            viewport,
            content,
        }
    }

    /// Maximum scroll offset per axis.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::scroll::ScrollState;
    ///
    /// let state = ScrollState::new(Size::new(300.0, 200.0), Size::new(500.0, 600.0));
    /// assert_eq!(state.max_offset(), Point::new(200.0, 400.0));
    /// ```
    pub fn max_offset(&self) -> Point {
        Point::new(
            (self.content.width - self.viewport.width).max(0.0),
            (self.content.height - self.viewport.height).max(0.0),
        )
    }

    /// Clamps the offset to the valid ranges.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::scroll::ScrollState;
    ///
    /// let mut state = ScrollState::new(Size::new(100.0, 100.0), Size::new(100.0, 150.0));
    /// state.set_offset(Point::new(0.0, 500.0));
    /// assert_eq!(state.offset.y, 50.0);
    /// ```
    pub fn set_offset(&mut self, offset: Point) {
        let max = self.max_offset();
        self.offset = Point::new(offset.x.clamp(0.0, max.x), offset.y.clamp(0.0, max.y));
    }

    /// Adds `delta` to the offset and clamps the result.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::scroll::ScrollState;
    ///
    /// let mut state = ScrollState::new(Size::new(100.0, 100.0), Size::new(100.0, 200.0));
    /// state.scroll_by(Point::new(0.0, -20.0));
    /// assert_eq!(state.offset.y, 0.0);
    /// ```
    pub fn scroll_by(&mut self, delta: Point) {
        self.set_offset(self.offset + delta);
    }

    /// Updates viewport and content sizes while keeping the offset clamped.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::scroll::ScrollState;
    ///
    /// let mut state = ScrollState::new(Size::new(100.0, 100.0), Size::new(100.0, 300.0));
    /// state.set_offset(Point::new(0.0, 150.0));
    /// state.set_metrics(Size::new(100.0, 100.0), Size::new(100.0, 100.0));
    /// assert_eq!(state.offset, Point::ZERO);
    /// ```
    pub fn set_metrics(&mut self, viewport: Size, content: Size) {
        self.viewport = viewport;
        self.content = content;
        self.set_offset(self.offset);
    }
}

/// Snapshot of a scroll container's metrics, published as a reactive signal
/// after each layout pass. Consumed by primitives such as ScrollArea and
/// VirtualList to react to scrolling and resizing without polling.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Size};
/// use rui_core::scroll::ScrollMetrics;
///
/// let metrics = ScrollMetrics {
///     offset: Point::new(0.0, 50.0),
///     viewport: Size::new(200.0, 100.0),
///     content: Size::new(200.0, 500.0),
/// };
/// assert_eq!(metrics.max_offset(), Point::new(0.0, 400.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMetrics {
    /// Current scroll offset in logical pixels.
    pub offset: Point,
    /// Visible viewport size (padding box).
    pub viewport: Size,
    /// Total scrollable content size (from padding-box origin, including padding).
    pub content: Size,
}

impl ScrollMetrics {
    /// Maximum scroll offset per axis.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::scroll::ScrollMetrics;
    ///
    /// let metrics = ScrollMetrics {
    ///     offset: Point::ZERO,
    ///     viewport: Size::new(100.0, 100.0),
    ///     content: Size::new(300.0, 500.0),
    /// };
    /// assert_eq!(metrics.max_offset(), Point::new(200.0, 400.0));
    /// ```
    pub fn max_offset(&self) -> Point {
        Point::new(
            (self.content.width - self.viewport.width).max(0.0),
            (self.content.height - self.viewport.height).max(0.0),
        )
    }
}
