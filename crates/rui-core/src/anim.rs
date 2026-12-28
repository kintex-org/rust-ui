//! Animation timing primitives used by the frame pipeline.
//!
//! This module provides the runtime side of the style system's `transition-*`,
//! `duration-*`, `ease-*`, and `animate-*` utilities. Transitions interpolate
//! color, opacity, transform, and shadow values when the resolved style changes;
//! keyframe animations play named sequences such as `spin` or `fade-in`. All
//! sampling is driven by an explicit `Instant`, so tests can supply a virtual
//! clock and stay deterministic.

use std::time::{Duration, Instant};

use rui_style::{
    Animation, ComputedStyle, Easing, Length, ResolvedShadow, Rgba, Theme, ThemeKeyframeStop,
    ThemeKeyframes, Transform, TransitionProperties,
};

use crate::geom::Size;

/// Running scalar animation from `from` to `to`.
///
/// # Example
///
/// ```rust
/// use std::time::{Duration, Instant};
/// use rui_core::anim::AnimationState;
/// use rui_style::Easing;
///
/// let start = Instant::now();
/// let anim = AnimationState::new(0.0, 1.0, start, Duration::from_millis(100), Easing::Linear);
/// assert_eq!(anim.sample(start), 0.0);
/// assert_eq!(anim.sample(start + Duration::from_millis(50)), 0.5);
/// assert!(anim.is_done(start + Duration::from_millis(150)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationState {
    /// Start value.
    pub from: f32,
    /// End value.
    pub to: f32,
    /// Absolute start time.
    pub start: Instant,
    /// Total duration.
    pub duration: Duration,
    /// Easing curve.
    pub easing: Easing,
}

impl AnimationState {
    /// Creates a new scalar animation.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::AnimationState;
    /// use rui_style::Easing;
    ///
    /// let anim = AnimationState::new(0.0, 10.0, Instant::now(), Duration::from_millis(200), Easing::EaseOut);
    /// assert_eq!(anim.to, 10.0);
    /// ```
    pub const fn new(
        from: f32,
        to: f32,
        start: Instant,
        duration: Duration,
        easing: Easing,
    ) -> Self {
        Self {
            from,
            to,
            start,
            duration,
            easing,
        }
    }

    /// Samples the animated value at `now`.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::AnimationState;
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let anim = AnimationState::new(0.0, 100.0, start, Duration::from_millis(100), Easing::Linear);
    /// let value = anim.sample(start + Duration::from_millis(25));
    /// assert_eq!(value, 25.0);
    /// ```
    pub fn sample(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let duration = self.duration.as_secs_f32();
        let t = (elapsed / duration).clamp(0.0, 1.0);
        let eased = self.easing.sample(t);
        self.from + (self.to - self.from) * eased
    }

    /// Returns whether the animation has reached or passed its end time.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::AnimationState;
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let anim = AnimationState::new(0.0, 1.0, start, Duration::from_millis(10), Easing::Linear);
    /// assert!(!anim.is_done(start));
    /// assert!(anim.is_done(start + Duration::from_millis(10)));
    /// ```
    pub fn is_done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.duration
    }
}

/// Parameters of a damped spring oscillator.
///
/// The type is defined in `rui-style` (where the `Easing::Spring` timing
/// lives) and re-exported here so animation code can name
/// `rui_core::anim::Spring`.
pub use rui_style::Spring;

/// Which style property an animation drives.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::AnimProperty;
///
/// assert_eq!(AnimProperty::Background as usize, 0);
/// assert_eq!(AnimProperty::Opacity as usize, 5);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AnimProperty {
    /// Background color.
    Background = 0,
    /// Foreground (text) color; inherited by children without their own color.
    Foreground = 1,
    /// Border color.
    BorderColor = 2,
    /// Outline color.
    OutlineColor = 3,
    /// Focus-ring color.
    RingColor = 4,
    /// Element opacity.
    Opacity = 5,
    /// Paint-time transform.
    Transform = 6,
    /// Box shadow list.
    Shadow = 7,
}

/// Number of animatable properties; used for fixed-size storage.
pub(crate) const PROPERTY_COUNT: usize = 8;

impl AnimProperty {
    /// All animatable properties in declaration order.
    pub(crate) const ALL: [AnimProperty; PROPERTY_COUNT] = [
        AnimProperty::Background,
        AnimProperty::Foreground,
        AnimProperty::BorderColor,
        AnimProperty::OutlineColor,
        AnimProperty::RingColor,
        AnimProperty::Opacity,
        AnimProperty::Transform,
        AnimProperty::Shadow,
    ];

    /// The transition property flag that covers this property.
    pub(crate) fn transition_flag(self) -> TransitionProperties {
        match self {
            AnimProperty::Background
            | AnimProperty::Foreground
            | AnimProperty::BorderColor
            | AnimProperty::OutlineColor
            | AnimProperty::RingColor => TransitionProperties::COLOR,
            AnimProperty::Opacity => TransitionProperties::OPACITY,
            AnimProperty::Transform => TransitionProperties::TRANSFORM,
            AnimProperty::Shadow => TransitionProperties::SHADOW,
        }
    }

    /// Bit mask used to track which properties a keyframe animation drives.
    pub(crate) fn mask(self) -> u8 {
        1 << (self as u8)
    }
}

/// A length with an absolute and a percentage component, like CSS `calc()`.
///
/// Mixed pixel/percentage translations interpolate component by component and
/// are resolved against the element size when they are consumed (paint and hit
/// testing), so `translate-x-full -> translate-x-6` ends at 24px on any element
/// width instead of snapping or using an invented reference basis.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::CalcLength;
///
/// let half = CalcLength::percent(50.0);
/// assert_eq!(half.resolve(200.0), 100.0);
/// let mixed = CalcLength { px: 12.0, percent: 50.0 };
/// assert_eq!(mixed.resolve(200.0), 112.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalcLength {
    /// Absolute pixel component.
    pub px: f32,
    /// Percentage component of the element size on the respective axis.
    pub percent: f32,
}

impl CalcLength {
    /// Zero length.
    pub const ZERO: Self = Self {
        px: 0.0,
        percent: 0.0,
    };

    /// An absolute pixel length.
    pub const fn px(value: f32) -> Self {
        Self {
            px: value,
            percent: 0.0,
        }
    }

    /// A percentage length.
    pub const fn percent(value: f32) -> Self {
        Self {
            px: 0.0,
            percent: value,
        }
    }

    /// Resolves the length against `basis` (element width for x, height for y).
    ///
    /// ```rust
    /// use rui_core::anim::CalcLength;
    ///
    /// assert_eq!(CalcLength::px(24.0).resolve(200.0), 24.0);
    /// assert_eq!(CalcLength::percent(100.0).resolve(200.0), 200.0);
    /// ```
    pub fn resolve(self, basis: f32) -> f32 {
        self.px + self.percent / 100.0 * basis
    }

    /// Interpolates both components independently, like CSS `calc()`.
    fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            px: self.px + (other.px - self.px) * t,
            percent: self.percent + (other.percent - self.percent) * t,
        }
    }
}

impl From<Length> for CalcLength {
    fn from(length: Length) -> Self {
        match length {
            Length::Px(value) => Self::px(value),
            // Rem is normalized against the 16px root size used throughout the
            // style system.
            Length::Rem(value) => Self::px(value * 16.0),
            Length::Percent(value) => Self::percent(value),
            Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => {
                Self::ZERO
            }
        }
    }
}

/// A paint-time transform with calc-aware translations.
///
/// Translations keep their pixel and percentage components separate until they
/// are resolved against the element size via [`AnimTransform::resolve`], which
/// is what both painting and hit testing use.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::{AnimTransform, CalcLength};
/// use rui_core::geom::Size;
///
/// let transform = AnimTransform {
///     translate_x: CalcLength::percent(100.0),
///     ..AnimTransform::IDENTITY
/// };
/// let resolved = transform.resolve(Size::new(200.0, 100.0));
/// assert_eq!(resolved.translate_x, rui_style::Length::Px(200.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimTransform {
    /// Horizontal translation.
    pub translate_x: CalcLength,
    /// Vertical translation.
    pub translate_y: CalcLength,
    /// Horizontal scale factor.
    pub scale_x: f32,
    /// Vertical scale factor.
    pub scale_y: f32,
    /// Clockwise rotation in degrees.
    pub rotate_deg: f32,
}

impl AnimTransform {
    /// Identity transform.
    pub const IDENTITY: Self = Self {
        translate_x: CalcLength::ZERO,
        translate_y: CalcLength::ZERO,
        scale_x: 1.0,
        scale_y: 1.0,
        rotate_deg: 0.0,
    };

    /// Resolves the translations against the element `size`, producing the
    /// absolute transform used by painting and hit testing.
    pub fn resolve(&self, size: Size) -> Transform {
        Transform {
            translate_x: Length::Px(self.translate_x.resolve(size.width)),
            translate_y: Length::Px(self.translate_y.resolve(size.height)),
            scale_x: self.scale_x,
            scale_y: self.scale_y,
            rotate_deg: self.rotate_deg,
        }
    }

    /// Interpolates two transforms component by component.
    fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            translate_x: self.translate_x.lerp(other.translate_x, t),
            translate_y: self.translate_y.lerp(other.translate_y, t),
            scale_x: self.scale_x + (other.scale_x - self.scale_x) * t,
            scale_y: self.scale_y + (other.scale_y - self.scale_y) * t,
            rotate_deg: self.rotate_deg + (other.rotate_deg - self.rotate_deg) * t,
        }
    }
}

impl From<Transform> for AnimTransform {
    fn from(transform: Transform) -> Self {
        Self {
            translate_x: transform.translate_x.into(),
            translate_y: transform.translate_y.into(),
            scale_x: transform.scale_x,
            scale_y: transform.scale_y,
            rotate_deg: transform.rotate_deg,
        }
    }
}

/// A value that can be interpolated by the animation system.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::AnimValue;
/// use rui_style::Rgba;
///
/// let a = AnimValue::Color(Rgba::BLACK);
/// let b = AnimValue::Color(Rgba::WHITE);
/// let mid = a.lerp(&b, 0.5);
/// assert_eq!(mid, AnimValue::Color(Rgba::new(0.5, 0.5, 0.5, 1.0)));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum AnimValue {
    /// An sRGB color value.
    Color(Rgba),
    /// A scalar value such as opacity.
    Scalar(f32),
    /// A paint-time transform.
    Transform(AnimTransform),
    /// A list of resolved box shadows.
    Shadows(Vec<ResolvedShadow>),
}

impl AnimValue {
    /// Linearly interpolates between two values of the same kind.
    ///
    /// When the variants differ, the target is returned for `t >= 0.5` and the
    /// source otherwise. Transform translations interpolate their pixel and
    /// percentage components independently (CSS `calc()` semantics). Shadow
    /// lists interpolate pairwise; a shorter list is padded with a transparent
    /// shadow of the same inset kind, and an inset mismatch snaps at the
    /// midpoint.
    ///
    /// ```rust
    /// use rui_core::anim::AnimValue;
    ///
    /// let a = AnimValue::Scalar(0.0);
    /// let b = AnimValue::Scalar(1.0);
    /// assert_eq!(a.lerp(&b, 0.25), AnimValue::Scalar(0.25));
    /// ```
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        match (self, other) {
            (Self::Color(a), Self::Color(b)) => Self::Color(a.lerp(*b, t)),
            (Self::Scalar(a), Self::Scalar(b)) => Self::Scalar(a + (b - a) * t),
            (Self::Transform(a), Self::Transform(b)) => Self::Transform(a.lerp(*b, t)),
            (Self::Shadows(a), Self::Shadows(b)) => Self::Shadows(lerp_shadow_lists(a, b, t)),
            (_, target) => {
                if t < 0.5 {
                    self.clone()
                } else {
                    target.clone()
                }
            }
        }
    }

    /// Returns a zero value of the same kind, used as a neutral velocity.
    pub(crate) fn zero_like(&self) -> Self {
        match self {
            Self::Color(_) => Self::Color(Rgba::new(0.0, 0.0, 0.0, 0.0)),
            Self::Scalar(_) => Self::Scalar(0.0),
            Self::Transform(_) => Self::Transform(AnimTransform {
                translate_x: CalcLength::ZERO,
                translate_y: CalcLength::ZERO,
                scale_x: 0.0,
                scale_y: 0.0,
                rotate_deg: 0.0,
            }),
            Self::Shadows(list) => Self::Shadows(list.iter().map(|_| zero_shadow()).collect()),
        }
    }
}

/// Interpolates two shadow lists pairwise, padding the shorter list with a
/// transparent shadow of the same inset kind.
fn lerp_shadow_lists(a: &[ResolvedShadow], b: &[ResolvedShadow], t: f32) -> Vec<ResolvedShadow> {
    let len = a.len().max(b.len());
    (0..len)
        .map(|index| match (a.get(index), b.get(index)) {
            (Some(x), Some(y)) => lerp_shadow(*x, *y, t),
            (Some(x), None) => lerp_shadow(*x, transparent_shadow(*x), t),
            (None, Some(y)) => lerp_shadow(transparent_shadow(*y), *y, t),
            (None, None) => unreachable!("index below max length"),
        })
        .collect()
}

/// A fully transparent copy of `shadow`, keeping its geometry and inset kind.
fn transparent_shadow(shadow: ResolvedShadow) -> ResolvedShadow {
    ResolvedShadow {
        color: Rgba {
            a: 0.0,
            ..shadow.color
        },
        ..shadow
    }
}

fn lerp_shadow(a: ResolvedShadow, b: ResolvedShadow, t: f32) -> ResolvedShadow {
    ResolvedShadow {
        offset_x: a.offset_x + (b.offset_x - a.offset_x) * t,
        offset_y: a.offset_y + (b.offset_y - a.offset_y) * t,
        blur: a.blur + (b.blur - a.blur) * t,
        spread: a.spread + (b.spread - a.spread) * t,
        color: a.color.lerp(b.color, t),
        // An inset mismatch cannot interpolate; it snaps at the midpoint.
        inset: if t < 0.5 { a.inset } else { b.inset },
    }
}

/// A shadow with all-zero geometry and a transparent color, used as a neutral
/// velocity and padding entry.
fn zero_shadow() -> ResolvedShadow {
    ResolvedShadow {
        offset_x: 0.0,
        offset_y: 0.0,
        blur: 0.0,
        spread: 0.0,
        color: Rgba::new(0.0, 0.0, 0.0, 0.0),
        inset: false,
    }
}

/// Pads three shadow lists to a common length for component-wise math:
/// missing `from`/`to` entries become transparent shadows of the other side
/// (like `lerp_shadow_lists`), missing velocities become zero shadows.
fn shadow_triplet(
    from: &[ResolvedShadow],
    to: &[ResolvedShadow],
    v0: &[ResolvedShadow],
    index: usize,
) -> (ResolvedShadow, ResolvedShadow, ResolvedShadow) {
    let f_raw = from.get(index).copied();
    let t_raw = to.get(index).copied();
    let f = f_raw.unwrap_or_else(|| transparent_shadow(t_raw.unwrap_or_else(zero_shadow)));
    let t = t_raw.unwrap_or_else(|| transparent_shadow(f_raw.unwrap_or_else(zero_shadow)));
    let v = v0.get(index).copied().unwrap_or_else(zero_shadow);
    (f, t, v)
}

/// Component-wise velocity `(newer - older) / dt_secs` between two sampled
/// values of the same kind.
fn anim_velocity(older: &AnimValue, newer: &AnimValue, dt_secs: f32) -> AnimValue {
    if dt_secs <= 0.0 || !dt_secs.is_finite() {
        return older.zero_like();
    }
    let inv = 1.0 / dt_secs;
    match (older, newer) {
        (AnimValue::Scalar(a), AnimValue::Scalar(b)) => AnimValue::Scalar((b - a) * inv),
        (AnimValue::Color(a), AnimValue::Color(b)) => AnimValue::Color(Rgba::new(
            (b.r - a.r) * inv,
            (b.g - a.g) * inv,
            (b.b - a.b) * inv,
            (b.a - a.a) * inv,
        )),
        (AnimValue::Transform(a), AnimValue::Transform(b)) => AnimValue::Transform(AnimTransform {
            translate_x: CalcLength {
                px: (b.translate_x.px - a.translate_x.px) * inv,
                percent: (b.translate_x.percent - a.translate_x.percent) * inv,
            },
            translate_y: CalcLength {
                px: (b.translate_y.px - a.translate_y.px) * inv,
                percent: (b.translate_y.percent - a.translate_y.percent) * inv,
            },
            scale_x: (b.scale_x - a.scale_x) * inv,
            scale_y: (b.scale_y - a.scale_y) * inv,
            rotate_deg: (b.rotate_deg - a.rotate_deg) * inv,
        }),
        (AnimValue::Shadows(a), AnimValue::Shadows(b)) => {
            let len = a.len().max(b.len());
            let empty: &[ResolvedShadow] = &[];
            let shadows = (0..len)
                .map(|index| {
                    let (a, b, _) = shadow_triplet(a, b, empty, index);
                    ResolvedShadow {
                        offset_x: (b.offset_x - a.offset_x) * inv,
                        offset_y: (b.offset_y - a.offset_y) * inv,
                        blur: (b.blur - a.blur) * inv,
                        spread: (b.spread - a.spread) * inv,
                        color: Rgba::new(
                            (b.color.r - a.color.r) * inv,
                            (b.color.g - a.color.g) * inv,
                            (b.color.b - a.color.b) * inv,
                            (b.color.a - a.color.a) * inv,
                        ),
                        inset: false,
                    }
                })
                .collect();
            AnimValue::Shadows(shadows)
        }
        _ => older.zero_like(),
    }
}

/// Combines a spring transition's endpoints and initial velocity with the
/// closed-form basis values: `x = to + a * (from - to) + b * v0`, applied per
/// component. Opacity and color channels are clamped to `[0, 1]`; transform
/// and shadow geometry may overshoot, which is the visible spring effect.
fn spring_combine(from: &AnimValue, to: &AnimValue, v0: &AnimValue, a: f32, b: f32) -> AnimValue {
    match (from, to) {
        (AnimValue::Scalar(f), AnimValue::Scalar(t)) => {
            let v = match v0 {
                AnimValue::Scalar(v) => *v,
                _ => 0.0,
            };
            AnimValue::Scalar((t + a * (f - t) + b * v).clamp(0.0, 1.0))
        }
        (AnimValue::Color(f), AnimValue::Color(t)) => {
            let v = match v0 {
                AnimValue::Color(v) => *v,
                _ => Rgba::new(0.0, 0.0, 0.0, 0.0),
            };
            let channel = |f: f32, t: f32, v: f32| (t + a * (f - t) + b * v).clamp(0.0, 1.0);
            AnimValue::Color(Rgba::new(
                channel(f.r, t.r, v.r),
                channel(f.g, t.g, v.g),
                channel(f.b, t.b, v.b),
                channel(f.a, t.a, v.a),
            ))
        }
        (AnimValue::Transform(f), AnimValue::Transform(t)) => {
            let v = match v0 {
                AnimValue::Transform(v) => *v,
                _ => AnimTransform {
                    translate_x: CalcLength::ZERO,
                    translate_y: CalcLength::ZERO,
                    scale_x: 0.0,
                    scale_y: 0.0,
                    rotate_deg: 0.0,
                },
            };
            let component = |f: f32, t: f32, v: f32| t + a * (f - t) + b * v;
            AnimValue::Transform(AnimTransform {
                translate_x: CalcLength {
                    px: component(f.translate_x.px, t.translate_x.px, v.translate_x.px),
                    percent: component(
                        f.translate_x.percent,
                        t.translate_x.percent,
                        v.translate_x.percent,
                    ),
                },
                translate_y: CalcLength {
                    px: component(f.translate_y.px, t.translate_y.px, v.translate_y.px),
                    percent: component(
                        f.translate_y.percent,
                        t.translate_y.percent,
                        v.translate_y.percent,
                    ),
                },
                scale_x: component(f.scale_x, t.scale_x, v.scale_x),
                scale_y: component(f.scale_y, t.scale_y, v.scale_y),
                rotate_deg: component(f.rotate_deg, t.rotate_deg, v.rotate_deg),
            })
        }
        (AnimValue::Shadows(f), AnimValue::Shadows(t)) => {
            let empty: &[ResolvedShadow] = &[];
            let v = match v0 {
                AnimValue::Shadows(v) => v.as_slice(),
                _ => empty,
            };
            let len = f.len().max(t.len());
            let shadows = (0..len)
                .map(|index| {
                    let (f, t, v) = shadow_triplet(f, t, v, index);
                    let component = |f: f32, t: f32, v: f32| t + a * (f - t) + b * v;
                    let channel =
                        |f: f32, t: f32, v: f32| (t + a * (f - t) + b * v).clamp(0.0, 1.0);
                    ResolvedShadow {
                        offset_x: component(f.offset_x, t.offset_x, v.offset_x),
                        offset_y: component(f.offset_y, t.offset_y, v.offset_y),
                        blur: component(f.blur, t.blur, v.blur),
                        spread: component(f.spread, t.spread, v.spread),
                        color: Rgba::new(
                            channel(f.color.r, t.color.r, v.color.r),
                            channel(f.color.g, t.color.g, v.color.g),
                            channel(f.color.b, t.color.b, v.color.b),
                            channel(f.color.a, t.color.a, v.color.a),
                        ),
                        // An inset mismatch cannot interpolate; it follows the
                        // nearer endpoint like the curve lerp does.
                        inset: if a >= 0.5 { f.inset } else { t.inset },
                    }
                })
                .collect();
            AnimValue::Shadows(shadows)
        }
        // Mismatched kinds cannot interpolate; snap at the midpoint of the
        // decaying basis, like `AnimValue::lerp` does.
        _ => {
            if a >= 0.5 {
                from.clone()
            } else {
                to.clone()
            }
        }
    }
}

/// Returns the settling time of a spring transition from `from` to `to` with
/// initial velocity `v0`: the slowest component decides, so every component
/// has settled when the transition ends.
fn spring_settling_duration(
    spring: &Spring,
    from: &AnimValue,
    to: &AnimValue,
    v0: &AnimValue,
) -> Duration {
    let mut worst = Duration::ZERO;
    let mut consider = |displacement: f32, velocity: f32| {
        let time = spring.settling_time(displacement, velocity);
        if time > worst {
            worst = time;
        }
    };
    match (from, to, v0) {
        (AnimValue::Scalar(f), AnimValue::Scalar(t), AnimValue::Scalar(v)) => {
            consider(f - t, *v);
        }
        (AnimValue::Color(f), AnimValue::Color(t), AnimValue::Color(v)) => {
            consider(f.r - t.r, v.r);
            consider(f.g - t.g, v.g);
            consider(f.b - t.b, v.b);
            consider(f.a - t.a, v.a);
        }
        (AnimValue::Transform(f), AnimValue::Transform(t), AnimValue::Transform(v)) => {
            consider(f.translate_x.px - t.translate_x.px, v.translate_x.px);
            consider(
                f.translate_x.percent - t.translate_x.percent,
                v.translate_x.percent,
            );
            consider(f.translate_y.px - t.translate_y.px, v.translate_y.px);
            consider(
                f.translate_y.percent - t.translate_y.percent,
                v.translate_y.percent,
            );
            consider(f.scale_x - t.scale_x, v.scale_x);
            consider(f.scale_y - t.scale_y, v.scale_y);
            consider(f.rotate_deg - t.rotate_deg, v.rotate_deg);
        }
        (AnimValue::Shadows(f), AnimValue::Shadows(t), AnimValue::Shadows(v)) => {
            let len = f.len().max(t.len());
            for index in 0..len {
                let (f, t, v) = shadow_triplet(f, t, v, index);
                consider(f.offset_x - t.offset_x, v.offset_x);
                consider(f.offset_y - t.offset_y, v.offset_y);
                consider(f.blur - t.blur, v.blur);
                consider(f.spread - t.spread, v.spread);
                consider(f.color.r - t.color.r, v.color.r);
                consider(f.color.g - t.color.g, v.color.g);
                consider(f.color.b - t.color.b, v.color.b);
                consider(f.color.a - t.color.a, v.color.a);
            }
        }
        _ => {}
    }
    worst
}

/// A running transition for a single animatable property.
///
/// Transitions support clean reversal: calling [`Transition::retarget`] while a
/// transition is in flight starts a new transition from the currently displayed
/// value toward the new target, so the animation never jumps.
///
/// # Example
///
/// ```rust
/// use std::time::{Duration, Instant};
/// use rui_core::anim::{AnimValue, Transition};
/// use rui_style::Easing;
///
/// let start = Instant::now();
/// let mut t = Transition::new(
///     AnimValue::Scalar(0.0),
///     AnimValue::Scalar(1.0),
///     start,
///     Duration::from_millis(100),
///     Duration::ZERO,
///     Easing::Linear,
/// );
/// assert_eq!(t.sample(start + Duration::from_millis(50)), AnimValue::Scalar(0.5));
/// // Reverse mid-flight: continue from 0.5 back down to 0.0.
/// t.retarget(AnimValue::Scalar(0.0), start + Duration::from_millis(50), Duration::from_millis(100), Duration::ZERO, Easing::Linear);
/// assert_eq!(t.sample(start + Duration::from_millis(50)), AnimValue::Scalar(0.5));
/// assert_eq!(t.sample(start + Duration::from_millis(100)), AnimValue::Scalar(0.25));
/// ```
#[derive(Clone, Debug)]
pub struct Transition {
    from: AnimValue,
    to: AnimValue,
    /// Initial velocity per component, carried over on retargeting when the
    /// new timing is a spring without delay. Zero otherwise.
    v0: AnimValue,
    start: Instant,
    duration: Duration,
    delay: Duration,
    easing: Easing,
}

impl Transition {
    /// Creates a new transition from `from` to `to`.
    ///
    /// The initial velocity is zero; use
    /// [`Transition::with_initial_velocity`] to carry velocity over into a
    /// spring. When `easing` is a spring, `duration` is replaced by the
    /// spring's settling time there.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     Instant::now(),
    ///     Duration::from_millis(150),
    ///     Duration::ZERO,
    ///     Easing::EaseOut,
    /// );
    /// assert_eq!(t.target(), AnimValue::Scalar(1.0));
    /// ```
    pub fn new(
        from: AnimValue,
        to: AnimValue,
        start: Instant,
        duration: Duration,
        delay: Duration,
        easing: Easing,
    ) -> Self {
        let v0 = from.zero_like();
        Self {
            from,
            to,
            v0,
            start,
            duration,
            delay,
            easing,
        }
    }

    /// Sets the initial velocity and, for a spring easing, replaces the
    /// duration with the settling time of the slowest component.
    ///
    /// Springs ignore the requested `duration-*`: the end comes from the
    /// spring's settling time (capped at 10 s). Passing a velocity lets a
    /// retargeted spring continue with the speed the interrupted transition
    /// had, so the motion stays continuous in value and velocity.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::{Easing, Spring};
    ///
    /// let start = Instant::now();
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(150),
    ///     Duration::ZERO,
    ///     Easing::Spring(Spring::default()),
    /// )
    /// .with_initial_velocity(AnimValue::Scalar(2.0));
    /// // The duration is the settling time, not the requested 150 ms.
    /// assert!(t.end_time() > start + Duration::from_millis(150));
    /// assert_eq!(t.sample(start), AnimValue::Scalar(0.0));
    /// ```
    pub fn with_initial_velocity(mut self, velocity: AnimValue) -> Self {
        self.v0 = velocity;
        if let Easing::Spring(spring) = self.easing {
            self.duration = spring_settling_duration(&spring, &self.from, &self.to, &self.v0);
        }
        self
    }

    /// Returns the target value of this transition.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     Instant::now(),
    ///     Duration::from_millis(150),
    ///     Duration::ZERO,
    ///     Easing::Linear,
    /// );
    /// assert_eq!(t.target(), AnimValue::Scalar(1.0));
    /// ```
    pub fn target(&self) -> AnimValue {
        self.to.clone()
    }

    /// Samples the transitioned value at `now`.
    ///
    /// During the delay period the `from` value is returned. After the duration
    /// elapses the `to` value is returned.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(100),
    ///     Duration::from_millis(50),
    ///     Easing::Linear,
    /// );
    /// assert_eq!(t.sample(start + Duration::from_millis(25)), AnimValue::Scalar(0.0));
    /// assert_eq!(t.sample(start + Duration::from_millis(100)), AnimValue::Scalar(0.5));
    /// ```
    pub fn sample(&self, now: Instant) -> AnimValue {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < self.delay {
            return self.from.clone();
        }
        let active = elapsed - self.delay;
        if self.duration.is_zero() || active >= self.duration {
            return self.to.clone();
        }
        if let Easing::Spring(spring) = self.easing {
            // Springs run on the closed-form solution in seconds; the
            // duration is the settling time computed at start.
            let seconds = active.as_secs_f32();
            let (a, b) = spring.basis(seconds);
            return spring_combine(&self.from, &self.to, &self.v0, a, b);
        }
        let t = active.as_secs_f32() / self.duration.as_secs_f32();
        let eased = self.easing.sample(t);
        self.from.lerp(&self.to, eased)
    }

    /// Returns whether the transition has finished (delay plus duration elapsed).
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(100),
    ///     Duration::from_millis(50),
    ///     Easing::Linear,
    /// );
    /// assert!(!t.is_done(start + Duration::from_millis(149)));
    /// assert!(t.is_done(start + Duration::from_millis(150)));
    /// ```
    pub fn is_done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.delay + self.duration
    }

    /// Returns whether the transition is past its delay and still running.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(100),
    ///     Duration::from_millis(50),
    ///     Easing::Linear,
    /// );
    /// assert!(!t.is_active(start + Duration::from_millis(25)));
    /// assert!(t.is_active(start + Duration::from_millis(75)));
    /// assert!(!t.is_active(start + Duration::from_millis(200)));
    /// ```
    pub fn is_active(&self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.start);
        elapsed >= self.delay && elapsed < self.delay + self.duration
    }

    /// Returns the absolute time at which this transition finishes.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(100),
    ///     Duration::from_millis(50),
    ///     Easing::Linear,
    /// );
    /// assert_eq!(t.end_time(), start + Duration::from_millis(150));
    /// ```
    pub fn end_time(&self) -> Instant {
        self.start + self.delay + self.duration
    }

    /// Returns the time at which the platform should wake next.
    ///
    /// During the delay phase this is the delay end (`start + delay`) so the
    /// platform wakes when the animation becomes active instead of sleeping
    /// through the whole animation. Once active, it is the end time.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(100),
    ///     Duration::from_millis(50),
    ///     Easing::Linear,
    /// );
    /// // During the delay: wake at the delay end.
    /// assert_eq!(t.wakeup_time(start + Duration::from_millis(25)), start + Duration::from_millis(50));
    /// // Once active: wake at the end.
    /// assert_eq!(t.wakeup_time(start + Duration::from_millis(75)), start + Duration::from_millis(150));
    /// ```
    pub fn wakeup_time(&self, now: Instant) -> Instant {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < self.delay {
            self.start + self.delay
        } else {
            self.end_time()
        }
    }

    /// Retargets the transition toward `new_to`, starting from the value that
    /// is currently displayed at `now`.
    ///
    /// This is what makes reversal clean: instead of jumping to the new target,
    /// the transition continues from the current interpolated value. When the
    /// new timing is a spring without delay, the current velocity carries over
    /// per component (also when the interrupted transition used a Bezier
    /// curve), so the motion stays continuous in value and velocity. For a
    /// spring the `duration` argument is ignored; the settling time is used.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let mut t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(100),
    ///     Duration::ZERO,
    ///     Easing::Linear,
    /// );
    /// let mid = start + Duration::from_millis(50);
    /// t.retarget(AnimValue::Scalar(0.0), mid, Duration::from_millis(100), Duration::ZERO, Easing::Linear);
    /// assert_eq!(t.sample(mid), AnimValue::Scalar(0.5));
    /// ```
    pub fn retarget(
        &mut self,
        new_to: AnimValue,
        now: Instant,
        duration: Duration,
        delay: Duration,
        easing: Easing,
    ) {
        let current = self.sample(now);
        let velocity = self.velocity_at(now);
        let carry = matches!(easing, Easing::Spring(_)) && delay.is_zero();
        let v0 = if carry { velocity } else { current.zero_like() };
        *self = Transition::new(current, new_to, now, duration, delay, easing)
            .with_initial_velocity(v0);
    }

    /// Returns the velocity of the displayed value at `now`, per component.
    ///
    /// The velocity is zero during the delay phase and after the end. It is
    /// measured by sampling the transition around `now`, so it works for
    /// spring and curve timings alike.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimValue, Transition};
    /// use rui_style::Easing;
    ///
    /// let start = Instant::now();
    /// let t = Transition::new(
    ///     AnimValue::Scalar(0.0),
    ///     AnimValue::Scalar(1.0),
    ///     start,
    ///     Duration::from_millis(100),
    ///     Duration::ZERO,
    ///     Easing::Linear,
    /// );
    /// // Linear 0 -> 1 over 100 ms moves at 10 units per second.
    /// let AnimValue::Scalar(v) = t.velocity_at(start + Duration::from_millis(50)) else {
    ///     panic!("expected a scalar velocity");
    /// };
    /// assert!((v - 10.0).abs() < 0.01);
    /// assert_eq!(t.velocity_at(start + Duration::from_millis(200)), AnimValue::Scalar(0.0));
    /// ```
    pub fn velocity_at(&self, now: Instant) -> AnimValue {
        let elapsed = now.saturating_duration_since(self.start);
        let end = self.end_time();
        if elapsed < self.delay || now >= end || self.duration.is_zero() {
            return self.from.zero_like();
        }
        let active_start = self.start + self.delay;
        let window = Duration::from_millis(1);
        let t0 = now.checked_sub(window).unwrap_or(now).max(active_start);
        let t1 = now.checked_add(window).unwrap_or(now).min(end);
        let span = t1.saturating_duration_since(t0).as_secs_f32();
        if span <= 0.0 {
            return self.from.zero_like();
        }
        anim_velocity(&self.sample(t0), &self.sample(t1), span)
    }
}

/// A running transition of a rectangle's four scalar components (origin x,
/// origin y, width, height), used for layout motion. It mirrors
/// [`Transition`] over plain scalars, so position and size carry velocity
/// per component without the style-value clamping: layout motion may
/// overshoot, opacity may not.
#[derive(Clone, Debug)]
pub(crate) struct RectTransition {
    from: [f32; 4],
    to: [f32; 4],
    v0: [f32; 4],
    start: Instant,
    duration: Duration,
    delay: Duration,
    easing: Easing,
}

impl RectTransition {
    /// Creates a transition between two component sets with zero initial
    /// velocity.
    pub(crate) fn new(
        from: [f32; 4],
        to: [f32; 4],
        start: Instant,
        duration: Duration,
        delay: Duration,
        easing: Easing,
    ) -> Self {
        Self {
            from,
            to,
            v0: [0.0; 4],
            start,
            duration,
            delay,
            easing,
        }
    }

    /// Sets the initial velocity per component and, for a spring easing,
    /// replaces the duration with the slowest component's settling time.
    pub(crate) fn with_initial_velocity(mut self, v0: [f32; 4]) -> Self {
        self.v0 = v0;
        if let Easing::Spring(spring) = self.easing {
            let mut worst = Duration::ZERO;
            for index in 0..4 {
                let time = spring.settling_time(self.from[index] - self.to[index], v0[index]);
                if time > worst {
                    worst = time;
                }
            }
            self.duration = worst;
        }
        self
    }

    /// Samples the components at `now`.
    pub(crate) fn sample(&self, now: Instant) -> [f32; 4] {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < self.delay {
            return self.from;
        }
        let active = elapsed - self.delay;
        if self.duration.is_zero() || active >= self.duration {
            return self.to;
        }
        let mut out = [0.0; 4];
        if let Easing::Spring(spring) = self.easing {
            let (a, b) = spring.basis(active.as_secs_f32());
            for index in 0..4 {
                out[index] =
                    self.to[index] + a * (self.from[index] - self.to[index]) + b * self.v0[index];
            }
        } else {
            let t = active.as_secs_f32() / self.duration.as_secs_f32();
            let eased = self.easing.sample(t);
            for index in 0..4 {
                out[index] = self.from[index] + (self.to[index] - self.from[index]) * eased;
            }
        }
        out
    }

    /// Returns the velocity per component at `now`, measured by sampling
    /// around `now` like [`Transition::velocity_at`].
    pub(crate) fn velocity_at(&self, now: Instant) -> [f32; 4] {
        let elapsed = now.saturating_duration_since(self.start);
        let end = self.end_time();
        if elapsed < self.delay || now >= end || self.duration.is_zero() {
            return [0.0; 4];
        }
        let active_start = self.start + self.delay;
        let window = Duration::from_millis(1);
        let t0 = now.checked_sub(window).unwrap_or(now).max(active_start);
        let t1 = now.checked_add(window).unwrap_or(now).min(end);
        let span = t1.saturating_duration_since(t0).as_secs_f32();
        if span <= 0.0 {
            return [0.0; 4];
        }
        let a = self.sample(t0);
        let b = self.sample(t1);
        let mut out = [0.0; 4];
        for index in 0..4 {
            out[index] = (b[index] - a[index]) / span;
        }
        out
    }

    /// Retargets toward `new_to` from the currently displayed components,
    /// carrying velocity over when the new timing is a spring without delay.
    pub(crate) fn retarget(
        &mut self,
        new_to: [f32; 4],
        now: Instant,
        duration: Duration,
        delay: Duration,
        easing: Easing,
    ) {
        let current = self.sample(now);
        let velocity = self.velocity_at(now);
        let carry = matches!(easing, Easing::Spring(_)) && delay.is_zero();
        let v0 = if carry { velocity } else { [0.0; 4] };
        *self = RectTransition::new(current, new_to, now, duration, delay, easing)
            .with_initial_velocity(v0);
    }

    /// Returns whether the transition has finished (delay plus duration).
    pub(crate) fn is_done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.delay + self.duration
    }

    /// Returns whether the transition is past its delay and still running.
    pub(crate) fn is_active(&self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.start);
        elapsed >= self.delay && elapsed < self.delay + self.duration
    }

    /// Returns the absolute time at which this transition finishes.
    pub(crate) fn end_time(&self) -> Instant {
        self.start + self.delay + self.duration
    }

    /// Returns the time at which the platform should wake next.
    pub(crate) fn wakeup_time(&self, now: Instant) -> Instant {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < self.delay {
            self.start + self.delay
        } else {
            self.end_time()
        }
    }
}

/// Layout motion state of a node opted into `transition-layout`.
///
/// Bounds are measured relative to a motion origin (the nearest opted-in or
/// scroll-container ancestor, or root space), so user scrolling never
/// triggers motion and nested motion does not add up twice. The displayed
/// rect is the sampled transition value; the geometry walks derive the paint
/// offset as `displayed - target` and the painted size from `displayed`.
#[derive(Clone, Debug)]
pub(crate) struct LayoutMotion {
    /// The ancestor the bounds are measured against, or `None` for root
    /// space. A change forces a new baseline.
    pub(crate) origin: Option<crate::tree::NodeId>,
    /// The origin's scroll offset at the last measurement.
    pub(crate) origin_scroll: crate::geom::Point,
    /// Cumulative scroll correction absorbed into the measurement space: when
    /// layout runs in the same frame as a scroll correction (a VirtualList
    /// keeping its keyed anchor), the scroll delta is added here and
    /// subtracted from every later measurement, so anchored rows stay still
    /// while genuine layout changes still animate.
    pub(crate) scroll_correction: crate::geom::Point,
    /// Last recorded layout target, in origin-relative components.
    pub(crate) target: [f32; 4],
    /// Running transition toward the target.
    pub(crate) transition: Option<RectTransition>,
    /// Last sampled displayed rect, in origin-relative components, while a
    /// transition runs.
    pub(crate) sampled: Option<[f32; 4]>,
    /// The next measurement only records a baseline: first mount, window
    /// resize, scale change, return from `display: none`, or reduced motion.
    pub(crate) needs_baseline: bool,
}

impl Default for LayoutMotion {
    fn default() -> Self {
        Self {
            origin: None,
            origin_scroll: crate::geom::Point::ZERO,
            scroll_correction: crate::geom::Point::ZERO,
            target: [0.0; 4],
            transition: None,
            sampled: None,
            // A fresh state has never measured bounds: the first measurement
            // only records a baseline instead of animating from zero.
            needs_baseline: true,
        }
    }
}

impl LayoutMotion {
    /// Returns whether no transition is running and nothing is displayed
    /// away from the layout target.
    pub(crate) fn is_idle(&self) -> bool {
        self.transition.is_none() && self.sampled.is_none()
    }
}

/// Shared-element flight state of an arriving node.
///
/// The node flies from the window rect a removed node with the same
/// `layout_id` occupied to its own layout bounds. Both rects are stored in
/// the arriving node's parent space, so the flight rides along when an
/// ancestor moves; the paint phase maps the sampled rect back to window
/// space through the parent chain's affine, applying the ancestors'
/// transforms but not their clips or opacity.
#[derive(Clone, Debug)]
pub(crate) struct FlightMotion {
    /// Running transition toward the node's natural parent-space rect.
    pub(crate) transition: RectTransition,
    /// The node's natural rect in parent space (offset x, offset y, width,
    /// height), kept current across relayouts so retargeting and the
    /// geometry walks can derive the displayed delta.
    pub(crate) target: [f32; 4],
    /// Last sampled displayed rect in parent space.
    pub(crate) sampled: [f32; 4],
}

/// A single keyframe within one property track of a keyframe animation.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::{AnimValue, Keyframe};
///
/// let frame = Keyframe { offset: 0.5, value: AnimValue::Scalar(0.5), easing: None };
/// assert_eq!(frame.offset, 0.5);
/// ```
#[derive(Clone, Debug)]
pub struct Keyframe {
    /// Normalized position within one iteration, `0.0` to `1.0`.
    pub offset: f32,
    /// Value at this keyframe.
    pub value: AnimValue,
    /// Easing for the segment that starts at this keyframe. `None` inherits the
    /// animation's easing, matching the CSS `animation-timing-function`
    /// declared inside a keyframe block.
    pub easing: Option<Easing>,
}

/// One property track of a keyframe animation.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::{AnimProperty, KeyframeTrack};
///
/// let track = KeyframeTrack { property: AnimProperty::Opacity, frames: &[] };
/// assert_eq!(track.property, AnimProperty::Opacity);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct KeyframeTrack {
    /// Which property this track drives.
    pub property: AnimProperty,
    /// Keyframes in ascending offset order.
    pub frames: &'static [Keyframe],
}

/// A named keyframe animation definition.
///
/// A keyframe animation drives one or more property tracks. Frames missing at
/// offset `0.0` or `1.0` are synthesized from the element's underlying value,
/// like CSS does for implicit keyframes. While a track drives the transform,
/// the sampled transform replaces the element's static transform entirely —
/// the same behavior as CSS, where the animation sets the same `transform`
/// property; static translate, scale, and rotate components are not composed
/// into the running keyframe transform.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::{anim_keyframes, AnimProperty};
///
/// let spin = anim_keyframes("spin").expect("spin is built in");
/// assert_eq!(spin.tracks[0].property, AnimProperty::Transform);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Keyframes {
    /// Animation name.
    pub name: &'static str,
    /// Property tracks in declaration order.
    pub tracks: &'static [KeyframeTrack],
}

/// Built-in keyframes for `spin` (rotate to 360 degrees; the start value is
/// the element's underlying transform).
static SPIN_TRACKS: &[KeyframeTrack] = &[KeyframeTrack {
    property: AnimProperty::Transform,
    frames: &[Keyframe {
        offset: 1.0,
        value: AnimValue::Transform(AnimTransform {
            rotate_deg: 360.0,
            ..AnimTransform::IDENTITY
        }),
        easing: None,
    }],
}];

/// Built-in keyframes for `pulse` (opacity dips to 0.5 at 50%; the 0% and 100%
/// values are the element's underlying opacity).
static PULSE_TRACKS: &[KeyframeTrack] = &[KeyframeTrack {
    property: AnimProperty::Opacity,
    frames: &[Keyframe {
        offset: 0.5,
        value: AnimValue::Scalar(0.5),
        easing: None,
    }],
}];

/// Built-in keyframes for `ping` (scale to 2 and fade to opacity 0 at 75%,
/// holding to 100%; the 0% values are the element's underlying values).
static PING_TRACKS: &[KeyframeTrack] = &[
    KeyframeTrack {
        property: AnimProperty::Transform,
        frames: &[
            Keyframe {
                offset: 0.75,
                value: AnimValue::Transform(AnimTransform {
                    scale_x: 2.0,
                    scale_y: 2.0,
                    ..AnimTransform::IDENTITY
                }),
                easing: None,
            },
            Keyframe {
                offset: 1.0,
                value: AnimValue::Transform(AnimTransform {
                    scale_x: 2.0,
                    scale_y: 2.0,
                    ..AnimTransform::IDENTITY
                }),
                easing: None,
            },
        ],
    },
    KeyframeTrack {
        property: AnimProperty::Opacity,
        frames: &[
            Keyframe {
                offset: 0.75,
                value: AnimValue::Scalar(0.0),
                easing: None,
            },
            Keyframe {
                offset: 1.0,
                value: AnimValue::Scalar(0.0),
                easing: None,
            },
        ],
    },
];

/// Built-in keyframes for `bounce` (translateY(-25%) of the element height at
/// 0% and 100%, translateY(0) at 50%, with per-segment easing).
static BOUNCE_TRACKS: &[KeyframeTrack] = &[KeyframeTrack {
    property: AnimProperty::Transform,
    frames: &[
        Keyframe {
            offset: 0.0,
            value: AnimValue::Transform(AnimTransform {
                translate_y: CalcLength::percent(-25.0),
                ..AnimTransform::IDENTITY
            }),
            easing: Some(Easing::CubicBezier([0.8, 0.0, 1.0, 1.0])),
        },
        Keyframe {
            offset: 0.5,
            value: AnimValue::Transform(AnimTransform::IDENTITY),
            easing: Some(Easing::CubicBezier([0.0, 0.0, 0.2, 1.0])),
        },
        Keyframe {
            offset: 1.0,
            value: AnimValue::Transform(AnimTransform {
                translate_y: CalcLength::percent(-25.0),
                ..AnimTransform::IDENTITY
            }),
            easing: Some(Easing::CubicBezier([0.8, 0.0, 1.0, 1.0])),
        },
    ],
}];

/// Built-in keyframes for `fade-in` (opacity 0 to 1).
static FADE_IN_TRACKS: &[KeyframeTrack] = &[KeyframeTrack {
    property: AnimProperty::Opacity,
    frames: &[
        Keyframe {
            offset: 0.0,
            value: AnimValue::Scalar(0.0),
            easing: None,
        },
        Keyframe {
            offset: 1.0,
            value: AnimValue::Scalar(1.0),
            easing: None,
        },
    ],
}];

/// Built-in keyframes for `fade-out` (opacity 1 to 0).
static FADE_OUT_TRACKS: &[KeyframeTrack] = &[KeyframeTrack {
    property: AnimProperty::Opacity,
    frames: &[
        Keyframe {
            offset: 0.0,
            value: AnimValue::Scalar(1.0),
            easing: None,
        },
        Keyframe {
            offset: 1.0,
            value: AnimValue::Scalar(0.0),
            easing: None,
        },
    ],
}];

/// Returns the built-in keyframes for `name`, if any.
///
/// Built-in names are `spin`, `pulse`, `ping`, `bounce`, `fade-in`, and
/// `fade-out`. Theme-defined keyframes are resolved through
/// [`anim_keyframes_with_theme`] or [`anim_keyframes_in_theme`], which override
/// built-ins of the same name.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::anim_keyframes;
///
/// assert!(anim_keyframes("spin").is_some());
/// assert!(anim_keyframes("fade-in").is_some());
/// assert!(anim_keyframes("nonexistent").is_none());
/// ```
pub fn anim_keyframes(name: &str) -> Option<Keyframes> {
    match name {
        "spin" => Some(Keyframes {
            name: "spin",
            tracks: SPIN_TRACKS,
        }),
        "pulse" => Some(Keyframes {
            name: "pulse",
            tracks: PULSE_TRACKS,
        }),
        "ping" => Some(Keyframes {
            name: "ping",
            tracks: PING_TRACKS,
        }),
        "bounce" => Some(Keyframes {
            name: "bounce",
            tracks: BOUNCE_TRACKS,
        }),
        "fade-in" => Some(Keyframes {
            name: "fade-in",
            tracks: FADE_IN_TRACKS,
        }),
        "fade-out" => Some(Keyframes {
            name: "fade-out",
            tracks: FADE_OUT_TRACKS,
        }),
        _ => None,
    }
}

/// Returns keyframes for `name`, preferring theme-defined keyframes over built-ins.
///
/// When `theme_keyframes` is `Some`, it replaces any built-in keyframes of the
/// same name; otherwise the built-in lookup from [`anim_keyframes`] is used.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::{AnimProperty, anim_keyframes_with_theme};
/// use rui_style::{ThemeKeyframeStop, ThemeKeyframes};
///
/// const STOPS: &[ThemeKeyframeStop] = &[
///     ThemeKeyframeStop { opacity: Some(0.0), ..ThemeKeyframeStop::new(0.0) },
///     ThemeKeyframeStop { opacity: Some(1.0), ..ThemeKeyframeStop::new(1.0) },
/// ];
/// let custom = ThemeKeyframes::new(STOPS);
/// let keyframes = anim_keyframes_with_theme("flash", Some(&custom)).unwrap();
/// assert_eq!(keyframes.tracks[0].property, AnimProperty::Opacity);
/// assert!(anim_keyframes_with_theme("spin", None).is_some());
/// ```
pub fn anim_keyframes_with_theme(
    name: &str,
    theme_keyframes: Option<&ThemeKeyframes>,
) -> Option<Keyframes> {
    if let Some(definition) = theme_keyframes {
        return Some(theme_keyframes_from_definition(name, definition));
    }
    anim_keyframes(name)
}

/// Returns keyframes for `name` from a theme, falling back to built-ins.
///
/// A theme-defined keyframe of the same name overrides the built-in
/// definition.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::anim_keyframes_in_theme;
/// use rui_style::Theme;
///
/// let theme = Theme::from_toml(
///     "[keyframes.flash]\n\"0%\" = { opacity = \"0\" }\n\"100%\" = { opacity = \"1\" }\n",
/// )
/// .unwrap();
/// assert!(anim_keyframes_in_theme(&theme, "flash").is_some());
/// assert!(anim_keyframes_in_theme(&theme, "spin").is_some());
/// ```
pub fn anim_keyframes_in_theme(theme: &Theme, name: &str) -> Option<Keyframes> {
    if let Some(definition) = theme.get_keyframes(name) {
        return Some(theme_keyframes_from_definition(name, definition));
    }
    anim_keyframes(name)
}

fn theme_keyframes_from_definition(name: &str, definition: &ThemeKeyframes) -> Keyframes {
    use std::sync::{Mutex, OnceLock};

    type CacheEntry = (&'static str, ThemeKeyframes, Keyframes);
    static CACHE: OnceLock<Mutex<Vec<CacheEntry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    {
        let guard = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((_, _, keyframes)) = guard
            .iter()
            .find(|(cached_name, cached_def, _)| *cached_name == name && cached_def == definition)
        {
            return *keyframes;
        }
    }
    let keyframes = build_theme_keyframes(name, definition);
    let mut guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, _, existing)) = guard
        .iter()
        .find(|(cached_name, cached_def, _)| *cached_name == name && cached_def == definition)
    {
        return *existing;
    }
    guard.push((keyframes.name, *definition, keyframes));
    keyframes
}

fn build_theme_keyframes(name: &str, definition: &ThemeKeyframes) -> Keyframes {
    let static_name: &'static str = Box::leak(name.to_string().into_boxed_str());
    let mut tracks = Vec::new();
    for property in AnimProperty::ALL {
        let mut frames: Vec<(f32, AnimValue, Option<Easing>)> = Vec::new();
        for stop in definition.stops {
            if let Some(value) = theme_stop_value(stop, property) {
                frames.push((stop.offset, value, stop.easing));
            }
        }
        if frames.is_empty() {
            continue;
        }
        frames.sort_by(|a, b| a.0.total_cmp(&b.0));
        let frames: Vec<Keyframe> = frames
            .into_iter()
            .map(|(offset, value, easing)| Keyframe {
                offset,
                value,
                easing,
            })
            .collect();
        let frames: &'static [Keyframe] = Box::leak(frames.into_boxed_slice());
        tracks.push(KeyframeTrack { property, frames });
    }
    let tracks: &'static [KeyframeTrack] = Box::leak(tracks.into_boxed_slice());
    Keyframes {
        name: static_name,
        tracks,
    }
}

fn theme_stop_value(stop: &ThemeKeyframeStop, property: AnimProperty) -> Option<AnimValue> {
    match property {
        AnimProperty::Background => stop.background.map(AnimValue::Color),
        AnimProperty::Foreground => stop.foreground.map(AnimValue::Color),
        AnimProperty::BorderColor => stop.border_color.map(AnimValue::Color),
        AnimProperty::OutlineColor => stop.outline_color.map(AnimValue::Color),
        AnimProperty::RingColor => stop.ring_color.map(AnimValue::Color),
        AnimProperty::Opacity => stop.opacity.map(AnimValue::Scalar),
        AnimProperty::Transform => stop.transform.map(|transform| {
            AnimValue::Transform(AnimTransform {
                translate_x: CalcLength::from(transform.translate_x),
                translate_y: CalcLength::from(transform.translate_y),
                scale_x: transform.scale_x,
                scale_y: transform.scale_y,
                rotate_deg: transform.rotate_deg,
            })
        }),
        AnimProperty::Shadow => stop
            .shadow
            .map(|shadows| AnimValue::Shadows(shadows.to_vec())),
    }
}

/// Samples one property track at normalized progress `t`.
///
/// Frames missing at offset `0.0` or `1.0` are synthesized from `base` (the
/// element's underlying value), matching CSS implicit keyframes. Each segment
/// uses the easing declared on its starting keyframe, falling back to
/// `default_easing`.
fn sample_track(
    frames: &[Keyframe],
    t: f32,
    default_easing: Easing,
    base: Option<&AnimValue>,
) -> AnimValue {
    let Some(first) = frames.first() else {
        return base.cloned().unwrap_or(AnimValue::Scalar(0.0));
    };
    let last = frames.last().expect("first exists");
    // Effective endpoints, synthesized from the base value when the definition
    // leaves them implicit.
    let (start_offset, start_value, start_easing) = if first.offset > 0.0 {
        (
            0.0,
            base.cloned().unwrap_or_else(|| first.value.clone()),
            first.easing,
        )
    } else {
        (first.offset, first.value.clone(), first.easing)
    };
    let (end_offset, end_value) = if last.offset < 1.0 {
        (1.0, base.cloned().unwrap_or_else(|| last.value.clone()))
    } else {
        (last.offset, last.value.clone())
    };
    if t <= start_offset {
        return start_value;
    }
    if t >= end_offset {
        return end_value;
    }
    // Walk the explicit frames between the synthesized endpoints.
    let mut prev_offset = start_offset;
    let mut prev_value = start_value;
    let mut prev_easing = start_easing;
    for frame in frames.iter() {
        if frame.offset <= start_offset {
            prev_easing = frame.easing;
            continue;
        }
        if frame.offset >= end_offset {
            break;
        }
        if t <= frame.offset {
            let span = (frame.offset - prev_offset).max(f32::EPSILON);
            let local = ((t - prev_offset) / span).clamp(0.0, 1.0);
            let easing = prev_easing.unwrap_or(default_easing);
            return prev_value.lerp(&frame.value, easing.sample(local));
        }
        prev_offset = frame.offset;
        prev_value = frame.value.clone();
        prev_easing = frame.easing;
    }
    let span = (end_offset - prev_offset).max(f32::EPSILON);
    let local = ((t - prev_offset) / span).clamp(0.0, 1.0);
    let easing = prev_easing.unwrap_or(default_easing);
    prev_value.lerp(&end_value, easing.sample(local))
}

/// A running keyframe animation instance.
///
/// # Example
///
/// ```rust
/// use std::time::{Duration, Instant};
/// use rui_core::anim::{anim_keyframes, AnimProperty, AnimValue, KeyframeInstance};
/// use rui_style::{Animation, Easing};
///
/// let start = Instant::now();
/// let keyframes = anim_keyframes("fade-in").unwrap();
/// let animation = Animation { name: "fade-in", duration_ms: 100.0, delay_ms: 0.0, easing: Easing::Linear, iterations: 1.0 };
/// let anim = KeyframeInstance::new(keyframes, &animation, start);
/// let bases: [Option<AnimValue>; 8] = Default::default();
/// assert_eq!(anim.sample(start, &bases), vec![(AnimProperty::Opacity, AnimValue::Scalar(0.0))]);
/// assert!(anim.is_done(start + Duration::from_millis(100)));
/// ```
#[derive(Clone, Debug)]
pub struct KeyframeInstance {
    keyframes: Keyframes,
    /// The original style descriptor, stored verbatim so change detection
    /// compares exact values instead of a lossy millisecond round-trip.
    descriptor: Animation,
    start: Instant,
    duration: Duration,
    delay: Duration,
    easing: Easing,
    iterations: f32,
}

impl KeyframeInstance {
    /// Creates a running keyframe animation from its style descriptor.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{anim_keyframes, KeyframeInstance};
    /// use rui_style::{Animation, Easing};
    ///
    /// let keyframes = anim_keyframes("spin").unwrap();
    /// let animation = Animation { name: "spin", duration_ms: 1000.0, delay_ms: 0.0, easing: Easing::Linear, iterations: f32::INFINITY };
    /// let anim = KeyframeInstance::new(keyframes, &animation, Instant::now());
    /// assert!(!anim.is_done(Instant::now() + Duration::from_secs(3600)));
    /// ```
    pub fn new(keyframes: Keyframes, animation: &Animation, start: Instant) -> Self {
        Self {
            keyframes,
            descriptor: *animation,
            start,
            duration: duration_from_ms(animation.duration_ms),
            delay: duration_from_ms(animation.delay_ms.max(0.0)),
            easing: animation.easing,
            iterations: animation.iterations,
        }
    }

    /// Bit mask of the properties this animation drives.
    pub fn property_mask(&self) -> u8 {
        self.keyframes
            .tracks
            .iter()
            .fold(0_u8, |mask, track| mask | track.property.mask())
    }

    /// Returns the original style descriptor for change detection.
    pub(crate) fn descriptor(&self) -> Animation {
        self.descriptor
    }

    /// Samples all tracks at `now`, returning one value per driven property.
    ///
    /// Returns an empty vector during the delay. `bases` provides the
    /// underlying value per property for implicit 0%/100% keyframes.
    pub fn sample(
        &self,
        now: Instant,
        bases: &[Option<AnimValue>; PROPERTY_COUNT],
    ) -> Vec<(AnimProperty, AnimValue)> {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < self.delay {
            return Vec::new();
        }
        let active = elapsed - self.delay;
        self.keyframes
            .tracks
            .iter()
            .map(|track| {
                let base = bases[track.property as usize].as_ref();
                let value = self.sample_track_at(track, active, base);
                (track.property, value)
            })
            .collect()
    }

    fn sample_track_at(
        &self,
        track: &KeyframeTrack,
        active: Duration,
        base: Option<&AnimValue>,
    ) -> AnimValue {
        if self.duration.is_zero() {
            return track
                .frames
                .last()
                .map(|frame| frame.value.clone())
                .or_else(|| base.cloned())
                .unwrap_or(AnimValue::Scalar(0.0));
        }
        // Integer nanosecond arithmetic avoids floating-point drift in the
        // iteration and progress computation.
        let duration_nanos = self.duration.as_nanos();
        let active_nanos = active.as_nanos();
        let iteration = active_nanos / duration_nanos;
        if iteration as f32 >= self.iterations {
            // Past the final iteration: the value at progress 1.0.
            return sample_track(track.frames, 1.0, self.easing, base);
        }
        let remainder_nanos = active_nanos % duration_nanos;
        let t = remainder_nanos as f32 / duration_nanos as f32;
        sample_track(track.frames, t, self.easing, base)
    }

    /// Returns whether the animation has finished all iterations.
    ///
    /// Infinite animations (`iterations == f32::INFINITY`) never finish.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{anim_keyframes, KeyframeInstance};
    /// use rui_style::{Animation, Easing};
    ///
    /// let start = Instant::now();
    /// let keyframes = anim_keyframes("fade-in").unwrap();
    /// let animation = Animation { name: "fade-in", duration_ms: 100.0, delay_ms: 0.0, easing: Easing::Linear, iterations: 1.0 };
    /// let anim = KeyframeInstance::new(keyframes, &animation, start);
    /// assert!(!anim.is_done(start + Duration::from_millis(99)));
    /// assert!(anim.is_done(start + Duration::from_millis(100)));
    /// ```
    pub fn is_done(&self, now: Instant) -> bool {
        if self.iterations.is_infinite() {
            return false;
        }
        let elapsed = now.saturating_duration_since(self.start);
        elapsed >= self.delay + duration_mul(self.duration, self.iterations)
    }

    /// Returns whether the animation is past its delay and still running.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{anim_keyframes, KeyframeInstance};
    /// use rui_style::{Animation, Easing};
    ///
    /// let start = Instant::now();
    /// let keyframes = anim_keyframes("fade-in").unwrap();
    /// let animation = Animation { name: "fade-in", duration_ms: 100.0, delay_ms: 50.0, easing: Easing::Linear, iterations: 1.0 };
    /// let anim = KeyframeInstance::new(keyframes, &animation, start);
    /// assert!(!anim.is_active(start + Duration::from_millis(25)));
    /// assert!(anim.is_active(start + Duration::from_millis(75)));
    /// ```
    pub fn is_active(&self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < self.delay {
            return false;
        }
        !self.is_done(now)
    }

    /// Returns the absolute end time, or `None` for infinite animations.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{anim_keyframes, KeyframeInstance};
    /// use rui_style::{Animation, Easing};
    ///
    /// let start = Instant::now();
    /// let keyframes = anim_keyframes("fade-in").unwrap();
    /// let animation = Animation { name: "fade-in", duration_ms: 100.0, delay_ms: 0.0, easing: Easing::Linear, iterations: 2.0 };
    /// let anim = KeyframeInstance::new(keyframes, &animation, start);
    /// assert_eq!(anim.end_time(), Some(start + Duration::from_millis(200)));
    /// ```
    pub fn end_time(&self) -> Option<Instant> {
        if self.iterations.is_infinite() {
            None
        } else {
            Some(self.start + self.delay + duration_mul(self.duration, self.iterations))
        }
    }

    /// Returns the time at which the platform should wake next.
    ///
    /// During the delay phase this is the delay end so a delayed keyframe
    /// animation starts in an otherwise idle app; an infinite animation
    /// returns `None` once it is active because it keeps frames coming on its
    /// own.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{anim_keyframes, KeyframeInstance};
    /// use rui_style::{Animation, Easing};
    ///
    /// let start = Instant::now();
    /// let keyframes = anim_keyframes("fade-in").unwrap();
    /// let animation = Animation { name: "fade-in", duration_ms: 100.0, delay_ms: 50.0, easing: Easing::Linear, iterations: 1.0 };
    /// let anim = KeyframeInstance::new(keyframes, &animation, start);
    /// assert_eq!(anim.wakeup_time(start + Duration::from_millis(25)), Some(start + Duration::from_millis(50)));
    /// assert_eq!(anim.wakeup_time(start + Duration::from_millis(75)), Some(start + Duration::from_millis(150)));
    /// ```
    pub fn wakeup_time(&self, now: Instant) -> Option<Instant> {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < self.delay {
            Some(self.start + self.delay)
        } else {
            self.end_time()
        }
    }
}

fn duration_mul(duration: Duration, factor: f32) -> Duration {
    if factor <= 0.0 || !factor.is_finite() {
        return Duration::ZERO;
    }
    duration.mul_f32(factor)
}

/// Converts milliseconds to a [`Duration`] without floating-point drift for
/// whole-millisecond values.
pub(crate) fn duration_from_ms(ms: f32) -> Duration {
    if ms <= 0.0 || !ms.is_finite() {
        return Duration::ZERO;
    }
    if ms.fract() == 0.0 && ms <= u64::MAX as f32 {
        Duration::from_millis(ms as u64)
    } else {
        Duration::from_secs_f32(ms / 1000.0)
    }
}

/// Returns the start time for a keyframe animation described by `animation`
/// that begins at `now` on a tree whose shared clock started at `epoch`.
///
/// Endless animations without a delay follow the tree's clock: they start at
/// the most recent cycle boundary before `now`, so a node that mounts late or
/// remounts joins the phase the tree is already in instead of restarting at
/// zero. This is a deliberate difference from CSS, where every element starts
/// its animation at zero on mount. Finite animations and animations with a
/// delay start at `now`, and so does a zero duration, whose cycle remainder
/// would be undefined.
pub(crate) fn keyframe_start(animation: &Animation, epoch: Instant, now: Instant) -> Instant {
    let duration = duration_from_ms(animation.duration_ms);
    let delay = duration_from_ms(animation.delay_ms.max(0.0));
    if !animation.iterations.is_infinite() || !delay.is_zero() || duration.is_zero() {
        return now;
    }
    // Integer nanosecond arithmetic avoids floating-point drift, like
    // `KeyframeInstance::sample_track_at`. The remainder is below `duration`,
    // so its seconds and nanoseconds each fit the `Duration` fields, and it
    // never exceeds the elapsed time, so the subtraction stays at or after
    // `epoch` and cannot underflow.
    let elapsed_nanos = now.saturating_duration_since(epoch).as_nanos();
    let remainder_nanos = elapsed_nanos % duration.as_nanos();
    let remainder = Duration::new(
        (remainder_nanos / 1_000_000_000) as u64,
        (remainder_nanos % 1_000_000_000) as u32,
    );
    now - remainder
}

/// All animations currently running on a single node.
///
/// Tracks per-property transitions, an optional keyframe animation, the last
/// resolved target values (used to detect target changes), and the last sampled
/// values (applied at paint time).
///
/// # Example
///
/// ```rust
/// use std::time::{Duration, Instant};
/// use rui_core::anim::{AnimProperty, AnimValue, NodeAnimations};
/// use rui_style::{Easing, Transition as StyleTransition, TransitionProperties};
///
/// let mut anims = NodeAnimations::new();
/// assert!(anims.is_empty());
/// let now = Instant::now();
/// let style_transition = StyleTransition::new(150.0, 0.0, Easing::Linear)
///     .with_properties(TransitionProperties::OPACITY);
/// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &style_transition, now);
/// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &style_transition, now);
/// assert!(!anims.is_empty());
/// assert!(anims.is_animating(now));
/// ```
#[derive(Clone, Debug, Default)]
pub struct NodeAnimations {
    transitions: [Option<Transition>; PROPERTY_COUNT],
    targets: [Option<AnimValue>; PROPERTY_COUNT],
    sampled: [Option<AnimValue>; PROPERTY_COUNT],
    keyframe: Option<KeyframeInstance>,
    /// Descriptor of the last finished keyframe animation. Remembered so a
    /// finite animation does not restart every frame; a new animation starts
    /// only when the descriptor changes or the style removes and re-adds it.
    finished_keyframe: Option<Animation>,
    /// Properties currently driven by the running keyframe. While a keyframe
    /// runs it wins over a transition on the same property.
    keyframe_properties: u8,
    /// Properties whose sampled value is held at a finished keyframe's end
    /// value while the node is inside an exiting subtree, so the exit never
    /// flashes back to the computed style before removal.
    held_properties: u8,
    /// Layout motion state for nodes opted into `transition-layout`.
    pub(crate) layout: Option<LayoutMotion>,
    /// Shared-element flight state for an arriving node with a `layout_id`.
    pub(crate) flight: Option<FlightMotion>,
}

impl NodeAnimations {
    /// Creates an empty animation state.
    ///
    /// ```rust
    /// use rui_core::anim::NodeAnimations;
    ///
    /// let anims = NodeAnimations::new();
    /// assert!(anims.is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether no transitions or keyframe animations are stored.
    ///
    /// ```rust
    /// use rui_core::anim::NodeAnimations;
    ///
    /// assert!(NodeAnimations::new().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.transitions.iter().all(Option::is_none)
            && self.keyframe.is_none()
            && self.layout.as_ref().is_none_or(|layout| layout.is_idle())
            && self.flight.is_none()
    }

    /// Returns whether any finite animation is still running.
    ///
    /// Infinite keyframe animations do not count: they never finish and must
    /// not block `Presence` removal.
    pub fn has_finite_running(&self) -> bool {
        self.transitions.iter().any(Option::is_some)
            || self
                .keyframe
                .as_ref()
                .is_some_and(|k| k.end_time().is_some())
            || self
                .layout
                .as_ref()
                .is_some_and(|layout| layout.transition.is_some())
            || self.flight.is_some()
    }

    /// Returns whether any finite animation is still running at `now`.
    ///
    /// Unlike [`NodeAnimations::has_finite_running`], animations whose end time
    /// has already passed count as finished even before the next sample cleans
    /// them up.
    pub fn has_finite_running_at(&self, now: Instant) -> bool {
        self.transitions
            .iter()
            .any(|slot| slot.as_ref().is_some_and(|t| !t.is_done(now)))
            || self
                .keyframe
                .as_ref()
                .is_some_and(|k| k.end_time().is_some_and(|end| end > now) && !k.is_done(now))
            || self
                .layout
                .as_ref()
                .is_some_and(|layout| layout.transition.as_ref().is_some_and(|t| !t.is_done(now)))
            || self
                .flight
                .as_ref()
                .is_some_and(|flight| !flight.transition.is_done(now))
    }

    /// Returns whether a finite animation is past its delay and still running
    /// at `now`. Infinite keyframes and finite animations waiting out their
    /// delay do not count.
    pub(crate) fn has_finite_active_at(&self, now: Instant) -> bool {
        self.transitions.iter().any(|slot| {
            slot.as_ref()
                .is_some_and(|transition| transition.is_active(now))
        }) || self
            .keyframe
            .as_ref()
            .is_some_and(|keyframe| keyframe.end_time().is_some() && keyframe.is_active(now))
            || self.layout.as_ref().is_some_and(|layout| {
                layout
                    .transition
                    .as_ref()
                    .is_some_and(|transition| transition.is_active(now))
            })
            || self
                .flight
                .as_ref()
                .is_some_and(|flight| flight.transition.is_active(now))
    }

    /// Records the resolved target for `property` without starting a
    /// transition. Used when an ancestor's animation already drives the
    /// inherited value.
    pub(crate) fn record_target(&mut self, property: AnimProperty, target: AnimValue) {
        self.targets[property as usize] = Some(target);
    }

    /// Updates the resolved target for `property` and starts or retargets a
    /// transition when the target changed and the style declares a transition.
    ///
    /// When `target` equals the previously stored target, nothing happens. When
    /// a transition is already running for this property, it is retargeted from
    /// the currently displayed value, which makes reversal clean. While a
    /// keyframe animation drives the property, only the target is recorded.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimProperty, AnimValue, NodeAnimations};
    /// use rui_style::{Easing, Transition as StyleTransition, TransitionProperties};
    ///
    /// let mut anims = NodeAnimations::new();
    /// let now = Instant::now();
    /// let tr = StyleTransition::new(100.0, 0.0, Easing::Linear)
    ///     .with_properties(TransitionProperties::OPACITY);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, now);
    /// assert!(anims.is_empty()); // First target only records the baseline.
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, now);
    /// assert!(!anims.is_empty()); // Changed target starts a transition.
    /// ```
    pub fn set_target(
        &mut self,
        property: AnimProperty,
        target: AnimValue,
        style_transition: &rui_style::Transition,
        now: Instant,
    ) {
        let index = property as usize;
        let previous = self.targets[index].replace(target.clone());
        // First observation only records the baseline; no transition starts.
        let Some(previous) = previous else {
            return;
        };
        if previous == target {
            return;
        }
        // While a keyframe animation drives this property it wins over a
        // transition; only the target is recorded.
        if self.keyframe_properties & property.mask() != 0 && self.keyframe.is_some() {
            return;
        }
        let flag = property.transition_flag();
        // When the new style no longer lists the property, or the duration is
        // zero, cancel any running transition and clear the sampled value so
        // the element shows the new target at once.
        if style_transition.properties.is_empty()
            || style_transition.duration_ms <= 0.0
            || !style_transition.properties.contains(flag)
        {
            if self.transitions[index].is_some() || self.sampled[index].is_some() {
                self.transitions[index] = None;
                self.sampled[index] = None;
            }
            return;
        }
        let duration = duration_from_ms(style_transition.duration_ms);
        let delay = duration_from_ms(style_transition.delay_ms.max(0.0));
        let (from, velocity) = match self.transitions[index].as_ref() {
            Some(existing) => (existing.sample(now), existing.velocity_at(now)),
            None => {
                let zero = previous.zero_like();
                (previous, zero)
            }
        };
        // Velocity carries over per component when the new timing is a spring
        // without delay, also when the interrupted transition used a curve.
        let carry = matches!(style_transition.easing, Easing::Spring(_)) && delay.is_zero();
        let v0 = if carry { velocity } else { from.zero_like() };
        self.transitions[index] = Some(
            Transition::new(from, target, now, duration, delay, style_transition.easing)
                .with_initial_velocity(v0),
        );
    }

    /// Starts a keyframe animation, replacing any running one.
    ///
    /// ```rust
    /// use std::time::Instant;
    /// use rui_core::anim::{anim_keyframes, NodeAnimations};
    /// use rui_style::{Animation, Easing};
    ///
    /// let mut anims = NodeAnimations::new();
    /// let keyframes = anim_keyframes("spin").unwrap();
    /// let animation = Animation {
    ///     name: "spin",
    ///     duration_ms: 1000.0,
    ///     delay_ms: 0.0,
    ///     easing: Easing::Linear,
    ///     iterations: f32::INFINITY,
    /// };
    /// anims.start_keyframe(keyframes, &animation, Instant::now());
    /// assert!(!anims.is_empty());
    /// ```
    pub fn start_keyframe(&mut self, keyframes: Keyframes, animation: &Animation, now: Instant) {
        let instance = KeyframeInstance::new(keyframes, animation, now);
        self.keyframe_properties = instance.property_mask();
        self.finished_keyframe = None;
        self.keyframe = Some(instance);
    }

    /// Replaces the keyframes of a running animation and keeps its progress.
    ///
    /// A panel learns the side it opens on only after the first layout, which
    /// changes the direction of its `slide-in-from-*` entrance.
    pub(crate) fn retarget_keyframe(&mut self, keyframes: Keyframes) {
        let Some(instance) = &mut self.keyframe else {
            return;
        };
        if std::ptr::eq(instance.keyframes.tracks, keyframes.tracks) {
            return;
        }
        instance.keyframes = keyframes;
        let mask = instance.property_mask();
        self.clear_keyframe_samples();
        self.keyframe_properties = mask;
    }

    /// Stops the running keyframe animation, if any, and clears its sampled
    /// values so the element returns to its computed style (CSS fill mode
    /// `none`).
    ///
    /// ```rust
    /// use std::time::Instant;
    /// use rui_core::anim::{anim_keyframes, NodeAnimations};
    /// use rui_style::{Animation, Easing};
    ///
    /// let mut anims = NodeAnimations::new();
    /// let keyframes = anim_keyframes("spin").unwrap();
    /// let animation = Animation::new("spin", 1000.0, Easing::Linear);
    /// anims.start_keyframe(keyframes, &animation, Instant::now());
    /// anims.stop_keyframe();
    /// assert!(anims.is_empty());
    /// ```
    pub fn stop_keyframe(&mut self) {
        if self.keyframe.take().is_some() {
            self.clear_keyframe_samples();
        }
        self.keyframe_properties = 0;
        self.held_properties = 0;
    }

    /// Clears the sampled values of every property the keyframe drives.
    fn clear_keyframe_samples(&mut self) {
        for property in AnimProperty::ALL {
            if self.keyframe_properties & property.mask() != 0 {
                self.sampled[property as usize] = None;
            }
        }
    }

    /// Returns the descriptor of the running or last finished keyframe.
    ///
    /// Used by the pipeline to decide whether the style's animation descriptor
    /// changed and a (re)start is needed.
    pub fn keyframe_descriptor(&self) -> Option<Animation> {
        self.keyframe
            .as_ref()
            .map(|k| k.descriptor())
            .or(self.finished_keyframe)
    }

    /// Samples all running animations at `now`, stores the results, and returns
    /// whether any sampled value changed since the previous call.
    ///
    /// Finished transitions are cleared. When `hold_finished` is set (the node
    /// is inside an exiting subtree), a finished keyframe keeps its end value
    /// until the subtree is removed instead of snapping back to the computed
    /// style. The sampled values are available via [`NodeAnimations::sampled`].
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimProperty, AnimValue, NodeAnimations};
    /// use rui_style::{Easing, Transition as StyleTransition, TransitionProperties};
    ///
    /// let mut anims = NodeAnimations::new();
    /// let start = Instant::now();
    /// let tr = StyleTransition::new(100.0, 0.0, Easing::Linear)
    ///     .with_properties(TransitionProperties::OPACITY);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    /// assert!(anims.sample(start + Duration::from_millis(50), false));
    /// assert_eq!(
    ///     anims.sampled(AnimProperty::Opacity),
    ///     Some(AnimValue::Scalar(0.5))
    /// );
    /// ```
    pub fn sample(&mut self, now: Instant, hold_finished: bool) -> bool {
        let mut changed = false;
        for index in 0..PROPERTY_COUNT {
            let done = self.transitions[index]
                .as_ref()
                .is_some_and(|transition| transition.is_done(now));
            if done {
                self.transitions[index] = None;
                let target = self.targets[index].clone();
                // The displayed value after this frame is the target, which
                // already lives in `computed_style`. Mark changed when a
                // different value was sampled before so the pipeline repaints,
                // then clear the sampled slot so the entry can be cleaned up.
                if self.sampled[index].is_some() && self.sampled[index] != target {
                    changed = true;
                }
                self.sampled[index] = None;
                continue;
            }
            let Some(transition) = self.transitions[index].as_ref() else {
                continue;
            };
            let value = transition.sample(now);
            if self.sampled[index] != Some(value.clone()) {
                self.sampled[index] = Some(value);
                changed = true;
            }
        }
        // Release held end values once the node is no longer exiting: the
        // element returns to its computed style.
        if !hold_finished && self.held_properties != 0 {
            for property in AnimProperty::ALL {
                if self.held_properties & property.mask() != 0
                    && self.sampled[property as usize].take().is_some()
                {
                    changed = true;
                }
            }
            self.held_properties = 0;
        }
        // Keyframe animation. While it runs it wins over a transition on the
        // same property. When it finishes, the descriptor is remembered (no
        // restart) and the sampled values are cleared (CSS fill mode `none`),
        // unless the node is exiting, where the end value is held until
        // removal so the exit never flashes back to the computed style.
        if let Some(keyframe) = self.keyframe.take() {
            if keyframe.is_done(now) {
                self.finished_keyframe = Some(keyframe.descriptor());
                let mask = keyframe.property_mask();
                let final_values = keyframe.sample(now, &self.targets);
                self.keyframe_properties = 0;
                if hold_finished {
                    for (property, value) in final_values {
                        let index = property as usize;
                        if self.sampled[index] != Some(value.clone()) {
                            self.sampled[index] = Some(value);
                            changed = true;
                        }
                        self.held_properties |= property.mask();
                    }
                } else {
                    self.keyframe_properties = mask;
                    let had_samples = self.sampled.iter().any(Option::is_some);
                    self.clear_keyframe_samples();
                    self.keyframe_properties = 0;
                    if had_samples {
                        changed = true;
                    }
                }
            } else {
                let values = keyframe.sample(now, &self.targets);
                self.keyframe = Some(keyframe);
                for (property, value) in values {
                    let index = property as usize;
                    if self.sampled[index] != Some(value.clone()) {
                        self.sampled[index] = Some(value);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Returns the last sampled value for `property`, if any.
    ///
    /// ```rust
    /// use rui_core::anim::{AnimProperty, NodeAnimations};
    ///
    /// let anims = NodeAnimations::new();
    /// assert_eq!(anims.sampled(AnimProperty::Opacity), None);
    /// ```
    pub fn sampled(&self, property: AnimProperty) -> Option<AnimValue> {
        self.sampled[property as usize].clone()
    }

    /// Returns whether any animation is still running at `now`.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimProperty, AnimValue, NodeAnimations};
    /// use rui_style::{Easing, Transition as StyleTransition, TransitionProperties};
    ///
    /// let mut anims = NodeAnimations::new();
    /// let start = Instant::now();
    /// let tr = StyleTransition::new(100.0, 0.0, Easing::Linear)
    ///     .with_properties(TransitionProperties::OPACITY);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    /// assert!(anims.is_animating(start));
    /// assert!(!anims.is_animating(start + Duration::from_millis(200)));
    /// ```
    pub fn is_animating(&self, now: Instant) -> bool {
        self.transitions
            .iter()
            .any(|t| t.as_ref().is_some_and(|t| !t.is_done(now)))
            || self.keyframe.as_ref().is_some_and(|k| !k.is_done(now))
            || self
                .layout
                .as_ref()
                .is_some_and(|layout| layout.transition.as_ref().is_some_and(|t| !t.is_done(now)))
            || self
                .flight
                .as_ref()
                .is_some_and(|flight| !flight.transition.is_done(now))
    }

    /// Returns whether any animation is past its delay and still running at
    /// `now`.
    ///
    /// Unlike [`NodeAnimations::is_animating`], animations still waiting out
    /// their delay do not count as active. The pipeline uses this to decide
    /// whether frames must keep coming (`true`) or whether the platform can
    /// sleep until `next_wakeup` (`false` during the delay phase).
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimProperty, AnimValue, NodeAnimations};
    /// use rui_style::{Easing, Transition as StyleTransition, TransitionProperties};
    ///
    /// let mut anims = NodeAnimations::new();
    /// let start = Instant::now();
    /// let tr = StyleTransition::new(100.0, 50.0, Easing::Linear)
    ///     .with_properties(TransitionProperties::OPACITY);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    /// // Still in the delay phase: not active, but animating.
    /// assert!(anims.is_animating(start + Duration::from_millis(25)));
    /// assert!(!anims.is_active(start + Duration::from_millis(25)));
    /// // Past the delay: active.
    /// assert!(anims.is_active(start + Duration::from_millis(75)));
    /// ```
    pub fn is_active(&self, now: Instant) -> bool {
        self.transitions
            .iter()
            .any(|t| t.as_ref().is_some_and(|t| t.is_active(now)))
            || self.keyframe.as_ref().is_some_and(|k| k.is_active(now))
            || self
                .layout
                .as_ref()
                .is_some_and(|layout| layout.transition.as_ref().is_some_and(|t| t.is_active(now)))
            || self
                .flight
                .as_ref()
                .is_some_and(|flight| flight.transition.is_active(now))
    }

    /// Returns whether `property` is currently driven by a running transition
    /// or keyframe animation at `now`, including the delay phase.
    pub fn property_animating(&self, property: AnimProperty, now: Instant) -> bool {
        let index = property as usize;
        if self.transitions[index]
            .as_ref()
            .is_some_and(|t| !t.is_done(now))
        {
            return true;
        }
        self.keyframe_properties & property.mask() != 0
            && self.keyframe.as_ref().is_some_and(|k| !k.is_done(now))
    }

    /// Returns the earliest time at which the platform should wake next.
    ///
    /// During a delay phase this is the delay end, so a delayed animation
    /// wakes the platform when it becomes active rather than sleeping through
    /// the whole animation. Once active, it is the earliest end time.
    /// Infinite keyframe animations return `None` once they are active.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::anim::{AnimProperty, AnimValue, NodeAnimations};
    /// use rui_style::{Easing, Transition as StyleTransition, TransitionProperties};
    ///
    /// let mut anims = NodeAnimations::new();
    /// let start = Instant::now();
    /// let tr = StyleTransition::new(100.0, 0.0, Easing::Linear)
    ///     .with_properties(TransitionProperties::OPACITY);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(1.0), &tr, start);
    /// anims.set_target(AnimProperty::Opacity, AnimValue::Scalar(0.0), &tr, start);
    /// assert_eq!(anims.next_wakeup(start), Some(start + Duration::from_millis(100)));
    /// ```
    pub fn next_wakeup(&self, now: Instant) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        for transition in self.transitions.iter().flatten() {
            let wakeup = transition.wakeup_time(now);
            earliest = Some(match earliest {
                Some(current) => current.min(wakeup),
                None => wakeup,
            });
        }
        if let Some(keyframe) = self.keyframe.as_ref()
            && let Some(wakeup) = keyframe.wakeup_time(now)
        {
            earliest = Some(match earliest {
                Some(current) => current.min(wakeup),
                None => wakeup,
            });
        }
        if let Some(transition) = self
            .layout
            .as_ref()
            .and_then(|layout| layout.transition.as_ref())
        {
            let wakeup = transition.wakeup_time(now);
            earliest = Some(match earliest {
                Some(current) => current.min(wakeup),
                None => wakeup,
            });
        }
        if let Some(flight) = self.flight.as_ref() {
            let wakeup = flight.transition.wakeup_time(now);
            earliest = Some(match earliest {
                Some(current) => current.min(wakeup),
                None => wakeup,
            });
        }
        earliest
    }

    /// Clears the remembered finished-keyframe descriptor.
    ///
    /// Called when the style removes the animation entirely, so re-adding the
    /// same descriptor later starts a fresh animation.
    pub(crate) fn clear_finished_keyframe(&mut self) {
        self.finished_keyframe = None;
    }

    /// Clears all running animations and sampled values.
    ///
    /// Used when reduced motion is activated or a node is hidden: styles jump
    /// directly to their target values without interpolation. Recorded targets
    /// are kept; call [`NodeAnimations::sync_targets`] to realign them with the
    /// current style.
    pub(crate) fn clear_all(&mut self) {
        self.transitions = Default::default();
        self.keyframe = None;
        self.sampled = Default::default();
        self.finished_keyframe = None;
        self.keyframe_properties = 0;
        self.held_properties = 0;
        self.layout = None;
        self.flight = None;
    }

    /// Records the current targets without starting transitions.
    ///
    /// Used while reduced motion is active or a node is hidden, so that
    /// re-enabling motion or re-showing the node does not start a spurious
    /// transition from a stale target.
    pub(crate) fn sync_targets(&mut self, style: &ComputedStyle) {
        self.targets = extract_targets(style);
    }

    /// Returns whether any sampled values are stored.
    pub(crate) fn has_samples(&self) -> bool {
        self.sampled.iter().any(Option::is_some)
    }

    /// Returns the layout motion offset and painted size for geometry walks:
    /// the delta between the displayed and the layout position, and the
    /// displayed size of the node's own box. `None` when no layout motion is
    /// running, so callers use the layout bounds unchanged.
    ///
    /// A shared-element flight takes precedence over the layout slot: the
    /// delta is the displayed parent-space rect minus the natural one, and
    /// the painted size is the displayed size.
    pub(crate) fn layout_offset(&self) -> Option<(crate::geom::Point, Size)> {
        if let Some(flight) = self.flight.as_ref() {
            let delta = crate::geom::Point::new(
                flight.sampled[0] - flight.target[0],
                flight.sampled[1] - flight.target[1],
            );
            let size = Size::new(flight.sampled[2], flight.sampled[3]);
            return Some((delta, size));
        }
        let layout = self.layout.as_ref()?;
        let sampled = layout.sampled?;
        let delta =
            crate::geom::Point::new(sampled[0] - layout.target[0], sampled[1] - layout.target[1]);
        let size = Size::new(sampled[2], sampled[3]);
        Some((delta, size))
    }

    /// Applies the last sampled values to `style`, overriding the corresponding
    /// fields. Transform translations are resolved against the element `size`.
    /// Returns whether any field was changed.
    ///
    /// ```rust
    /// use rui_core::anim::NodeAnimations;
    /// use rui_core::geom::Size;
    /// use rui_style::ComputedStyle;
    ///
    /// let anims = NodeAnimations::new();
    /// let mut style = ComputedStyle::default();
    /// assert!(!anims.apply_to_style(&mut style, Size::new(100.0, 100.0)));
    /// ```
    pub fn apply_to_style(&self, style: &mut ComputedStyle, size: Size) -> bool {
        let mut changed = false;
        for property in AnimProperty::ALL {
            let Some(value) = self.sampled[property as usize].as_ref() else {
                continue;
            };
            changed |= apply_value(style, property, value, size);
        }
        changed
    }
}

/// Applies a single animated value to the matching style field.
fn apply_value(
    style: &mut ComputedStyle,
    property: AnimProperty,
    value: &AnimValue,
    size: Size,
) -> bool {
    match (property, value) {
        (AnimProperty::Background, AnimValue::Color(color)) => {
            if style.background_color != *color {
                style.background_color = *color;
                return true;
            }
        }
        (AnimProperty::Foreground, AnimValue::Color(color)) => {
            if style.foreground != *color {
                style.foreground = *color;
                return true;
            }
        }
        (AnimProperty::BorderColor, AnimValue::Color(color)) => {
            if style.border_color != *color {
                style.border_color = *color;
                return true;
            }
        }
        (AnimProperty::OutlineColor, AnimValue::Color(color)) => {
            if style.outline_color != *color {
                style.outline_color = *color;
                return true;
            }
        }
        (AnimProperty::RingColor, AnimValue::Color(color)) => {
            if style.ring_color != *color {
                style.ring_color = *color;
                return true;
            }
        }
        (AnimProperty::Opacity, AnimValue::Scalar(opacity)) => {
            if style.opacity != *opacity {
                style.opacity = *opacity;
                return true;
            }
        }
        (AnimProperty::Transform, AnimValue::Transform(transform)) => {
            let resolved = transform.resolve(size);
            if style.transform != resolved {
                style.transform = resolved;
                return true;
            }
        }
        (AnimProperty::Shadow, AnimValue::Shadows(shadows)) if style.shadows != *shadows => {
            style.shadows = shadows.clone();
            return true;
        }
        _ => {}
    }
    false
}

/// Extracts the animatable target values from a resolved style.
///
/// Returns one value per animatable property, so the caller can compare
/// against previously stored targets. The shadow target is always present; an
/// element without shadows has an empty list, which lets `shadow-none` and
/// `shadow-lg` transition into each other.
///
/// ```rust
/// use rui_core::anim::{extract_targets, AnimProperty, AnimValue};
/// use rui_style::ComputedStyle;
///
/// let style = ComputedStyle::default();
/// let targets = extract_targets(&style);
/// assert_eq!(targets[AnimProperty::Opacity as usize], Some(AnimValue::Scalar(1.0)));
/// ```
pub fn extract_targets(style: &ComputedStyle) -> [Option<AnimValue>; PROPERTY_COUNT] {
    let mut targets: [Option<AnimValue>; PROPERTY_COUNT] = Default::default();
    targets[AnimProperty::Background as usize] = Some(AnimValue::Color(style.background_color));
    targets[AnimProperty::Foreground as usize] = Some(AnimValue::Color(style.foreground));
    targets[AnimProperty::BorderColor as usize] = Some(AnimValue::Color(style.border_color));
    targets[AnimProperty::OutlineColor as usize] = Some(AnimValue::Color(style.outline_color));
    targets[AnimProperty::RingColor as usize] = Some(AnimValue::Color(style.ring_color));
    targets[AnimProperty::Opacity as usize] = Some(AnimValue::Scalar(style.opacity));
    targets[AnimProperty::Transform as usize] = Some(AnimValue::Transform(style.transform.into()));
    targets[AnimProperty::Shadow as usize] = Some(AnimValue::Shadows(style.shadows.clone()));
    targets
}

/// Whether reduced motion is requested, either by the system setting or by the
/// `motion-reduce` style variant.
///
/// When active, transitions and keyframe animations are skipped and styles jump
/// directly to their target values.
///
/// # Example
///
/// ```rust
/// use rui_core::anim::MotionPreferences;
///
/// let prefs = MotionPreferences { reduced_motion: true };
/// assert!(prefs.reduced_motion);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionPreferences {
    /// Whether the user prefers reduced motion.
    pub reduced_motion: bool,
}

/// Warns once per unknown animation name.
///
/// Theme-defined keyframes are out of scope for the runtime; an animation name
/// without a built-in definition must not silently do nothing. The warning is
/// emitted at most once per name per process.
///
/// See `docs/content/5.reference/tailwind-differences.md` for the documented limitation.
pub fn warn_unknown_animation(name: &str) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let warned = WARNED.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = warned.lock().unwrap_or_else(|e| e.into_inner());
    if guard.insert(name.to_string()) {
        eprintln!(
            "rust-ui: unknown animation `{name}` has no keyframe definition; \
             the element will not animate (see docs/content/5.reference/tailwind-differences.md)"
        );
    }
}
