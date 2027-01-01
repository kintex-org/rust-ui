//! `cargo rui theme import <file.css>` — takes over a web theme.

use std::collections::BTreeMap;
use std::path::Path;

use rui_style::{Animation, Easing, Length, LineHeight, Rgba, Shadow, Spring, Theme};

use crate::error::{Error, codes};
use crate::json::Json;
use crate::project;
use crate::registry;
use crate::toml_edit;
use crate::{CommandOutput, Context};

use super::{output_with_warnings, result_json};

/// Runs `theme import` for a CSS file.
///
/// Parses the CSS with `rui_style::import_css_theme` and merges the tokens
/// it changed relative to the built-in defaults into the project's
/// `theme.toml`. Existing tokens are kept untouched (comments and
/// formatting are preserved); only missing tokens are appended to their
/// namespace tables. Skipped CSS entries are reported as warnings on
/// stderr (and in the JSON document); a warning never fails the command.
/// With `ctx.is_dry_run()` nothing is written.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-theme-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// std::fs::create_dir_all(&dir).unwrap();
/// let ctx = cargo_rui::Context::new(&dir);
/// cargo_rui::commands::init(&ctx).unwrap();
/// let css = dir.join("theme.css");
/// std::fs::write(&css, ":root { --brand: #112233; }\n").unwrap();
/// let output = cargo_rui::commands::theme_import(&ctx, &css).unwrap();
/// assert_eq!(output.exit_code, 0);
/// let theme = std::fs::read_to_string(dir.join("theme.toml")).unwrap();
/// assert!(theme.contains("brand = \"#112233\""));
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn theme_import(ctx: &Context, css_path: &Path) -> Result<CommandOutput, Error> {
    let project = project::load_project(ctx.root())?;
    let theme_path = project.root.join("theme.toml");
    let mut theme_text = super::read_project_file(&theme_path, "run `cargo rui init` first")?;
    let css_absolute = if css_path.is_absolute() {
        css_path.to_path_buf()
    } else {
        ctx.root().join(css_path)
    };
    let css = registry::read_capped(&css_absolute, registry::MAX_LOCAL_BYTES)?;
    let imported = rui_style::import_css_theme(&css).map_err(|error| {
        Error::new(
            codes::THEME_IMPORT_FAILED,
            format!("cannot import {}: {error}", css_absolute.display()),
        )
    })?;

    let defaults = Theme::default();
    let theme = &imported.theme;
    let mut added: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut kept: Vec<String> = Vec::new();

    // Colors: light value into [color], differing dark value into [color.dark].
    for (name, color) in &theme.color {
        if defaults.color.get(name) == Some(color) {
            continue;
        }
        let light = rgba_hex(color.light);
        insert_token(
            &mut theme_text,
            "color",
            name,
            &format!("\"{light}\""),
            &mut added,
            &mut kept,
        )?;
        if color.dark != color.light {
            let dark = rgba_hex(color.dark);
            insert_token(
                &mut theme_text,
                "color.dark",
                name,
                &format!("\"{dark}\""),
                &mut added,
                &mut kept,
            )?;
        }
    }
    if theme.spacing_base != defaults.spacing_base
        && let Some(base) = length_str(theme.spacing_base)
    {
        insert_token(
            &mut theme_text,
            "spacing",
            "base",
            &format!("\"{base}\""),
            &mut added,
            &mut kept,
        )?;
    }
    for (name, value) in &theme.spacing {
        if defaults.spacing.get(name) == Some(value) {
            continue;
        }
        if let Some(value) = length_str(*value) {
            insert_token(
                &mut theme_text,
                "spacing",
                name,
                &format!("\"{value}\""),
                &mut added,
                &mut kept,
            )?;
        }
    }
    for (name, value) in &theme.radius {
        if defaults.radius.get(name) == Some(value) {
            continue;
        }
        if let Some(value) = length_str(*value) {
            insert_token(
                &mut theme_text,
                "radius",
                name,
                &format!("\"{value}\""),
                &mut added,
                &mut kept,
            )?;
        }
    }
    for (name, value) in &theme.font {
        if defaults.font.get(name) == Some(value) {
            continue;
        }
        insert_token(
            &mut theme_text,
            "font",
            name,
            &toml_string(value),
            &mut added,
            &mut kept,
        )?;
    }
    for (name, value) in &theme.text {
        if defaults.text.get(name) == Some(value) {
            continue;
        }
        let Some(size) = length_str(value.size) else {
            continue;
        };
        let raw = match &value.line_height {
            Some(line_height) => format!("\"{size}/{}\"", line_height_str(*line_height)),
            None => format!("\"{size}\""),
        };
        insert_token(&mut theme_text, "text", name, &raw, &mut added, &mut kept)?;
    }
    for (name, value) in &theme.shadow {
        if defaults.shadow.get(name) == Some(value) {
            continue;
        }
        insert_token(
            &mut theme_text,
            "shadow",
            name,
            &toml_string(&shadows_str(value)),
            &mut added,
            &mut kept,
        )?;
    }
    for (name, value) in &theme.breakpoint {
        if defaults.breakpoint.get(name) == Some(value) {
            continue;
        }
        insert_token(
            &mut theme_text,
            "breakpoint",
            name,
            &num(*value),
            &mut added,
            &mut kept,
        )?;
    }
    for (name, value) in &theme.ease {
        if defaults.ease.get(name) == Some(value) {
            continue;
        }
        insert_token(
            &mut theme_text,
            "ease",
            name,
            &toml_string(&easing_str(*value)),
            &mut added,
            &mut kept,
        )?;
    }
    for (name, value) in &theme.animate {
        if defaults.animate.get(name) == Some(value) {
            continue;
        }
        insert_token(
            &mut theme_text,
            "animate",
            name,
            &toml_string(&animation_str(value)),
            &mut added,
            &mut kept,
        )?;
    }

    if !ctx.is_dry_run() {
        let current = super::read_project_file(&theme_path, "")?;
        if current != theme_text {
            project::write_atomic(&theme_path, &theme_text)?;
        }
    }

    let added_total: usize = added.values().map(Vec::len).sum();
    let verb = if ctx.is_dry_run() {
        "would add"
    } else {
        "added"
    };
    let mut text = format!(
        "{verb} {added_total} token(s) from {}\n",
        css_absolute.display()
    );
    for (namespace, names) in &added {
        text.push_str(&format!("  [{namespace}] {}\n", names.join(", ")));
    }
    if !kept.is_empty() {
        text.push_str(&format!("kept existing tokens: {}\n", kept.join(", ")));
    }
    let mut warnings = String::new();
    for warning in &imported.warnings {
        warnings.push_str(&format!("warning: {warning}\n"));
    }
    let json = result_json(
        "theme import",
        vec![
            ("dry_run".to_string(), Json::Bool(ctx.is_dry_run())),
            (
                "added".to_string(),
                Json::object(
                    added
                        .iter()
                        .map(|(namespace, names)| {
                            (
                                namespace.clone(),
                                Json::array(names.iter().map(Json::string).collect()),
                            )
                        })
                        .collect(),
                ),
            ),
            (
                "kept".to_string(),
                Json::array(kept.iter().map(Json::string).collect()),
            ),
            (
                "warnings".to_string(),
                Json::array(
                    imported
                        .warnings
                        .iter()
                        .map(|warning| {
                            Json::object(vec![
                                ("name".to_string(), Json::string(&warning.name)),
                                ("reason".to_string(), Json::string(&warning.reason)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ],
    );
    Ok(output_with_warnings(0, text, json, warnings))
}

/// Inserts one token line unless the key already exists in the table.
fn insert_token(
    theme_text: &mut String,
    table: &str,
    name: &str,
    raw_value: &str,
    added: &mut BTreeMap<String, Vec<String>>,
    kept: &mut Vec<String>,
) -> Result<(), Error> {
    let (updated, outcome) = toml_edit::insert_value(theme_text, table, name, raw_value)?;
    match outcome {
        toml_edit::Insert::Added => {
            *theme_text = updated;
            added
                .entry(table.to_string())
                .or_default()
                .push(name.to_string());
        }
        toml_edit::Insert::AlreadyPresent => kept.push(format!("{table}/{name}")),
    }
    Ok(())
}

fn toml_string(value: &str) -> String {
    toml_edit::quote(value)
}

fn num(value: f32) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 9.0e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn rgba_hex(color: Rgba) -> String {
    let [r, g, b, a] = color.to_u8();
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn length_str(length: Length) -> Option<String> {
    match length {
        Length::Px(value) => Some(format!("{}px", num(value))),
        Length::Rem(value) => Some(format!("{}rem", num(value))),
        Length::Percent(value) => Some(format!("{}%", num(value))),
        _ => None,
    }
}

fn line_height_str(line_height: LineHeight) -> String {
    match line_height {
        LineHeight::Normal => "normal".to_string(),
        LineHeight::Multiplier(value) => num(value),
        LineHeight::Px(value) => format!("{}px", num(value)),
        LineHeight::Rem(value) => format!("{}rem", num(value)),
    }
}

fn easing_str(easing: Easing) -> String {
    match easing {
        Easing::Linear => "linear".to_string(),
        Easing::Ease => "ease".to_string(),
        Easing::EaseIn => "ease-in".to_string(),
        Easing::EaseOut => "ease-out".to_string(),
        Easing::EaseInOut => "ease-in-out".to_string(),
        Easing::CubicBezier([x1, y1, x2, y2]) => format!(
            "cubic-bezier({}, {}, {}, {})",
            num(x1),
            num(y1),
            num(x2),
            num(y2)
        ),
        Easing::Spring(Spring {
            stiffness,
            damping,
            mass,
        }) => format!(
            "spring({}, {}, {})",
            num(stiffness),
            num(damping),
            num(mass)
        ),
    }
}

fn shadows_str(shadows: &[Shadow]) -> String {
    shadows
        .iter()
        .map(|shadow| {
            format!(
                "{}{}px {}px {}px {}px {}",
                if shadow.inset { "inset " } else { "" },
                num(shadow.offset_x),
                num(shadow.offset_y),
                num(shadow.blur),
                num(shadow.spread),
                rgba_hex(shadow.color.light),
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn animation_str(animation: &Animation) -> String {
    let mut parts = vec![
        animation.name.to_string(),
        format!("{}ms", num(animation.duration_ms)),
    ];
    if animation.delay_ms > 0.0 {
        parts.push(format!("{}ms", num(animation.delay_ms)));
    }
    parts.push(easing_str(animation.easing));
    if animation.iterations.is_infinite() {
        parts.push("infinite".to_string());
    } else if animation.iterations != 1.0 {
        parts.push(num(animation.iterations));
    }
    parts.join(" ")
}
