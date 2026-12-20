//! Intrinsic image sizes for layout measurement.
//!
//! The image sizer service answers the intrinsic size of an image source from
//! header data only: PNG IHDR, JPEG SOF with EXIF orientation, WebP headers,
//! the root `svg` tag attributes, or the dimensions of in-memory RGBA pixels.
//! Files are read partially (head bytes only), so measuring never decodes pixel
//! data. Results are cached in a bounded map; file entries key on metadata so
//! changed files re-measure.
//!
//! Install the service with `UiTree::set_image_sizer`; `App` and
//! `HeadlessApp` do this automatically.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::hash::Hash;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::rc::Rc;
use std::time::SystemTime;

use image::metadata::Orientation;
use rui_core::geom::Size;
use rui_core::scene::{EncodedImage, ImageId, ImageSource};
use rui_core::tree::ImageSizer;

use crate::image_loader::{MAX_ENCODED_BYTES, png_dimensions, skip_prolog, valid_dimensions};

/// Maximum number of cached size lookups, counting failures too.
const CACHE_LIMIT: usize = 256;

/// Maximum number of bytes read from an SVG file to find its size.
const HEAD_BYTES: u64 = 128 * 1024;

/// Maximum number of header segments walked in a JPEG or WebP container.
const MAX_HEADER_SEGMENTS: usize = 256;

/// Maximum EXIF metadata bytes read per segment to find orientation.
const MAX_EXIF_BYTES: u64 = 64 * 1024;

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
    let file_cache = RefCell::new(FileSizeCache::new());
    let encoded_cache = RefCell::new(HashMap::<ImageId, Option<Size>>::new());
    Rc::new(move |source| match source {
        ImageSource::Rgba(image) => Some(Size::new(image.width as f32, image.height as f32)),
        ImageSource::Svg(markup) => cached(&svg_cache, markup, || svg_size(markup.as_bytes())),
        ImageSource::File(path) => cached_file(&file_cache, path, || file_size(path)),
        ImageSource::Encoded(image) => {
            cached_encoded(&encoded_cache, image, || bytes_size(image.bytes()))
        }
    })
}

/// Cached file size keyed by path and tied to the file's metadata signature.
type FileSizeCache = HashMap<String, (Option<FileSignature>, Option<Size>)>;

/// Metadata used to invalidate a cached file size when the file changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileSignature {
    len: u64,
    modified: Option<SystemTime>,
}

fn file_signature(path: &str) -> Option<FileSignature> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(FileSignature {
        len: metadata.len(),
        modified: metadata.modified().ok(),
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
    insert_bounded(cache, key.to_string(), size);
    size
}

fn insert_bounded<K: Eq + Hash + Clone>(
    cache: &RefCell<HashMap<K, Option<Size>>>,
    key: K,
    size: Option<Size>,
) {
    let mut cache = cache.borrow_mut();
    if cache.len() >= CACHE_LIMIT {
        let evict: Vec<K> = cache.keys().take(CACHE_LIMIT / 2).cloned().collect();
        for key in evict {
            cache.remove(&key);
        }
    }
    cache.insert(key, size);
}

fn cached_encoded(
    cache: &RefCell<HashMap<ImageId, Option<Size>>>,
    image: &EncodedImage,
    compute: impl FnOnce() -> Option<Size>,
) -> Option<Size> {
    let id = image.id();
    if let Some(hit) = cache.borrow().get(&id) {
        return *hit;
    }
    let size = compute();
    insert_bounded(cache, id, size);
    size
}

fn cached_file(
    cache: &RefCell<FileSizeCache>,
    path: &str,
    compute: impl FnOnce() -> Option<Size>,
) -> Option<Size> {
    let signature = if path.contains("://") {
        None
    } else {
        file_signature(path)
    };
    if let Some((cached_signature, hit)) = cache.borrow().get(path)
        && *cached_signature == signature
    {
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
    cache.insert(path.to_string(), (signature, size));
    size
}

/// Reads the intrinsic size of a regular image file by seeking headers.
///
/// PNG, JPEG, WebP, and SVG headers are detected by content. Missing,
/// non-regular, oversized, unreadable, and unrecognized files return `None`.
#[cfg(test)]
pub(crate) fn file_size_for_test(path: &str) -> Option<Size> {
    file_size(path)
}

fn file_size(path: &str) -> Option<Size> {
    if path.contains("://") || path.is_empty() {
        return None;
    }
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_ENCODED_BYTES {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || opened.len() > MAX_ENCODED_BYTES {
        return None;
    }
    let len = opened.len();
    let mut prefix = [0u8; 16];
    let read = file.read(&mut prefix).ok()?;
    let prefix = &prefix[..read];
    if prefix.starts_with(b"\x89PNG\r\n\x1a\n") {
        file.seek(SeekFrom::Start(0)).ok()?;
        let mut header = [0u8; 24];
        file.read_exact(&mut header).ok()?;
        let (width, height) = png_dimensions(&header)?;
        return normalized_size(width, height, None);
    }
    if prefix.starts_with(&[0xFF, 0xD8]) {
        let (width, height, orientation) = jpeg_header_reader(&mut file, len)?;
        return normalized_size(width, height, Some(orientation));
    }
    if prefix.len() >= 12 && &prefix[..4] == b"RIFF" && &prefix[8..12] == b"WEBP" {
        let (width, height, orientation) = webp_header_reader(&mut file, len)?;
        return normalized_size(width, height, Some(orientation));
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut head = Vec::new();
    file.take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    svg_size(&head)
}

/// Answers the intrinsic size from encoded bytes (in-memory or a file head).
fn bytes_size(data: &[u8]) -> Option<Size> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let (width, height) = png_dimensions(data)?;
        return normalized_size(width, height, None);
    }
    if data.starts_with(&[0xFF, 0xD8]) {
        let mut cursor = Cursor::new(data);
        let (width, height, orientation) = jpeg_header_reader(&mut cursor, data.len() as u64)?;
        return normalized_size(width, height, Some(orientation));
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        let mut cursor = Cursor::new(data);
        let (width, height, orientation) = webp_header_reader(&mut cursor, data.len() as u64)?;
        return normalized_size(width, height, Some(orientation));
    }
    svg_size(data)
}

fn normalized_size(width: u32, height: u32, orientation: Option<Orientation>) -> Option<Size> {
    if !valid_dimensions(width, height) {
        return None;
    }
    let swap = matches!(
        orientation,
        Some(
            Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH
        )
    );
    let (width, height) = if swap {
        (height, width)
    } else {
        (width, height)
    };
    Some(Size::new(width as f32, height as f32))
}

/// Parses dimensions and EXIF orientation from a JPEG stream by seeking segments.
fn jpeg_header_reader<R: Read + Seek>(reader: &mut R, len: u64) -> Option<(u32, u32, Orientation)> {
    reader.seek(SeekFrom::Start(0)).ok()?;
    let mut soi = [0u8; 2];
    reader.read_exact(&mut soi).ok()?;
    if soi != [0xFF, 0xD8] {
        return None;
    }
    let mut position = 2u64;
    let mut dimensions = None;
    let mut orientation = Orientation::NoTransforms;
    let mut segments = 0usize;
    while position + 1 < len && segments < MAX_HEADER_SEGMENTS {
        reader.seek(SeekFrom::Start(position)).ok()?;
        let mut first = [0u8; 1];
        if reader.read_exact(&mut first).is_err() {
            break;
        }
        if first[0] != 0xFF {
            position += 1;
            continue;
        }
        let mut cursor = position + 1;
        let marker = loop {
            if cursor >= len {
                return None;
            }
            reader.seek(SeekFrom::Start(cursor)).ok()?;
            let mut byte = [0u8; 1];
            reader.read_exact(&mut byte).ok()?;
            cursor += 1;
            if byte[0] != 0xFF {
                break byte[0];
            }
        };
        segments += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            position = cursor;
            continue;
        }
        if cursor + 2 > len {
            break;
        }
        reader.seek(SeekFrom::Start(cursor)).ok()?;
        let mut length_bytes = [0u8; 2];
        reader.read_exact(&mut length_bytes).ok()?;
        let segment_len = usize::from(u16::from_be_bytes(length_bytes));
        if segment_len < 2 {
            break;
        }
        let segment_end = cursor.checked_add(segment_len as u64)?;
        if segment_end > len {
            break;
        }
        let payload_start = cursor + 2;
        let payload_len = (segment_len - 2) as u64;
        if marker == 0xE1 && payload_len >= 6 {
            let read_len = payload_len.min(MAX_EXIF_BYTES) as usize;
            reader.seek(SeekFrom::Start(payload_start)).ok()?;
            let mut payload = vec![0u8; read_len];
            if reader.read_exact(&mut payload).is_ok()
                && payload.len() >= 6
                && &payload[..6] == b"Exif\0\0"
                && let Some(parsed) = Orientation::from_exif_chunk(&payload[6..])
            {
                orientation = parsed;
            }
        } else if (0xC0..=0xCF).contains(&marker)
            && !matches!(marker, 0xC4 | 0xC8 | 0xCC)
            && payload_len >= 5
        {
            reader.seek(SeekFrom::Start(payload_start)).ok()?;
            let mut sof = [0u8; 5];
            if reader.read_exact(&mut sof).is_ok() {
                let height = u32::from(u16::from_be_bytes([sof[1], sof[2]]));
                let width = u32::from(u16::from_be_bytes([sof[3], sof[4]]));
                dimensions = Some((width, height));
            }
        }
        position = segment_end;
    }
    let (width, height) = dimensions?;
    Some((width, height, orientation))
}

/// Parses dimensions and EXIF orientation from a WebP stream by seeking chunks.
fn webp_header_reader<R: Read + Seek>(reader: &mut R, len: u64) -> Option<(u32, u32, Orientation)> {
    reader.seek(SeekFrom::Start(0)).ok()?;
    let mut header = [0u8; 12];
    reader.read_exact(&mut header).ok()?;
    if &header[..4] != b"RIFF" || &header[8..12] != b"WEBP" {
        return None;
    }
    let mut position = 12u64;
    let mut dimensions = None;
    let mut orientation = Orientation::NoTransforms;
    let mut segments = 0usize;
    while position + 8 <= len && segments < MAX_HEADER_SEGMENTS {
        reader.seek(SeekFrom::Start(position)).ok()?;
        let mut chunk_header = [0u8; 8];
        if reader.read_exact(&mut chunk_header).is_err() {
            break;
        }
        let size = u64::from(u32::from_le_bytes([
            chunk_header[4],
            chunk_header[5],
            chunk_header[6],
            chunk_header[7],
        ]));
        let data_start = position + 8;
        let data_end = data_start.checked_add(size)?;
        match &chunk_header[..4] {
            b"VP8 " if size >= 10 && data_start + 10 <= len => {
                reader.seek(SeekFrom::Start(data_start)).ok()?;
                let mut payload = [0u8; 10];
                reader.read_exact(&mut payload).ok()?;
                if payload[3..6] == [0x9D, 0x01, 0x2A] {
                    let width = u32::from(u16::from_le_bytes([payload[6], payload[7]]) & 0x3FFF);
                    let height = u32::from(u16::from_le_bytes([payload[8], payload[9]]) & 0x3FFF);
                    dimensions = Some((width, height));
                }
            }
            b"VP8L" if size >= 5 && data_start + 5 <= len => {
                reader.seek(SeekFrom::Start(data_start)).ok()?;
                let mut payload = [0u8; 5];
                reader.read_exact(&mut payload).ok()?;
                if payload[0] == 0x2F {
                    let bits = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
                    let width = (bits & 0x3FFF) + 1;
                    let height = ((bits >> 14) & 0x3FFF) + 1;
                    dimensions = Some((width, height));
                }
            }
            b"VP8X" if size >= 10 && data_start + 10 <= len => {
                reader.seek(SeekFrom::Start(data_start)).ok()?;
                let mut payload = [0u8; 10];
                reader.read_exact(&mut payload).ok()?;
                let width = 1 + u32::from_le_bytes([payload[4], payload[5], payload[6], 0]);
                let height = 1 + u32::from_le_bytes([payload[7], payload[8], payload[9], 0]);
                dimensions = Some((width, height));
            }
            b"EXIF" if size > 0 => {
                let read_len =
                    size.min(MAX_EXIF_BYTES).min(len.saturating_sub(data_start)) as usize;
                if read_len > 0 {
                    reader.seek(SeekFrom::Start(data_start)).ok()?;
                    let mut payload = vec![0u8; read_len];
                    if reader.read_exact(&mut payload).is_ok() {
                        let exif = if payload.starts_with(b"Exif\0\0") {
                            &payload[6..]
                        } else {
                            &payload[..]
                        };
                        if let Some(parsed) = Orientation::from_exif_chunk(exif) {
                            orientation = parsed;
                        }
                    }
                }
            }
            _ => {}
        }
        if data_end > len {
            break;
        }
        position = data_end + (size & 1);
        segments += 1;
    }
    let (width, height) = dimensions?;
    Some((width, height, orientation))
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
        let markup = b"<svg width='50%' height='50%' viewBox='0 0 24 16'/>";
        assert_eq!(svg_size(markup), Some(Size::new(24.0, 16.0)));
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
    fn sizer_reads_jpeg_and_webp_headers_from_bytes() {
        // Minimal JPEG header with SOF0 40x20.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
        jpeg.extend_from_slice(&20_u16.to_be_bytes());
        jpeg.extend_from_slice(&40_u16.to_be_bytes());
        jpeg.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xFF, 0xD9]);
        let source = ImageSource::Encoded(EncodedImage::new(jpeg));
        assert_eq!(image_sizer()(&source), Some(Size::new(40.0, 20.0)));

        // Minimal WebP VP8X header for 30x10.
        let mut webp = b"RIFF\x16\x00\x00\x00WEBPVP8X".to_vec();
        webp.extend_from_slice(&10u32.to_le_bytes());
        webp.push(0);
        webp.extend_from_slice(&[0, 0, 0]);
        let width_minus_one = 29_u32.to_le_bytes();
        let height_minus_one = 9_u32.to_le_bytes();
        webp.extend_from_slice(&width_minus_one[..3]);
        webp.extend_from_slice(&height_minus_one[..3]);
        let source = ImageSource::Encoded(EncodedImage::new(webp));
        assert_eq!(image_sizer()(&source), Some(Size::new(30.0, 10.0)));
    }

    #[test]
    fn sizer_applies_exif_orientation_to_jpeg_dimensions() {
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42_u16.to_le_bytes());
        tiff.extend_from_slice(&8_u32.to_le_bytes());
        tiff.extend_from_slice(&1_u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&6_u16.to_le_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend_from_slice(&tiff);
        let length = u16::try_from(payload.len() + 2).expect("small exif");
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&length.to_be_bytes());
        jpeg.extend_from_slice(&payload);
        jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        jpeg.extend_from_slice(&20_u16.to_be_bytes());
        jpeg.extend_from_slice(&40_u16.to_be_bytes());
        jpeg.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xFF, 0xD9]);
        let source = ImageSource::Encoded(EncodedImage::new(jpeg));
        assert_eq!(image_sizer()(&source), Some(Size::new(20.0, 40.0)));
    }

    #[test]
    fn sizer_rejects_oversized_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&100_000u32.to_be_bytes());
        png.extend_from_slice(&100_000u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        let source = ImageSource::Encoded(EncodedImage::new(png));
        assert_eq!(image_sizer()(&source), None);
    }

    #[test]
    fn file_size_reads_large_webp_headers_seeked() {
        for (name, header) in [
            ("lossy", {
                let mut chunk = vec![0u8, 0, 0, 0x9D, 0x01, 0x2A];
                chunk.extend_from_slice(&320_u16.to_le_bytes());
                chunk.extend_from_slice(&200_u16.to_le_bytes());
                chunk.resize(200_000, 0);
                (b"VP8 ", chunk)
            }),
            ("lossless", {
                let bits: u32 = (320 - 1) | ((200 - 1) << 14);
                let mut chunk = vec![0x2F];
                chunk.extend_from_slice(&bits.to_le_bytes());
                chunk.resize(200_000, 0);
                (b"VP8L", chunk)
            }),
        ] {
            let path = temp_path(&format!("large_webp_{name}"));
            let (fourcc, chunk) = header;
            let mut bytes = b"RIFF".to_vec();
            let riff_size = 4 + 8 + chunk.len();
            bytes.extend_from_slice(&(riff_size as u32).to_le_bytes());
            bytes.extend_from_slice(b"WEBP");
            bytes.extend_from_slice(fourcc);
            bytes.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&chunk);
            std::fs::write(&path, &bytes).expect("write WebP");
            let source = ImageSource::File(Arc::from(path.to_string_lossy().as_ref()));
            assert_eq!(
                image_sizer()(&source),
                Some(Size::new(320.0, 200.0)),
                "{name}"
            );
            std::fs::remove_file(&path).ok();
        }
    }

    #[test]
    fn file_size_reads_jpeg_metadata_larger_than_head_limit() {
        let path = temp_path("large_metadata_jpeg");
        let mut bytes = vec![0xFF, 0xD8];
        for _ in 0..4 {
            bytes.extend_from_slice(&[0xFF, 0xE2, 0xFF, 0xFF]);
            bytes.extend_from_slice(&vec![0u8; 65_533]);
        }
        bytes.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        bytes.extend_from_slice(&20_u16.to_be_bytes());
        bytes.extend_from_slice(&40_u16.to_be_bytes());
        bytes.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xFF, 0xD9]);
        assert!(bytes.len() > 128 * 1024);
        std::fs::write(&path, &bytes).expect("write JPEG");
        let source = ImageSource::File(Arc::from(path.to_string_lossy().as_ref()));
        assert_eq!(image_sizer()(&source), Some(Size::new(40.0, 20.0)));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn file_size_reads_real_encoded_jpeg_and_webp_files() {
        let rgba = image::RgbaImage::from_pixel(12, 7, image::Rgba([10, 20, 30, 255]));
        let rgb = image::RgbImage::from_pixel(12, 7, image::Rgb([10, 20, 30]));
        for (name, format, encoded) in [
            (
                "jpg",
                image::ImageFormat::Jpeg,
                image::DynamicImage::ImageRgb8(rgb),
            ),
            (
                "webp",
                image::ImageFormat::WebP,
                image::DynamicImage::ImageRgba8(rgba),
            ),
        ] {
            let path = temp_path(&format!("real_format_{name}"));
            let mut bytes = Vec::new();
            encoded
                .write_to(&mut Cursor::new(&mut bytes), format)
                .expect("encode image");
            std::fs::write(&path, bytes).expect("write image");
            let source = ImageSource::File(Arc::from(path.to_string_lossy().as_ref()));
            assert_eq!(image_sizer()(&source), Some(Size::new(12.0, 7.0)), "{name}");
            std::fs::remove_file(&path).ok();
        }
    }

    #[test]
    fn file_size_reads_webp_exif_after_pixel_data() {
        let path = temp_path("late_exif_webp");
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42_u16.to_le_bytes());
        tiff.extend_from_slice(&8_u32.to_le_bytes());
        tiff.extend_from_slice(&1_u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&6_u16.to_le_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        let mut exif = b"Exif\0\0".to_vec();
        exif.extend_from_slice(&tiff);

        let mut pixel_chunk = vec![0u8, 0, 0, 0x9D, 0x01, 0x2A];
        pixel_chunk.extend_from_slice(&2_u16.to_le_bytes());
        pixel_chunk.extend_from_slice(&1_u16.to_le_bytes());
        pixel_chunk.resize(200_000, 0);
        let mut bytes = b"RIFF".to_vec();
        let riff_size = 4 + 8 + pixel_chunk.len() + 8 + exif.len() + (exif.len() & 1);
        bytes.extend_from_slice(&(riff_size as u32).to_le_bytes());
        bytes.extend_from_slice(b"WEBP");
        bytes.extend_from_slice(b"VP8 ");
        bytes.extend_from_slice(&(pixel_chunk.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&pixel_chunk);
        bytes.extend_from_slice(b"EXIF");
        bytes.extend_from_slice(&(exif.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&exif);
        if exif.len() & 1 == 1 {
            bytes.push(0);
        }
        std::fs::write(&path, &bytes).expect("write WebP");
        let source = ImageSource::File(Arc::from(path.to_string_lossy().as_ref()));
        assert_eq!(
            image_sizer()(&source),
            Some(Size::new(1.0, 2.0)),
            "EXIF rotation swaps intrinsic dimensions"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn sizer_rejects_urls_and_missing_files() {
        let sizer = image_sizer();
        let url = ImageSource::File(Arc::from("https://example.com/a.png"));
        assert_eq!(sizer(&url), None);
        let missing = ImageSource::File(Arc::from("/nonexistent/rui_size_test.png"));
        assert_eq!(sizer(&missing), None);
        assert_eq!(sizer(&missing), None);
    }

    #[test]
    fn sizer_rechecks_a_changed_file() {
        let path = temp_path("changed_svg");
        std::fs::write(
            &path,
            "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='5'/>",
        )
        .expect("write file");
        let path_str = path.to_string_lossy().into_owned();
        let sizer = image_sizer();
        let source = ImageSource::File(Arc::from(path_str.as_str()));
        assert_eq!(sizer(&source), Some(Size::new(10.0, 5.0)));
        std::fs::write(
            &path,
            "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='7'/>",
        )
        .expect("rewrite file");
        assert_eq!(sizer(&source), Some(Size::new(30.0, 7.0)));
        std::fs::remove_file(&path).ok();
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
