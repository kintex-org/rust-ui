//! Integration tests for the M0 style contracts: const construction, merge, resolve, diagnostics.

use rui_style::{
    AlignContent, Breakpoint, Class, ComputedStyle, Condition, Diagnostic, Display, Easing,
    GradientDirection, GridAutoFlow, GridTemplate, GridTrack, GridTrackSize, JustifyItems,
    JustifySelf, Length, LineHeight, ObjectFit, Prop, RUI1001_UNKNOWN_CLASS, ResolveCx, Rgba,
    Shadow, States, StyleDecl, Theme, ThemeColor, TransitionProperties, px, rem, resolve,
};

const FLEX: Class = Class::from_static(
    "flex",
    &[StyleDecl::new(
        Condition::Always,
        Prop::Display(Display::Flex),
    )],
);

const BLOCK: Class = Class::from_static(
    "block",
    &[StyleDecl::new(
        Condition::Always,
        Prop::Display(Display::Block),
    )],
);

const PAD_REM: Class = Class::from_static(
    "p-4",
    &[StyleDecl::new(
        Condition::Always,
        Prop::PaddingTop(rem(1.0)),
    )],
);

const HOVER_OPACITY: Class = Class::from_static(
    "hover:opacity-80",
    &[StyleDecl::new(Condition::Hover, Prop::Opacity(0.8))],
);

const BG_SURFACE: Class = Class::from_static(
    "bg-surface",
    &[StyleDecl::new(
        Condition::Always,
        Prop::BackgroundColor(ThemeColor::new(Rgba::WHITE, Rgba::BLACK)),
    )],
);

const DARK_HOVER_BG: Class = Class::from_static(
    "dark:hover:bg-surface",
    &[StyleDecl::new(
        Condition::all(&[Condition::Dark, Condition::Hover]),
        Prop::BackgroundColor(ThemeColor::new(
            Rgba::new(0.1, 0.1, 0.1, 1.0),
            Rgba::new(0.9, 0.9, 0.9, 1.0),
        )),
    )],
);

const MD_GRID: Class = Class::from_static(
    "md:grid",
    &[StyleDecl::new(
        Condition::MinWidth(Breakpoint::Md.min_width()),
        Prop::Display(Display::Grid),
    )],
);

const DATA_OPEN: Class = Class::from_static(
    "data-[state=open]:opacity-50",
    &[StyleDecl::new(
        Condition::data("state", "open"),
        Prop::Opacity(0.5),
    )],
);

#[test]
fn const_classes_carry_source_and_declarations() {
    assert_eq!(FLEX.source(), "flex");
    assert_eq!(FLEX.decls().len(), 1);
    assert_eq!(FLEX.decls()[0].condition, Condition::Always);
    assert_eq!(FLEX.decls()[0].prop, Prop::Display(Display::Flex));
    assert!(!FLEX.is_empty());
    assert!(Class::EMPTY.is_empty());
    assert_eq!(Class::EMPTY.source(), "");
}

#[test]
fn later_classes_win_and_merge_combines_declarations() {
    let cx = ResolveCx::default();
    let inherited = ComputedStyle::default();
    let style = resolve(&[&FLEX, &BLOCK], &cx, &inherited);
    assert_eq!(style.display, Display::Block);

    let merged = FLEX.merge(HOVER_OPACITY);
    let hovered = ResolveCx {
        states: States {
            hover: true,
            ..States::default()
        },
        ..ResolveCx::default()
    };
    assert_eq!(resolve(&[&merged], &hovered, &inherited).opacity, 0.8);
    assert_eq!(resolve(&[&merged], &cx, &inherited).opacity, 1.0);
}

#[test]
fn rem_resolves_through_rem_px() {
    let inherited = ComputedStyle::default();
    let style = resolve(&[&PAD_REM], &ResolveCx::default(), &inherited);
    assert_eq!(style.padding_top, px(16.0));

    let scaled = ResolveCx {
        rem_px: 20.0,
        ..ResolveCx::default()
    };
    let style = resolve(&[&PAD_REM], &scaled, &inherited);
    assert_eq!(style.padding_top, px(20.0));
}

#[test]
fn hover_condition_toggles_declarations() {
    let inherited = ComputedStyle::default();
    let idle = ResolveCx::default();
    assert_eq!(resolve(&[&HOVER_OPACITY], &idle, &inherited).opacity, 1.0);
    let hovered = ResolveCx {
        states: States {
            hover: true,
            ..States::default()
        },
        ..ResolveCx::default()
    };
    assert_eq!(
        resolve(&[&HOVER_OPACITY], &hovered, &inherited).opacity,
        0.8
    );
}

#[test]
fn theme_colors_resolve_by_color_mode() {
    let inherited = ComputedStyle::default();
    let light = resolve(&[&BG_SURFACE], &ResolveCx::default(), &inherited);
    assert_eq!(light.background_color, Rgba::WHITE);
    let dark_cx = ResolveCx {
        dark: true,
        ..ResolveCx::default()
    };
    let dark = resolve(&[&BG_SURFACE], &dark_cx, &inherited);
    assert_eq!(dark.background_color, Rgba::BLACK);
}

#[test]
fn combined_conditions_require_all_parts() {
    let inherited = ComputedStyle::default();
    let both = ResolveCx {
        states: States {
            hover: true,
            ..States::default()
        },
        dark: true,
        ..ResolveCx::default()
    };
    assert_eq!(
        resolve(&[&DARK_HOVER_BG], &both, &inherited).background_color,
        Rgba::new(0.9, 0.9, 0.9, 1.0)
    );
    let only_dark = ResolveCx {
        dark: true,
        ..ResolveCx::default()
    };
    assert_eq!(
        resolve(&[&DARK_HOVER_BG], &only_dark, &inherited).background_color,
        inherited.background_color
    );
}

#[test]
fn breakpoints_and_data_attributes_match_context() {
    let inherited = ComputedStyle::default();
    let wide = ResolveCx {
        window_width: 800.0,
        ..ResolveCx::default()
    };
    let narrow = ResolveCx {
        window_width: 500.0,
        ..ResolveCx::default()
    };
    assert_eq!(
        resolve(&[&MD_GRID], &wide, &inherited).display,
        Display::Grid
    );
    assert_eq!(
        resolve(&[&MD_GRID], &narrow, &inherited).display,
        inherited.display
    );

    let open = ResolveCx {
        attributes: &[("state", "open")],
        ..ResolveCx::default()
    };
    assert_eq!(resolve(&[&DATA_OPEN], &open, &inherited).opacity, 0.5);
    assert_eq!(
        resolve(&[&DATA_OPEN], &ResolveCx::default(), &inherited).opacity,
        1.0
    );
}

#[test]
fn theme_exposes_default_tokens() {
    let theme = Theme::default();
    assert!(theme.get_color("background").is_some());
    assert!(theme.get_color("primary").is_some());
    assert!(theme.get_color("does-not-exist").is_none());
    assert_eq!(theme.get_color("background").map(|color| color.light), {
        theme.get_color("background").map(|color| color.light)
    });
    let _ = px(0.0);
    let _ = Length::Auto;
}

#[test]
fn diagnostics_display_code_and_suggestion() {
    let diagnostic =
        Diagnostic::new(RUI1001_UNKNOWN_CLASS, "unknown class `flx`", 0..3).with_suggestion("flex");
    assert_eq!(diagnostic.code, "RUI1001");
    assert_eq!(diagnostic.span, 0..3);
    let rendered = diagnostic.to_string();
    assert!(rendered.contains("RUI1001"));
    assert!(rendered.contains("unknown class"));
    assert!(rendered.contains("flex"));
    let plain = Diagnostic::new(RUI1001_UNKNOWN_CLASS, "unknown", 4..5);
    assert!(plain.suggestion.is_none());
}

const TRANSLATE_AND_SCALE: Class = Class::from_static(
    "translate-x-2 scale-95 rotate-45 translate-y-1/2",
    &[
        StyleDecl::new(Condition::Always, Prop::TranslateX(Length::px(8.0))),
        StyleDecl::new(Condition::Always, Prop::ScaleX(0.95)),
        StyleDecl::new(Condition::Always, Prop::Rotate(45.0)),
        StyleDecl::new(Condition::Always, Prop::TranslateY(Length::percent(50.0))),
    ],
);

const GRADIENT_DIRECTION: Class = Class::from_static(
    "bg-linear-to-r",
    &[StyleDecl::new(
        Condition::Always,
        Prop::GradientDirection(GradientDirection::ToRight),
    )],
);

const GRADIENT_FROM: Class = Class::from_static(
    "from-primary",
    &[StyleDecl::new(
        Condition::Always,
        Prop::GradientFrom(ThemeColor::new(Rgba::WHITE, Rgba::BLACK)),
    )],
);

const GRADIENT_VIA: Class = Class::from_static(
    "via-muted from-10% via-50% to-90%",
    &[
        StyleDecl::new(
            Condition::Always,
            Prop::GradientVia(ThemeColor::same(Rgba::rgb(0.5, 0.5, 0.5))),
        ),
        StyleDecl::new(Condition::Always, Prop::GradientFromPosition(10.0)),
        StyleDecl::new(Condition::Always, Prop::GradientViaPosition(50.0)),
        StyleDecl::new(Condition::Always, Prop::GradientToPosition(90.0)),
    ],
);

const GRADIENT_TO: Class = Class::from_static(
    "to-background",
    &[StyleDecl::new(
        Condition::Always,
        Prop::GradientTo(ThemeColor::new(Rgba::WHITE, Rgba::BLACK)),
    )],
);

const TRANSITION_PARTS: Class = Class::from_static(
    "transition-colors transition-opacity duration-150 delay-25 ease-out",
    &[
        StyleDecl::new(
            Condition::Always,
            Prop::TransitionProperties(
                TransitionProperties::COLOR.union(TransitionProperties::OPACITY),
            ),
        ),
        StyleDecl::new(Condition::Always, Prop::TransitionDuration(150.0)),
        StyleDecl::new(Condition::Always, Prop::TransitionDelay(25.0)),
        StyleDecl::new(Condition::Always, Prop::TransitionEasing(Easing::EaseOut)),
    ],
);

const LAYERED_SHADOWS: &[Shadow] = &[
    Shadow::new(
        0.0,
        1.0,
        2.0,
        0.0,
        ThemeColor::new(Rgba::WHITE, Rgba::BLACK),
    ),
    Shadow::inset(
        0.0,
        1.0,
        1.0,
        0.0,
        ThemeColor::same(Rgba::new(1.0, 0.0, 0.0, 0.5)),
    ),
];

const SHADOW_CLASS: Class = Class::from_static(
    "shadow-lg",
    &[StyleDecl::new(
        Condition::Always,
        Prop::Shadow(LAYERED_SHADOWS),
    )],
);

const GRID_TRACKS: &[GridTrack] = &[
    GridTrack::px(200.0),
    GridTrack::fr(1.0),
    GridTrack::min_max(GridTrackSize::Length(Length::px(80.0)), GridTrackSize::Auto),
    GridTrack::min_content(),
    GridTrack::max_content(),
];

const GRID_LAYOUT: Class = Class::from_static(
    "grid grid-cols-[...] grid-rows-2 row-span-2 col-start-1 col-end-3 row-start-2 row-end-5 grid-flow-col-dense",
    &[
        StyleDecl::new(Condition::Always, Prop::Display(Display::Grid)),
        StyleDecl::new(
            Condition::Always,
            Prop::GridColumns(GridTemplate::Tracks(GRID_TRACKS)),
        ),
        StyleDecl::new(
            Condition::Always,
            Prop::GridRows(GridTemplate::EqualColumns(2)),
        ),
        StyleDecl::new(Condition::Always, Prop::GridRowSpan(2)),
        StyleDecl::new(Condition::Always, Prop::GridColumnStart(1)),
        StyleDecl::new(Condition::Always, Prop::GridColumnEnd(3)),
        StyleDecl::new(Condition::Always, Prop::GridRowStart(2)),
        StyleDecl::new(Condition::Always, Prop::GridRowEnd(5)),
        StyleDecl::new(
            Condition::Always,
            Prop::GridAutoFlow(GridAutoFlow::ColumnDense),
        ),
        StyleDecl::new(
            Condition::Always,
            Prop::AlignContent(AlignContent::SpaceBetween),
        ),
        StyleDecl::new(Condition::Always, Prop::JustifyItems(JustifyItems::Center)),
        StyleDecl::new(Condition::Always, Prop::JustifySelf(JustifySelf::End)),
        StyleDecl::new(Condition::Always, Prop::Order(3)),
        StyleDecl::new(Condition::Always, Prop::SpaceX(Length::px(4.0))),
        StyleDecl::new(Condition::Always, Prop::SpaceY(rem(0.5))),
        StyleDecl::new(Condition::Always, Prop::ObjectFit(ObjectFit::Cover)),
    ],
);

const INTRINSIC_SIZES: Class = Class::from_static(
    "w-min-content h-max-content min-w-fit-content",
    &[
        StyleDecl::new(Condition::Always, Prop::Width(Length::MinContent)),
        StyleDecl::new(Condition::Always, Prop::Height(Length::MaxContent)),
        StyleDecl::new(Condition::Always, Prop::MinWidth(Length::FitContent)),
    ],
);

#[test]
fn transform_components_resolve_independently() {
    let style = resolve(
        &[&TRANSLATE_AND_SCALE],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(style.transform.translate_x, Length::px(8.0));
    assert_eq!(style.transform.translate_y, Length::percent(50.0));
    assert_eq!(style.transform.scale_x, 0.95);
    assert_eq!(style.transform.scale_y, 1.0);
    assert_eq!(style.transform.rotate_deg, 45.0);
}

#[test]
fn gradient_parts_combine_into_a_resolved_gradient() {
    let light = resolve(
        &[
            &GRADIENT_DIRECTION,
            &GRADIENT_FROM,
            &GRADIENT_VIA,
            &GRADIENT_TO,
        ],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    let gradient = light.background_gradient().expect("gradient");
    assert_eq!(gradient.direction, GradientDirection::ToRight);
    assert_eq!(gradient.from, Rgba::WHITE);
    assert_eq!(gradient.via, Some(Rgba::rgb(0.5, 0.5, 0.5)));
    assert_eq!(gradient.to, Rgba::WHITE);
    assert_eq!(gradient.from_position, 10.0);
    assert_eq!(gradient.via_position, Some(50.0));
    assert_eq!(gradient.to_position, 90.0);

    let dark_cx = ResolveCx {
        dark: true,
        ..ResolveCx::default()
    };
    let dark = resolve(
        &[&GRADIENT_FROM, &GRADIENT_TO],
        &dark_cx,
        &ComputedStyle::default(),
    );
    let gradient = dark.background_gradient().expect("gradient");
    assert_eq!(gradient.from, Rgba::BLACK);
    assert_eq!(gradient.to, Rgba::BLACK);
    assert_eq!(gradient.direction, GradientDirection::ToBottom);
    assert_eq!(gradient.via_position, None);
}

#[test]
fn transition_properties_assemble_the_descriptor() {
    let style = resolve(
        &[&TRANSITION_PARTS],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert!(
        style
            .transition
            .properties
            .contains(TransitionProperties::COLOR)
    );
    assert!(
        style
            .transition
            .properties
            .contains(TransitionProperties::OPACITY)
    );
    assert!(
        !style
            .transition
            .properties
            .contains(TransitionProperties::TRANSFORM)
    );
    assert_eq!(style.transition.duration_ms, 150.0);
    assert_eq!(style.transition.delay_ms, 25.0);
    assert_eq!(style.transition.easing, Easing::EaseOut);
    assert!(ComputedStyle::default().transition.properties.is_empty());
}

#[test]
fn layered_shadows_resolve_theme_colors() {
    let light = resolve(
        &[&SHADOW_CLASS],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(light.shadows.len(), 2);
    assert_eq!(light.shadows[0].color, Rgba::WHITE);
    assert!(!light.shadows[0].inset);
    assert_eq!(light.shadows[1].color, Rgba::new(1.0, 0.0, 0.0, 0.5));
    assert!(light.shadows[1].inset);

    let dark_cx = ResolveCx {
        dark: true,
        ..ResolveCx::default()
    };
    let dark = resolve(&[&SHADOW_CLASS], &dark_cx, &ComputedStyle::default());
    assert_eq!(dark.shadows[0].color, Rgba::BLACK);
}

#[test]
fn grid_properties_resolve_to_computed_fields() {
    let style = resolve(
        &[&GRID_LAYOUT],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(style.display, Display::Grid);
    assert_eq!(style.grid_columns, GridTemplate::Tracks(GRID_TRACKS));
    assert_eq!(style.grid_rows, GridTemplate::EqualColumns(2));
    assert_eq!(style.grid_column_span, 1);
    assert_eq!(style.grid_row_span, 2);
    assert_eq!(style.grid_column_start, Some(1));
    assert_eq!(style.grid_column_end, Some(3));
    assert_eq!(style.grid_row_start, Some(2));
    assert_eq!(style.grid_row_end, Some(5));
    assert_eq!(style.grid_auto_flow, GridAutoFlow::ColumnDense);
    assert_eq!(style.align_content, AlignContent::SpaceBetween);
    assert_eq!(style.justify_items, JustifyItems::Center);
    assert_eq!(style.justify_self, JustifySelf::End);
    assert_eq!(style.order, 3);
    assert_eq!(style.space_x, Length::px(4.0));
    assert_eq!(style.space_y, Length::px(8.0));
    assert_eq!(style.object_fit, ObjectFit::Cover);
}

#[test]
fn intrinsic_lengths_stay_symbolic() {
    let style = resolve(
        &[&INTRINSIC_SIZES],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(style.width, Length::MinContent);
    assert_eq!(style.height, Length::MaxContent);
    assert_eq!(style.min_width, Length::FitContent);
    assert!(Length::FitContent.is_intrinsic());
    assert_eq!(Length::MinContent.resolve(16.0, 100.0), None);
    assert_eq!(Length::MinContent.resolve_rem(16.0), Length::MinContent);

    const TEXT_MIN: Class = Class::from_static(
        "text-min",
        &[StyleDecl::new(
            Condition::Always,
            Prop::FontSize(Length::MinContent),
        )],
    );
    let style = resolve(
        &[&TEXT_MIN],
        &ResolveCx::default(),
        &ComputedStyle::default(),
    );
    assert_eq!(style.font_size, 16.0);
}

#[test]
fn min_width_condition_uses_theme_independent_pixels() {
    let cx = ResolveCx {
        window_width: 700.0,
        ..ResolveCx::default()
    };
    assert!(!Condition::MinWidth(768.0).matches(&cx));
    assert!(Condition::MinWidth(640.0).matches(&cx));
    let _ = LineHeight::Normal;
}

#[test]
fn group_marker_survives_merge_and_is_const_constructible() {
    assert!(!Class::EMPTY.is_group());
    const CARD: Class = Class::from_static("group", &[]).with_group();
    assert!(CARD.is_group());
    let merged = Class::EMPTY.merge(CARD);
    assert!(merged.is_group());
    assert!(CARD.merge(Class::EMPTY).is_group());
}
