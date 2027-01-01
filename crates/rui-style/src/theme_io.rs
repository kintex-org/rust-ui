//! Loading themes from `theme.toml` and importing web CSS themes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use crate::color::{Rgba, ThemeColor};
use crate::computed::ResolvedShadow;
use crate::intern::{intern_keyframe_stops, intern_resolved_shadows, intern_shadows, intern_str};
use crate::length::Length;
use crate::prop::{Animation, Easing, LineHeight, Shadow, Spring};
use crate::theme::{
    FontSizeToken, Theme, ThemeKeyframeStop, ThemeKeyframeTransform, ThemeKeyframes,
};

/// Error returned while loading or importing a theme.
///
/// # Example
///
/// ```rust
/// use rui_style::Theme;
///
/// let error = Theme::from_toml("[color]\nprimary = \"not-a-color\"\n")
///     .expect_err("invalid color");
/// assert!(error.to_string().contains("primary"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeError {
    /// Human-readable explanation of the problem.
    pub message: String,
}

impl ThemeError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ThemeError {}

/// A non-fatal problem encountered while importing a CSS theme.
///
/// Entries that cannot be represented in `Theme` are skipped and reported with
/// the custom property `name` and a human-readable `reason`.
///
/// # Example
///
/// ```rust
/// use rui_style::import_css_theme;
///
/// let imported = import_css_theme("@theme { --radius-x: 12; }").expect("valid css");
/// let warning = &imported.warnings[0];
/// assert_eq!(warning.name, "--radius-x");
/// assert!(!warning.reason.is_empty());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeWarning {
    /// Custom property name that was skipped, for example `--color-brand`.
    pub name: String,
    /// Why the entry was skipped.
    pub reason: String,
}

impl fmt::Display for ThemeWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.reason)
    }
}

/// Result of importing a CSS theme, including skipped entries.
///
/// # Example
///
/// ```rust
/// use rui_style::import_css_theme;
///
/// let imported = import_css_theme(":root { --brand: #112233; }").expect("valid css");
/// assert!(imported.warnings.is_empty());
/// assert!(imported.theme.get_color("brand").is_some());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeImport {
    /// Imported theme built on top of the built-in defaults.
    pub theme: Theme,
    /// Non-fatal warnings for skipped custom properties.
    pub warnings: Vec<ThemeWarning>,
}

impl Theme {
    /// Loads a theme from a TOML string, overlaying the built-in default theme.
    ///
    /// Supported namespaces are `[spacing]` (with the special key `base`),
    /// `[color]` with `[color.dark]`, `[radius]`, `[font]`, `[text]`,
    /// `[shadow]`, `[breakpoint]`, `[ease]`, `[animate]`, and `[keyframes]`.
    /// Keyframe stops use selectors such as `"0%"`, `"50%"`, `"from"`, and
    /// `"to"`; the properties are `opacity`, `transform`, `translate`,
    /// `scale`, `rotate`, the colour properties `background-color`, `color`,
    /// `border-color`, `outline-color`, `ring-color`, `box-shadow`, and
    /// `animation-timing-function` (or `easing`). Colors accept oklch, hex,
    /// rgb, and hsl notation.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::{Length, Theme};
    ///
    /// let theme = Theme::from_toml(
    ///     r##"
    ///     [spacing]
    ///     base = "8px"
    ///     card = "20px"
    ///
    ///     [color]
    ///     brand = "#112233"
    ///
    ///     [color.dark]
    ///     brand = "oklch(0.8 0.1 250)"
    ///
    ///     [radius]
    ///     card = "10px"
    ///     "##,
    /// )
    /// .expect("valid theme");
    /// assert_eq!(theme.spacing_base, Length::px(8.0));
    /// assert_eq!(theme.get_spacing("card"), Some(Length::px(20.0)));
    /// assert_eq!(theme.get_radius("card"), Some(Length::px(10.0)));
    /// assert_eq!(theme.get_color("brand").expect("brand").light.to_u8(), [17, 34, 51, 255]);
    /// assert!(theme.get_color("brand").expect("brand").dark.r > 0.5);
    /// ```
    pub fn from_toml(source: &str) -> Result<Self, ThemeError> {
        let table: toml::Table = source
            .parse()
            .map_err(|error| ThemeError::new(format!("invalid theme.toml: {error}")))?;
        let mut theme = Self::default();
        for (key, value) in &table {
            match key.as_str() {
                "spacing" => parse_toml_spacing(value, &mut theme)?,
                "color" => parse_toml_colors(value, &mut theme)?,
                "radius" => parse_toml_lengths(value, &mut theme.radius, "radius")?,
                "font" => parse_toml_strings(value, &mut theme.font, "font")?,
                "text" => parse_toml_text(value, &mut theme)?,
                "shadow" => parse_toml_shadows(value, &mut theme)?,
                "breakpoint" => parse_toml_breakpoints(value, &mut theme)?,
                "ease" => parse_toml_eases(value, &mut theme)?,
                "animate" => parse_toml_animations(value, &mut theme)?,
                "keyframes" => parse_toml_keyframes(value, &mut theme)?,
                other => {
                    return Err(ThemeError::new(format!(
                        "unknown theme namespace `{other}`"
                    )));
                }
            }
        }
        Ok(theme)
    }

    /// Loads a theme from a `theme.toml` file.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use std::path::Path;
    /// use rui_style::Theme;
    ///
    /// // Reads a theme.toml from disk.
    /// let theme = Theme::from_toml_file(Path::new("theme.toml")).expect("valid theme.toml");
    /// assert!(theme.get_color("primary").is_some());
    /// ```
    pub fn from_toml_file(path: &Path) -> Result<Self, ThemeError> {
        let source = std::fs::read_to_string(path)
            .map_err(|error| ThemeError::new(format!("cannot read {}: {error}", path.display())))?;
        Self::from_toml(&source)
    }
}

/// Imports a web theme written in CSS with `@theme`, `:root`, and dark blocks.
///
/// CSS custom properties using the Tailwind v4 theme namespaces fill the
/// matching token maps on top of the built-in default theme. `var(...)`
/// references are resolved for both light and dark contexts, so shadcn-style
/// `:root { --primary: ... } .dark { --primary: ... }` blocks work with or
/// without an `@theme` mapping. Blocks nested inside `@layer` are read, the
/// older bare HSL notation (`--primary: 222.2 47.4% 11.2%`) is accepted, and
/// `:root.dark` or `:root[data-theme="dark"]` count as dark selectors.
///
/// Entries that cannot be used, such as unresolved `var(...)` references,
/// `--color-*: initial`, or shadow helper variables, are skipped and returned
/// as `ThemeWarning` values with the property name and reason. Structural CSS
/// syntax errors still return `Err(ThemeError)`.
///
/// # Example
///
/// ```rust
/// use rui_style::{Length, Theme, import_css_theme};
///
/// let css = r#"
/// @theme {
///   --color-brand: oklch(0.7 0.15 250);
///   --radius-card: 10px;
/// }
/// :root {
///   --background: #ffffff;
/// }
/// .dark {
///   --background: #101014;
/// }
/// "#;
/// let imported = import_css_theme(css).expect("valid css theme");
/// assert!(imported.warnings.is_empty());
/// let theme = imported.theme;
/// assert_eq!(theme.get_color("background").expect("background").dark.to_u8(), [16, 16, 20, 255]);
/// assert_eq!(theme.get_radius("card"), Some(Length::px(10.0)));
/// assert!(theme.get_color("brand").is_some());
/// assert_eq!(theme.get_color("primary").map(|c| c.light), Theme::default().get_color("primary").map(|c| c.light));
/// ```
pub fn import_css_theme(css: &str) -> Result<ThemeImport, ThemeError> {
    let stripped = strip_css_comments(css)?;
    let blocks = extract_css_blocks(&stripped)?;
    let mut light_vars: BTreeMap<String, String> = BTreeMap::new();
    let mut dark_overrides: BTreeMap<String, String> = BTreeMap::new();
    let mut raw_keyframes: Vec<(String, String)> = Vec::new();

    for block in blocks {
        if let Some(name) = parse_css_keyframes_selector(&block.selector)? {
            raw_keyframes.push((name, block.body));
            continue;
        }
        if is_dark_media_selector(&block.selector) {
            for nested in extract_css_blocks(&block.body)? {
                if matches!(
                    classify_selector(&nested.selector),
                    SelectorKind::Light | SelectorKind::Dark
                ) {
                    for (name, value) in parse_css_declarations(&nested.body) {
                        dark_overrides.insert(name, value);
                    }
                }
            }
            continue;
        }
        let kind = classify_selector(&block.selector);
        match kind {
            SelectorKind::Light | SelectorKind::Theme => {
                for (name, value) in parse_css_declarations(&block.body) {
                    light_vars.insert(name, value);
                }
                if kind == SelectorKind::Theme {
                    for nested in extract_css_blocks(&block.body)? {
                        if let Some(name) = parse_css_keyframes_selector(&nested.selector)? {
                            raw_keyframes.push((name, nested.body));
                        }
                    }
                }
            }
            SelectorKind::Dark => {
                for (name, value) in parse_css_declarations(&block.body) {
                    dark_overrides.insert(name, value);
                }
            }
            SelectorKind::Ignored => {}
        }
    }

    let mut dark_vars = light_vars.clone();
    for (name, value) in dark_overrides {
        dark_vars.insert(name, value);
    }

    let mut theme = Theme::default();
    for (name, body) in raw_keyframes {
        let keyframes = parse_css_keyframes(&name, &body, &light_vars)?;
        theme.keyframes.insert(name, keyframes);
    }
    let mut warnings = Vec::new();
    let keys: BTreeSet<String> = light_vars
        .keys()
        .chain(dark_vars.keys())
        .filter(|key| !key.ends_with("--line-height"))
        .cloned()
        .collect();
    let mut explicit_colors: BTreeSet<String> = BTreeSet::new();

    for key in &keys {
        if key == "--*" || key.ends_with("-*") {
            warnings.push(ThemeWarning {
                name: key.clone(),
                reason: "namespace reset wildcards are not supported".to_string(),
            });
            continue;
        }
        let initial = light_vars
            .get(key)
            .or_else(|| dark_vars.get(key))
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("initial"));
        if initial {
            warnings.push(ThemeWarning {
                name: key.clone(),
                reason: "the reset value `initial` is not supported".to_string(),
            });
            continue;
        }
        if let Err(error) = apply_imported_token(
            key,
            &light_vars,
            &dark_vars,
            &mut theme,
            &mut explicit_colors,
        ) {
            warnings.push(ThemeWarning {
                name: key.clone(),
                reason: error.message,
            });
        }
    }

    // Unnamespaced custom properties in :root/.dark are treated as semantic colors
    // unless an explicit --color-<name> mapping already defined them. Unsupported color
    // functions are reported as warnings; values that are not colors (for example
    // --radius) are skipped silently.
    for key in &keys {
        if !key.starts_with("--") || is_known_namespace(key) {
            continue;
        }
        let name = &key[2..];
        if name.is_empty() || explicit_colors.contains(name) {
            continue;
        }
        let Some(raw) = light_vars.get(key) else {
            continue;
        };
        let Some(resolved_light) = resolve_css_value(raw, &light_vars, 0) else {
            warnings.push(ThemeWarning {
                name: key.clone(),
                reason: format!("unresolved variable in `{key}`"),
            });
            continue;
        };
        let resolved_light = resolved_light.trim();
        if !looks_like_color_value(resolved_light) {
            if looks_like_unsupported_color_value(resolved_light) {
                warnings.push(ThemeWarning {
                    name: key.clone(),
                    reason: format!("unsupported color value `{resolved_light}`"),
                });
            }
            continue;
        }
        let light = match parse_css_color(resolved_light) {
            Ok(color) => color,
            Err(error) => {
                warnings.push(ThemeWarning {
                    name: key.clone(),
                    reason: format!("invalid color: {error}"),
                });
                continue;
            }
        };
        let dark = match dark_vars.get(key) {
            Some(raw_dark) => {
                let Some(resolved_dark) = resolve_css_value(raw_dark, &dark_vars, 0) else {
                    warnings.push(ThemeWarning {
                        name: key.clone(),
                        reason: format!("unresolved variable in dark value of `{key}`"),
                    });
                    continue;
                };
                match parse_css_color(resolved_dark.trim()) {
                    Ok(color) => color,
                    Err(error) => {
                        warnings.push(ThemeWarning {
                            name: key.clone(),
                            reason: format!("invalid dark color: {error}"),
                        });
                        continue;
                    }
                }
            }
            None => light,
        };
        theme
            .color
            .insert(name.to_string(), ThemeColor::new(light, dark));
    }

    Ok(ThemeImport { theme, warnings })
}

fn apply_imported_token(
    key: &str,
    light_vars: &BTreeMap<String, String>,
    dark_vars: &BTreeMap<String, String>,
    theme: &mut Theme,
    explicit_colors: &mut BTreeSet<String>,
) -> Result<(), ThemeError> {
    if let Some(name) = key.strip_prefix("--color-") {
        if name.is_empty() {
            return Ok(());
        }
        let (light, dark) = resolve_color_pair(key, light_vars, dark_vars)?;
        explicit_colors.insert(name.to_string());
        theme
            .color
            .insert(name.to_string(), ThemeColor::new(light, dark));
    } else if key == "--spacing" {
        let raw = resolve_css_var_value(key, light_vars)?;
        theme.spacing_base = parse_css_length(&raw)?;
    } else if let Some(name) = key.strip_prefix("--spacing-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        theme
            .spacing
            .insert(name.to_string(), parse_css_length(&raw)?);
    } else if let Some(name) = key.strip_prefix("--radius-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        theme
            .radius
            .insert(name.to_string(), parse_css_length(&raw)?);
    } else if let Some(name) = key.strip_prefix("--font-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        theme.font.insert(name.to_string(), unquote_css(&raw));
    } else if let Some(name) = key.strip_prefix("--text-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        let size = parse_css_length(&raw)?;
        let line_key = format!("{key}--line-height");
        let line_height = if light_vars.contains_key(&line_key) {
            let lh_raw = resolve_css_var_value(&line_key, light_vars)?;
            Some(parse_css_line_height(&lh_raw)?)
        } else {
            None
        };
        theme
            .text
            .insert(name.to_string(), FontSizeToken { size, line_height });
    } else if let Some(name) = key.strip_prefix("--shadow-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        let shadows = parse_shadow_list(&raw)?;
        theme
            .shadow
            .insert(name.to_string(), intern_shadows(&shadows));
    } else if let Some(name) = key.strip_prefix("--breakpoint-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        theme
            .breakpoint
            .insert(name.to_string(), parse_breakpoint_str(&raw)?);
    } else if let Some(name) = key.strip_prefix("--ease-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        theme.ease.insert(name.to_string(), parse_ease(&raw)?);
    } else if let Some(name) = key.strip_prefix("--animate-") {
        if name.is_empty() {
            return Ok(());
        }
        let raw = resolve_css_var_value(key, light_vars)?;
        theme
            .animate
            .insert(name.to_string(), parse_animation(&raw)?);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectorKind {
    Theme,
    Light,
    Dark,
    Ignored,
}

fn classify_selector(selector: &str) -> SelectorKind {
    let trimmed = selector.trim();
    if trimmed.to_ascii_lowercase().starts_with("@theme") {
        return SelectorKind::Theme;
    }
    let mut has_light = false;
    let mut has_dark = false;
    for part in split_top_level(trimmed, ',') {
        let part = part.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        if part == ":root" || part == ":host" {
            has_light = true;
        } else if is_global_dark_selector(&part) {
            has_dark = true;
        }
    }
    match (has_light, has_dark) {
        (true, false) => SelectorKind::Light,
        (false, true) => SelectorKind::Dark,
        _ => SelectorKind::Ignored,
    }
}

fn is_dark_media_selector(selector: &str) -> bool {
    let lower = selector.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("@media") else {
        return false;
    };
    let rest = rest.trim();
    let Some(inner) = rest
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
    else {
        return false;
    };
    let Some((feature, value)) = inner.split_once(':') else {
        return false;
    };
    feature.trim() == "prefers-color-scheme" && value.trim() == "dark"
}

fn is_global_dark_selector(selector: &str) -> bool {
    if selector.is_empty()
        || selector.contains(char::is_whitespace)
        || selector.contains('>')
        || selector.contains('+')
        || selector.contains('~')
    {
        return false;
    }
    matches!(
        selector,
        ".dark"
            | "html.dark"
            | ":root.dark"
            | ":root[data-theme=\"dark\"]"
            | ":root[data-theme=dark]"
            | ":root[data-color-scheme=\"dark\"]"
            | ":root[data-color-scheme=dark]"
            | ":root[data-mode=\"dark\"]"
            | ":root[data-mode=dark]"
            | "[data-theme=\"dark\"]"
            | "[data-theme=dark]"
            | "[data-color-scheme=\"dark\"]"
            | "[data-color-scheme=dark]"
            | "[data-mode=\"dark\"]"
            | "[data-mode=dark]"
    )
}

fn looks_like_color_value(raw: &str) -> bool {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    trimmed.starts_with('#')
        || lower.starts_with("rgb(")
        || lower.starts_with("rgba(")
        || lower.starts_with("hsl(")
        || lower.starts_with("hsla(")
        || lower.starts_with("oklch(")
        || matches!(lower.as_str(), "transparent" | "black" | "white")
        || looks_like_bare_hsl(trimmed)
}

fn looks_like_unsupported_color_value(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    [
        "oklab(",
        "lab(",
        "lch(",
        "hwb(",
        "color(",
        "color-mix(",
        "color-contrast(",
        "device-cmyk(",
        "light-dark(",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

fn looks_like_bare_hsl(raw: &str) -> bool {
    let channels = raw.split('/').next().unwrap_or(raw);
    let tokens: Vec<&str> = channels.split_whitespace().collect();
    if tokens.len() != 3 {
        return false;
    }
    let hue = tokens[0].trim_end_matches("deg");
    hue.parse::<f32>().is_ok()
        && tokens[1]
            .strip_suffix('%')
            .and_then(|value| value.parse::<f32>().ok())
            .is_some()
        && tokens[2]
            .strip_suffix('%')
            .and_then(|value| value.parse::<f32>().ok())
            .is_some()
}

fn parse_css_color(raw: &str) -> Result<Rgba, String> {
    let trimmed = raw.trim();
    if let Ok(color) = Rgba::parse(trimmed) {
        return Ok(color);
    }
    if looks_like_bare_hsl(trimmed) {
        return Rgba::parse(&format!("hsl({trimmed})")).map_err(|error| error.to_string());
    }
    Err(format!("invalid color `{raw}`"))
}

fn is_known_namespace(key: &str) -> bool {
    key == "--spacing"
        || key.starts_with("--spacing-")
        || key.starts_with("--color-")
        || key.starts_with("--radius-")
        || key.starts_with("--font-")
        || key.starts_with("--text-")
        || key.starts_with("--shadow-")
        || key.starts_with("--breakpoint-")
        || key.starts_with("--ease-")
        || key.starts_with("--animate-")
}

fn resolve_color_pair(
    key: &str,
    light_vars: &BTreeMap<String, String>,
    dark_vars: &BTreeMap<String, String>,
) -> Result<(Rgba, Rgba), ThemeError> {
    let light_raw = light_vars
        .get(key)
        .or_else(|| dark_vars.get(key))
        .ok_or_else(|| ThemeError::new(format!("missing value for `{key}`")))?;
    let light_value = resolve_css_value(light_raw, light_vars, 0)
        .ok_or_else(|| ThemeError::new(format!("unresolved variable in `{key}`")))?;
    let light = parse_css_color(light_value.trim())
        .map_err(|error| ThemeError::new(format!("invalid color for `{key}`: {error}")))?;
    let dark_raw = dark_vars.get(key).unwrap_or(light_raw);
    let dark_value = resolve_css_value(dark_raw, dark_vars, 0)
        .ok_or_else(|| ThemeError::new(format!("unresolved variable in `{key}`")))?;
    let dark = parse_css_color(dark_value.trim())
        .map_err(|error| ThemeError::new(format!("invalid color for `{key}`: {error}")))?;
    Ok((light, dark))
}

fn resolve_css_var_value(key: &str, vars: &BTreeMap<String, String>) -> Result<String, ThemeError> {
    let raw = vars
        .get(key)
        .ok_or_else(|| ThemeError::new(format!("missing value for `{key}`")))?;
    resolve_css_value(raw, vars, 0)
        .ok_or_else(|| ThemeError::new(format!("unresolved variable in `{key}`")))
}

// ---------------------------------------------------------------------------
// TOML helpers
// ---------------------------------------------------------------------------

fn parse_num(raw: &str) -> Result<f32, ThemeError> {
    let value = raw
        .trim()
        .parse::<f32>()
        .map_err(|_| ThemeError::new(format!("invalid number `{raw}`")))?;
    if !value.is_finite() {
        return Err(ThemeError::new(format!("non-finite number `{raw}`")));
    }
    Ok(value)
}

fn parse_length_str(raw: &str) -> Result<Length, ThemeError> {
    let s = raw.trim();
    if s == "0" {
        return Ok(Length::px(0.0));
    }
    if let Some(v) = s.strip_suffix("px") {
        return Ok(Length::px(parse_num(v)?));
    }
    if let Some(v) = s.strip_suffix("rem") {
        return Ok(Length::rem(parse_num(v)?));
    }
    if let Some(v) = s.strip_suffix('%') {
        return Ok(Length::percent(parse_num(v)?));
    }
    Err(ThemeError::new(format!(
        "invalid length `{raw}` (expected px, rem, or %)"
    )))
}

fn parse_breakpoint_str(raw: &str) -> Result<f32, ThemeError> {
    let length = parse_length_str(raw)?;
    match length {
        Length::Px(v) => Ok(v),
        Length::Rem(v) => Ok(v * 16.0),
        _ => Err(ThemeError::new(format!(
            "invalid breakpoint `{raw}` (expected px or rem)"
        ))),
    }
}

fn parse_line_height_str(raw: &str) -> Result<LineHeight, ThemeError> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("normal") {
        return Ok(LineHeight::Normal);
    }
    if let Some(v) = s.strip_suffix("px") {
        return Ok(LineHeight::Px(parse_num(v)?));
    }
    if let Some(v) = s.strip_suffix("rem") {
        return Ok(LineHeight::Rem(parse_num(v)?));
    }
    if let Some(v) = s.strip_suffix("em") {
        return Ok(LineHeight::Multiplier(parse_num(v)?));
    }
    Ok(LineHeight::Multiplier(parse_num(s)?))
}

fn toml_str(value: &toml::Value, context: &str) -> Result<String, ThemeError> {
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| ThemeError::new(format!("expected string for {context}")))
}

fn toml_table<'a>(
    value: &'a toml::Value,
    context: &str,
) -> Result<&'a toml::map::Map<String, toml::Value>, ThemeError> {
    value
        .as_table()
        .ok_or_else(|| ThemeError::new(format!("expected table for {context}")))
}

fn parse_toml_spacing(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, "[spacing]")? {
        let raw = toml_str(entry, &format!("[spacing] {name}"))?;
        let length = parse_length_str(&raw)
            .map_err(|e| ThemeError::new(format!("[spacing] {name}: {}", e.message)))?;
        if name == "base" {
            theme.spacing_base = length;
        } else {
            theme.spacing.insert(name.clone(), length);
        }
    }
    Ok(())
}

fn parse_toml_colors(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    let table = toml_table(value, "[color]")?;
    let mut dark_table: Option<&toml::map::Map<String, toml::Value>> = None;
    for (name, entry) in table {
        if name == "dark" {
            dark_table = Some(toml_table(entry, "[color.dark]")?);
            continue;
        }
        let raw = toml_str(entry, &format!("[color] {name}"))?;
        let color =
            Rgba::parse(&raw).map_err(|e| ThemeError::new(format!("[color] {name}: {e}")))?;
        theme.color.insert(name.clone(), ThemeColor::same(color));
    }
    if let Some(dark) = dark_table {
        for (name, entry) in dark {
            let raw = toml_str(entry, &format!("[color.dark] {name}"))?;
            let color = Rgba::parse(&raw)
                .map_err(|e| ThemeError::new(format!("[color.dark] {name}: {e}")))?;
            let token = theme.color.get_mut(name).ok_or_else(|| {
                ThemeError::new(format!(
                    "[color.dark] {name}: token has no light value in [color]"
                ))
            })?;
            token.dark = color;
        }
    }
    Ok(())
}

fn parse_toml_lengths(
    value: &toml::Value,
    target: &mut BTreeMap<String, Length>,
    section: &str,
) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, &format!("[{section}]"))? {
        let raw = toml_str(entry, &format!("[{section}] {name}"))?;
        let length = parse_length_str(&raw)
            .map_err(|e| ThemeError::new(format!("[{section}] {name}: {}", e.message)))?;
        target.insert(name.clone(), length);
    }
    Ok(())
}

fn parse_toml_strings(
    value: &toml::Value,
    target: &mut BTreeMap<String, String>,
    section: &str,
) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, &format!("[{section}]"))? {
        let raw = toml_str(entry, &format!("[{section}] {name}"))?;
        target.insert(name.clone(), raw);
    }
    Ok(())
}

fn parse_toml_text(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, "[text]")? {
        let context = format!("[text] {name}");
        let (size_raw, line_height) = if let Some(raw) = entry.as_str() {
            if let Some((size, lh)) = raw.split_once('/') {
                (
                    size.trim().to_string(),
                    Some(
                        parse_line_height_str(lh)
                            .map_err(|e| ThemeError::new(format!("{context}: {}", e.message)))?,
                    ),
                )
            } else {
                (raw.to_string(), None)
            }
        } else if let Some(table) = entry.as_table() {
            let size = table
                .get("size")
                .ok_or_else(|| ThemeError::new(format!("{context}: missing `size`")))
                .and_then(|v| toml_str(v, &context))?;
            let line_height = match table.get("line_height") {
                None => None,
                Some(toml::Value::Integer(v)) => Some(LineHeight::Multiplier(*v as f32)),
                Some(toml::Value::Float(v)) => Some(LineHeight::Multiplier(*v as f32)),
                Some(other) => {
                    let raw = toml_str(other, &context)?;
                    Some(
                        parse_line_height_str(&raw)
                            .map_err(|e| ThemeError::new(format!("{context}: {}", e.message)))?,
                    )
                }
            };
            (size, line_height)
        } else {
            return Err(ThemeError::new(format!(
                "{context}: expected string or table"
            )));
        };
        let size = parse_length_str(&size_raw)
            .map_err(|e| ThemeError::new(format!("{context}: {}", e.message)))?;
        theme
            .text
            .insert(name.clone(), FontSizeToken { size, line_height });
    }
    Ok(())
}

fn parse_toml_shadows(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, "[shadow]")? {
        let raw = toml_str(entry, &format!("[shadow] {name}"))?;
        let shadows = parse_shadow_list(&raw)
            .map_err(|e| ThemeError::new(format!("[shadow] {name}: {}", e.message)))?;
        theme.shadow.insert(name.clone(), intern_shadows(&shadows));
    }
    Ok(())
}

fn parse_toml_breakpoints(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, "[breakpoint]")? {
        let px = match entry {
            toml::Value::Integer(v) => *v as f32,
            toml::Value::Float(v) => *v as f32,
            toml::Value::String(raw) => parse_breakpoint_str(raw)
                .map_err(|e| ThemeError::new(format!("[breakpoint] {name}: {}", e.message)))?,
            _ => {
                return Err(ThemeError::new(format!(
                    "[breakpoint] {name}: expected number or string"
                )));
            }
        };
        if !px.is_finite() || px <= 0.0 {
            return Err(ThemeError::new(format!(
                "[breakpoint] {name}: expected a positive width"
            )));
        }
        theme.breakpoint.insert(name.clone(), px);
    }
    Ok(())
}

fn parse_toml_eases(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, "[ease]")? {
        let raw = toml_str(entry, &format!("[ease] {name}"))?;
        let easing = parse_ease(&raw)
            .map_err(|e| ThemeError::new(format!("[ease] {name}: {}", e.message)))?;
        theme.ease.insert(name.clone(), easing);
    }
    Ok(())
}

fn parse_toml_animations(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, "[animate]")? {
        let raw = toml_str(entry, &format!("[animate] {name}"))?;
        let animation = parse_animation(&raw)
            .map_err(|e| ThemeError::new(format!("[animate] {name}: {}", e.message)))?;
        theme.animate.insert(name.clone(), animation);
    }
    Ok(())
}

fn parse_toml_keyframes(value: &toml::Value, theme: &mut Theme) -> Result<(), ThemeError> {
    for (name, entry) in toml_table(value, "[keyframes]")? {
        let context = format!("[keyframes] {name}");
        let table = toml_table(entry, &context)?;
        let mut stops: Vec<ThemeKeyframeStop> = Vec::new();
        for (selector, stop_value) in table {
            let selector_context = format!("{context} `{selector}`");
            let offsets = parse_keyframe_selector(selector)
                .map_err(|error| keyframe_error(&selector_context, error))?;
            let properties = toml_table(stop_value, &selector_context)
                .map_err(|error| keyframe_error(&selector_context, error))?;
            let mut base = ThemeKeyframeStop::default();
            for (property, raw) in properties {
                let value = toml_scalar_string(raw)
                    .map_err(|error| ThemeError::new(format!("{selector_context}: {error}")))?;
                apply_keyframe_property(&mut base, property, &value, &selector_context)?;
            }
            if !keyframe_stop_has_property(&base) {
                return Err(ThemeError::new(format!(
                    "{selector_context}: keyframe stop sets no supported property"
                )));
            }
            for offset in offsets {
                let mut stop = base;
                stop.offset = offset;
                push_keyframe_stop(&mut stops, stop);
            }
        }
        if stops.is_empty() {
            return Err(ThemeError::new(format!(
                "{context}: keyframe animation `{name}` has no stops"
            )));
        }
        stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        theme.keyframes.insert(
            name.clone(),
            ThemeKeyframes::new(intern_keyframe_stops(&stops)),
        );
    }
    Ok(())
}

fn toml_scalar_string(value: &toml::Value) -> Result<String, String> {
    match value {
        toml::Value::String(raw) => Ok(raw.clone()),
        toml::Value::Integer(value) => Ok(value.to_string()),
        toml::Value::Float(value) => Ok(value.to_string()),
        _ => Err("expected string, integer, or float".to_string()),
    }
}

fn parse_css_keyframes_selector(selector: &str) -> Result<Option<String>, ThemeError> {
    let trimmed = selector.trim();
    if !trimmed.to_ascii_lowercase().starts_with("@keyframes") {
        return Ok(None);
    }
    let rest = trimmed["@keyframes".len()..].trim();
    let name = rest.trim_matches('"').trim_matches('\'').trim().to_string();
    if name.is_empty() {
        return Err(ThemeError::new("@keyframes is missing an animation name"));
    }
    if name.contains(char::is_whitespace) {
        return Err(ThemeError::new(format!("invalid @keyframes name `{name}`")));
    }
    Ok(Some(name))
}

fn parse_css_keyframes(
    name: &str,
    body: &str,
    vars: &BTreeMap<String, String>,
) -> Result<ThemeKeyframes, ThemeError> {
    let blocks = extract_css_blocks(body)?;
    let mut stops: Vec<ThemeKeyframeStop> = Vec::new();
    for block in blocks {
        let context = format!("@keyframes {name} `{}`", block.selector.trim());
        let offsets = parse_keyframe_selector(&block.selector)
            .map_err(|error| keyframe_error(&context, error))?;
        let declarations = parse_css_all_declarations(&block.body);
        if declarations.is_empty() {
            return Err(ThemeError::new(format!(
                "{context}: keyframe stop has no declarations"
            )));
        }
        let mut base = ThemeKeyframeStop::default();
        for (property, raw) in declarations {
            let resolved = resolve_css_value(&raw, vars, 0).ok_or_else(|| {
                ThemeError::new(format!("{context}: unresolved variable in `{property}`"))
            })?;
            apply_keyframe_property(&mut base, &property, &resolved, &context)?;
        }
        if !keyframe_stop_has_property(&base) {
            return Err(ThemeError::new(format!(
                "{context}: keyframe stop sets no supported property"
            )));
        }
        for offset in offsets {
            let mut stop = base;
            stop.offset = offset;
            push_keyframe_stop(&mut stops, stop);
        }
    }
    if stops.is_empty() {
        return Err(ThemeError::new(format!(
            "@keyframes {name}: no keyframe stops"
        )));
    }
    stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    Ok(ThemeKeyframes::new(intern_keyframe_stops(&stops)))
}

fn parse_keyframe_selector(raw: &str) -> Result<Vec<f32>, ThemeError> {
    let mut offsets = Vec::new();
    for part in split_top_level(raw, ',') {
        let selector = part.trim().to_ascii_lowercase();
        if selector.is_empty() {
            continue;
        }
        let offset = match selector.as_str() {
            "from" => 0.0,
            "to" => 1.0,
            _ => {
                let Some(number) = selector.strip_suffix('%') else {
                    return Err(ThemeError::new(format!(
                        "invalid keyframe selector `{raw}` (expected from, to, or 0%..=100%)"
                    )));
                };
                let percent = parse_num(number).map_err(|error| keyframe_error(raw, error))?;
                if !(0.0..=100.0).contains(&percent) {
                    return Err(ThemeError::new(format!(
                        "keyframe selector `{raw}` is outside 0%..=100%"
                    )));
                }
                percent / 100.0
            }
        };
        if !offsets
            .iter()
            .any(|existing: &f32| (*existing - offset).abs() < 1.0e-6)
        {
            offsets.push(offset);
        }
    }
    if offsets.is_empty() {
        return Err(ThemeError::new(format!("empty keyframe selector `{raw}`")));
    }
    Ok(offsets)
}

fn push_keyframe_stop(stops: &mut Vec<ThemeKeyframeStop>, stop: ThemeKeyframeStop) {
    if let Some(existing) = stops
        .iter_mut()
        .find(|existing| (existing.offset - stop.offset).abs() < 1.0e-6)
    {
        merge_keyframe_stop(existing, stop);
    } else {
        stops.push(stop);
    }
}

fn merge_keyframe_stop(target: &mut ThemeKeyframeStop, source: ThemeKeyframeStop) {
    if source.opacity.is_some() {
        target.opacity = source.opacity;
    }
    if source.transform.is_some() {
        target.transform = source.transform;
    }
    if source.background.is_some() {
        target.background = source.background;
    }
    if source.foreground.is_some() {
        target.foreground = source.foreground;
    }
    if source.border_color.is_some() {
        target.border_color = source.border_color;
    }
    if source.outline_color.is_some() {
        target.outline_color = source.outline_color;
    }
    if source.ring_color.is_some() {
        target.ring_color = source.ring_color;
    }
    if source.shadow.is_some() {
        target.shadow = source.shadow;
    }
    if source.easing.is_some() {
        target.easing = source.easing;
    }
}

fn keyframe_stop_has_property(stop: &ThemeKeyframeStop) -> bool {
    stop.opacity.is_some()
        || stop.transform.is_some()
        || stop.background.is_some()
        || stop.foreground.is_some()
        || stop.border_color.is_some()
        || stop.outline_color.is_some()
        || stop.ring_color.is_some()
        || stop.shadow.is_some()
}

fn keyframe_error(context: &str, error: ThemeError) -> ThemeError {
    ThemeError::new(format!("{context}: {}", error.message))
}

fn apply_keyframe_property(
    stop: &mut ThemeKeyframeStop,
    property: &str,
    raw: &str,
    context: &str,
) -> Result<(), ThemeError> {
    let key = property.trim().to_ascii_lowercase().replace('_', "-");
    let raw = raw.trim();
    let context_error = |error: ThemeError| keyframe_error(context, error);
    match key.as_str() {
        "opacity" => {
            let value = parse_num(raw).map_err(context_error)?;
            stop.opacity = Some(value);
        }
        "transform" => {
            let transform = parse_transform(raw).map_err(context_error)?;
            stop.transform = Some(transform);
        }
        "translate" => {
            let parts = split_top_level_whitespace(raw);
            if parts.is_empty() || parts.len() > 2 {
                return Err(ThemeError::new(format!(
                    "{context}: invalid translate `{raw}` (expected one or two lengths)"
                )));
            }
            let x = parse_length_str(&parts[0]).map_err(context_error)?;
            let y = if parts.len() == 2 {
                parse_length_str(&parts[1]).map_err(context_error)?
            } else {
                Length::px(0.0)
            };
            let transform = stop
                .transform
                .get_or_insert(ThemeKeyframeTransform::IDENTITY);
            transform.translate_x = x;
            transform.translate_y = y;
        }
        "scale" => {
            let parts = split_top_level_whitespace(raw);
            if parts.is_empty() || parts.len() > 2 {
                return Err(ThemeError::new(format!(
                    "{context}: invalid scale `{raw}` (expected one or two numbers)"
                )));
            }
            let x = parse_num(&parts[0]).map_err(context_error)?;
            let y = if parts.len() == 2 {
                parse_num(&parts[1]).map_err(context_error)?
            } else {
                x
            };
            let transform = stop
                .transform
                .get_or_insert(ThemeKeyframeTransform::IDENTITY);
            transform.scale_x = x;
            transform.scale_y = y;
        }
        "rotate" => {
            let angle = parse_angle_deg(raw).map_err(context_error)?;
            let transform = stop
                .transform
                .get_or_insert(ThemeKeyframeTransform::IDENTITY);
            transform.rotate_deg = angle;
        }
        "background" | "background-color" => {
            let color = parse_css_color(raw)
                .map_err(|error| ThemeError::new(format!("{context}: {error}")))?;
            stop.background = Some(color);
        }
        "color" | "foreground" => {
            let color = parse_css_color(raw)
                .map_err(|error| ThemeError::new(format!("{context}: {error}")))?;
            stop.foreground = Some(color);
        }
        "border-color" => {
            let color = parse_css_color(raw)
                .map_err(|error| ThemeError::new(format!("{context}: {error}")))?;
            stop.border_color = Some(color);
        }
        "outline-color" => {
            let color = parse_css_color(raw)
                .map_err(|error| ThemeError::new(format!("{context}: {error}")))?;
            stop.outline_color = Some(color);
        }
        "ring-color" => {
            let color = parse_css_color(raw)
                .map_err(|error| ThemeError::new(format!("{context}: {error}")))?;
            stop.ring_color = Some(color);
        }
        "box-shadow" | "shadow" => {
            let shadows = parse_shadow_list(raw).map_err(context_error)?;
            let resolved: Vec<ResolvedShadow> = shadows
                .iter()
                .map(|shadow| ResolvedShadow::resolve(shadow, false))
                .collect();
            stop.shadow = Some(intern_resolved_shadows(&resolved));
        }
        "animation-timing-function" | "easing" => {
            let easing = parse_ease(raw).map_err(context_error)?;
            stop.easing = Some(easing);
        }
        _ => {
            return Err(ThemeError::new(format!(
                "{context}: unknown keyframe property `{property}` (supported: opacity, transform, translate, scale, rotate, background-color, color, border-color, outline-color, ring-color, box-shadow, animation-timing-function)"
            )));
        }
    }
    Ok(())
}

fn parse_transform(raw: &str) -> Result<ThemeKeyframeTransform, ThemeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ThemeError::new("empty transform"));
    }
    if trimmed.eq_ignore_ascii_case("none") {
        return Ok(ThemeKeyframeTransform::IDENTITY);
    }
    let mut transform = ThemeKeyframeTransform::IDENTITY;
    let mut rest = trimmed;
    while !rest.trim().is_empty() {
        rest = rest.trim_start();
        let Some(open) = rest.find('(') else {
            return Err(ThemeError::new(format!(
                "invalid transform `{raw}` (expected translate/scale/rotate functions)"
            )));
        };
        let name = rest[..open].trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(ThemeError::new(format!(
                "invalid transform function name in `{raw}`"
            )));
        }
        let after = &rest[open + 1..];
        let Some(close) = find_matching_paren(after) else {
            return Err(ThemeError::new(format!(
                "unclosed transform function in `{raw}`"
            )));
        };
        let args = &after[..close];
        apply_transform_function(&mut transform, name, args)?;
        rest = &after[close + 1..];
    }
    Ok(transform)
}

fn apply_transform_function(
    transform: &mut ThemeKeyframeTransform,
    name: &str,
    args: &str,
) -> Result<(), ThemeError> {
    let lower = name.trim().to_ascii_lowercase();
    let args = args.trim();
    match lower.as_str() {
        "translatex" => {
            transform.translate_x = parse_length_str(args)?;
        }
        "translatey" => {
            transform.translate_y = parse_length_str(args)?;
        }
        "translate" => {
            let parts = split_function_args(args);
            if parts.is_empty() || parts.len() > 2 {
                return Err(ThemeError::new(format!(
                    "invalid translate(...) arguments `{args}`"
                )));
            }
            transform.translate_x = parse_length_str(&parts[0])?;
            transform.translate_y = if parts.len() == 2 {
                parse_length_str(&parts[1])?
            } else {
                Length::px(0.0)
            };
        }
        "scalex" => {
            transform.scale_x = parse_num(args)?;
        }
        "scaley" => {
            transform.scale_y = parse_num(args)?;
        }
        "scale" => {
            let parts = split_function_args(args);
            if parts.is_empty() || parts.len() > 2 {
                return Err(ThemeError::new(format!(
                    "invalid scale(...) arguments `{args}`"
                )));
            }
            let x = parse_num(&parts[0])?;
            let y = if parts.len() == 2 {
                parse_num(&parts[1])?
            } else {
                x
            };
            transform.scale_x = x;
            transform.scale_y = y;
        }
        "rotate" => {
            transform.rotate_deg = parse_angle_deg(args)?;
        }
        _ => {
            return Err(ThemeError::new(format!(
                "unsupported transform function `{name}(...)` (supported: translate, translateX, translateY, scale, scaleX, scaleY, rotate)"
            )));
        }
    }
    Ok(())
}

fn split_function_args(raw: &str) -> Vec<String> {
    let parts: Vec<String> = split_top_level(raw, ',')
        .into_iter()
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() == 1 && parts[0].contains(char::is_whitespace) {
        split_top_level_whitespace(&parts[0])
    } else {
        parts
    }
}

fn parse_angle_deg(raw: &str) -> Result<f32, ThemeError> {
    let lower = raw.trim().to_ascii_lowercase();
    if let Some(value) = lower.strip_suffix("turn") {
        return Ok(parse_num(value)? * 360.0);
    }
    if let Some(value) = lower.strip_suffix("grad") {
        return Ok(parse_num(value)? * 0.9);
    }
    if let Some(value) = lower.strip_suffix("rad") {
        return Ok(parse_num(value)?.to_degrees());
    }
    if let Some(value) = lower.strip_suffix("deg") {
        return parse_num(value);
    }
    parse_num(&lower)
}

// ---------------------------------------------------------------------------
// Value parsers shared by TOML and CSS import
// ---------------------------------------------------------------------------

pub(crate) fn parse_ease(raw: &str) -> Result<Easing, ThemeError> {
    let s = raw.trim();
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "linear" => return Ok(Easing::Linear),
        "ease" => return Ok(Easing::Ease),
        "ease-in" | "in" => return Ok(Easing::EaseIn),
        "ease-out" | "out" => return Ok(Easing::EaseOut),
        "ease-in-out" | "in-out" => return Ok(Easing::EaseInOut),
        _ => {}
    }
    if let Some(inner) = lower
        .strip_prefix("cubic-bezier(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let numbers: Result<Vec<f32>, ThemeError> = inner.split(',').map(parse_num).collect();
        let numbers = numbers?;
        if numbers.len() == 4 {
            return Ok(Easing::CubicBezier([
                numbers[0], numbers[1], numbers[2], numbers[3],
            ]));
        }
        return Err(ThemeError::new(format!(
            "invalid cubic-bezier `{raw}` (expected four numbers)"
        )));
    }
    if lower == "spring" {
        return Ok(Easing::Spring(Spring::default()));
    }
    if let Some(inner) = lower
        .strip_prefix("spring(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let numbers: Result<Vec<f32>, ThemeError> = inner.split(',').map(parse_num).collect();
        let numbers = numbers?;
        if numbers.len() == 3 {
            let spring = Spring::new(numbers[0], numbers[1], numbers[2]);
            if spring.is_valid() {
                return Ok(Easing::Spring(spring));
            }
            return Err(ThemeError::new(format!(
                "invalid spring `{raw}` (expected positive finite stiffness, damping, and mass)"
            )));
        }
        return Err(ThemeError::new(format!(
            "invalid spring `{raw}` (expected three numbers: stiffness, damping, mass)"
        )));
    }
    Err(ThemeError::new(format!(
        "invalid easing `{raw}` (expected linear, ease, in, out, in-out, cubic-bezier(...), or spring(...))"
    )))
}

fn parse_px_token(raw: &str) -> Result<f32, ThemeError> {
    let s = raw.trim();
    if s == "0" {
        return Ok(0.0);
    }
    if let Some(v) = s.strip_suffix("px") {
        return parse_num(v);
    }
    if let Some(v) = s.strip_suffix("rem") {
        return Ok(parse_num(v)? * 16.0);
    }
    Err(ThemeError::new(format!("invalid length `{raw}`")))
}

fn split_top_level(input: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0_i32;
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            '(' | '[' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' => {
                depth -= 1;
                current.push(ch);
            }
            c if c == separator && depth <= 0 => parts.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    parts.push(current);
    parts
}

fn split_top_level_whitespace(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0_i32;
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            '(' | '[' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' => {
                depth -= 1;
                current.push(ch);
            }
            c if c.is_whitespace() && depth <= 0 => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

pub(crate) fn parse_shadow_list(raw: &str) -> Result<Vec<Shadow>, ThemeError> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    let mut shadows = Vec::new();
    for part in split_top_level(s, ',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        shadows.push(parse_single_shadow(part)?);
    }
    Ok(shadows)
}

fn parse_single_shadow(raw: &str) -> Result<Shadow, ThemeError> {
    let tokens = split_top_level_whitespace(raw);
    let mut inset = false;
    let mut lengths: Vec<f32> = Vec::new();
    let mut color: Option<Rgba> = None;
    for token in tokens {
        if token == "inset" {
            inset = true;
            continue;
        }
        if lengths.len() < 4
            && let Ok(value) = parse_px_token(&token)
        {
            lengths.push(value);
            continue;
        }
        if color.is_none()
            && let Ok(parsed) = Rgba::parse(&token)
        {
            color = Some(parsed);
            continue;
        }
        return Err(ThemeError::new(format!(
            "invalid shadow token `{token}` in `{raw}`"
        )));
    }
    if lengths.len() < 2 {
        return Err(ThemeError::new(format!(
            "shadow `{raw}` needs at least an x and y offset"
        )));
    }
    let color = color.unwrap_or(Rgba::BLACK);
    Ok(Shadow {
        offset_x: lengths[0],
        offset_y: lengths[1],
        blur: lengths.get(2).copied().unwrap_or(0.0),
        spread: lengths.get(3).copied().unwrap_or(0.0),
        color: ThemeColor::same(color),
        inset,
    })
}

fn is_easing_token(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "linear" | "ease" | "ease-in" | "ease-out" | "ease-in-out" | "spring"
    ) || lower.starts_with("cubic-bezier(")
        || lower.starts_with("spring(")
}

fn parse_time_token(token: &str) -> Option<f32> {
    let s = token.trim();
    if let Some(v) = s.strip_suffix("ms") {
        return parse_num(v).ok().map(|v| v.max(0.0));
    }
    if let Some(v) = s.strip_suffix('s') {
        return parse_num(v).ok().map(|v| (v * 1000.0).max(0.0));
    }
    None
}

fn parse_animation(raw: &str) -> Result<Animation, ThemeError> {
    let tokens = split_top_level_whitespace(raw);
    if tokens.is_empty() {
        return Err(ThemeError::new("empty animation value"));
    }
    let mut name: Option<String> = None;
    let mut duration: Option<f32> = None;
    let mut delay: Option<f32> = None;
    let mut easing: Option<Easing> = None;
    let mut iterations = 1.0_f32;
    for token in tokens {
        if let Some(ms) = parse_time_token(&token) {
            if duration.is_none() {
                duration = Some(ms);
            } else if delay.is_none() {
                delay = Some(ms);
            }
            continue;
        }
        if token.eq_ignore_ascii_case("infinite") {
            iterations = f32::INFINITY;
            continue;
        }
        if is_easing_token(&token) {
            easing = Some(parse_ease(&token)?);
            continue;
        }
        if let Ok(value) = token.parse::<f32>()
            && value.is_finite()
            && value > 0.0
        {
            iterations = value;
            continue;
        }
        if name.is_none() {
            name = Some(token);
        }
    }
    let Some(name) = name else {
        return Err(ThemeError::new(format!("animation `{raw}` has no name")));
    };
    Ok(Animation {
        name: intern_str(&name),
        duration_ms: duration.unwrap_or(0.0),
        delay_ms: delay.unwrap_or(0.0),
        easing: easing.unwrap_or(Easing::Ease),
        iterations,
    })
}

// ---------------------------------------------------------------------------
// CSS helpers
// ---------------------------------------------------------------------------

fn strip_css_comments(css: &str) -> Result<String, ThemeError> {
    let mut out = String::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = '\0';
            let mut closed = false;
            for c in chars.by_ref() {
                if prev == '*' && c == '/' {
                    closed = true;
                    break;
                }
                prev = c;
            }
            if !closed {
                return Err(ThemeError::new("unterminated CSS comment"));
            }
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

struct CssBlock {
    selector: String,
    body: String,
}

fn extract_css_blocks(css: &str) -> Result<Vec<CssBlock>, ThemeError> {
    let bytes = css.as_bytes();
    let mut blocks = Vec::new();
    let mut i = 0;
    let mut selector_start = 0;
    let mut depth = 0_usize;
    let mut body_start = 0;
    let mut selector = String::new();
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b';' if depth == 0 => {
                i += 1;
                selector_start = i;
            }
            b'{' => {
                if depth == 0 {
                    selector = css[selector_start..i].trim().to_string();
                    body_start = i + 1;
                }
                depth += 1;
                i += 1;
            }
            b'}' => {
                if depth == 0 {
                    return Err(ThemeError::new("unmatched `}` in CSS"));
                }
                depth -= 1;
                if depth == 0 {
                    let body = css[body_start..i].to_string();
                    if selector.trim_start().starts_with("@layer") {
                        blocks.extend(extract_css_blocks(&body)?);
                    } else {
                        blocks.push(CssBlock {
                            selector: std::mem::take(&mut selector),
                            body,
                        });
                    }
                    selector_start = i + 1;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if quote.is_some() {
        return Err(ThemeError::new("unterminated string in CSS"));
    }
    if depth > 0 {
        return Err(ThemeError::new("unclosed block in CSS"));
    }
    Ok(blocks)
}

fn parse_css_declarations(body: &str) -> Vec<(String, String)> {
    parse_css_declaration_pairs(body, true)
}

fn parse_css_all_declarations(body: &str) -> Vec<(String, String)> {
    parse_css_declaration_pairs(body, false)
}

fn parse_css_declaration_pairs(body: &str, custom_only: bool) -> Vec<(String, String)> {
    let mut declarations = Vec::new();
    let mut current = String::new();
    let mut paren_depth = 0_i32;
    let mut bracket_depth = 0_i32;
    let mut quote: Option<char> = None;
    let mut chars = body.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            '(' => {
                paren_depth += 1;
                current.push(ch);
            }
            ')' => {
                paren_depth -= 1;
                current.push(ch);
            }
            '[' => {
                bracket_depth += 1;
                current.push(ch);
            }
            ']' => {
                bracket_depth -= 1;
                current.push(ch);
            }
            '{' => {
                current.clear();
                skip_css_nested_block(&mut chars);
            }
            ';' if paren_depth <= 0 && bracket_depth <= 0 => {
                push_css_declaration(&mut declarations, &current, custom_only);
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    push_css_declaration(&mut declarations, &current, custom_only);
    declarations
}

fn push_css_declaration(declarations: &mut Vec<(String, String)>, part: &str, custom_only: bool) {
    let Some(colon) = part.find(':') else {
        return;
    };
    let name = part[..colon].trim();
    let value = part[colon + 1..].trim();
    if name.is_empty() || (custom_only && !name.starts_with("--")) {
        return;
    }
    if !custom_only && name.starts_with('@') {
        return;
    }
    let value = value
        .strip_suffix("!important")
        .map(str::trim)
        .unwrap_or(value);
    declarations.push((name.to_string(), value.to_string()));
}

fn skip_css_nested_block(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    let mut depth = 1_usize;
    let mut quote: Option<char> = None;
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == '\\' {
                chars.next();
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
}

fn resolve_css_value(value: &str, vars: &BTreeMap<String, String>, depth: usize) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let mut out = String::new();
    let mut rest = value.trim();
    while let Some(pos) = rest.find("var(") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 4..];
        let end = find_matching_paren(after)?;
        let inner = &after[..end];
        let (name, fallback) = split_var_inner(inner);
        let replacement = if let Some(raw) = vars.get(name.trim()) {
            resolve_css_value(raw, vars, depth + 1)?
        } else {
            let fallback = fallback?;
            resolve_css_value(fallback, vars, depth + 1)?
        };
        out.push_str(&replacement);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out.trim().to_string())
}

fn find_matching_paren(input: &str) -> Option<usize> {
    let mut depth = 1_usize;
    let mut quote: Option<char> = None;
    for (index, ch) in input.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_var_inner(inner: &str) -> (&str, Option<&str>) {
    let mut depth = 0_i32;
    let mut quote: Option<char> = None;
    for (index, ch) in inner.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => return (&inner[..index], Some(inner[index + 1..].trim())),
            _ => {}
        }
    }
    (inner, None)
}

fn unquote_css(value: &str) -> String {
    split_top_level(value, ',')
        .iter()
        .map(|part| {
            let trimmed = part.trim();
            if trimmed.len() >= 2 {
                let bytes = trimmed.as_bytes();
                if (bytes[0] == b'"' && bytes[trimmed.len() - 1] == b'"')
                    || (bytes[0] == b'\'' && bytes[trimmed.len() - 1] == b'\'')
                {
                    return trimmed[1..trimmed.len() - 1].to_string();
                }
            }
            trimmed.to_string()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn parse_css_length(raw: &str) -> Result<Length, ThemeError> {
    match parse_css_calc(raw)? {
        Some(CalcValue {
            value,
            unit: CalcUnit::Length,
        }) => Ok(Length::px(value)),
        Some(CalcValue {
            unit: CalcUnit::Number,
            ..
        }) => Err(ThemeError::new(format!(
            "calc() expression `{raw}` is unitless; expected a length"
        ))),
        None => parse_length_str(raw.trim()),
    }
}

pub(crate) fn parse_css_line_height(raw: &str) -> Result<LineHeight, ThemeError> {
    match parse_css_calc(raw)? {
        Some(CalcValue {
            value,
            unit: CalcUnit::Number,
        }) => Ok(LineHeight::Multiplier(value)),
        Some(CalcValue {
            value,
            unit: CalcUnit::Length,
        }) => Ok(LineHeight::Px(value)),
        None => parse_line_height_str(raw.trim()),
    }
}

fn parse_css_calc(raw: &str) -> Result<Option<CalcValue>, ThemeError> {
    let s = raw.trim();
    let Some(rest) = s.strip_prefix("calc(") else {
        return Ok(None);
    };
    let inner = rest
        .strip_suffix(')')
        .ok_or_else(|| ThemeError::new(format!("unterminated calc() expression `{raw}`")))?;
    evaluate_calc(inner).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CalcUnit {
    Number,
    Length,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CalcValue {
    value: f32,
    unit: CalcUnit,
}

impl CalcValue {
    fn number(value: f32) -> Self {
        Self {
            value,
            unit: CalcUnit::Number,
        }
    }

    fn length(value: f32) -> Self {
        Self {
            value,
            unit: CalcUnit::Length,
        }
    }

    fn add(self, other: Self, subtract: bool) -> Result<Self, ThemeError> {
        if self.unit != other.unit {
            return Err(ThemeError::new(
                "calc() cannot add or subtract a number and a length",
            ));
        }
        let value = if subtract {
            self.value - other.value
        } else {
            self.value + other.value
        };
        Ok(Self {
            value,
            unit: self.unit,
        })
    }

    fn multiply(self, other: Self) -> Result<Self, ThemeError> {
        match (self.unit, other.unit) {
            (CalcUnit::Number, CalcUnit::Number) => Ok(Self::number(self.value * other.value)),
            (CalcUnit::Length, CalcUnit::Number) => Ok(Self::length(self.value * other.value)),
            (CalcUnit::Number, CalcUnit::Length) => Ok(Self::length(self.value * other.value)),
            (CalcUnit::Length, CalcUnit::Length) => {
                Err(ThemeError::new("calc() cannot multiply two lengths"))
            }
        }
    }

    fn divide(self, divisor: Self) -> Result<Self, ThemeError> {
        if divisor.value == 0.0 {
            return Err(ThemeError::new("division by zero in calc()"));
        }
        match (self.unit, divisor.unit) {
            (CalcUnit::Number, CalcUnit::Number) => Ok(Self::number(self.value / divisor.value)),
            (CalcUnit::Length, CalcUnit::Number) => Ok(Self::length(self.value / divisor.value)),
            (CalcUnit::Number, CalcUnit::Length) => {
                Err(ThemeError::new("calc() cannot divide a number by a length"))
            }
            (CalcUnit::Length, CalcUnit::Length) => {
                Err(ThemeError::new("calc() cannot divide two lengths"))
            }
        }
    }
}

struct CalcParser<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> CalcParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(ch) = self.input[self.pos..].chars().next() {
            if ch.is_whitespace() {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.skip_ws();
        self.input[self.pos..].chars().next()
    }

    fn expr(&mut self) -> Result<CalcValue, ThemeError> {
        let mut value = self.term()?;
        loop {
            match self.peek() {
                Some('+') => {
                    self.pos += 1;
                    value = value.add(self.term()?, false)?;
                }
                Some('-') => {
                    self.pos += 1;
                    value = value.add(self.term()?, true)?;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<CalcValue, ThemeError> {
        let mut value = self.primary()?;
        loop {
            match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    value = value.multiply(self.primary()?)?;
                }
                Some('/') => {
                    self.pos += 1;
                    value = value.divide(self.primary()?)?;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn primary(&mut self) -> Result<CalcValue, ThemeError> {
        self.skip_ws();
        let Some(ch) = self.input[self.pos..].chars().next() else {
            return Err(ThemeError::new("unexpected end of calc()"));
        };
        if ch == '(' {
            self.pos += 1;
            let value = self.expr()?;
            if self.peek() != Some(')') {
                return Err(ThemeError::new("missing closing parenthesis in calc()"));
            }
            self.pos += 1;
            return Ok(value);
        }
        if ch == '-' {
            self.pos += 1;
            let value = self.primary()?;
            return Ok(CalcValue {
                value: -value.value,
                unit: value.unit,
            });
        }
        if ch == '+' {
            self.pos += 1;
            return self.primary();
        }
        let start = self.pos;
        while let Some(c) = self.input[self.pos..].chars().next() {
            if c.is_ascii_digit() || c == '.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(ThemeError::new(format!(
                "invalid calc() expression `{}`",
                self.input
            )));
        }
        let number = parse_num(&self.input[start..self.pos])?;
        let unit_start = self.pos;
        while let Some(c) = self.input[self.pos..].chars().next() {
            if c.is_ascii_alphabetic() || c == '%' {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        let unit = &self.input[unit_start..self.pos];
        match unit {
            "" => Ok(CalcValue::number(number)),
            "px" => Ok(CalcValue::length(number)),
            "rem" | "em" => Ok(CalcValue::length(number * 16.0)),
            _ => Err(ThemeError::new(format!(
                "unsupported unit `{unit}` in calc()"
            ))),
        }
    }
}

fn evaluate_calc(inner: &str) -> Result<CalcValue, ThemeError> {
    let mut parser = CalcParser {
        input: inner,
        pos: 0,
    };
    let value = parser.expr()?;
    parser.skip_ws();
    if parser.pos != parser.input.len() {
        return Err(ThemeError::new(format!(
            "trailing characters in calc(`{inner}`)"
        )));
    }
    if !value.value.is_finite() {
        return Err(ThemeError::new("non-finite calc() result"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_loads_every_namespace_and_dark_colors() {
        let theme = Theme::from_toml(
            r##"
            [spacing]
            base = "4px"
            gutter = "0.5rem"

            [color]
            brand = "#112233"
            primary = "hsl(210 50% 40%)"

            [color.dark]
            brand = "rgb(255 128 0)"
            primary = "oklch(0.7 0.1 200)"

            [radius]
            pill = "9999px"

            [font]
            display = "Inter, sans-serif"

            [text]
            hero = "2rem/2.5"
            display = "3rem/2rem"

            [shadow]
            card = "0 4px 6px -1px rgb(0 0 0 / 0.1), inset 0 1px 0 #ffffff80"

            [breakpoint]
            wide = "90rem"

            [ease]
            custom = "cubic-bezier(0.4, 0, 0.2, 1)"

            [animate]
            flash = "flash 250ms ease-out 2 infinite"
            "##,
        )
        .expect("valid theme");
        assert_eq!(theme.spacing_base, Length::px(4.0));
        assert_eq!(theme.get_spacing("gutter"), Some(Length::rem(0.5)));
        assert_eq!(
            theme.get_color("brand").unwrap().light.to_u8(),
            [17, 34, 51, 255]
        );
        assert_eq!(
            theme.get_color("brand").unwrap().dark.to_u8(),
            [255, 128, 0, 255]
        );
        assert_ne!(
            theme.get_color("primary").unwrap().light,
            theme.get_color("primary").unwrap().dark
        );
        assert_eq!(theme.get_radius("pill"), Some(Length::px(9999.0)));
        assert_eq!(theme.get_font("display"), Some("Inter, sans-serif"));
        let hero = theme.get_text("hero").unwrap();
        assert_eq!(hero.size, Length::rem(2.0));
        assert_eq!(hero.line_height, Some(LineHeight::Multiplier(2.5)));
        let display = theme.get_text("display").unwrap();
        assert_eq!(display.size, Length::rem(3.0));
        assert_eq!(display.line_height, Some(LineHeight::Rem(2.0)));
        let card = theme.get_shadow("card").unwrap();
        assert_eq!(card.len(), 2);
        assert_eq!(card[0].offset_y, 4.0);
        assert!(card[1].inset);
        assert_eq!(theme.get_breakpoint("wide"), Some(1440.0));
        assert_eq!(
            theme.get_ease("custom"),
            Some(Easing::CubicBezier([0.4, 0.0, 0.2, 1.0]))
        );
        let flash = theme.get_animate("flash").unwrap();
        assert_eq!(flash.name, "flash");
        assert_eq!(flash.duration_ms, 250.0);
        assert!(flash.iterations.is_infinite());
    }

    #[test]
    fn toml_errors_report_namespace_and_value() {
        assert!(Theme::from_toml("[unknown]\nx = \"1px\"\n").is_err());
        let err = Theme::from_toml("[color]\nprimary = \"nope\"\n").unwrap_err();
        assert!(err.to_string().contains("primary"));
        let err = Theme::from_toml("[color.dark]\nbrand = \"#fff\"\n").unwrap_err();
        assert!(err.to_string().contains("brand"));
        assert!(Theme::from_toml("not toml = [").is_err());
    }

    #[test]
    fn toml_loads_keyframes() {
        let theme = Theme::from_toml(
            r##"
            [keyframes.flash]
            "0%" = { opacity = "0", transform = "translateY(10px) scale(0.5) rotate(45deg)" }
            "50%" = { opacity = 1, background-color = "#ff0000", animation-timing-function = "ease-out" }
            "100%" = { opacity = "0", box-shadow = "0 2px 4px #000000" }
            "##,
        )
        .expect("valid keyframes");
        let keyframes = theme.get_keyframes("flash").expect("flash keyframes");
        assert_eq!(keyframes.stops.len(), 3);
        let first = &keyframes.stops[0];
        assert_eq!(first.offset, 0.0);
        assert_eq!(first.opacity, Some(0.0));
        let transform = first.transform.expect("transform");
        assert_eq!(transform.translate_y, Length::px(10.0));
        assert_eq!(transform.scale_x, 0.5);
        assert_eq!(transform.scale_y, 0.5);
        assert_eq!(transform.rotate_deg, 45.0);
        let middle = &keyframes.stops[1];
        assert_eq!(middle.offset, 0.5);
        assert_eq!(middle.opacity, Some(1.0));
        assert_eq!(
            middle.background.map(|color| color.to_u8()),
            Some([255, 0, 0, 255])
        );
        assert_eq!(middle.easing, Some(Easing::EaseOut));
        let last = &keyframes.stops[2];
        assert_eq!(last.offset, 1.0);
        let shadow = last.shadow.expect("shadow");
        assert_eq!(shadow.len(), 1);
        assert_eq!(shadow[0].offset_y, 2.0);
        assert_eq!(shadow[0].blur, 4.0);

        let named = Theme::from_toml(
            "[keyframes.fade]\nfrom = { opacity = \"0\" }\nto = { opacity = \"1\" }\n",
        )
        .expect("named selectors");
        let stops = named.get_keyframes("fade").expect("fade").stops;
        assert_eq!(stops[0].offset, 0.0);
        assert_eq!(stops[1].offset, 1.0);
    }

    #[test]
    fn toml_keyframe_errors_name_the_keyframe_and_property() {
        let err = Theme::from_toml("[keyframes.flash]\n\"0%\" = { height = \"0\" }\n")
            .expect_err("unknown property must fail");
        let message = err.to_string();
        assert!(message.contains("flash"), "{message}");
        assert!(message.contains("height"), "{message}");
        assert!(message.contains("unknown keyframe property"), "{message}");

        let err = Theme::from_toml("[keyframes.flash]\n\"120%\" = { opacity = \"0\" }\n")
            .expect_err("out-of-range selector must fail");
        assert!(err.to_string().contains("120%"), "{err}");

        let err = Theme::from_toml("[keyframes.flash]\nfrom = { transform = \"skew(10deg)\" }\n")
            .expect_err("unsupported transform must fail");
        assert!(err.to_string().contains("skew"), "{err}");

        let err = Theme::from_toml("[keyframes.flash]\nfrom = { opacity = \"nope\" }\n")
            .expect_err("invalid number must fail");
        assert!(err.to_string().contains("flash"), "{err}");
    }

    #[test]
    fn css_import_resolves_theme_root_dark_and_vars() {
        let css = r##"
            /* comment { ignored } */
            @theme inline {
              --color-primary: var(--primary);
              --color-card: oklch(1 0 0);
              --spacing: 0.25rem;
              --spacing-gutter: 1rem;
              --radius-card: calc(var(--radius) - 2px);
              --font-display: "Inter", sans-serif;
              --text-lg: 1.125rem;
              --text-lg--line-height: 1.75rem;
              --shadow-card: 0 2px 4px 0 rgb(0 0 0 / 0.1);
              --breakpoint-3xl: 120rem;
              --ease-snappy: cubic-bezier(0.2, 0, 0, 1);
              --animate-pop: pop 200ms ease-out 1;
            }
            :root {
              --radius: 0.75rem;
              --primary: hsl(220 60% 50%);
              --custom: #abcdef;
            }
            .dark {
              --primary: oklch(0.8 0.1 250);
              --custom: #123456;
            }
        "##;
        let imported = import_css_theme(css).expect("valid css");
        assert!(
            imported.warnings.is_empty(),
            "unexpected warnings: {:?}",
            imported.warnings
        );
        let theme = imported.theme;
        assert_eq!(theme.spacing_base, Length::rem(0.25));
        assert_eq!(theme.get_spacing("gutter"), Some(Length::rem(1.0)));
        assert_eq!(theme.get_radius("card"), Some(Length::px(10.0)));
        assert_eq!(theme.get_font("display"), Some("Inter, sans-serif"));
        let lg = theme.get_text("lg").unwrap();
        assert_eq!(lg.size, Length::rem(1.125));
        assert_eq!(lg.line_height, Some(LineHeight::Rem(1.75)));
        let card = theme.get_shadow("card").unwrap();
        assert_eq!(card.len(), 1);
        assert_eq!(card[0].blur, 4.0);
        assert_eq!(theme.get_breakpoint("3xl"), Some(1920.0));
        assert_eq!(
            theme.get_ease("snappy"),
            Some(Easing::CubicBezier([0.2, 0.0, 0.0, 1.0]))
        );
        assert_eq!(theme.get_animate("pop").unwrap().name, "pop");
        assert_ne!(
            theme.get_color("primary").unwrap().light,
            theme.get_color("primary").unwrap().dark
        );
        assert_eq!(
            theme.get_color("custom").unwrap().light.to_u8(),
            [0xab, 0xcd, 0xef, 255]
        );
        assert_eq!(
            theme.get_color("custom").unwrap().dark.to_u8(),
            [0x12, 0x34, 0x56, 255]
        );
        assert_eq!(
            theme.get_color("card").unwrap().light.to_u8(),
            [255, 255, 255, 255]
        );
    }

    #[test]
    fn css_import_reports_invalid_known_tokens_as_warnings() {
        let defaults = Theme::default();
        let imported = import_css_theme(
            "@theme { --color-brand: nope; --radius-x: 12; --ease-x: bounce; --color-accent: #123456; }",
        )
        .expect("structurally valid css");
        let warning_names: Vec<&str> = imported
            .warnings
            .iter()
            .map(|warning| warning.name.as_str())
            .collect();
        assert_eq!(
            warning_names,
            vec!["--color-brand", "--ease-x", "--radius-x"]
        );
        for warning in &imported.warnings {
            assert!(
                !warning.reason.is_empty(),
                "warning for {} needs a reason",
                warning.name
            );
        }
        assert_eq!(imported.theme.get_color("brand"), None);
        assert_eq!(imported.theme.get_radius("x"), None);
        assert_eq!(imported.theme.get_ease("x"), None);
        assert_eq!(imported.theme.radius, defaults.radius);
        assert_eq!(imported.theme.ease, defaults.ease);
        assert_eq!(
            imported
                .theme
                .get_color("accent")
                .expect("accent")
                .light
                .to_u8(),
            [0x12, 0x34, 0x56, 255]
        );
    }

    #[test]
    fn css_import_calc_keeps_number_and_length_units() {
        let imported = import_css_theme(
            r##"
            @theme {
              --text-sm: 0.875rem;
              --text-sm--line-height: calc(1.25 / 0.875);
              --text-hero: calc(1rem + 4px);
              --text-hero--line-height: calc(2rem - 4px);
            }
            "##,
        )
        .expect("valid css");
        assert!(
            imported.warnings.is_empty(),
            "unexpected warnings: {:?}",
            imported.warnings
        );
        let sm = imported.theme.get_text("sm").expect("text-sm");
        assert_eq!(sm.size, Length::rem(0.875));
        match sm.line_height {
            Some(LineHeight::Multiplier(value)) => {
                assert!(
                    (value - 1.25 / 0.875).abs() < 1.0e-4,
                    "expected multiplier ~1.4286, got {value}"
                );
            }
            other => panic!("expected multiplier line height, got {other:?}"),
        }
        let hero = imported.theme.get_text("hero").expect("text-hero");
        assert_eq!(hero.size, Length::px(20.0));
        assert_eq!(hero.line_height, Some(LineHeight::Px(28.0)));
    }

    #[test]
    fn css_import_rejects_unitless_and_mixed_calc_values_with_warnings() {
        let imported = import_css_theme(
            r##"
            @theme {
              --radius-bad: calc(1.25 / 0.875);
              --radius-other: calc(1rem * 2px);
              --spacing-bad: calc(1rem + 2);
              --text-a: 1rem;
              --text-a--line-height: calc(1px + 2);
              --text-good: 1rem;
              --text-good--line-height: calc(1rem / 2);
            }
            "##,
        )
        .expect("structurally valid css");
        let warning_names: Vec<&str> = imported
            .warnings
            .iter()
            .map(|warning| warning.name.as_str())
            .collect();
        assert_eq!(
            warning_names,
            vec![
                "--radius-bad",
                "--radius-other",
                "--spacing-bad",
                "--text-a"
            ]
        );
        let reason = |name: &str| {
            imported
                .warnings
                .iter()
                .find(|warning| warning.name == name)
                .map(|warning| warning.reason.as_str())
                .unwrap_or_else(|| panic!("missing warning for {name}"))
        };
        assert!(reason("--radius-bad").contains("unitless"));
        assert!(reason("--radius-other").contains("two lengths"));
        assert!(reason("--spacing-bad").contains("number and a length"));
        assert!(reason("--text-a").contains("number and a length"));
        assert_eq!(imported.theme.get_radius("bad"), None);
        assert_eq!(imported.theme.get_radius("other"), None);
        assert_eq!(imported.theme.get_spacing("bad"), None);
        assert_eq!(imported.theme.get_text("a"), None);
        let good = imported.theme.get_text("good").expect("text-good");
        assert_eq!(good.line_height, Some(LineHeight::Px(8.0)));
    }

    #[test]
    fn css_import_skips_unusable_entries_with_warnings() {
        let defaults = Theme::default();
        let imported = import_css_theme(
            r##"
            @theme inline {
              --font-sans: var(--font-geist-sans);
              --color-accent: #123456;
              --color-*: initial;
              --radius-bad: calc(1.25 / 0.875);
            }
            :root {
              --shadow-color: hsl(0 0% 0%);
              --shadow-blur: 8px;
              --shadow-opacity: 0.1;
              --radius: 0.625rem;
            }
            "##,
        )
        .expect("structurally valid css");
        let warning_names: Vec<&str> = imported
            .warnings
            .iter()
            .map(|warning| warning.name.as_str())
            .collect();
        assert_eq!(
            warning_names,
            vec![
                "--color-*",
                "--font-sans",
                "--radius-bad",
                "--shadow-blur",
                "--shadow-color",
                "--shadow-opacity"
            ]
        );
        for warning in &imported.warnings {
            assert!(
                !warning.reason.is_empty(),
                "warning for {} needs a reason",
                warning.name
            );
        }
        let font_warning = imported
            .warnings
            .iter()
            .find(|warning| warning.name == "--font-sans")
            .expect("font warning");
        assert!(font_warning.reason.contains("unresolved"));
        assert_eq!(
            imported.theme.get_font("sans"),
            defaults.get_font("sans"),
            "default sans font must survive a skipped override"
        );
        assert_eq!(imported.theme.radius, defaults.radius);
        assert_eq!(
            imported
                .theme
                .get_color("accent")
                .expect("accent")
                .light
                .to_u8(),
            [0x12, 0x34, 0x56, 255]
        );
    }

    #[test]
    fn css_import_reads_layered_blocks_and_global_dark_selectors() {
        let imported = import_css_theme(
            r##"
            @layer base {
              :root {
                --background: #ffffff;
                --primary: #111111;
                --card: #fefefe;
                --input: #aaaaaa;
              }
              .dark {
                --primary: #eeeeee;
              }
              .dark .card {
                --primary: #ff0000;
              }
              :root.dark {
                --background: #000000;
              }
              :root[data-theme="dark"] {
                --card: #010101;
              }
            }
            "##,
        )
        .expect("valid css");
        assert!(
            imported.warnings.is_empty(),
            "unexpected warnings: {:?}",
            imported.warnings
        );
        let color = |name: &str| imported.theme.get_color(name).expect(name);
        assert_eq!(color("background").light.to_u8(), [255, 255, 255, 255]);
        assert_eq!(color("background").dark.to_u8(), [0, 0, 0, 255]);
        assert_eq!(color("primary").light.to_u8(), [0x11, 0x11, 0x11, 255]);
        assert_eq!(color("primary").dark.to_u8(), [0xee, 0xee, 0xee, 255]);
        assert_eq!(color("card").light.to_u8(), [0xfe, 0xfe, 0xfe, 255]);
        assert_eq!(color("card").dark.to_u8(), [1, 1, 1, 255]);
        assert_eq!(color("input").light.to_u8(), [0xaa, 0xaa, 0xaa, 255]);
        assert_eq!(color("input").dark.to_u8(), [0xaa, 0xaa, 0xaa, 255]);
    }

    #[test]
    fn css_import_reports_structural_syntax_errors() {
        assert!(import_css_theme(":root { --a: #ffffff;").is_err());
        assert!(import_css_theme(":root { --a: #ffffff; } }").is_err());
        assert!(import_css_theme("/* unterminated").is_err());
        assert!(import_css_theme(":root { --a: \"unterminated; }").is_err());
    }

    #[test]
    fn css_import_skips_nested_blocks_in_declarations() {
        let imported = import_css_theme(
            "@theme { --animate-a: a 0.2s ease-out; @keyframes a { from { opacity: 0; } to { opacity: 1; } } --radius-card: 10px; --color-brand: #f00; }",
        )
        .expect("valid css");
        assert_eq!(
            imported
                .theme
                .get_keyframes("a")
                .expect("keyframes a")
                .stops
                .len(),
            2
        );
        assert!(
            imported.warnings.is_empty(),
            "unexpected warnings: {:?}",
            imported.warnings
        );
        assert_eq!(
            imported.theme.get_animate("a").expect("animate a").name,
            "a"
        );
        assert_eq!(imported.theme.get_radius("card"), Some(Length::px(10.0)));
        assert_eq!(
            imported
                .theme
                .get_color("brand")
                .expect("brand")
                .light
                .to_u8(),
            [255, 0, 0, 255]
        );

        let nested = import_css_theme(
            "@theme { @supports (color: red) { --color-inside: #00ff00; } --color-outside: #0000ff; }",
        )
        .expect("valid css");
        assert!(
            nested.warnings.is_empty(),
            "unexpected warnings: {:?}",
            nested.warnings
        );
        assert_eq!(nested.theme.get_color("inside"), None);
        assert_eq!(
            nested
                .theme
                .get_color("outside")
                .expect("outside")
                .light
                .to_u8(),
            [0, 0, 255, 255]
        );
    }

    #[test]
    fn css_import_reads_keyframes_inside_theme() {
        let imported = import_css_theme(
            r##"
            @theme {
              --animate-flash: flash 250ms ease-out;
              @keyframes flash {
                from { opacity: 0; transform: translateX(-10px) scale(0.5) rotate(0deg); }
                50% { opacity: 1; background-color: var(--brand); }
                to { opacity: 0; transform: translateY(-25%); }
              }
            }
            :root {
              --brand: #336699;
            }
            "##,
        )
        .expect("valid css");
        assert!(
            imported.warnings.is_empty(),
            "unexpected warnings: {:?}",
            imported.warnings
        );
        assert_eq!(imported.theme.get_animate("flash").unwrap().name, "flash");
        let keyframes = imported
            .theme
            .get_keyframes("flash")
            .expect("flash keyframes");
        assert_eq!(keyframes.stops.len(), 3);
        assert_eq!(keyframes.stops[0].offset, 0.0);
        assert_eq!(keyframes.stops[0].opacity, Some(0.0));
        let transform = keyframes.stops[0].transform.expect("transform");
        assert_eq!(transform.translate_x, Length::px(-10.0));
        assert_eq!(transform.scale_x, 0.5);
        assert_eq!(transform.scale_y, 0.5);
        assert_eq!(transform.rotate_deg, 0.0);
        assert_eq!(keyframes.stops[1].offset, 0.5);
        assert_eq!(keyframes.stops[1].opacity, Some(1.0));
        assert_eq!(
            keyframes.stops[1].background.map(|color| color.to_u8()),
            Some([0x33, 0x66, 0x99, 255])
        );
        let last = keyframes.stops[2].transform.expect("to transform");
        assert_eq!(last.translate_y, Length::percent(-25.0));
    }

    #[test]
    fn css_import_rejects_unknown_keyframe_properties() {
        let err = import_css_theme(
            "@theme { @keyframes flash { from { height: 0; } to { opacity: 1; } } }",
        )
        .expect_err("unsupported keyframe property must fail");
        let message = err.to_string();
        assert!(message.contains("flash"), "{message}");
        assert!(message.contains("height"), "{message}");
        assert!(message.contains("unknown keyframe property"), "{message}");

        let err =
            import_css_theme("@theme { @keyframes flash { from { transform: skew(10deg); } } }")
                .expect_err("unsupported transform must fail");
        assert!(err.to_string().contains("skew"), "{err}");
    }

    #[test]
    fn css_import_reads_only_exact_prefers_color_scheme_dark_media() {
        let imported = import_css_theme(
            r##"
            :root {
              --background: #ffffff;
              --primary: #111111;
              --accent: #222222;
            }
            @media (prefers-color-scheme: dark) {
              :root {
                --background: #000000;
                --primary: #eeeeee;
              }
            }
            @media (min-width: 40rem) {
              :root {
                --primary: #ff0000;
              }
            }
            @media (prefers-color-scheme: light) {
              :root {
                --accent: #00ff00;
              }
            }
            @media screen and (prefers-color-scheme: dark) {
              :root {
                --primary: #00ff00;
              }
            }
            "##,
        )
        .expect("valid css");
        assert!(
            imported.warnings.is_empty(),
            "unexpected warnings: {:?}",
            imported.warnings
        );
        let color = |name: &str| imported.theme.get_color(name).expect(name);
        assert_eq!(color("background").light.to_u8(), [255, 255, 255, 255]);
        assert_eq!(color("background").dark.to_u8(), [0, 0, 0, 255]);
        assert_eq!(color("primary").light.to_u8(), [0x11, 0x11, 0x11, 255]);
        assert_eq!(color("primary").dark.to_u8(), [0xee, 0xee, 0xee, 255]);
        assert_eq!(color("accent").light.to_u8(), [0x22, 0x22, 0x22, 255]);
        assert_eq!(color("accent").dark.to_u8(), [0x22, 0x22, 0x22, 255]);
    }

    #[test]
    fn css_import_warns_for_unsupported_color_functions_but_not_non_colors() {
        let defaults = Theme::default();
        let imported = import_css_theme(
            r##"
            :root {
              --brand: oklab(0.6 0.1 20);
              --sky: lab(50% 40 59.5);
              --surface: color-mix(in oklab, #000, #fff);
              --radius: 0.625rem;
            }
            "##,
        )
        .expect("valid css");
        let warning_names: Vec<&str> = imported
            .warnings
            .iter()
            .map(|warning| warning.name.as_str())
            .collect();
        assert_eq!(warning_names, vec!["--brand", "--sky", "--surface"]);
        for warning in &imported.warnings {
            assert!(
                warning.reason.contains("unsupported color"),
                "unexpected reason for {}: {}",
                warning.name,
                warning.reason
            );
        }
        assert_eq!(imported.theme.get_color("brand"), None);
        assert_eq!(imported.theme.get_color("sky"), None);
        assert_eq!(imported.theme.get_color("surface"), None);
        assert_eq!(imported.theme.radius, defaults.radius);
    }
}
