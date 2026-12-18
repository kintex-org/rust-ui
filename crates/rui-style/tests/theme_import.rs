//! Regression tests for importing complete, realistic shadcn/ui globals.css files.

use rui_style::{Length, LineHeight, ThemeImport, import_css_theme};

const V4: &str = include_str!("fixtures/shadcn-v4-globals.css");
const V3: &str = include_str!("fixtures/shadcn-v3-globals.css");

fn warning_names(imported: &ThemeImport) -> Vec<&str> {
    imported
        .warnings
        .iter()
        .map(|warning| warning.name.as_str())
        .collect()
}

#[test]
fn imports_shadcn_v4_globals_with_oklch_and_inline_theme() {
    let imported = import_css_theme(V4).expect("valid shadcn v4 globals.css");
    let names = warning_names(&imported);
    for expected in [
        "--color-*",
        "--font-sans",
        "--font-mono",
        "--radius-bad",
        "--shadow-blur",
        "--shadow-color",
        "--shadow-opacity",
    ] {
        assert!(
            names.contains(&expected),
            "expected warning for {expected}, got {names:?}"
        );
    }
    for warning in &imported.warnings {
        assert!(
            !warning.reason.is_empty(),
            "warning for {} needs a reason",
            warning.name
        );
    }

    let theme = &imported.theme;
    let background = theme.get_color("background").expect("background");
    assert_eq!(background.light.to_u8(), [255, 255, 255, 255]);
    assert!(
        background.dark.to_u8()[0] < 40,
        "dark background should be dark: {:?}",
        background.dark.to_u8()
    );
    let primary = theme.get_color("primary").expect("primary");
    assert!(
        primary.light.to_u8()[0] < 80,
        "light primary should be dark: {:?}",
        primary.light.to_u8()
    );
    assert!(
        primary.dark.to_u8()[0] > 220,
        "dark primary should be light: {:?}",
        primary.dark.to_u8()
    );
    assert!(theme.get_color("chart-3").is_some());
    assert!(theme.get_color("sidebar-ring").is_some());
    assert_eq!(theme.get_radius("lg"), Some(Length::rem(0.625)));
    assert_eq!(theme.get_radius("sm"), Some(Length::px(6.0)));
    assert_eq!(theme.get_radius("md"), Some(Length::px(8.0)));
    assert_eq!(theme.get_radius("xl"), Some(Length::px(14.0)));
    assert_eq!(theme.get_radius("2xl"), Some(Length::px(18.0)));
    let text = theme.get_text("sm").expect("text-sm");
    assert_eq!(text.size, Length::rem(0.875));
    match text.line_height {
        Some(LineHeight::Multiplier(value)) => {
            assert!(
                (value - 1.25 / 0.875).abs() < 1.0e-4,
                "expected multiplier ~1.4286, got {value}"
            );
        }
        other => panic!("expected multiplier line height, got {other:?}"),
    }
    let shadow = theme.get_shadow("sm").expect("shadow-sm");
    assert_eq!(shadow.len(), 1);
    assert_eq!(shadow[0].blur, 2.0);
    let animation = theme.get_animate("accordion-down").expect("accordion-down");
    assert_eq!(animation.duration_ms, 200.0);
    let animation_up = theme.get_animate("accordion-up").expect("accordion-up");
    assert_eq!(animation_up.duration_ms, 200.0);
}

#[test]
fn imports_shadcn_v3_globals_with_bare_hsl_inside_layer() {
    let imported = import_css_theme(V3).expect("valid shadcn v3 globals.css");
    assert!(
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        imported.warnings
    );
    let theme = &imported.theme;
    let background = theme.get_color("background").expect("background");
    assert_eq!(background.light.to_u8(), [255, 255, 255, 255]);
    assert!(
        background.dark.to_u8()[0] < 80,
        "dark background should be dark: {:?}",
        background.dark.to_u8()
    );
    let primary = theme.get_color("primary").expect("primary");
    assert!(
        primary.light.to_u8()[0] < 80,
        "light primary should be dark: {:?}",
        primary.light.to_u8()
    );
    assert!(
        primary.dark.to_u8()[0] > 220,
        "dark primary should be light: {:?}",
        primary.dark.to_u8()
    );
    assert_ne!(background.light, background.dark);
    assert!(theme.get_color("muted-foreground").is_some());
    assert!(theme.get_color("chart-5").is_some());
    assert_eq!(theme.get_radius("lg"), Some(Length::px(8.0)));
}
