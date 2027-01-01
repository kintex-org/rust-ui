//! Style resolution from classes and a context.

use crate::class::Class;
use crate::color::ThemeColor;
use crate::computed::{ComputedStyle, ResolvedShadow};
use crate::condition::{Condition, ResolveCx};
use crate::intern::intern_keyframe_stops;
use crate::length::Length;
use crate::prop::{AnimationMotion, Easing, LineHeight, Prop};
use crate::theme::{ThemeKeyframeStop, ThemeKeyframeTransform, ThemeKeyframes};

/// Resolves a list of classes against a context, starting from an inherited style.
///
/// Declarations apply in ascending variant order: base utilities, then
/// `group-hover`, `hover`, `focus`, `focus-visible`, `active`, `disabled`,
/// `data-*`, `motion-reduce`, breakpoints ordered by ascending minimum width,
/// and finally `dark`. Stacked variants compare by their highest variant first
/// and then the next one, without adding ranks, so `dark:` still beats
/// `hover:` and breakpoints do not collide with state variants. Within the same
/// variant set the later declaration and then the later class win.
///
/// `Rem` lengths are converted to logical pixels using `cx.rem_px`, font size
/// percentages refer to the inherited parent size, and letter spacing in `em`
/// scales with the element's final font size. Border, ring, and outline colors
/// without an explicit color utility resolve to the final `foreground`
/// (`currentColor`). Transition utilities imply 150 ms and
/// `cubic-bezier(0.4, 0, 0.2, 1)` unless an explicit duration or easing is
/// present; explicit `duration-*`, `delay-*`, and `ease-*` values also apply
/// to the `animate-in`/`animate-out` animation. A `leading-*` utility sets the
/// line height and wins over the line height implied by `text-*` size tokens
/// regardless of order or breakpoint variants, while the
/// `text-<size>/<line-height>` slash form sets the line height directly
/// without affecting other declarations.
///
/// # Example
///
/// ```rust
/// use rui_style::{
///     resolve, Class, Condition, Display, Length, Prop, ResolveCx, StyleDecl,
/// };
///
/// const FLEX: Class = Class::from_static(
///     "flex p-4",
///     &[
///         StyleDecl::new(Condition::Always, Prop::Display(Display::Flex)),
///         StyleDecl::new(Condition::Always, Prop::PaddingLeft(Length::rem(1.0))),
///     ],
/// );
/// let style = resolve(&[&FLEX], &ResolveCx::default(), &Default::default());
/// assert_eq!(style.display, Display::Flex);
/// assert_eq!(style.padding_left, Length::px(16.0));
/// ```
pub fn resolve(classes: &[&Class], cx: &ResolveCx<'_>, inherited: &ComputedStyle) -> ComputedStyle {
    let mut style = ComputedStyle::inherit_from(inherited);
    let inherited_font_size = style.font_size;
    let mut matching: Vec<(Vec<VariantKey>, usize, &Prop)> = Vec::new();
    let mut order = 0_usize;
    for class in classes {
        for decl in class.decls.iter() {
            if decl.condition.matches(cx) {
                matching.push((variant_keys(&decl.condition), order, &decl.prop));
                order += 1;
            }
        }
    }
    matching.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));

    let mut explicit_duration = false;
    let mut explicit_easing = false;
    let mut explicit_delay = false;
    let mut explicit_line_height: Option<LineHeight> = None;
    let mut has_border_color = false;
    let mut has_ring_color = false;
    let mut has_outline_color = false;
    for (_, _, prop) in &matching {
        match **prop {
            Prop::TransitionDuration(_) => explicit_duration = true,
            Prop::TransitionEasing(_) => explicit_easing = true,
            Prop::TransitionDelay(_) => explicit_delay = true,
            Prop::ExplicitLineHeight(v) => explicit_line_height = Some(v),
            Prop::BorderColor(_) => has_border_color = true,
            Prop::RingColor(_) => has_ring_color = true,
            Prop::OutlineColor(_) => has_outline_color = true,
            _ => {}
        }
    }

    let mut enter = ThemeKeyframeStop::new(0.0);
    let mut exit = ThemeKeyframeStop::new(1.0);
    let mut pending_letter_spacing = None;
    for (_, _, prop) in matching {
        match *prop {
            Prop::LetterSpacing(value) => {
                pending_letter_spacing = Some(PendingLetterSpacing::Px(value));
            }
            Prop::LetterSpacingEm(value) => {
                pending_letter_spacing = Some(PendingLetterSpacing::Em(value));
            }
            Prop::EnterMotion(motion) => apply_motion(&mut enter, motion, cx),
            Prop::ExitMotion(motion) => apply_motion(&mut exit, motion, cx),
            _ => apply_prop(
                &mut style,
                prop,
                cx,
                inherited_font_size,
                explicit_duration,
                explicit_easing,
                explicit_line_height,
            ),
        }
    }
    if let Some(pending) = pending_letter_spacing {
        style.letter_spacing = match pending {
            PendingLetterSpacing::Px(value) => value,
            PendingLetterSpacing::Em(value) => value * style.font_size,
        };
    }
    if style.animation_keyframes.is_none()
        && let Some(animation) = &mut style.animation
        && let Some(stop) = match animation.name {
            "enter" => Some(enter),
            "exit" => Some(exit),
            _ => None,
        }
    {
        if explicit_duration {
            animation.duration_ms = style.transition.duration_ms;
        }
        if explicit_easing {
            animation.easing = style.transition.easing;
        }
        if explicit_delay {
            animation.delay_ms = style.transition.delay_ms;
        }
        style.animation_keyframes = Some(ThemeKeyframes::new(intern_keyframe_stops(&[stop])));
    }
    if !has_border_color {
        style.border_color = style.foreground;
    }
    if !has_ring_color {
        style.ring_color = style.foreground;
    }
    if !has_outline_color {
        style.outline_color = style.foreground;
    }
    style
}

/// Writes one `animate-in`/`animate-out` value into its keyframe.
fn apply_motion(stop: &mut ThemeKeyframeStop, motion: AnimationMotion, cx: &ResolveCx<'_>) {
    if let AnimationMotion::Opacity(opacity) = motion {
        stop.opacity = Some(opacity);
        return;
    }
    let transform = stop
        .transform
        .get_or_insert(ThemeKeyframeTransform::IDENTITY);
    match motion {
        AnimationMotion::Opacity(_) => {}
        AnimationMotion::Scale(scale) => {
            transform.scale_x = scale;
            transform.scale_y = scale;
        }
        AnimationMotion::TranslateX(x) => transform.translate_x = resolved_length(x, cx),
        AnimationMotion::TranslateY(y) => transform.translate_y = resolved_length(y, cx),
    }
}

#[derive(Clone, Copy)]
enum PendingLetterSpacing {
    Px(f32),
    Em(f32),
}

/// Sort key for one variant of a condition. Higher categories sort later; breakpoint
/// widths compare ascending inside the breakpoint category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct VariantKey {
    category: u8,
    width: i64,
    data_key: &'static str,
    data_value: &'static str,
}

impl VariantKey {
    const fn plain(category: u8) -> Self {
        Self {
            category,
            width: 0,
            data_key: "",
            data_value: "",
        }
    }
}

fn variant_keys(condition: &Condition) -> Vec<VariantKey> {
    let mut keys = Vec::new();
    collect_variant_keys(condition, &mut keys);
    // The highest variant is compared first, matching Tailwind's variant ordering.
    keys.sort_by(|a, b| b.cmp(a));
    keys
}

fn collect_variant_keys(condition: &Condition, keys: &mut Vec<VariantKey>) {
    match condition {
        Condition::Always => {}
        Condition::GroupHover => keys.push(VariantKey::plain(1)),
        Condition::Hover => keys.push(VariantKey::plain(2)),
        Condition::Focus => keys.push(VariantKey::plain(3)),
        Condition::FocusVisible => keys.push(VariantKey::plain(4)),
        Condition::Active => keys.push(VariantKey::plain(5)),
        Condition::Disabled => keys.push(VariantKey::plain(6)),
        Condition::Data { key, value } => keys.push(VariantKey {
            category: 7,
            width: 0,
            data_key: key,
            data_value: value,
        }),
        Condition::MotionReduce => keys.push(VariantKey::plain(8)),
        Condition::MinWidth(min_width) => {
            let width = if min_width.is_finite() {
                (min_width.max(0.0) * 1000.0).round() as i64
            } else {
                0
            };
            keys.push(VariantKey {
                category: 9,
                width,
                data_key: "",
                data_value: "",
            });
        }
        Condition::Dark => keys.push(VariantKey::plain(10)),
        Condition::Exiting => keys.push(VariantKey::plain(11)),
        Condition::All(conditions) => {
            for condition in *conditions {
                collect_variant_keys(condition, keys);
            }
        }
    }
}

fn resolved_px(length: Length, cx: &ResolveCx<'_>) -> f32 {
    match length {
        Length::Px(v) => v,
        Length::Rem(v) => v * cx.rem_px,
        Length::Percent(v) => v,
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => 0.0,
    }
}

fn resolved_length(length: Length, cx: &ResolveCx<'_>) -> Length {
    length.resolve_rem(cx.rem_px)
}

fn resolved_font_size(length: Length, cx: &ResolveCx<'_>, inherited_size: f32) -> f32 {
    match length {
        Length::Px(v) => v,
        Length::Rem(v) => v * cx.rem_px,
        Length::Percent(v) => inherited_size * v / 100.0,
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => {
            inherited_size
        }
    }
}

fn resolved_line_height(line_height: LineHeight, cx: &ResolveCx<'_>) -> LineHeight {
    match line_height {
        LineHeight::Rem(rem) => LineHeight::Px(rem * cx.rem_px),
        other => other,
    }
}

fn resolved_color(color: ThemeColor, cx: &ResolveCx<'_>) -> crate::color::Rgba {
    color.resolve(cx.dark)
}

fn apply_prop(
    style: &mut ComputedStyle,
    prop: &Prop,
    cx: &ResolveCx<'_>,
    inherited_font_size: f32,
    explicit_duration: bool,
    explicit_easing: bool,
    explicit_line_height: Option<LineHeight>,
) {
    match prop {
        Prop::Display(v) => style.display = *v,
        Prop::Position(v) => style.position = *v,
        Prop::InsetTop(v) => style.inset_top = resolved_length(*v, cx),
        Prop::InsetRight(v) => style.inset_right = resolved_length(*v, cx),
        Prop::InsetBottom(v) => style.inset_bottom = resolved_length(*v, cx),
        Prop::InsetLeft(v) => style.inset_left = resolved_length(*v, cx),
        Prop::ZIndex(v) => style.z_index = *v,
        Prop::FlexDirection(v) => style.flex_direction = *v,
        Prop::FlexWrap(v) => style.flex_wrap = *v,
        Prop::FlexGrow(v) => style.flex_grow = *v,
        Prop::FlexShrink(v) => style.flex_shrink = *v,
        Prop::FlexBasis(v) => style.flex_basis = resolved_length(*v, cx),
        Prop::AlignItems(v) => style.align_items = *v,
        Prop::AlignSelf(v) => style.align_self = *v,
        Prop::JustifyContent(v) => style.justify_content = *v,
        Prop::AlignContent(v) => style.align_content = *v,
        Prop::JustifyItems(v) => style.justify_items = *v,
        Prop::JustifySelf(v) => style.justify_self = *v,
        Prop::Order(v) => style.order = *v,
        Prop::RowGap(v) => style.row_gap = resolved_length(*v, cx),
        Prop::ColumnGap(v) => style.column_gap = resolved_length(*v, cx),
        Prop::SpaceX(v) => style.space_x = resolved_length(*v, cx),
        Prop::SpaceY(v) => style.space_y = resolved_length(*v, cx),
        Prop::GridColumns(v) => style.grid_columns = *v,
        Prop::GridRows(v) => style.grid_rows = *v,
        Prop::GridColumnSpan(v) => style.grid_column_span = *v,
        Prop::GridRowSpan(v) => style.grid_row_span = *v,
        Prop::GridColumnStart(v) => style.grid_column_start = Some(*v),
        Prop::GridColumnEnd(v) => style.grid_column_end = Some(*v),
        Prop::GridRowStart(v) => style.grid_row_start = Some(*v),
        Prop::GridRowEnd(v) => style.grid_row_end = Some(*v),
        Prop::ClearGridColumnStart => style.grid_column_start = None,
        Prop::ClearGridColumnEnd => style.grid_column_end = None,
        Prop::ClearGridRowStart => style.grid_row_start = None,
        Prop::ClearGridRowEnd => style.grid_row_end = None,
        Prop::GridAutoFlow(v) => style.grid_auto_flow = *v,
        Prop::OverflowX(v) => style.overflow_x = *v,
        Prop::OverflowY(v) => style.overflow_y = *v,
        Prop::OverscrollX(v) => style.overscroll_x = *v,
        Prop::OverscrollY(v) => style.overscroll_y = *v,
        Prop::Width(v) => style.width = resolved_length(*v, cx),
        Prop::Height(v) => style.height = resolved_length(*v, cx),
        Prop::MinWidth(v) => style.min_width = resolved_length(*v, cx),
        Prop::MinHeight(v) => style.min_height = resolved_length(*v, cx),
        Prop::MaxWidth(v) => style.max_width = resolved_length(*v, cx),
        Prop::MaxHeight(v) => style.max_height = resolved_length(*v, cx),
        Prop::AspectRatio(v) => style.aspect_ratio = Some(*v),
        Prop::ClearAspectRatio => style.aspect_ratio = None,
        Prop::PaddingTop(v) => style.padding_top = resolved_length(*v, cx),
        Prop::PaddingRight(v) => style.padding_right = resolved_length(*v, cx),
        Prop::PaddingBottom(v) => style.padding_bottom = resolved_length(*v, cx),
        Prop::PaddingLeft(v) => style.padding_left = resolved_length(*v, cx),
        Prop::MarginTop(v) => style.margin_top = resolved_length(*v, cx),
        Prop::MarginRight(v) => style.margin_right = resolved_length(*v, cx),
        Prop::MarginBottom(v) => style.margin_bottom = resolved_length(*v, cx),
        Prop::MarginLeft(v) => style.margin_left = resolved_length(*v, cx),
        Prop::ObjectFit(v) => style.object_fit = *v,
        Prop::FontFamily(v) => style.font_family = v,
        Prop::FontSize(v) => style.font_size = resolved_font_size(*v, cx, inherited_font_size),
        Prop::FontWeight(v) => style.font_weight = *v,
        Prop::FontStyle(v) => style.font_style = *v,
        Prop::LineHeight(v) | Prop::ExplicitLineHeight(v) => {
            style.line_height = resolved_line_height(*v, cx);
        }
        Prop::ImpliedLineHeight(v) => {
            style.line_height = resolved_line_height(explicit_line_height.unwrap_or(*v), cx);
        }
        Prop::LetterSpacing(v) => style.letter_spacing = *v,
        Prop::LetterSpacingEm(v) => style.letter_spacing = *v * style.font_size,
        Prop::TextAlign(v) => style.text_align = *v,
        Prop::TextDecoration(v) => style.text_decoration = *v,
        Prop::WhiteSpace(v) => style.white_space = *v,
        Prop::TextOverflow(v) => style.text_overflow = *v,
        Prop::LineClamp(v) => style.line_clamp = Some(*v),
        Prop::ClearLineClamp => style.line_clamp = None,
        Prop::BackgroundColor(v) => style.background_color = resolved_color(*v, cx),
        Prop::GradientDirection(v) => style.gradient_direction = *v,
        Prop::GradientFrom(v) => style.gradient_from = Some(resolved_color(*v, cx)),
        Prop::GradientFromPosition(v) => style.gradient_from_position = *v,
        Prop::GradientVia(v) => style.gradient_via = Some(resolved_color(*v, cx)),
        Prop::GradientViaPosition(v) => style.gradient_via_position = Some(*v),
        Prop::GradientTo(v) => style.gradient_to = Some(resolved_color(*v, cx)),
        Prop::GradientToPosition(v) => style.gradient_to_position = *v,
        Prop::ClearGradient => {
            style.gradient_from = None;
            style.gradient_from_position = 0.0;
            style.gradient_via = None;
            style.gradient_via_position = None;
            style.gradient_to = None;
            style.gradient_to_position = 100.0;
        }
        Prop::BorderTopWidth(v) => style.border_top_width = resolved_px(*v, cx),
        Prop::BorderRightWidth(v) => style.border_right_width = resolved_px(*v, cx),
        Prop::BorderBottomWidth(v) => style.border_bottom_width = resolved_px(*v, cx),
        Prop::BorderLeftWidth(v) => style.border_left_width = resolved_px(*v, cx),
        Prop::BorderColor(v) => style.border_color = resolved_color(*v, cx),
        Prop::BorderTopLeftRadius(v) => style.border_top_left_radius = resolved_length(*v, cx),
        Prop::BorderTopRightRadius(v) => style.border_top_right_radius = resolved_length(*v, cx),
        Prop::BorderBottomRightRadius(v) => {
            style.border_bottom_right_radius = resolved_length(*v, cx);
        }
        Prop::BorderBottomLeftRadius(v) => {
            style.border_bottom_left_radius = resolved_length(*v, cx);
        }
        Prop::OutlineWidth(v) => style.outline_width = resolved_px(*v, cx),
        Prop::OutlineColor(v) => style.outline_color = resolved_color(*v, cx),
        Prop::OutlineOffset(v) => style.outline_offset = resolved_px(*v, cx),
        Prop::RingWidth(v) => style.ring_width = resolved_px(*v, cx),
        Prop::RingColor(v) => style.ring_color = resolved_color(*v, cx),
        Prop::RingOffset(v) => style.ring_offset = resolved_px(*v, cx),
        Prop::Shadow(v) => {
            style.shadows = v
                .iter()
                .map(|shadow| ResolvedShadow::resolve(shadow, cx.dark))
                .collect();
        }
        Prop::Opacity(v) => style.opacity = *v,
        Prop::Blur(v) => style.blur = resolved_px(*v, cx),
        Prop::BackdropBlur(v) => style.backdrop_blur = resolved_px(*v, cx),
        Prop::TranslateX(v) => style.transform.translate_x = resolved_length(*v, cx),
        Prop::TranslateY(v) => style.transform.translate_y = resolved_length(*v, cx),
        Prop::ScaleX(v) => style.transform.scale_x = *v,
        Prop::ScaleY(v) => style.transform.scale_y = *v,
        Prop::Rotate(v) => style.transform.rotate_deg = *v,
        Prop::TransitionProperties(v) => {
            style.transition.properties = *v;
            if !v.is_empty() {
                if !explicit_duration {
                    style.transition.duration_ms = 150.0;
                }
                if !explicit_easing {
                    style.transition.easing = Easing::CubicBezier([0.4, 0.0, 0.2, 1.0]);
                }
            }
        }
        Prop::TransitionDuration(v) => style.transition.duration_ms = *v,
        Prop::TransitionDelay(v) => style.transition.delay_ms = *v,
        Prop::TransitionEasing(v) => style.transition.easing = *v,
        Prop::Animation(v) => {
            style.animation = Some(*v);
            style.animation_keyframes = None;
        }
        Prop::AnimationWithKeyframes(v, keyframes) => {
            style.animation = Some(*v);
            style.animation_keyframes = Some(*keyframes);
        }
        // Collected in `resolve`, because they only matter together with the
        // final animation.
        Prop::EnterMotion(_) | Prop::ExitMotion(_) => {}
        Prop::ClearAnimation => {
            style.animation = None;
            style.animation_keyframes = None;
        }
        Prop::Cursor(v) => style.cursor = *v,
        Prop::PointerEvents(v) => style.pointer_events = *v,
        Prop::UserSelect(v) => {
            style.user_select = *v;
            style.has_own_user_select = true;
        }
        Prop::Foreground(v) => {
            style.foreground = resolved_color(*v, cx);
            style.has_own_foreground = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class::StyleDecl;
    use crate::condition::States;
    use crate::prop::Display;

    const BASE_BLOCK: Class = Class::from_static(
        "block",
        &[StyleDecl::new(
            Condition::Always,
            Prop::Display(Display::Block),
        )],
    );
    const BASE_GRID: Class = Class::from_static(
        "grid",
        &[StyleDecl::new(
            Condition::Always,
            Prop::Display(Display::Grid),
        )],
    );
    const HOVER_FLEX: Class = Class::from_static(
        "hover:flex",
        &[StyleDecl::new(
            Condition::Hover,
            Prop::Display(Display::Flex),
        )],
    );
    const MD_INLINE: Class = Class::from_static(
        "md:inline",
        &[StyleDecl::new(
            Condition::MinWidth(768.0),
            Prop::Display(Display::Inline),
        )],
    );
    const LG_FLEX: Class = Class::from_static(
        "lg:flex",
        &[StyleDecl::new(
            Condition::MinWidth(1024.0),
            Prop::Display(Display::Flex),
        )],
    );

    fn hovered() -> ResolveCx<'static> {
        ResolveCx {
            states: States {
                hover: true,
                ..States::default()
            },
            ..ResolveCx::default()
        }
    }

    #[test]
    fn variant_rank_beats_source_order_and_same_rank_later_wins() {
        let inherited = ComputedStyle::default();
        let cx = hovered();
        assert_eq!(
            resolve(&[&HOVER_FLEX, &BASE_BLOCK], &cx, &inherited).display,
            Display::Flex
        );
        assert_eq!(
            resolve(&[&BASE_BLOCK, &HOVER_FLEX], &cx, &inherited).display,
            Display::Flex
        );
        assert_eq!(
            resolve(
                &[&BASE_BLOCK, &BASE_GRID],
                &ResolveCx::default(),
                &inherited
            )
            .display,
            Display::Grid
        );
        assert_eq!(
            resolve(
                &[&BASE_GRID, &BASE_BLOCK],
                &ResolveCx::default(),
                &inherited
            )
            .display,
            Display::Block
        );
    }

    #[test]
    fn breakpoints_rank_ascending() {
        let inherited = ComputedStyle::default();
        let cx = ResolveCx {
            window_width: 1200.0,
            ..ResolveCx::default()
        };
        assert_eq!(
            resolve(&[&MD_INLINE, &LG_FLEX], &cx, &inherited).display,
            Display::Flex
        );
        assert_eq!(
            resolve(&[&LG_FLEX, &MD_INLINE], &cx, &inherited).display,
            Display::Flex
        );
        let md = ResolveCx {
            window_width: 800.0,
            ..ResolveCx::default()
        };
        assert_eq!(
            resolve(&[&MD_INLINE, &LG_FLEX], &md, &inherited).display,
            Display::Inline
        );
    }
}
