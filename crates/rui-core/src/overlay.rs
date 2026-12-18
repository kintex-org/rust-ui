//! Overlay stacking and anchor positioning helpers.

use std::borrow::Cow;

use crate::geom::{Point, Rect, Size};
use crate::reactive::{Callback, IntoCallback, IntoProp, Prop, Signal};
use crate::tree::{BuildCx, NodeId};
use crate::view::{Children, NodeRef, View};
use rui_style::{
    Class, Condition, Length, PointerEvents, Position as CssPosition, Prop as StyleProp, StyleDecl,
};

/// Identifier of an open overlay layer.
///
/// ```rust
/// use rui_core::overlay::OverlayId;
///
/// let id = OverlayId(1);
/// assert_eq!(id.0, 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OverlayId(pub u64);

/// Stacking priority of an overlay layer.
///
/// Normal layers participate in the dismissal stack, the modal background
/// lock, and the accessibility tree below the top modal. Notification layers
/// are painted above every normal layer, remain clickable and visible to
/// assistive technology while a modal is open, and are not part of the
/// dismissal stack.
///
/// # Example
///
/// ```rust
/// use rui_core::overlay::OverlayPriority;
///
/// assert_eq!(OverlayPriority::default(), OverlayPriority::Normal);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OverlayPriority {
    /// Regular layer in the dismissal stack and modal blocking rules.
    #[default]
    Normal,
    /// Toast-like layer above all normal layers, outside the dismissal stack.
    Notification,
}

/// Preferred side of an anchor.
///
/// ```rust
/// use rui_core::overlay::Side;
///
/// assert_eq!(Side::default(), Side::Bottom);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Side {
    /// Above the anchor.
    Top,
    /// Right of the anchor.
    Right,
    /// Below the anchor.
    #[default]
    Bottom,
    /// Left of the anchor.
    Left,
}

impl Side {
    /// Returns the side opposite to this one.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Side;
    /// assert_eq!(Side::Top.opposite(), Side::Bottom);
    /// assert_eq!(Side::Left.opposite(), Side::Right);
    /// ```
    pub const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Right => Self::Left,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
        }
    }

    /// Returns the lower-case name used for the data-side attribute.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Side;
    /// assert_eq!(Side::Bottom.as_str(), "bottom");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }
}

/// Alignment along the anchor edge.
///
/// ```rust
/// use rui_core::overlay::Align;
///
/// assert_eq!(Align::default(), Align::Start);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    /// Align to the start edge.
    #[default]
    Start,
    /// Center on the edge.
    Center,
    /// Align to the end edge.
    End,
}

impl Align {
    /// Returns the lower-case name used for the data-align attribute.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Align;
    /// assert_eq!(Align::Start.as_str(), "start");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }
}

/// Placement of an overlay relative to its anchor.
///
/// ```rust
/// use rui_core::overlay::{Align, Placement, Side};
///
/// let placement = Placement { side: Side::Top, align: Align::End, offset: 4.0 };
/// assert_eq!(placement.side, Side::Top);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Placement {
    /// Preferred side of the anchor.
    pub side: Side,
    /// Alignment along the anchor edge.
    pub align: Align,
    /// Gap between anchor and overlay in logical pixels.
    pub offset: f32,
}

/// Options for opening an overlay.
///
/// ```rust
/// use rui_core::overlay::OverlayOptions;
///
/// let options = OverlayOptions::default();
/// assert!(!options.modal);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayOptions {
    /// Placement relative to the anchor; ignored for centered overlays without an anchor.
    pub placement: Placement,
    /// Whether the overlay blocks interaction and traps focus.
    pub modal: bool,
    /// Whether Escape dismisses the overlay.
    pub dismiss_on_escape: bool,
    /// Whether a pointer press outside dismisses the overlay.
    pub dismiss_on_outside_pointer: bool,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self {
            placement: Placement::default(),
            modal: false,
            dismiss_on_escape: true,
            dismiss_on_outside_pointer: true,
        }
    }
}

/// One open overlay layer.
///
/// ```rust
/// use rui_core::geom::Rect;
/// use rui_core::overlay::{Overlay, OverlayId, OverlayOptions};
///
/// let overlay = Overlay::new(OverlayId(1), Some(Rect::new(10.0, 10.0, 80.0, 32.0)), OverlayOptions::default());
/// assert_eq!(overlay.id, OverlayId(1));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlay {
    /// Overlay identifier.
    pub id: OverlayId,
    /// Anchor rectangle in window coordinates, if anchored.
    pub anchor: Option<Rect>,
    /// Positioning and dismissal options.
    pub options: OverlayOptions,
}

impl Overlay {
    /// Creates an overlay entry.
    ///
    /// ```rust
    /// use rui_core::overlay::{Overlay, OverlayId, OverlayOptions};
    ///
    /// let overlay = Overlay::new(OverlayId(2), None, OverlayOptions::default());
    /// assert!(overlay.anchor.is_none());
    /// ```
    pub const fn new(id: OverlayId, anchor: Option<Rect>, options: OverlayOptions) -> Self {
        Self {
            id,
            anchor,
            options,
        }
    }
}

/// Stack of open overlays in paint and hit-test order.
///
/// # Example
///
/// ```rust
/// use rui_core::overlay::OverlayStack;
///
/// let mut stack = OverlayStack::new();
/// let id = stack.open(None, Default::default());
/// assert!(stack.top_modal().is_none());
/// assert!(stack.remove(id).is_some());
/// ```
#[derive(Clone, Debug, Default)]
pub struct OverlayStack {
    entries: Vec<Overlay>,
    next_id: u64,
}

impl OverlayStack {
    /// Creates an empty overlay stack.
    ///
    /// ```rust
    /// use rui_core::overlay::OverlayStack;
    ///
    /// assert!(OverlayStack::new().is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a new overlay on top of the stack.
    ///
    /// ```rust
    /// use rui_core::overlay::{OverlayOptions, OverlayStack};
    ///
    /// let mut stack = OverlayStack::new();
    /// let _id = stack.open(None, OverlayOptions::default());
    /// assert_eq!(stack.len(), 1);
    /// ```
    pub fn open(&mut self, anchor: Option<Rect>, options: OverlayOptions) -> OverlayId {
        self.next_id += 1;
        let id = OverlayId(self.next_id);
        self.entries.push(Overlay::new(id, anchor, options));
        id
    }

    /// Removes an overlay by identifier.
    ///
    /// ```rust
    /// use rui_core::overlay::{OverlayOptions, OverlayStack};
    ///
    /// let mut stack = OverlayStack::new();
    /// let id = stack.open(None, OverlayOptions::default());
    /// assert!(stack.remove(id).is_some());
    /// assert!(stack.is_empty());
    /// ```
    pub fn remove(&mut self, id: OverlayId) -> Option<Overlay> {
        let index = self.entries.iter().position(|entry| entry.id == id)?;
        Some(self.entries.remove(index))
    }

    /// Returns the topmost overlay.
    ///
    /// ```rust
    /// use rui_core::overlay::OverlayStack;
    ///
    /// assert!(OverlayStack::new().top().is_none());
    /// ```
    pub fn top(&self) -> Option<&Overlay> {
        self.entries.last()
    }

    /// Returns the topmost modal overlay, if any.
    ///
    /// ```rust
    /// use rui_core::overlay::{OverlayOptions, OverlayStack};
    ///
    /// let mut stack = OverlayStack::new();
    /// let options = OverlayOptions { modal: true, ..OverlayOptions::default() };
    /// stack.open(None, options);
    /// assert!(stack.top_modal().is_some());
    /// ```
    pub fn top_modal(&self) -> Option<&Overlay> {
        self.entries.iter().rev().find(|entry| entry.options.modal)
    }

    /// Returns the number of open overlays.
    ///
    /// ```rust
    /// use rui_core::overlay::OverlayStack;
    ///
    /// assert_eq!(OverlayStack::new().len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether the stack is empty.
    ///
    /// ```rust
    /// use rui_core::overlay::OverlayStack;
    ///
    /// assert!(OverlayStack::new().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns all overlays from bottom to top.
    ///
    /// ```rust
    /// use rui_core::overlay::OverlayStack;
    ///
    /// assert!(OverlayStack::new().entries().is_empty());
    /// ```
    pub fn entries(&self) -> &[Overlay] {
        &self.entries
    }
}

/// Positions an overlay of `size` next to `anchor`, flipping and shifting to stay inside
/// the viewport.
///
/// ```rust
/// use rui_core::geom::{Rect, Size};
/// use rui_core::overlay::{position_overlay, Placement, Side};
///
/// let anchor = Rect::new(100.0, 100.0, 80.0, 32.0);
/// let rect = position_overlay(anchor, Size::new(120.0, 40.0), Placement { side: Side::Bottom, ..Placement::default() }, Size::new(800.0, 600.0));
/// assert_eq!(rect.origin.y, 132.0);
/// ```
pub fn position_overlay(anchor: Rect, size: Size, placement: Placement, viewport: Size) -> Rect {
    let mut side = placement.side;
    let gap = placement.offset;
    let mut origin = match side {
        Side::Top => Point::new(
            align_x(anchor, size.width, placement.align),
            anchor.top() - size.height - gap,
        ),
        Side::Bottom => Point::new(
            align_x(anchor, size.width, placement.align),
            anchor.bottom() + gap,
        ),
        Side::Left => Point::new(
            anchor.left() - size.width - gap,
            align_y(anchor, size.height, placement.align),
        ),
        Side::Right => Point::new(
            anchor.right() + gap,
            align_y(anchor, size.height, placement.align),
        ),
    };
    let flipped = match side {
        Side::Top => origin.y < 0.0 && anchor.bottom() + gap + size.height <= viewport.height,
        Side::Bottom => {
            origin.y + size.height > viewport.height && anchor.top() - gap - size.height >= 0.0
        }
        Side::Left => origin.x < 0.0 && anchor.right() + gap + size.width <= viewport.width,
        Side::Right => {
            origin.x + size.width > viewport.width && anchor.left() - gap - size.width >= 0.0
        }
    };
    if flipped {
        side = match side {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        };
        origin = match side {
            Side::Top => Point::new(
                align_x(anchor, size.width, placement.align),
                anchor.top() - size.height - gap,
            ),
            Side::Bottom => Point::new(
                align_x(anchor, size.width, placement.align),
                anchor.bottom() + gap,
            ),
            Side::Left => Point::new(
                anchor.left() - size.width - gap,
                align_y(anchor, size.height, placement.align),
            ),
            Side::Right => Point::new(
                anchor.right() + gap,
                align_y(anchor, size.height, placement.align),
            ),
        };
    }
    let max_x = (viewport.width - size.width).max(0.0);
    let max_y = (viewport.height - size.height).max(0.0);
    let clamped = Point::new(origin.x.clamp(0.0, max_x), origin.y.clamp(0.0, max_y));
    Rect::from_origin_size(clamped, size)
}

fn align_x(anchor: Rect, width: f32, align: Align) -> f32 {
    match align {
        Align::Start => anchor.left(),
        Align::Center => anchor.center().x - width * 0.5,
        Align::End => anchor.right() - width,
    }
}

fn align_y(anchor: Rect, height: f32, align: Align) -> f32 {
    match align {
        Align::Start => anchor.top(),
        Align::Center => anchor.center().y - height * 0.5,
        Align::End => anchor.bottom() - height,
    }
}

/// Anchor geometry for overlay positioning.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Rect};
/// use rui_core::overlay::Anchor;
///
/// let anchor = Anchor::Rect(Rect::new(10.0, 20.0, 80.0, 30.0));
/// assert_eq!(anchor.bounds().origin, Point::new(10.0, 20.0));
/// let point = Anchor::Point(Point::new(50.0, 60.0));
/// assert_eq!(point.bounds().size.width, 0.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// Rectangular anchor in window coordinates.
    Rect(Rect),
    /// Point anchor with zero size.
    Point(Point),
}

impl Anchor {
    /// Returns the anchor bounds; a point anchor has zero size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Size};
    /// use rui_core::overlay::Anchor;
    ///
    /// let bounds = Anchor::Point(Point::new(5.0, 7.0)).bounds();
    /// assert_eq!(bounds.size, Size::ZERO);
    /// ```
    pub fn bounds(self) -> Rect {
        match self {
            Self::Rect(rect) => rect,
            Self::Point(point) => Rect::from_origin_size(point, Size::ZERO),
        }
    }
}

/// Options for anchored overlay positioning.
///
/// # Example
///
/// ```rust
/// use rui_core::overlay::PositionOptions;
///
/// let options = PositionOptions::default();
/// assert!(options.flip);
/// assert!(options.shift);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionOptions {
    /// Preferred side, alignment, and gap.
    pub placement: Placement,
    /// Flip to the opposite side when the preferred side lacks space.
    pub flip: bool,
    /// Shift along the cross axis to stay inside the viewport padding.
    pub shift: bool,
    /// Minimum gap to every viewport edge in logical pixels.
    pub padding: f32,
    /// Optional arrow box size in logical pixels.
    pub arrow: Option<Size>,
    /// Make the overlay at least as wide as its anchor, like a select list.
    pub match_anchor_width: bool,
}

impl Default for PositionOptions {
    fn default() -> Self {
        Self {
            placement: Placement::default(),
            flip: true,
            shift: true,
            padding: 0.0,
            arrow: None,
            match_anchor_width: false,
        }
    }
}

impl PositionOptions {
    /// Creates options with the given placement and default flip/shift.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{Placement, PositionOptions};
    ///
    /// let options = PositionOptions::new(Placement::default());
    /// assert!(options.flip);
    /// ```
    pub fn new(placement: Placement) -> Self {
        Self {
            placement,
            ..Self::default()
        }
    }

    /// Enables or disables flipping.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::PositionOptions;
    ///
    /// assert!(!PositionOptions::default().with_flip(false).flip);
    /// ```
    pub const fn with_flip(mut self, flip: bool) -> Self {
        self.flip = flip;
        self
    }

    /// Enables or disables shifting.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::PositionOptions;
    ///
    /// assert!(!PositionOptions::default().with_shift(false).shift);
    /// ```
    pub const fn with_shift(mut self, shift: bool) -> Self {
        self.shift = shift;
        self
    }

    /// Sets the viewport padding in logical pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::PositionOptions;
    ///
    /// assert_eq!(PositionOptions::default().with_padding(8.0).padding, 8.0);
    /// ```
    pub const fn with_padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// Sets the arrow box size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::overlay::PositionOptions;
    ///
    /// let options = PositionOptions::default().with_arrow(Size::new(10.0, 6.0));
    /// assert_eq!(options.arrow, Some(Size::new(10.0, 6.0)));
    /// ```
    pub const fn with_arrow(mut self, arrow: Size) -> Self {
        self.arrow = Some(arrow);
        self
    }

    /// Makes the overlay at least as wide as its anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::PositionOptions;
    ///
    /// let options = PositionOptions::default().with_match_anchor_width(true);
    /// assert!(options.match_anchor_width);
    /// ```
    pub const fn with_match_anchor_width(mut self, matched: bool) -> Self {
        self.match_anchor_width = matched;
        self
    }
}

/// Position of an arrow inside a positioned overlay.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Rect, Size};
/// use rui_core::overlay::{Anchor, PositionOptions, Side, compute_position};
///
/// let placed = compute_position(
///     Anchor::Rect(Rect::new(100.0, 100.0, 80.0, 32.0)),
///     Size::new(120.0, 40.0),
///     &PositionOptions::default().with_arrow(Size::new(10.0, 6.0)),
///     Size::new(400.0, 300.0),
/// );
/// let arrow = placed.arrow.expect("arrow placement");
/// assert_eq!(arrow.side, Side::Top);
/// assert_eq!(arrow.rect, Rect::new(135.0, 132.0, 10.0, 6.0));
/// assert_eq!(arrow.center, Point::new(140.0, 135.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowPlacement {
    /// Edge of the overlay content the arrow sits on, opposite the placement side.
    pub side: Side,
    /// Arrow box in window coordinates.
    pub rect: Rect,
    /// Center of the arrow box.
    pub center: Point,
}

/// Result of anchored position computation.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Size;
/// use rui_core::overlay::{Anchor, PositionOptions, compute_position};
///
/// let result = compute_position(
///     Anchor::Point(rui_core::geom::Point::new(100.0, 100.0)),
///     Size::new(80.0, 40.0),
///     &PositionOptions::default(),
///     Size::new(400.0, 300.0),
/// );
/// assert_eq!(result.rect.origin.y, 100.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionResult {
    /// Final overlay rectangle in window coordinates.
    pub rect: Rect,
    /// Resolved side after optional flipping.
    pub side: Side,
    /// Alignment along the cross axis.
    pub align: Align,
    /// Whether the overlay flipped to the opposite side.
    pub flipped: bool,
    /// Whether the overlay was shifted along the cross axis.
    pub shifted: bool,
    /// Arrow placement, when an arrow was requested.
    pub arrow: Option<ArrowPlacement>,
    /// Maximum size available on the resolved side.
    pub max_size: Size,
    /// Size of the anchor, so a list can be at least as wide as its trigger.
    pub anchor_size: Size,
}

/// Computes the overlay position for an anchor, size, options, and viewport.
///
/// The function is pure: it considers the anchor geometry, desired size,
/// flip and shift flags, padding, and arrow configuration and returns the final
/// rect, resolved side, alignment, flip/shift flags, maximum size, and arrow.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Rect, Size};
/// use rui_core::overlay::{Anchor, Placement, PositionOptions, Side, compute_position};
///
/// let anchor = Anchor::Rect(Rect::new(100.0, 100.0, 80.0, 32.0));
/// let options = PositionOptions::new(Placement { side: Side::Bottom, ..Placement::default() });
/// let placed = compute_position(anchor, Size::new(120.0, 40.0), &options, Size::new(800.0, 600.0));
/// assert_eq!(placed.rect.origin.y, 132.0);
/// assert_eq!(placed.side, Side::Bottom);
/// ```
pub fn compute_position(
    anchor: Anchor,
    size: Size,
    options: &PositionOptions,
    viewport: Size,
) -> PositionResult {
    let anchor_rect = anchor.bounds();
    let placement = options.placement;
    let gap = placement.offset;
    let padding = options.padding.max(0.0);
    let inner_width = (viewport.width - 2.0 * padding).max(0.0);
    let inner_height = (viewport.height - 2.0 * padding).max(0.0);
    let space_top = (anchor_rect.top() - padding - gap).max(0.0);
    let space_bottom = (viewport.height - padding - anchor_rect.bottom() - gap).max(0.0);
    let space_left = (anchor_rect.left() - padding - gap).max(0.0);
    let space_right = (viewport.width - padding - anchor_rect.right() - gap).max(0.0);
    let main_space = |side: Side| match side {
        Side::Top => space_top,
        Side::Bottom => space_bottom,
        Side::Left => space_left,
        Side::Right => space_right,
    };
    let wanted = size.width.max(0.0);
    let wanted_height = size.height.max(0.0);
    let fits = |side: Side| match side {
        Side::Top | Side::Bottom => wanted_height <= main_space(side) + 0.001,
        Side::Left | Side::Right => wanted <= main_space(side) + 0.001,
    };
    let preferred = placement.side;
    let mut side = preferred;
    let mut flipped = false;
    if options.flip && !fits(preferred) {
        let opposite = preferred.opposite();
        if fits(opposite) || main_space(opposite) > main_space(preferred) {
            side = opposite;
            flipped = true;
        }
    }
    let available_main = main_space(side);
    let (max_width, max_height) = match side {
        Side::Top | Side::Bottom => (inner_width, available_main.min(inner_height)),
        Side::Left | Side::Right => (available_main.min(inner_width), inner_height),
    };
    let effective_width = wanted.min(max_width);
    let effective_height = wanted_height.min(max_height);
    let effective_size = Size::new(effective_width, effective_height);
    let mut origin = match side {
        Side::Top => Point::new(
            align_x(anchor_rect, effective_width, placement.align),
            anchor_rect.top() - gap - effective_height,
        ),
        Side::Bottom => Point::new(
            align_x(anchor_rect, effective_width, placement.align),
            anchor_rect.bottom() + gap,
        ),
        Side::Left => Point::new(
            anchor_rect.left() - gap - effective_width,
            align_y(anchor_rect, effective_height, placement.align),
        ),
        Side::Right => Point::new(
            anchor_rect.right() + gap,
            align_y(anchor_rect, effective_height, placement.align),
        ),
    };
    let min_x = padding;
    let max_x = (viewport.width - padding - effective_width).max(min_x);
    let min_y = padding;
    let max_y = (viewport.height - padding - effective_height).max(min_y);
    let mut shifted = false;
    if options.shift {
        match side {
            Side::Top | Side::Bottom => {
                let clamped = origin.x.clamp(min_x, max_x);
                if clamped != origin.x {
                    origin.x = clamped;
                    shifted = true;
                }
            }
            Side::Left | Side::Right => {
                let clamped = origin.y.clamp(min_y, max_y);
                if clamped != origin.y {
                    origin.y = clamped;
                    shifted = true;
                }
            }
        }
    }
    let rect = Rect::from_origin_size(origin, effective_size);
    let arrow = options
        .arrow
        .map(|arrow_size| compute_arrow(rect, anchor_rect, side, arrow_size));
    PositionResult {
        rect,
        side,
        align: placement.align,
        flipped,
        shifted,
        arrow,
        max_size: Size::new(max_width.max(0.0), max_height.max(0.0)),
        anchor_size: anchor_rect.size,
    }
}

fn compute_arrow(rect: Rect, anchor: Rect, side: Side, size: Size) -> ArrowPlacement {
    let width = size.width.max(0.0);
    let height = size.height.max(0.0);
    let max_x = (rect.right() - width).max(rect.left());
    let max_y = (rect.bottom() - height).max(rect.top());
    let (x, y) = match side {
        Side::Bottom => (
            (anchor.center().x - width * 0.5).clamp(rect.left(), max_x),
            rect.top(),
        ),
        Side::Top => (
            (anchor.center().x - width * 0.5).clamp(rect.left(), max_x),
            rect.bottom() - height,
        ),
        Side::Right => (
            rect.left(),
            (anchor.center().y - height * 0.5).clamp(rect.top(), max_y),
        ),
        Side::Left => (
            rect.right() - width,
            (anchor.center().y - height * 0.5).clamp(rect.top(), max_y),
        ),
    };
    let arrow_rect = Rect::from_origin_size(Point::new(x, y), Size::new(width, height));
    ArrowPlacement {
        side: side.opposite(),
        rect: arrow_rect,
        center: arrow_rect.center(),
    }
}

/// Reason an overlay layer was dismissed.
///
/// # Example
///
/// ```rust
/// use rui_core::overlay::DismissReason;
///
/// assert_eq!(DismissReason::Escape, DismissReason::Escape);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DismissReason {
    /// Escape was pressed while the layer was on top.
    Escape,
    /// A pointer press landed outside the layer content.
    OutsidePointer,
    /// Focus moved outside the layer content.
    FocusOutside,
    /// The layer was dismissed programmatically.
    Programmatic,
}

/// Dismiss configuration of an overlay layer.
///
/// # Example
///
/// ```rust
/// use rui_core::overlay::DismissConfig;
///
/// let config = DismissConfig::default();
/// assert!(config.on_escape);
/// ```
#[derive(Clone, Debug)]
pub struct DismissConfig {
    /// Whether Escape dismisses the layer.
    pub on_escape: bool,
    /// Whether a pointer press outside content dismisses the layer.
    pub on_outside_pointer: bool,
    /// Whether moving focus outside content dismisses the layer.
    pub on_focus_outside: bool,
    /// Callback invoked with the dismissal reason.
    pub on_dismiss: Option<Callback<DismissReason>>,
    /// Subtree roots whose pointer presses and focus do not count as outside.
    pub outside_ignore: Vec<NodeRef>,
}

impl Default for DismissConfig {
    fn default() -> Self {
        Self {
            on_escape: true,
            on_outside_pointer: true,
            on_focus_outside: true,
            on_dismiss: None,
            outside_ignore: Vec::new(),
        }
    }
}

/// Context provided to content mounted inside a portal.
///
/// # Example
///
/// ```rust
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// use rui_core::overlay::{OverlayContext, Portal};
/// use rui_core::reactive::use_context;
/// use rui_core::tree::{BuildCx, NodeId, UiTree};
/// use rui_core::view::{View, div};
///
/// struct Probe(Rc<Cell<Option<bool>>>);
///
/// impl View for Probe {
///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
///         let context = use_context::<OverlayContext>().expect("overlay context");
///         self.0.set(Some(context.modal()));
///         div().mount(cx)
///     }
/// }
///
/// let mut tree = UiTree::new();
/// let seen = Rc::new(Cell::new(None));
/// tree.mount_view(Portal::new().modal(true).child(Probe(seen.clone())));
/// assert_eq!(seen.get(), Some(true));
/// ```
#[derive(Clone, Debug)]
pub struct OverlayContext {
    id: OverlayId,
    modal: bool,
    position: Signal<Option<PositionResult>>,
}

impl OverlayContext {
    pub(crate) fn new(
        id: OverlayId,
        modal: bool,
        position: Signal<Option<PositionResult>>,
    ) -> Self {
        Self {
            id,
            modal,
            position,
        }
    }

    /// Returns the overlay identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use rui_core::overlay::{OverlayContext, OverlayId, Portal};
    /// use rui_core::reactive::use_context;
    /// use rui_core::tree::{BuildCx, NodeId, UiTree};
    /// use rui_core::view::{View, div};
    ///
    /// struct Probe(Rc<Cell<Option<OverlayId>>>);
    ///
    /// impl View for Probe {
    ///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
    ///         let context = use_context::<OverlayContext>().expect("overlay context");
    ///         self.0.set(Some(context.id()));
    ///         div().mount(cx)
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let seen = Rc::new(Cell::new(None));
    /// tree.mount_view(Portal::new().child(Probe(seen.clone())));
    /// assert_eq!(seen.get(), Some(OverlayId(1)));
    /// ```
    pub fn id(&self) -> OverlayId {
        self.id
    }

    /// Returns whether the layer is modal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use rui_core::overlay::{OverlayContext, Portal};
    /// use rui_core::reactive::use_context;
    /// use rui_core::tree::{BuildCx, NodeId, UiTree};
    /// use rui_core::view::{View, div};
    ///
    /// struct Probe(Rc<Cell<Option<bool>>>);
    ///
    /// impl View for Probe {
    ///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
    ///         let context = use_context::<OverlayContext>().expect("overlay context");
    ///         self.0.set(Some(context.modal()));
    ///         div().mount(cx)
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let seen = Rc::new(Cell::new(None));
    /// tree.mount_view(Portal::new().modal(true).child(Probe(seen.clone())));
    /// assert_eq!(seen.get(), Some(true));
    /// ```
    pub fn modal(&self) -> bool {
        self.modal
    }

    /// Returns the current overlay position, if placement ran.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use rui_core::overlay::{OverlayContext, Portal};
    /// use rui_core::reactive::use_context;
    /// use rui_core::tree::{BuildCx, NodeId, UiTree};
    /// use rui_core::view::{View, div};
    ///
    /// struct Probe(Rc<Cell<Option<bool>>>);
    ///
    /// impl View for Probe {
    ///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
    ///         let context = use_context::<OverlayContext>().expect("overlay context");
    ///         self.0.set(Some(context.position().is_none()));
    ///         div().mount(cx)
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let seen = Rc::new(Cell::new(None));
    /// tree.mount_view(Portal::new().child(Probe(seen.clone())));
    /// assert_eq!(seen.get(), Some(true));
    /// ```
    pub fn position(&self) -> Option<PositionResult> {
        self.position.get()
    }

    /// Returns the reactive position signal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use rui_core::overlay::{OverlayContext, Portal};
    /// use rui_core::reactive::use_context;
    /// use rui_core::tree::{BuildCx, NodeId, UiTree};
    /// use rui_core::view::{View, div};
    ///
    /// struct Probe(Rc<Cell<Option<bool>>>);
    ///
    /// impl View for Probe {
    ///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
    ///         let context = use_context::<OverlayContext>().expect("overlay context");
    ///         self.0.set(Some(context.position_signal().get().is_none()));
    ///         div().mount(cx)
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let seen = Rc::new(Cell::new(None));
    /// tree.mount_view(Portal::new().child(Probe(seen.clone())));
    /// assert_eq!(seen.get(), Some(true));
    /// ```
    pub fn position_signal(&self) -> Signal<Option<PositionResult>> {
        self.position
    }

    /// Returns the current arrow placement, if an arrow was requested.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::cell::Cell;
    /// use std::rc::Rc;
    ///
    /// use rui_core::overlay::{OverlayContext, Portal};
    /// use rui_core::reactive::use_context;
    /// use rui_core::tree::{BuildCx, NodeId, UiTree};
    /// use rui_core::view::{View, div};
    ///
    /// struct Probe(Rc<Cell<Option<bool>>>);
    ///
    /// impl View for Probe {
    ///     fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
    ///         let context = use_context::<OverlayContext>().expect("overlay context");
    ///         self.0.set(Some(context.arrow().is_none()));
    ///         div().mount(cx)
    ///     }
    /// }
    ///
    /// let mut tree = UiTree::new();
    /// let seen = Rc::new(Cell::new(None));
    /// tree.mount_view(Portal::new().child(Probe(seen.clone())));
    /// assert_eq!(seen.get(), Some(true));
    /// ```
    pub fn arrow(&self) -> Option<ArrowPlacement> {
        self.position.get().and_then(|result| result.arrow)
    }
}

/// Anchor source configured on a portal.
///
/// # Example
///
/// ```rust
/// use rui_core::overlay::AnchorSource;
///
/// let _default = AnchorSource::default();
/// ```
#[derive(Clone, Debug, Default)]
pub enum AnchorSource {
    /// No anchor; the content is not positioned automatically.
    #[default]
    None,
    /// Fixed rectangle in window coordinates.
    Rect(Rect),
    /// Fixed point in window coordinates.
    Point(Point),
    /// Node identifier whose visual bounds anchor the overlay.
    Node(NodeId),
    /// Node reference whose visual bounds anchor the overlay.
    NodeRef(NodeRef),
}

impl From<Rect> for AnchorSource {
    fn from(value: Rect) -> Self {
        Self::Rect(value)
    }
}

impl From<Point> for AnchorSource {
    fn from(value: Point) -> Self {
        Self::Point(value)
    }
}

impl From<NodeId> for AnchorSource {
    fn from(value: NodeId) -> Self {
        Self::Node(value)
    }
}

impl From<NodeRef> for AnchorSource {
    fn from(value: NodeRef) -> Self {
        Self::NodeRef(value)
    }
}

/// Portal view that mounts its content on the window overlay layer.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::div;
/// use rui_core::overlay::Portal;
///
/// let mut tree = UiTree::new();
/// tree.mount_view(div().child(Portal::new().child(div())));
/// assert!(tree.overlay_root().is_some());
/// ```
pub struct Portal {
    children: Children,
    modal: bool,
    priority: OverlayPriority,
    anchor: AnchorSource,
    options: PositionOptions,
    dismiss: DismissConfig,
    class: Prop<Class>,
    attrs: Vec<crate::tree::AttributeBinding>,
    test_id: Option<String>,
    role: Option<crate::access::AccessRole>,
    trap_focus: Option<bool>,
    restore_focus: Option<bool>,
    auto_focus: Option<bool>,
}

impl Default for Portal {
    fn default() -> Self {
        Self::new()
    }
}

impl Portal {
    /// Creates a portal with no content, not modal, and no anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// let _portal = rui_core::overlay::Portal::new();
    /// ```
    pub fn new() -> Self {
        Self {
            children: Children::new(),
            modal: false,
            priority: OverlayPriority::Normal,
            anchor: AnchorSource::None,
            options: PositionOptions::default(),
            dismiss: DismissConfig::default(),
            class: Prop::Value(Class::EMPTY),
            attrs: Vec::new(),
            test_id: None,
            role: None,
            trap_focus: None,
            restore_focus: None,
            auto_focus: None,
        }
    }

    /// Appends one child view.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// let _portal = rui_core::overlay::Portal::new().child(div());
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        self.children = self.children.child(child);
        self
    }

    /// Sets the children collection.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// let _portal = rui_core::overlay::Portal::new().children(Children::new());
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = children;
        self
    }

    /// Sets whether the layer is modal.
    ///
    /// # Example
    ///
    /// ```rust
    /// let _portal = rui_core::overlay::Portal::new().modal(true);
    /// ```
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// Sets the anchor node, rectangle, point, or reference.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// let _portal = rui_core::overlay::Portal::new().anchor(Point::new(10.0, 20.0));
    /// ```
    pub fn anchor(mut self, anchor: impl Into<AnchorSource>) -> Self {
        self.anchor = anchor.into();
        self
    }

    /// Sets the placement.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{Placement, Portal};
    /// let _portal = Portal::new().placement(Placement::default());
    /// ```
    pub fn placement(mut self, placement: Placement) -> Self {
        self.options.placement = placement;
        self
    }

    /// Sets the preferred side.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{Portal, Side};
    /// let _portal = Portal::new().side(Side::Top);
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.options.placement.side = side;
        self
    }

    /// Sets the alignment along the anchor edge.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{Align, Portal};
    /// let _portal = Portal::new().align(Align::Center);
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.options.placement.align = align;
        self
    }

    /// Sets the gap between anchor and overlay.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().offset(4.0);
    /// ```
    pub fn offset(mut self, offset: f32) -> Self {
        self.options.placement.offset = offset;
        self
    }

    /// Enables or disables flipping.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().flip(false);
    /// ```
    pub fn flip(mut self, flip: bool) -> Self {
        self.options.flip = flip;
        self
    }

    /// Enables or disables shifting.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().shift(false);
    /// ```
    pub fn shift(mut self, shift: bool) -> Self {
        self.options.shift = shift;
        self
    }

    /// Sets the viewport padding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().padding(8.0);
    /// ```
    pub fn padding(mut self, padding: f32) -> Self {
        self.options.padding = padding;
        self
    }

    /// Sets the arrow box size.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().arrow(Size::new(10.0, 6.0));
    /// ```
    pub fn arrow(mut self, size: Size) -> Self {
        self.options.arrow = Some(size);
        self
    }

    /// Replaces all position options.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{Portal, PositionOptions};
    /// let _portal = Portal::new().position(PositionOptions::default());
    /// ```
    pub fn position(mut self, options: PositionOptions) -> Self {
        self.options = options;
        self
    }

    /// Sets whether Escape dismisses the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().dismiss_on_escape(false);
    /// ```
    pub fn dismiss_on_escape(mut self, enabled: bool) -> Self {
        self.dismiss.on_escape = enabled;
        self
    }

    /// Sets whether outside pointer presses dismiss the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().dismiss_on_outside_pointer(false);
    /// ```
    pub fn dismiss_on_outside_pointer(mut self, enabled: bool) -> Self {
        self.dismiss.on_outside_pointer = enabled;
        self
    }

    /// Sets whether focus outside content dismisses the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().dismiss_on_focus_outside(false);
    /// ```
    pub fn dismiss_on_focus_outside(mut self, enabled: bool) -> Self {
        self.dismiss.on_focus_outside = enabled;
        self
    }

    /// Sets the dismiss callback.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().on_dismiss(|_reason| {});
    /// ```
    pub fn on_dismiss<M>(mut self, callback: impl IntoCallback<DismissReason, M>) -> Self {
        self.dismiss.on_dismiss = Some(callback.into_callback());
        self
    }

    /// Excludes a subtree from outside pointer and focus dismissal.
    ///
    /// May be called multiple times to ignore several subtrees, for example
    /// the trigger button that toggles the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// use rui_core::view::NodeRef;
    /// let _portal = Portal::new().outside_ignore(NodeRef::new());
    /// ```
    pub fn outside_ignore(mut self, target: NodeRef) -> Self {
        self.dismiss.outside_ignore.push(target);
        self
    }

    /// Sets the stacking priority of the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::{OverlayPriority, Portal};
    /// let _portal = Portal::new().priority(OverlayPriority::Notification);
    /// ```
    pub fn priority(mut self, priority: OverlayPriority) -> Self {
        self.priority = priority;
        self
    }

    /// Sets the class applied to the portal content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// use rui_style::Class;
    /// let _portal = Portal::new().class(Class::EMPTY);
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = class.into_prop();
        self
    }

    /// Adds or replaces a reactive attribute on the portal content wrapper.
    ///
    /// Accepts the same values as [`Element::attr`](crate::view::Element::attr):
    /// strings, booleans with `false` removing the attribute, signals, and
    /// closures. A resolved `None` removes the attribute.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().attr("data-state", "open");
    /// ```
    pub fn attr<M>(
        mut self,
        name: impl Into<Cow<'static, str>>,
        value: impl IntoProp<Option<String>, M>,
    ) -> Self {
        let name = name.into();
        self.attrs.retain(|binding| binding.name != name);
        self.attrs
            .push(crate::tree::AttributeBinding::new(name, value.into_prop()));
        self
    }

    /// Sets the test identifier of the portal content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().test_id("popover");
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the accessibility role of the portal content wrapper.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::AccessRole;
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().role(AccessRole::Dialog);
    /// ```
    pub fn role(mut self, role: crate::access::AccessRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets whether focus is trapped inside the layer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().trap_focus(true);
    /// ```
    pub fn trap_focus(mut self, trapped: bool) -> Self {
        self.trap_focus = Some(trapped);
        self
    }

    /// Sets whether focus is restored when the layer closes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().restore_focus(true);
    /// ```
    pub fn restore_focus(mut self, restore: bool) -> Self {
        self.restore_focus = Some(restore);
        self
    }

    /// Sets whether the first focusable node receives focus on mount.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::overlay::Portal;
    /// let _portal = Portal::new().auto_focus(true);
    /// ```
    pub fn auto_focus(mut self, auto: bool) -> Self {
        self.auto_focus = Some(auto);
        self
    }
}

impl std::fmt::Debug for Portal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Portal")
            .field("modal", &self.modal)
            .field("anchor", &self.anchor)
            .finish()
    }
}

impl View for Portal {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let placeholder = cx.create_node(crate::tree::NodeKind::Fragment);
        let modal = self.modal;
        let config = crate::tree::OverlayMountConfig {
            placeholder,
            modal,
            priority: self.priority,
            anchor: self.anchor,
            options: self.options,
            dismiss: self.dismiss,
            class: self.class,
            attrs: self.attrs,
            test_id: self.test_id,
            role: self.role,
            trap_focus: self.trap_focus.unwrap_or(modal),
            restore_focus: self.restore_focus.unwrap_or(modal),
            auto_focus: self.auto_focus.unwrap_or(modal),
        };
        let mount = cx.tree_mut().mount_overlay(config);
        let owner = cx.child_owner(placeholder);
        let context = mount.context.clone();
        owner.with(|| crate::reactive::provide_context(context));
        cx.in_owner(owner, |cx| {
            let child = crate::reactive::untrack(|| self.children.mount(cx));
            cx.append_child(mount.content, child);
        });
        cx.bind_reactive(mount.content);
        cx.tree_mut().finish_overlay(mount.id);
        placeholder
    }
}

pub(crate) fn portal_position_class(
    position: Option<PositionResult>,
    match_anchor_width: bool,
) -> Class {
    let mut decls = match position {
        Some(result) => vec![
            StyleDecl::new(Condition::Always, StyleProp::Position(CssPosition::Fixed)),
            StyleDecl::new(
                Condition::Always,
                StyleProp::InsetLeft(Length::Px(result.rect.origin.x)),
            ),
            StyleDecl::new(
                Condition::Always,
                StyleProp::InsetTop(Length::Px(result.rect.origin.y)),
            ),
        ],
        None => vec![
            StyleDecl::new(Condition::Always, StyleProp::Position(CssPosition::Fixed)),
            StyleDecl::new(Condition::Always, StyleProp::InsetLeft(Length::Px(0.0))),
            StyleDecl::new(Condition::Always, StyleProp::InsetTop(Length::Px(0.0))),
        ],
    };
    if match_anchor_width && let Some(result) = position {
        decls.push(StyleDecl::new(
            Condition::Always,
            StyleProp::MinWidth(Length::Px(result.anchor_size.width)),
        ));
    }
    Class {
        decls: std::borrow::Cow::Owned(decls),
        source: std::borrow::Cow::Borrowed("portal-position"),
        group: false,
    }
}

pub(crate) fn layer_inline_style(modal: bool) -> rui_style::InlineStyle {
    let pointer_events = if modal {
        PointerEvents::Auto
    } else {
        PointerEvents::None
    };
    rui_style::InlineStyle::new()
        .prop(StyleProp::Position(CssPosition::Fixed))
        .prop(StyleProp::InsetTop(Length::Px(0.0)))
        .prop(StyleProp::InsetRight(Length::Px(0.0)))
        .prop(StyleProp::InsetBottom(Length::Px(0.0)))
        .prop(StyleProp::InsetLeft(Length::Px(0.0)))
        .prop(StyleProp::Width(Length::Percent(100.0)))
        .prop(StyleProp::Height(Length::Percent(100.0)))
        .prop(StyleProp::PointerEvents(pointer_events))
}
