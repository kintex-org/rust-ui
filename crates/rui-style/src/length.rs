//! Length type used by style declarations and computed styles.

/// A CSS-like length in logical pixels.
///
/// `Rem` values are converted to `Px` against the root font size during style
/// resolution. `Percent` and `Auto` remain symbolic for the layout engine, and
/// intrinsic sizing keywords (`MinContent`, `MaxContent`, `FitContent`) are
/// interpreted by the layout engine.
///
/// # Example
///
/// ```rust
/// use rui_style::Length;
///
/// assert_eq!(Length::rem(1.0).resolve(16.0, 200.0), Some(16.0));
/// assert_eq!(Length::percent(50.0).resolve(16.0, 200.0), Some(100.0));
/// assert_eq!(Length::Auto.resolve(16.0, 200.0), None);
/// assert_eq!(Length::MinContent.resolve(16.0, 200.0), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Length {
    /// Absolute logical pixels.
    Px(f32),
    /// Multiples of the root `rem` size.
    Rem(f32),
    /// Percentage of the containing block.
    Percent(f32),
    /// Size determined by the layout algorithm.
    #[default]
    Auto,
    /// Smallest size that fits the content without wrapping.
    MinContent,
    /// Size that fits the content without excess space.
    MaxContent,
    /// Size clamped between min-content and an available size.
    FitContent,
}

impl Length {
    /// Creates a pixel length.
    ///
    /// ```rust
    /// use rui_style::Length;
    ///
    /// assert_eq!(Length::px(12.0), Length::Px(12.0));
    /// ```
    pub const fn px(value: f32) -> Self {
        Self::Px(value)
    }

    /// Creates a `rem` length.
    ///
    /// ```rust
    /// use rui_style::Length;
    ///
    /// assert_eq!(Length::rem(0.5), Length::Rem(0.5));
    /// ```
    pub const fn rem(value: f32) -> Self {
        Self::Rem(value)
    }

    /// Creates a percentage length.
    ///
    /// ```rust
    /// use rui_style::Length;
    ///
    /// assert_eq!(Length::percent(100.0), Length::Percent(100.0));
    /// ```
    pub const fn percent(value: f32) -> Self {
        Self::Percent(value)
    }

    /// Returns whether the length is `Length::Auto`.
    ///
    /// ```rust
    /// use rui_style::Length;
    ///
    /// assert!(Length::Auto.is_auto());
    /// assert!(!Length::px(1.0).is_auto());
    /// assert!(!Length::MaxContent.is_auto());
    /// ```
    pub const fn is_auto(self) -> bool {
        matches!(self, Self::Auto)
    }

    /// Returns whether the length is an intrinsic sizing keyword.
    ///
    /// ```rust
    /// use rui_style::Length;
    ///
    /// assert!(Length::MinContent.is_intrinsic());
    /// assert!(!Length::px(4.0).is_intrinsic());
    /// ```
    pub const fn is_intrinsic(self) -> bool {
        matches!(self, Self::MinContent | Self::MaxContent | Self::FitContent)
    }

    /// Resolves the length to logical pixels against `rem_px` and a percentage base.
    ///
    /// Returns `None` for `Auto` and the intrinsic sizing keywords.
    ///
    /// ```rust
    /// use rui_style::Length;
    ///
    /// assert_eq!(Length::px(8.0).resolve(16.0, 100.0), Some(8.0));
    /// assert_eq!(Length::rem(2.0).resolve(16.0, 100.0), Some(32.0));
    /// assert_eq!(Length::FitContent.resolve(16.0, 100.0), None);
    /// ```
    pub fn resolve(self, rem_px: f32, percent_base: f32) -> Option<f32> {
        match self {
            Self::Px(v) => Some(v),
            Self::Rem(v) => Some(v * rem_px),
            Self::Percent(v) => Some(v / 100.0 * percent_base),
            Self::Auto | Self::MinContent | Self::MaxContent | Self::FitContent => None,
        }
    }

    /// Converts `Rem` values to `Px` using `rem_px`, leaving other variants unchanged.
    ///
    /// ```rust
    /// use rui_style::Length;
    ///
    /// assert_eq!(Length::rem(2.0).resolve_rem(16.0), Length::px(32.0));
    /// assert_eq!(Length::percent(50.0).resolve_rem(16.0), Length::percent(50.0));
    /// assert_eq!(Length::MinContent.resolve_rem(16.0), Length::MinContent);
    /// ```
    pub const fn resolve_rem(self, rem_px: f32) -> Self {
        match self {
            Self::Rem(v) => Self::Px(v * rem_px),
            other => other,
        }
    }
}

/// Shorthand for `Length::px`.
///
/// # Example
///
/// ```rust
/// use rui_style::{px, Length};
///
/// assert_eq!(px(13.0), Length::Px(13.0));
/// ```
pub const fn px(value: f32) -> Length {
    Length::Px(value)
}

/// Shorthand for `Length::rem`.
///
/// # Example
///
/// ```rust
/// use rui_style::{rem, Length};
///
/// assert_eq!(rem(1.0), Length::Rem(1.0));
/// ```
pub const fn rem(value: f32) -> Length {
    Length::Rem(value)
}

/// Shorthand for `Length::percent`.
///
/// # Example
///
/// ```rust
/// use rui_style::{percent, Length};
///
/// assert_eq!(percent(50.0), Length::Percent(50.0));
/// ```
pub const fn percent(value: f32) -> Length {
    Length::Percent(value)
}

/// Shorthand for `Length::Auto`.
///
/// # Example
///
/// ```rust
/// use rui_style::{auto, Length};
///
/// assert_eq!(auto(), Length::Auto);
/// ```
pub const fn auto() -> Length {
    Length::Auto
}
