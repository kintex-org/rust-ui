//! File-based image loading with caching.
//!
//! [`ImageSource::File`] paths are loaded on first use and cached. PNG files
//! are decoded with tiny-skia after a dimension check on the IHDR header;
//! SVG files are read as text and rasterized through the existing SVG
//! pipeline. A missing or broken file is cached as a failure and never
//! retried, so a broken image does not cost I/O every frame.
//!
//! Loading is synchronous on first use — acceptable for v0.1 since images are
//! cached in GPU textures afterwards. JPEG is not decoded; no JPEG decoder is
//! in the allowed dependency set. Applications that need non-blocking loads
//! or JPEG should pre-decode and use [`ImageSource::Rgba`].
//!
//! The cache is bounded by total decoded bytes (64 MiB). Every entry records
//! the frame it was last used in; when the limit is exceeded, the oldest
//! entry not used in the current frame is evicted. Entries used in the
//! current frame are never evicted, so a frame whose visible images together
//! exceed the limit keeps them instead of re-decoding every frame. Failed
//! loads are cached separately and bounded by count, so byte pressure never
//! evicts them and they are not retried every frame.
//!
//! [`ImageSource::File`]: rui_core::scene::ImageSource::File
//! [`ImageSource::Rgba`]: rui_core::scene::ImageSource::Rgba

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use rui_core::scene::Image;

/// Maximum file size accepted for image loading (16 MiB).
const MAX_IMAGE_FILE_BYTES: u64 = 16 << 20;

/// Maximum decoded image dimension in pixels. Prevents decompression bombs
/// where a small file expands to gigabytes of pixel data.
const MAX_IMAGE_DIMENSION: u32 = 16_384;

/// Maximum total decoded bytes held in the cache (64 MiB).
const MAX_CACHE_BYTES: usize = 64 << 20;

/// Maximum number of cached load failures. Failures cost no bytes, so they
/// are bounded by count instead of by the byte limit.
const MAX_CACHE_FAILURES: usize = 64;

/// Result of loading an image file.
#[derive(Clone)]
pub(crate) enum FileLoadResult {
    /// Successfully decoded PNG pixels.
    Loaded(Arc<Image>),
    /// SVG file source text, to be rasterized by the SVG pipeline.
    Svg(Arc<str>),
    /// The file could not be read or decoded. Cached to avoid retries.
    Failed,
}

impl FileLoadResult {
    /// Approximate memory held by this entry in bytes.
    fn byte_size(&self) -> usize {
        match self {
            FileLoadResult::Loaded(image) => image.data.len(),
            FileLoadResult::Svg(text) => text.len(),
            FileLoadResult::Failed => 0,
        }
    }
}

/// One cached load result with the frame it was last used in.
struct FileCacheEntry {
    /// Loaded image or SVG source text. Failures live in [`FileImageCache::failed`].
    result: FileLoadResult,
    /// Frame index when this entry was last used.
    last_used: u64,
}

/// Cache of loaded image files keyed by path, bounded by total bytes.
///
/// Loaded images and SVG sources live in `entries` and record their last-used
/// frame. Eviction removes the oldest entry not used in the current frame;
/// entries used in the current frame are never evicted, so the byte limit may
/// be exceeded rather than re-decoding visible images every frame. Failed
/// loads live in `failed` (path → last-used frame) and are bounded by count.
pub(crate) struct FileImageCache {
    entries: HashMap<String, FileCacheEntry>,
    failed: HashMap<String, u64>,
    total_bytes: usize,
    max_bytes: usize,
}

impl Default for FileImageCache {
    fn default() -> Self {
        Self::with_limit(MAX_CACHE_BYTES)
    }
}

impl FileImageCache {
    /// Creates a cache with a custom byte limit (used by tests).
    pub(crate) fn with_limit(max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            failed: HashMap::new(),
            total_bytes: 0,
            max_bytes,
        }
    }

    /// Loads an image file, caching the result (success or failure).
    ///
    /// Returns the cached result on subsequent calls and records `frame` as
    /// the last-used frame. When the cache exceeds the byte limit, the oldest
    /// entries not used in the current frame are evicted; when every entry is
    /// in use, the limit is exceeded instead of evicting visible images.
    pub(crate) fn load(&mut self, path: &str, frame: u64) -> FileLoadResult {
        if let Some(entry) = self.entries.get_mut(path) {
            entry.last_used = frame;
            return entry.result.clone();
        }
        if let Some(last_used) = self.failed.get_mut(path) {
            *last_used = frame;
            return FileLoadResult::Failed;
        }
        match load_image_file(path) {
            FileLoadResult::Failed => {
                self.record_failure(path, frame);
                FileLoadResult::Failed
            }
            result => {
                self.total_bytes += result.byte_size();
                self.entries.insert(
                    path.to_string(),
                    FileCacheEntry {
                        result: result.clone(),
                        last_used: frame,
                    },
                );
                self.evict_to_limit(frame);
                result
            }
        }
    }

    /// Records a load failure, bounded by count rather than bytes.
    fn record_failure(&mut self, path: &str, frame: u64) {
        if self.failed.len() >= MAX_CACHE_FAILURES
            && !self.failed.contains_key(path)
            && let Some(oldest) = self
                .failed
                .iter()
                .min_by_key(|(_, last_used)| *last_used)
                .map(|(path, _)| path.clone())
        {
            self.failed.remove(&oldest);
        }
        self.failed.insert(path.to_string(), frame);
    }

    /// Evicts the oldest entries not used in the current frame until the cache
    /// is within the byte limit. When every entry was used in the current
    /// frame, eviction stops and the limit is exceeded.
    fn evict_to_limit(&mut self, frame: u64) {
        while self.total_bytes > self.max_bytes {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.last_used < frame)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(path, _)| path.clone());
            let Some(oldest) = oldest else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.total_bytes -= removed.result.byte_size();
            }
        }
    }

    /// Number of cached entries (loaded or failed).
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len() + self.failed.len()
    }
}

/// Reads the PNG IHDR dimensions without full decoding.
///
/// Returns `(width, height)` or `None` if the header is invalid.
pub(crate) fn png_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    // PNG signature (8 bytes) + IHDR length (4) + "IHDR" (4) + width (4) + height (4)
    if data.len() < 24 {
        return None;
    }
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    // IHDR must be the first chunk.
    if &data[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let height = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    Some((width, height))
}

/// Skips the prolog before an SVG root element.
///
/// Handles a UTF-8 BOM, whitespace, XML comments, XML declarations, and
/// DOCTYPE declarations. Returns the remaining data starting at the root
/// element, or `None` when a construct is unterminated.
pub(crate) fn skip_prolog(data: &[u8]) -> Option<&[u8]> {
    let mut rest = data;
    // Skip UTF-8 BOM.
    if rest.starts_with(b"\xef\xbb\xbf") {
        rest = &rest[3..];
    }
    // Skip whitespace, comments, XML declarations, and DOCTYPE.
    loop {
        // Skip leading whitespace.
        let start = rest
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .unwrap_or(rest.len());
        rest = &rest[start..];
        if rest.starts_with(b"<!--") {
            if let Some(end) = find_subslice(rest, b"-->") {
                rest = &rest[end + 3..];
                continue;
            }
            return None;
        }
        if rest.starts_with(b"<?xml") {
            if let Some(end) = find_subslice(rest, b"?>") {
                rest = &rest[end + 2..];
                continue;
            }
            return None;
        }
        if rest.starts_with(b"<!DOCTYPE") || rest.starts_with(b"<!doctype") {
            if let Some(end) = find_subslice(rest, b">") {
                rest = &rest[end + 1..];
                continue;
            }
            return None;
        }
        break;
    }
    Some(rest)
}

/// Detects whether the data is an SVG file.
///
/// Handles UTF-8 BOM, XML comments, and DOCTYPE declarations before the
/// root `<svg>` element.
fn is_svg_data(data: &[u8]) -> bool {
    skip_prolog(data).is_some_and(|rest| rest.starts_with(b"<svg") || rest.starts_with(b"<SVG"))
}

/// Finds a subslice and returns the index of its start.
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Loads and decodes an image file.
///
/// Returns `Failed` for missing files, unreadable files, oversized files,
/// oversized dimensions, unsupported formats, and decode errors. Never panics.
fn load_image_file(path: &str) -> FileLoadResult {
    let file_path = Path::new(path);
    // Reject paths that look like URLs; only local files are loaded.
    if path.contains("://") {
        return FileLoadResult::Failed;
    }
    let metadata = match std::fs::metadata(file_path) {
        Ok(meta) => meta,
        Err(_) => return FileLoadResult::Failed,
    };
    if metadata.len() > MAX_IMAGE_FILE_BYTES {
        return FileLoadResult::Failed;
    }
    let data = match std::fs::read(file_path) {
        Ok(data) => data,
        Err(_) => return FileLoadResult::Failed,
    };
    // Detect PNG by magic bytes and check dimensions before decoding.
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let Some((width, height)) = png_dimensions(&data) else {
            return FileLoadResult::Failed;
        };
        if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION
        {
            return FileLoadResult::Failed;
        }
        // Check that the decoded size is reasonable (width * height * 4 bytes).
        let decoded_bytes = width as u64 * height as u64 * 4;
        if decoded_bytes > MAX_IMAGE_FILE_BYTES * 4 {
            return FileLoadResult::Failed;
        }
        return decode_png(&data);
    }
    // Detect SVG with BOM, comments, and DOCTYPE handling.
    if is_svg_data(&data) {
        match String::from_utf8(data) {
            Ok(text) => return FileLoadResult::Svg(Arc::from(text)),
            Err(_) => return FileLoadResult::Failed,
        }
    }
    FileLoadResult::Failed
}

/// Decodes PNG bytes into a straight-alpha RGBA8 image.
fn decode_png(data: &[u8]) -> FileLoadResult {
    match tiny_skia::Pixmap::decode_png(data) {
        Ok(pixmap) => {
            let width = pixmap.width();
            let height = pixmap.height();
            let pixels = pixmap.take_demultiplied();
            FileLoadResult::Loaded(Arc::new(Image::new(width, height, pixels)))
        }
        Err(_) => FileLoadResult::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Writes a solid-color PNG of the given size and returns its path.
    fn write_png(name: &str, width: u32, height: u32, rgba: [u8; 4]) -> std::path::PathBuf {
        let path = temp_path(name);
        let mut data = vec![0u8; (width * height * 4) as usize];
        for pixel in data.as_chunks_mut::<4>().0 {
            *pixel = rgba;
        }
        let size = tiny_skia::IntSize::from_wh(width, height).expect("valid size");
        let pixmap = tiny_skia::Pixmap::from_vec(data, size).expect("valid pixmap");
        let png = pixmap.encode_png().expect("encode png");
        std::fs::write(&path, png).expect("write test file");
        path
    }

    #[test]
    fn missing_file_is_cached_as_failed() {
        let mut cache = FileImageCache::default();
        let result = cache.load("/nonexistent/path/to/image.png", 1);
        assert!(matches!(result, FileLoadResult::Failed));
        let result2 = cache.load("/nonexistent/path/to/image.png", 2);
        assert!(matches!(result2, FileLoadResult::Failed));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn url_like_paths_are_rejected() {
        let mut cache = FileImageCache::default();
        assert!(matches!(
            cache.load("https://example.com/image.png", 1),
            FileLoadResult::Failed
        ));
        assert!(matches!(
            cache.load("file:///etc/passwd", 1),
            FileLoadResult::Failed
        ));
    }

    #[test]
    fn empty_path_is_failed() {
        let mut cache = FileImageCache::default();
        assert!(matches!(cache.load("", 1), FileLoadResult::Failed));
    }

    #[test]
    fn invalid_png_data_is_failed() {
        let path = temp_path("invalid_png");
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend_from_slice(b"not a valid png");
        std::fs::write(&path, &data).expect("write test file");
        let mut cache = FileImageCache::default();
        assert!(matches!(
            cache.load(path.to_str().unwrap(), 1),
            FileLoadResult::Failed
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn png_with_oversized_dimensions_is_rejected() {
        // Craft a PNG header with huge dimensions.
        let path = temp_path("huge_png");
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend_from_slice(&13u32.to_be_bytes()); // IHDR length
        data.extend_from_slice(b"IHDR");
        data.extend_from_slice(&100_000u32.to_be_bytes()); // width
        data.extend_from_slice(&100_000u32.to_be_bytes()); // height
        data.extend_from_slice(&[8, 6, 0, 0, 0]); // bit depth, color type, etc.
        std::fs::write(&path, &data).expect("write test file");
        let mut cache = FileImageCache::default();
        assert!(matches!(
            cache.load(path.to_str().unwrap(), 1),
            FileLoadResult::Failed
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn svg_with_bom_is_detected() {
        let path = temp_path("bom_svg");
        let mut data = b"\xef\xbb\xbf".to_vec();
        data.extend_from_slice(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
        std::fs::write(&path, &data).expect("write test file");
        let mut cache = FileImageCache::default();
        assert!(matches!(
            cache.load(path.to_str().unwrap(), 1),
            FileLoadResult::Svg(_)
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn svg_with_comment_and_doctype_is_detected() {
        let path = temp_path("doctype_svg");
        let content = b"<?xml version='1.0'?><!-- comment --><!DOCTYPE svg><svg xmlns='http://www.w3.org/2000/svg'/>";
        std::fs::write(&path, content).expect("write test file");
        let mut cache = FileImageCache::default();
        assert!(matches!(
            cache.load(path.to_str().unwrap(), 1),
            FileLoadResult::Svg(_)
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn png_dimensions_parsed_from_ihdr() {
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend_from_slice(&13u32.to_be_bytes());
        data.extend_from_slice(b"IHDR");
        data.extend_from_slice(&640u32.to_be_bytes());
        data.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(png_dimensions(&data), Some((640, 480)));
    }

    #[test]
    fn cache_evicts_when_over_byte_limit() {
        let mut cache = FileImageCache::with_limit(1024);
        // Insert entries directly to test eviction without file I/O.
        for i in 0..100u64 {
            let image = Arc::new(Image::new(16, 16, vec![0u8; 16 * 16 * 4]));
            cache.total_bytes += image.data.len();
            cache.entries.insert(
                format!("key_{i}"),
                FileCacheEntry {
                    result: FileLoadResult::Loaded(image),
                    last_used: i,
                },
            );
        }
        // Frame 1000: every entry was last used in an earlier frame.
        cache.evict_to_limit(1000);
        assert!(cache.total_bytes <= cache.max_bytes);
    }

    #[test]
    fn visible_images_survive_eviction_pressure_across_frames() {
        // Three large images (16 KiB each) plus one small image together
        // exceed the 40 KiB limit.
        let large: Vec<std::path::PathBuf> = (0..3)
            .map(|i| write_png(&format!("large_{i}"), 64, 64, [255, 0, 0, 255]))
            .collect();
        let small = write_png("small", 4, 4, [0, 255, 0, 255]);
        let mut cache = FileImageCache::with_limit(40 * 1024);
        // Frame 1: load all four. None may be evicted because every entry is
        // used in the current frame; the limit is exceeded instead.
        for path in &large {
            assert!(matches!(
                cache.load(path.to_str().unwrap(), 1),
                FileLoadResult::Loaded(_)
            ));
        }
        assert!(matches!(
            cache.load(small.to_str().unwrap(), 1),
            FileLoadResult::Loaded(_)
        ));
        assert_eq!(cache.entries.len(), 4);
        assert!(cache.total_bytes > cache.max_bytes);
        // Remove the files: any reload would now fail.
        for path in large.iter().chain(std::iter::once(&small)) {
            std::fs::remove_file(path).ok();
        }
        // Frame 2: every load must hit the cache instead of re-decoding.
        for path in &large {
            assert!(matches!(
                cache.load(path.to_str().unwrap(), 2),
                FileLoadResult::Loaded(_)
            ));
        }
        assert!(matches!(
            cache.load(small.to_str().unwrap(), 2),
            FileLoadResult::Loaded(_)
        ));
        assert_eq!(cache.entries.len(), 4);
    }

    #[test]
    fn evicts_oldest_entry_not_used_in_current_frame() {
        let a = write_png("evict_a", 64, 64, [255, 0, 0, 255]);
        let b = write_png("evict_b", 64, 64, [0, 255, 0, 255]);
        let c = write_png("evict_c", 64, 64, [0, 0, 255, 255]);
        let (a, b, c) = (
            a.to_str().unwrap().to_string(),
            b.to_str().unwrap().to_string(),
            c.to_str().unwrap().to_string(),
        );
        let mut cache = FileImageCache::with_limit(40 * 1024);
        cache.load(&a, 1);
        cache.load(&b, 2);
        // Frame 3: only `c` is visible. Inserting it exceeds the limit, so
        // the oldest entry not used in frame 3 (`a`) is evicted.
        assert!(matches!(cache.load(&c, 3), FileLoadResult::Loaded(_)));
        assert!(!cache.entries.contains_key(&a));
        assert!(cache.entries.contains_key(&b));
        assert!(cache.entries.contains_key(&c));
        assert!(cache.total_bytes <= cache.max_bytes);
        for path in [&a, &b, &c] {
            std::fs::remove_file(path).ok();
        }
    }

    #[test]
    fn oversized_single_image_is_kept_and_returned() {
        // One image alone exceeds the limit. It must still be returned and
        // cached (it is used in the current frame), not evicted and not
        // panicked on.
        let big = write_png("big", 128, 128, [255, 0, 0, 255]);
        let big = big.to_str().unwrap().to_string();
        let mut cache = FileImageCache::with_limit(4 * 1024);
        assert!(matches!(cache.load(&big, 1), FileLoadResult::Loaded(_)));
        assert!(cache.entries.contains_key(&big));
        std::fs::remove_file(&big).ok();
        // The next frame still hits the cache instead of re-decoding.
        assert!(matches!(cache.load(&big, 2), FileLoadResult::Loaded(_)));
    }

    #[test]
    fn cached_failure_survives_byte_pressure_and_is_not_retried() {
        let path = temp_path("late_file");
        let path = path.to_str().unwrap().to_string();
        let mut cache = FileImageCache::with_limit(4 * 1024);
        assert!(matches!(cache.load(&path, 1), FileLoadResult::Failed));
        // Byte pressure from real images must not evict the failure.
        let big = write_png("pressure", 128, 128, [255, 0, 0, 255]);
        let big = big.to_str().unwrap().to_string();
        assert!(matches!(cache.load(&big, 2), FileLoadResult::Loaded(_)));
        assert!(cache.failed.contains_key(&path));
        // Create the file after the failed load: the cached failure wins and
        // the file is not retried.
        let png = write_png("late_file_data", 4, 4, [0, 255, 0, 255]);
        std::fs::rename(&png, &path).expect("rename test file");
        assert!(matches!(cache.load(&path, 3), FileLoadResult::Failed));
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&big).ok();
    }

    #[test]
    fn failures_are_bounded_by_count() {
        let mut cache = FileImageCache::default();
        for i in 0..(MAX_CACHE_FAILURES + 8) {
            cache.load(&format!("/nonexistent/failure_{i}.png"), i as u64 + 1);
        }
        assert!(cache.failed.len() <= MAX_CACHE_FAILURES);
    }
}
