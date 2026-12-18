//! Intrinsic image sizes for layout measurement.
//!
//! The image sizer service answers the intrinsic size of an image source from
//! header data only: the PNG IHDR chunk, the root `svg` tag attributes, or the
//! dimensions of in-memory RGBA pixels. Files are read partially (head bytes
//! only), so measuring never decodes pixel data. Results and failures are
//! cached in a bounded map.
//!
//! Install the service with `UiTree::set_image_sizer`; `App` and
//! `HeadlessApp` do this automatically.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::rc::Rc;

use rui_core::geom::Size;
use rui_core::scene::ImageSource;
use rui_core::tree::ImageSizer;

use crate::image_loader::{png_dimensions, skip_prolog};

/// Maximum number of cached size lookups, counting failures too.
const CACHE_LIMIT: usize = 256;

/// Maximum number of bytes read from an image file to find its size.
const HEAD_BYTES: u64 = 8192;

/// Returns the image sizer service for `UiTree::set_image_sizer`.
///
/// The closure answers intrinsic sizes from header data only and caches
/// results and failures in a bounded map, so repeated measure passes never
/// re-read or re-parse a source.
///
/// # Example
///
/// ```rust
/// use std::sync::Arc;
/// use rui_core::geom::Size;
/// use rui_core::scene::ImageSource;
/// use rui_render::image_size::image_sizer;
///
/// let sizer = image_sizer();
/// let source = ImageSource::Svg(Arc::from(
///     "<svg xmlns='http://www.w3.org/2000/svg' width='64' height='32'/>",
/// ));
/// assert_eq!(sizer(&source), Some(Size::new(64.0, 32.0)));
/// ```
pub fn image_sizer() -> ImageSizer {
    let svg_cache = RefCell::new(HashMap::<String, Option<Size>>::new());
    let file_cache = RefCell::new(HashMap::<String, Option<Size>>::new());
    Rc::new(move |source| match source {
        ImageSource::Rgba(image) => Some(Size::new(image.width as f32, image.height as f32)),
        ImageSource::Svg(markup) => cached(&svg_cache, markup, || svg_size(markup.as_bytes())),
        ImageSource::File(path) => cached(&file_cache, path, || file_size(path)),
    })
}

/// Returns the cached size for `key`, computing and storing it on a miss.
///
/// The cache holds failures too and evicts half of its entries when full, so
/// a flood of distinct sources stays bounded.
fn cached(
    cache: &RefCell<HashMap<String, Option<Size>>>,
    key: &str,
    compute: impl FnOnce() -> Option<Size>,
) -> Option<Size> {
    if let Some(hit) = cache.borrow().get(key) {
        return *hit;
    }
    let size = compute();
    let mut cache = cache.borrow_mut();
    if cache.len() >= CACHE_LIMIT {
        let evict: Vec<String> = cache.keys().take(CACHE_LIMIT / 2).cloned().collect();
        for key in evict {
            cache.remove(&key);
        }
    }
    cache.insert(key.to_string(), size);
    size
}

/// Reads the intrinsic size of an image file from its head bytes.
///
/// PNG files report their IHDR dimensions; SVG files report their root tag
/// size. Missing, unreadable, and unrecognized files return `None`.
fn file_size(path: &str) -> Option<Size> {
    // Reject paths that look like URLs; only local files are read.
    if path.contains("://") {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    if let Some((width, height)) = png_dimensions(&head) {
        return Some(Size::new(width as f32, height as f32));
    }
    svg_size(&head)
}

/// Parses the intrinsic size from an SVG document's root tag.
///
/// Absolute `width` and `height` attributes (unitless or `px`) win; percentage
/// values are ignored. Without them the `viewBox` width and height apply.
/// Handles a UTF-8 BOM, XML comments, declarations, and DOCTYPE before the
/// root element.
fn svg_size(data: &[u8]) -> Option<Size> {
    let rest = skip_prolog(data)?;
    if !rest.starts_with(b"<svg") && !rest.starts_with(b"<SVG") {
        return None;
    }
    let tag_end = rest.iter().position(|byte| *byte == b'>')?;
    let tag = std::str::from_utf8(&rest[..tag_end]).ok()?;
    let width = attribute(tag, "width").and_then(parse_svg_length);
    let height = attribute(tag, "height").and_then(parse_svg_length);
    if let (Some(width), Some(height)) = (width, height) {
        return Some(Size::new(width, height));
    }
    let view_box = attribute(tag, "viewBox")?;
    let parts: Vec<f32> = view_box
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter_map(|part| part.parse::<f32>().ok())
        .collect();
    if parts.len() != 4 {
        return None;
    }
    let (width, height) = (parts[2], parts[3]);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(Size::new(width, height))
}

/// Parses an SVG length attribute value.
///
/// Unitless and `px` values parse; percentages and other units return `None`.
fn parse_svg_length(value: &str) -> Option<f32> {
    let value = value.trim();
    let number = value.strip_suffix("px").unwrap_or(value);
    if number.ends_with('%') {
        return None;
    }
    let parsed = number.parse::<f32>().ok()?;
    (parsed.is_finite() && parsed > 0.0).then_some(parsed)
}

/// Finds an attribute value in a tag's text.
///
/// The attribute name must appear as a whole word followed by `=`; the value
/// may be single- or double-quoted.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let mut search = 0;
    while search < bytes.len() {
        let found = tag[search..].find(name)? + search;
        let before = found == 0 || bytes[found - 1].is_ascii_whitespace();
        let after = found + name.len();
        let after_ok =
            after >= bytes.len() || bytes[after].is_ascii_whitespace() || bytes[after] == b'=';
        if before && after_ok {
            let mut cursor = after;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < bytes.len() && (bytes[cursor] == b'"' || bytes[cursor] == b'\'') {
                    let quote = bytes[cursor];
                    let value_start = cursor + 1;
                    let value_end = bytes[value_start..]
                        .iter()
                        .position(|byte| *byte == quote)?
                        + value_start;
                    return Some(&tag[value_start..value_end]);
                }
            }
        }
        search = found + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::scene::Image;
    use std::sync::Arc;

    /// Creates a unique temp file path for a test.
    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir();
        let unique = format!(
            "rui_test_{}_{}_{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        dir.join(unique)
    }

    #[test]
    fn svg_size_reads_width_and_height() {
        let markup = b"<svg xmlns='http://www.w3.org/2000/svg' width='64' height='32'/>";
        assert_eq!(svg_size(markup), Some(Size::new(64.0, 32.0)));
        let markup = b"<svg width=\"20px\" height=\"10px\"></svg>";
        assert_eq!(svg_size(markup), Some(Size::new(20.0, 10.0)));
    }

    #[test]
    fn svg_size_falls_back_to_view_box() {
        let markup = b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 16'/>";
        assert_eq!(svg_size(markup), Some(Size::new(24.0, 16.0)));
        // Percentages are ignored, so the viewBox applies.
        let markup = b"<svg width='50%' height='50%' viewBox='0 0 24 16'/>";
        assert_eq!(svg_size(markup), Some(Size::new(24.0, 16.0)));
        // Comma-separated viewBox parts parse too.
        let markup = b"<svg viewBox=\"0,0,30,12\"/>";
        assert_eq!(svg_size(markup), Some(Size::new(30.0, 12.0)));
    }

    #[test]
    fn svg_size_skips_prolog() {
        let markup = b"\xef\xbb\xbf<?xml version='1.0'?><!-- comment --><!DOCTYPE svg><svg width='8' height='4'/>";
        assert_eq!(svg_size(markup), Some(Size::new(8.0, 4.0)));
    }

    #[test]
    fn svg_size_rejects_non_svg_and_broken_documents() {
        assert_eq!(svg_size(b"<html></html>"), None);
        assert_eq!(svg_size(b""), None);
        assert_eq!(svg_size(b"<svg width='0' height='4'/>"), None);
        assert_eq!(svg_size(b"<svg viewBox='0 0 24'/>"), None);
        assert_eq!(svg_size(b"<!-- unterminated"), None);
    }

    #[test]
    fn attribute_matches_whole_names_only() {
        let tag = "<svg stroke-width='2' width = \"64\" height='32'";
        assert_eq!(attribute(tag, "width"), Some("64"));
        assert_eq!(attribute(tag, "height"), Some("32"));
        assert_eq!(attribute(tag, "viewBox"), None);
    }

    #[test]
    fn sizer_answers_rgba_dimensions() {
        let sizer = image_sizer();
        let image = Image::new(3, 5, vec![0; 3 * 5 * 4]);
        let source = ImageSource::Rgba(Arc::new(image));
        assert_eq!(sizer(&source), Some(Size::new(3.0, 5.0)));
    }

    #[test]
    fn sizer_reads_svg_file_head() {
        let path = temp_path("size_svg");
        std::fs::write(
            &path,
            "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'/>",
        )
        .expect("write test file");
        let sizer = image_sizer();
        let source = ImageSource::File(Arc::from(path.to_string_lossy().as_ref()));
        assert_eq!(sizer(&source), Some(Size::new(40.0, 20.0)));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn sizer_reads_png_file_head() {
        let path = temp_path("size_png");
        let width = 7u32;
        let height = 3u32;
        let mut data = vec![0u8; (width * height * 4) as usize];
        for pixel in data.as_chunks_mut::<4>().0 {
            *pixel = [255, 0, 0, 255];
        }
        let size = tiny_skia::IntSize::from_wh(width, height).expect("valid size");
        let pixmap = tiny_skia::Pixmap::from_vec(data, size).expect("valid pixmap");
        std::fs::write(&path, pixmap.encode_png().expect("encode png")).expect("write test file");
        let sizer = image_sizer();
        let source = ImageSource::File(Arc::from(path.to_string_lossy().as_ref()));
        assert_eq!(sizer(&source), Some(Size::new(7.0, 3.0)));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn sizer_rejects_urls_and_missing_files() {
        let sizer = image_sizer();
        let url = ImageSource::File(Arc::from("https://example.com/a.png"));
        assert_eq!(sizer(&url), None);
        let missing = ImageSource::File(Arc::from("/nonexistent/rui_size_test.png"));
        assert_eq!(sizer(&missing), None);
        // The failure is cached; a second lookup answers the same.
        assert_eq!(sizer(&missing), None);
    }

    #[test]
    fn cache_holds_failures_and_computes_once() {
        let cache = RefCell::new(HashMap::<String, Option<Size>>::new());
        let calls = std::cell::Cell::new(0u32);
        let compute = || {
            calls.set(calls.get() + 1);
            None
        };
        assert_eq!(cached(&cache, "key", compute), None);
        assert_eq!(cached(&cache, "key", compute), None);
        assert_eq!(calls.get(), 1, "a cached failure is not recomputed");
    }

    #[test]
    fn cache_evicts_when_full() {
        let cache = RefCell::new(HashMap::<String, Option<Size>>::new());
        for index in 0..(CACHE_LIMIT * 2) {
            let key = format!("key{index}");
            cached(&cache, &key, || Some(Size::new(1.0, 1.0)));
        }
        let length = cache.borrow().len();
        assert!(
            length <= CACHE_LIMIT && length > 0,
            "cache stays bounded, got {length}"
        );
    }
}
