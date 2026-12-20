//! Resolved style values for a single element.

use crate::color::Rgba;
use crate::length::Length;
use crate::prop::{
    AlignContent, AlignItems, AlignSelf, Animation, CursorStyle, Display, FlexDirection, FlexWrap,
    FontStyle, GradientDirection, GridAutoFlow, GridTemplate, JustifyContent, JustifyItems,
    JustifySelf, LineHeight, LinearGradient, ObjectFit, Overflow, Overscroll, PointerEvents,
    Position, Shadow, TextAlign, TextDecoration, TextOverflow, Transform, Transition, UserSelect,
    WhiteSpace,
};

/// A box shadow with its color resolved for the active color mode.
///
/// Declarations use `crate::Shadow` with a `crate::ThemeColor`; resolution
/// produces one `ResolvedShadow` per declared shadow.
///
/// # Example
///
/// ```rust
/// use rui_style::{ResolvedShadow, Rgba};
///
/// let shadow = ResolvedShadow { offset_x: 0.0, offset_y: 2.0, blur: 4.0, spread: 0.0, color: Rgba::new(0.0, 0.0, 0.0, 0.25), inset: false };
/// assert_eq!(shadow.blur, 4.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedShadow {
    /// Horizontal offset in logical pixels.
    pub offset_x: f32,
    /// Vertical offset in logical pixels.
    pub offset_y: f32,
    /// Blur radius in logical pixels.
    pub blur: f32,
    /// Spread radius in logical pixels.
    pub spread: f32,
    /// Resolved shadow color.
    pub color: Rgba,
    /// Whether the shadow is drawn inside the box.
    pub inset: bool,
}

impl ResolvedShadow {
    /// Resolves a declaration shadow against the active color mode.
    ///
    /// ```rust
    /// use rui_style::{ResolvedShadow, Rgba, Shadow, ThemeColor};
    ///
    /// let declaration = Shadow::new(0.0, 1.0, 2.0, 0.0, ThemeColor::new(Rgba::WHITE, Rgba::BLACK));
    /// assert_eq!(ResolvedShadow::resolve(&declaration, true).color, Rgba::BLACK);
    /// ```
    pub fn resolve(shadow: &Shadow, dark: bool) -> Self {
        Self {
            offset_x: shadow.offset_x,
            offset_y: shadow.offset_y,
            blur: shadow.blur,
            spread: shadow.spread,
            color: shadow.color.resolve(dark),
            inset: shadow.inset,
        }
    }
}

/// Fully resolved style values for one element.
///
/// Lengths with `Rem` are converted to `Px` during resolution; `Percent`, `Auto`,
/// and the intrinsic sizing keywords stay symbolic for the layout engine. Colors
/// are already resolved for the active light or dark mode. Transform, gradient,
/// and transition components are stored individually so independent utilities do
/// not overwrite each other.
///
/// # Example
///
/// ```rust
/// use rui_style::ComputedStyle;
///
/// let style = ComputedStyle::default();
/// assert_eq!(style.opacity, 1.0);
/// assert_eq!(style.font_size, 16.0);
/// assert!(style.background_gradient().is_none());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    /// `display` value.
    pub display: Display,
    /// Positioning scheme.
    pub position: Position,
    /// Top inset.
    pub inset_top: Length,
    /// Right inset.
    pub inset_right: Length,
    /// Bottom inset.
    pub inset_bottom: Length,
    /// Left inset.
    pub inset_left: Length,
    /// Paint order within the stacking context.
    pub z_index: i32,
    /// Main axis direction.
    pub flex_direction: FlexDirection,
    /// Flex wrapping mode.
    pub flex_wrap: FlexWrap,
    /// Flex grow factor.
    pub flex_grow: f32,
    /// Flex shrink factor.
    pub flex_shrink: f32,
    /// Flex basis.
    pub flex_basis: Length,
    /// Cross-axis alignment of children.
    pub align_items: AlignItems,
    /// Cross-axis alignment of this item.
    pub align_self: AlignSelf,
    /// Main-axis distribution of children.
    pub justify_content: JustifyContent,
    /// Block-axis distribution of grid tracks.
    pub align_content: AlignContent,
    /// Default inline-axis alignment of grid items.
    pub justify_items: JustifyItems,
    /// Inline-axis alignment of this grid item.
    pub justify_self: JustifySelf,
    /// Visual order within a flex or grid container.
    pub order: i32,
    /// Gap between rows.
    pub row_gap: Length,
    /// Gap between columns.
    pub column_gap: Length,
    /// Horizontal spacing between children evaluated by `rui-layout`.
    pub space_x: Length,
    /// Vertical spacing between children evaluated by `rui-layout`.
    pub space_y: Length,
    /// Grid column template.
    pub grid_columns: GridTemplate,
    /// Grid row template.
    pub grid_rows: GridTemplate,
    /// Number of grid columns spanned by this item.
    pub grid_column_span: u16,
    /// Number of grid rows spanned by this item.
    pub grid_row_span: u16,
    /// Start column line of this grid item, or `None` for auto.
    pub grid_column_start: Option<i16>,
    /// End column line of this grid item, or `None` for auto.
    pub grid_column_end: Option<i16>,
    /// Start row line of this grid item, or `None` for auto.
    pub grid_row_start: Option<i16>,
    /// End row line of this grid item, or `None` for auto.
    pub grid_row_end: Option<i16>,
    /// Auto-placement flow of grid items.
    pub grid_auto_flow: GridAutoFlow,
    /// Horizontal overflow handling.
    pub overflow_x: Overflow,
    /// Vertical overflow handling.
    pub overflow_y: Overflow,
    /// Horizontal overscroll behavior.
    pub overscroll_x: Overscroll,
    /// Vertical overscroll behavior.
    pub overscroll_y: Overscroll,
    /// Preferred width.
    pub width: Length,
    /// Preferred height.
    pub height: Length,
    /// Minimum width.
    pub min_width: Length,
    /// Minimum height.
    pub min_height: Length,
    /// Maximum width.
    pub max_width: Length,
    /// Maximum height.
    pub max_height: Length,
    /// Preferred aspect ratio (width divided by height).
    pub aspect_ratio: Option<f32>,
    /// Top padding.
    pub padding_top: Length,
    /// Right padding.
    pub padding_right: Length,
    /// Bottom padding.
    pub padding_bottom: Length,
    /// Left padding.
    pub padding_left: Length,
    /// Top margin.
    pub margin_top: Length,
    /// Right margin.
    pub margin_right: Length,
    /// Bottom margin.
    pub margin_bottom: Length,
    /// Left margin.
    pub margin_left: Length,
    /// How replaced content fills its box.
    pub object_fit: ObjectFit,
    /// Font family name.
    pub font_family: &'static str,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Font weight, for example `400` or `700`.
    pub font_weight: u16,
    /// Font style.
    pub font_style: FontStyle,
    /// Line height.
    pub line_height: LineHeight,
    /// Extra letter spacing in logical pixels.
    pub letter_spacing: f32,
    /// Horizontal text alignment.
    pub text_align: TextAlign,
    /// Text decoration.
    pub text_decoration: TextDecoration,
    /// White-space behavior.
    pub white_space: WhiteSpace,
    /// Text overflow behavior.
    pub text_overflow: TextOverflow,
    /// Maximum number of text lines.
    pub line_clamp: Option<u32>,
    /// Background color.
    pub background_color: Rgba,
    /// Direction of the background linear gradient.
    pub gradient_direction: GradientDirection,
    /// Resolved start stop color of the background gradient.
    pub gradient_from: Option<Rgba>,
    /// Start stop position in percent.
    pub gradient_from_position: f32,
    /// Resolved optional middle stop color of the background gradient.
    pub gradient_via: Option<Rgba>,
    /// Middle stop position in percent.
    pub gradient_via_position: Option<f32>,
    /// Resolved end stop color of the background gradient.
    pub gradient_to: Option<Rgba>,
    /// End stop position in percent.
    pub gradient_to_position: f32,
    /// Top border width in logical pixels.
    pub border_top_width: f32,
    /// Right border width in logical pixels.
    pub border_right_width: f32,
    /// Bottom border width in logical pixels.
    pub border_bottom_width: f32,
    /// Left border width in logical pixels.
    pub border_left_width: f32,
    /// Border color; defaults to the element's resolved foreground (`currentColor`).
    pub border_color: Rgba,
    /// Top-left corner radius.
    pub border_top_left_radius: Length,
    /// Top-right corner radius.
    pub border_top_right_radius: Length,
    /// Bottom-right corner radius.
    pub border_bottom_right_radius: Length,
    /// Bottom-left corner radius.
    pub border_bottom_left_radius: Length,
    /// Outline width in logical pixels.
    pub outline_width: f32,
    /// Outline color; defaults to the element's resolved foreground (`currentColor`).
    pub outline_color: Rgba,
    /// Outline offset in logical pixels.
    pub outline_offset: f32,
    /// Focus-ring width in logical pixels.
    pub ring_width: f32,
    /// Focus-ring color; defaults to the element's resolved foreground (`currentColor`).
    pub ring_color: Rgba,
    /// Focus-ring offset in logical pixels.
    pub ring_offset: f32,
    /// Resolved box shadows in paint order.
    pub shadows: Vec<ResolvedShadow>,
    /// Element opacity.
    pub opacity: f32,
    /// Blur radius in logical pixels.
    pub blur: f32,
    /// Backdrop blur radius in logical pixels.
    pub backdrop_blur: f32,
    /// Paint-time transform.
    pub transform: Transform,
    /// Transition descriptor assembled from the transition properties.
    pub transition: Transition,
    /// Animation descriptor.
    pub animation: Option<Animation>,
    /// Theme-defined keyframes attached to the animation descriptor, if any.
    pub animation_keyframes: Option<crate::theme::ThemeKeyframes>,
    /// Cursor style.
    pub cursor: CursorStyle,
    /// Pointer-events behavior.
    pub pointer_events: PointerEvents,
    /// Text selection behavior.
    pub user_select: UserSelect,
    /// Whether the element sets `user_select` itself instead of inheriting it.
    ///
    /// Controls inside selectable text are not selectable unless they opt in
    /// themselves, which the inherited value alone cannot tell. Not inherited.
    pub has_own_user_select: bool,
    /// Foreground (text) color.
    pub foreground: Rgba,
    /// Whether the element sets `foreground` itself instead of inheriting it.
    ///
    /// An element with its own color keeps it while an ancestor animates its
    /// color, even when both colors are equal. Not inherited.
    pub has_own_foreground: bool,
}

impl ComputedStyle {
    /// Builds the starting style for a child from its parent style.
    ///
    /// Only inheritable properties are copied (typography, foreground color, cursor,
    /// and text selection); all other properties, including non-inherited
    /// `text_overflow`, `line_clamp`, `has_own_foreground` and
    /// `has_own_user_select`, reset to their initial values.
    ///
    /// ```rust
    /// use rui_style::{ComputedStyle, Rgba};
    ///
    /// let mut parent = ComputedStyle::default();
    /// parent.foreground = Rgba::rgb(1.0, 0.0, 0.0);
    /// let child = ComputedStyle::inherit_from(&parent);
    /// assert_eq!(child.foreground, parent.foreground);
    /// ```
    pub fn inherit_from(parent: &Self) -> Self {
        Self {
            font_family: parent.font_family,
            font_size: parent.font_size,
            font_weight: parent.font_weight,
            font_style: parent.font_style,
            line_height: parent.line_height,
            letter_spacing: parent.letter_spacing,
            text_align: parent.text_align,
            text_decoration: parent.text_decoration,
            white_space: parent.white_space,
            foreground: parent.foreground,
            cursor: parent.cursor,
            user_select: parent.user_select,
            ..Self::default()
        }
    }

    /// Builds the resolved background gradient when any gradient stop is set.
    ///
    /// Returns `None` when no start, middle, or end stop color is present. A
    /// missing middle stop position defaults to `50%`.
    ///
    /// ```rust
    /// use rui_style::{ComputedStyle, GradientDirection, Rgba};
    ///
    /// let mut style = ComputedStyle::default();
    /// style.gradient_direction = GradientDirection::ToRight;
    /// style.gradient_from = Some(Rgba::BLACK);
    /// style.gradient_to = Some(Rgba::WHITE);
    /// let gradient = style.background_gradient().expect("gradient");
    /// assert_eq!(gradient.direction, GradientDirection::ToRight);
    /// ```
    pub fn background_gradient(&self) -> Option<LinearGradient> {
        if self.gradient_from.is_none() && self.gradient_via.is_none() && self.gradient_to.is_none()
        {
            return None;
        }
        Some(LinearGradient {
            direction: self.gradient_direction,
            from: self.gradient_from.unwrap_or(Rgba::TRANSPARENT),
            from_position: self.gradient_from_position,
            via: self.gradient_via,
            via_position: self
                .gradient_via
                .map(|_| self.gradient_via_position.unwrap_or(50.0)),
            to: self.gradient_to.unwrap_or(Rgba::TRANSPARENT),
            to_position: self.gradient_to_position,
        })
    }
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            display: Display::Block,
            position: Position::Static,
            inset_top: Length::Auto,
            inset_right: Length::Auto,
            inset_bottom: Length::Auto,
            inset_left: Length::Auto,
            z_index: 0,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            align_items: AlignItems::Stretch,
            align_self: AlignSelf::Auto,
            justify_content: JustifyContent::FlexStart,
            align_content: AlignContent::Stretch,
            justify_items: JustifyItems::Stretch,
            justify_self: JustifySelf::Auto,
            order: 0,
            row_gap: Length::Px(0.0),
            column_gap: Length::Px(0.0),
            space_x: Length::Px(0.0),
            space_y: Length::Px(0.0),
            grid_columns: GridTemplate::None,
            grid_rows: GridTemplate::None,
            grid_column_span: 1,
            grid_row_span: 1,
            grid_column_start: None,
            grid_column_end: None,
            grid_row_start: None,
            grid_row_end: None,
            grid_auto_flow: GridAutoFlow::Row,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            overscroll_x: Overscroll::Auto,
            overscroll_y: Overscroll::Auto,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            aspect_ratio: None,
            padding_top: Length::Px(0.0),
            padding_right: Length::Px(0.0),
            padding_bottom: Length::Px(0.0),
            padding_left: Length::Px(0.0),
            margin_top: Length::Px(0.0),
            margin_right: Length::Px(0.0),
            margin_bottom: Length::Px(0.0),
            margin_left: Length::Px(0.0),
            object_fit: ObjectFit::Fill,
            font_family: "sans-serif",
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: LineHeight::Normal,
            letter_spacing: 0.0,
            text_align: TextAlign::Left,
            text_decoration: TextDecoration::None,
            white_space: WhiteSpace::Normal,
            text_overflow: TextOverflow::Clip,
            line_clamp: None,
            background_color: Rgba::TRANSPARENT,
            gradient_direction: GradientDirection::ToBottom,
            gradient_from: None,
            gradient_from_position: 0.0,
            gradient_via: None,
            gradient_via_position: None,
            gradient_to: None,
            gradient_to_position: 100.0,
            border_top_width: 0.0,
            border_right_width: 0.0,
            border_bottom_width: 0.0,
            border_left_width: 0.0,
            border_color: Rgba::BLACK,
            border_top_left_radius: Length::Px(0.0),
            border_top_right_radius: Length::Px(0.0),
            border_bottom_right_radius: Length::Px(0.0),
            border_bottom_left_radius: Length::Px(0.0),
            outline_width: 0.0,
            outline_color: Rgba::BLACK,
            outline_offset: 0.0,
            ring_width: 0.0,
            ring_color: Rgba::BLACK,
            ring_offset: 0.0,
            shadows: Vec::new(),
            opacity: 1.0,
            blur: 0.0,
            backdrop_blur: 0.0,
            transform: Transform::IDENTITY,
            transition: Transition::default(),
            animation: None,
            animation_keyframes: None,
            cursor: CursorStyle::Default,
            pointer_events: PointerEvents::Auto,
            user_select: UserSelect::Auto,
            has_own_user_select: false,
            foreground: Rgba::BLACK,
            has_own_foreground: false,
        }
    }
}
