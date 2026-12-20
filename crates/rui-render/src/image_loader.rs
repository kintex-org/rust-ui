//! Image loading, content-based decoding, and bounded caching.
//!
//! File paths and encoded bytes are decoded on a bounded worker pool. The
//! format is detected from the content: PNG via tiny-skia, JPEG and WebP via
//! the `image` crate, and SVG as text for the existing SVG rasterizer.
//! Pre-decoded RGBA images bypass decoding entirely.
//!
//! Limits are checked before pixel allocation: encoded bytes (16 MiB),
//! dimensions (16,384 pixels per side), decoded bytes per image (64 MiB), the
//! total decoded cache (64 MiB), and the number of cached failures and pending
//! jobs. Corrupt or truncated input returns a failure instead of panicking.
//!
//! JPEG orientation from EXIF is applied to the decoded pixels. Failed files
//! are cached with a backoff and retried when the file metadata (size or
//! modification time) changes or the backoff expires. In synchronous mode,
//! used by the headless test harness for deterministic captures, decoding
//! happens inline instead of on the worker pool.

use std::collections::HashMap;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Waker;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use image::{ImageDecoder as _, ImageFormat, metadata::Orientation};
use rui_core::scene::{EncodedImage, Image, ImageId};

/// Maximum encoded size accepted for file or in-memory image bytes (16 MiB).
pub(crate) const MAX_ENCODED_BYTES: u64 = 16 << 20;

/// Maximum image dimension in pixels per side.
pub(crate) const MAX_IMAGE_DIMENSION: u32 = 16_384;

/// Maximum decoded size of a single image (64 MiB).
pub(crate) const MAX_DECODED_IMAGE_BYTES: u64 = 64 << 20;

/// Maximum total decoded bytes held in caches (64 MiB).
const MAX_CACHE_BYTES: usize = 64 << 20;

/// Maximum number of cached load failures across files and encoded bytes.
const MAX_CACHE_FAILURES: usize = 64;

/// Maximum number of file or encoded loads waiting for a worker.
const MAX_PENDING_JOBS: usize = 64;

/// Maximum number of decode worker threads per renderer.
const MAX_WORKERS: usize = 4;

/// Initial delay before retrying a failed file load.
const RETRY_BASE: Duration = Duration::from_millis(500);

/// Maximum delay between retries of an unchanged failed file.
const RETRY_MAX: Duration = Duration::from_secs(30);

/// How images are decoded by the renderer.
///
/// # Example
///
/// ```rust
/// use rui_render::image_loader::ImageLoadingMode;
///
/// assert_eq!(ImageLoadingMode::default(), ImageLoadingMode::Async);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageLoadingMode {
    /// Decode on the bounded worker pool and wake the UI thread on completion.
    #[default]
    Async,
    /// Decode inline on the calling thread; used by deterministic headless tests.
    Sync,
}

/// Result of loading an image source.
#[derive(Clone)]
pub(crate) enum ImageLoadResult {
    /// Successfully decoded RGBA pixels.
    Loaded(Arc<Image>),
    /// SVG source text, to be rasterized by the SVG pipeline.
    Svg(Arc<str>),
    /// The source could not be read or decoded.
    Failed,
}

impl ImageLoadResult {
    fn byte_size(&self) -> usize {
        match self {
            Self::Loaded(image) => image.data.len(),
            Self::Svg(text) => text.len(),
            Self::Failed => 0,
        }
    }
}

/// Outcome of looking up an image source in the loader.
pub(crate) enum ImageLoadOutcome {
    /// The image is ready (decoded pixels or SVG text).
    Loaded(ImageLoadResult),
    /// A background decode is in progress; draw nothing for now.
    Pending,
    /// The source failed to load; draw nothing.
    Failed,
}

/// Metadata used to detect a changed failed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileMeta {
    len: u64,
    modified: Option<SystemTime>,
}

fn file_meta(path: &str) -> Option<FileMeta> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(FileMeta {
        len: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

/// Returns whether dimensions fit the limits checked before allocation.
pub(crate) fn valid_dimensions(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return false;
    }
    width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .is_some_and(|bytes| u64::from(bytes) <= MAX_DECODED_IMAGE_BYTES)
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
    if rest.starts_with(b"\xef\xbb\xbf") {
        rest = &rest[3..];
    }
    loop {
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
pub(crate) fn is_svg_data(data: &[u8]) -> bool {
    skip_prolog(data).is_some_and(|rest| rest.starts_with(b"<svg") || rest.starts_with(b"<SVG"))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn is_jpeg_data(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8, 0xFF])
}

fn is_webp_data(data: &[u8]) -> bool {
    data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

/// Decodes image bytes detected by content.
fn decode_bytes(data: &[u8]) -> ImageLoadResult {
    if data.is_empty() || data.len() as u64 > MAX_ENCODED_BYTES {
        return ImageLoadResult::Failed;
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let Some((width, height)) = png_dimensions(data) else {
            return ImageLoadResult::Failed;
        };
        if !valid_dimensions(width, height) {
            return ImageLoadResult::Failed;
        }
        return decode_png(data);
    }
    if is_jpeg_data(data) {
        return decode_with_image(data, ImageFormat::Jpeg);
    }
    if is_webp_data(data) {
        return decode_with_image(data, ImageFormat::WebP);
    }
    if is_svg_data(data) {
        return match String::from_utf8(data.to_vec()) {
            Ok(text) => ImageLoadResult::Svg(Arc::from(text)),
            Err(_) => ImageLoadResult::Failed,
        };
    }
    ImageLoadResult::Failed
}

/// Decodes PNG bytes into straight-alpha RGBA8 pixels.
fn decode_png(data: &[u8]) -> ImageLoadResult {
    let decoded = catch_unwind(AssertUnwindSafe(|| {
        tiny_skia::Pixmap::decode_png(data).map(|pixmap| {
            let width = pixmap.width();
            let height = pixmap.height();
            let pixels = pixmap.take_demultiplied();
            Image::new(width, height, pixels)
        })
    }));
    match decoded {
        Ok(Ok(image))
            if valid_dimensions(image.width, image.height)
                && image.data.len() == image.width as usize * image.height as usize * 4 =>
        {
            ImageLoadResult::Loaded(Arc::new(image))
        }
        _ => ImageLoadResult::Failed,
    }
}

/// Decodes JPEG or WebP bytes with the `image` crate and applies EXIF orientation.
fn decode_with_image(data: &[u8], format: ImageFormat) -> ImageLoadResult {
    let decoded = catch_unwind(AssertUnwindSafe(|| -> Option<Image> {
        let reader = image::ImageReader::with_format(Cursor::new(data), format);
        let mut decoder = reader.into_decoder().ok()?;
        let (width, height) = decoder.dimensions();
        if !valid_dimensions(width, height) {
            return None;
        }
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut dynamic = image::DynamicImage::from_decoder(decoder).ok()?;
        dynamic.apply_orientation(orientation);
        let rgba = dynamic.into_rgba8();
        let (width, height) = rgba.dimensions();
        if !valid_dimensions(width, height) {
            return None;
        }
        let pixels = rgba.into_raw();
        if pixels.len() != width as usize * height as usize * 4 {
            return None;
        }
        Some(Image::new(width, height, pixels))
    }));
    match decoded {
        Ok(Some(image)) => ImageLoadResult::Loaded(Arc::new(image)),
        _ => ImageLoadResult::Failed,
    }
}

/// Reads and decodes one image file, returning metadata for retry checks.
fn decode_file(path: &str) -> (ImageLoadResult, Option<FileMeta>) {
    if path.contains("://") || path.is_empty() {
        return (ImageLoadResult::Failed, None);
    }
    let meta = file_meta(path);
    let Some(meta) = meta else {
        return (ImageLoadResult::Failed, None);
    };
    if meta.len > MAX_ENCODED_BYTES {
        return (ImageLoadResult::Failed, Some(meta));
    }
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(_) => return (ImageLoadResult::Failed, Some(meta)),
    };
    (decode_bytes(&data), Some(meta))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone)]
enum CompletionKey {
    File(String),
    Encoded(ImageId),
}

struct DecodeJob {
    job_id: u64,
    key: CompletionKey,
    payload: JobPayload,
}

enum JobPayload {
    File(String),
    Encoded(EncodedImage),
}

struct DecodeCompletion {
    job_id: u64,
    key: CompletionKey,
    result: ImageLoadResult,
    meta: Option<FileMeta>,
    #[cfg(test)]
    worker_thread: thread::ThreadId,
}

impl DecodeJob {
    fn run(self) -> DecodeCompletion {
        let (result, meta) = match self.payload {
            JobPayload::File(path) => decode_file(&path),
            JobPayload::Encoded(image) => (decode_bytes(image.bytes()), None),
        };
        DecodeCompletion {
            job_id: self.job_id,
            key: self.key,
            result,
            meta,
            #[cfg(test)]
            worker_thread: thread::current().id(),
        }
    }
}

/// Bounded worker pool for image decoding.
struct DecodePool {
    jobs: Option<Sender<DecodeJob>>,
    results: Receiver<DecodeCompletion>,
    result_tx: Sender<DecodeCompletion>,
    workers: Vec<JoinHandle<()>>,
    wake: Arc<Mutex<Option<Waker>>>,
    wake_flag: Arc<AtomicBool>,
    in_flight: usize,
}

impl DecodePool {
    fn new() -> Self {
        let (result_tx, results) = mpsc::channel();
        Self {
            jobs: None,
            results,
            result_tx,
            workers: Vec::new(),
            wake: Arc::new(Mutex::new(None)),
            wake_flag: Arc::new(AtomicBool::new(false)),
            in_flight: 0,
        }
    }

    fn ensure_workers(&mut self) {
        if self.jobs.is_some() {
            return;
        }
        let (job_tx, job_rx) = mpsc::channel::<DecodeJob>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let count = thread::available_parallelism()
            .map(|parallelism| parallelism.get())
            .unwrap_or(1)
            .clamp(1, MAX_WORKERS);
        for index in 0..count {
            let receiver = Arc::clone(&job_rx);
            let results = self.result_tx.clone();
            let wake = Arc::clone(&self.wake);
            let wake_flag = Arc::clone(&self.wake_flag);
            let handle = thread::Builder::new()
                .name(format!("rui-image-decode-{index}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let guard = lock(&receiver);
                            guard.recv()
                        };
                        let Ok(job) = job else {
                            break;
                        };
                        let completion = job.run();
                        if results.send(completion).is_err() {
                            break;
                        }
                        wake_flag.store(true, Ordering::Release);
                        let waker = lock(&wake).clone();
                        if let Some(waker) = waker {
                            waker.wake_by_ref();
                        }
                    }
                });
            match handle {
                Ok(handle) => self.workers.push(handle),
                Err(_) => break,
            }
        }
        if !self.workers.is_empty() {
            self.jobs = Some(job_tx);
        }
    }

    fn submit(&mut self, job: DecodeJob) -> bool {
        self.ensure_workers();
        let Some(sender) = &self.jobs else {
            return false;
        };
        if sender.send(job).is_err() {
            return false;
        }
        self.in_flight += 1;
        true
    }

    fn drain_results(&mut self) -> Vec<DecodeCompletion> {
        let mut completions = Vec::new();
        while let Ok(completion) = self.results.try_recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            completions.push(completion);
        }
        completions
    }

    fn set_waker(&self, waker: Waker) {
        *lock(&self.wake) = Some(waker);
    }

    fn take_wakeup(&self) -> bool {
        self.wake_flag.swap(false, Ordering::AcqRel)
    }
}

impl Drop for DecodePool {
    fn drop(&mut self) {
        self.jobs.take();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

enum FileEntryState {
    Loaded(ImageLoadResult),
    Pending {
        job_id: u64,
        next_backoff: Duration,
    },
    Failed {
        meta: Option<FileMeta>,
        retry_at: Instant,
        backoff: Duration,
    },
}

struct FileEntry {
    state: FileEntryState,
    last_used: u64,
}

enum EncodedEntryState {
    Loaded(ImageLoadResult),
    Pending { job_id: u64 },
    Failed,
}

struct EncodedEntry {
    state: EncodedEntryState,
    last_used: u64,
}

/// Cached image loader with a bounded decode worker pool.
pub(crate) struct ImageLoader {
    mode: ImageLoadingMode,
    files: HashMap<String, FileEntry>,
    encoded: HashMap<ImageId, EncodedEntry>,
    total_bytes: usize,
    max_bytes: usize,
    pending_count: usize,
    next_job_id: u64,
    pool: DecodePool,
    #[cfg(test)]
    last_decode_thread: Option<thread::ThreadId>,
}

impl Default for ImageLoader {
    fn default() -> Self {
        Self::with_mode(ImageLoadingMode::Async)
    }
}

impl ImageLoader {
    pub(crate) fn with_mode(mode: ImageLoadingMode) -> Self {
        Self::with_mode_and_limit(mode, MAX_CACHE_BYTES)
    }

    pub(crate) fn with_mode_and_limit(mode: ImageLoadingMode, max_bytes: usize) -> Self {
        Self {
            mode,
            files: HashMap::new(),
            encoded: HashMap::new(),
            total_bytes: 0,
            max_bytes,
            pending_count: 0,
            next_job_id: 1,
            pool: DecodePool::new(),
            #[cfg(test)]
            last_decode_thread: None,
        }
    }

    pub(crate) fn set_mode(&mut self, mode: ImageLoadingMode) {
        self.mode = mode;
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        self.pool.set_waker(waker);
    }

    pub(crate) fn take_wakeup(&self) -> bool {
        self.pool.take_wakeup()
    }

    pub(crate) fn next_retry_at(&self) -> Option<Instant> {
        self.files
            .values()
            .filter_map(|entry| match &entry.state {
                FileEntryState::Failed { retry_at, .. } => Some(*retry_at),
                _ => None,
            })
            .min()
    }

    #[cfg(test)]
    pub(crate) fn cache_bytes(&self) -> usize {
        self.total_bytes
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.files.len() + self.encoded.len()
    }

    #[cfg(test)]
    pub(crate) fn last_decode_thread(&self) -> Option<thread::ThreadId> {
        self.last_decode_thread
    }

    fn next_job(&mut self) -> u64 {
        let job_id = self.next_job_id;
        self.next_job_id = self.next_job_id.wrapping_add(1);
        job_id
    }

    fn make_room_for_job(&mut self) {
        while self.pending_count >= MAX_PENDING_JOBS {
            let oldest_file = self
                .files
                .iter()
                .filter(|(_, entry)| matches!(entry.state, FileEntryState::Pending { .. }))
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(path, _)| path.clone());
            let oldest_encoded = self
                .encoded
                .iter()
                .filter(|(_, entry)| matches!(entry.state, EncodedEntryState::Pending { .. }))
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(id, _)| *id);
            match (oldest_file, oldest_encoded) {
                (Some(path), Some(id)) => {
                    let file_used = self.files.get(&path).map_or(u64::MAX, |e| e.last_used);
                    let encoded_used = self.encoded.get(&id).map_or(u64::MAX, |e| e.last_used);
                    if file_used <= encoded_used {
                        self.files.remove(&path);
                    } else {
                        self.encoded.remove(&id);
                    }
                }
                (Some(path), None) => {
                    self.files.remove(&path);
                }
                (None, Some(id)) => {
                    self.encoded.remove(&id);
                }
                (None, None) => break,
            }
            self.pending_count = self.pending_count.saturating_sub(1);
        }
    }

    fn failure_count(&self) -> usize {
        let files = self
            .files
            .values()
            .filter(|entry| matches!(entry.state, FileEntryState::Failed { .. }))
            .count();
        let encoded = self
            .encoded
            .values()
            .filter(|entry| matches!(entry.state, EncodedEntryState::Failed))
            .count();
        files + encoded
    }

    fn evict_failed_if_needed(&mut self, keep_file: Option<&str>, keep_encoded: Option<ImageId>) {
        while self.failure_count() >= MAX_CACHE_FAILURES {
            let oldest_file = self
                .files
                .iter()
                .filter(|(path, entry)| {
                    matches!(entry.state, FileEntryState::Failed { .. })
                        && keep_file != Some(path.as_str())
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(path, entry)| (path.clone(), entry.last_used));
            let oldest_encoded = self
                .encoded
                .iter()
                .filter(|(id, entry)| {
                    matches!(entry.state, EncodedEntryState::Failed) && keep_encoded != Some(**id)
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(id, entry)| (*id, entry.last_used));
            match (oldest_file, oldest_encoded) {
                (Some((path, file_used)), Some((id, encoded_used))) => {
                    if file_used <= encoded_used {
                        self.files.remove(&path);
                    } else {
                        self.encoded.remove(&id);
                    }
                }
                (Some((path, _)), None) => {
                    self.files.remove(&path);
                }
                (None, Some((id, _))) => {
                    self.encoded.remove(&id);
                }
                (None, None) => break,
            }
        }
    }

    /// Applies completed background decodes and releases expired pending entries.
    pub(crate) fn process_completions(&mut self, frame: u64, now: Instant) {
        let completions = self.pool.drain_results();
        for completion in completions {
            #[cfg(test)]
            {
                self.last_decode_thread = Some(completion.worker_thread);
            }
            match completion.key {
                CompletionKey::File(path) => {
                    let next_backoff = self.files.get(&path).and_then(|entry| match entry.state {
                        FileEntryState::Pending {
                            job_id,
                            next_backoff,
                        } if job_id == completion.job_id => Some(next_backoff),
                        _ => None,
                    });
                    let Some(next_backoff) = next_backoff else {
                        continue;
                    };
                    self.finish_pending_file(&path);
                    match completion.result {
                        ImageLoadResult::Failed => {
                            self.set_file_failed(&path, completion.meta, now, next_backoff, frame);
                        }
                        result => {
                            self.set_file_loaded(&path, result, frame);
                        }
                    }
                }
                CompletionKey::Encoded(id) => {
                    let valid = self.encoded.get(&id).is_some_and(|entry| {
                        matches!(
                            entry.state,
                            EncodedEntryState::Pending { job_id } if job_id == completion.job_id
                        )
                    });
                    if !valid {
                        continue;
                    }
                    self.finish_pending_encoded(id);
                    if matches!(completion.result, ImageLoadResult::Failed) {
                        self.set_encoded_failed(id, frame);
                    } else {
                        self.set_encoded_loaded(id, completion.result, frame);
                    }
                }
            }
        }
    }

    fn finish_pending_file(&mut self, path: &str) {
        if let Some(entry) = self.files.get(path)
            && matches!(entry.state, FileEntryState::Pending { .. })
        {
            self.pending_count = self.pending_count.saturating_sub(1);
        }
    }

    fn finish_pending_encoded(&mut self, id: ImageId) {
        if let Some(entry) = self.encoded.get(&id)
            && matches!(entry.state, EncodedEntryState::Pending { .. })
        {
            self.pending_count = self.pending_count.saturating_sub(1);
        }
    }

    fn set_file_loaded(&mut self, path: &str, result: ImageLoadResult, frame: u64) {
        let bytes = result.byte_size();
        if let Some(entry) = self.files.get_mut(path)
            && let FileEntryState::Loaded(old) =
                std::mem::replace(&mut entry.state, FileEntryState::Loaded(result.clone()))
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        self.total_bytes += bytes;
        self.files.insert(
            path.to_string(),
            FileEntry {
                state: FileEntryState::Loaded(result),
                last_used: frame,
            },
        );
        self.evict_to_limit(frame);
    }

    fn set_file_failed(
        &mut self,
        path: &str,
        meta: Option<FileMeta>,
        now: Instant,
        backoff: Duration,
        frame: u64,
    ) {
        self.evict_failed_if_needed(Some(path), None);
        self.files.insert(
            path.to_string(),
            FileEntry {
                state: FileEntryState::Failed {
                    meta,
                    retry_at: now + backoff,
                    backoff,
                },
                last_used: frame,
            },
        );
    }

    fn set_encoded_loaded(&mut self, id: ImageId, result: ImageLoadResult, frame: u64) {
        let bytes = result.byte_size();
        if let Some(entry) = self.encoded.get_mut(&id)
            && let EncodedEntryState::Loaded(old) =
                std::mem::replace(&mut entry.state, EncodedEntryState::Loaded(result.clone()))
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        self.total_bytes += bytes;
        self.encoded.insert(
            id,
            EncodedEntry {
                state: EncodedEntryState::Loaded(result),
                last_used: frame,
            },
        );
        self.evict_to_limit(frame);
    }

    fn set_encoded_failed(&mut self, id: ImageId, frame: u64) {
        self.evict_failed_if_needed(None, Some(id));
        self.encoded.insert(
            id,
            EncodedEntry {
                state: EncodedEntryState::Failed,
                last_used: frame,
            },
        );
    }

    /// Evicts the oldest loaded entries not used in `frame` until under the limit.
    fn evict_to_limit(&mut self, frame: u64) {
        while self.total_bytes > self.max_bytes {
            let file = self
                .files
                .iter()
                .filter(|(_, entry)| {
                    matches!(entry.state, FileEntryState::Loaded(_)) && entry.last_used < frame
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(path, entry)| (path.clone(), entry.last_used));
            let encoded = self
                .encoded
                .iter()
                .filter(|(_, entry)| {
                    matches!(entry.state, EncodedEntryState::Loaded(_)) && entry.last_used < frame
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(id, entry)| (*id, entry.last_used));
            match (file, encoded) {
                (Some((path, file_used)), Some((id, encoded_used))) => {
                    if file_used <= encoded_used {
                        self.remove_file(&path);
                    } else {
                        self.remove_encoded(id);
                    }
                }
                (Some((path, _)), None) => {
                    self.remove_file(&path);
                }
                (None, Some((id, _))) => {
                    self.remove_encoded(id);
                }
                (None, None) => break,
            }
        }
    }

    fn remove_file(&mut self, path: &str) {
        if let Some(removed) = self.files.remove(path) {
            match removed.state {
                FileEntryState::Loaded(result) => {
                    self.total_bytes = self.total_bytes.saturating_sub(result.byte_size());
                }
                FileEntryState::Pending { .. } => {
                    self.pending_count = self.pending_count.saturating_sub(1);
                }
                FileEntryState::Failed { .. } => {}
            }
        }
    }

    fn remove_encoded(&mut self, id: ImageId) {
        if let Some(removed) = self.encoded.remove(&id) {
            match removed.state {
                EncodedEntryState::Loaded(result) => {
                    self.total_bytes = self.total_bytes.saturating_sub(result.byte_size());
                }
                EncodedEntryState::Pending { .. } => {
                    self.pending_count = self.pending_count.saturating_sub(1);
                }
                EncodedEntryState::Failed => {}
            }
        }
    }

    /// Loads a file source, submitting a background job when needed.
    pub(crate) fn load_file(&mut self, path: &str, frame: u64, now: Instant) -> ImageLoadOutcome {
        if let Some(entry) = self.files.get_mut(path) {
            entry.last_used = frame;
            match &entry.state {
                FileEntryState::Loaded(result) => {
                    return ImageLoadOutcome::Loaded(result.clone());
                }
                FileEntryState::Pending { .. } => return ImageLoadOutcome::Pending,
                FileEntryState::Failed {
                    meta,
                    retry_at,
                    backoff,
                } => {
                    let meta = *meta;
                    let retry_at = *retry_at;
                    let backoff = *backoff;
                    let current = file_meta(path);
                    let changed = current != meta;
                    if !changed && now < retry_at {
                        return ImageLoadOutcome::Failed;
                    }
                    let next_backoff = if changed {
                        RETRY_BASE
                    } else {
                        (backoff * 2).min(RETRY_MAX)
                    };
                    if self.mode == ImageLoadingMode::Sync {
                        let (result, new_meta) = decode_file(path);
                        match &result {
                            ImageLoadResult::Failed => {
                                self.set_file_failed(path, new_meta, now, next_backoff, frame);
                                return ImageLoadOutcome::Failed;
                            }
                            _ => {
                                let result = result.clone();
                                self.set_file_loaded(path, result.clone(), frame);
                                return ImageLoadOutcome::Loaded(result);
                            }
                        }
                    }
                    let job_id = self.next_job();
                    self.make_room_for_job();
                    let job = DecodeJob {
                        job_id,
                        key: CompletionKey::File(path.to_string()),
                        payload: JobPayload::File(path.to_string()),
                    };
                    if !self.pool.submit(job) {
                        return ImageLoadOutcome::Failed;
                    }
                    self.pending_count += 1;
                    self.files.insert(
                        path.to_string(),
                        FileEntry {
                            state: FileEntryState::Pending {
                                job_id,
                                next_backoff,
                            },
                            last_used: frame,
                        },
                    );
                    return ImageLoadOutcome::Pending;
                }
            }
        }
        if self.mode == ImageLoadingMode::Sync {
            let (result, meta) = decode_file(path);
            match &result {
                ImageLoadResult::Failed => {
                    self.set_file_failed(path, meta, now, RETRY_BASE, frame);
                    ImageLoadOutcome::Failed
                }
                _ => {
                    let result = result.clone();
                    self.set_file_loaded(path, result.clone(), frame);
                    ImageLoadOutcome::Loaded(result)
                }
            }
        } else {
            self.make_room_for_job();
            let job_id = self.next_job();
            let job = DecodeJob {
                job_id,
                key: CompletionKey::File(path.to_string()),
                payload: JobPayload::File(path.to_string()),
            };
            if !self.pool.submit(job) {
                return ImageLoadOutcome::Failed;
            }
            self.pending_count += 1;
            self.files.insert(
                path.to_string(),
                FileEntry {
                    state: FileEntryState::Pending {
                        job_id,
                        next_backoff: RETRY_BASE,
                    },
                    last_used: frame,
                },
            );
            ImageLoadOutcome::Pending
        }
    }

    /// Loads an encoded in-memory source, submitting a background job when needed.
    pub(crate) fn load_encoded(
        &mut self,
        image: &EncodedImage,
        frame: u64,
        now: Instant,
    ) -> ImageLoadOutcome {
        let id = image.id();
        if let Some(entry) = self.encoded.get_mut(&id) {
            entry.last_used = frame;
            return match &entry.state {
                EncodedEntryState::Loaded(result) => ImageLoadOutcome::Loaded(result.clone()),
                EncodedEntryState::Pending { .. } => ImageLoadOutcome::Pending,
                EncodedEntryState::Failed => ImageLoadOutcome::Failed,
            };
        }
        if image.is_empty() || image.len() as u64 > MAX_ENCODED_BYTES {
            self.set_encoded_failed(id, frame);
            return ImageLoadOutcome::Failed;
        }
        if self.mode == ImageLoadingMode::Sync {
            let result = decode_bytes(image.bytes());
            match &result {
                ImageLoadResult::Failed => {
                    self.set_encoded_failed(id, frame);
                    ImageLoadOutcome::Failed
                }
                _ => {
                    let result = result.clone();
                    self.set_encoded_loaded(id, result.clone(), frame);
                    ImageLoadOutcome::Loaded(result)
                }
            }
        } else {
            self.make_room_for_job();
            let job_id = self.next_job();
            let job = DecodeJob {
                job_id,
                key: CompletionKey::Encoded(id),
                payload: JobPayload::Encoded(image.clone()),
            };
            if !self.pool.submit(job) {
                return ImageLoadOutcome::Failed;
            }
            self.pending_count += 1;
            self.encoded.insert(
                id,
                EncodedEntry {
                    state: EncodedEntryState::Pending { job_id },
                    last_used: frame,
                },
            );
            let _ = now;
            ImageLoadOutcome::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static UNIQUE: AtomicUsize = AtomicUsize::new(1);

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir();
        let unique = format!(
            "rui_test_{}_{}_{}",
            name,
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::Relaxed)
        );
        dir.join(unique)
    }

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

    fn rgba_image(width: u32, height: u32, pixels: &[[u8; 4]]) -> image::RgbaImage {
        let mut data = Vec::with_capacity(pixels.len() * 4);
        for pixel in pixels {
            data.extend_from_slice(pixel);
        }
        image::RgbaImage::from_raw(width, height, data).expect("valid image")
    }

    fn encode_jpeg(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
        let image = image::DynamicImage::ImageRgba8(rgba_image(width, height, pixels));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .expect("encode jpeg");
        bytes
    }

    fn encode_webp(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
        let image = image::DynamicImage::ImageRgba8(rgba_image(width, height, pixels));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::WebP)
            .expect("encode webp");
        bytes
    }

    /// Inserts an EXIF APP1 segment with the given orientation after JPEG SOI.
    fn jpeg_with_exif_orientation(mut jpeg: Vec<u8>, orientation: u16) -> Vec<u8> {
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42_u16.to_le_bytes());
        tiff.extend_from_slice(&8_u32.to_le_bytes());
        tiff.extend_from_slice(&1_u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend_from_slice(&tiff);
        let length = u16::try_from(payload.len() + 2).expect("small exif");
        let mut segment = vec![0xFF, 0xE1];
        segment.extend_from_slice(&length.to_be_bytes());
        segment.extend_from_slice(&payload);
        jpeg.splice(2..2, segment);
        jpeg
    }

    fn sync_loader() -> ImageLoader {
        ImageLoader::with_mode(ImageLoadingMode::Sync)
    }

    #[test]
    fn missing_file_is_cached_as_failed() {
        let mut loader = sync_loader();
        let now = Instant::now();
        assert!(matches!(
            loader.load_file("/nonexistent/path/to/image.png", 1, now),
            ImageLoadOutcome::Failed
        ));
        assert!(matches!(
            loader.load_file("/nonexistent/path/to/image.png", 2, now),
            ImageLoadOutcome::Failed
        ));
        assert_eq!(loader.len(), 1);
    }

    #[test]
    fn url_like_paths_are_rejected() {
        let mut loader = sync_loader();
        let now = Instant::now();
        assert!(matches!(
            loader.load_file("https://example.com/image.png", 1, now),
            ImageLoadOutcome::Failed
        ));
        assert!(matches!(
            loader.load_file("file:///etc/passwd", 1, now),
            ImageLoadOutcome::Failed
        ));
    }

    #[test]
    fn empty_path_is_failed() {
        let mut loader = sync_loader();
        assert!(matches!(
            loader.load_file("", 1, Instant::now()),
            ImageLoadOutcome::Failed
        ));
    }

    #[test]
    fn invalid_png_data_is_failed() {
        let path = temp_path("invalid_png");
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend_from_slice(b"not a valid png");
        std::fs::write(&path, &data).expect("write test file");
        let mut loader = sync_loader();
        assert!(matches!(
            loader.load_file(path.to_str().unwrap(), 1, Instant::now()),
            ImageLoadOutcome::Failed
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn png_with_oversized_dimensions_is_rejected() {
        let path = temp_path("huge_png");
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend_from_slice(&13u32.to_be_bytes());
        data.extend_from_slice(b"IHDR");
        data.extend_from_slice(&100_000u32.to_be_bytes());
        data.extend_from_slice(&100_000u32.to_be_bytes());
        data.extend_from_slice(&[8, 6, 0, 0, 0]);
        std::fs::write(&path, &data).expect("write test file");
        let mut loader = sync_loader();
        assert!(matches!(
            loader.load_file(path.to_str().unwrap(), 1, Instant::now()),
            ImageLoadOutcome::Failed
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn svg_with_bom_is_detected() {
        let path = temp_path("bom_svg");
        let mut data = b"\xef\xbb\xbf".to_vec();
        data.extend_from_slice(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
        std::fs::write(&path, &data).expect("write test file");
        let mut loader = sync_loader();
        assert!(matches!(
            loader.load_file(path.to_str().unwrap(), 1, Instant::now()),
            ImageLoadOutcome::Loaded(ImageLoadResult::Svg(_))
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn svg_with_comment_and_doctype_is_detected() {
        let path = temp_path("doctype_svg");
        let content = b"<?xml version='1.0'?><!-- comment --><!DOCTYPE svg><svg xmlns='http://www.w3.org/2000/svg'/>";
        std::fs::write(&path, content).expect("write test file");
        let mut loader = sync_loader();
        assert!(matches!(
            loader.load_file(path.to_str().unwrap(), 1, Instant::now()),
            ImageLoadOutcome::Loaded(ImageLoadResult::Svg(_))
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
    fn decodes_png_jpeg_and_webp_by_content_not_extension() {
        let pixels = [[255, 0, 0, 255], [0, 255, 0, 255]];
        let jpeg = encode_jpeg(2, 1, &pixels);
        let webp = encode_webp(2, 1, &pixels);
        for (name, bytes, expected) in [
            (
                "png",
                {
                    let path = write_png("content_png", 2, 1, [255, 0, 0, 255]);
                    let data = std::fs::read(&path).expect("read png");
                    std::fs::remove_file(&path).ok();
                    data
                },
                [255, 0, 0, 255],
            ),
            ("jpeg", jpeg, [255, 0, 0, 255]),
            ("webp", webp, [255, 0, 0, 255]),
        ] {
            let path = temp_path("mismatched_extension");
            let with_wrong_name = path.with_extension("txt");
            std::fs::write(&with_wrong_name, &bytes).expect("write test file");
            let mut loader = sync_loader();
            let outcome = loader.load_file(with_wrong_name.to_str().unwrap(), 1, Instant::now());
            match outcome {
                ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(image)) => {
                    assert_eq!((image.width, image.height), (2, 1), "{name}");
                    if name == "jpeg" {
                        assert!(image.data[0] > 245 && image.data[1] < 20, "{name}");
                        assert_eq!(image.data[3], 255, "{name}");
                    } else {
                        assert_eq!(image.data[..4], expected, "{name}");
                    }
                }
                _ => panic!("{name} should decode"),
            }
            std::fs::remove_file(&with_wrong_name).ok();
        }
    }

    #[test]
    fn alpha_webp_keeps_alpha() {
        let webp = encode_webp(2, 1, &[[255, 0, 0, 128], [0, 0, 255, 255]]);
        let mut loader = sync_loader();
        let outcome = loader.load_encoded(&EncodedImage::new(webp), 1, Instant::now());
        match outcome {
            ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(image)) => {
                assert_eq!(image.width, 2);
                assert!(image.data[3] > 100 && image.data[3] < 160, "alpha kept");
                assert_eq!(image.data[7], 255);
            }
            _ => panic!("alpha webp should decode"),
        }
    }

    #[test]
    fn jpeg_exif_orientation_is_applied() {
        // 2x1 image: red left, green right. Orientation 6 rotates 90 degrees
        // clockwise, so the result is 1x2: red top, green bottom.
        let jpeg = encode_jpeg(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]]);
        let rotated = jpeg_with_exif_orientation(jpeg, 6);
        let mut loader = sync_loader();
        let outcome = loader.load_encoded(&EncodedImage::new(rotated), 1, Instant::now());
        match outcome {
            ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(image)) => {
                assert_eq!((image.width, image.height), (1, 2));
                assert!(image.data[0] > 150 && image.data[1] < 100, "top is red");
                assert!(
                    image.data[4] < 100 && image.data[5] > 150,
                    "bottom is green"
                );
            }
            _ => panic!("rotated jpeg should decode"),
        }
    }

    #[test]
    fn corrupt_and_truncated_images_fail_without_panicking() {
        let jpeg = encode_jpeg(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]]);
        let webp = encode_webp(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]]);
        let png = {
            let path = write_png("corrupt_png_source", 2, 1, [255, 0, 0, 255]);
            let data = std::fs::read(&path).expect("read png");
            std::fs::remove_file(&path).ok();
            data
        };
        let mut cases = vec![
            b"\x89PNG\r\n\x1a\nbroken".to_vec(),
            b"\xFF\xD8\xFF\xE0".to_vec(),
            b"RIFF\x10\x00\x00\x00WEBPVP8 ".to_vec(),
            Vec::new(),
        ];
        cases.push(png[..png.len() / 2].to_vec());
        cases.push(jpeg[..jpeg.len() / 2].to_vec());
        cases.push(webp[..webp.len() / 2].to_vec());
        let mut corrupted_jpeg = jpeg.clone();
        for byte in corrupted_jpeg.iter_mut().skip(64) {
            *byte ^= 0x5A;
        }
        cases.push(corrupted_jpeg);
        let mut corrupted_webp = webp.clone();
        for byte in corrupted_webp.iter_mut().skip(30) {
            *byte ^= 0x5A;
        }
        cases.push(corrupted_webp);
        for case in cases {
            let mut loader = sync_loader();
            let outcome = loader.load_encoded(&EncodedImage::new(case), 1, Instant::now());
            assert!(matches!(outcome, ImageLoadOutcome::Failed));
        }
    }

    #[test]
    fn oversized_headers_are_rejected_before_allocation() {
        // PNG claiming 100000x100000.
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&100_000u32.to_be_bytes());
        png.extend_from_slice(&100_000u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);

        // WebP VP8X claiming a 100000x100000 canvas.
        let mut webp = b"RIFF\x16\x00\x00\x00WEBPVP8X".to_vec();
        webp.extend_from_slice(&10u32.to_le_bytes());
        webp.push(0);
        webp.extend_from_slice(&[0, 0, 0]);
        webp.extend_from_slice(&[0x9F, 0x86, 0x01]);
        webp.extend_from_slice(&[0x9F, 0x86, 0x01]);

        // JPEG SOF0 claiming 65000x65000.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC2, 0x00, 0x11, 0x08];
        jpeg.extend_from_slice(&65_000_u16.to_be_bytes());
        jpeg.extend_from_slice(&65_000_u16.to_be_bytes());
        jpeg.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xFF, 0xD9]);

        for bytes in [png, webp, jpeg] {
            let mut loader = sync_loader();
            let outcome = loader.load_encoded(&EncodedImage::new(bytes), 1, Instant::now());
            assert!(matches!(outcome, ImageLoadOutcome::Failed));
        }
    }

    #[test]
    fn cache_evicts_when_over_byte_limit() {
        let mut loader = ImageLoader::with_mode_and_limit(ImageLoadingMode::Sync, 1024);
        for i in 0..100u64 {
            let image = Arc::new(Image::new(16, 16, vec![0u8; 16 * 16 * 4]));
            loader.total_bytes += image.data.len();
            loader.files.insert(
                format!("key_{i}"),
                FileEntry {
                    state: FileEntryState::Loaded(ImageLoadResult::Loaded(image)),
                    last_used: i,
                },
            );
        }
        loader.evict_to_limit(1000);
        assert!(loader.total_bytes <= loader.max_bytes);
    }

    #[test]
    fn visible_images_survive_eviction_pressure_across_frames() {
        let large: Vec<std::path::PathBuf> = (0..3)
            .map(|i| write_png(&format!("large_{i}"), 64, 64, [255, 0, 0, 255]))
            .collect();
        let small = write_png("small", 4, 4, [0, 255, 0, 255]);
        let mut loader = ImageLoader::with_mode_and_limit(ImageLoadingMode::Sync, 40 * 1024);
        let now = Instant::now();
        for path in &large {
            assert!(matches!(
                loader.load_file(path.to_str().unwrap(), 1, now),
                ImageLoadOutcome::Loaded(_)
            ));
        }
        assert!(matches!(
            loader.load_file(small.to_str().unwrap(), 1, now),
            ImageLoadOutcome::Loaded(_)
        ));
        assert_eq!(loader.files.len(), 4);
        assert!(loader.total_bytes > loader.max_bytes);
        for path in large.iter().chain(std::iter::once(&small)) {
            std::fs::remove_file(path).ok();
        }
        for path in &large {
            assert!(matches!(
                loader.load_file(path.to_str().unwrap(), 2, now),
                ImageLoadOutcome::Loaded(_)
            ));
        }
        assert!(matches!(
            loader.load_file(small.to_str().unwrap(), 2, now),
            ImageLoadOutcome::Loaded(_)
        ));
        assert_eq!(loader.files.len(), 4);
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
        let mut loader = ImageLoader::with_mode_and_limit(ImageLoadingMode::Sync, 40 * 1024);
        let now = Instant::now();
        loader.load_file(&a, 1, now);
        loader.load_file(&b, 2, now);
        assert!(matches!(
            loader.load_file(&c, 3, now),
            ImageLoadOutcome::Loaded(_)
        ));
        assert!(!loader.files.contains_key(&a));
        assert!(loader.files.contains_key(&b));
        assert!(loader.files.contains_key(&c));
        assert!(loader.total_bytes <= loader.max_bytes);
        for path in [&a, &b, &c] {
            std::fs::remove_file(path).ok();
        }
    }

    #[test]
    fn oversized_single_image_is_kept_and_returned() {
        let big = write_png("big", 128, 128, [255, 0, 0, 255]);
        let big = big.to_str().unwrap().to_string();
        let mut loader = ImageLoader::with_mode_and_limit(ImageLoadingMode::Sync, 4 * 1024);
        let now = Instant::now();
        assert!(matches!(
            loader.load_file(&big, 1, now),
            ImageLoadOutcome::Loaded(_)
        ));
        assert!(loader.files.contains_key(&big));
        std::fs::remove_file(&big).ok();
        assert!(matches!(
            loader.load_file(&big, 2, now),
            ImageLoadOutcome::Loaded(_)
        ));
    }

    #[test]
    fn failed_file_is_retried_only_when_changed_or_after_backoff() {
        let path = temp_path("late_file");
        let path = path.to_str().unwrap().to_string();
        let start = Instant::now();
        let mut loader = sync_loader();
        assert!(matches!(
            loader.load_file(&path, 1, start),
            ImageLoadOutcome::Failed
        ));
        // Still missing and inside the backoff: no retry.
        assert!(matches!(
            loader.load_file(&path, 2, start + Duration::from_millis(50)),
            ImageLoadOutcome::Failed
        ));
        assert!(matches!(
            loader.load_file(&path, 3, start + Duration::from_millis(500)),
            ImageLoadOutcome::Failed
        ));
        // File appears with different metadata: retried immediately.
        let png = write_png("late_file_data", 4, 4, [0, 255, 0, 255]);
        std::fs::rename(&png, &path).expect("rename test file");
        assert!(matches!(
            loader.load_file(&path, 4, start + Duration::from_millis(50)),
            ImageLoadOutcome::Loaded(_)
        ));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn failed_file_retries_after_backoff_without_change() {
        let path = write_png("backoff_file", 4, 4, [0, 255, 0, 255]);
        let path_str = path.to_str().unwrap().to_string();
        let start = Instant::now();
        let mut loader = sync_loader();
        // Make the file invalid, fail, then make it valid without changing metadata:
        // simulate an unchanged failure by failing on a path then restoring the same
        // length would be fragile; instead assert another retry happens after backoff
        // by removing and recreating with same content is a metadata change, so use
        // an encoded failure-style check through a directory path that never decodes.
        let dir = temp_path("not_a_file");
        std::fs::create_dir_all(&dir).expect("create dir");
        let dir_str = dir.to_str().unwrap().to_string();
        assert!(matches!(
            loader.load_file(&dir_str, 1, start),
            ImageLoadOutcome::Failed
        ));
        assert!(matches!(
            loader.load_file(&dir_str, 2, start + Duration::from_millis(10)),
            ImageLoadOutcome::Failed
        ));
        // After the backoff, the loader attempts the file again (still fails).
        assert!(matches!(
            loader.load_file(&dir_str, 3, start + Duration::from_millis(600)),
            ImageLoadOutcome::Failed
        ));
        let retry_after = loader
            .files
            .get(&dir_str)
            .and_then(|entry| match entry.state {
                FileEntryState::Failed { backoff, .. } => Some(backoff),
                _ => None,
            })
            .expect("failed entry");
        assert!(retry_after >= Duration::from_secs(1));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_file(&path_str).ok();
    }

    #[test]
    fn failures_are_bounded_by_count() {
        let mut loader = sync_loader();
        let now = Instant::now();
        for i in 0..(MAX_CACHE_FAILURES + 8) {
            loader.load_file(&format!("/nonexistent/failure_{i}.png"), i as u64 + 1, now);
        }
        assert_eq!(loader.failure_count(), MAX_CACHE_FAILURES);
    }

    #[test]
    fn eviction_releases_cached_image_memory() {
        let path = write_png("release_a", 32, 32, [255, 0, 0, 255]);
        let path_str = path.to_str().unwrap().to_string();
        let other = write_png("release_b", 32, 32, [0, 255, 0, 255]);
        let other_str = other.to_str().unwrap().to_string();
        let byte_limit = 32 * 32 * 4;
        let mut loader = ImageLoader::with_mode_and_limit(ImageLoadingMode::Sync, byte_limit);
        let now = Instant::now();
        let ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(first)) =
            loader.load_file(&path_str, 1, now)
        else {
            panic!("first image should load");
        };
        let weak = Arc::downgrade(&first);
        drop(first);
        assert!(matches!(
            loader.load_file(&other_str, 2, now),
            ImageLoadOutcome::Loaded(_)
        ));
        assert!(
            !loader.files.contains_key(&path_str),
            "oldest unused evicted"
        );
        assert!(loader.total_bytes <= byte_limit);
        assert!(loader.cache_bytes() <= byte_limit);
        assert!(weak.upgrade().is_none(), "evicted image memory is released");
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&other).ok();
    }

    #[test]
    fn encoded_identity_reuses_decoded_cache() {
        let bytes = encode_webp(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]]);
        let first = EncodedImage::new(bytes.clone());
        let second = EncodedImage::new(bytes);
        assert_eq!(first.id(), second.id());
        let mut loader = sync_loader();
        let now = Instant::now();
        assert!(matches!(
            loader.load_encoded(&first, 1, now),
            ImageLoadOutcome::Loaded(_)
        ));
        let cached = loader.encoded.get(&first.id()).expect("cached");
        assert!(matches!(cached.state, EncodedEntryState::Loaded(_)));
        // A second allocation with the same content shares the decoded entry.
        assert!(matches!(
            loader.load_encoded(&second, 2, now),
            ImageLoadOutcome::Loaded(_)
        ));
        assert_eq!(loader.encoded.len(), 1);
    }

    #[test]
    fn encoded_failure_is_cached_and_bounded() {
        let mut loader = sync_loader();
        let now = Instant::now();
        let bad = EncodedImage::new(vec![0_u8; 16]);
        assert!(matches!(
            loader.load_encoded(&bad, 1, now),
            ImageLoadOutcome::Failed
        ));
        assert!(matches!(
            loader.load_encoded(&bad, 2, now),
            ImageLoadOutcome::Failed
        ));
        assert_eq!(loader.encoded.len(), 1);
    }

    #[test]
    fn async_decode_runs_on_worker_thread_and_notifies() {
        let mut loader = ImageLoader::default();
        let main = thread::current().id();
        let path = write_png("async_worker", 4, 4, [10, 20, 30, 255]);
        let path_str = path.to_str().unwrap().to_string();
        let now = Instant::now();
        assert!(matches!(
            loader.load_file(&path_str, 1, now),
            ImageLoadOutcome::Pending
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            loader.process_completions(2, now);
            if let ImageLoadOutcome::Loaded(_) = loader.load_file(&path_str, 2, now) {
                break;
            }
            assert!(Instant::now() < deadline, "async decode timed out");
            thread::sleep(Duration::from_millis(2));
        }
        let worker = loader.last_decode_thread().expect("worker thread id");
        assert_ne!(worker, main, "decode must not run on the UI thread");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn async_completion_wakes_installed_waker() {
        struct Flag(AtomicBool);
        impl std::task::Wake for Flag {
            fn wake(self: Arc<Self>) {
                self.0.store(true, Ordering::SeqCst);
            }
            fn wake_by_ref(self: &Arc<Self>) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let flag = Arc::new(Flag(AtomicBool::new(false)));
        let waker = Waker::from(Arc::clone(&flag));
        let mut loader = ImageLoader::default();
        loader.set_waker(waker);
        let path = write_png("async_waker", 2, 2, [1, 2, 3, 255]);
        let path_str = path.to_str().unwrap().to_string();
        let now = Instant::now();
        assert!(matches!(
            loader.load_file(&path_str, 1, now),
            ImageLoadOutcome::Pending
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !flag.0.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "worker did not wake the waker");
            thread::sleep(Duration::from_millis(1));
        }
        assert!(loader.take_wakeup());
        // Clean up the pending result.
        loader.process_completions(2, now);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn async_failure_retries_after_backoff() {
        let mut loader = ImageLoader::default();
        let path = temp_path("async_missing");
        let path_str = path.to_str().unwrap().to_string();
        let now = Instant::now();
        assert!(matches!(
            loader.load_file(&path_str, 1, now),
            ImageLoadOutcome::Pending
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            loader.process_completions(2, now);
            if let ImageLoadOutcome::Failed = loader.load_file(&path_str, 2, now) {
                break;
            }
            assert!(Instant::now() < deadline, "async failure timed out");
            thread::sleep(Duration::from_millis(2));
        }
        // Inside the backoff, the failure is returned from the cache.
        assert!(matches!(
            loader.load_file(&path_str, 3, now + Duration::from_millis(10)),
            ImageLoadOutcome::Failed
        ));
        // After the backoff, a new job is submitted.
        assert!(matches!(
            loader.load_file(&path_str, 4, now + Duration::from_secs(1)),
            ImageLoadOutcome::Pending
        ));
    }
}
