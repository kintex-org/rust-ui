//! Typed style properties and their supporting value types.

use std::ops::BitOr;

use crate::color::{Rgba, ThemeColor};
use crate::length::Length;
use crate::theme::ThemeKeyframes;

/// CSS `display` values supported in v0.1.
///
/// # Example
///
/// ```rust
/// use rui_style::Display;
///
/// assert_ne!(Display::Flex, Display::None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Display {
    /// Block-level box.
    #[default]
    Block,
    /// Inline box.
    Inline,
    /// Inline-level block box.
    InlineBlock,
    /// Flex container.
    Flex,
    /// Inline flex container.
    InlineFlex,
    /// Grid container.
    Grid,
    /// Inline grid container.
    InlineGrid,
    /// Removes the box from layout and paint.
    None,
}

/// CSS `position` values.
///
/// # Example
///
/// ```rust
/// use rui_style::Position;
///
/// assert_eq!(Position::default(), Position::Static);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Position {
    /// Normal flow.
    #[default]
    Static,
    /// Offset relative to the normal position.
    Relative,
    /// Offset relative to the nearest positioned ancestor.
    Absolute,
    /// Positioned relative to the window.
    Fixed,
    /// Sticky positioning within a scroll container.
    Sticky,
}

/// Main-axis direction of a flex container.
///
/// # Example
///
/// ```rust
/// use rui_style::FlexDirection;
///
/// assert_eq!(FlexDirection::default(), FlexDirection::Row);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FlexDirection {
    /// Left to right in horizontal writing modes.
    #[default]
    Row,
    /// Right to left.
    RowReverse,
    /// Top to bottom.
    Column,
    /// Bottom to top.
    ColumnReverse,
}

/// Whether flex items wrap onto multiple lines.
///
/// # Example
///
/// ```rust
/// use rui_style::FlexWrap;
///
/// assert_eq!(FlexWrap::default(), FlexWrap::NoWrap);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FlexWrap {
    /// Single line.
    #[default]
    NoWrap,
    /// Wrap from top to bottom.
    Wrap,
    /// Wrap from bottom to top.
    WrapReverse,
}

/// Cross-axis alignment in flex and grid containers.
///
/// # Example
///
/// ```rust
/// use rui_style::AlignItems;
///
/// assert_eq!(AlignItems::default(), AlignItems::Stretch);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum AlignItems {
    /// Stretch items to fill the cross axis.
    #[default]
    Stretch,
    /// Align to the start of the cross axis.
    FlexStart,
    /// Align to the end of the cross axis.
    FlexEnd,
    /// Center on the cross axis.
    Center,
    /// Align baselines.
    Baseline,
}

/// Cross-axis alignment of a single flex or grid item.
///
/// # Example
///
/// ```rust
/// use rui_style::AlignSelf;
///
/// assert_eq!(AlignSelf::default(), AlignSelf::Auto);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum AlignSelf {
    /// Inherit the container alignment.
    #[default]
    Auto,
    /// Stretch to fill the line.
    Stretch,
    /// Align to the start.
    FlexStart,
    /// Align to the end.
    FlexEnd,
    /// Center on the cross axis.
    Center,
    /// Align baselines.
    Baseline,
}

/// Main-axis distribution of flex items.
///
/// # Example
///
/// ```rust
/// use rui_style::JustifyContent;
///
/// assert_eq!(JustifyContent::default(), JustifyContent::FlexStart);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum JustifyContent {
    /// Pack items at the start.
    #[default]
    FlexStart,
    /// Pack items at the end.
    FlexEnd,
    /// Center items.
    Center,
    /// Distribute space between items.
    SpaceBetween,
    /// Distribute space around items.
    SpaceAround,
    /// Distribute space evenly.
    SpaceEvenly,
}

/// Distribution of grid tracks along the block axis.
///
/// # Example
///
/// ```rust
/// use rui_style::AlignContent;
///
/// assert_eq!(AlignContent::default(), AlignContent::Stretch);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum AlignContent {
    /// Pack tracks at the start.
    FlexStart,
    /// Pack tracks at the end.
    FlexEnd,
    /// Center tracks.
    Center,
    /// Stretch auto-sized tracks.
    #[default]
    Stretch,
    /// Distribute space between tracks.
    SpaceBetween,
    /// Distribute space around tracks.
    SpaceAround,
    /// Distribute space evenly.
    SpaceEvenly,
}

/// Default alignment of grid items along the inline axis.
///
/// # Example
///
/// ```rust
/// use rui_style::JustifyItems;
///
/// assert_eq!(JustifyItems::default(), JustifyItems::Stretch);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum JustifyItems {
    /// Align items to the start.
    Start,
    /// Align items to the end.
    End,
    /// Center items.
    Center,
    /// Stretch items to fill the column.
    #[default]
    Stretch,
}

/// Alignment of a single grid item along the inline axis.
///
/// # Example
///
/// ```rust
/// use rui_style::JustifySelf;
///
/// assert_eq!(JustifySelf::default(), JustifySelf::Auto);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum JustifySelf {
    /// Inherit the container alignment.
    #[default]
    Auto,
    /// Align to the start.
    Start,
    /// Align to the end.
    End,
    /// Center the item.
    Center,
    /// Stretch to fill the column.
    Stretch,
}

/// Direction auto-placed grid items fill.
///
/// # Example
///
/// ```rust
/// use rui_style::GridAutoFlow;
///
/// assert_eq!(GridAutoFlow::default(), GridAutoFlow::Row);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum GridAutoFlow {
    /// Fill rows first.
    #[default]
    Row,
    /// Fill columns first.
    Column,
    /// Fill rows densely, backfilling holes.
    RowDense,
    /// Fill columns densely, backfilling holes.
    ColumnDense,
}

/// Overflow handling per axis.
///
/// # Example
///
/// ```rust
/// use rui_style::Overflow;
///
/// assert_eq!(Overflow::default(), Overflow::Visible);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Overflow {
    /// Content is not clipped.
    #[default]
    Visible,
    /// Content is clipped without scrollbars.
    Hidden,
    /// Content can be scrolled.
    Scroll,
    /// Content can be scrolled or clipped.
    Auto,
}

/// Overscroll behavior per axis: whether scrolling past the boundary chains
/// to an ancestor scroll container.
///
/// # Example
///
/// ```rust
/// use rui_style::Overscroll;
///
/// assert_eq!(Overscroll::default(), Overscroll::Auto);
/// assert_ne!(Overscroll::Contain, Overscroll::None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Overscroll {
    /// Scroll chaining to ancestor scroll containers is allowed.
    #[default]
    Auto,
    /// Scroll chaining is blocked; local overscroll effects are allowed.
    Contain,
    /// Scroll chaining and local overscroll effects are blocked.
    None,
}

/// Horizontal text alignment.
///
/// # Example
///
/// ```rust
/// use rui_style::TextAlign;
///
/// assert_eq!(TextAlign::default(), TextAlign::Left);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextAlign {
    /// Left-aligned.
    #[default]
    Left,
    /// Centered.
    Center,
    /// Right-aligned.
    Right,
    /// Fully justified.
    Justify,
}

/// Font style.
///
/// # Example
///
/// ```rust
/// use rui_style::FontStyle;
///
/// assert_eq!(FontStyle::default(), FontStyle::Normal);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FontStyle {
    /// Upright glyphs.
    #[default]
    Normal,
    /// Slanted italic face.
    Italic,
}

/// Text decoration lines.
///
/// # Example
///
/// ```rust
/// use rui_style::TextDecoration;
///
/// assert_eq!(TextDecoration::default(), TextDecoration::None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextDecoration {
    /// No decoration.
    #[default]
    None,
    /// Underlined text.
    Underline,
    /// Struck-through text.
    LineThrough,
}

/// White-space collapsing behavior.
///
/// # Example
///
/// ```rust
/// use rui_style::WhiteSpace;
///
/// assert_eq!(WhiteSpace::default(), WhiteSpace::Normal);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum WhiteSpace {
    /// Collapse whitespace and wrap lines.
    #[default]
    Normal,
    /// Collapse whitespace and do not wrap.
    NoWrap,
    /// Preserve whitespace and newlines.
    Pre,
    /// Preserve whitespace and wrap.
    PreWrap,
    /// Collapse spaces, preserve newlines.
    PreLine,
}

/// How overflowing text is signaled.
///
/// # Example
///
/// ```rust
/// use rui_style::TextOverflow;
///
/// assert_eq!(TextOverflow::default(), TextOverflow::Clip);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextOverflow {
    /// Clip at the content box.
    #[default]
    Clip,
    /// Show an ellipsis.
    Ellipsis,
}

/// Platform cursor shape requested by `cursor-*` utilities.
///
/// # Example
///
/// ```rust
/// use rui_style::CursorStyle;
///
/// assert_eq!(CursorStyle::default(), CursorStyle::Default);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum CursorStyle {
    /// Platform default arrow.
    #[default]
    Default,
    /// Clickable element.
    Pointer,
    /// Text insertion caret.
    Text,
    /// Crosshair.
    Crosshair,
    /// Move cursor.
    Move,
    /// Action is not allowed.
    NotAllowed,
    /// Open hand.
    Grab,
    /// Closed hand.
    Grabbing,
    /// Horizontal resize.
    ResizeHorizontal,
    /// Vertical resize.
    ResizeVertical,
    /// Diagonal resize, north-west to south-east.
    ResizeNwSe,
    /// Diagonal resize, north-east to south-west.
    ResizeNeSw,
    /// Busy indicator.
    Wait,
    /// Background busy indicator.
    Progress,
    /// Help cursor.
    Help,
}

/// `pointer-events` behavior.
///
/// # Example
///
/// ```rust
/// use rui_style::PointerEvents;
///
/// assert_eq!(PointerEvents::default(), PointerEvents::Auto);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PointerEvents {
    /// Element can be targeted by pointer input.
    #[default]
    Auto,
    /// Pointer input passes through the element.
    None,
}

/// Text selection behavior.
///
/// # Example
///
/// ```rust
/// use rui_style::UserSelect;
///
/// assert_eq!(UserSelect::default(), UserSelect::Auto);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum UserSelect {
    /// Platform default selection behavior.
    #[default]
    Auto,
    /// Selection is disabled.
    None,
    /// Text can be selected.
    Text,
    /// All content is selected as one unit.
    All,
}

/// How replaced content such as images fills its box.
///
/// # Example
///
/// ```rust
/// use rui_style::ObjectFit;
///
/// assert_eq!(ObjectFit::default(), ObjectFit::Fill);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ObjectFit {
    /// Stretch to fill the box.
    #[default]
    Fill,
    /// Preserve aspect ratio and fit inside.
    Contain,
    /// Preserve aspect ratio and cover the box.
    Cover,
    /// Draw at intrinsic size.
    None,
    /// Like `None`, but shrink if larger than the box.
    ScaleDown,
}

/// One track sizing value used inside a grid template.
///
/// # Example
///
/// ```rust
/// use rui_style::{GridTrackSize, Length};
///
/// let track = GridTrackSize::Fr(1.0);
/// assert_ne!(track, GridTrackSize::Length(Length::px(100.0)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridTrackSize {
    /// Fixed or intrinsic length.
    Length(Length),
    /// Fraction of the leftover space.
    Fr(f32),
    /// Sized by the content and the available space.
    Auto,
    /// Smallest size that fits the content.
    MinContent,
    /// Size that fits the content without excess space.
    MaxContent,
}

/// One track of a grid template.
///
/// # Example
///
/// ```rust
/// use rui_style::{GridTrack, GridTrackSize, Length};
///
/// const SIDEBAR: GridTrack = GridTrack::length(Length::px(200.0));
/// let main = GridTrack::fr(1.0);
/// let clamped = GridTrack::min_max(GridTrackSize::Length(Length::px(100.0)), GridTrackSize::Fr(1.0));
/// assert_ne!(SIDEBAR, main);
/// assert_ne!(main, clamped);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridTrack {
    /// A single track sizing value.
    Size(GridTrackSize),
    /// A track clamped between a minimum and a maximum sizing value.
    MinMax {
        /// Lower bound of the track.
        min: GridTrackSize,
        /// Upper bound of the track.
        max: GridTrackSize,
    },
}

impl GridTrack {
    /// Creates a fixed-length track.
    ///
    /// ```rust
    /// use rui_style::{GridTrack, GridTrackSize, Length};
    ///
    /// assert_eq!(GridTrack::length(Length::px(8.0)), GridTrack::Size(GridTrackSize::Length(Length::px(8.0))));
    /// ```
    pub const fn length(value: Length) -> Self {
        Self::Size(GridTrackSize::Length(value))
    }

    /// Creates a pixel-sized track.
    ///
    /// ```rust
    /// use rui_style::GridTrack;
    ///
    /// let _ = GridTrack::px(120.0);
    /// ```
    pub const fn px(value: f32) -> Self {
        Self::Size(GridTrackSize::Length(Length::Px(value)))
    }

    /// Creates a fractional track.
    ///
    /// ```rust
    /// use rui_style::GridTrack;
    ///
    /// let _ = GridTrack::fr(2.0);
    /// ```
    pub const fn fr(value: f32) -> Self {
        Self::Size(GridTrackSize::Fr(value))
    }

    /// Creates an `auto` track.
    ///
    /// ```rust
    /// use rui_style::GridTrack;
    ///
    /// let _ = GridTrack::auto();
    /// ```
    pub const fn auto() -> Self {
        Self::Size(GridTrackSize::Auto)
    }

    /// Creates a `min-content` track.
    ///
    /// ```rust
    /// use rui_style::GridTrack;
    ///
    /// let _ = GridTrack::min_content();
    /// ```
    pub const fn min_content() -> Self {
        Self::Size(GridTrackSize::MinContent)
    }

    /// Creates a `max-content` track.
    ///
    /// ```rust
    /// use rui_style::GridTrack;
    ///
    /// let _ = GridTrack::max_content();
    /// ```
    pub const fn max_content() -> Self {
        Self::Size(GridTrackSize::MaxContent)
    }

    /// Creates a `minmax(min, max)` track.
    ///
    /// ```rust
    /// use rui_style::{GridTrack, GridTrackSize, Length};
    ///
    /// let _ = GridTrack::min_max(GridTrackSize::Length(Length::px(80.0)), GridTrackSize::MaxContent);
    /// ```
    pub const fn min_max(min: GridTrackSize, max: GridTrackSize) -> Self {
        Self::MinMax { min, max }
    }
}

/// Grid template tracks.
///
/// # Example
///
/// ```rust
/// use rui_style::{GridTemplate, GridTrack};
///
/// const SIDEBAR_LAYOUT: &[GridTrack] = &[GridTrack::px(200.0), GridTrack::fr(1.0)];
/// let cols = GridTemplate::Tracks(SIDEBAR_LAYOUT);
/// assert_ne!(cols, GridTemplate::EqualColumns(2));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridTemplate {
    /// No explicit template.
    None,
    /// A number of equally sized tracks.
    EqualColumns(u16),
    /// Explicit tracks using the given sizing values.
    Tracks(&'static [GridTrack]),
}

/// Line-height value.
///
/// # Example
///
/// ```rust
/// use rui_style::LineHeight;
///
/// assert_eq!(LineHeight::default(), LineHeight::Normal);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum LineHeight {
    /// Font-provided normal line height.
    #[default]
    Normal,
    /// Multiple of the font size.
    Multiplier(f32),
    /// Fixed line height in logical pixels.
    Px(f32),
    /// Fixed line height in root `rem` units, resolved against `rem_px`.
    Rem(f32),
}

/// Displacement below which a spring counts as settled, in value units.
const SPRING_REST_DELTA: f32 = 0.01;
/// Speed below which a spring counts as settled, in value units per second.
const SPRING_REST_SPEED: f32 = 0.1;
/// Longest time a spring transition runs before it snaps to its target.
const SPRING_MAX_SECS: f32 = 10.0;

/// How the rest envelope of a spring decays over time.
enum EnvelopeDecay {
    /// `e^(-rate * t)`, for the under-damped and over-damped regimes.
    Exp(f32),
    /// `(1 + omega0 * t) * e^(-omega0 * t)`, for the critically damped regime.
    Critical(f32),
}

impl EnvelopeDecay {
    fn factor(&self, t: f32) -> f32 {
        match *self {
            Self::Exp(rate) => (-rate * t).exp(),
            Self::Critical(omega0) => (1.0 + omega0 * t) * (-omega0 * t).exp(),
        }
    }
}

/// Decaying upper bounds for the distance from the target and the speed of a
/// spring started with `|from - to| = displacement` and `|v0| = velocity`.
///
/// Each regime bounds its four basis functions by a monotone decreasing
/// factor times a constant, so once both bounds fall below the rest
/// thresholds no later step can leave the rest band either.
/// `Spring::settling_time` stops its scan there, which keeps the result
/// identical to scanning to the cap.
struct RestEnvelope {
    decay: EnvelopeDecay,
    /// Coefficient of the distance bound.
    distance: f32,
    /// Coefficient of the speed bound.
    speed: f32,
}

impl RestEnvelope {
    fn bounds(&self, t: f32) -> (f32, f32) {
        let factor = self.decay.factor(t);
        (factor * self.distance, factor * self.speed)
    }
}

/// Parameters of a damped spring oscillator used as a transition timing.
///
/// A spring moves a value toward its target with a stiffness, a damping
/// coefficient, and a mass instead of following a fixed-duration curve. The
/// runtime samples the closed-form solution of the oscillator, so a spring
/// transition can be retargeted mid-flight while keeping its velocity.
///
/// The class and theme parsers reject zero, negative, or non-finite
/// parameters. A `Spring` constructed directly with invalid parameters falls
/// back to the default parameters when sampled.
///
/// # Example
///
/// ```rust
/// use rui_style::Spring;
///
/// let spring = Spring::new(170.0, 26.0, 1.0);
/// assert_eq!(spring.mass, 1.0);
/// assert_eq!(Spring::default(), spring);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Spring stiffness.
    pub stiffness: f32,
    /// Damping coefficient.
    pub damping: f32,
    /// Moving mass.
    pub mass: f32,
}

impl Spring {
    /// Creates spring parameters.
    ///
    /// ```rust
    /// use rui_style::Spring;
    ///
    /// let spring = Spring::new(100.0, 20.0, 2.0);
    /// assert_eq!(spring.stiffness, 100.0);
    /// ```
    pub const fn new(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness,
            damping,
            mass,
        }
    }

    /// Computes acceleration for a displacement from rest and current velocity.
    ///
    /// ```rust
    /// use rui_style::Spring;
    ///
    /// let spring = Spring::new(100.0, 20.0, 1.0);
    /// let accel = spring.acceleration(1.0, 0.0);
    /// assert_eq!(accel, -100.0);
    /// ```
    pub fn acceleration(&self, displacement: f32, velocity: f32) -> f32 {
        if self.mass <= f32::EPSILON {
            return 0.0;
        }
        (-(self.stiffness * displacement) - self.damping * velocity) / self.mass
    }

    /// Returns whether all parameters are finite and greater than zero.
    pub(crate) fn is_valid(&self) -> bool {
        self.stiffness.is_finite()
            && self.damping.is_finite()
            && self.mass.is_finite()
            && self.stiffness > 0.0
            && self.damping > 0.0
            && self.mass > 0.0
    }

    /// Returns the parameters used for sampling, replacing invalid values
    /// with the defaults.
    fn sanitized(&self) -> (f32, f32, f32) {
        let positive = |value: f32, default: f32| {
            if value.is_finite() && value > 0.0 {
                value
            } else {
                default
            }
        };
        (
            positive(self.stiffness, 170.0),
            positive(self.damping, 26.0),
            positive(self.mass, 1.0),
        )
    }

    /// Evaluates the closed-form basis functions `A(t)` and `B(t)` of the
    /// oscillator at `t` seconds, so that the displacement from the target is
    /// `x(t) - to = A(t) * (from - to) + B(t) * v0`.
    ///
    /// `A(0) = 1` and `B(0) = 0`; both decay to zero as `t` grows. The
    /// solution covers the under-damped, critically damped, and over-damped
    /// regimes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::Spring;
    ///
    /// let spring = Spring::new(170.0, 26.0, 1.0);
    /// let (a, b) = spring.basis(0.0);
    /// assert_eq!((a, b), (1.0, 0.0));
    /// let (a, b) = spring.basis(10.0);
    /// assert!(a.abs() < 0.01 && b.abs() < 0.01);
    /// ```
    pub fn basis(&self, t: f32) -> (f32, f32) {
        let (k, c, m) = self.sanitized();
        let t = t.max(0.0);
        let omega0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());
        if (zeta - 1.0).abs() < 1e-4 {
            // Critically damped: d(t) = (d0 + (v0 + omega0 * d0) * t) * e^(-omega0 * t).
            let e = (-omega0 * t).exp();
            ((1.0 + omega0 * t) * e, t * e)
        } else if zeta < 1.0 {
            // Under-damped: oscillation with frequency omega_d inside an
            // exponentially decaying envelope.
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let e = (-zeta * omega0 * t).exp();
            let cos = (omega_d * t).cos();
            let sin = (omega_d * t).sin();
            (
                e * (cos + (zeta * omega0 / omega_d) * sin),
                e * sin / omega_d,
            )
        } else {
            // Over-damped: two exponential roots, the slower one dominates
            // the tail.
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega0 * (zeta - s);
            let r2 = -omega0 * (zeta + s);
            let e1 = (r1 * t).exp();
            let e2 = (r2 * t).exp();
            ((r1 * e2 - r2 * e1) / (r1 - r2), (e1 - e2) / (r1 - r2))
        }
    }

    /// Evaluates the derivatives `A'(t)` and `B'(t)` of the basis functions at
    /// `t` seconds, so that the velocity is
    /// `x'(t) = A'(t) * (from - to) + B'(t) * v0`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::Spring;
    ///
    /// let spring = Spring::new(170.0, 26.0, 1.0);
    /// let (da, db) = spring.basis_velocity(0.0);
    /// assert_eq!((da, db), (0.0, 1.0));
    /// ```
    pub fn basis_velocity(&self, t: f32) -> (f32, f32) {
        let (k, c, m) = self.sanitized();
        let t = t.max(0.0);
        let omega0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());
        if (zeta - 1.0).abs() < 1e-4 {
            let e = (-omega0 * t).exp();
            (-(omega0 * omega0) * t * e, (1.0 - omega0 * t) * e)
        } else if zeta < 1.0 {
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let e = (-zeta * omega0 * t).exp();
            let cos = (omega_d * t).cos();
            let sin = (omega_d * t).sin();
            (
                -e * (omega0 * omega0 / omega_d) * sin,
                e * (cos - (zeta * omega0 / omega_d) * sin),
            )
        } else {
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega0 * (zeta - s);
            let r2 = -omega0 * (zeta + s);
            let e1 = (r1 * t).exp();
            let e2 = (r2 * t).exp();
            (
                r1 * r2 * (e2 - e1) / (r1 - r2),
                (r1 * e1 - r2 * e2) / (r1 - r2),
            )
        }
    }

    /// Returns the rest envelope for a spring started with the given absolute
    /// displacement and velocity. The regime conditions match `basis` and
    /// `basis_velocity` exactly.
    fn rest_envelope(&self, displacement: f32, velocity: f32) -> RestEnvelope {
        let (k, c, m) = self.sanitized();
        let omega0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());
        if (zeta - 1.0).abs() < 1e-4 {
            // With g = (1 + omega0 t) e^(-omega0 t): |A| = g,
            // |B| = t e^(-omega0 t) <= g / omega0, |A'| <= omega0 g, |B'| <= g.
            RestEnvelope {
                decay: EnvelopeDecay::Critical(omega0),
                distance: displacement + velocity / omega0,
                speed: omega0 * displacement + velocity,
            }
        } else if zeta < 1.0 {
            // With a = zeta * omega0 and w = omega_d, e^(-a t) bounds all four
            // basis functions times a constant.
            let a = zeta * omega0;
            let w = omega0 * (1.0 - zeta * zeta).sqrt();
            let amplitude = (1.0 + (a / w) * (a / w)).sqrt();
            RestEnvelope {
                decay: EnvelopeDecay::Exp(a),
                distance: amplitude * displacement + velocity / w,
                speed: (omega0 * omega0 / w) * displacement + amplitude * velocity,
            }
        } else {
            // With the slower root l1 = omega0 (zeta - s) and
            // s = sqrt(zeta^2 - 1), e^(-l1 t) bounds all four basis functions
            // times a constant.
            let s = (zeta * zeta - 1.0).sqrt();
            let l1 = omega0 * (zeta - s);
            let zeta_over_s = zeta / s;
            RestEnvelope {
                decay: EnvelopeDecay::Exp(l1),
                distance: zeta_over_s * displacement + velocity / (omega0 * s),
                speed: (omega0 / s) * displacement + zeta_over_s * velocity,
            }
        }
    }

    /// Returns the time after which the oscillator stays within the rest
    /// thresholds of its target, capped at 10 seconds.
    ///
    /// `displacement` is the initial distance from the target (`from - to`)
    /// and `velocity` the initial speed, both in value units. The result is
    /// zero when the oscillator starts at rest at the target. A transition
    /// uses this as its duration, so `is_done`, `end_time`, and the idle
    /// checks work unchanged.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::Spring;
    ///
    /// let spring = Spring::new(170.0, 26.0, 1.0);
    /// assert_eq!(spring.settling_time(0.0, 0.0).as_secs_f32(), 0.0);
    /// let settled = spring.settling_time(100.0, 0.0);
    /// assert!(settled.as_secs_f32() > 0.1 && settled.as_secs_f32() <= 10.0);
    /// ```
    pub fn settling_time(&self, displacement: f32, velocity: f32) -> std::time::Duration {
        use std::time::Duration;
        if displacement == 0.0 && velocity == 0.0 {
            return Duration::ZERO;
        }
        if !displacement.is_finite() || !velocity.is_finite() {
            return Duration::ZERO;
        }
        const STEP_SECS: f32 = 0.001;
        let envelope = self.rest_envelope(displacement.abs(), velocity.abs());
        // The last time the true signal leaves the rest band; the scan tracks
        // it because an oscillation can cross the band several times.
        let mut last_exceed: Option<f32> = None;
        let mut t = 0.0;
        while t <= SPRING_MAX_SECS {
            // Both bounds decay monotonically, so once they stay below half
            // the rest band no later step can leave the band either. Stopping
            // here gives the same result as scanning to the cap.
            let (bound_distance, bound_speed) = envelope.bounds(t);
            if bound_distance <= SPRING_REST_DELTA * 0.5 && bound_speed <= SPRING_REST_SPEED * 0.5 {
                break;
            }
            let (a, b) = self.basis(t);
            let (da, db) = self.basis_velocity(t);
            let d = a * displacement + b * velocity;
            let v = da * displacement + db * velocity;
            if d.abs() > SPRING_REST_DELTA || v.abs() > SPRING_REST_SPEED {
                last_exceed = Some(t);
            }
            t += STEP_SECS;
        }
        match last_exceed {
            Some(last) => Duration::from_secs_f32((last + STEP_SECS).min(SPRING_MAX_SECS)),
            None => Duration::ZERO,
        }
    }
}

impl Default for Spring {
    fn default() -> Self {
        Self {
            stiffness: 170.0,
            damping: 26.0,
            mass: 1.0,
        }
    }
}

/// Timing function for transitions and animations.
///
/// # Example
///
/// ```rust
/// use rui_style::{Easing, Spring};
///
/// assert_eq!(Easing::Linear.sample(0.5), 0.5);
/// assert!((Easing::EaseIn.sample(0.5) - 0.5).abs() > 0.01);
/// assert_eq!(Easing::Spring(Spring::default()).sample(0.0), 0.0);
/// assert_eq!(Easing::Spring(Spring::default()).sample(1.0), 1.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Easing {
    /// Constant velocity.
    Linear,
    /// Default ease curve.
    #[default]
    Ease,
    /// Slow start.
    EaseIn,
    /// Slow end.
    EaseOut,
    /// Slow start and end.
    EaseInOut,
    /// Custom cubic Bezier control points `[x1, y1, x2, y2]`.
    CubicBezier([f32; 4]),
    /// A damped spring oscillator.
    ///
    /// Transitions sample the closed-form solution in seconds and take the
    /// spring's settling time as their duration, ignoring `duration-*`.
    /// Keyframe segments and scalar animations use [`Easing::sample`], which
    /// stretches a unit spring (from 0 to 1, starting at rest) over the
    /// normalized progress.
    Spring(Spring),
}

impl Easing {
    /// Evaluates the easing curve at normalized progress `t`.
    ///
    /// ```rust
    /// use rui_style::Easing;
    ///
    /// assert_eq!(Easing::Linear.sample(0.25), 0.25);
    /// assert_eq!(Easing::EaseIn.sample(0.0), 0.0);
    /// ```
    pub fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::Ease => cubic_bezier(0.25, 0.1, 0.25, 1.0, t),
            Self::EaseIn => cubic_bezier(0.42, 0.0, 1.0, 1.0, t),
            Self::EaseOut => cubic_bezier(0.0, 0.0, 0.58, 1.0, t),
            Self::EaseInOut => cubic_bezier(0.42, 0.0, 0.58, 1.0, t),
            Self::CubicBezier([x1, y1, x2, y2]) => cubic_bezier(x1, y1, x2, y2, t),
            Self::Spring(spring) => spring_easing_sample(spring, t),
        }
    }
}

/// Samples a spring as a normalized easing curve: a unit spring from 0 to 1
/// starting at rest, stretched so that `t = 1` reaches its settling time.
/// The curve can overshoot above 1 for under-damped springs, like the
/// cubic-bezier curves with y control points outside `[0, 1]`.
fn spring_easing_sample(spring: Spring, t: f32) -> f32 {
    if t >= 1.0 {
        return 1.0;
    }
    let settle = unit_spring_settling_secs(&spring);
    if settle <= 0.0 {
        return t;
    }
    1.0 - spring.basis(t * settle).0
}

/// Returns the cached settling time of the unit spring (from 0 to 1, starting
/// at rest) for these parameters, in seconds.
fn unit_spring_settling_secs(spring: &Spring) -> f32 {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Cache = HashMap<(u32, u32, u32), f32>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let key = (
        spring.stiffness.to_bits(),
        spring.damping.to_bits(),
        spring.mass.to_bits(),
    );
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    *guard
        .entry(key)
        .or_insert_with(|| spring.settling_time(-1.0, 0.0).as_secs_f32())
}

fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut s = t;
    for _ in 0..24 {
        let x = bezier(x1, x2, s);
        if (x - t).abs() < 1.0e-5 {
            break;
        }
        if x < t {
            lo = s;
        } else {
            hi = s;
        }
        s = (lo + hi) * 0.5;
    }
    bezier(y1, y2, s)
}

fn bezier(p1: f32, p2: f32, s: f32) -> f32 {
    let inv = 1.0 - s;
    3.0 * inv * inv * s * p1 + 3.0 * inv * s * s * p2 + s * s * s
}

/// 2D transform applied at paint time.
///
/// Translation is stored as a `Length` so percentage offsets stay symbolic for
/// layout and paint. Each component has its own `Prop` variant, so utilities
/// such as `scale-95` and `translate-x-2` do not overwrite each other.
///
/// Hit-testing inverse-transforms the pointer point, so transformed elements
/// receive pointer events at their painted position. Published bounds
/// (`NodeRef::bounds`, `TreeHandle::bounds`, accessibility bounds) stay
/// layout-based plus scroll offsets and do not include the transform, so
/// pointer targets derived from them land at the untransformed position.
///
/// # Example
///
/// ```rust
/// use rui_style::{Length, Transform};
///
/// let t = Transform { translate_x: Length::px(4.0), ..Transform::IDENTITY };
/// assert_eq!(t.scale_x, 1.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Horizontal translation, in pixels or percent.
    pub translate_x: Length,
    /// Vertical translation, in pixels or percent.
    pub translate_y: Length,
    /// Horizontal scale factor.
    pub scale_x: f32,
    /// Vertical scale factor.
    pub scale_y: f32,
    /// Clockwise rotation in degrees.
    pub rotate_deg: f32,
}

impl Transform {
    /// Identity transform.
    pub const IDENTITY: Self = Self {
        translate_x: Length::Px(0.0),
        translate_y: Length::Px(0.0),
        scale_x: 1.0,
        scale_y: 1.0,
        rotate_deg: 0.0,
    };
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Drop shadow declaration with a theme color.
///
/// Several shadows are grouped in a `&'static [Shadow]` and set with
/// `Prop::Shadow`. Colors are resolved against the active color mode during
/// style resolution.
///
/// # Example
///
/// ```rust
/// use rui_style::{Rgba, Shadow, ThemeColor};
///
/// const CARD: Shadow = Shadow::new(0.0, 4.0, 12.0, 0.0, ThemeColor::same(Rgba::new(0.0, 0.0, 0.0, 0.2)));
/// assert!(!CARD.inset);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Horizontal offset in logical pixels.
    pub offset_x: f32,
    /// Vertical offset in logical pixels.
    pub offset_y: f32,
    /// Blur radius in logical pixels.
    pub blur: f32,
    /// Spread radius in logical pixels.
    pub spread: f32,
    /// Shadow color as a light/dark theme token.
    pub color: ThemeColor,
    /// Whether the shadow is drawn inside the box.
    pub inset: bool,
}

impl Shadow {
    /// Creates an outer shadow.
    ///
    /// ```rust
    /// use rui_style::{Rgba, Shadow, ThemeColor};
    ///
    /// let s = Shadow::new(0.0, 2.0, 4.0, 0.0, ThemeColor::same(Rgba::BLACK));
    /// assert_eq!(s.blur, 4.0);
    /// ```
    pub const fn new(
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        spread: f32,
        color: ThemeColor,
    ) -> Self {
        Self {
            offset_x,
            offset_y,
            blur,
            spread,
            color,
            inset: false,
        }
    }

    /// Creates an inset shadow.
    ///
    /// ```rust
    /// use rui_style::{Rgba, Shadow, ThemeColor};
    ///
    /// let s = Shadow::inset(0.0, 1.0, 2.0, 0.0, ThemeColor::same(Rgba::BLACK));
    /// assert!(s.inset);
    /// ```
    pub const fn inset(
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        spread: f32,
        color: ThemeColor,
    ) -> Self {
        Self {
            offset_x,
            offset_y,
            blur,
            spread,
            color,
            inset: true,
        }
    }
}

/// Set of animatable properties listed in a transition.
///
/// # Example
///
/// ```rust
/// use rui_style::TransitionProperties;
///
/// let set = TransitionProperties::COLOR | TransitionProperties::OPACITY;
/// assert!(set.contains(TransitionProperties::COLOR));
/// assert!(!set.contains(TransitionProperties::SHADOW));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TransitionProperties(u8);

impl TransitionProperties {
    /// Empty property set; nothing is transitioned.
    pub const NONE: Self = Self(0);
    /// Transitions color values (background, foreground, border, outline, ring).
    pub const COLOR: Self = Self(1 << 0);
    /// Transitions element opacity.
    pub const OPACITY: Self = Self(1 << 1);
    /// Transitions the paint-time transform.
    pub const TRANSFORM: Self = Self(1 << 2);
    /// Transitions box shadow values.
    pub const SHADOW: Self = Self(1 << 3);
    /// Transitions layout bounds: the node animates from its previous to its
    /// new position and size (`transition-layout`). Not part of `transition`
    /// or `transition-all`; opt in explicitly.
    pub const LAYOUT: Self = Self(1 << 4);

    /// Returns the union of two property sets.
    ///
    /// ```rust
    /// use rui_style::TransitionProperties;
    ///
    /// let set = TransitionProperties::COLOR.union(TransitionProperties::TRANSFORM);
    /// assert!(set.contains(TransitionProperties::TRANSFORM));
    /// ```
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns whether every property in `other` is part of this set.
    ///
    /// ```rust
    /// use rui_style::TransitionProperties;
    ///
    /// assert!(TransitionProperties::SHADOW.contains(TransitionProperties::SHADOW));
    /// ```
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether the set is empty.
    ///
    /// ```rust
    /// use rui_style::TransitionProperties;
    ///
    /// assert!(TransitionProperties::NONE.is_empty());
    /// ```
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for TransitionProperties {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// CSS-style transition descriptor assembled from separate properties.
///
/// # Example
///
/// ```rust
/// use rui_style::{Easing, Transition, TransitionProperties};
///
/// let t = Transition::new(150.0, 0.0, Easing::EaseOut).with_properties(TransitionProperties::OPACITY);
/// assert_eq!(t.duration_ms, 150.0);
/// assert!(t.properties.contains(TransitionProperties::OPACITY));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    /// Set of animated properties.
    pub properties: TransitionProperties,
    /// Duration in milliseconds.
    pub duration_ms: f32,
    /// Delay before the transition starts, in milliseconds.
    pub delay_ms: f32,
    /// Timing function.
    pub easing: Easing,
}

impl Transition {
    /// Creates a transition descriptor without animatable properties.
    ///
    /// ```rust
    /// use rui_style::{Easing, Transition};
    ///
    /// let t = Transition::new(200.0, 25.0, Easing::Linear);
    /// assert_eq!(t.delay_ms, 25.0);
    /// ```
    pub const fn new(duration_ms: f32, delay_ms: f32, easing: Easing) -> Self {
        Self {
            properties: TransitionProperties::NONE,
            duration_ms,
            delay_ms,
            easing,
        }
    }

    /// Sets the animated property set.
    ///
    /// ```rust
    /// use rui_style::{Transition, TransitionProperties};
    ///
    /// let t = Transition::default().with_properties(TransitionProperties::COLOR);
    /// assert!(t.properties.contains(TransitionProperties::COLOR));
    /// ```
    pub const fn with_properties(mut self, properties: TransitionProperties) -> Self {
        self.properties = properties;
        self
    }
}

impl Default for Transition {
    fn default() -> Self {
        Self {
            properties: TransitionProperties::NONE,
            duration_ms: 0.0,
            delay_ms: 0.0,
            easing: Easing::Linear,
        }
    }
}

/// Named animation token.
///
/// # Example
///
/// ```rust
/// use rui_style::{Animation, Easing};
///
/// const FADE: Animation = Animation::new("fade-in", 150.0, Easing::EaseOut);
/// assert_eq!(FADE.name, "fade-in");
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animation {
    /// Animation name, resolved by the animation runtime.
    pub name: &'static str,
    /// Duration in milliseconds.
    pub duration_ms: f32,
    /// Delay in milliseconds.
    pub delay_ms: f32,
    /// Timing function.
    pub easing: Easing,
    /// Number of iterations; `f32::INFINITY` repeats forever.
    pub iterations: f32,
}

impl Animation {
    /// Creates a single-iteration animation.
    ///
    /// ```rust
    /// use rui_style::{Animation, Easing};
    ///
    /// let a = Animation::new("spin", 600.0, Easing::Linear);
    /// assert_eq!(a.iterations, 1.0);
    /// ```
    pub const fn new(name: &'static str, duration_ms: f32, easing: Easing) -> Self {
        Self {
            name,
            duration_ms,
            delay_ms: 0.0,
            easing,
            iterations: 1.0,
        }
    }
}

/// One value of an `animate-in` or `animate-out` animation.
///
/// `animate-in` runs from these values to the computed style of the element,
/// `animate-out` runs from the computed style to them. Several values combine,
/// for example `fade-in-0 zoom-in-95 slide-in-from-top-2`.
///
/// # Example
///
/// ```rust
/// use rui_style::{AnimationMotion, Prop, Theme, parse_class};
///
/// let class = parse_class("animate-in zoom-in-95", &Theme::default()).unwrap();
/// assert!(class.decls.iter().any(|decl| {
///     decl.prop == Prop::EnterMotion(AnimationMotion::Scale(0.95))
/// }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnimationMotion {
    /// Opacity from `0.0` to `1.0`, as in `fade-in-0`.
    Opacity(f32),
    /// Scale factor on both axes, as in `zoom-in-95`.
    Scale(f32),
    /// Horizontal offset, as in `slide-in-from-left-2`.
    TranslateX(Length),
    /// Vertical offset, as in `slide-in-from-top-2`.
    TranslateY(Length),
}

/// Direction of a linear gradient.
///
/// # Example
///
/// ```rust
/// use rui_style::GradientDirection;
///
/// assert_eq!(GradientDirection::default(), GradientDirection::ToBottom);
/// assert_eq!(GradientDirection::ToRight.angle_deg(), 90.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum GradientDirection {
    /// Toward the top edge (0°).
    ToTop,
    /// Toward the top-right corner (45°).
    ToTopRight,
    /// Toward the right edge (90°).
    ToRight,
    /// Toward the bottom-right corner (135°).
    ToBottomRight,
    /// Toward the bottom edge (180°).
    #[default]
    ToBottom,
    /// Toward the bottom-left corner (225°).
    ToBottomLeft,
    /// Toward the left edge (270°).
    ToLeft,
    /// Toward the top-left corner (315°).
    ToTopLeft,
}

impl GradientDirection {
    /// Returns the gradient direction in degrees, where `0` points up.
    ///
    /// ```rust
    /// use rui_style::GradientDirection;
    ///
    /// assert_eq!(GradientDirection::ToTop.angle_deg(), 0.0);
    /// assert_eq!(GradientDirection::ToBottom.angle_deg(), 180.0);
    /// ```
    pub const fn angle_deg(self) -> f32 {
        match self {
            Self::ToTop => 0.0,
            Self::ToTopRight => 45.0,
            Self::ToRight => 90.0,
            Self::ToBottomRight => 135.0,
            Self::ToBottom => 180.0,
            Self::ToBottomLeft => 225.0,
            Self::ToLeft => 270.0,
            Self::ToTopLeft => 315.0,
        }
    }
}

/// Resolved linear gradient with up to three stops and optional positions.
///
/// This is the computed form built by `ComputedStyle::background_gradient`.
/// The declaration side uses separate `Prop` variants for direction, stops, and
/// positions, with stop colors expressed as `ThemeColor`.
///
/// # Example
///
/// ```rust
/// use rui_style::{GradientDirection, LinearGradient, Rgba};
///
/// let g = LinearGradient::new(GradientDirection::ToRight, Rgba::BLACK, Rgba::WHITE);
/// assert_eq!(g.direction, GradientDirection::ToRight);
/// assert_eq!(g.to_position, 100.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearGradient {
    /// Direction of the gradient.
    pub direction: GradientDirection,
    /// Color at the start stop.
    pub from: Rgba,
    /// Position of the start stop in percent (`0.0..=100.0`).
    pub from_position: f32,
    /// Optional middle stop color.
    pub via: Option<Rgba>,
    /// Position of the middle stop in percent, when present.
    pub via_position: Option<f32>,
    /// Color at the end stop.
    pub to: Rgba,
    /// Position of the end stop in percent (`0.0..=100.0`).
    pub to_position: f32,
}

impl LinearGradient {
    /// Creates a two-stop gradient with default positions (`0%` and `100%`).
    ///
    /// ```rust
    /// use rui_style::{GradientDirection, LinearGradient, Rgba};
    ///
    /// let g = LinearGradient::new(GradientDirection::ToBottom, Rgba::TRANSPARENT, Rgba::BLACK);
    /// assert_eq!(g.to, Rgba::BLACK);
    /// ```
    pub const fn new(direction: GradientDirection, from: Rgba, to: Rgba) -> Self {
        Self {
            direction,
            from,
            from_position: 0.0,
            via: None,
            via_position: None,
            to,
            to_position: 100.0,
        }
    }

    /// Adds a middle stop.
    ///
    /// ```rust
    /// use rui_style::{GradientDirection, LinearGradient, Rgba};
    ///
    /// let g = LinearGradient::new(GradientDirection::ToRight, Rgba::BLACK, Rgba::WHITE)
    ///     .with_via(Rgba::new(0.5, 0.5, 0.5, 1.0), Some(50.0));
    /// assert_eq!(g.via_position, Some(50.0));
    /// ```
    pub const fn with_via(mut self, via: Rgba, position: Option<f32>) -> Self {
        self.via = Some(via);
        self.via_position = position;
        self
    }

    /// Sets the positions of the start and end stops in percent.
    ///
    /// ```rust
    /// use rui_style::{GradientDirection, LinearGradient, Rgba};
    ///
    /// let g = LinearGradient::new(GradientDirection::ToRight, Rgba::BLACK, Rgba::WHITE)
    ///     .with_positions(10.0, 90.0);
    /// assert_eq!(g.from_position, 10.0);
    /// ```
    pub const fn with_positions(mut self, from: f32, to: f32) -> Self {
        self.from_position = from;
        self.to_position = to;
        self
    }
}

/// A single style property assignment.
///
/// Each variant writes exactly one field of `ComputedStyle`. Composite
/// utilities are split into separate variants so that independent utilities (for
/// example `scale-x-95` and `translate-x-2`, or gradient direction and stops) do
/// not overwrite each other. A class is a list of declarations, and merge
/// semantics operate per condition and field. `Prop` is const-constructible so
/// classes can live in `const` items.
///
/// # Example
///
/// ```rust
/// use rui_style::{Display, Length, Prop};
///
/// const DISPLAY_FLEX: Prop = Prop::Display(Display::Flex);
/// const PADDING: Prop = Prop::PaddingLeft(Length::px(8.0));
/// assert_ne!(DISPLAY_FLEX, PADDING);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prop {
    /// Sets `display`.
    Display(Display),
    /// Sets `position`.
    Position(Position),
    /// Sets the top inset.
    InsetTop(Length),
    /// Sets the right inset.
    InsetRight(Length),
    /// Sets the bottom inset.
    InsetBottom(Length),
    /// Sets the left inset.
    InsetLeft(Length),
    /// Sets the paint order within the stacking context.
    ZIndex(i32),
    /// Sets `flex-direction`.
    FlexDirection(FlexDirection),
    /// Sets `flex-wrap`.
    FlexWrap(FlexWrap),
    /// Sets `flex-grow`.
    FlexGrow(f32),
    /// Sets `flex-shrink`.
    FlexShrink(f32),
    /// Sets `flex-basis`.
    FlexBasis(Length),
    /// Sets `align-items`.
    AlignItems(AlignItems),
    /// Sets `align-self`.
    AlignSelf(AlignSelf),
    /// Sets `justify-content`.
    JustifyContent(JustifyContent),
    /// Sets `align-content` for grid containers.
    AlignContent(AlignContent),
    /// Sets `justify-items` for grid containers.
    JustifyItems(JustifyItems),
    /// Sets `justify-self` for a grid item.
    JustifySelf(JustifySelf),
    /// Sets the visual order within a flex or grid container.
    Order(i32),
    /// Sets the row gap.
    RowGap(Length),
    /// Sets the column gap.
    ColumnGap(Length),
    /// Sets horizontal spacing between children; evaluated by `rui-layout`.
    SpaceX(Length),
    /// Sets vertical spacing between children; evaluated by `rui-layout`.
    SpaceY(Length),
    /// Sets the grid column template.
    GridColumns(GridTemplate),
    /// Sets the grid row template.
    GridRows(GridTemplate),
    /// Sets how many columns a grid item spans.
    GridColumnSpan(u16),
    /// Sets how many rows a grid item spans.
    GridRowSpan(u16),
    /// Sets the start column line of a grid item.
    GridColumnStart(i16),
    /// Clears the start column line, as produced by `col-start-auto`.
    ClearGridColumnStart,
    /// Sets the end column line of a grid item.
    GridColumnEnd(i16),
    /// Clears the end column line, as produced by `col-end-auto`.
    ClearGridColumnEnd,
    /// Sets the start row line of a grid item.
    GridRowStart(i16),
    /// Clears the start row line, as produced by `row-start-auto`.
    ClearGridRowStart,
    /// Sets the end row line of a grid item.
    GridRowEnd(i16),
    /// Clears the end row line, as produced by `row-end-auto`.
    ClearGridRowEnd,
    /// Sets how auto-placed grid items fill the grid.
    GridAutoFlow(GridAutoFlow),
    /// Sets horizontal overflow handling.
    OverflowX(Overflow),
    /// Sets vertical overflow handling.
    OverflowY(Overflow),
    /// Sets horizontal overscroll behavior.
    OverscrollX(Overscroll),
    /// Sets vertical overscroll behavior.
    OverscrollY(Overscroll),
    /// Sets `width`.
    Width(Length),
    /// Sets `height`.
    Height(Length),
    /// Sets `min-width`.
    MinWidth(Length),
    /// Sets `min-height`.
    MinHeight(Length),
    /// Sets `max-width`.
    MaxWidth(Length),
    /// Sets `max-height`.
    MaxHeight(Length),
    /// Sets the preferred aspect ratio as width divided by height.
    AspectRatio(f32),
    /// Clears the preferred aspect ratio, as produced by `aspect-auto`.
    ClearAspectRatio,
    /// Sets padding on the top edge.
    PaddingTop(Length),
    /// Sets padding on the right edge.
    PaddingRight(Length),
    /// Sets padding on the bottom edge.
    PaddingBottom(Length),
    /// Sets padding on the left edge.
    PaddingLeft(Length),
    /// Sets the top margin.
    MarginTop(Length),
    /// Sets the right margin.
    MarginRight(Length),
    /// Sets the bottom margin.
    MarginBottom(Length),
    /// Sets the left margin.
    MarginLeft(Length),
    /// Sets how replaced content fills its box.
    ObjectFit(ObjectFit),
    /// Sets the font family name.
    FontFamily(&'static str),
    /// Sets the font size; `Px`, `Rem`, and `Percent` resolve to pixels.
    FontSize(Length),
    /// Sets the font weight, for example `400` or `700`.
    FontWeight(u16),
    /// Sets the font style.
    FontStyle(FontStyle),
    /// Sets the line height directly, as produced by the
    /// `text-<size>/<line-height>` slash form. Does not affect other
    /// line height declarations.
    LineHeight(LineHeight),
    /// Sets the line height from a `leading-*` utility.
    ///
    /// The last matching `ExplicitLineHeight` also supplies the value that
    /// `ImpliedLineHeight` declarations resolve to, so an explicit `leading-*`
    /// wins over the line height implied by `text-*` size tokens regardless
    /// of order or breakpoint variants.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::{LineHeight, Prop};
    ///
    /// const LEADING_NONE: Prop = Prop::ExplicitLineHeight(LineHeight::Multiplier(1.0));
    /// assert!(matches!(LEADING_NONE, Prop::ExplicitLineHeight(_)));
    /// ```
    ExplicitLineHeight(LineHeight),
    /// Sets the line height implied by a `text-*` size token.
    ///
    /// Resolves to the last matching `ExplicitLineHeight` value when a
    /// `leading-*` utility matches, and to its own value otherwise.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::{LineHeight, Prop};
    ///
    /// const TEXT_SM: Prop = Prop::ImpliedLineHeight(LineHeight::Rem(1.25));
    /// assert!(matches!(TEXT_SM, Prop::ImpliedLineHeight(_)));
    /// ```
    ImpliedLineHeight(LineHeight),
    /// Sets extra letter spacing in logical pixels.
    LetterSpacing(f32),
    /// Sets extra letter spacing in em, resolved against the final font size.
    LetterSpacingEm(f32),
    /// Sets horizontal text alignment.
    TextAlign(TextAlign),
    /// Sets text decoration.
    TextDecoration(TextDecoration),
    /// Sets white-space collapsing behavior.
    WhiteSpace(WhiteSpace),
    /// Sets how overflowing text is signaled.
    TextOverflow(TextOverflow),
    /// Clamps text to at most the given number of lines.
    LineClamp(u32),
    /// Clears the line clamp, as produced by `line-clamp-none`.
    ClearLineClamp,
    /// Sets the background color from a theme token.
    BackgroundColor(ThemeColor),
    /// Sets the direction of the background linear gradient.
    GradientDirection(GradientDirection),
    /// Sets the start stop color of the background linear gradient.
    GradientFrom(ThemeColor),
    /// Sets the start stop position in percent.
    GradientFromPosition(f32),
    /// Sets the optional middle stop color of the background linear gradient.
    GradientVia(ThemeColor),
    /// Sets the middle stop position in percent.
    GradientViaPosition(f32),
    /// Sets the end stop color of the background linear gradient.
    GradientTo(ThemeColor),
    /// Sets the end stop position in percent.
    GradientToPosition(f32),
    /// Removes all gradient stops, as produced by `bg-none`.
    ClearGradient,
    /// Sets the top border width; `Rem` resolves against `rem_px`.
    BorderTopWidth(Length),
    /// Sets the right border width; `Rem` resolves against `rem_px`.
    BorderRightWidth(Length),
    /// Sets the bottom border width; `Rem` resolves against `rem_px`.
    BorderBottomWidth(Length),
    /// Sets the left border width; `Rem` resolves against `rem_px`.
    BorderLeftWidth(Length),
    /// Sets the border color from a theme token.
    BorderColor(ThemeColor),
    /// Sets the top-left corner radius.
    BorderTopLeftRadius(Length),
    /// Sets the top-right corner radius.
    BorderTopRightRadius(Length),
    /// Sets the bottom-right corner radius.
    BorderBottomRightRadius(Length),
    /// Sets the bottom-left corner radius.
    BorderBottomLeftRadius(Length),
    /// Sets the outline width; `Rem` resolves against `rem_px`.
    OutlineWidth(Length),
    /// Sets the outline color from a theme token.
    OutlineColor(ThemeColor),
    /// Sets the outline offset; `Rem` resolves against `rem_px`.
    OutlineOffset(Length),
    /// Sets the focus-ring width; `Rem` resolves against `rem_px`.
    RingWidth(Length),
    /// Sets the focus-ring color from a theme token.
    RingColor(ThemeColor),
    /// Sets the focus-ring offset; `Rem` resolves against `rem_px`.
    RingOffset(Length),
    /// Sets one or more box shadows.
    Shadow(&'static [Shadow]),
    /// Sets element opacity, `0.0..=1.0`.
    Opacity(f32),
    /// Sets the blur radius; `Rem` resolves against `rem_px`.
    Blur(Length),
    /// Sets the backdrop blur radius; `Rem` resolves against `rem_px`.
    BackdropBlur(Length),
    /// Sets the horizontal translation.
    TranslateX(Length),
    /// Sets the vertical translation.
    TranslateY(Length),
    /// Sets the horizontal scale factor.
    ScaleX(f32),
    /// Sets the vertical scale factor.
    ScaleY(f32),
    /// Sets the clockwise rotation in degrees.
    Rotate(f32),
    /// Sets the set of transitioned properties.
    TransitionProperties(TransitionProperties),
    /// Sets the transition duration in milliseconds.
    TransitionDuration(f32),
    /// Sets the transition delay in milliseconds.
    TransitionDelay(f32),
    /// Sets the transition timing function.
    TransitionEasing(Easing),
    /// Sets the animation descriptor.
    Animation(Animation),
    /// Sets the animation descriptor together with theme-defined keyframes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::{Animation, Easing, Prop, ThemeKeyframeStop, ThemeKeyframes};
    ///
    /// const KEYFRAMES: ThemeKeyframes = ThemeKeyframes::new(&[
    ///     ThemeKeyframeStop { opacity: Some(0.0), ..ThemeKeyframeStop::new(0.0) },
    ///     ThemeKeyframeStop { opacity: Some(1.0), ..ThemeKeyframeStop::new(1.0) },
    /// ]);
    /// let prop = Prop::AnimationWithKeyframes(Animation::new("flash", 200.0, Easing::Linear), KEYFRAMES);
    /// assert!(matches!(prop, Prop::AnimationWithKeyframes(_, _)));
    /// ```
    AnimationWithKeyframes(Animation, ThemeKeyframes),
    /// Sets one start value of `animate-in`.
    EnterMotion(AnimationMotion),
    /// Sets one end value of `animate-out`.
    ExitMotion(AnimationMotion),
    /// Clears the animation descriptor, as produced by `animate-none`.
    ClearAnimation,
    /// Sets the cursor style.
    Cursor(CursorStyle),
    /// Sets pointer-events behavior.
    PointerEvents(PointerEvents),
    /// Sets text selection behavior.
    UserSelect(UserSelect),
    /// Sets the foreground (text) color from a theme token.
    Foreground(ThemeColor),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Reference scan over the full cap, without the envelope early exit.
    fn scanned_settling_time(spring: &Spring, displacement: f32, velocity: f32) -> Duration {
        if displacement == 0.0 && velocity == 0.0 {
            return Duration::ZERO;
        }
        if !displacement.is_finite() || !velocity.is_finite() {
            return Duration::ZERO;
        }
        const STEP_SECS: f32 = 0.001;
        let mut last_exceed: Option<f32> = None;
        let mut t = 0.0;
        while t <= SPRING_MAX_SECS {
            let (a, b) = spring.basis(t);
            let (da, db) = spring.basis_velocity(t);
            let d = a * displacement + b * velocity;
            let v = da * displacement + db * velocity;
            if d.abs() > SPRING_REST_DELTA || v.abs() > SPRING_REST_SPEED {
                last_exceed = Some(t);
            }
            t += STEP_SECS;
        }
        match last_exceed {
            Some(last) => Duration::from_secs_f32((last + STEP_SECS).min(SPRING_MAX_SECS)),
            None => Duration::ZERO,
        }
    }

    #[test]
    fn settling_time_matches_the_full_scan() {
        // All three regimes, both sides of the critical boundary, and
        // parameters that fall back to the defaults when sanitized.
        let springs = [
            Spring::new(170.0, 26.0, 1.0),
            Spring::new(100.0, 20.0, 1.0),
            Spring::new(100.0, 10.0, 1.0),
            Spring::new(100.0, 60.0, 1.0),
            Spring::new(10.0, 1.0, 1.0),
            Spring::new(1000.0, 200.0, 2.0),
            Spring::new(30.0, 12.0, 3.0),
            Spring::new(100.0, 19.998, 1.0),
            Spring::new(100.0, 20.002, 1.0),
            Spring::new(0.0, -5.0, f32::NAN),
        ];
        let displacements = [0.0, 0.005, -0.05, 1.0, -100.0, 10000.0];
        let velocities = [0.0, 0.05, -5.0, 500.0, -20000.0];
        for spring in &springs {
            for displacement in displacements {
                for velocity in velocities {
                    assert_eq!(
                        spring.settling_time(displacement, velocity),
                        scanned_settling_time(spring, displacement, velocity),
                        "spring {spring:?} with displacement {displacement} and velocity {velocity}",
                    );
                }
            }
        }
    }
}
