//! Inline style builder used by `Element::style`.

use crate::class::{Class, StyleDecl};
use crate::color::ThemeColor;
use crate::condition::Condition;
use crate::length::Length;
use crate::prop::Prop;

/// Builder for computed inline styles, used as an escape hatch next to classes.
///
/// # Example
///
/// ```rust
/// use rui_style::{px, InlineStyle};
///
/// let style = InlineStyle::new().padding_x(px(13.0)).opacity(0.5);
/// assert!(!style.decls().is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InlineStyle {
    decls: Vec<StyleDecl>,
}

impl InlineStyle {
    /// Creates an empty inline style builder.
    ///
    /// ```rust
    /// use rui_style::InlineStyle;
    ///
    /// assert!(InlineStyle::new().decls().is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an arbitrary property with no condition.
    ///
    /// ```rust
    /// use rui_style::{Display, InlineStyle, Prop};
    ///
    /// let style = InlineStyle::new().prop(Prop::Display(Display::Grid));
    /// assert_eq!(style.decls().len(), 1);
    /// ```
    pub fn prop(mut self, prop: Prop) -> Self {
        self.decls.push(StyleDecl::new(Condition::Always, prop));
        self
    }

    /// Sets padding on all four edges.
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().padding(px(8.0));
    /// assert_eq!(style.decls().len(), 4);
    /// ```
    pub fn padding(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::PaddingTop(value)),
            StyleDecl::new(Condition::Always, Prop::PaddingRight(value)),
            StyleDecl::new(Condition::Always, Prop::PaddingBottom(value)),
            StyleDecl::new(Condition::Always, Prop::PaddingLeft(value)),
        ]);
        self
    }

    /// Sets horizontal padding (left and right).
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().padding_x(px(13.0));
    /// assert_eq!(style.decls().len(), 2);
    /// ```
    pub fn padding_x(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::PaddingLeft(value)),
            StyleDecl::new(Condition::Always, Prop::PaddingRight(value)),
        ]);
        self
    }

    /// Sets vertical padding (top and bottom).
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().padding_y(px(4.0));
    /// assert_eq!(style.decls().len(), 2);
    /// ```
    pub fn padding_y(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::PaddingTop(value)),
            StyleDecl::new(Condition::Always, Prop::PaddingBottom(value)),
        ]);
        self
    }

    /// Sets margin on all four edges.
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().margin(px(8.0));
    /// assert_eq!(style.decls().len(), 4);
    /// ```
    pub fn margin(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::MarginTop(value)),
            StyleDecl::new(Condition::Always, Prop::MarginRight(value)),
            StyleDecl::new(Condition::Always, Prop::MarginBottom(value)),
            StyleDecl::new(Condition::Always, Prop::MarginLeft(value)),
        ]);
        self
    }

    /// Sets horizontal margin (left and right).
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().margin_x(px(8.0));
    /// assert_eq!(style.decls().len(), 2);
    /// ```
    pub fn margin_x(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::MarginLeft(value)),
            StyleDecl::new(Condition::Always, Prop::MarginRight(value)),
        ]);
        self
    }

    /// Sets vertical margin (top and bottom).
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().margin_y(px(8.0));
    /// assert_eq!(style.decls().len(), 2);
    /// ```
    pub fn margin_y(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::MarginTop(value)),
            StyleDecl::new(Condition::Always, Prop::MarginBottom(value)),
        ]);
        self
    }

    /// Sets both row and column gap.
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().gap(px(8.0));
    /// assert_eq!(style.decls().len(), 2);
    /// ```
    pub fn gap(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::RowGap(value)),
            StyleDecl::new(Condition::Always, Prop::ColumnGap(value)),
        ]);
        self
    }

    /// Sets width.
    ///
    /// ```rust
    /// use rui_style::{percent, InlineStyle};
    ///
    /// let style = InlineStyle::new().width(percent(100.0));
    /// assert_eq!(style.decls().len(), 1);
    /// ```
    pub fn width(self, value: Length) -> Self {
        self.prop(Prop::Width(value))
    }

    /// Sets height.
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().height(px(32.0));
    /// assert_eq!(style.decls().len(), 1);
    /// ```
    pub fn height(self, value: Length) -> Self {
        self.prop(Prop::Height(value))
    }

    /// Sets the background color token.
    ///
    /// ```rust
    /// use rui_style::{InlineStyle, Theme};
    ///
    /// let theme = Theme::default();
    /// let style = InlineStyle::new().background(theme.get_color("primary").unwrap());
    /// assert_eq!(style.decls().len(), 1);
    /// ```
    pub fn background(self, color: ThemeColor) -> Self {
        self.prop(Prop::BackgroundColor(color))
    }

    /// Sets the foreground color token.
    ///
    /// ```rust
    /// use rui_style::{InlineStyle, Theme};
    ///
    /// let theme = Theme::default();
    /// let style = InlineStyle::new().foreground(theme.get_color("foreground").unwrap());
    /// assert_eq!(style.decls().len(), 1);
    /// ```
    pub fn foreground(self, color: ThemeColor) -> Self {
        self.prop(Prop::Foreground(color))
    }

    /// Sets all four corner radii.
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let style = InlineStyle::new().radius(px(8.0));
    /// assert_eq!(style.decls().len(), 4);
    /// ```
    pub fn radius(mut self, value: Length) -> Self {
        self.decls.extend([
            StyleDecl::new(Condition::Always, Prop::BorderTopLeftRadius(value)),
            StyleDecl::new(Condition::Always, Prop::BorderTopRightRadius(value)),
            StyleDecl::new(Condition::Always, Prop::BorderBottomRightRadius(value)),
            StyleDecl::new(Condition::Always, Prop::BorderBottomLeftRadius(value)),
        ]);
        self
    }

    /// Sets element opacity.
    ///
    /// ```rust
    /// use rui_style::InlineStyle;
    ///
    /// assert_eq!(InlineStyle::new().opacity(0.25).decls().len(), 1);
    /// ```
    pub fn opacity(self, value: f32) -> Self {
        self.prop(Prop::Opacity(value))
    }

    /// Returns the declarations collected so far.
    ///
    /// ```rust
    /// use rui_style::InlineStyle;
    ///
    /// assert!(InlineStyle::new().decls().is_empty());
    /// ```
    pub fn decls(&self) -> &[StyleDecl] {
        &self.decls
    }

    /// Converts the inline style into a class whose declarations apply unconditionally.
    ///
    /// ```rust
    /// use rui_style::{px, InlineStyle};
    ///
    /// let class = InlineStyle::new().padding_x(px(4.0)).into_class();
    /// assert_eq!(class.decls().len(), 2);
    /// ```
    pub fn into_class(self) -> Class {
        Class {
            decls: std::borrow::Cow::Owned(self.decls),
            source: std::borrow::Cow::Borrowed(""),
            group: false,
        }
    }
}
