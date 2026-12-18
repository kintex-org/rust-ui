//! Color types for the style system.

use std::fmt;

/// Straight (non-premultiplied) sRGB color with `f32` channels.
///
/// Channels are stored in sRGB space in the range `0.0..=1.0`. The alpha channel
/// is not multiplied into the color channels; the renderer premultiplies at draw
/// time.
///
/// # Example
///
/// ```
/// use rui_style::Rgba;
///
/// let color = Rgba::new(0.2, 0.4, 0.6, 0.5);
/// assert_eq!(color.to_u8(), [51, 102, 153, 128]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rgba {
    /// Red channel in sRGB, `0.0..=1.0`.
    pub r: f32,
    /// Green channel in sRGB, `0.0..=1.0`.
    pub g: f32,
    /// Blue channel in sRGB, `0.0..=1.0`.
    pub b: f32,
    /// Alpha channel, `0.0..=1.0`; `0.0` is transparent.
    pub a: f32,
}

impl Rgba {
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);
    /// Opaque black.
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
    /// Opaque white.
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);

    /// Creates a color from straight sRGB channels.
    ///
    /// ```
    /// use rui_style::Rgba;
    ///
    /// const ACCENT: Rgba = Rgba::new(0.1, 0.5, 0.9, 1.0);
    /// assert_eq!(ACCENT.a, 1.0);
    /// ```
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Creates an opaque color from sRGB channels.
    ///
    /// ```
    /// use rui_style::Rgba;
    ///
    /// assert_eq!(Rgba::rgb(1.0, 0.0, 0.0), Rgba::new(1.0, 0.0, 0.0, 1.0));
    /// ```
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self::new(r, g, b, 1.0)
    }

    /// Creates a color from 8-bit sRGB channels.
    ///
    /// ```
    /// use rui_style::Rgba;
    ///
    /// let c = Rgba::from_u8(255, 128, 0, 255);
    /// assert!((c.g - 0.502).abs() < 0.001);
    /// ```
    pub const fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    /// Returns a copy with a different alpha channel.
    ///
    /// ```
    /// use rui_style::Rgba;
    ///
    /// let half = Rgba::WHITE.with_alpha(0.5);
    /// assert_eq!(half.a, 0.5);
    /// ```
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Converts the color to 8-bit straight RGBA channels, saturated to `0..=255`.
    ///
    /// ```
    /// use rui_style::Rgba;
    ///
    /// assert_eq!(Rgba::WHITE.to_u8(), [255, 255, 255, 255]);
    /// assert_eq!(Rgba::BLACK.to_u8(), [0, 0, 0, 255]);
    /// ```
    pub fn to_u8(self) -> [u8; 4] {
        [
            (self.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    /// Linearly interpolates two colors in premultiplied sRGB space, like CSS
    /// transitions.
    ///
    /// A fully transparent color contributes no hue, so fading in from
    /// [`Rgba::TRANSPARENT`] does not pass through dark tones.
    ///
    /// ```
    /// use rui_style::Rgba;
    ///
    /// let mid = Rgba::BLACK.lerp(Rgba::WHITE, 0.5);
    /// assert!((mid.r - 0.5).abs() < f32::EPSILON);
    ///
    /// let fading = Rgba::TRANSPARENT.lerp(Rgba::WHITE, 0.5);
    /// assert_eq!(fading, Rgba::WHITE.with_alpha(0.5));
    /// ```
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let a = self.a + (other.a - self.a) * t;
        if a <= 0.0 {
            // Nothing is visible; keep the hue of the side that is closer.
            return if t < 0.5 { self } else { other }.with_alpha(0.0);
        }
        let channel = |from: f32, to: f32| {
            let (from, to) = (from * self.a, to * other.a);
            (from + (to - from) * t) / a
        };
        Self {
            r: channel(self.r, other.r),
            g: channel(self.g, other.g),
            b: channel(self.b, other.b),
            a,
        }
    }
}

/// A color token with separate light and dark values.
///
/// # Example
///
/// ```
/// use rui_style::{Rgba, ThemeColor};
///
/// const SURFACE: ThemeColor = ThemeColor::new(Rgba::WHITE, Rgba::BLACK);
/// assert_eq!(SURFACE.resolve(false), Rgba::WHITE);
/// assert_eq!(SURFACE.resolve(true), Rgba::BLACK);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeColor {
    /// Color used when dark mode is off.
    pub light: Rgba,
    /// Color used when dark mode is on.
    pub dark: Rgba,
}

impl ThemeColor {
    /// Creates a token with different light and dark colors.
    ///
    /// ```
    /// use rui_style::{Rgba, ThemeColor};
    ///
    /// let token = ThemeColor::new(Rgba::WHITE, Rgba::BLACK);
    /// assert_eq!(token.light, Rgba::WHITE);
    /// ```
    pub const fn new(light: Rgba, dark: Rgba) -> Self {
        Self { light, dark }
    }

    /// Creates a token whose light and dark colors are identical.
    ///
    /// ```
    /// use rui_style::{Rgba, ThemeColor};
    ///
    /// const RED: ThemeColor = ThemeColor::same(Rgba::rgb(1.0, 0.0, 0.0));
    /// assert_eq!(RED.resolve(true), RED.resolve(false));
    /// ```
    pub const fn same(color: Rgba) -> Self {
        Self {
            light: color,
            dark: color,
        }
    }

    /// Resolves the token for the requested color mode.
    ///
    /// ```
    /// use rui_style::{Rgba, ThemeColor};
    ///
    /// let token = ThemeColor::new(Rgba::WHITE, Rgba::BLACK);
    /// assert_eq!(token.resolve(true), Rgba::BLACK);
    /// ```
    pub const fn resolve(&self, dark: bool) -> Rgba {
        if dark { self.dark } else { self.light }
    }
}

impl Rgba {
    /// Parses a CSS color string.
    ///
    /// Supported formats are hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`),
    /// `rgb()`/`rgba()`, `hsl()`/`hsla()`, `oklch()`, and the keywords
    /// `transparent`, `black`, and `white`. Numeric values are clamped to their
    /// valid range; malformed input returns a `ColorError`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::Rgba;
    ///
    /// let color = Rgba::parse("#ff8000").expect("valid hex color");
    /// assert_eq!(color.to_u8(), [255, 128, 0, 255]);
    /// assert!(Rgba::parse("not-a-color").is_err());
    /// ```
    pub fn parse(input: &str) -> Result<Self, ColorError> {
        parse_color(input)
    }

    /// Returns the WCAG relative luminance of the color's RGB channels.
    ///
    /// The alpha channel is ignored; use `contrast_ratio` to composite a
    /// translucent foreground first.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::Rgba;
    ///
    /// assert_eq!(Rgba::BLACK.relative_luminance(), 0.0);
    /// assert!((Rgba::WHITE.relative_luminance() - 1.0).abs() < 1e-6);
    /// ```
    pub fn relative_luminance(self) -> f32 {
        let linear = |channel: f32| {
            let c = channel.clamp(0.0, 1.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// Returns the WCAG contrast ratio between this color and `other` in `1.0..=21.0`.
    ///
    /// A translucent foreground is composited over `other` before measuring.
    /// The background's alpha channel is not composited further.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_style::Rgba;
    ///
    /// let ratio = Rgba::BLACK.contrast_ratio(&Rgba::WHITE);
    /// assert!((ratio - 21.0).abs() < 1e-4);
    /// assert!((Rgba::WHITE.contrast_ratio(&Rgba::WHITE) - 1.0).abs() < 1e-6);
    /// ```
    pub fn contrast_ratio(&self, other: &Self) -> f32 {
        let foreground = if self.a < 1.0 {
            self.composite_over(*other)
        } else {
            *self
        };
        let l1 = foreground.relative_luminance();
        let l2 = other.relative_luminance();
        let lighter = l1.max(l2);
        let darker = l1.min(l2);
        (lighter + 0.05) / (darker + 0.05)
    }

    fn composite_over(self, backdrop: Self) -> Self {
        let a = self.a.clamp(0.0, 1.0);
        let bw = 1.0 - a;
        Self {
            r: self.r * a + backdrop.r * bw,
            g: self.g * a + backdrop.g * bw,
            b: self.b * a + backdrop.b * bw,
            a: 1.0,
        }
    }
}

/// Computes the WCAG contrast ratio between a foreground and a background color.
///
/// # Example
///
/// ```rust
/// use rui_style::{Rgba, contrast_ratio};
///
/// let ratio = contrast_ratio(Rgba::BLACK, Rgba::WHITE);
/// assert!(ratio > 20.0);
/// ```
pub fn contrast_ratio(foreground: Rgba, background: Rgba) -> f32 {
    foreground.contrast_ratio(&background)
}

/// Error returned when a color string cannot be parsed.
///
/// # Example
///
/// ```rust
/// use rui_style::Rgba;
///
/// let error = Rgba::parse("#zzz").expect_err("invalid hex");
/// assert!(error.to_string().contains("#zzz"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorError {
    /// The original input string.
    pub input: String,
    /// Human-readable reason for the failure.
    pub message: String,
}

impl fmt::Display for ColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid color `{}`: {}", self.input, self.message)
    }
}

impl std::error::Error for ColorError {}

fn parse_color(input: &str) -> Result<Rgba, ColorError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(color_err(input, "empty color"));
    }
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "transparent" => return Ok(Rgba::TRANSPARENT),
        "black" => return Ok(Rgba::BLACK),
        "white" => return Ok(Rgba::WHITE),
        _ => {}
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(input, hex);
    }
    let Some(open) = s.find('(') else {
        return Err(color_err(input, "expected a color function or hex value"));
    };
    if !s.ends_with(')') {
        return Err(color_err(input, "missing closing parenthesis"));
    }
    let name = s[..open].trim().to_ascii_lowercase();
    let inner = &s[open + 1..s.len() - 1];
    match name.as_str() {
        "rgb" | "rgba" => parse_rgb(input, inner),
        "hsl" | "hsla" => parse_hsl(input, inner),
        "oklch" => parse_oklch(input, inner),
        _ => Err(color_err(input, "unsupported color function")),
    }
}

fn color_err(input: &str, message: &str) -> ColorError {
    ColorError {
        input: input.to_string(),
        message: message.to_string(),
    }
}

fn parse_hex(input: &str, hex: &str) -> Result<Rgba, ColorError> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(color_err(input, "hex color contains non-hex digits"));
    }
    let digits: Vec<u8> = hex
        .bytes()
        .map(|b| match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => 0,
        })
        .collect();
    let expand = |d: u8| d * 17;
    match digits.len() {
        3 => Ok(Rgba::from_u8(
            expand(digits[0]),
            expand(digits[1]),
            expand(digits[2]),
            255,
        )),
        4 => Ok(Rgba::from_u8(
            expand(digits[0]),
            expand(digits[1]),
            expand(digits[2]),
            expand(digits[3]),
        )),
        6 => Ok(Rgba::from_u8(
            digits[0] * 16 + digits[1],
            digits[2] * 16 + digits[3],
            digits[4] * 16 + digits[5],
            255,
        )),
        8 => Ok(Rgba::from_u8(
            digits[0] * 16 + digits[1],
            digits[2] * 16 + digits[3],
            digits[4] * 16 + digits[5],
            digits[6] * 16 + digits[7],
        )),
        _ => Err(color_err(input, "hex color must have 3, 4, 6, or 8 digits")),
    }
}

fn split_color_args<'a>(
    input: &str,
    inner: &'a str,
) -> Result<(Vec<&'a str>, Option<&'a str>), ColorError> {
    let (channels_part, alpha_part) = match inner.split_once('/') {
        Some((left, right)) => {
            if right.contains('/') {
                return Err(color_err(input, "multiple alpha separators"));
            }
            (left, Some(right.trim()))
        }
        None => (inner, None),
    };
    let mut channels: Vec<&str> = channels_part
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .collect();
    let mut alpha = alpha_part;
    if alpha.is_none() && channels.len() == 4 {
        alpha = Some(channels.pop().unwrap_or(""));
    }
    if channels.len() != 3 {
        return Err(color_err(input, "expected three color channels"));
    }
    Ok((channels, alpha))
}

fn parse_f32(input: &str, value: &str, what: &str) -> Result<f32, ColorError> {
    let parsed = value
        .trim()
        .parse::<f32>()
        .map_err(|_| color_err(input, &format!("invalid {what}")))?;
    if !parsed.is_finite() {
        return Err(color_err(input, &format!("non-finite {what}")));
    }
    Ok(parsed)
}

fn parse_alpha(input: &str, value: Option<&str>) -> Result<f32, ColorError> {
    match value {
        None => Ok(1.0),
        Some(raw) => {
            let raw = raw.trim();
            let alpha = if let Some(percent) = raw.strip_suffix('%') {
                parse_f32(input, percent, "alpha")? / 100.0
            } else {
                parse_f32(input, raw, "alpha")?
            };
            Ok(alpha.clamp(0.0, 1.0))
        }
    }
}

fn parse_rgb(input: &str, inner: &str) -> Result<Rgba, ColorError> {
    let (channels, alpha) = split_color_args(input, inner)?;
    let channel = |raw: &str| -> Result<f32, ColorError> {
        let raw = raw.trim();
        let value = if let Some(percent) = raw.strip_suffix('%') {
            parse_f32(input, percent, "channel")? / 100.0
        } else {
            parse_f32(input, raw, "channel")? / 255.0
        };
        Ok(value.clamp(0.0, 1.0))
    };
    let r = channel(channels[0])?;
    let g = channel(channels[1])?;
    let b = channel(channels[2])?;
    let a = parse_alpha(input, alpha)?;
    Ok(Rgba::new(r, g, b, a))
}

fn parse_hue(input: &str, raw: &str) -> Result<f32, ColorError> {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    let (number, factor) = if let Some(v) = lower.strip_suffix("deg") {
        (v, 1.0)
    } else if let Some(v) = lower.strip_suffix("turn") {
        (v, 360.0)
    } else if let Some(v) = lower.strip_suffix("rad") {
        (v, 180.0 / std::f32::consts::PI)
    } else if let Some(v) = lower.strip_suffix("grad") {
        (v, 0.9)
    } else {
        (lower.as_str(), 1.0)
    };
    Ok(parse_f32(input, number, "hue")? * factor)
}

fn parse_hsl(input: &str, inner: &str) -> Result<Rgba, ColorError> {
    let (channels, alpha) = split_color_args(input, inner)?;
    let percent = |raw: &str, what: &str| -> Result<f32, ColorError> {
        let raw = raw.trim();
        let value = if let Some(p) = raw.strip_suffix('%') {
            parse_f32(input, p, what)? / 100.0
        } else {
            parse_f32(input, raw, what)? / 100.0
        };
        Ok(value.clamp(0.0, 1.0))
    };
    let hue = parse_hue(input, channels[0])?.rem_euclid(360.0);
    let s = percent(channels[1], "saturation")?;
    let l = percent(channels[2], "lightness")?;
    let a = parse_alpha(input, alpha)?;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (hue / 60.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Ok(Rgba::new(
        (r + m).clamp(0.0, 1.0),
        (g + m).clamp(0.0, 1.0),
        (b + m).clamp(0.0, 1.0),
        a,
    ))
}

fn parse_oklch(input: &str, inner: &str) -> Result<Rgba, ColorError> {
    let (channels, alpha) = split_color_args(input, inner)?;
    let l_raw = channels[0].trim();
    let l = if let Some(p) = l_raw.strip_suffix('%') {
        parse_f32(input, p, "lightness")? / 100.0
    } else {
        parse_f32(input, l_raw, "lightness")?
    }
    .clamp(0.0, 1.0);
    let c_raw = channels[1].trim();
    let c = if let Some(p) = c_raw.strip_suffix('%') {
        parse_f32(input, p, "chroma")? / 100.0 * 0.4
    } else {
        parse_f32(input, c_raw, "chroma")?
    }
    .max(0.0);
    let hue = parse_hue(input, channels[2])?.to_radians();
    let a = parse_alpha(input, alpha)?;
    let oa = c * hue.cos();
    let ob = c * hue.sin();

    let l_ = l + 0.396_337_78 * oa + 0.215_803_76 * ob;
    let m_ = l - 0.105_561_346 * oa - 0.063_854_17 * ob;
    let s_ = l - 0.089_484_18 * oa - 1.291_485_5 * ob;
    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    let r_lin = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_93 * s3;
    let g_lin = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_4 * s3;
    let b_lin = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;

    fn to_srgb(linear: f32) -> f32 {
        let x = linear.clamp(0.0, 1.0);
        if x <= 0.003_130_8 {
            12.92 * x
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        }
    }
    Ok(Rgba::new(
        to_srgb(r_lin).clamp(0.0, 1.0),
        to_srgb(g_lin).clamp(0.0, 1.0),
        to_srgb(b_lin).clamp(0.0, 1.0),
        a,
    ))
}

impl From<[u8; 4]> for Rgba {
    fn from(channels: [u8; 4]) -> Self {
        Self::from_u8(channels[0], channels[1], channels[2], channels[3])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_variants() {
        assert_eq!(Rgba::parse("#fff").unwrap(), Rgba::WHITE);
        assert_eq!(Rgba::parse("#000f").unwrap().to_u8(), [0, 0, 0, 255]);
        assert_eq!(Rgba::parse("#0b0b0f").unwrap().to_u8(), [11, 11, 15, 255]);
        assert_eq!(Rgba::parse("#ff000080").unwrap().to_u8(), [255, 0, 0, 128]);
        assert!(Rgba::parse("#12").is_err());
        assert!(Rgba::parse("#gggggg").is_err());
    }

    #[test]
    fn parses_rgb_hsl_and_oklch() {
        assert_eq!(
            Rgba::parse("rgb(255, 128, 0)").unwrap().to_u8(),
            [255, 128, 0, 255]
        );
        assert_eq!(
            Rgba::parse("rgba(255 0 0 / 50%)").unwrap().to_u8(),
            [255, 0, 0, 128]
        );
        assert_eq!(
            Rgba::parse("hsl(0 100% 50%)").unwrap().to_u8(),
            [255, 0, 0, 255]
        );
        assert_eq!(
            Rgba::parse("hsl(120deg, 100%, 25%)").unwrap().to_u8(),
            [0, 128, 0, 255]
        );
        let white = Rgba::parse("oklch(1 0 0)").unwrap();
        assert_eq!(white.to_u8(), [255, 255, 255, 255]);
        let black = Rgba::parse("oklch(0 0 0)").unwrap();
        assert_eq!(black.to_u8(), [0, 0, 0, 255]);
        let color = Rgba::parse("oklch(0.7 0.1 200 / 50%)").unwrap();
        assert!(color.r.is_finite() && color.g.is_finite() && color.b.is_finite());
        assert!((color.a - 0.5).abs() < 1e-6);
    }

    #[test]
    fn rejects_malformed_colors_without_panicking() {
        for bad in [
            "",
            "   ",
            "rgb(",
            "rgb(1 2)",
            "rgb(a b c)",
            "hsl(0 100% 50% /)",
            "oklch(1 0)",
            "oklch(x 0 0)",
            "unknown(1 2 3)",
            "rgb(NaN 0 0)",
            "rgb(inf 0 0)",
            "rgb(1 2 3 / 4 / 5)",
        ] {
            assert!(Rgba::parse(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn computes_luminance_and_contrast() {
        assert_eq!(Rgba::BLACK.relative_luminance(), 0.0);
        assert!((Rgba::WHITE.relative_luminance() - 1.0).abs() < 1e-6);
        assert!((contrast_ratio(Rgba::BLACK, Rgba::WHITE) - 21.0).abs() < 1e-4);
        assert!((Rgba::WHITE.contrast_ratio(&Rgba::WHITE) - 1.0).abs() < 1e-6);
        let half = Rgba::new(0.0, 0.0, 0.0, 0.5).contrast_ratio(&Rgba::WHITE);
        assert!(half > 1.0 && half < 21.0);
    }
}
