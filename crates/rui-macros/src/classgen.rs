//! Compile-time class parsing and static `Class` code generation.

use std::fmt;

use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::quote;
use rui_style::{
    AlignContent, AlignItems, AlignSelf, Animation, AnimationMotion, Class, Condition, CursorStyle,
    Display, Easing, FlexDirection, FlexWrap, FontStyle, GradientDirection, GridAutoFlow,
    GridTemplate, GridTrack, GridTrackSize, JustifyContent, JustifyItems, JustifySelf, Length,
    LineHeight, ObjectFit, Overflow, Overscroll, PointerEvents, Position, ResolvedShadow,
    StyleDecl, TextAlign, TextDecoration, TextOverflow, ThemeKeyframeStop, ThemeKeyframeTransform,
    ThemeKeyframes, TransitionProperties, UserSelect, WhiteSpace,
};

use crate::theme::theme_or_error;

fn simple_enum(ty: &str, variant: &str) -> TokenStream {
    let enum_ident = Ident::new(ty, Span::call_site());
    let variant_ident = Ident::new(variant, Span::call_site());
    quote!(::rui::__rt::style::#enum_ident::#variant_ident)
}

fn simple<T: fmt::Debug>(ty: &str, value: &T) -> TokenStream {
    simple_enum(ty, &format!("{value:?}"))
}

fn f32_lit(value: f32) -> TokenStream {
    if value.is_nan() {
        return quote!(f32::NAN);
    }
    if value.is_infinite() {
        return if value.is_sign_positive() {
            quote!(f32::INFINITY)
        } else {
            quote!(f32::NEG_INFINITY)
        };
    }
    let lit = Literal::f32_suffixed(value);
    quote!(#lit)
}

fn str_lit(value: &str) -> TokenStream {
    let lit = Literal::string(value);
    quote!(#lit)
}

fn rgba_tokens(color: &rui_style::Rgba) -> TokenStream {
    let r = f32_lit(color.r);
    let g = f32_lit(color.g);
    let b = f32_lit(color.b);
    let a = f32_lit(color.a);
    quote!(::rui::__rt::style::Rgba::new(#r, #g, #b, #a))
}

fn theme_color_tokens(color: &rui_style::ThemeColor) -> TokenStream {
    let light = rgba_tokens(&color.light);
    let dark = rgba_tokens(&color.dark);
    quote!(::rui::__rt::style::ThemeColor::new(#light, #dark))
}

fn length_tokens(length: &Length) -> TokenStream {
    match length {
        Length::Px(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Length::Px(#v))
        }
        Length::Rem(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Length::Rem(#v))
        }
        Length::Percent(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Length::Percent(#v))
        }
        Length::Auto => quote!(::rui::__rt::style::Length::Auto),
        Length::MinContent => quote!(::rui::__rt::style::Length::MinContent),
        Length::MaxContent => quote!(::rui::__rt::style::Length::MaxContent),
        Length::FitContent => quote!(::rui::__rt::style::Length::FitContent),
    }
}

fn grid_track_size_tokens(size: &GridTrackSize) -> TokenStream {
    match size {
        GridTrackSize::Length(length) => {
            let length = length_tokens(length);
            quote!(::rui::__rt::style::GridTrackSize::Length(#length))
        }
        GridTrackSize::Fr(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::GridTrackSize::Fr(#v))
        }
        GridTrackSize::Auto => quote!(::rui::__rt::style::GridTrackSize::Auto),
        GridTrackSize::MinContent => quote!(::rui::__rt::style::GridTrackSize::MinContent),
        GridTrackSize::MaxContent => quote!(::rui::__rt::style::GridTrackSize::MaxContent),
    }
}

fn grid_track_tokens(track: &GridTrack) -> TokenStream {
    match track {
        GridTrack::Size(size) => {
            let size = grid_track_size_tokens(size);
            quote!(::rui::__rt::style::GridTrack::Size(#size))
        }
        GridTrack::MinMax { min, max } => {
            let min = grid_track_size_tokens(min);
            let max = grid_track_size_tokens(max);
            quote!(::rui::__rt::style::GridTrack::MinMax { min: #min, max: #max })
        }
    }
}

fn grid_template_tokens(template: &GridTemplate) -> TokenStream {
    match template {
        GridTemplate::None => quote!(::rui::__rt::style::GridTemplate::None),
        GridTemplate::EqualColumns(count) => {
            quote!(::rui::__rt::style::GridTemplate::EqualColumns(#count))
        }
        GridTemplate::Tracks(tracks) => {
            let tracks = tracks.iter().map(grid_track_tokens);
            quote!(::rui::__rt::style::GridTemplate::Tracks(&[#(#tracks),*]))
        }
    }
}

fn line_height_tokens(line_height: &LineHeight) -> TokenStream {
    match line_height {
        LineHeight::Normal => quote!(::rui::__rt::style::LineHeight::Normal),
        LineHeight::Multiplier(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::LineHeight::Multiplier(#v))
        }
        LineHeight::Px(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::LineHeight::Px(#v))
        }
        LineHeight::Rem(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::LineHeight::Rem(#v))
        }
    }
}

fn easing_tokens(easing: &Easing) -> TokenStream {
    match easing {
        Easing::Linear => simple_enum("Easing", "Linear"),
        Easing::Ease => simple_enum("Easing", "Ease"),
        Easing::EaseIn => simple_enum("Easing", "EaseIn"),
        Easing::EaseOut => simple_enum("Easing", "EaseOut"),
        Easing::EaseInOut => simple_enum("Easing", "EaseInOut"),
        Easing::CubicBezier(points) => {
            let values = points.iter().map(|v| f32_lit(*v));
            quote!(::rui::__rt::style::Easing::CubicBezier([#(#values),*]))
        }
        Easing::Spring(spring) => {
            let stiffness = f32_lit(spring.stiffness);
            let damping = f32_lit(spring.damping);
            let mass = f32_lit(spring.mass);
            quote!(::rui::__rt::style::Easing::Spring(::rui::__rt::style::Spring::new(#stiffness, #damping, #mass)))
        }
    }
}

fn shadow_tokens(shadow: &rui_style::Shadow) -> TokenStream {
    let x = f32_lit(shadow.offset_x);
    let y = f32_lit(shadow.offset_y);
    let blur = f32_lit(shadow.blur);
    let spread = f32_lit(shadow.spread);
    let color = theme_color_tokens(&shadow.color);
    if shadow.inset {
        quote!(::rui::__rt::style::Shadow::inset(#x, #y, #blur, #spread, #color))
    } else {
        quote!(::rui::__rt::style::Shadow::new(#x, #y, #blur, #spread, #color))
    }
}

fn transition_properties_tokens(properties: &TransitionProperties) -> TokenStream {
    let mut tokens = quote!(::rui::__rt::style::TransitionProperties::NONE);
    for (flag, flag_tokens) in [
        (
            TransitionProperties::COLOR,
            quote!(::rui::__rt::style::TransitionProperties::COLOR),
        ),
        (
            TransitionProperties::OPACITY,
            quote!(::rui::__rt::style::TransitionProperties::OPACITY),
        ),
        (
            TransitionProperties::TRANSFORM,
            quote!(::rui::__rt::style::TransitionProperties::TRANSFORM),
        ),
        (
            TransitionProperties::SHADOW,
            quote!(::rui::__rt::style::TransitionProperties::SHADOW),
        ),
        (
            TransitionProperties::LAYOUT,
            quote!(::rui::__rt::style::TransitionProperties::LAYOUT),
        ),
    ] {
        if properties.contains(flag) {
            tokens = quote!(#tokens.union(#flag_tokens));
        }
    }
    tokens
}

fn animation_tokens(animation: &Animation) -> TokenStream {
    let name = str_lit(animation.name);
    let duration = f32_lit(animation.duration_ms);
    let delay = f32_lit(animation.delay_ms);
    let easing = easing_tokens(&animation.easing);
    let iterations = f32_lit(animation.iterations);
    quote!(::rui::__rt::style::Animation {
        name: #name,
        duration_ms: #duration,
        delay_ms: #delay,
        easing: #easing,
        iterations: #iterations,
    })
}

fn motion_tokens(motion: &AnimationMotion) -> TokenStream {
    let (name, value) = match motion {
        AnimationMotion::Opacity(v) => ("Opacity", f32_lit(*v)),
        AnimationMotion::Scale(v) => ("Scale", f32_lit(*v)),
        AnimationMotion::TranslateX(v) => ("TranslateX", length_tokens(v)),
        AnimationMotion::TranslateY(v) => ("TranslateY", length_tokens(v)),
    };
    let name = quote::format_ident!("{name}");
    quote!(::rui::__rt::style::AnimationMotion::#name(#value))
}

fn resolved_shadow_tokens(shadow: &ResolvedShadow) -> TokenStream {
    let offset_x = f32_lit(shadow.offset_x);
    let offset_y = f32_lit(shadow.offset_y);
    let blur = f32_lit(shadow.blur);
    let spread = f32_lit(shadow.spread);
    let color = rgba_tokens(&shadow.color);
    let inset = shadow.inset;
    quote!(::rui::__rt::style::ResolvedShadow {
        offset_x: #offset_x,
        offset_y: #offset_y,
        blur: #blur,
        spread: #spread,
        color: #color,
        inset: #inset,
    })
}

fn keyframe_transform_tokens(transform: &ThemeKeyframeTransform) -> TokenStream {
    let translate_x = length_tokens(&transform.translate_x);
    let translate_y = length_tokens(&transform.translate_y);
    let scale_x = f32_lit(transform.scale_x);
    let scale_y = f32_lit(transform.scale_y);
    let rotate_deg = f32_lit(transform.rotate_deg);
    quote!(::rui::__rt::style::ThemeKeyframeTransform {
        translate_x: #translate_x,
        translate_y: #translate_y,
        scale_x: #scale_x,
        scale_y: #scale_y,
        rotate_deg: #rotate_deg,
    })
}

fn keyframe_stop_tokens(stop: &ThemeKeyframeStop) -> TokenStream {
    let offset = f32_lit(stop.offset);
    let opacity = match stop.opacity {
        Some(value) => {
            let value = f32_lit(value);
            quote!(Some(#value))
        }
        None => quote!(None),
    };
    let transform = match stop.transform {
        Some(transform) => {
            let transform = keyframe_transform_tokens(&transform);
            quote!(Some(#transform))
        }
        None => quote!(None),
    };
    let color = |value: Option<rui_style::Rgba>| match value {
        Some(color) => {
            let color = rgba_tokens(&color);
            quote!(Some(#color))
        }
        None => quote!(None),
    };
    let background = color(stop.background);
    let foreground = color(stop.foreground);
    let border_color = color(stop.border_color);
    let outline_color = color(stop.outline_color);
    let ring_color = color(stop.ring_color);
    let shadow = match stop.shadow {
        Some(shadows) => {
            let items = shadows.iter().map(resolved_shadow_tokens);
            quote!(Some(&[#(#items),*]))
        }
        None => quote!(None),
    };
    let easing = match stop.easing {
        Some(easing) => {
            let easing = easing_tokens(&easing);
            quote!(Some(#easing))
        }
        None => quote!(None),
    };
    quote!(::rui::__rt::style::ThemeKeyframeStop {
        offset: #offset,
        opacity: #opacity,
        transform: #transform,
        background: #background,
        foreground: #foreground,
        border_color: #border_color,
        outline_color: #outline_color,
        ring_color: #ring_color,
        shadow: #shadow,
        easing: #easing,
    })
}

fn keyframes_tokens(keyframes: &ThemeKeyframes) -> TokenStream {
    let stops = keyframes.stops.iter().map(keyframe_stop_tokens);
    quote!(::rui::__rt::style::ThemeKeyframes { stops: &[#(#stops),*] })
}

fn prop_tokens(prop: &rui_style::Prop) -> TokenStream {
    use rui_style::Prop;
    match prop {
        Prop::Display(v) => {
            let v = simple::<Display>("Display", v);
            quote!(::rui::__rt::style::Prop::Display(#v))
        }
        Prop::Position(v) => {
            let v = simple::<Position>("Position", v);
            quote!(::rui::__rt::style::Prop::Position(#v))
        }
        Prop::InsetTop(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::InsetTop(#v))
        }
        Prop::InsetRight(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::InsetRight(#v))
        }
        Prop::InsetBottom(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::InsetBottom(#v))
        }
        Prop::InsetLeft(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::InsetLeft(#v))
        }
        Prop::ZIndex(v) => quote!(::rui::__rt::style::Prop::ZIndex(#v)),
        Prop::FlexDirection(v) => {
            let v = simple::<FlexDirection>("FlexDirection", v);
            quote!(::rui::__rt::style::Prop::FlexDirection(#v))
        }
        Prop::FlexWrap(v) => {
            let v = simple::<FlexWrap>("FlexWrap", v);
            quote!(::rui::__rt::style::Prop::FlexWrap(#v))
        }
        Prop::FlexGrow(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::FlexGrow(#v))
        }
        Prop::FlexShrink(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::FlexShrink(#v))
        }
        Prop::FlexBasis(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::FlexBasis(#v))
        }
        Prop::AlignItems(v) => {
            let v = simple::<AlignItems>("AlignItems", v);
            quote!(::rui::__rt::style::Prop::AlignItems(#v))
        }
        Prop::AlignSelf(v) => {
            let v = simple::<AlignSelf>("AlignSelf", v);
            quote!(::rui::__rt::style::Prop::AlignSelf(#v))
        }
        Prop::JustifyContent(v) => {
            let v = simple::<JustifyContent>("JustifyContent", v);
            quote!(::rui::__rt::style::Prop::JustifyContent(#v))
        }
        Prop::AlignContent(v) => {
            let v = simple::<AlignContent>("AlignContent", v);
            quote!(::rui::__rt::style::Prop::AlignContent(#v))
        }
        Prop::JustifyItems(v) => {
            let v = simple::<JustifyItems>("JustifyItems", v);
            quote!(::rui::__rt::style::Prop::JustifyItems(#v))
        }
        Prop::JustifySelf(v) => {
            let v = simple::<JustifySelf>("JustifySelf", v);
            quote!(::rui::__rt::style::Prop::JustifySelf(#v))
        }
        Prop::Order(v) => quote!(::rui::__rt::style::Prop::Order(#v)),
        Prop::RowGap(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::RowGap(#v))
        }
        Prop::ColumnGap(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::ColumnGap(#v))
        }
        Prop::SpaceX(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::SpaceX(#v))
        }
        Prop::SpaceY(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::SpaceY(#v))
        }
        Prop::GridColumns(v) => {
            let v = grid_template_tokens(v);
            quote!(::rui::__rt::style::Prop::GridColumns(#v))
        }
        Prop::GridRows(v) => {
            let v = grid_template_tokens(v);
            quote!(::rui::__rt::style::Prop::GridRows(#v))
        }
        Prop::GridColumnSpan(v) => quote!(::rui::__rt::style::Prop::GridColumnSpan(#v)),
        Prop::GridRowSpan(v) => quote!(::rui::__rt::style::Prop::GridRowSpan(#v)),
        Prop::GridColumnStart(v) => quote!(::rui::__rt::style::Prop::GridColumnStart(#v)),
        Prop::ClearGridColumnStart => quote!(::rui::__rt::style::Prop::ClearGridColumnStart),
        Prop::GridColumnEnd(v) => quote!(::rui::__rt::style::Prop::GridColumnEnd(#v)),
        Prop::ClearGridColumnEnd => quote!(::rui::__rt::style::Prop::ClearGridColumnEnd),
        Prop::GridRowStart(v) => quote!(::rui::__rt::style::Prop::GridRowStart(#v)),
        Prop::ClearGridRowStart => quote!(::rui::__rt::style::Prop::ClearGridRowStart),
        Prop::GridRowEnd(v) => quote!(::rui::__rt::style::Prop::GridRowEnd(#v)),
        Prop::ClearGridRowEnd => quote!(::rui::__rt::style::Prop::ClearGridRowEnd),
        Prop::GridAutoFlow(v) => {
            let v = simple::<GridAutoFlow>("GridAutoFlow", v);
            quote!(::rui::__rt::style::Prop::GridAutoFlow(#v))
        }
        Prop::OverflowX(v) => {
            let v = simple::<Overflow>("Overflow", v);
            quote!(::rui::__rt::style::Prop::OverflowX(#v))
        }
        Prop::OverflowY(v) => {
            let v = simple::<Overflow>("Overflow", v);
            quote!(::rui::__rt::style::Prop::OverflowY(#v))
        }
        Prop::OverscrollX(v) => {
            let v = simple::<Overscroll>("Overscroll", v);
            quote!(::rui::__rt::style::Prop::OverscrollX(#v))
        }
        Prop::OverscrollY(v) => {
            let v = simple::<Overscroll>("Overscroll", v);
            quote!(::rui::__rt::style::Prop::OverscrollY(#v))
        }
        Prop::Width(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::Width(#v))
        }
        Prop::Height(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::Height(#v))
        }
        Prop::MinWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MinWidth(#v))
        }
        Prop::MinHeight(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MinHeight(#v))
        }
        Prop::MaxWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MaxWidth(#v))
        }
        Prop::MaxHeight(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MaxHeight(#v))
        }
        Prop::AspectRatio(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::AspectRatio(#v))
        }
        Prop::ClearAspectRatio => quote!(::rui::__rt::style::Prop::ClearAspectRatio),
        Prop::PaddingTop(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::PaddingTop(#v))
        }
        Prop::PaddingRight(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::PaddingRight(#v))
        }
        Prop::PaddingBottom(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::PaddingBottom(#v))
        }
        Prop::PaddingLeft(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::PaddingLeft(#v))
        }
        Prop::MarginTop(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MarginTop(#v))
        }
        Prop::MarginRight(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MarginRight(#v))
        }
        Prop::MarginBottom(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MarginBottom(#v))
        }
        Prop::MarginLeft(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::MarginLeft(#v))
        }
        Prop::ObjectFit(v) => {
            let v = simple::<ObjectFit>("ObjectFit", v);
            quote!(::rui::__rt::style::Prop::ObjectFit(#v))
        }
        Prop::FontFamily(v) => {
            let v = str_lit(v);
            quote!(::rui::__rt::style::Prop::FontFamily(#v))
        }
        Prop::FontSize(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::FontSize(#v))
        }
        Prop::FontWeight(v) => quote!(::rui::__rt::style::Prop::FontWeight(#v)),
        Prop::FontStyle(v) => {
            let v = simple::<FontStyle>("FontStyle", v);
            quote!(::rui::__rt::style::Prop::FontStyle(#v))
        }
        Prop::LineHeight(v) => {
            let v = line_height_tokens(v);
            quote!(::rui::__rt::style::Prop::LineHeight(#v))
        }
        Prop::ExplicitLineHeight(v) => {
            let v = line_height_tokens(v);
            quote!(::rui::__rt::style::Prop::ExplicitLineHeight(#v))
        }
        Prop::ImpliedLineHeight(v) => {
            let v = line_height_tokens(v);
            quote!(::rui::__rt::style::Prop::ImpliedLineHeight(#v))
        }
        Prop::LetterSpacing(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::LetterSpacing(#v))
        }
        Prop::LetterSpacingEm(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::LetterSpacingEm(#v))
        }
        Prop::TextAlign(v) => {
            let v = simple::<TextAlign>("TextAlign", v);
            quote!(::rui::__rt::style::Prop::TextAlign(#v))
        }
        Prop::TextDecoration(v) => {
            let v = simple::<TextDecoration>("TextDecoration", v);
            quote!(::rui::__rt::style::Prop::TextDecoration(#v))
        }
        Prop::WhiteSpace(v) => {
            let v = simple::<WhiteSpace>("WhiteSpace", v);
            quote!(::rui::__rt::style::Prop::WhiteSpace(#v))
        }
        Prop::TextOverflow(v) => {
            let v = simple::<TextOverflow>("TextOverflow", v);
            quote!(::rui::__rt::style::Prop::TextOverflow(#v))
        }
        Prop::LineClamp(v) => quote!(::rui::__rt::style::Prop::LineClamp(#v)),
        Prop::ClearLineClamp => quote!(::rui::__rt::style::Prop::ClearLineClamp),
        Prop::BackgroundColor(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::BackgroundColor(#v))
        }
        Prop::GradientDirection(v) => {
            let v = simple::<GradientDirection>("GradientDirection", v);
            quote!(::rui::__rt::style::Prop::GradientDirection(#v))
        }
        Prop::GradientFrom(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::GradientFrom(#v))
        }
        Prop::GradientFromPosition(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::GradientFromPosition(#v))
        }
        Prop::GradientVia(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::GradientVia(#v))
        }
        Prop::GradientViaPosition(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::GradientViaPosition(#v))
        }
        Prop::GradientTo(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::GradientTo(#v))
        }
        Prop::GradientToPosition(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::GradientToPosition(#v))
        }
        Prop::ClearGradient => quote!(::rui::__rt::style::Prop::ClearGradient),
        Prop::BorderTopWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderTopWidth(#v))
        }
        Prop::BorderRightWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderRightWidth(#v))
        }
        Prop::BorderBottomWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderBottomWidth(#v))
        }
        Prop::BorderLeftWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderLeftWidth(#v))
        }
        Prop::BorderColor(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderColor(#v))
        }
        Prop::BorderTopLeftRadius(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderTopLeftRadius(#v))
        }
        Prop::BorderTopRightRadius(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderTopRightRadius(#v))
        }
        Prop::BorderBottomRightRadius(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderBottomRightRadius(#v))
        }
        Prop::BorderBottomLeftRadius(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BorderBottomLeftRadius(#v))
        }
        Prop::OutlineWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::OutlineWidth(#v))
        }
        Prop::OutlineColor(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::OutlineColor(#v))
        }
        Prop::OutlineOffset(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::OutlineOffset(#v))
        }
        Prop::RingWidth(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::RingWidth(#v))
        }
        Prop::RingColor(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::RingColor(#v))
        }
        Prop::RingOffset(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::RingOffset(#v))
        }
        Prop::Shadow(shadows) => {
            let shadows = shadows.iter().map(shadow_tokens);
            quote!(::rui::__rt::style::Prop::Shadow(&[#(#shadows),*]))
        }
        Prop::Opacity(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::Opacity(#v))
        }
        Prop::Blur(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::Blur(#v))
        }
        Prop::BackdropBlur(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::BackdropBlur(#v))
        }
        Prop::TranslateX(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::TranslateX(#v))
        }
        Prop::TranslateY(v) => {
            let v = length_tokens(v);
            quote!(::rui::__rt::style::Prop::TranslateY(#v))
        }
        Prop::ScaleX(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::ScaleX(#v))
        }
        Prop::ScaleY(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::ScaleY(#v))
        }
        Prop::Rotate(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::Rotate(#v))
        }
        Prop::TransitionProperties(v) => {
            let v = transition_properties_tokens(v);
            quote!(::rui::__rt::style::Prop::TransitionProperties(#v))
        }
        Prop::TransitionDuration(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::TransitionDuration(#v))
        }
        Prop::TransitionDelay(v) => {
            let v = f32_lit(*v);
            quote!(::rui::__rt::style::Prop::TransitionDelay(#v))
        }
        Prop::TransitionEasing(v) => {
            let v = easing_tokens(v);
            quote!(::rui::__rt::style::Prop::TransitionEasing(#v))
        }
        Prop::Animation(v) => {
            let v = animation_tokens(v);
            quote!(::rui::__rt::style::Prop::Animation(#v))
        }
        Prop::AnimationWithKeyframes(v, keyframes) => {
            let v = animation_tokens(v);
            let keyframes = keyframes_tokens(keyframes);
            quote!(::rui::__rt::style::Prop::AnimationWithKeyframes(#v, #keyframes))
        }
        Prop::EnterMotion(v) => {
            let v = motion_tokens(v);
            quote!(::rui::__rt::style::Prop::EnterMotion(#v))
        }
        Prop::ExitMotion(v) => {
            let v = motion_tokens(v);
            quote!(::rui::__rt::style::Prop::ExitMotion(#v))
        }
        Prop::ClearAnimation => quote!(::rui::__rt::style::Prop::ClearAnimation),
        Prop::Cursor(v) => {
            let v = simple::<CursorStyle>("CursorStyle", v);
            quote!(::rui::__rt::style::Prop::Cursor(#v))
        }
        Prop::PointerEvents(v) => {
            let v = simple::<PointerEvents>("PointerEvents", v);
            quote!(::rui::__rt::style::Prop::PointerEvents(#v))
        }
        Prop::UserSelect(v) => {
            let v = simple::<UserSelect>("UserSelect", v);
            quote!(::rui::__rt::style::Prop::UserSelect(#v))
        }
        Prop::Foreground(v) => {
            let v = theme_color_tokens(v);
            quote!(::rui::__rt::style::Prop::Foreground(#v))
        }
    }
}

fn condition_tokens(condition: &Condition) -> TokenStream {
    match condition {
        Condition::Always => simple_enum("Condition", "Always"),
        Condition::Hover => simple_enum("Condition", "Hover"),
        Condition::Focus => simple_enum("Condition", "Focus"),
        Condition::FocusVisible => simple_enum("Condition", "FocusVisible"),
        Condition::Active => simple_enum("Condition", "Active"),
        Condition::Disabled => simple_enum("Condition", "Disabled"),
        Condition::Dark => simple_enum("Condition", "Dark"),
        Condition::GroupHover => simple_enum("Condition", "GroupHover"),
        Condition::MotionReduce => simple_enum("Condition", "MotionReduce"),
        Condition::Exiting => simple_enum("Condition", "Exiting"),
        Condition::MinWidth(width) => {
            let width = f32_lit(*width);
            quote!(::rui::__rt::style::Condition::MinWidth(#width))
        }
        Condition::Data { key, value } => {
            let key = str_lit(key);
            let value = str_lit(value);
            quote!(::rui::__rt::style::Condition::data(#key, #value))
        }
        Condition::All(conditions) => {
            let conditions = conditions.iter().map(condition_tokens);
            quote!(::rui::__rt::style::Condition::All(&[#(#conditions),*]))
        }
    }
}

fn decl_tokens(decl: &StyleDecl) -> TokenStream {
    let condition = condition_tokens(&decl.condition);
    let prop = prop_tokens(&decl.prop);
    quote!(::rui::__rt::style::StyleDecl::new(#condition, #prop))
}

/// Serializes a parsed class into a static `Class` expression.
pub fn class_tokens(class: &Class) -> TokenStream {
    let source = str_lit(class.source());
    let decls = class.decls.iter().map(decl_tokens);
    let base = quote!(::rui::__rt::style::Class::from_static(#source, &[#(#decls),*]));
    let value = if class.is_group() {
        quote!(#base.with_group())
    } else {
        base
    };
    quote!({
        const __RUI_CLASS: ::rui::__rt::style::Class = #value;
        __RUI_CLASS
    })
}

/// Test helper that parses a class string and returns its static token rendering.
#[cfg(test)]
pub fn parse_and_render(source: &str, theme: &rui_style::Theme) -> Result<String, String> {
    let class = rui_style::parse_class(source, theme).map_err(|errors| {
        errors
            .into_iter()
            .map(|error| error.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    Ok(class_tokens(&class).to_string())
}

/// Parses a class string against the project theme and returns a `Class` expression.
pub fn checked_class_source(source: &str, span: Span) -> Result<TokenStream, syn::Error> {
    checked_class_source_segments(source, &[(0, source.len(), span)])
}

/// Parses a class string assembled from several source segments and blames the
/// segment containing each diagnostic while reporting all diagnostics at once.
pub fn checked_class_source_segments(
    source: &str,
    segments: &[(usize, usize, Span)],
) -> Result<TokenStream, syn::Error> {
    let fallback = segments
        .first()
        .map(|(_, _, span)| *span)
        .unwrap_or_else(Span::call_site);
    let context = theme_or_error(fallback)?;
    match rui_style::parse_class(source, &context.theme) {
        Ok(class) => Ok(class_tokens(&class)),
        Err(diagnostics) => {
            let mut combined: Option<syn::Error> = None;
            for diagnostic in diagnostics {
                let span = segments
                    .iter()
                    .find(|(start, end, _)| {
                        diagnostic.span.start < *end && diagnostic.span.end > *start
                    })
                    .map(|(_, _, span)| *span)
                    .unwrap_or(fallback);
                let error = syn::Error::new(span, diagnostic.to_string());
                match &mut combined {
                    Some(existing) => existing.combine(error),
                    None => combined = Some(error),
                }
            }
            Err(combined.unwrap_or_else(|| {
                syn::Error::new(
                    fallback,
                    "RUI1001: unknown class; check the class string".to_string(),
                )
            }))
        }
    }
}
