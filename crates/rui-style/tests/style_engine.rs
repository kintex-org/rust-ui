//! Integration tests for the style-engine parser, catalog, diagnostics, and resolution.

use rui_style::{
    Class, ComputedStyle, CursorStyle, Display, Easing, FlexDirection, FontStyle,
    GradientDirection, GridTemplate, Length, LineHeight, Overscroll, PointerEvents, Position, Prop,
    RUI1001_UNKNOWN_CLASS, RUI1002_UNKNOWN_TOKEN, RUI1003_UNKNOWN_VARIANT, RUI1004_INVALID_VALUE,
    RUI1005_EMPTY_CLASS, ResolveCx, Rgba, Spring, States, TextAlign, TextDecoration, TextOverflow,
    Theme, TransitionProperties, UserSelect, WhiteSpace, contrast_ratio, parse_class, resolve,
    utility_catalog,
};

fn parse(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn style(source: &str) -> ComputedStyle {
    let class = parse(source);
    resolve(&[&class], &ResolveCx::default(), &ComputedStyle::default())
}

fn style_with(source: &str, cx: &ResolveCx<'_>) -> ComputedStyle {
    let class = parse(source);
    resolve(&[&class], cx, &ComputedStyle::default())
}

fn assert_close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1.0e-4,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn catalog_examples_are_valid_and_cover_all_groups() {
    let catalog = utility_catalog();
    assert!(catalog.len() >= 100);
    let theme = Theme::default();
    for entry in catalog {
        assert!(
            parse_class(entry.example, &theme).is_ok(),
            "catalog example `{}` ({}) must parse",
            entry.example,
            entry.group
        );
        assert!(!entry.group.is_empty());
        assert!(!entry.pattern.is_empty());
        assert!(!entry.description.is_empty());
    }
    for group in [
        "layout",
        "flex-grid",
        "spacing",
        "sizing",
        "typography",
        "background",
        "gradient",
        "border",
        "rounded",
        "ring",
        "outline",
        "effects",
        "transform",
        "transition",
        "animation",
        "interaction",
    ] {
        assert!(
            catalog.iter().any(|entry| entry.group == group),
            "missing catalog group {group}"
        );
    }
}

#[test]
fn overscroll_utilities_parse_resolve_and_merge() {
    let default = resolve(&[], &ResolveCx::default(), &ComputedStyle::default());
    assert_eq!(default.overscroll_x, Overscroll::Auto);
    assert_eq!(default.overscroll_y, Overscroll::Auto);

    let contain = style("overscroll-contain");
    assert_eq!(contain.overscroll_x, Overscroll::Contain);
    assert_eq!(contain.overscroll_y, Overscroll::Contain);
    let none = style("overscroll-none");
    assert_eq!(none.overscroll_x, Overscroll::None);
    assert_eq!(none.overscroll_y, Overscroll::None);
    let auto = style("overscroll-auto");
    assert_eq!(auto.overscroll_x, Overscroll::Auto);
    assert_eq!(auto.overscroll_y, Overscroll::Auto);

    let axis = style("overscroll-x-contain overscroll-y-none");
    assert_eq!(axis.overscroll_x, Overscroll::Contain);
    assert_eq!(axis.overscroll_y, Overscroll::None);

    // Later declarations win per axis, including both-axis shorthands.
    let later_axis = style("overscroll-contain overscroll-x-auto");
    assert_eq!(later_axis.overscroll_x, Overscroll::Auto);
    assert_eq!(later_axis.overscroll_y, Overscroll::Contain);
    let later_shorthand = style("overscroll-x-contain overscroll-auto");
    assert_eq!(later_shorthand.overscroll_x, Overscroll::Auto);
    assert_eq!(later_shorthand.overscroll_y, Overscroll::Auto);

    // Merging classes resolves conflicts with the same later-wins rule.
    let merged = parse("overscroll-contain").merge(parse("overscroll-y-none"));
    let resolved = resolve(&[&merged], &ResolveCx::default(), &ComputedStyle::default());
    assert_eq!(resolved.overscroll_x, Overscroll::Contain);
    assert_eq!(resolved.overscroll_y, Overscroll::None);
    let reverse = parse("overscroll-y-none").merge(parse("overscroll-contain"));
    let resolved = resolve(
        &[&reverse],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(resolved.overscroll_x, Overscroll::Contain);
    assert_eq!(resolved.overscroll_y, Overscroll::Contain);

    let diagnostics = parse_class("overscroll-sideways", &Theme::default())
        .expect_err("invalid overscroll value");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == RUI1004_INVALID_VALUE),
        "unknown overscroll value reports RUI1004: {diagnostics:?}"
    );
}

#[test]
fn layout_group_table() {
    assert_eq!(style("flex").display, Display::Flex);
    assert_eq!(style("inline-flex").display, Display::InlineFlex);
    assert_eq!(style("grid").display, Display::Grid);
    assert_eq!(style("hidden").display, Display::None);
    assert_eq!(style("fixed").position, Position::Fixed);
    assert_eq!(style("relative").position, Position::Relative);
    assert_eq!(
        style("overflow-hidden").overflow_x,
        rui_style::Overflow::Hidden
    );
    assert_eq!(
        style("overflow-x-auto").overflow_x,
        rui_style::Overflow::Auto
    );
    assert_eq!(style("inset-0").inset_top, Length::Px(0.0));
    assert_eq!(style("inset-x-2").inset_left, Length::Px(8.0));
    assert_eq!(style("inset-x-2").inset_top, Length::Auto);
    assert_eq!(style("top-1/2").inset_top, Length::Percent(50.0));
    assert_eq!(style("inset-auto").inset_bottom, Length::Auto);
    assert_eq!(style("-top-2").inset_top, Length::Px(-8.0));
    assert_eq!(style("z-10").z_index, 10);
    assert_eq!(style("-z-10").z_index, -10);
    assert_eq!(
        style("object-cover").object_fit,
        rui_style::ObjectFit::Cover
    );
    assert_eq!(style("aspect-square").aspect_ratio, Some(1.0));
    assert_close(style("aspect-video").aspect_ratio.unwrap(), 16.0 / 9.0);
    assert_eq!(style("aspect-[4/3]").aspect_ratio, Some(4.0 / 3.0));
    assert_eq!(style("aspect-auto").aspect_ratio, None);
    let cleared = style("aspect-square aspect-auto");
    assert_eq!(cleared.aspect_ratio, None);
}

#[test]
fn flex_grid_group_table() {
    assert_eq!(style("flex-col").flex_direction, FlexDirection::Column);
    assert_eq!(style("flex-wrap").flex_wrap, rui_style::FlexWrap::Wrap);
    let flex1 = style("flex-1");
    assert_close(flex1.flex_grow, 1.0);
    assert_close(flex1.flex_shrink, 1.0);
    assert_eq!(flex1.flex_basis, Length::Percent(0.0));
    let flex_initial = style("flex-initial");
    assert_close(flex_initial.flex_grow, 0.0);
    assert_eq!(flex_initial.flex_basis, Length::Auto);
    assert_close(style("grow").flex_grow, 1.0);
    assert_close(style("shrink-0").flex_shrink, 0.0);
    assert_eq!(style("basis-1/2").flex_basis, Length::Percent(50.0));
    assert_eq!(style("basis-auto").flex_basis, Length::Auto);
    assert_eq!(
        style("items-center").align_items,
        rui_style::AlignItems::Center
    );
    assert_eq!(style("self-end").align_self, rui_style::AlignSelf::FlexEnd);
    assert_eq!(
        style("justify-between").justify_content,
        rui_style::JustifyContent::SpaceBetween
    );
    assert_eq!(
        style("justify-items-center").justify_items,
        rui_style::JustifyItems::Center
    );
    assert_eq!(
        style("justify-self-end").justify_self,
        rui_style::JustifySelf::End
    );
    assert_eq!(
        style("content-center").align_content,
        rui_style::AlignContent::Center
    );
    assert_eq!(style("order-3").order, 3);
    assert_eq!(style("order-first").order, -9999);
    let gap = style("gap-4");
    assert_eq!(gap.row_gap, Length::Px(16.0));
    assert_eq!(gap.column_gap, Length::Px(16.0));
    assert_eq!(style("gap-x-2").column_gap, Length::Px(8.0));
    assert_eq!(style("gap-y-1").row_gap, Length::Px(4.0));
    assert_eq!(
        style("grid-flow-col-dense").grid_auto_flow,
        rui_style::GridAutoFlow::ColumnDense
    );
    assert_eq!(
        style("grid-cols-3").grid_columns,
        GridTemplate::EqualColumns(3)
    );
    assert_eq!(
        style("grid-rows-2").grid_rows,
        GridTemplate::EqualColumns(2)
    );
    let tracks = match style("grid-cols-[200px_1fr_auto_minmax(80px,auto)]").grid_columns {
        GridTemplate::Tracks(tracks) => tracks.to_vec(),
        other => panic!("expected tracks, got {other:?}"),
    };
    assert_eq!(tracks.len(), 4);
    assert_eq!(tracks[0], rui_style::GridTrack::px(200.0));
    assert_eq!(tracks[1], rui_style::GridTrack::fr(1.0));
    assert_eq!(tracks[2], rui_style::GridTrack::auto());
    assert_eq!(
        tracks[3],
        rui_style::GridTrack::min_max(
            rui_style::GridTrackSize::Length(Length::px(80.0)),
            rui_style::GridTrackSize::Auto
        )
    );
    assert_eq!(style("col-span-2").grid_column_span, 2);
    assert_eq!(style("row-span-3").grid_row_span, 3);
    assert_eq!(style("col-start-1").grid_column_start, Some(1));
    assert_eq!(style("col-end-3").grid_column_end, Some(3));
    assert_eq!(style("row-start-2").grid_row_start, Some(2));
    assert_eq!(style("row-end-5").grid_row_end, Some(5));
    let auto = style("col-start-2 col-auto");
    assert_eq!(auto.grid_column_start, None);
    assert_eq!(auto.grid_column_end, None);
    let row_end_auto = style("row-end-4 row-end-auto");
    assert_eq!(row_end_auto.grid_row_end, None);
}

#[test]
fn negative_grid_line_at_i16_min_yields_diagnostic() {
    // `-col-start-[-32768]` would overflow on negation of i16::MIN.
    // All four grid line props must return RUI1004 instead of panicking.
    for util in [
        "-col-start-[-32768]",
        "-col-end-[-32768]",
        "-row-start-[-32768]",
        "-row-end-[-32768]",
    ] {
        let result = parse_class(util, &Theme::default());
        assert!(result.is_err(), "expected error for `{util}`");
        let diagnostics = result.unwrap_err();
        assert!(
            diagnostics.iter().any(|d| d.code == RUI1004_INVALID_VALUE),
            "expected RUI1004 for `{util}`, got {diagnostics:?}"
        );
    }
    // The positive form still parses.
    assert!(parse_class("col-start-[-32768]", &Theme::default()).is_ok());
    // Negation of a non-min value still works.
    let negated = style("-col-start-3");
    assert_eq!(negated.grid_column_start, Some(-3));
}

#[test]
fn spacing_group_table() {
    let p = style("p-4");
    assert_eq!(p.padding_top, Length::Px(16.0));
    assert_eq!(p.padding_right, Length::Px(16.0));
    assert_eq!(p.padding_bottom, Length::Px(16.0));
    assert_eq!(p.padding_left, Length::Px(16.0));
    let px = style("px-2");
    assert_eq!(px.padding_left, Length::Px(8.0));
    assert_eq!(px.padding_right, Length::Px(8.0));
    assert_eq!(px.padding_top, Length::Px(0.0));
    assert_eq!(style("pt-3").padding_top, Length::Px(12.0));
    assert_eq!(style("pb-1").padding_bottom, Length::Px(4.0));
    assert_eq!(style("pl-px").padding_left, Length::Px(1.0));
    let m = style("m-4");
    assert_eq!(m.margin_top, Length::Px(16.0));
    assert_eq!(m.margin_left, Length::Px(16.0));
    let mx_auto = style("mx-auto");
    assert_eq!(mx_auto.margin_left, Length::Auto);
    assert_eq!(mx_auto.margin_right, Length::Auto);
    assert_eq!(style("-m-2").margin_top, Length::Px(-8.0));
    assert_eq!(style("-mt-1").margin_top, Length::Px(-4.0));
    assert_eq!(style("space-x-4").space_x, Length::Px(16.0));
    assert_eq!(style("space-y-2").space_y, Length::Px(8.0));
    assert_eq!(style("-space-x-2").space_x, Length::Px(-8.0));
    let scaled = ResolveCx {
        rem_px: 20.0,
        ..ResolveCx::default()
    };
    assert_eq!(style_with("p-4", &scaled).padding_top, Length::Px(20.0));
}

#[test]
fn sizing_group_table() {
    assert_eq!(style("w-full").width, Length::Percent(100.0));
    assert_eq!(style("w-1/2").width, Length::Percent(50.0));
    assert_eq!(style("w-auto").width, Length::Auto);
    assert_eq!(style("w-min-content").width, Length::MinContent);
    assert_eq!(style("h-max-content").height, Length::MaxContent);
    assert_eq!(style("min-w-fit-content").min_width, Length::FitContent);
    assert_eq!(style("h-screen").height, Length::Percent(100.0));
    assert_eq!(style("size-8").width, Length::Px(32.0));
    assert_eq!(style("size-8").height, Length::Px(32.0));
    assert_eq!(style("max-w-md").max_width, Length::Px(448.0));
    assert_eq!(style("max-w-3xl").max_width, Length::Px(768.0));
    assert_eq!(style("max-h-full").max_height, Length::Percent(100.0));
    assert_eq!(style("min-h-0").min_height, Length::Px(0.0));
    assert_eq!(style("w-[372px]").width, Length::Px(372.0));
    assert_eq!(style("w-[50%]").width, Length::Percent(50.0));
}

#[test]
fn typography_group_table() {
    assert_eq!(style("font-bold").font_weight, 700);
    assert_eq!(style("font-semibold").font_weight, 600);
    assert_eq!(style("font-[550]").font_weight, 550);
    assert!(style("font-sans").font_family.contains("ui-sans-serif"));
    assert_eq!(style("font-[Inter]").font_family, "Inter");
    let lg = style("text-lg");
    assert_close(lg.font_size, 18.0);
    assert_eq!(lg.line_height, LineHeight::Px(28.0));
    let sized = style("text-lg/7");
    assert_close(sized.font_size, 18.0);
    assert_eq!(sized.line_height, LineHeight::Px(28.0));
    assert_eq!(style("text-[14px]").font_size, 14.0);
    let color = style("text-primary/90");
    let primary = Theme::default().get_color("primary").unwrap().light;
    assert_close(color.foreground.r, primary.r);
    assert_close(color.foreground.a, 0.9);
    let arbitrary = style("text-[#0b0b0f]");
    assert_eq!(arbitrary.foreground.to_u8(), [11, 11, 15, 255]);
    assert_eq!(
        style("leading-normal").line_height,
        LineHeight::Multiplier(1.5)
    );
    assert_eq!(
        style("leading-none").line_height,
        LineHeight::Multiplier(1.0)
    );
    assert_eq!(style("leading-7").line_height, LineHeight::Px(28.0));
    assert_eq!(
        style("leading-[2]").line_height,
        LineHeight::Multiplier(2.0)
    );
    assert_close(style("tracking-wide").letter_spacing, 0.4);
    assert_close(style("tracking-[0.1em]").letter_spacing, 1.6);
    assert_eq!(style("italic").font_style, FontStyle::Italic);
    assert_eq!(
        style("underline").text_decoration,
        TextDecoration::Underline
    );
    assert_eq!(
        style("line-through").text_decoration,
        TextDecoration::LineThrough
    );
    assert_eq!(style("no-underline").text_decoration, TextDecoration::None);
    assert_eq!(style("text-center").text_align, TextAlign::Center);
    assert_eq!(style("text-justify").text_align, TextAlign::Justify);
    let truncated = style("truncate");
    assert_eq!(truncated.text_overflow, TextOverflow::Ellipsis);
    assert_eq!(truncated.white_space, WhiteSpace::NoWrap);
    assert_eq!(
        style("whitespace-pre-wrap").white_space,
        WhiteSpace::PreWrap
    );
    assert_eq!(style("text-ellipsis").text_overflow, TextOverflow::Ellipsis);
    assert_eq!(style("line-clamp-2").line_clamp, Some(2));
    assert_eq!(style("line-clamp-2 line-clamp-none").line_clamp, None);
}

/// Effective line height in logical pixels for a computed style.
fn line_height_px(style: &ComputedStyle) -> f32 {
    match style.line_height {
        LineHeight::Normal => f32::NAN,
        LineHeight::Multiplier(multiplier) => multiplier * style.font_size,
        LineHeight::Px(px) => px,
        LineHeight::Rem(rem) => rem * 16.0,
    }
}

#[test]
fn text_size_tokens_use_tailwind_rem_line_heights() {
    // Tailwind's default scale pairs xs..4xl with a rem line height and
    // 5xl..9xl with a 1.0 multiplier; resolved here at rem = 16 px.
    let expected = [
        ("xs", 12.0, 16.0),
        ("sm", 14.0, 20.0),
        ("base", 16.0, 24.0),
        ("lg", 18.0, 28.0),
        ("xl", 20.0, 28.0),
        ("2xl", 24.0, 32.0),
        ("3xl", 30.0, 36.0),
        ("4xl", 36.0, 40.0),
        ("5xl", 48.0, 48.0),
        ("6xl", 60.0, 60.0),
        ("7xl", 72.0, 72.0),
        ("8xl", 96.0, 96.0),
        ("9xl", 128.0, 128.0),
    ];
    for (token, font_size, line_height) in expected {
        let style = style(&format!("text-{token}"));
        assert_close(style.font_size, font_size);
        assert_close(line_height_px(&style), line_height);
    }
    // xs..4xl resolve to absolute pixel lengths that do not scale with the
    // element font size; 5xl..9xl stay a multiplier of the font size.
    assert_eq!(style("text-sm").line_height, LineHeight::Px(20.0));
    assert_eq!(style("text-2xl").line_height, LineHeight::Px(32.0));
    assert_eq!(style("text-4xl").line_height, LineHeight::Px(40.0));
    assert_eq!(style("text-5xl").line_height, LineHeight::Multiplier(1.0));
    assert_eq!(style("text-9xl").line_height, LineHeight::Multiplier(1.0));
}

#[test]
fn leading_and_slash_line_height_semantics() {
    // `leading-*` sets the line height and wins over the line height
    // implied by `text-*` size tokens, regardless of class order.
    assert_eq!(
        style("leading-none text-sm").line_height,
        LineHeight::Multiplier(1.0)
    );
    assert_eq!(
        style("text-sm leading-none").line_height,
        LineHeight::Multiplier(1.0)
    );
    // The font size from `text-sm` still applies.
    assert_close(style("leading-none text-sm").font_size, 14.0);

    let md = ResolveCx {
        window_width: 800.0,
        ..ResolveCx::default()
    };
    // The base `leading-*` also wins at the breakpoint.
    let at_md = style_with("leading-none md:text-sm", &md);
    assert_eq!(at_md.line_height, LineHeight::Multiplier(1.0));
    assert_close(at_md.font_size, 14.0);
    // Below the breakpoint a non-matching `leading-*` does not count.
    let below_md = ResolveCx {
        window_width: 500.0,
        ..ResolveCx::default()
    };
    assert_eq!(
        style_with("md:leading-none text-sm", &below_md).line_height,
        LineHeight::Px(20.0)
    );

    // The slash form sets the line height directly and does not suppress
    // other declarations.
    assert_eq!(style("text-sm/6").line_height, LineHeight::Px(24.0));
    assert_eq!(
        style("leading-none text-sm/6").line_height,
        LineHeight::Px(24.0)
    );
    assert_eq!(
        style_with("text-sm/6 md:text-lg", &md).line_height,
        LineHeight::Px(28.0)
    );
    // A token line height yields to the last matching `leading-*`, even
    // when the slash form set a direct value before it.
    assert_eq!(
        style_with("leading-none text-sm/6 md:text-lg", &md).line_height,
        LineHeight::Multiplier(1.0)
    );

    // Merging a later class over a component base behaves the same: the
    // slash line height of the base does not suppress the later token.
    let base = parse("text-sm/6");
    let user = parse("text-lg");
    let merged = base.merge(&user);
    let style = resolve(&[&merged], &ResolveCx::default(), &ComputedStyle::default());
    assert_eq!(style.line_height, LineHeight::Px(28.0));
}

#[test]
fn background_and_gradient_group_table() {
    let bg = style("bg-primary/90");
    let primary = Theme::default().get_color("primary").unwrap().light;
    assert_close(bg.background_color.r, primary.r);
    assert_close(bg.background_color.a, 0.9);
    assert_eq!(
        style("bg-[#0b0b0f]").background_color.to_u8(),
        [11, 11, 15, 255]
    );
    let zinc = style("bg-zinc-800");
    let zinc_token = Theme::default().get_color("zinc-800").unwrap().light;
    assert_close(zinc.background_color.r, zinc_token.r);
    assert_eq!(
        style("bg-linear-to-r").gradient_direction,
        GradientDirection::ToRight
    );
    assert_eq!(
        style("bg-gradient-to-br").gradient_direction,
        GradientDirection::ToBottomRight
    );
    let gradient = style("bg-linear-to-r from-primary via-muted from-10% via-50% to-90%");
    assert_eq!(
        gradient.gradient_from,
        Some(Theme::default().get_color("primary").unwrap().light)
    );
    assert_eq!(
        gradient.gradient_via,
        Some(Theme::default().get_color("muted").unwrap().light)
    );
    assert_eq!(gradient.gradient_from_position, 10.0);
    assert_eq!(gradient.gradient_via_position, Some(50.0));
    assert_eq!(gradient.gradient_to_position, 90.0);
    let cleared = style("from-primary to-background bg-none");
    assert_eq!(cleared.gradient_from, None);
    assert_eq!(cleared.gradient_to, None);
}

#[test]
fn border_radius_ring_outline_group_table() {
    let border = style("border-2");
    assert_close(border.border_top_width, 2.0);
    assert_close(border.border_left_width, 2.0);
    let side = style("border-t-4");
    assert_close(side.border_top_width, 4.0);
    assert_close(side.border_bottom_width, 0.0);
    assert_close(style("border").border_top_width, 1.0);
    assert_close(style("border-x-2").border_right_width, 2.0);
    assert_close(style("border-x-2").border_top_width, 0.0);
    let border_color = style("border-red-500");
    let red = Theme::default().get_color("red-500").unwrap().light;
    assert_close(border_color.border_color.r, red.r);
    let border_alpha = style("border-primary/50");
    assert_close(border_alpha.border_color.a, 0.5);
    assert_eq!(
        style("border-[#fff]").border_color.to_u8(),
        [255, 255, 255, 255]
    );
    let rounded = style("rounded-lg");
    assert_eq!(rounded.border_top_left_radius, Length::Px(8.0));
    assert_eq!(rounded.border_bottom_right_radius, Length::Px(8.0));
    let top = style("rounded-t-md");
    assert_eq!(top.border_top_left_radius, Length::Px(6.0));
    assert_eq!(top.border_top_right_radius, Length::Px(6.0));
    assert_eq!(top.border_bottom_left_radius, Length::Px(0.0));
    let corner = style("rounded-tl-full");
    assert_eq!(corner.border_top_left_radius, Length::Px(9999.0));
    assert_eq!(corner.border_top_right_radius, Length::Px(0.0));
    assert_eq!(
        style("rounded-[6px]").border_top_left_radius,
        Length::Px(6.0)
    );
    assert_eq!(style("rounded").border_top_left_radius, Length::Px(4.0));
    assert_close(style("ring-2").ring_width, 2.0);
    let ring_color = style("ring-primary");
    assert_eq!(
        ring_color.ring_color,
        Theme::default().get_color("primary").unwrap().light
    );
    assert_close(style("ring-offset-2").ring_offset, 2.0);
    assert_close(style("outline-2").outline_width, 2.0);
    assert_close(style("outline-none").outline_width, 0.0);
    assert_close(style("outline-offset-2").outline_offset, 2.0);
    assert_eq!(
        style("outline-primary").outline_color,
        Theme::default().get_color("primary").unwrap().light
    );
    assert_eq!(
        style("outline-[#fff]").outline_color.to_u8(),
        [255, 255, 255, 255]
    );
}

#[test]
fn effects_transforms_motion_interaction_group_table() {
    let shadow = style("shadow-lg");
    assert_eq!(shadow.shadows.len(), 2);
    assert_close(shadow.shadows[0].blur, 15.0);
    assert!(style("shadow-none").shadows.is_empty());
    assert_eq!(style("shadow-[0_1px_2px_black]").shadows.len(), 1);
    assert_close(style("opacity-50").opacity, 0.5);
    assert_close(style("opacity-[0.33]").opacity, 0.33);
    assert_close(style("opacity-[33%]").opacity, 0.33);
    assert_close(style("blur-md").blur, 12.0);
    assert_close(style("blur-none").blur, 0.0);
    assert_close(style("blur-[2px]").blur, 2.0);
    assert_close(style("backdrop-blur-lg").backdrop_blur, 16.0);
    let translate = style("translate-x-2 translate-y-1/2");
    assert_eq!(translate.transform.translate_x, Length::Px(8.0));
    assert_eq!(translate.transform.translate_y, Length::Percent(50.0));
    assert_eq!(
        style("-translate-x-2").transform.translate_x,
        Length::Px(-8.0)
    );
    let scaled = style("scale-95");
    assert_close(scaled.transform.scale_x, 0.95);
    assert_close(scaled.transform.scale_y, 0.95);
    let scale_x = style("scale-x-110");
    assert_close(scale_x.transform.scale_x, 1.1);
    assert_close(scale_x.transform.scale_y, 1.0);
    assert_close(style("rotate-45").transform.rotate_deg, 45.0);
    assert_close(style("-rotate-90").transform.rotate_deg, -90.0);
    assert_close(style("rotate-[45deg]").transform.rotate_deg, 45.0);
    let transition = style("transition-colors duration-150 delay-25 ease-out");
    assert!(
        transition
            .transition
            .properties
            .contains(TransitionProperties::COLOR)
    );
    assert!(
        !transition
            .transition
            .properties
            .contains(TransitionProperties::OPACITY)
    );
    assert!(
        !transition
            .transition
            .properties
            .contains(TransitionProperties::TRANSFORM)
    );
    assert_close(transition.transition.duration_ms, 150.0);
    assert_close(transition.transition.delay_ms, 25.0);
    assert_eq!(transition.transition.easing, Easing::EaseOut);
    let all = style("transition");
    assert!(
        all.transition
            .properties
            .contains(TransitionProperties::TRANSFORM)
    );
    assert!(
        style("transition-opacity")
            .transition
            .properties
            .contains(TransitionProperties::OPACITY)
    );
    assert_exact_easing(
        style("ease-[cubic-bezier(0.4,0,0.2,1)]").transition.easing,
        [0.4, 0.0, 0.2, 1.0],
    );
    let spin = style("animate-spin").animation.expect("animation");
    assert_eq!(spin.name, "spin");
    assert!(spin.iterations.is_infinite());
    assert_eq!(style("animate-pulse animate-none").animation, None);
    assert_eq!(style("cursor-pointer").cursor, CursorStyle::Pointer);
    assert_eq!(style("select-none").user_select, UserSelect::None);
    assert_eq!(
        style("pointer-events-none").pointer_events,
        PointerEvents::None
    );
    let group = parse("group");
    assert!(group.is_group());
    assert!(group.decls().is_empty());
}

fn assert_exact_easing(easing: Easing, expected: [f32; 4]) {
    match easing {
        Easing::CubicBezier(values) => {
            assert_eq!(values.len(), expected.len());
            for (value, expected) in values.iter().zip(expected) {
                assert_close(*value, expected);
            }
        }
        other => panic!("expected cubic bezier, got {other:?}"),
    }
}

#[test]
fn variants_stack_and_conditions_match() {
    let cx = ResolveCx {
        states: States {
            hover: true,
            ..States::default()
        },
        dark: true,
        ..ResolveCx::default()
    };
    let dark_hover = style_with("dark:hover:bg-zinc-800", &cx);
    let zinc = Theme::default().get_color("zinc-800").unwrap().light;
    assert_close(dark_hover.background_color.r, zinc.r);
    let no_hover = ResolveCx {
        dark: true,
        ..ResolveCx::default()
    };
    let idle = style_with("dark:hover:bg-zinc-800", &no_hover);
    assert_eq!(idle.background_color, Rgba::TRANSPARENT);

    let open = ResolveCx {
        attributes: &[("state", "open")],
        ..ResolveCx::default()
    };
    assert_close(
        style_with("data-[state=open]:opacity-50", &open).opacity,
        0.5,
    );
    assert_close(
        style_with("data-[state=open]:opacity-50", &ResolveCx::default()).opacity,
        1.0,
    );
    let both = ResolveCx {
        dark: true,
        states: States {
            focus_visible: true,
            ..States::default()
        },
        ..ResolveCx::default()
    };
    assert_close(
        style_with("dark:focus-visible:ring-2", &both).ring_width,
        2.0,
    );
    assert_close(
        style_with("dark:focus-visible:ring-2", &no_hover).ring_width,
        0.0,
    );

    let wide = ResolveCx {
        window_width: 800.0,
        ..ResolveCx::default()
    };
    assert_eq!(style_with("md:flex", &wide).display, Display::Flex);
    let narrow = ResolveCx {
        window_width: 500.0,
        ..ResolveCx::default()
    };
    assert_eq!(style_with("md:flex", &narrow).display, Display::Block);
}

#[test]
fn resolve_ranks_variants_before_source_order() {
    let hovered = ResolveCx {
        states: States {
            hover: true,
            ..States::default()
        },
        ..ResolveCx::default()
    };
    let red = Theme::default().get_color("red-500").unwrap().light;
    let first = parse("hover:bg-red-500");
    let second = parse("bg-blue-500");
    let resolved = resolve(&[&first, &second], &hovered, &ComputedStyle::default());
    assert_close(resolved.background_color.r, red.r);
    let resolved = resolve(&[&second, &first], &hovered, &ComputedStyle::default());
    assert_close(resolved.background_color.r, red.r);

    let wide = ResolveCx {
        window_width: 1200.0,
        ..ResolveCx::default()
    };
    let lg = parse("lg:block");
    let md = parse("md:flex");
    assert_eq!(
        resolve(&[&md, &lg], &wide, &ComputedStyle::default()).display,
        Display::Block
    );
    assert_eq!(
        resolve(&[&lg, &md], &wide, &ComputedStyle::default()).display,
        Display::Block
    );
    let medium = ResolveCx {
        window_width: 800.0,
        ..ResolveCx::default()
    };
    assert_eq!(
        resolve(&[&md, &lg], &medium, &ComputedStyle::default()).display,
        Display::Flex
    );

    assert_close(style("opacity-50 opacity-80").opacity, 0.8);
    let hover_a = parse("hover:opacity-50");
    let hover_b = parse("hover:opacity-80");
    assert_close(
        resolve(&[&hover_a, &hover_b], &hovered, &ComputedStyle::default()).opacity,
        0.8,
    );
    assert_close(
        resolve(&[&hover_b, &hover_a], &hovered, &ComputedStyle::default()).opacity,
        0.5,
    );
}

#[test]
fn merge_and_inheritance_rules() {
    let base = parse("p-4 text-primary");
    let hover = parse("hover:bg-zinc-800");
    let merged = base.merge(&hover);
    assert!(merged.source().contains("hover:bg-zinc-800"));
    assert_eq!(
        merged.decls().len(),
        base.decls().len() + hover.decls().len()
    );

    let parent_class =
        parse("text-lg font-bold bg-red-500 p-4 border-2 cursor-pointer select-none");
    let parent = resolve(
        &[&parent_class],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    let child = resolve(&[], &ResolveCx::default(), &parent);
    assert_close(child.font_size, 18.0);
    assert_eq!(child.font_weight, 700);
    assert_eq!(child.foreground, parent.foreground);
    assert_eq!(child.cursor, CursorStyle::Pointer);
    assert_eq!(child.user_select, UserSelect::None);
    assert_eq!(child.background_color, Rgba::TRANSPARENT);
    assert_eq!(child.padding_top, Length::Px(0.0));
    assert_close(child.border_top_width, 0.0);
}

#[test]
fn diagnostics_report_codes_spans_and_suggestions() {
    let diagnostics = parse_class("flx", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, RUI1001_UNKNOWN_CLASS);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("flex"));
    assert_eq!(diagnostics[0].span, 0..3);

    let diagnostics = parse_class("hover:flx", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1001_UNKNOWN_CLASS);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("flex"));
    assert_eq!(diagnostics[0].span, 6..9);

    let diagnostics = parse_class("bg-primry", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("primary"));
    assert_eq!(diagnostics[0].span, 0..9);

    let diagnostics = parse_class("hover:bg-primry", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("primary"));
    assert_eq!(diagnostics[0].span, 6..15);

    let diagnostics = parse_class("hovered:bg-primary", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1003_UNKNOWN_VARIANT);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("hover:"));
    assert_eq!(diagnostics[0].span, 0..8);

    let diagnostics = parse_class("w-[abc]", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("w-[372px]"));

    let diagnostics = parse_class("items-centre", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("items-center"));

    let diagnostics = parse_class("p-mdx", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("md"));

    let diagnostics = parse_class("font-sanns", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("sans"));

    let diagnostics = parse_class("animate-sppin", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("spin"));

    let diagnostics = parse_class("shadow-lgg", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("lg"));

    let diagnostics = parse_class("rounded-2x", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("2xl"));

    let diagnostics = parse_class("bg-[#zzzzzz]", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("bg-[#0b0b0f]"));

    let diagnostics = parse_class("bg-primary/150", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("bg-primary/50"));

    let diagnostics = parse_class("-p-4", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("p-4"));

    let diagnostics = parse_class("", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1005_EMPTY_CLASS);
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("flex"));
    assert_eq!(diagnostics[0].span, 0..0);

    let diagnostics = parse_class("   ", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1005_EMPTY_CLASS);
    assert_eq!(diagnostics[0].span, 0..3);

    let diagnostics = parse_class("hover:", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1005_EMPTY_CLASS);

    let diagnostics = parse_class("flx bg-brand w-[abc]", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics.len(), 3);
    assert_eq!(diagnostics[0].code, RUI1001_UNKNOWN_CLASS);
    assert_eq!(diagnostics[1].code, RUI1002_UNKNOWN_TOKEN);
    assert_eq!(diagnostics[2].code, RUI1004_INVALID_VALUE);
}

#[test]
fn every_suggestion_parses() {
    // RUI1001/RUI1004/RUI1005 suggestions are complete class names and must
    // parse. RUI1002/RUI1003 suggestions are bare tokens or variant prefixes
    // meant for substitution into the original class, so they are excluded.
    let wrong_inputs = [
        "flx",
        "hover:flx",
        "w-[abc]",
        "items-centre",
        "bg-[#zzzzzz]",
        "bg-primary/150",
        "-p-4",
        "border-t-current",
        "border-t-inherit",
        "border-l-current",
        "border-r-inherit",
        "border-t-primary",
        "border-b-red-500",
        "border-t-transparent",
        "ring-offset-primary",
        "overscroll-sideways",
        "col-start-abc",
        "duration-abc",
        "ease-abc",
        "leading-abc",
        "tracking-abc",
        "blur-abc",
        "transition-abc",
        "",
    ];
    let theme = Theme::default();
    for input in wrong_inputs {
        if let Err(diagnostics) = parse_class(input, &theme) {
            for diagnostic in &diagnostics {
                // Only check suggestions that are complete classes (RUI1001,
                // RUI1004, RUI1005), not bare tokens (RUI1002) or variant
                // prefixes (RUI1003).
                if diagnostic.code == RUI1002_UNKNOWN_TOKEN
                    || diagnostic.code == RUI1003_UNKNOWN_VARIANT
                {
                    continue;
                }
                if let Some(suggestion) = &diagnostic.suggestion {
                    assert!(
                        parse_class(suggestion, &theme).is_ok(),
                        "suggestion `{suggestion}` for input `{input}` (code {}) does not parse",
                        diagnostic.code
                    );
                }
            }
        }
    }
    // `border-t-current` and `border-t-inherit` must not suggest
    // `border-current`/`border-inherit`, which do not parse.
    for input in ["border-t-current", "border-t-inherit"] {
        let diagnostics = parse_class(input, &theme).unwrap_err();
        for diagnostic in &diagnostics {
            if let Some(suggestion) = &diagnostic.suggestion {
                assert_ne!(
                    suggestion, "border-current",
                    "must not suggest unparseable `border-current`"
                );
                assert_ne!(
                    suggestion, "border-inherit",
                    "must not suggest unparseable `border-inherit`"
                );
            }
        }
    }
}

#[test]
fn color_parsing_and_contrast() {
    assert_eq!(Rgba::parse("#0b0b0f").unwrap().to_u8(), [11, 11, 15, 255]);
    assert_eq!(
        Rgba::parse("rgb(255 0 0 / 50%)").unwrap().to_u8(),
        [255, 0, 0, 128]
    );
    assert_eq!(
        Rgba::parse("hsl(120 100% 50%)").unwrap().to_u8(),
        [0, 255, 0, 255]
    );
    assert_eq!(
        Rgba::parse("oklch(1 0 0)").unwrap().to_u8(),
        [255, 255, 255, 255]
    );
    assert!(Rgba::parse("not-a-color").is_err());
    assert_close(contrast_ratio(Rgba::BLACK, Rgba::WHITE), 21.0);
}

#[test]
fn repeated_parses_reuse_interned_storage() {
    let theme = Theme::default();
    let first = parse_class("hover:focus:bg-primary", &theme).expect("parse");
    let second = parse_class("hover:focus:bg-primary", &theme).expect("parse");
    let conditions_ptr = |class: &Class| match class.decls()[0].condition {
        rui_style::Condition::All(conditions) => conditions.as_ptr(),
        ref other => panic!("expected stacked conditions, got {other:?}"),
    };
    assert_eq!(conditions_ptr(&first), conditions_ptr(&second));

    let first = parse_class("grid-cols-[200px_1fr]", &theme).expect("parse");
    let second = parse_class("grid-cols-[200px_1fr]", &theme).expect("parse");
    let tracks_ptr = |class: &Class| match class.decls()[0].prop {
        Prop::GridColumns(GridTemplate::Tracks(tracks)) => tracks.as_ptr(),
        ref other => panic!("expected grid tracks, got {other:?}"),
    };
    assert_eq!(tracks_ptr(&first), tracks_ptr(&second));

    let first = parse_class("shadow-[0_1px_2px_black]", &theme).expect("parse");
    let second = parse_class("shadow-[0_1px_2px_black]", &theme).expect("parse");
    let shadow_ptr = |class: &Class| match class.decls()[0].prop {
        Prop::Shadow(shadows) => shadows.as_ptr(),
        ref other => panic!("expected shadow slice, got {other:?}"),
    };
    assert_eq!(shadow_ptr(&first), shadow_ptr(&second));

    let toml = "[animate]\nflash = \"flash 200ms linear\"\n[shadow]\ncard = \"0 2px 4px #000\"\n";
    let first_theme = Theme::from_toml(toml).expect("theme");
    let second_theme = Theme::from_toml(toml).expect("theme");
    let first_animation = first_theme.get_animate("flash").expect("animation");
    let second_animation = second_theme.get_animate("flash").expect("animation");
    assert!(std::ptr::eq(first_animation.name, second_animation.name));
    let first_shadow = first_theme.get_shadow("card").expect("shadow");
    let second_shadow = second_theme.get_shadow("card").expect("shadow");
    assert_eq!(first_shadow.as_ptr(), second_shadow.as_ptr());
}

#[test]
fn border_ring_outline_default_to_current_foreground() {
    let red = Theme::default().get_color("red-500").unwrap().light;
    let primary = Theme::default().get_color("primary").unwrap().light;
    let base = style("text-red-500 border-2 ring-2 outline-2");
    assert_eq!(base.border_color, red);
    assert_eq!(base.ring_color, red);
    assert_eq!(base.outline_color, red);
    let reordered = style("border-2 ring-2 outline-2 text-primary");
    assert_eq!(reordered.border_color, primary);
    assert_eq!(reordered.ring_color, primary);
    assert_eq!(reordered.outline_color, primary);
    let inherited = ComputedStyle {
        foreground: Rgba::rgb(0.0, 1.0, 0.0),
        ..ComputedStyle::default()
    };
    let class = parse("border ring outline");
    let child = resolve(&[&class], &ResolveCx::default(), &inherited);
    assert_eq!(child.border_color, Rgba::rgb(0.0, 1.0, 0.0));
    assert_eq!(child.ring_color, Rgba::rgb(0.0, 1.0, 0.0));
    assert_eq!(child.outline_color, Rgba::rgb(0.0, 1.0, 0.0));
    assert_eq!(
        style("text-red-500 border border-transparent").border_color,
        Rgba::TRANSPARENT
    );
    assert_eq!(
        style("text-red-500 ring ring-transparent").ring_color,
        Rgba::TRANSPARENT
    );
    assert_eq!(
        style("text-red-500 outline outline-transparent").outline_color,
        Rgba::TRANSPARENT
    );
}

#[test]
fn variant_order_is_collision_free_and_lexicographic() {
    let all_states = ResolveCx {
        states: States {
            hover: true,
            focus_visible: true,
            active: true,
            group_hover: true,
            ..States::default()
        },
        dark: true,
        window_width: 1200.0,
        ..ResolveCx::default()
    };
    let stacked = parse("hover:focus-visible:opacity-50");
    let active = parse("active:opacity-80");
    assert_close(
        resolve(&[&stacked, &active], &all_states, &ComputedStyle::default()).opacity,
        0.8,
    );
    assert_close(
        resolve(&[&active, &stacked], &all_states, &ComputedStyle::default()).opacity,
        0.8,
    );

    let md_lg = parse("md:lg:opacity-50");
    let lg = parse("lg:opacity-80");
    assert_close(
        resolve(&[&md_lg, &lg], &all_states, &ComputedStyle::default()).opacity,
        0.5,
    );
    assert_close(
        resolve(&[&lg, &md_lg], &all_states, &ComputedStyle::default()).opacity,
        0.5,
    );

    let group_hover = parse("group-hover:opacity-50");
    let hover = parse("hover:opacity-80");
    assert_close(
        resolve(
            &[&group_hover, &hover],
            &all_states,
            &ComputedStyle::default(),
        )
        .opacity,
        0.8,
    );

    let dark = parse("dark:bg-red-500");
    let hover_bg = parse("hover:bg-blue-500");
    let red = Theme::default().get_color("red-500").unwrap().light;
    let dark_result = resolve(&[&hover_bg, &dark], &all_states, &ComputedStyle::default());
    assert_close(dark_result.background_color.r, red.r);
    let dark_result = resolve(&[&dark, &hover_bg], &all_states, &ComputedStyle::default());
    assert_close(dark_result.background_color.r, red.r);
}

#[test]
fn font_percent_uses_inherited_parent_size() {
    let parent = ComputedStyle {
        font_size: 20.0,
        ..ComputedStyle::default()
    };
    let class = parse("text-[10px] text-[200%]");
    let style = resolve(&[&class], &ResolveCx::default(), &parent);
    assert_close(style.font_size, 40.0);
    let class = parse("text-[200%] text-[10px]");
    let style = resolve(&[&class], &ResolveCx::default(), &parent);
    assert_close(style.font_size, 10.0);
    let class = parse("text-[150%]");
    let style = resolve(&[&class], &ResolveCx::default(), &parent);
    assert_close(style.font_size, 30.0);
}

#[test]
fn em_and_rem_lengths_scale_with_final_font_size_and_rem_px() {
    assert_close(style("text-[20px] tracking-wide").letter_spacing, 0.5);
    assert_close(style("tracking-wide text-[20px]").letter_spacing, 0.5);
    assert_close(style("text-[20px] tracking-[0.1em]").letter_spacing, 2.0);
    assert_close(style("tracking-[2px] text-[20px]").letter_spacing, 2.0);

    let scaled = ResolveCx {
        rem_px: 20.0,
        ..ResolveCx::default()
    };
    let scaled_style = style_with("text-[2rem] tracking-[0.1em]", &scaled);
    assert_close(scaled_style.font_size, 40.0);
    assert_close(scaled_style.letter_spacing, 4.0);

    match style_with("leading-7", &scaled).line_height {
        LineHeight::Px(value) => assert_close(value, 35.0),
        other => panic!("expected pixel line height, got {other:?}"),
    }
    match style("leading-7").line_height {
        LineHeight::Px(value) => assert_close(value, 28.0),
        other => panic!("expected pixel line height, got {other:?}"),
    }
    match style_with("text-lg/7", &scaled).line_height {
        LineHeight::Px(value) => assert_close(value, 35.0),
        other => panic!("expected pixel line height, got {other:?}"),
    }

    let widths = style_with(
        "border-[0.125rem] ring-[0.25rem] ring-offset-[0.5rem] outline-[0.25rem] outline-offset-[0.5rem] blur-[0.5rem] backdrop-blur-[0.25rem]",
        &scaled,
    );
    assert_close(widths.border_top_width, 2.5);
    assert_close(widths.ring_width, 5.0);
    assert_close(widths.ring_offset, 10.0);
    assert_close(widths.outline_width, 5.0);
    assert_close(widths.outline_offset, 10.0);
    assert_close(widths.blur, 10.0);
    assert_close(widths.backdrop_blur, 5.0);
    assert_close(
        style_with("border-2 ring-2 outline-2", &scaled).border_top_width,
        2.0,
    );
}

#[test]
fn own_foreground_is_told_apart_from_an_equal_inherited_one() {
    let theme = Theme::default();
    let white = parse_class("text-white", &theme).expect("class");
    let cx = ResolveCx::default();
    let parent = resolve(&[&white], &cx, &ComputedStyle::default());
    assert!(parent.has_own_foreground);

    let inheriting = resolve(&[], &cx, &parent);
    let own = resolve(&[&white], &cx, &parent);
    assert_eq!(inheriting.foreground, own.foreground);
    assert!(!inheriting.has_own_foreground);
    assert!(own.has_own_foreground);
}

#[test]
fn own_user_select_is_distinguished_from_inherited() {
    let select = parse("select-text");
    let cx = ResolveCx::default();
    let parent = resolve(&[&select], &cx, &ComputedStyle::default());
    assert!(parent.has_own_user_select);

    let inheriting = resolve(&[], &cx, &parent);
    let own = resolve(&[&select], &cx, &parent);
    assert_eq!(inheriting.user_select, own.user_select);
    assert!(!inheriting.has_own_user_select);
    assert!(own.has_own_user_select);
}

#[test]
fn text_overflow_and_line_clamp_are_not_inherited() {
    let parent_class = parse("truncate line-clamp-2 text-center");
    let parent = resolve(
        &[&parent_class],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(parent.text_overflow, TextOverflow::Ellipsis);
    assert_eq!(parent.line_clamp, Some(2));
    let child = resolve(&[], &ResolveCx::default(), &parent);
    assert_eq!(child.text_overflow, TextOverflow::Clip);
    assert_eq!(child.line_clamp, None);
    assert_eq!(child.text_align, TextAlign::Center);
}

#[test]
fn transition_utilities_imply_default_duration_and_easing() {
    let default_transition = style("transition-colors");
    assert_close(default_transition.transition.duration_ms, 150.0);
    assert_exact_easing(default_transition.transition.easing, [0.4, 0.0, 0.2, 1.0]);
    assert_close(
        style("duration-300 transition-colors")
            .transition
            .duration_ms,
        300.0,
    );
    assert_close(
        style("transition-colors duration-300")
            .transition
            .duration_ms,
        300.0,
    );
    let eased = style("ease-linear transition-colors");
    assert_eq!(eased.transition.easing, Easing::Linear);
    assert_close(eased.transition.duration_ms, 150.0);
    let explicit = style("transition-colors duration-300 ease-out");
    assert_close(explicit.transition.duration_ms, 300.0);
    assert_eq!(explicit.transition.easing, Easing::EaseOut);
    let none = style("transition-none");
    assert!(none.transition.properties.is_empty());
    assert_close(none.transition.duration_ms, 0.0);
    assert_eq!(none.transition.easing, Easing::Linear);
}

#[test]
fn transition_arbitrary_property_lists_are_supported() {
    let colors_shadow = style("transition-[color,box-shadow]");
    assert!(
        colors_shadow
            .transition
            .properties
            .contains(TransitionProperties::COLOR)
    );
    assert!(
        colors_shadow
            .transition
            .properties
            .contains(TransitionProperties::SHADOW)
    );
    assert!(
        !colors_shadow
            .transition
            .properties
            .contains(TransitionProperties::OPACITY)
    );
    assert!(
        !colors_shadow
            .transition
            .properties
            .contains(TransitionProperties::TRANSFORM)
    );
    assert_close(colors_shadow.transition.duration_ms, 150.0);
    assert_exact_easing(colors_shadow.transition.easing, [0.4, 0.0, 0.2, 1.0]);

    let color_variants = style("transition-[background-color,border-color]");
    assert!(
        color_variants
            .transition
            .properties
            .contains(TransitionProperties::COLOR)
    );
    assert!(
        !color_variants
            .transition
            .properties
            .contains(TransitionProperties::SHADOW)
    );

    let transforms = style("transition-[transform,translate,scale,rotate]");
    assert!(
        transforms
            .transition
            .properties
            .contains(TransitionProperties::TRANSFORM)
    );
    let all = style("transition-[all]");
    assert!(
        all.transition
            .properties
            .contains(TransitionProperties::SHADOW)
    );
    assert!(
        all.transition
            .properties
            .contains(TransitionProperties::TRANSFORM)
    );

    let diagnostics = parse_class("transition-[width]", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert!(diagnostics[0].message.contains("width"));
    assert_eq!(
        diagnostics[0].suggestion.as_deref(),
        Some("transition-[color,box-shadow]")
    );
    let diagnostics = parse_class("transition-[]", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
}

#[test]
fn unsupported_border_side_colors_and_ring_offset_colors_are_explained() {
    let diagnostics = parse_class("border-t-primary", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert!(diagnostics[0].message.contains("not supported"));
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("border-primary"));

    let diagnostics = parse_class("border-l-transparent", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert!(diagnostics[0].message.contains("not supported"));
    assert_eq!(
        diagnostics[0].suggestion.as_deref(),
        Some("border-transparent")
    );

    let diagnostics = parse_class("border-t-[#fff]", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert!(diagnostics[0].message.contains("not supported"));
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("border-[#fff]"));

    let diagnostics = parse_class("ring-offset-red-500", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert!(diagnostics[0].message.contains("not supported"));
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("ring-offset-2"));

    let diagnostics = parse_class("ring-offset-[#fff]", &Theme::default()).unwrap_err();
    assert_eq!(diagnostics[0].code, RUI1004_INVALID_VALUE);
    assert!(diagnostics[0].message.contains("not supported"));
    assert_eq!(diagnostics[0].suggestion.as_deref(), Some("ring-offset-2"));

    assert_close(style("ring-offset-2").ring_offset, 2.0);
    assert_close(style("border-t-2").border_top_width, 2.0);
    assert_close(style("border-l-[0.25rem]").border_left_width, 4.0);
}

#[test]
fn const_construction_remains_available() {
    const CLEAR: Prop = Prop::ClearAnimation;
    const CLEAR_CLASS: Class = Class::from_static(
        "animate-none",
        &[rui_style::StyleDecl::new(
            rui_style::Condition::Always,
            CLEAR,
        )],
    );
    let style = resolve(
        &[&CLEAR_CLASS],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(style.animation, None);
    assert_eq!(CLEAR_CLASS.source(), "animate-none");
}

#[test]
fn parser_never_panics_on_arbitrary_input() {
    let theme = Theme::default();
    let fixed_inputs = [
        "",
        " ",
        "\t\n",
        "-",
        "--",
        "-p-4",
        "hover:",
        "::",
        ":",
        "[",
        "]",
        "[]",
        "bg-[",
        "bg-[]",
        "bg-[#]",
        "bg-[/",
        "bg-primary/",
        "bg-primary/abc",
        "w-[",
        "w-[calc(100%-2rem)]",
        "w-[calc(]",
        "text-[",
        "text-/",
        "text-[]",
        "rounded-[",
        "grid-cols-[",
        "grid-cols-[200px_1fr",
        "grid-cols-[minmax(80px,auto)_1fr]",
        "grid-cols-[minmax(]",
        "data-[=]:opacity-50",
        "data-[state=open:opacity-50",
        "data-[state=open]:",
        "hover:hover:hover:bg-primary",
        "åñïçødé",
        "bg-åñïçødé",
        "\0",
        "line-clamp-99999999999999999999",
        "z-99999999999999999999",
        "translate-x-1/0",
    ];
    for input in fixed_inputs {
        let _ = parse_class(input, &theme);
    }
    let alphabet: Vec<char> = "abcxyz019-_:[]()/%.#,+ '\"!åπ".chars().collect();
    let mut state = 0x1234_5678_9abc_def0_u64;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    for _ in 0..4000 {
        let length = next() % 48;
        let mut input = String::with_capacity(length);
        for _ in 0..length {
            let index = next() % alphabet.len();
            input.push(alphabet[index]);
        }
        let _ = parse_class(&input, &theme);
    }
}

#[test]
fn enter_and_exit_utilities_build_the_animation_from_their_values() {
    let enter = style("animate-in fade-in-0 zoom-in-95 slide-in-from-top-2");
    let animation = enter.animation.expect("animation");
    assert_eq!(animation.name, "enter");
    assert_close(animation.duration_ms, 150.0);
    let stops = enter.animation_keyframes.expect("keyframes").stops;
    assert_eq!(stops.len(), 1, "the other end is the resting style");
    assert_close(stops[0].offset, 0.0);
    assert_eq!(stops[0].opacity, Some(0.0));
    let transform = stops[0].transform.expect("transform");
    assert_close(transform.scale_x, 0.95);
    assert_close(transform.scale_y, 0.95);
    assert_eq!(transform.translate_y, Length::Px(-8.0));

    let exit = style("animate-out fade-out-0 slide-out-to-right duration-200 ease-linear");
    let animation = exit.animation.expect("animation");
    assert_eq!(animation.name, "exit");
    assert_close(animation.duration_ms, 200.0);
    assert_eq!(animation.easing, Easing::Linear);
    let stops = exit.animation_keyframes.expect("keyframes").stops;
    assert_close(stops[0].offset, 1.0);
    let transform = stops[0].transform.expect("transform");
    assert_eq!(transform.translate_x, Length::Percent(100.0));
}

#[test]
fn enter_and_exit_copy_explicit_delay() {
    let enter = style("animate-in fade-in-0 delay-300");
    let animation = enter.animation.expect("animation");
    assert_close(animation.delay_ms, 300.0);

    let exit = style("animate-out fade-out-0 delay-150 duration-200");
    let animation = exit.animation.expect("animation");
    assert_close(animation.delay_ms, 150.0);
    assert_close(animation.duration_ms, 200.0);

    // Without an explicit delay, the animation keeps its own delay of 0.
    let no_delay = style("animate-in fade-in-0");
    let animation = no_delay.animation.expect("animation");
    assert_close(animation.delay_ms, 0.0);

    // Other animations are not affected by delay-*.
    let spin = style("animate-spin delay-300");
    let animation = spin.animation.expect("animation");
    assert_close(animation.delay_ms, 0.0);
}

#[test]
fn enter_and_exit_values_need_the_animation_utility() {
    let idle = style("fade-in-0 zoom-in-95");
    assert_eq!(idle.animation, None);
    assert!(idle.animation_keyframes.is_none());
    assert!(parse_class("slide-in-from-top-nope", &Theme::default()).is_err());
}

// --- Spring easing classes and theme tokens ---

#[test]
fn ease_spring_class_uses_default_spring() {
    let eased = style("ease-spring transition-opacity");
    assert_eq!(
        eased.transition.easing,
        Easing::Spring(Spring::new(170.0, 26.0, 1.0))
    );
}

#[test]
fn ease_spring_bracket_parses_parameters() {
    let eased = style("ease-[spring(300,30,1)] transition-opacity");
    assert_eq!(
        eased.transition.easing,
        Easing::Spring(Spring::new(300.0, 30.0, 1.0))
    );
}

#[test]
fn ease_spring_rejects_invalid_parameters() {
    for input in [
        "ease-[spring(0,26,1)]",
        "ease-[spring(170,-26,1)]",
        "ease-[spring(170,26,0)]",
        "ease-[spring(170,26)]",
        "ease-[spring(170,26,1,2)]",
        "ease-[spring(a,b,c)]",
    ] {
        assert!(
            parse_class(input, &Theme::default()).is_err(),
            "`{input}` must be rejected"
        );
    }
}

#[test]
fn theme_ease_token_accepts_spring() {
    let mut theme = Theme::default();
    theme.ease.insert(
        "snappy".to_string(),
        Easing::Spring(Spring::new(300.0, 30.0, 1.0)),
    );
    let class = parse_class("ease-snappy transition-opacity", &theme).expect("ease-snappy parses");
    let style = resolve(&[&class], &ResolveCx::default(), &ComputedStyle::default());
    assert_eq!(
        style.transition.easing,
        Easing::Spring(Spring::new(300.0, 30.0, 1.0))
    );
}

#[test]
fn theme_toml_parses_spring_ease() {
    let theme = Theme::from_toml("[ease]\nsnappy = \"spring(300,30,1)\"\n").expect("theme parses");
    assert_eq!(
        theme.get_ease("snappy"),
        Some(Easing::Spring(Spring::new(300.0, 30.0, 1.0)))
    );
    assert!(Theme::from_toml("[ease]\nbad = \"spring(0,30,1)\"\n").is_err());
}

#[test]
fn spring_easing_samples_unit_curve() {
    let easing = Easing::Spring(Spring::default());
    assert_eq!(easing.sample(0.0), 0.0);
    assert_eq!(easing.sample(1.0), 1.0);
    let mid = easing.sample(0.5);
    assert!(mid > 0.0 && mid < 1.5, "unit spring mid value: {mid}");
}

#[test]
fn transition_layout_class_opts_into_layout_motion() {
    let style = style("transition-layout duration-100");
    assert!(
        style
            .transition
            .properties
            .contains(TransitionProperties::LAYOUT)
    );
    // The opt-in is exclusive: no style property flags come along.
    assert!(
        !style
            .transition
            .properties
            .contains(TransitionProperties::OPACITY)
    );
    assert!(
        !style
            .transition
            .properties
            .contains(TransitionProperties::COLOR)
    );
}

#[test]
fn transition_layout_combines_in_arbitrary_lists() {
    let style = style("transition-[layout,opacity] duration-100");
    assert!(
        style
            .transition
            .properties
            .contains(TransitionProperties::LAYOUT)
    );
    assert!(
        style
            .transition
            .properties
            .contains(TransitionProperties::OPACITY)
    );
}

#[test]
fn transition_and_transition_all_exclude_layout() {
    for source in ["transition", "transition-all"] {
        let style = style(source);
        assert!(
            !style
                .transition
                .properties
                .contains(TransitionProperties::LAYOUT),
            "{source} must not include layout"
        );
    }
}

#[test]
fn exit_variant_applies_only_while_exiting() {
    let class = parse("exit:opacity-0");
    let resting = resolve(&[&class], &ResolveCx::default(), &ComputedStyle::default());
    assert_eq!(resting.opacity, 1.0, "exit: classes rest unused");
    let cx = ResolveCx {
        states: States {
            exiting: true,
            ..States::default()
        },
        ..ResolveCx::default()
    };
    let exiting = resolve(&[&class], &cx, &ComputedStyle::default());
    assert_eq!(exiting.opacity, 0.0, "exit: classes apply while exiting");
}

#[test]
fn exit_variant_combines_with_stacked_prefixes() {
    let class = parse("dark:exit:opacity-0");
    let cx = ResolveCx {
        states: States {
            exiting: true,
            ..States::default()
        },
        dark: true,
        ..ResolveCx::default()
    };
    let style = resolve(&[&class], &cx, &ComputedStyle::default());
    assert_eq!(style.opacity, 0.0);
    let no_dark = ResolveCx {
        states: States {
            exiting: true,
            ..States::default()
        },
        ..ResolveCx::default()
    };
    let style = resolve(&[&class], &no_dark, &ComputedStyle::default());
    assert_eq!(style.opacity, 1.0, "dark:exit: needs both conditions");
}
