//! SVG rasterization via resvg with a pixel-size cache and text-color tinting.
//!
//! SVG sources are parsed with `usvg` and rasterized with `resvg` at the target
//! physical pixel size. The resulting RGBA8 bitmap is cached by a hash of the
//! (possibly tinted) SVG source and the target pixel dimensions, then uploaded
//! as a regular image texture.
//!
//! # Text-color tinting
//!
//! SVG icons frequently use `currentColor` to inherit the surrounding text
//! color. Before parsing, every `currentColor` occurrence in the source is
//! replaced with the requested tint color, so the rasterized bitmap already
//! carries the final color. The tint color is part of the cache key only when
//! the source actually contains `currentColor`; sources without it share one
//! cache entry across all tints, so color animations do not re-rasterize them.
//!
//! # Untrusted SVG
//!
//! SVG sources may come from untrusted input. The parser is configured to:
//! - Reject sources larger than 1 MiB.
//! - Block all external references: no file system access, no network requests,
//!   no data-URL images. The default usvg string resolver reads files from
//!   disk; this is replaced with a resolver that always returns `None`.
//! - Limit XML nesting depth to 64 (usvg default is 1024).
//! - Limit output dimensions to 4096 pixels.
//! - Return `None` on malformed input instead of panicking.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rui_core::scene::Image;
use rui_style::Rgba;

/// Maximum dimension of a rasterized SVG bitmap.
const MAX_SVG_DIMENSION: u32 = 4096;

/// Maximum number of cached SVG bitmaps.
const MAX_SVG_CACHE: usize = 64;

/// Maximum accepted SVG source size in bytes.
const MAX_SVG_SOURCE_BYTES: usize = 1 << 20;

/// Maximum XML nesting depth while parsing.
const MAX_SVG_DEPTH: u32 = 64;

/// ASCII-case-insensitive needle for `currentColor` in SVG sources.
const CURRENT_COLOR_NEEDLE: &[u8] = b"currentcolor";

/// Returns whether the source contains `currentColor` in any ASCII case.
///
/// The search works on the original bytes. `currentColor` is pure ASCII, so a
/// match can never start inside a multi-byte UTF-8 sequence (continuation
/// bytes are 0x80–0xBF, ASCII letters are 0x41–0x7A).
fn contains_current_color(source: &str) -> bool {
    let bytes = source.as_bytes();
    if bytes.len() < CURRENT_COLOR_NEEDLE.len() {
        return false;
    }
    (0..=bytes.len() - CURRENT_COLOR_NEEDLE.len()).any(|i| {
        bytes[i..i + CURRENT_COLOR_NEEDLE.len()].eq_ignore_ascii_case(CURRENT_COLOR_NEEDLE)
    })
}

/// Image href resolver that blocks all external references.
///
/// The usvg default string resolver reads files from disk and the default data
/// resolver decodes data-URL images. Both are replaced with resolvers that
/// always return `None`, so an SVG cannot read files or embed external images.
fn blocked_image_href_resolver() -> resvg::usvg::ImageHrefResolver<'static> {
    resvg::usvg::ImageHrefResolver {
        resolve_data: Box::new(|_, _, _, _| None),
        resolve_string: Box::new(|_, _, _| None),
    }
}

/// Parsing options for untrusted SVG sources.
fn secure_svg_options() -> resvg::usvg::Options {
    resvg::usvg::Options {
        resources_dir: None,
        max_depth: MAX_SVG_DEPTH,
        ..Default::default()
    }
}

/// Cache entry for a rasterized SVG.
pub(crate) struct SvgCacheEntry {
    /// Rasterized RGBA8 bitmap (straight alpha), shared for texture upload.
    pub image: Arc<Image>,
    /// Frame index when this entry was last used.
    pub last_used: u64,
}

/// CPU-side cache of rasterized SVG bitmaps.
#[derive(Default)]
pub(crate) struct SvgCache {
    entries: std::collections::HashMap<u64, SvgCacheEntry>,
    /// Keys that failed to rasterize; not retried.
    failed: std::collections::HashSet<u64>,
}

impl SvgCache {
    /// Returns the cached entry for `key`, updating its last-used frame.
    pub(crate) fn get(&mut self, key: u64, frame: u64) -> Option<&SvgCacheEntry> {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = frame;
            return Some(entry);
        }
        None
    }

    /// Returns whether this key previously failed to rasterize.
    pub(crate) fn is_failed(&self, key: u64) -> bool {
        self.failed.contains(&key)
    }

    /// Records a rasterization failure so it is not retried every frame.
    pub(crate) fn record_failure(&mut self, key: u64) {
        if self.failed.len() >= MAX_SVG_CACHE {
            // Clear the oldest half of failures to bound the negative cache.
            let keys: Vec<u64> = self.failed.iter().copied().collect();
            for k in keys.iter().take(MAX_SVG_CACHE / 2) {
                self.failed.remove(k);
            }
        }
        self.failed.insert(key);
    }

    /// Inserts a rasterized SVG into the cache, evicting stale entries when full.
    pub(crate) fn insert(&mut self, key: u64, entry: SvgCacheEntry, frame: u64) {
        if self.entries.len() >= MAX_SVG_CACHE {
            let mut stale: Vec<(u64, u64)> = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.last_used < frame)
                .map(|(key, entry)| (*key, entry.last_used))
                .collect();
            stale.sort_unstable_by_key(|(_, last_used)| *last_used);
            for (stale_key, _) in stale {
                if self.entries.len() < MAX_SVG_CACHE {
                    break;
                }
                self.entries.remove(&stale_key);
            }
        }
        self.entries.insert(key, entry);
    }

    /// Number of cached SVG bitmaps.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Replaces `currentColor` in an SVG source with the given tint color.
///
/// Returns the modified source, or the original when no tint is requested or
/// the source does not contain `currentColor`.
///
/// The search is ASCII-case-insensitive on the original bytes. `currentColor`
/// is pure ASCII, so a match can never start inside a multi-byte UTF-8
/// sequence (continuation bytes are 0x80–0xBF, ASCII letters are 0x41–0x7A).
/// This avoids the byte-length mismatch that `to_lowercase()` introduces for
/// characters like 'İ' (U+0130, 2 bytes → 3 bytes when lowercased).
///
/// The tint alpha is included as an 8-digit hex color (`#rrggbbaa`), which CSS
/// Color 4 and SVG 2 support.
pub(crate) fn tint_svg_source(source: &str, tint: Option<Rgba>) -> std::borrow::Cow<'_, str> {
    let Some(tint) = tint else {
        return std::borrow::Cow::Borrowed(source);
    };
    let bytes = source.as_bytes();
    if bytes.len() < CURRENT_COLOR_NEEDLE.len() {
        return std::borrow::Cow::Borrowed(source);
    }
    // Single-pass ASCII-case-insensitive search.
    let mut matches: Vec<usize> = Vec::new();
    for i in 0..=bytes.len() - CURRENT_COLOR_NEEDLE.len() {
        if bytes[i..i + CURRENT_COLOR_NEEDLE.len()].eq_ignore_ascii_case(CURRENT_COLOR_NEEDLE) {
            matches.push(i);
        }
    }
    if matches.is_empty() {
        return std::borrow::Cow::Borrowed(source);
    }
    let alpha = (tint.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    let hex = if alpha == 255 {
        format!(
            "#{:02x}{:02x}{:02x}",
            (tint.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (tint.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (tint.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            (tint.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (tint.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (tint.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            alpha,
        )
    };
    let mut result = String::with_capacity(source.len() + matches.len() * hex.len());
    let mut last = 0;
    for pos in matches {
        result.push_str(&source[last..pos]);
        result.push_str(&hex);
        last = pos + CURRENT_COLOR_NEEDLE.len();
    }
    result.push_str(&source[last..]);
    std::borrow::Cow::Owned(result)
}

/// Computes the cache key for an SVG source at a given pixel size and tint.
///
/// The tint only contributes to the key when the source contains
/// `currentColor`, because only then does it change the rasterized pixels.
/// Sources without `currentColor` share one entry across all tints.
pub(crate) fn svg_cache_key(
    source: &str,
    width_px: u32,
    height_px: u32,
    tint: Option<Rgba>,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    width_px.hash(&mut hasher);
    height_px.hash(&mut hasher);
    if let Some(tint) = tint
        && contains_current_color(source)
    {
        tint.r.to_bits().hash(&mut hasher);
        tint.g.to_bits().hash(&mut hasher);
        tint.b.to_bits().hash(&mut hasher);
        tint.a.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
thread_local! {
    static RASTERIZE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_rasterize_calls() {
    RASTERIZE_CALLS.with(|calls| calls.set(0));
}

#[cfg(test)]
pub(crate) fn rasterize_calls() -> usize {
    RASTERIZE_CALLS.with(|calls| calls.get())
}

/// Rasterizes an SVG source at the given pixel size with an optional tint.
///
/// When the target exceeds [`MAX_SVG_DIMENSION`], the rasterization size is
/// scaled down proportionally to fit; the GPU sampler upscales the result when
/// drawing. Returns `None` when the SVG cannot be parsed, the target size is
/// zero, or the source exceeds the size limit.
pub(crate) fn rasterize_svg(
    source: &str,
    width_px: u32,
    height_px: u32,
    tint: Option<Rgba>,
) -> Option<SvgCacheEntry> {
    #[cfg(test)]
    RASTERIZE_CALLS.with(|calls| calls.set(calls.get() + 1));
    if width_px == 0 || height_px == 0 {
        return None;
    }
    if source.len() > MAX_SVG_SOURCE_BYTES {
        return None;
    }

    // Scale down oversized targets proportionally to fit the dimension limit.
    let max_dim = MAX_SVG_DIMENSION as f32;
    let scale_down = if width_px as f32 > max_dim || height_px as f32 > max_dim {
        max_dim / (width_px.max(height_px) as f32)
    } else {
        1.0
    };
    let raster_w = ((width_px as f32 * scale_down).round() as u32).max(1);
    let raster_h = ((height_px as f32 * scale_down).round() as u32).max(1);
    if raster_w > MAX_SVG_DIMENSION || raster_h > MAX_SVG_DIMENSION {
        return None;
    }
    let decoded_bytes = u64::from(raster_w)
        .checked_mul(u64::from(raster_h))
        .and_then(|pixels| pixels.checked_mul(4))?;
    if decoded_bytes > crate::image_loader::MAX_DECODED_IMAGE_BYTES {
        return None;
    }

    let tinted = tint_svg_source(source, tint);
    let opt = secure_svg_options();
    let resolvers = resvg::usvg::Resolvers {
        image_href: blocked_image_href_resolver(),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(&tinted, &opt, &resolvers).ok()?;

    let svg_size = tree.size();
    let svg_w = svg_size.width();
    let svg_h = svg_size.height();
    if svg_w <= 0.0 || svg_h <= 0.0 {
        return None;
    }

    // Scale the SVG to fill the (possibly reduced) raster size.
    let scale_x = raster_w as f32 / svg_w;
    let scale_y = raster_h as f32 / svg_h;
    let transform = tiny_skia::Transform::from_scale(scale_x, scale_y);

    let mut pixmap = tiny_skia::Pixmap::new(raster_w, raster_h)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let data = pixmap.take_demultiplied();
    Some(SvgCacheEntry {
        image: Arc::new(Image::new(raster_w, raster_h, data)),
        last_used: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE_SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><rect width='10' height='10' fill='red'/></svg>";

    const CURRENT_COLOR_SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><rect width='10' height='10' fill='currentColor'/></svg>";

    #[test]
    fn rasterize_simple_svg() {
        let entry = rasterize_svg(SIMPLE_SVG, 20, 20, None).expect("SVG rasterizes");
        assert_eq!(entry.image.width, 20);
        assert_eq!(entry.image.height, 20);
        // Center should be red.
        let offset = (10 * 20 + 10) * 4;
        assert!(entry.image.data[offset] > 200, "expected red fill");
        assert_eq!(entry.image.data[offset + 1], 0);
        assert_eq!(entry.image.data[offset + 2], 0);
    }

    #[test]
    fn rasterize_svg_with_tint() {
        let entry = rasterize_svg(
            CURRENT_COLOR_SVG,
            10,
            10,
            Some(Rgba::new(0.0, 0.0, 1.0, 1.0)),
        )
        .expect("tinted SVG rasterizes");
        // Center should be blue (the tint color).
        let offset = (5 * 10 + 5) * 4;
        assert_eq!(entry.image.data[offset], 0);
        assert_eq!(entry.image.data[offset + 1], 0);
        assert!(entry.image.data[offset + 2] > 200, "expected blue tint");
    }

    #[test]
    fn tint_replaces_current_color() {
        let tinted = tint_svg_source(CURRENT_COLOR_SVG, Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert!(tinted.contains("#ff0000"));
        assert!(!tinted.contains("currentColor"));
    }

    #[test]
    fn tint_includes_alpha_when_not_opaque() {
        let tinted = tint_svg_source(CURRENT_COLOR_SVG, Some(Rgba::new(1.0, 0.0, 0.0, 0.5)));
        // Alpha 0.5 → 128 = 0x80, so 8-digit hex.
        assert!(tinted.contains("#ff000080"), "got: {tinted}");
    }

    #[test]
    fn tint_opaque_uses_6_digit_hex() {
        let tinted = tint_svg_source(CURRENT_COLOR_SVG, Some(Rgba::new(0.0, 1.0, 0.0, 1.0)));
        assert!(tinted.contains("#00ff00"));
        assert!(!tinted.contains("#00ff00ff"));
    }

    #[test]
    fn tint_handles_unicode_before_current_color() {
        // 'İ' (U+0130) lowercases to 'i̇' (3 bytes vs 2), which would shift
        // byte positions in the old to_lowercase-based search.
        let svg = "<svg xmlns='http://www.w3.org/2000/svg'><text>İ</text><rect fill='currentColor'/></svg>";
        let tinted = tint_svg_source(svg, Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert!(tinted.contains("#ff0000"), "got: {tinted}");
        assert!(tinted.contains('İ'), "original text preserved: {tinted}");
        assert!(!tinted.contains("currentColor"));
    }

    #[test]
    fn tint_handles_mixed_case_current_color() {
        let svg = "<svg><rect fill='currentcolor'/><rect fill='CurrentColor'/><rect fill='CURRENTCOLOR'/></svg>";
        let tinted = tint_svg_source(svg, Some(Rgba::new(0.0, 0.0, 1.0, 1.0)));
        assert_eq!(tinted.matches("#0000ff").count(), 3, "got: {tinted}");
    }

    #[test]
    fn tint_multiple_occurrences() {
        let svg = "<svg><rect fill='currentColor'/><circle fill='currentColor'/></svg>";
        let tinted = tint_svg_source(svg, Some(Rgba::new(1.0, 1.0, 0.0, 1.0)));
        assert_eq!(tinted.matches("#ffff00").count(), 2, "got: {tinted}");
    }

    #[test]
    fn tint_preserves_source_without_current_color() {
        let tinted = tint_svg_source(SIMPLE_SVG, Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert_eq!(tinted, SIMPLE_SVG);
    }

    #[test]
    fn no_tint_preserves_source() {
        let tinted = tint_svg_source(CURRENT_COLOR_SVG, None);
        assert_eq!(tinted, CURRENT_COLOR_SVG);
    }

    #[test]
    fn cache_key_distinguishes_size() {
        let key1 = svg_cache_key(SIMPLE_SVG, 10, 10, None);
        let key2 = svg_cache_key(SIMPLE_SVG, 20, 20, None);
        assert_ne!(key1, key2);
    }

    #[test]
    fn cache_key_distinguishes_tint() {
        let key1 = svg_cache_key(
            CURRENT_COLOR_SVG,
            10,
            10,
            Some(Rgba::new(1.0, 0.0, 0.0, 1.0)),
        );
        let key2 = svg_cache_key(
            CURRENT_COLOR_SVG,
            10,
            10,
            Some(Rgba::new(0.0, 0.0, 1.0, 1.0)),
        );
        assert_ne!(key1, key2);
    }

    #[test]
    fn cache_key_ignores_tint_without_current_color() {
        // A source without `currentColor` rasterizes identically for every
        // tint, so all tints must share one cache entry.
        let plain = svg_cache_key(SIMPLE_SVG, 10, 10, None);
        let red = svg_cache_key(SIMPLE_SVG, 10, 10, Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        let blue = svg_cache_key(SIMPLE_SVG, 10, 10, Some(Rgba::new(0.0, 0.0, 1.0, 1.0)));
        assert_eq!(plain, red);
        assert_eq!(red, blue);
        // The size still distinguishes entries.
        assert_ne!(
            plain,
            svg_cache_key(SIMPLE_SVG, 20, 20, Some(Rgba::new(1.0, 0.0, 0.0, 1.0)))
        );
    }

    #[test]
    fn invalid_svg_returns_none() {
        assert!(rasterize_svg("not an svg", 10, 10, None).is_none());
    }

    #[test]
    fn oversized_source_returns_none() {
        let big = format!("<svg>{}</svg>", "x".repeat(MAX_SVG_SOURCE_BYTES));
        assert!(rasterize_svg(&big, 10, 10, None).is_none());
    }

    #[test]
    fn svg_with_file_reference_is_blocked() {
        // The default usvg resolver would read this file from disk.
        // Our blocked resolver must prevent that.
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><image href='/etc/passwd' width='10' height='10'/></svg>";
        // Should not panic and should not read the file. The image element
        // is simply skipped because the resolver returns None.
        let result = rasterize_svg(svg, 10, 10, None);
        // May succeed (with the image skipped) or fail; either way no file read.
        let _ = result;
    }

    #[test]
    fn svg_with_data_url_image_is_blocked() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><image href='data:image/png;base64,iVBORw0KGgo=' width='10' height='10'/></svg>";
        if let Some(entry) = rasterize_svg(svg, 10, 10, None) {
            assert!(
                entry
                    .image
                    .data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[3] == 0),
                "data URL image must not be decoded"
            );
        }
    }

    #[test]
    fn deeply_nested_svg_returns_none() {
        // Build an SVG nested deeper than MAX_SVG_DEPTH.
        let mut svg = String::from("<svg xmlns='http://www.w3.org/2000/svg'>");
        for _ in 0..MAX_SVG_DEPTH + 10 {
            svg.push_str("<g>");
        }
        svg.push_str("<rect width='10' height='10'/>");
        for _ in 0..MAX_SVG_DEPTH + 10 {
            svg.push_str("</g>");
        }
        svg.push_str("</svg>");
        assert!(rasterize_svg(&svg, 10, 10, None).is_none());
    }

    #[test]
    fn malformed_svg_does_not_panic() {
        let cases = [
            "<svg><unclosed>",
            "<svg xmlns='http://www.w3.org/2000/svg'><rect width='abc'/></svg>",
            "<svg xmlns='http://www.w3.org/2000/svg'><path d='M invalid path data'/></svg>",
            "\0\0\0",
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 0 0'/>",
        ];
        for case in cases {
            let _ = rasterize_svg(case, 10, 10, None);
        }
    }

    #[test]
    fn zero_size_returns_none() {
        assert!(rasterize_svg(SIMPLE_SVG, 0, 10, None).is_none());
        assert!(rasterize_svg(SIMPLE_SVG, 10, 0, None).is_none());
    }

    #[test]
    fn cache_evicts_stale_entries() {
        let mut cache = SvgCache::default();
        for i in 0..MAX_SVG_CACHE + 8 {
            let entry = rasterize_svg(SIMPLE_SVG, 10, 10, None).unwrap();
            cache.insert(i as u64, entry, 1);
        }
        for i in 0..MAX_SVG_CACHE + 8 {
            let entry = rasterize_svg(SIMPLE_SVG, 10, 10, None).unwrap();
            cache.insert(1000 + i as u64, entry, 100);
        }
        assert!(cache.len() <= MAX_SVG_CACHE);
    }

    #[test]
    fn svg_image_href_cannot_read_local_png() {
        let path = std::env::temp_dir().join(format!(
            "rui_svg_local_ref_{}_{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let size = tiny_skia::IntSize::from_wh(4, 4).unwrap();
        let pixmap = tiny_skia::Pixmap::from_vec([255, 0, 0, 255].repeat(16), size).unwrap();
        std::fs::write(&path, pixmap.encode_png().unwrap()).expect("write PNG");
        let absolute = path.to_string_lossy().into_owned();
        for href in [absolute.clone(), format!("file://{absolute}")] {
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><image href='{href}' width='4' height='4'/></svg>"
            );
            if let Some(entry) = rasterize_svg(&svg, 4, 4, None) {
                assert!(
                    entry
                        .image
                        .data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|pixel| pixel[3] == 0),
                    "local PNG pixels must not appear"
                );
            }
        }
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn hostile_svg_raster_stays_within_image_limits() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='100000' height='100000'><rect width='100000' height='100000' fill='red'/></svg>";
        let entry = rasterize_svg(svg, 100_000, 2, None).expect("rasterizes downscaled");
        assert!(entry.image.width <= MAX_SVG_DIMENSION);
        assert!(entry.image.height <= MAX_SVG_DIMENSION);
        assert!(entry.image.data.len() <= crate::image_loader::MAX_DECODED_IMAGE_BYTES as usize);
    }

    #[test]
    fn every_icon_rasterizes_in_the_tint_color() {
        let tint = Some(Rgba::new(1.0, 0.0, 0.0, 1.0));
        for icon in rui_icons::ALL {
            let entry = rasterize_svg(icon.svg(), 24, 24, tint)
                .unwrap_or_else(|| panic!("{} does not parse", icon.name()));
            let pixels = entry.image.data.as_chunks::<4>().0;
            assert!(
                pixels.iter().any(|pixel| pixel[3] > 128),
                "{} is blank",
                icon.name()
            );
            assert!(
                pixels
                    .iter()
                    .all(|pixel| pixel[3] == 0 || (pixel[1], pixel[2]) == (0, 0)),
                "{} ignores the tint",
                icon.name()
            );
        }
    }
}
