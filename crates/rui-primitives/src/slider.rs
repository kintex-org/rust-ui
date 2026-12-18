//! Slider primitive with single value and two-thumb range support.
//!
//! - Parts: [`Root`](crate::slider::Root) (state and configuration),
//!   [`Track`](crate::slider::Track) (positioned containing block; presses
//!   jump the nearest thumb and continue as a drag), [`Range`](crate::slider::Range)
//!   (filled span between the thumbs), and [`Thumb`](crate::slider::Thumb)
//!   (role `slider`, one per value)
//! - Keyboard: Up/Right increase, Down/Left decrease by `step`; PageUp/PageDown
//!   move by `big_step`; Home/End jump to `min`/the reachable maximum. In
//!   [`Direction::Rtl`](crate::roving::Direction) Left and Right swap for
//!   horizontal sliders.
//! - Pointer: pressing a thumb captures the pointer and dragging updates the
//!   value from the track bounds; pressing the track jumps the nearest thumb,
//!   focuses it, and continues the same press as a drag
//! - Geometry: thumb and range set their functional position themselves
//!   (absolute, in percent of the track, reactive, mirrored in RTL and
//!   inverted vertically); the thumb is centered on its value with a
//!   paint-time translate of -50%. Size, color, and all other styling stay
//!   with the caller.
//! - State: controlled via `value` or uncontrolled via `default_value`;
//!   thumbs expose `aria-valuenow`/`aria-valuemin`/`aria-valuemax`,
//!   `aria-orientation`, `data-orientation`, and `data-disabled`.
//!   ARIA has no step attribute, so the step grid is exposed through the
//!   rust-ui attributes `data-a11y-step` and `data-a11y-big-step`, which the
//!   accessibility pipeline maps to AccessKit `numeric_value_step` and
//!   `numeric_value_jump`. Assistive technology can also set a value
//!   directly: `AccessAction::SetNumericValue` reaches the thumb as an
//!   `InputEvent::Access` on `Event::Change` and is clamped to the grid.
//!
//! Range thumbs clamp against each other and cannot cross; a drag stops at
//! the sibling thumb instead of pushing it. When a drag begins on equal thumb
//! values, the first value change decides once, by drag direction, which thumb
//! moves; after that the index is fixed. Disabled thumbs are skipped when a
//! track press chooses a thumb and in that one-time decision; when every thumb
//! is disabled, track presses do nothing. Presses on the range or other track
//! children jump the nearest thumb like direct track presses; only presses on
//! a thumb itself (or its descendants) never jump. Steps snap to the step grid without float drift,
//! and `min == max` is valid (the value stays put). Following the HTML range
//! rule, the reachable maximum is the largest step-grid value not exceeding
//! `max` (min 0, max 10, step 4 reaches 8, never an off-grid 10); End, pointer
//! mapping, `aria-valuemax`, and the geometry all use that maximum. The drag
//! ends on release or pointer cancel; leaving the track during a drag does
//! not end it.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::slider::{
//!     Root, RootProps, SliderValue, Thumb, ThumbProps, Track, TrackProps,
//! };
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .default_value(SliderValue::Single(30.0))
//!         .children(Children::new().child(Track(
//!             TrackProps::builder()
//!                 .children(Children::new().child(Thumb(
//!                     ThumbProps::builder().index(0).label("Volume").build(),
//!                 )))
//!                 .build(),
//!         )))
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::borrow::Cow;

use rui_core::access::{AccessAction, AccessRole};
use rui_core::events::{Event, EventCtx, InputEvent, Key, KeyState, NamedKey};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, Signal, on_cleanup, provide_context, signal,
    use_context,
};
use rui_core::view::{Children, NodeRef, SourceLocation, View, component};
use rui_style::{Class, Condition, Length, Position, Prop as StyleProp, StyleDecl};

use crate::roving::{Direction, Orientation};
use crate::shared::{Control, PartRoot, controllable, is_primary_pointer};

/// The value of a [`Root`] slider: one thumb or a two-thumb range.
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::SliderValue;
///
/// let value = SliderValue::Range(20.0, 80.0);
/// assert_eq!(value.thumb(0), 20.0);
/// assert_eq!(value.thumb(1), 80.0);
/// assert_eq!(value.thumb_count(), 2);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderValue {
    /// A single-thumb slider value.
    Single(f64),
    /// A two-thumb range with start and end values.
    Range(f64, f64),
}

impl SliderValue {
    /// Returns the value of the thumb at `index` (0 is the start thumb).
    ///
    /// A single value answers its value for every index.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::SliderValue;
    ///
    /// assert_eq!(SliderValue::Single(5.0).thumb(0), 5.0);
    /// assert_eq!(SliderValue::Range(1.0, 9.0).thumb(1), 9.0);
    /// ```
    pub fn thumb(self, index: usize) -> f64 {
        match self {
            Self::Single(value) => value,
            Self::Range(start, end) => {
                if index == 0 {
                    start
                } else {
                    end
                }
            }
        }
    }

    /// Returns a copy with the thumb at `index` replaced by `value`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::SliderValue;
    ///
    /// assert_eq!(
    ///     SliderValue::Range(1.0, 9.0).with_thumb(0, 3.0),
    ///     SliderValue::Range(3.0, 9.0)
    /// );
    /// ```
    pub fn with_thumb(self, index: usize, value: f64) -> Self {
        match self {
            Self::Single(_) => Self::Single(value),
            Self::Range(start, end) => {
                if index == 0 {
                    Self::Range(value, end)
                } else {
                    Self::Range(start, value)
                }
            }
        }
    }

    /// Returns the number of thumbs this value describes (1 or 2).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::SliderValue;
    ///
    /// assert_eq!(SliderValue::Single(0.0).thumb_count(), 1);
    /// ```
    pub fn thumb_count(self) -> usize {
        match self {
            Self::Single(_) => 1,
            Self::Range(..) => 2,
        }
    }
}

/// State of an active pointer drag.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct DragState {
    /// Index of the thumb the drag moves.
    pub(crate) index: usize,
    /// True while a drag that began on equal thumb values has not changed the
    /// value yet: the first change decides the final index by drag direction.
    pub(crate) equal_pending: bool,
}

/// One registered thumb.
#[derive(Clone)]
pub(crate) struct ThumbEntry {
    pub(crate) index: usize,
    pub(crate) node: NodeRef,
    /// Per-thumb disabled flag; the root flag is checked separately.
    pub(crate) disabled: Prop<bool>,
}

/// Context that [`Root`] provides to its parts.
#[derive(Clone)]
pub(crate) struct SliderContext {
    pub(crate) control: Control<SliderValue>,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) step: f64,
    pub(crate) big_step: f64,
    pub(crate) orientation: Orientation,
    pub(crate) direction: Direction,
    pub(crate) disabled: Prop<bool>,
    pub(crate) track: NodeRef,
    /// Active drag, if any. Shared between thumb- and track-initiated drags so
    /// a track press continues as a thumb drag.
    pub(crate) drag: Signal<Option<DragState>>,
    /// Registered thumbs for track-initiated drags and focus.
    pub(crate) thumbs: Signal<Vec<ThumbEntry>>,
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::{RootProps, SliderValue};
///
/// let props = RootProps::builder()
///     .default_value(SliderValue::Single(25.0))
///     .min(0.0)
///     .max(50.0)
///     .build();
/// ```
pub struct RootProps {
    pub(crate) value: Option<Prop<SliderValue>>,
    pub(crate) default_value: Option<SliderValue>,
    pub(crate) on_change: Callback<SliderValue>,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) step: f64,
    pub(crate) big_step: f64,
    pub(crate) orientation: Orientation,
    pub(crate) direction: Direction,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`RootProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::RootProps;
///
/// let props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    value: Option<Prop<SliderValue>>,
    default_value: Option<SliderValue>,
    on_change: Option<Callback<SliderValue>>,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
    big_step: Option<f64>,
    orientation: Option<Orientation>,
    direction: Option<Direction>,
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl RootProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled value; user interaction calls `on_change` and the
    /// owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::slider::{RootProps, SliderValue};
    ///
    /// let value = signal(SliderValue::Single(10.0));
    /// let _props = RootProps::builder().value(value).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<SliderValue, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the initial value for uncontrolled use (default: `min` as a single
    /// value).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::{RootProps, SliderValue};
    ///
    /// let _props = RootProps::builder()
    ///     .default_value(SliderValue::Range(20.0, 80.0))
    ///     .build();
    /// ```
    pub fn default_value(mut self, default_value: SliderValue) -> Self {
        self.default_value = Some(default_value);
        self
    }

    /// Sets the callback invoked with the next value on user interaction.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::{RootProps, SliderValue};
    ///
    /// let _props = RootProps::builder()
    ///     .on_change(|value: SliderValue| {})
    ///     .build();
    /// ```
    pub fn on_change<M>(mut self, on_change: impl IntoCallback<SliderValue, M>) -> Self {
        self.on_change = Some(on_change.into_callback());
        self
    }

    /// Sets the minimum value (default 0.0). Must be at most `max`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().min(10.0).build();
    /// ```
    pub fn min(mut self, min: f64) -> Self {
        self.min = Some(min);
        self
    }

    /// Sets the maximum value (default 100.0). Must be at least `min`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().max(500.0).build();
    /// ```
    pub fn max(mut self, max: f64) -> Self {
        self.max = Some(max);
        self
    }

    /// Sets the arrow-key step (default 1.0). Must be positive.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().step(5.0).build();
    /// ```
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }

    /// Sets the PageUp/PageDown step (default 10.0).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().big_step(25.0).build();
    /// ```
    pub fn big_step(mut self, big_step: f64) -> Self {
        self.big_step = Some(big_step);
        self
    }

    /// Sets the orientation (default horizontal).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::Orientation;
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder()
    ///     .orientation(Orientation::Vertical)
    ///     .build();
    /// ```
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = Some(orientation);
        self
    }

    /// Sets the reading direction (default Ltr). In `Rtl`, the Left and Right
    /// arrow keys swap their meaning for horizontal sliders, and the pointer
    /// position and thumb geometry mirror horizontally.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::roving::Direction;
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().direction(Direction::Rtl).build();
    /// ```
    pub fn direction(mut self, direction: Direction) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Sets whether the slider is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    /// use rui_style::Class;
    ///
    /// let _props = RootProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("volume").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the slider (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder()
    ///     .children(Children::new())
    ///     .build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            value: self.value,
            default_value: self.default_value,
            on_change: self.on_change.unwrap_or_else(|| Callback::new(|_| {})),
            min: self.min.unwrap_or(0.0),
            max: self.max.unwrap_or(100.0),
            step: self.step.unwrap_or(1.0),
            big_step: self.big_step.unwrap_or(10.0),
            orientation: self.orientation.unwrap_or_default(),
            direction: self.direction.unwrap_or_default(),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the slider root and provides the context its parts read.
///
/// Panics at mount when `min > max` or `step <= 0.0`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::slider::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Slider.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                value,
                default_value,
                on_change,
                min,
                max,
                step,
                big_step,
                orientation,
                direction,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            assert!(min <= max, "Slider.Root requires min <= max");
            assert!(step > 0.0, "Slider.Root requires a positive step");
            let default = default_value.unwrap_or(SliderValue::Single(min));
            let control = controllable(value, default, on_change);
            provide_context(SliderContext {
                control,
                min,
                max,
                step,
                big_step,
                orientation,
                direction,
                disabled: disabled.clone(),
                track: NodeRef::new(),
                drag: signal(None),
                thumbs: signal(Vec::new()),
            });

            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-disabled", move || disabled.get())
                .attr("data-orientation", orientation.as_str())
                .finish(children)
        },
    )
}

/// Props for [`Track`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::TrackProps;
///
/// let props = TrackProps::builder().build();
/// ```
pub struct TrackProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`TrackProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::TrackProps;
///
/// let props = TrackProps::builder().build();
/// ```
#[derive(Default)]
pub struct TrackPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl TrackProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::TrackProps;
    ///
    /// let _props = TrackProps::builder().build();
    /// ```
    pub fn builder() -> TrackPropsBuilder {
        TrackPropsBuilder::default()
    }
}

impl TrackPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::TrackProps;
    /// use rui_style::Class;
    ///
    /// let _props = TrackProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::TrackProps;
    ///
    /// let _props = TrackProps::builder().test_id("track").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::TrackProps;
    ///
    /// let _props = TrackProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the track (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::slider::TrackProps;
    ///
    /// let _props = TrackProps::builder()
    ///     .children(Children::new())
    ///     .build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::TrackProps;
    ///
    /// let _props = TrackProps::builder().build();
    /// ```
    pub fn build(self) -> TrackProps {
        TrackProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Functional geometry for the track: it is the positioned containing block
/// that thumb and range percentages resolve against.
const TRACK_GEOMETRY: Class = Class::from_static(
    "slider-track-geometry",
    &[StyleDecl::new(
        Condition::Always,
        StyleProp::Position(Position::Relative),
    )],
);

/// Renders the track and registers its bounds for pointer dragging.
///
/// Pressing the track jumps the nearest thumb to the pointer position, focuses
/// it, and continues the same press as a drag. Presses that bubble up from a
/// thumb are ignored, so grabbing a thumb never jumps it.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::slider::{Root, RootProps, Track, TrackProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Track(TrackProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Track(props: TrackProps) -> impl View {
    component(
        "Slider.Track",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let TrackProps {
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<SliderContext>()
                .expect("Slider.Track must be placed inside Slider.Root");

            PartRoot::new(as_child)
                .class(class)
                .class(TRACK_GEOMETRY)
                .test_id(test_id)
                .node_ref(context.track.clone())
                .attr("data-disabled", {
                    let context = context.clone();
                    move || context.disabled.get()
                })
                .attr("data-orientation", context.orientation.as_str())
                .on(Event::Press, {
                    let context = context.clone();
                    move |cx| {
                        // Presses on a thumb never reach this handler: the
                        // thumb stops their propagation. Presses on the range
                        // or other children bubble up here and jump.
                        if !is_primary_pointer(cx) || context.disabled.get() {
                            return;
                        }
                        let Some(raw) = pointer_raw(&context, cx) else {
                            return;
                        };
                        let Some(index) = track_thumb(&context, raw) else {
                            // Every thumb is disabled.
                            return;
                        };
                        let current = context.control.read.get();
                        let next = clamp_thumb(&context, current, index, raw);
                        if next != current {
                            (context.control.write)(next);
                        }
                        begin_drag(&context, index);
                        focus_thumb(&context, index);
                        cx.capture_pointer();
                    }
                })
                .on(Event::Move, {
                    let context = context.clone();
                    move |cx| {
                        // Thumb-initiated drags never reach this handler: the
                        // thumb stops their propagation once it updates.
                        if context.disabled.get() {
                            return;
                        }
                        if context.drag.get().is_some() {
                            drag_update(&context, cx);
                        }
                    }
                })
                .on(Event::Release, {
                    let context = context.clone();
                    move |cx| {
                        context.drag.set(None);
                        cx.release_pointer();
                    }
                })
                .finish(children)
        },
    )
}

/// Props for [`Range`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::RangeProps;
///
/// let props = RangeProps::builder().build();
/// ```
pub struct RangeProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`RangeProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::RangeProps;
///
/// let props = RangeProps::builder().build();
/// ```
#[derive(Default)]
pub struct RangePropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl RangeProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RangeProps;
    ///
    /// let _props = RangeProps::builder().build();
    /// ```
    pub fn builder() -> RangePropsBuilder {
        RangePropsBuilder::default()
    }
}

impl RangePropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RangeProps;
    /// use rui_style::Class;
    ///
    /// let _props = RangeProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RangeProps;
    ///
    /// let _props = RangeProps::builder().test_id("fill").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RangeProps;
    ///
    /// let _props = RangeProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the range (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::slider::RangeProps;
    ///
    /// let _props = RangeProps::builder()
    ///     .children(Children::new())
    ///     .build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::RangeProps;
    ///
    /// let _props = RangeProps::builder().build();
    /// ```
    pub fn build(self) -> RangeProps {
        RangeProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the filled range between the thumbs.
///
/// The range sets its functional geometry itself: it spans from the start
/// thumb (or the minimum for a single value) to the end thumb in percent of
/// the track, mirrored in RTL and inverted vertically. Thickness, color, and
/// all other styling stay with the caller. It carries `data-orientation` and
/// `data-disabled`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::slider::{Range, RangeProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Range(RangeProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Range(props: RangeProps) -> impl View {
    component(
        "Slider.Range",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RangeProps {
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<SliderContext>()
                .expect("Slider.Range must be placed inside Slider.Root");

            PartRoot::new(as_child)
                .class(class)
                .class({
                    let context = context.clone();
                    move || range_geometry(&context)
                })
                .test_id(test_id)
                .attr("data-disabled", move || context.disabled.get())
                .attr("data-orientation", context.orientation.as_str())
                .finish(children)
        },
    )
}

/// Props for [`Thumb`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::ThumbProps;
///
/// let props = ThumbProps::builder().index(0).label("Volume").build();
/// ```
pub struct ThumbProps {
    pub(crate) index: usize,
    pub(crate) disabled: Prop<bool>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`ThumbProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::slider::ThumbProps;
///
/// let props = ThumbProps::builder().index(0).build();
/// ```
#[derive(Default)]
pub struct ThumbPropsBuilder {
    index: Option<usize>,
    disabled: Option<Prop<bool>>,
    label: Option<Prop<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl ThumbProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().index(0).build();
    /// ```
    pub fn builder() -> ThumbPropsBuilder {
        ThumbPropsBuilder::default()
    }
}

impl ThumbPropsBuilder {
    /// Sets which thumb this part controls (0 is the start thumb, 1 the end
    /// thumb of a range). Required.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().index(1).build();
    /// ```
    pub fn index(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }

    /// Sets whether the thumb is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().index(0).disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the accessible name of the thumb.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder()
    ///     .index(0)
    ///     .label("Volume")
    ///     .build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    /// use rui_style::Class;
    ///
    /// let _props = ThumbProps::builder()
    ///     .index(0)
    ///     .class(Class::EMPTY)
    ///     .build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder()
    ///     .index(0)
    ///     .test_id("thumb")
    ///     .build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().index(0).as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the thumb (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder()
    ///     .index(0)
    ///     .children(Children::new())
    ///     .build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props; panics when the required `index` is missing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::slider::ThumbProps;
    ///
    /// let _props = ThumbProps::builder().index(0).build();
    /// ```
    pub fn build(self) -> ThumbProps {
        ThumbProps {
            index: self.index.expect("Slider.Thumb requires an index"),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Number of decimal places `value` needs to display without float noise.
fn decimals_of(value: f64) -> u32 {
    match format!("{value}").split_once('.') {
        Some((_, fraction)) => fraction.len().min(9) as u32,
        None => 0,
    }
}

/// Largest step-grid value not exceeding `max` (HTML range rule): with min 0,
/// max 10 and step 4 the reachable maximum is 8, never an off-grid 10. `min`
/// itself is the step basis and always reachable.
fn effective_max(min: f64, max: f64, step: f64) -> f64 {
    let steps = ((max - min) / step + 1e-9).floor().max(0.0);
    min + steps * step
}

/// Rounds `value` to the step grid, clamps it to the reachable range
/// `[min, effective_max]`, and snaps away float noise so repeated steps do not
/// drift (three steps of 0.1 stay 0.3).
fn quantize(min: f64, max: f64, step: f64, value: f64) -> f64 {
    let max = effective_max(min, max, step);
    let stepped = min + ((value - min) / step).round() * step;
    let decimals = decimals_of(min)
        .max(decimals_of(max))
        .max(decimals_of(step));
    let factor = 10_f64.powi(decimals as i32);
    let snapped = (stepped * factor).round() / factor;
    snapped.clamp(min, max)
}

/// Fraction of the reachable range `value` sits at, for geometry and pointer
/// mapping. `min == max` (or a range smaller than one step) yields 0.
fn fraction_of(context: &SliderContext, value: f64) -> f64 {
    let span = effective_max(context.min, context.max, context.step) - context.min;
    if span <= 0.0 {
        return 0.0;
    }
    ((value - context.min) / span).clamp(0.0, 1.0)
}

/// Clamps a target value to the given thumb; thumbs never cross their
/// sibling, so a thumb stops at the other instead of pushing it. Used by the
/// keyboard handler, track presses, and drag updates.
fn clamp_thumb(
    context: &SliderContext,
    current: SliderValue,
    index: usize,
    target: f64,
) -> SliderValue {
    let value = quantize(context.min, context.max, context.step, target);
    match current {
        SliderValue::Single(_) => SliderValue::Single(value),
        SliderValue::Range(start, end) => {
            if index == 0 {
                SliderValue::Range(value.min(end), end)
            } else {
                SliderValue::Range(start, value.max(start))
            }
        }
    }
}

/// Begins a drag on `index`. When both thumbs currently share one value, the
/// drag starts undecided: the first value change fixes the index by drag
/// direction, once.
fn begin_drag(context: &SliderContext, index: usize) {
    let equal = matches!(
        context.control.read.get(),
        SliderValue::Range(start, end) if start == end
    );
    context.drag.set(Some(DragState {
        index,
        equal_pending: equal,
    }));
}

/// Returns whether the registered thumb at `index` is disabled. Indices
/// without a mounted thumb count as enabled.
fn thumb_disabled(context: &SliderContext, index: usize) -> bool {
    context
        .thumbs
        .get()
        .iter()
        .any(|entry| entry.index == index && entry.disabled.get())
}

/// Focuses the registered thumb at `index`, if mounted.
fn focus_thumb(context: &SliderContext, index: usize) {
    if let Some(entry) = context
        .thumbs
        .get()
        .into_iter()
        .find(|entry| entry.index == index)
    {
        entry.node.focus();
    }
}

/// Maps the pointer position to a raw value on the track, mirroring
/// horizontally in RTL and inverting the y axis for vertical orientation.
fn pointer_raw(context: &SliderContext, cx: &EventCtx<'_>) -> Option<f64> {
    let position = cx.pointer_position()?;
    let bounds = context.track.bounds()?;
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
        return None;
    }
    let ratio = match context.orientation {
        Orientation::Vertical => {
            1.0 - f64::from(position.y - bounds.top()) / f64::from(bounds.size.height)
        }
        Orientation::Horizontal | Orientation::Both => {
            let along = f64::from(position.x - bounds.left()) / f64::from(bounds.size.width);
            if context.direction == Direction::Rtl {
                1.0 - along
            } else {
                along
            }
        }
    };
    if !ratio.is_finite() {
        return None;
    }
    let max = effective_max(context.min, context.max, context.step);
    Some(context.min + ratio.clamp(0.0, 1.0) * (max - context.min))
}

/// Updates the dragged thumb from the pointer position. A drag that began on
/// equal thumb values decides its final thumb once, on the first value
/// change, by drag direction (skipping a disabled thumb); after that the
/// index is fixed and the thumb stops at its sibling.
fn drag_update(context: &SliderContext, cx: &EventCtx<'_>) {
    let Some(state) = context.drag.get() else {
        return;
    };
    let Some(raw) = pointer_raw(context, cx) else {
        return;
    };
    let current = context.control.read.get();
    let mut state = state;
    if state.equal_pending {
        if let SliderValue::Range(start, end) = current
            && start == end
        {
            let value = quantize(context.min, context.max, context.step, raw);
            if value == start {
                // Still undecided and unchanged.
                return;
            }
            let indicated = if value > start { 1 } else { 0 };
            let index = if thumb_disabled(context, indicated) {
                1 - indicated
            } else {
                indicated
            };
            state = DragState {
                index,
                equal_pending: false,
            };
            context.drag.set(Some(state));
            let next = clamp_thumb(context, current, index, raw);
            if next != current {
                (context.control.write)(next);
                focus_thumb(context, index);
            }
            return;
        }
        // The values are no longer equal (a controlled change): fix the
        // provisional index and continue below.
        state.equal_pending = false;
        context.drag.set(Some(state));
    }
    let next = clamp_thumb(context, current, state.index, raw);
    if next != current {
        (context.control.write)(next);
    }
}

/// Index of the thumb a track press moves: the nearest enabled one, with the
/// press direction breaking the tie when both thumbs share a value. Returns
/// `None` when every thumb is disabled.
fn track_thumb(context: &SliderContext, raw: f64) -> Option<usize> {
    match context.control.read.get() {
        SliderValue::Single(_) => (!thumb_disabled(context, 0)).then_some(0),
        SliderValue::Range(start, end) => {
            let prefer = if start == end {
                if raw > start { 1 } else { 0 }
            } else if (raw - start).abs() <= (raw - end).abs() {
                0
            } else {
                1
            };
            let other = 1 - prefer;
            if !thumb_disabled(context, prefer) {
                Some(prefer)
            } else if !thumb_disabled(context, other) {
                Some(other)
            } else {
                None
            }
        }
    }
}

/// Functional geometry class for a thumb: absolutely positioned at its value
/// fraction of the track and centered on that point with a paint-time
/// translate of -50% (resolved against the thumb's own size). Look (size,
/// color) stays with the caller.
fn thumb_geometry(context: &SliderContext, index: usize) -> Class {
    let fraction = fraction_of(context, context.control.read.get().thumb(index));
    let mut decls = vec![
        StyleDecl::new(Condition::Always, StyleProp::Position(Position::Absolute)),
        StyleDecl::new(
            Condition::Always,
            StyleProp::TranslateX(Length::Percent(-50.0)),
        ),
        StyleDecl::new(
            Condition::Always,
            StyleProp::TranslateY(Length::Percent(-50.0)),
        ),
    ];
    match context.orientation {
        Orientation::Vertical => {
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetTop(Length::Percent(((1.0 - fraction) * 100.0) as f32)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetLeft(Length::Percent(50.0)),
            ));
        }
        Orientation::Horizontal | Orientation::Both => {
            let along = if context.direction == Direction::Rtl {
                1.0 - fraction
            } else {
                fraction
            };
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetLeft(Length::Percent((along * 100.0) as f32)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetTop(Length::Percent(50.0)),
            ));
        }
    }
    Class {
        decls: Cow::Owned(decls),
        source: Cow::Borrowed("slider-thumb-geometry"),
        group: false,
    }
}

/// Functional geometry class for the range: it spans from the start thumb (or
/// the minimum for a single value) to the end thumb, centered on the track's
/// cross axis. Thickness and color stay with the caller.
fn range_geometry(context: &SliderContext) -> Class {
    let (start, end) = match context.control.read.get() {
        SliderValue::Single(value) => (0.0, fraction_of(context, value)),
        SliderValue::Range(start, end) => (fraction_of(context, start), fraction_of(context, end)),
    };
    let mut decls = vec![StyleDecl::new(
        Condition::Always,
        StyleProp::Position(Position::Absolute),
    )];
    match context.orientation {
        Orientation::Vertical => {
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetTop(Length::Percent(((1.0 - end) * 100.0) as f32)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetBottom(Length::Percent((start * 100.0) as f32)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetLeft(Length::Percent(50.0)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::TranslateX(Length::Percent(-50.0)),
            ));
        }
        Orientation::Horizontal | Orientation::Both => {
            let (low, high) = if context.direction == Direction::Rtl {
                (1.0 - end, 1.0 - start)
            } else {
                (start, end)
            };
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetLeft(Length::Percent((low * 100.0) as f32)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetRight(Length::Percent(((1.0 - high) * 100.0) as f32)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::InsetTop(Length::Percent(50.0)),
            ));
            decls.push(StyleDecl::new(
                Condition::Always,
                StyleProp::TranslateY(Length::Percent(-50.0)),
            ));
        }
    }
    Class {
        decls: Cow::Owned(decls),
        source: Cow::Borrowed("slider-range-geometry"),
        group: false,
    }
}

/// Renders one slider thumb with role `slider`.
///
/// Arrow keys move by `step`, PageUp/PageDown by `big_step`, and Home/End jump
/// to the edges (Left/Right swap in RTL). Pressing the thumb captures the
/// pointer; dragging updates the value from the track bounds. The thumb sets
/// its own functional geometry: absolutely positioned at its value fraction of
/// the track and centered on that point; size and look stay with the caller.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::slider::{Root, RootProps, Thumb, ThumbProps, Track, TrackProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Track(
///             TrackProps::builder()
///                 .children(Children::new().child(Thumb(
///                     ThumbProps::builder().index(0).label("Volume").build(),
///                 )))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Thumb(props: ThumbProps) -> impl View {
    component(
        "Slider.Thumb",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ThumbProps {
                index,
                disabled,
                label,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<SliderContext>()
                .expect("Slider.Thumb must be placed inside Slider.Root");
            let node_ref = NodeRef::new();
            context.thumbs.update(|thumbs| {
                thumbs.retain(|entry| entry.index != index);
                thumbs.push(ThumbEntry {
                    index,
                    node: node_ref.clone(),
                    disabled: disabled.clone(),
                });
            });
            on_cleanup({
                let context = context.clone();
                move || {
                    context
                        .thumbs
                        .update(|thumbs| thumbs.retain(|entry| entry.index != index));
                }
            });

            PartRoot::new(as_child)
                .class(class)
                .class({
                    let context = context.clone();
                    move || thumb_geometry(&context, index)
                })
                .role(Some(AccessRole::Slider))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attr("disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .attr("data-disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .attr("data-orientation", context.orientation.as_str())
                .attr("aria-orientation", context.orientation.as_str())
                .attr("aria-valuemin", context.min.to_string())
                .attr(
                    "aria-valuemax",
                    effective_max(context.min, context.max, context.step).to_string(),
                )
                .attr("data-a11y-step", context.step.to_string())
                .attr("data-a11y-big-step", context.big_step.to_string())
                .attr("aria-valuenow", {
                    let context = context.clone();
                    move || format!("{}", context.control.read.get().thumb(index))
                })
                .on(Event::KeyDown, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if key.state != KeyState::Pressed
                            || disabled.get()
                            || context.disabled.get()
                            || cx.target() != cx.current_target()
                        {
                            return;
                        }
                        let current = context.control.read.get();
                        let rtl_horizontal = context.direction == Direction::Rtl
                            && !matches!(context.orientation, Orientation::Vertical);
                        let value = current.thumb(index);
                        let target = match &key.key {
                            Key::Named(NamedKey::ArrowUp) => Some(value + context.step),
                            Key::Named(NamedKey::ArrowDown) => Some(value - context.step),
                            Key::Named(NamedKey::ArrowRight) => {
                                if rtl_horizontal {
                                    Some(value - context.step)
                                } else {
                                    Some(value + context.step)
                                }
                            }
                            Key::Named(NamedKey::ArrowLeft) => {
                                if rtl_horizontal {
                                    Some(value + context.step)
                                } else {
                                    Some(value - context.step)
                                }
                            }
                            Key::Named(NamedKey::PageUp) => Some(value + context.big_step),
                            Key::Named(NamedKey::PageDown) => Some(value - context.big_step),
                            Key::Named(NamedKey::Home) => Some(context.min),
                            Key::Named(NamedKey::End) => {
                                Some(effective_max(context.min, context.max, context.step))
                            }
                            _ => None,
                        };
                        if let Some(target) = target {
                            cx.prevent_default();
                            let next = clamp_thumb(&context, current, index, target);
                            if next != current {
                                (context.control.write)(next);
                            }
                        }
                    }
                })
                .on(Event::Press, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        if !is_primary_pointer(cx) {
                            return;
                        }
                        // A press on a thumb or its descendants never jumps
                        // through the track handler, also when disabled.
                        cx.stop_propagation();
                        if disabled.get() || context.disabled.get() {
                            return;
                        }
                        begin_drag(&context, index);
                        cx.capture_pointer();
                    }
                })
                .on(Event::Move, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        if disabled.get() || context.disabled.get() {
                            return;
                        }
                        if context.drag.get().is_some() {
                            // The capture stays on the pressed thumb even when
                            // the drag switched to the sibling, so any active
                            // drag updates here and stops before the track.
                            drag_update(&context, cx);
                            cx.stop_propagation();
                        }
                    }
                })
                .on(Event::Release, {
                    let context = context.clone();
                    move |cx| {
                        if context.drag.get().is_some() {
                            context.drag.set(None);
                            cx.stop_propagation();
                        }
                        cx.release_pointer();
                    }
                })
                .on(Event::Change, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        let InputEvent::Access(access) = cx.input() else {
                            return;
                        };
                        let AccessAction::SetNumericValue(target) = &access.action else {
                            return;
                        };
                        if disabled.get()
                            || context.disabled.get()
                            || cx.target() != cx.current_target()
                        {
                            return;
                        }
                        let current = context.control.read.get();
                        let next = clamp_thumb(&context, current, index, *target);
                        if next != current {
                            (context.control.write)(next);
                        }
                    }
                })
                .finish(children)
        },
    )
}
