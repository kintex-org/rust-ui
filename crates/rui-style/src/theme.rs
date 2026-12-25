//! Theme tokens loaded from `theme.toml`.

use std::collections::BTreeMap;

use crate::color::{Rgba, ThemeColor};
use crate::computed::ResolvedShadow;
use crate::length::Length;
use crate::prop::{Animation, Easing, LineHeight, Shadow, Spring};

/// Font-size token with an optional paired line height.
///
/// # Example
///
/// ```rust
/// use rui_style::{FontSizeToken, Length, LineHeight};
///
/// let token = FontSizeToken { size: Length::px(16.0), line_height: Some(LineHeight::Multiplier(1.5)) };
/// assert_eq!(token.size, Length::px(16.0));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct FontSizeToken {
    /// Font size.
    pub size: Length,
    /// Optional line height applied together with the size.
    pub line_height: Option<crate::prop::LineHeight>,
}

/// Transform components of one theme keyframe stop.
///
/// This mirrors the transform values the animation runtime interpolates without
/// depending on `rui-core`.
///
/// # Example
///
/// ```rust
/// use rui_style::{Length, ThemeKeyframeTransform};
///
/// let transform = ThemeKeyframeTransform {
///     translate_y: Length::percent(-25.0),
///     scale_x: 0.5,
///     ..ThemeKeyframeTransform::IDENTITY
/// };
/// assert_eq!(transform.scale_y, 1.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeKeyframeTransform {
    /// Horizontal translation.
    pub translate_x: Length,
    /// Vertical translation.
    pub translate_y: Length,
    /// Horizontal scale factor.
    pub scale_x: f32,
    /// Vertical scale factor.
    pub scale_y: f32,
    /// Clockwise rotation in degrees.
    pub rotate_deg: f32,
}

impl ThemeKeyframeTransform {
    /// Identity transform.
    pub const IDENTITY: Self = Self {
        translate_x: Length::Px(0.0),
        translate_y: Length::Px(0.0),
        scale_x: 1.0,
        scale_y: 1.0,
        rotate_deg: 0.0,
    };
}

impl Default for ThemeKeyframeTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// One keyframe stop of a theme-defined animation.
///
/// A stop carries the properties the animation runtime supports at one
/// normalized position in `0.0..=1.0`. Missing fields are left to the runtime's
/// implicit 0%/100% synthesis or to other stops.
///
/// # Example
///
/// ```rust
/// use rui_style::{Rgba, ThemeKeyframeStop};
///
/// let stop = ThemeKeyframeStop {
///     offset: 0.5,
///     opacity: Some(0.5),
///     ..ThemeKeyframeStop::default()
/// };
/// assert_eq!(stop.opacity, Some(0.5));
/// assert!(stop.background.is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ThemeKeyframeStop {
    /// Normalized position within one iteration, `0.0` to `1.0`.
    pub offset: f32,
    /// Opacity value.
    pub opacity: Option<f32>,
    /// Transform components.
    pub transform: Option<ThemeKeyframeTransform>,
    /// Background color.
    pub background: Option<Rgba>,
    /// Foreground (text) color.
    pub foreground: Option<Rgba>,
    /// Border color.
    pub border_color: Option<Rgba>,
    /// Outline color.
    pub outline_color: Option<Rgba>,
    /// Focus-ring color.
    pub ring_color: Option<Rgba>,
    /// Box-shadow list resolved for the light color mode.
    pub shadow: Option<&'static [ResolvedShadow]>,
    /// Easing for the segment that starts at this stop.
    pub easing: Option<Easing>,
}

impl ThemeKeyframeStop {
    /// Creates an empty stop at `offset` in a const context.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::ThemeKeyframeStop;
    ///
    /// let stop = ThemeKeyframeStop::new(0.5);
    /// assert_eq!(stop.offset, 0.5);
    /// assert!(stop.opacity.is_none());
    /// ```
    pub const fn new(offset: f32) -> Self {
        Self {
            offset,
            opacity: None,
            transform: None,
            background: None,
            foreground: None,
            border_color: None,
            outline_color: None,
            ring_color: None,
            shadow: None,
            easing: None,
        }
    }
}

/// Keyframe stops of a theme-defined animation.
///
/// The stops are stored in a static slice so parsed themes and compile-time
/// macro expansions share the same constant-friendly representation.
///
/// # Example
///
/// ```rust
/// use rui_style::{ThemeKeyframeStop, ThemeKeyframes};
///
/// const FADE: ThemeKeyframes = ThemeKeyframes::new(&[
///     ThemeKeyframeStop { opacity: Some(0.0), ..ThemeKeyframeStop::new(0.0) },
///     ThemeKeyframeStop { opacity: Some(1.0), ..ThemeKeyframeStop::new(1.0) },
/// ]);
/// assert_eq!(FADE.stops.len(), 2);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ThemeKeyframes {
    /// Stops sorted by ascending offset.
    pub stops: &'static [ThemeKeyframeStop],
}

impl ThemeKeyframes {
    /// Creates a keyframe definition from a static stop slice in a const context.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::{ThemeKeyframeStop, ThemeKeyframes};
    ///
    /// const STOPS: ThemeKeyframes = ThemeKeyframes::new(&[
    ///     ThemeKeyframeStop { opacity: Some(0.0), ..ThemeKeyframeStop::new(1.0) },
    /// ]);
    /// assert_eq!(STOPS.stops[0].offset, 1.0);
    /// ```
    pub const fn new(stops: &'static [ThemeKeyframeStop]) -> Self {
        Self { stops }
    }
}

/// Resolved theme tokens used to parse classes and resolve colors.
///
/// The map keys mirror the namespaces of `theme.toml`: `color`, `spacing`, `radius`,
/// `font`, `text`, `shadow`, `breakpoint`, `ease`, `animate`, and `keyframes`.
/// `spacing_base` is the multiplier unit for numeric spacing utilities such as `p-4`.
///
/// # Example
///
/// ```rust
/// use rui_style::Theme;
///
/// let theme = Theme::default();
/// assert!(theme.get_color("background").is_some());
/// assert!(theme.get_color("zinc-800").is_some());
/// assert_eq!(theme.spacing_base, rui_style::Length::px(4.0));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Color tokens with light and dark values.
    pub color: BTreeMap<String, ThemeColor>,
    /// Base spacing unit for numeric utilities.
    pub spacing_base: Length,
    /// Named spacing tokens.
    pub spacing: BTreeMap<String, Length>,
    /// Corner radius tokens.
    pub radius: BTreeMap<String, Length>,
    /// Font family stacks.
    pub font: BTreeMap<String, String>,
    /// Font size and line height tokens.
    pub text: BTreeMap<String, FontSizeToken>,
    /// Box shadow tokens, each holding one or more layered shadows.
    pub shadow: BTreeMap<String, &'static [Shadow]>,
    /// Viewport breakpoint overrides in logical pixels.
    pub breakpoint: BTreeMap<String, f32>,
    /// Timing function tokens.
    pub ease: BTreeMap<String, Easing>,
    /// Named animation tokens.
    pub animate: BTreeMap<String, Animation>,
    /// Custom keyframe definitions by animation name.
    pub keyframes: BTreeMap<String, ThemeKeyframes>,
}

impl Theme {
    /// Returns a color token by name.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert!(theme.get_color("primary").is_some());
    /// ```
    pub fn get_color(&self, name: &str) -> Option<ThemeColor> {
        self.color.get(name).copied()
    }

    /// Returns a named spacing token.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert_eq!(theme.get_spacing("md"), Some(rui_style::Length::px(12.0)));
    /// ```
    pub fn get_spacing(&self, name: &str) -> Option<Length> {
        self.spacing.get(name).copied()
    }

    /// Returns a radius token.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert!(theme.get_radius("md").is_some());
    /// ```
    pub fn get_radius(&self, name: &str) -> Option<Length> {
        self.radius.get(name).copied()
    }

    /// Returns a font family stack.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert!(theme.get_font("sans").is_some());
    /// ```
    pub fn get_font(&self, name: &str) -> Option<&str> {
        self.font.get(name).map(String::as_str)
    }

    /// Returns a text size token.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert!(theme.get_text("base").is_some());
    /// ```
    pub fn get_text(&self, name: &str) -> Option<&FontSizeToken> {
        self.text.get(name)
    }

    /// Returns the shadows of a shadow token.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert!(theme.get_shadow("md").is_some_and(|shadows| !shadows.is_empty()));
    /// ```
    pub fn get_shadow(&self, name: &str) -> Option<&'static [Shadow]> {
        self.shadow.get(name).copied()
    }

    /// Returns a breakpoint override in logical pixels.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert_eq!(theme.get_breakpoint("md"), Some(768.0));
    /// ```
    pub fn get_breakpoint(&self, name: &str) -> Option<f32> {
        self.breakpoint.get(name).copied()
    }

    /// Returns an easing token.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert_eq!(theme.get_ease("out"), Some(rui_style::Easing::EaseOut));
    /// ```
    pub fn get_ease(&self, name: &str) -> Option<Easing> {
        self.ease.get(name).copied()
    }

    /// Returns an animation token.
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert!(theme.get_animate("fade-in").is_some());
    /// ```
    pub fn get_animate(&self, name: &str) -> Option<Animation> {
        self.animate.get(name).cloned()
    }

    /// Returns a theme-defined keyframe animation by name.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::Theme;
    ///
    /// let theme = Theme::default();
    /// assert!(theme.get_keyframes("spin").is_none());
    /// ```
    pub fn get_keyframes(&self, name: &str) -> Option<&ThemeKeyframes> {
        self.keyframes.get(name)
    }
}

const TAILWIND_SHADES: [&str; 11] = [
    "50", "100", "200", "300", "400", "500", "600", "700", "800", "900", "950",
];

/// Tailwind's default color palette as 0xRRGGBB values (sRGB equivalents of v4 oklch).
const TAILWIND_PALETTE: [(&str, [u32; 11]); 22] = [
    (
        "slate",
        [
            0xf8fafc, 0xf1f5f9, 0xe2e8f0, 0xcbd5e1, 0x94a3b8, 0x64748b, 0x475569, 0x334155,
            0x1e293b, 0x0f172a, 0x020617,
        ],
    ),
    (
        "gray",
        [
            0xf9fafb, 0xf3f4f6, 0xe5e7eb, 0xd1d5db, 0x9ca3af, 0x6b7280, 0x4b5563, 0x374151,
            0x1f2937, 0x111827, 0x030712,
        ],
    ),
    (
        "zinc",
        [
            0xfafafa, 0xf4f4f5, 0xe4e4e7, 0xd4d4d8, 0xa1a1aa, 0x71717a, 0x52525b, 0x3f3f46,
            0x27272a, 0x18181b, 0x09090b,
        ],
    ),
    (
        "neutral",
        [
            0xfafafa, 0xf5f5f5, 0xe5e5e5, 0xd4d4d4, 0xa3a3a3, 0x737373, 0x525252, 0x404040,
            0x262626, 0x171717, 0x0a0a0a,
        ],
    ),
    (
        "stone",
        [
            0xfafaf9, 0xf5f5f4, 0xe7e5e4, 0xd6d3d1, 0xa8a29e, 0x78716c, 0x57534e, 0x44403c,
            0x292524, 0x1c1917, 0x0c0a09,
        ],
    ),
    (
        "red",
        [
            0xfef2f2, 0xfee2e2, 0xfecaca, 0xfca5a5, 0xf87171, 0xef4444, 0xdc2626, 0xb91c1c,
            0x991b1b, 0x7f1d1d, 0x450a0a,
        ],
    ),
    (
        "orange",
        [
            0xfff7ed, 0xffedd5, 0xfed7aa, 0xfdba74, 0xfb923c, 0xf97316, 0xea580c, 0xc2410c,
            0x9a3412, 0x7c2d12, 0x431407,
        ],
    ),
    (
        "amber",
        [
            0xfffbeb, 0xfef3c7, 0xfde68a, 0xfcd34d, 0xfbbf24, 0xf59e0b, 0xd97706, 0xb45309,
            0x92400e, 0x78350f, 0x451a03,
        ],
    ),
    (
        "yellow",
        [
            0xfefce8, 0xfef9c3, 0xfef08a, 0xfde047, 0xfacc15, 0xeab308, 0xca8a04, 0xa16207,
            0x854d0e, 0x713f12, 0x422006,
        ],
    ),
    (
        "lime",
        [
            0xf7fee7, 0xecfccb, 0xd9f99d, 0xbef264, 0xa3e635, 0x84cc16, 0x65a30d, 0x4d7c0f,
            0x3f6212, 0x365314, 0x1a2e05,
        ],
    ),
    (
        "green",
        [
            0xf0fdf4, 0xdcfce7, 0xbbf7d0, 0x86efac, 0x4ade80, 0x22c55e, 0x16a34a, 0x15803d,
            0x166534, 0x14532d, 0x052e16,
        ],
    ),
    (
        "emerald",
        [
            0xecfdf5, 0xd1fae5, 0xa7f3d0, 0x6ee7b7, 0x34d399, 0x10b981, 0x059669, 0x047857,
            0x065f46, 0x064e3b, 0x022c22,
        ],
    ),
    (
        "teal",
        [
            0xf0fdfa, 0xccfbf1, 0x99f6e4, 0x5eead4, 0x2dd4bf, 0x14b8a6, 0x0d9488, 0x0f766e,
            0x115e59, 0x134e4a, 0x042f2e,
        ],
    ),
    (
        "cyan",
        [
            0xecfeff, 0xcffafe, 0xa5f3fc, 0x67e8f9, 0x22d3ee, 0x06b6d4, 0x0891b2, 0x0e7490,
            0x155e75, 0x164e63, 0x083344,
        ],
    ),
    (
        "sky",
        [
            0xf0f9ff, 0xe0f2fe, 0xbae6fd, 0x7dd3fc, 0x38bdf8, 0x0ea5e9, 0x0284c7, 0x0369a1,
            0x075985, 0x0c4a6e, 0x082f49,
        ],
    ),
    (
        "blue",
        [
            0xeff6ff, 0xdbeafe, 0xbfdbfe, 0x93c5fd, 0x60a5fa, 0x3b82f6, 0x2563eb, 0x1d4ed8,
            0x1e40af, 0x1e3a8a, 0x172554,
        ],
    ),
    (
        "indigo",
        [
            0xeef2ff, 0xe0e7ff, 0xc7d2fe, 0xa5b4fc, 0x818cf8, 0x6366f1, 0x4f46e5, 0x4338ca,
            0x3730a3, 0x312e81, 0x1e1b4b,
        ],
    ),
    (
        "violet",
        [
            0xf5f3ff, 0xede9fe, 0xddd6fe, 0xc4b5fd, 0xa78bfa, 0x8b5cf6, 0x7c3aed, 0x6d28d9,
            0x5b21b6, 0x4c1d95, 0x2e1065,
        ],
    ),
    (
        "purple",
        [
            0xfaf5ff, 0xf3e8ff, 0xe9d5ff, 0xd8b4fe, 0xc084fc, 0xa855f7, 0x9333ea, 0x7e22ce,
            0x6b21a8, 0x581c87, 0x3b0764,
        ],
    ),
    (
        "fuchsia",
        [
            0xfdf4ff, 0xfae8ff, 0xf5d0fe, 0xf0abfc, 0xe879f9, 0xd946ef, 0xc026d3, 0xa21caf,
            0x86198f, 0x701a75, 0x4a044e,
        ],
    ),
    (
        "pink",
        [
            0xfdf2f8, 0xfce7f3, 0xfbcfe8, 0xf9a8d4, 0xf472b6, 0xec4899, 0xdb2777, 0xbe185d,
            0x9d174d, 0x831843, 0x500724,
        ],
    ),
    (
        "rose",
        [
            0xfff1f2, 0xffe4e6, 0xfecdd3, 0xfda4af, 0xfb7185, 0xf43f5e, 0xe11d48, 0xbe123c,
            0x9f1239, 0x881337, 0x4c0519,
        ],
    ),
];

const fn hex_color(hex: u32) -> Rgba {
    Rgba::from_u8(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
        255,
    )
}

const fn shadow_color(alpha: f32) -> ThemeColor {
    ThemeColor::same(Rgba::new(0.0, 0.0, 0.0, alpha))
}

const SHADOW_2XS: &[Shadow] = &[Shadow::new(0.0, 1.0, 0.0, 0.0, shadow_color(0.05))];
const SHADOW_XS: &[Shadow] = &[Shadow::new(0.0, 1.0, 2.0, 0.0, shadow_color(0.05))];
const SHADOW_SM: &[Shadow] = &[
    Shadow::new(0.0, 1.0, 3.0, 0.0, shadow_color(0.1)),
    Shadow::new(0.0, 1.0, 2.0, -1.0, shadow_color(0.1)),
];
const SHADOW_MD: &[Shadow] = &[
    Shadow::new(0.0, 4.0, 6.0, -1.0, shadow_color(0.1)),
    Shadow::new(0.0, 2.0, 4.0, -2.0, shadow_color(0.1)),
];
const SHADOW_LG: &[Shadow] = &[
    Shadow::new(0.0, 10.0, 15.0, -3.0, shadow_color(0.1)),
    Shadow::new(0.0, 4.0, 6.0, -4.0, shadow_color(0.1)),
];
const SHADOW_XL: &[Shadow] = &[
    Shadow::new(0.0, 20.0, 25.0, -5.0, shadow_color(0.1)),
    Shadow::new(0.0, 8.0, 10.0, -6.0, shadow_color(0.1)),
];
const SHADOW_2XL: &[Shadow] = &[Shadow::new(0.0, 25.0, 50.0, -12.0, shadow_color(0.25))];
const SHADOW_INNER: &[Shadow] = &[Shadow::inset(0.0, 2.0, 4.0, 0.0, shadow_color(0.05))];
const SHADOW_NONE: &[Shadow] = &[];

fn text_token(size: f32, line_height: LineHeight) -> FontSizeToken {
    FontSizeToken {
        size: Length::rem(size),
        line_height: Some(line_height),
    }
}

impl Default for Theme {
    fn default() -> Self {
        let mut color = BTreeMap::new();
        color.insert("transparent".into(), ThemeColor::same(Rgba::TRANSPARENT));
        color.insert("black".into(), ThemeColor::same(Rgba::BLACK));
        color.insert("white".into(), ThemeColor::same(Rgba::WHITE));

        let light_white = Rgba::from_u8(250, 250, 252, 255);
        let dark_bg = Rgba::from_u8(18, 18, 21, 255);
        let light_fg = Rgba::from_u8(24, 24, 27, 255);
        let dark_fg = Rgba::from_u8(244, 244, 245, 255);
        let primary_light = Rgba::from_u8(24, 24, 27, 255);
        let primary_dark = Rgba::from_u8(244, 244, 245, 255);
        let primary_fg_light = Rgba::from_u8(250, 250, 252, 255);
        let primary_fg_dark = Rgba::from_u8(24, 24, 27, 255);
        let secondary_light = Rgba::from_u8(244, 244, 245, 255);
        let secondary_dark = Rgba::from_u8(39, 39, 42, 255);
        let secondary_fg_light = Rgba::from_u8(24, 24, 27, 255);
        let secondary_fg_dark = Rgba::from_u8(250, 250, 252, 255);
        let muted_light = Rgba::from_u8(244, 244, 245, 255);
        let muted_dark = Rgba::from_u8(39, 39, 42, 255);
        let muted_fg_light = Rgba::from_u8(107, 107, 117, 255);
        let muted_fg_dark = Rgba::from_u8(161, 161, 170, 255);
        let accent_light = Rgba::from_u8(244, 244, 245, 255);
        let accent_dark = Rgba::from_u8(39, 39, 42, 255);
        let accent_fg_light = Rgba::from_u8(24, 24, 27, 255);
        let accent_fg_dark = Rgba::from_u8(250, 250, 252, 255);
        let border_light = Rgba::from_u8(228, 228, 231, 255);
        let border_dark = Rgba::from_u8(39, 39, 42, 255);
        let input_light = Rgba::from_u8(228, 228, 231, 255);
        let input_dark = Rgba::from_u8(63, 63, 70, 255);
        let destructive_light = Rgba::from_u8(220, 38, 38, 255);
        let destructive_dark = Rgba::from_u8(216, 0, 14, 255);
        color.insert("background".into(), ThemeColor::new(light_white, dark_bg));
        color.insert("foreground".into(), ThemeColor::new(light_fg, dark_fg));
        color.insert(
            "primary".into(),
            ThemeColor::new(primary_light, primary_dark),
        );
        color.insert(
            "primary-foreground".into(),
            ThemeColor::new(primary_fg_light, primary_fg_dark),
        );
        color.insert(
            "secondary".into(),
            ThemeColor::new(secondary_light, secondary_dark),
        );
        color.insert(
            "secondary-foreground".into(),
            ThemeColor::new(secondary_fg_light, secondary_fg_dark),
        );
        color.insert("muted".into(), ThemeColor::new(muted_light, muted_dark));
        color.insert(
            "muted-foreground".into(),
            ThemeColor::new(muted_fg_light, muted_fg_dark),
        );
        color.insert("accent".into(), ThemeColor::new(accent_light, accent_dark));
        color.insert(
            "accent-foreground".into(),
            ThemeColor::new(accent_fg_light, accent_fg_dark),
        );
        color.insert("border".into(), ThemeColor::new(border_light, border_dark));
        color.insert("input".into(), ThemeColor::new(input_light, input_dark));
        color.insert("ring".into(), ThemeColor::new(light_fg, dark_fg));
        color.insert(
            "destructive".into(),
            ThemeColor::new(destructive_light, destructive_dark),
        );
        color.insert(
            "destructive-foreground".into(),
            ThemeColor::same(Rgba::WHITE),
        );

        for (family, shades) in TAILWIND_PALETTE {
            for (shade, rgb) in TAILWIND_SHADES.iter().zip(shades.iter()) {
                color.insert(
                    format!("{family}-{shade}"),
                    ThemeColor::same(hex_color(*rgb)),
                );
            }
        }

        let mut spacing = BTreeMap::new();
        spacing.insert("xs".into(), Length::px(4.0));
        spacing.insert("sm".into(), Length::px(8.0));
        spacing.insert("md".into(), Length::px(12.0));
        spacing.insert("lg".into(), Length::px(16.0));
        spacing.insert("xl".into(), Length::px(24.0));

        let mut radius = BTreeMap::new();
        radius.insert("none".into(), Length::px(0.0));
        radius.insert("xs".into(), Length::px(2.0));
        radius.insert("sm".into(), Length::px(4.0));
        radius.insert("md".into(), Length::px(6.0));
        radius.insert("lg".into(), Length::px(8.0));
        radius.insert("xl".into(), Length::px(12.0));
        radius.insert("2xl".into(), Length::px(16.0));
        radius.insert("3xl".into(), Length::px(24.0));
        radius.insert("4xl".into(), Length::px(32.0));
        radius.insert("full".into(), Length::px(9999.0));

        let mut font = BTreeMap::new();
        font.insert(
            "sans".into(),
            "ui-sans-serif, system-ui, sans-serif, \"Apple Color Emoji\", \"Segoe UI Emoji\", \"Segoe UI Symbol\", \"Noto Color Emoji\"".into(),
        );
        font.insert(
            "serif".into(),
            "ui-serif, Georgia, Cambria, \"Times New Roman\", Times, serif".into(),
        );
        font.insert(
            "mono".into(),
            "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, \"Liberation Mono\", \"Courier New\", monospace".into(),
        );

        let mut text = BTreeMap::new();
        // Tailwind's default scale: xs..4xl pair the size with a rem line
        // height, 5xl..9xl use a 1.0 multiplier of the font size.
        text.insert("xs".into(), text_token(0.75, LineHeight::Rem(1.0)));
        text.insert("sm".into(), text_token(0.875, LineHeight::Rem(1.25)));
        text.insert("base".into(), text_token(1.0, LineHeight::Rem(1.5)));
        text.insert("lg".into(), text_token(1.125, LineHeight::Rem(1.75)));
        text.insert("xl".into(), text_token(1.25, LineHeight::Rem(1.75)));
        text.insert("2xl".into(), text_token(1.5, LineHeight::Rem(2.0)));
        text.insert("3xl".into(), text_token(1.875, LineHeight::Rem(2.25)));
        text.insert("4xl".into(), text_token(2.25, LineHeight::Rem(2.5)));
        text.insert("5xl".into(), text_token(3.0, LineHeight::Multiplier(1.0)));
        text.insert("6xl".into(), text_token(3.75, LineHeight::Multiplier(1.0)));
        text.insert("7xl".into(), text_token(4.5, LineHeight::Multiplier(1.0)));
        text.insert("8xl".into(), text_token(6.0, LineHeight::Multiplier(1.0)));
        text.insert("9xl".into(), text_token(8.0, LineHeight::Multiplier(1.0)));

        let mut shadow = BTreeMap::new();
        shadow.insert("2xs".into(), SHADOW_2XS);
        shadow.insert("xs".into(), SHADOW_XS);
        shadow.insert("sm".into(), SHADOW_SM);
        shadow.insert("md".into(), SHADOW_MD);
        shadow.insert("lg".into(), SHADOW_LG);
        shadow.insert("xl".into(), SHADOW_XL);
        shadow.insert("2xl".into(), SHADOW_2XL);
        shadow.insert("inner".into(), SHADOW_INNER);
        shadow.insert("none".into(), SHADOW_NONE);

        let mut breakpoint = BTreeMap::new();
        breakpoint.insert("sm".into(), 640.0);
        breakpoint.insert("md".into(), 768.0);
        breakpoint.insert("lg".into(), 1024.0);
        breakpoint.insert("xl".into(), 1280.0);
        breakpoint.insert("2xl".into(), 1536.0);

        let mut ease = BTreeMap::new();
        ease.insert("linear".into(), Easing::Linear);
        ease.insert("ease".into(), Easing::Ease);
        ease.insert("in".into(), Easing::EaseIn);
        ease.insert("out".into(), Easing::EaseOut);
        ease.insert("in-out".into(), Easing::EaseInOut);
        ease.insert("spring".into(), Easing::Spring(Spring::default()));

        let mut animate = BTreeMap::new();
        animate.insert(
            "fade-in".into(),
            Animation::new("fade-in", 150.0, Easing::EaseOut),
        );
        animate.insert(
            "spin".into(),
            Animation {
                name: "spin",
                duration_ms: 1000.0,
                delay_ms: 0.0,
                easing: Easing::Linear,
                iterations: f32::INFINITY,
            },
        );
        animate.insert(
            "ping".into(),
            Animation {
                name: "ping",
                duration_ms: 1000.0,
                delay_ms: 0.0,
                easing: Easing::CubicBezier([0.0, 0.0, 0.2, 1.0]),
                iterations: f32::INFINITY,
            },
        );
        animate.insert(
            "pulse".into(),
            Animation {
                name: "pulse",
                duration_ms: 2000.0,
                delay_ms: 0.0,
                easing: Easing::CubicBezier([0.4, 0.0, 0.6, 1.0]),
                iterations: f32::INFINITY,
            },
        );
        animate.insert(
            "bounce".into(),
            Animation {
                name: "bounce",
                duration_ms: 1000.0,
                delay_ms: 0.0,
                easing: Easing::Ease,
                iterations: f32::INFINITY,
            },
        );

        Self {
            color,
            spacing_base: Length::px(4.0),
            spacing,
            radius,
            font,
            text,
            shadow,
            breakpoint,
            ease,
            animate,
            keyframes: BTreeMap::new(),
        }
    }
}
