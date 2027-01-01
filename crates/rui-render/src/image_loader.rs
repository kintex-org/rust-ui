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
//! Only regular files are opened, and file reads are capped through
//! `take(limit + 1)`. Failed files are cached with a backoff and retried when
//! the file metadata (size or modification time) changes or the backoff
//! expires, but only while they are drawn in the latest frame. Pending jobs are
//! cancelled and skipped before decoding when their source is no longer drawn.
//!
//! JPEG orientation from EXIF is applied to the decoded pixels. In synchronous
//! mode, used by the headless test harness for deterministic captures, decoding
//! happens inline instead of on the worker pool.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::task::Waker;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use image::{ImageDecoder as _, ImageFormat, metadata::Orientation};
use rui_core::scene::{EncodedImage, Image, ImageId, ImageSource};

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

/// Maximum number of submitted or queued decode jobs.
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
    if !metadata.is_file() {
        return None;
    }
    Some(FileMeta {
        len: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

/// Reads at most `limit` bytes, stopping after `limit + 1` bytes to detect overflow.
fn read_limited_from<R: Read>(mut reader: R, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut data = Vec::new();
    reader
        .by_ref()
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        Ok(None)
    } else {
        Ok(Some(data))
    }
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
///
/// tiny-skia always decodes to RGBA8 and drops the source color type, so the
/// alpha channel is scanned once here, on the decode thread, to set the opaque
/// promise. The upload path never scans pixels.
fn decode_png(data: &[u8]) -> ImageLoadResult {
    let decoded = catch_unwind(AssertUnwindSafe(|| {
        tiny_skia::Pixmap::decode_png(data).map(|pixmap| {
            let width = pixmap.width();
            let height = pixmap.height();
            let pixels = pixmap.take_demultiplied();
            if pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
            {
                Image::new_opaque(width, height, pixels)
            } else {
                Image::new(width, height, pixels)
            }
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
///
/// The decoded color type is read before `into_rgba8` consumes the decoder; a
/// source without an alpha channel always yields alpha 255, so the image is
/// created with the opaque promise.
fn decode_with_image(data: &[u8], format: ImageFormat) -> ImageLoadResult {
    let decoded = catch_unwind(AssertUnwindSafe(|| -> Option<Image> {
        let reader = image::ImageReader::with_format(Cursor::new(data), format);
        let mut decoder = reader.into_decoder().ok()?;
        let (width, height) = decoder.dimensions();
        if !valid_dimensions(width, height) {
            return None;
        }
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let opaque = !decoder.color_type().has_alpha();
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
        Some(if opaque {
            Image::new_opaque(width, height, pixels)
        } else {
            Image::new(width, height, pixels)
        })
    }));
    match decoded {
        Ok(Some(image)) => ImageLoadResult::Loaded(Arc::new(image)),
        _ => ImageLoadResult::Failed,
    }
}

/// Reads and decodes one regular image file, returning metadata for retry checks.
fn decode_file(path: &str) -> (ImageLoadResult, Option<FileMeta>) {
    if path.contains("://") || path.is_empty() {
        return (ImageLoadResult::Failed, None);
    }
    let Some(meta) = file_meta(path) else {
        return (ImageLoadResult::Failed, None);
    };
    if meta.len > MAX_ENCODED_BYTES {
        return (ImageLoadResult::Failed, Some(meta));
    }
    let file = match File::open(Path::new(path)) {
        Ok(file) => file,
        Err(_) => return (ImageLoadResult::Failed, Some(meta)),
    };
    if !file.metadata().is_ok_and(|opened| opened.is_file()) {
        return (ImageLoadResult::Failed, Some(meta));
    }
    let data = match read_limited_from(file, MAX_ENCODED_BYTES) {
        Ok(Some(data)) => data,
        Ok(None) | Err(_) => return (ImageLoadResult::Failed, Some(meta)),
    };
    (decode_bytes(&data), Some(meta))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum CompletionKey {
    File(String),
    Encoded(ImageId),
}

struct DecodeJob {
    job_id: u64,
    key: CompletionKey,
    source: ImageSource,
    payload: JobPayload,
    canceled: Arc<AtomicBool>,
}

enum JobPayload {
    File(String),
    Encoded(EncodedImage),
}

struct DecodeCompletion {
    job_id: u64,
    key: CompletionKey,
    source: ImageSource,
    result: Option<ImageLoadResult>,
    meta: Option<FileMeta>,
    #[cfg(test)]
    worker_thread: thread::ThreadId,
}

impl DecodeJob {
    fn run(self) -> DecodeCompletion {
        let source = self.source;
        let (result, meta) = match self.payload {
            JobPayload::File(path) => decode_file(&path),
            JobPayload::Encoded(image) => (decode_bytes(image.bytes()), None),
        };
        DecodeCompletion {
            job_id: self.job_id,
            key: self.key,
            source,
            result: Some(result),
            meta,
            #[cfg(test)]
            worker_thread: thread::current().id(),
        }
    }

    #[cfg(test)]
    fn hook_completion(self, result: ImageLoadResult) -> DecodeCompletion {
        DecodeCompletion {
            job_id: self.job_id,
            key: self.key,
            source: self.source,
            result: Some(result),
            meta: None,
            worker_thread: thread::current().id(),
        }
    }

    fn canceled_completion(self) -> DecodeCompletion {
        DecodeCompletion {
            job_id: self.job_id,
            key: self.key,
            source: self.source,
            result: None,
            meta: None,
            #[cfg(test)]
            worker_thread: thread::current().id(),
        }
    }
}

#[cfg(test)]
pub(crate) type TestDecodeHook = dyn Fn(&CompletionKey) -> Option<ImageLoadResult> + Send + Sync;

struct PoolState {
    queue: VecDeque<DecodeJob>,
    results: VecDeque<DecodeCompletion>,
    submitted: usize,
    shutdown: bool,
}

/// Bounded worker pool for image decoding.
struct DecodePool {
    shared: Arc<(Mutex<PoolState>, Condvar)>,
    workers: Vec<JoinHandle<()>>,
    wake: Arc<Mutex<Option<Waker>>>,
    wake_flag: Arc<AtomicBool>,
    #[cfg(test)]
    hook: Option<Arc<TestDecodeHook>>,
    #[cfg(test)]
    worker_count: Option<usize>,
    #[cfg(test)]
    drop_started: Arc<(Mutex<bool>, Condvar)>,
}

impl DecodePool {
    fn new() -> Self {
        Self {
            shared: Arc::new((
                Mutex::new(PoolState {
                    queue: VecDeque::new(),
                    results: VecDeque::new(),
                    submitted: 0,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
            workers: Vec::new(),
            wake: Arc::new(Mutex::new(None)),
            wake_flag: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            hook: None,
            #[cfg(test)]
            worker_count: None,
            #[cfg(test)]
            drop_started: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    fn ensure_workers(&mut self) {
        if !self.workers.is_empty() {
            return;
        }
        let count = {
            #[cfg(test)]
            {
                self.worker_count.unwrap_or_else(|| {
                    thread::available_parallelism()
                        .map(|parallelism| parallelism.get())
                        .unwrap_or(1)
                        .clamp(1, MAX_WORKERS)
                })
            }
            #[cfg(not(test))]
            {
                thread::available_parallelism()
                    .map(|parallelism| parallelism.get())
                    .unwrap_or(1)
                    .clamp(1, MAX_WORKERS)
            }
        };
        for index in 0..count {
            let shared = Arc::clone(&self.shared);
            let wake = Arc::clone(&self.wake);
            let wake_flag = Arc::clone(&self.wake_flag);
            #[cfg(test)]
            let hook = self.hook.clone();
            let handle = thread::Builder::new()
                .name(format!("rui-image-decode-{index}"))
                .spawn(move || {
                    let (state_lock, state_cv) = &*shared;
                    loop {
                        let job = {
                            let mut state = lock(state_lock);
                            loop {
                                if state.shutdown {
                                    return;
                                }
                                if let Some(job) = state.queue.pop_front() {
                                    break job;
                                }
                                state = state_cv
                                    .wait(state)
                                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                            }
                        };
                        let completion = if job.canceled.load(Ordering::Acquire) {
                            job.canceled_completion()
                        } else {
                            #[cfg(test)]
                            let hooked = hook.as_ref().and_then(|hook| hook(&job.key));
                            #[cfg(test)]
                            if let Some(result) = hooked {
                                job.hook_completion(result)
                            } else {
                                job.run()
                            }
                            #[cfg(not(test))]
                            job.run()
                        };
                        {
                            let mut state = lock(state_lock);
                            state.results.push_back(completion);
                            state_cv.notify_all();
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
    }

    fn can_submit(&self) -> bool {
        let (state_lock, _) = &*self.shared;
        let state = lock(state_lock);
        !state.shutdown && state.submitted < MAX_PENDING_JOBS
    }

    fn submit(&mut self, job: DecodeJob) -> bool {
        self.ensure_workers();
        if self.workers.is_empty() {
            return false;
        }
        let (state_lock, state_cv) = &*self.shared;
        let mut state = lock(state_lock);
        if state.shutdown || state.submitted >= MAX_PENDING_JOBS {
            return false;
        }
        state.queue.push_back(job);
        state.submitted += 1;
        state_cv.notify_one();
        true
    }

    fn drain_results(&mut self) -> Vec<DecodeCompletion> {
        let (state_lock, state_cv) = &*self.shared;
        let mut state = lock(state_lock);
        let completions: Vec<DecodeCompletion> = state.results.drain(..).collect();
        state.submitted = state.submitted.saturating_sub(completions.len());
        if !completions.is_empty() {
            state_cv.notify_all();
        }
        completions
    }

    #[cfg(test)]
    fn wait_for_all_results(&self) {
        let (state_lock, state_cv) = &*self.shared;
        let mut state = lock(state_lock);
        while state.results.len() < state.submitted {
            state = state_cv
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn set_waker(&self, waker: Waker) {
        *lock(&self.wake) = Some(waker);
    }

    fn take_wakeup(&self) -> bool {
        self.wake_flag.swap(false, Ordering::AcqRel)
    }

    #[cfg(test)]
    fn drop_started_signal(&self) -> Arc<(Mutex<bool>, Condvar)> {
        Arc::clone(&self.drop_started)
    }
}

impl Drop for DecodePool {
    fn drop(&mut self) {
        {
            let (state_lock, state_cv) = &*self.shared;
            let mut state = lock(state_lock);
            state.shutdown = true;
            state.queue.clear();
            state_cv.notify_all();
        }
        #[cfg(test)]
        {
            let (started, started_cv) = &*self.drop_started;
            *lock(started) = true;
            started_cv.notify_all();
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

enum FileEntryState {
    Loaded(ImageLoadResult),
    Pending {
        job_id: u64,
        cancel: Option<Arc<AtomicBool>>,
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
    Pending {
        job_id: u64,
        cancel: Option<Arc<AtomicBool>>,
    },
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
    next_job_id: u64,
    pool: DecodePool,
    current_frame: u64,
    pending_changes: Vec<ImageSource>,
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

    /// Sets the byte budget for decoded images; eviction runs at frame end.
    pub(crate) fn set_limit(&mut self, max_bytes: usize) {
        self.max_bytes = max_bytes;
    }

    /// Returns the byte budget for decoded images.
    pub(crate) fn limit(&self) -> usize {
        self.max_bytes
    }

    /// Bytes of decoded images currently held.
    pub(crate) fn bytes(&self) -> usize {
        self.total_bytes
    }

    pub(crate) fn with_mode_and_limit(mode: ImageLoadingMode, max_bytes: usize) -> Self {
        Self {
            mode,
            files: HashMap::new(),
            encoded: HashMap::new(),
            total_bytes: 0,
            max_bytes,
            next_job_id: 1,
            pool: DecodePool::new(),
            current_frame: 0,
            pending_changes: Vec::new(),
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
                FileEntryState::Failed { retry_at, .. }
                    if entry.last_used == self.current_frame =>
                {
                    Some(*retry_at)
                }
                _ => None,
            })
            .min()
    }

    pub(crate) fn take_layout_changes(&mut self) -> Vec<ImageSource> {
        std::mem::take(&mut self.pending_changes)
    }

    fn record_change(&mut self, source: ImageSource) {
        if !self.pending_changes.contains(&source) {
            self.pending_changes.push(source);
        }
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
    pub(crate) fn cached_files(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    #[cfg(test)]
    pub(crate) fn last_decode_thread(&self) -> Option<thread::ThreadId> {
        self.last_decode_thread
    }

    #[cfg(test)]
    pub(crate) fn set_test_hook(&mut self, hook: Arc<TestDecodeHook>) {
        self.pool.hook = Some(hook);
    }

    #[cfg(test)]
    pub(crate) fn set_test_workers(&mut self, workers: usize) {
        self.pool.worker_count = Some(workers);
    }

    #[cfg(test)]
    pub(crate) fn wait_for_all_results(&self) {
        self.pool.wait_for_all_results();
    }

    #[cfg(test)]
    pub(crate) fn drop_started_signal(&self) -> Arc<(Mutex<bool>, Condvar)> {
        self.pool.drop_started_signal()
    }

    #[cfg(test)]
    pub(crate) fn can_submit_job(&self) -> bool {
        self.pool.can_submit()
    }

    fn next_job(&mut self) -> u64 {
        let job_id = self.next_job_id;
        self.next_job_id = self.next_job_id.wrapping_add(1);
        job_id
    }

    fn start_file_job(
        &mut self,
        path: &str,
        next_backoff: Duration,
    ) -> Option<(u64, Arc<AtomicBool>)> {
        if !self.pool.can_submit() {
            return None;
        }
        let job_id = self.next_job();
        let cancel = Arc::new(AtomicBool::new(false));
        let job = DecodeJob {
            job_id,
            key: CompletionKey::File(path.to_string()),
            source: ImageSource::File(Arc::from(path)),
            payload: JobPayload::File(path.to_string()),
            canceled: Arc::clone(&cancel),
        };
        let _ = next_backoff;
        if !self.pool.submit(job) {
            return None;
        }
        Some((job_id, cancel))
    }

    fn start_encoded_job(&mut self, image: &EncodedImage) -> Option<(u64, Arc<AtomicBool>)> {
        if !self.pool.can_submit() {
            return None;
        }
        let job_id = self.next_job();
        let cancel = Arc::new(AtomicBool::new(false));
        let job = DecodeJob {
            job_id,
            key: CompletionKey::Encoded(image.id()),
            source: ImageSource::Encoded(image.clone()),
            payload: JobPayload::Encoded(image.clone()),
            canceled: Arc::clone(&cancel),
        };
        if !self.pool.submit(job) {
            return None;
        }
        Some((job_id, cancel))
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

    fn evict_failed_if_needed(&mut self, frame: u64) {
        while self.failure_count() > MAX_CACHE_FAILURES {
            let oldest_file = self
                .files
                .iter()
                .filter(|(_, entry)| {
                    matches!(entry.state, FileEntryState::Failed { .. }) && entry.last_used < frame
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(path, entry)| (path.clone(), entry.last_used));
            let oldest_encoded = self
                .encoded
                .iter()
                .filter(|(_, entry)| {
                    matches!(entry.state, EncodedEntryState::Failed) && entry.last_used < frame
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

    /// Applies completed background decodes and records layout-invalidating changes.
    pub(crate) fn process_completions(&mut self, frame: u64, now: Instant) -> bool {
        self.current_frame = self.current_frame.max(frame);
        let completions = self.pool.drain_results();
        let mut applied = false;
        for completion in completions {
            let Some(result) = completion.result else {
                continue;
            };
            #[cfg(test)]
            {
                self.last_decode_thread = Some(completion.worker_thread);
            }
            match completion.key {
                CompletionKey::File(path) => {
                    let pending = self.files.get(&path).and_then(|entry| match entry.state {
                        FileEntryState::Pending {
                            job_id,
                            next_backoff,
                            ..
                        } if job_id == completion.job_id => Some((entry.last_used, next_backoff)),
                        _ => None,
                    });
                    let Some((last_used, next_backoff)) = pending else {
                        continue;
                    };
                    match result {
                        ImageLoadResult::Failed => {
                            self.set_file_failed(
                                &path,
                                completion.meta,
                                now,
                                next_backoff,
                                last_used,
                            );
                        }
                        result => {
                            self.set_file_loaded(&path, result, last_used);
                        }
                    }
                    self.record_change(completion.source);
                    applied = true;
                }
                CompletionKey::Encoded(id) => {
                    let pending = self.encoded.get(&id).and_then(|entry| match entry.state {
                        EncodedEntryState::Pending { job_id, .. }
                            if job_id == completion.job_id =>
                        {
                            Some(entry.last_used)
                        }
                        _ => None,
                    });
                    let Some(last_used) = pending else {
                        continue;
                    };
                    if matches!(result, ImageLoadResult::Failed) {
                        self.set_encoded_failed(id, last_used);
                    } else {
                        self.set_encoded_loaded(id, result, last_used);
                    }
                    self.record_change(completion.source);
                    applied = true;
                }
            }
        }
        applied
    }

    fn set_file_loaded(&mut self, path: &str, result: ImageLoadResult, last_used: u64) {
        if let Some(entry) = self.files.get(path)
            && let FileEntryState::Loaded(old) = &entry.state
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        self.total_bytes += result.byte_size();
        self.files.insert(
            path.to_string(),
            FileEntry {
                state: FileEntryState::Loaded(result),
                last_used,
            },
        );
    }

    fn set_file_failed(
        &mut self,
        path: &str,
        meta: Option<FileMeta>,
        now: Instant,
        backoff: Duration,
        last_used: u64,
    ) {
        if let Some(entry) = self.files.get(path)
            && let FileEntryState::Loaded(old) = &entry.state
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        self.files.insert(
            path.to_string(),
            FileEntry {
                state: FileEntryState::Failed {
                    meta,
                    retry_at: now + backoff,
                    backoff,
                },
                last_used,
            },
        );
    }

    fn set_encoded_loaded(&mut self, id: ImageId, result: ImageLoadResult, last_used: u64) {
        if let Some(entry) = self.encoded.get(&id)
            && let EncodedEntryState::Loaded(old) = &entry.state
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        self.total_bytes += result.byte_size();
        self.encoded.insert(
            id,
            EncodedEntry {
                state: EncodedEntryState::Loaded(result),
                last_used,
            },
        );
    }

    fn set_encoded_failed(&mut self, id: ImageId, last_used: u64) {
        if let Some(entry) = self.encoded.get(&id)
            && let EncodedEntryState::Loaded(old) = &entry.state
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        self.encoded.insert(
            id,
            EncodedEntry {
                state: EncodedEntryState::Failed,
                last_used,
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
        if let Some(removed) = self.files.remove(path)
            && let FileEntryState::Loaded(result) = removed.state
        {
            self.total_bytes = self.total_bytes.saturating_sub(result.byte_size());
        }
    }

    fn remove_encoded(&mut self, id: ImageId) {
        if let Some(removed) = self.encoded.remove(&id)
            && let EncodedEntryState::Loaded(result) = removed.state
        {
            self.total_bytes = self.total_bytes.saturating_sub(result.byte_size());
        }
    }

    /// Finishes a frame: cancels pending work not drawn in it and evicts stale cache entries.
    pub(crate) fn finish_frame(&mut self, frame: u64) {
        self.current_frame = self.current_frame.max(frame);
        let stale_files: Vec<String> = self
            .files
            .iter()
            .filter(|(_, entry)| {
                matches!(entry.state, FileEntryState::Pending { .. }) && entry.last_used < frame
            })
            .map(|(path, _)| path.clone())
            .collect();
        for path in stale_files {
            if let Some(entry) = self.files.remove(&path)
                && let FileEntryState::Pending {
                    cancel: Some(cancel),
                    ..
                } = entry.state
            {
                cancel.store(true, Ordering::Release);
            }
        }
        let stale_encoded: Vec<ImageId> = self
            .encoded
            .iter()
            .filter(|(_, entry)| {
                matches!(entry.state, EncodedEntryState::Pending { .. }) && entry.last_used < frame
            })
            .map(|(id, _)| *id)
            .collect();
        for id in stale_encoded {
            if let Some(entry) = self.encoded.remove(&id)
                && let EncodedEntryState::Pending {
                    cancel: Some(cancel),
                    ..
                } = entry.state
            {
                cancel.store(true, Ordering::Release);
            }
        }
        self.evict_to_limit(frame);
        self.evict_failed_if_needed(frame);
    }

    /// Loads a file source, submitting a background job when needed.
    pub(crate) fn load_file(&mut self, path: &str, frame: u64, now: Instant) -> ImageLoadOutcome {
        self.current_frame = self.current_frame.max(frame);
        enum Existing {
            Loaded(ImageLoadResult),
            Pending {
                job_id: u64,
                cancel: Option<Arc<AtomicBool>>,
                next_backoff: Duration,
            },
            Failed {
                meta: Option<FileMeta>,
                retry_at: Instant,
                backoff: Duration,
            },
        }
        let existing = self.files.get_mut(path).map(|entry| {
            entry.last_used = frame;
            match &entry.state {
                FileEntryState::Loaded(result) => Existing::Loaded(result.clone()),
                FileEntryState::Pending {
                    job_id,
                    cancel,
                    next_backoff,
                } => Existing::Pending {
                    job_id: *job_id,
                    cancel: cancel.clone(),
                    next_backoff: *next_backoff,
                },
                FileEntryState::Failed {
                    meta,
                    retry_at,
                    backoff,
                } => Existing::Failed {
                    meta: *meta,
                    retry_at: *retry_at,
                    backoff: *backoff,
                },
            }
        });
        if let Some(existing) = existing {
            match existing {
                Existing::Loaded(result) => return ImageLoadOutcome::Loaded(result),
                Existing::Pending {
                    job_id,
                    cancel,
                    next_backoff,
                } => {
                    if cancel.is_some() {
                        return ImageLoadOutcome::Pending;
                    }
                    if let Some((job_id, cancel)) = self.start_file_job(path, next_backoff) {
                        if let Some(entry) = self.files.get_mut(path) {
                            entry.state = FileEntryState::Pending {
                                job_id,
                                cancel: Some(cancel),
                                next_backoff,
                            };
                        }
                    } else {
                        let _ = job_id;
                    }
                    return ImageLoadOutcome::Pending;
                }
                Existing::Failed {
                    meta,
                    retry_at,
                    backoff,
                } => {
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
                        let outcome = match &result {
                            ImageLoadResult::Failed => {
                                self.set_file_failed(path, new_meta, now, next_backoff, frame);
                                ImageLoadOutcome::Failed
                            }
                            _ => {
                                let result = result.clone();
                                self.set_file_loaded(path, result.clone(), frame);
                                ImageLoadOutcome::Loaded(result)
                            }
                        };
                        self.record_change(ImageSource::File(Arc::from(path)));
                        return outcome;
                    }
                    if let Some((job_id, cancel)) = self.start_file_job(path, next_backoff) {
                        self.files.insert(
                            path.to_string(),
                            FileEntry {
                                state: FileEntryState::Pending {
                                    job_id,
                                    cancel: Some(cancel),
                                    next_backoff,
                                },
                                last_used: frame,
                            },
                        );
                    } else {
                        self.files.insert(
                            path.to_string(),
                            FileEntry {
                                state: FileEntryState::Pending {
                                    job_id: 0,
                                    cancel: None,
                                    next_backoff,
                                },
                                last_used: frame,
                            },
                        );
                    }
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
        } else if let Some((job_id, cancel)) = self.start_file_job(path, RETRY_BASE) {
            self.files.insert(
                path.to_string(),
                FileEntry {
                    state: FileEntryState::Pending {
                        job_id,
                        cancel: Some(cancel),
                        next_backoff: RETRY_BASE,
                    },
                    last_used: frame,
                },
            );
            ImageLoadOutcome::Pending
        } else {
            self.files.insert(
                path.to_string(),
                FileEntry {
                    state: FileEntryState::Pending {
                        job_id: 0,
                        cancel: None,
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
        self.current_frame = self.current_frame.max(frame);
        let id = image.id();
        enum Existing {
            Loaded(ImageLoadResult),
            Pending {
                job_id: u64,
                cancel: Option<Arc<AtomicBool>>,
            },
            Failed,
        }
        let existing = self.encoded.get_mut(&id).map(|entry| {
            entry.last_used = frame;
            match &entry.state {
                EncodedEntryState::Loaded(result) => Existing::Loaded(result.clone()),
                EncodedEntryState::Pending { job_id, cancel } => Existing::Pending {
                    job_id: *job_id,
                    cancel: cancel.clone(),
                },
                EncodedEntryState::Failed => Existing::Failed,
            }
        });
        if let Some(existing) = existing {
            return match existing {
                Existing::Loaded(result) => ImageLoadOutcome::Loaded(result),
                Existing::Pending { job_id, cancel } => {
                    if cancel.is_none()
                        && let Some((new_job, new_cancel)) = self.start_encoded_job(image)
                    {
                        if let Some(entry) = self.encoded.get_mut(&id) {
                            entry.state = EncodedEntryState::Pending {
                                job_id: new_job,
                                cancel: Some(new_cancel),
                            };
                        }
                    } else {
                        let _ = job_id;
                    }
                    ImageLoadOutcome::Pending
                }
                Existing::Failed => ImageLoadOutcome::Failed,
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
        } else if let Some((job_id, cancel)) = self.start_encoded_job(image) {
            self.encoded.insert(
                id,
                EncodedEntry {
                    state: EncodedEntryState::Pending {
                        job_id,
                        cancel: Some(cancel),
                    },
                    last_used: frame,
                },
            );
            let _ = now;
            ImageLoadOutcome::Pending
        } else {
            self.encoded.insert(
                id,
                EncodedEntry {
                    state: EncodedEntryState::Pending {
                        job_id: 0,
                        cancel: None,
                    },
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

    /// Encodes premultiplied pixels as PNG bytes with tiny-skia.
    fn encode_png_premultiplied(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
        let mut data = Vec::with_capacity(pixels.len() * 4);
        for pixel in pixels {
            data.extend_from_slice(pixel);
        }
        let size = tiny_skia::IntSize::from_wh(width, height).expect("valid size");
        let pixmap = tiny_skia::Pixmap::from_vec(data, size).expect("valid pixmap");
        pixmap.encode_png().expect("encode png")
    }

    /// Encodes RGB pixels (no alpha) as WebP bytes with the `image` crate.
    fn encode_webp_rgb(width: u32, height: u32, pixels: &[[u8; 3]]) -> Vec<u8> {
        let mut data = Vec::with_capacity(pixels.len() * 3);
        for pixel in pixels {
            data.extend_from_slice(pixel);
        }
        let image = image::RgbImage::from_raw(width, height, data).expect("valid image");
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::WebP)
            .expect("encode webp");
        bytes
    }

    #[test]
    fn jpeg_reports_opaque() {
        let jpeg = encode_jpeg(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]]);
        let mut loader = sync_loader();
        let outcome = loader.load_encoded(&EncodedImage::new(jpeg), 1, Instant::now());
        match outcome {
            ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(image)) => {
                assert!(image.is_opaque(), "jpeg has no alpha channel");
            }
            _ => panic!("jpeg should decode"),
        }
    }

    #[test]
    fn opaque_png_and_webp_report_opaque() {
        // Alpha 255: premultiplied and straight pixels are identical.
        let png = encode_png_premultiplied(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]]);
        let webp = encode_webp_rgb(2, 1, &[[255, 0, 0], [0, 255, 0]]);
        for (name, bytes) in [("png", png), ("webp", webp)] {
            let mut loader = sync_loader();
            let outcome = loader.load_encoded(&EncodedImage::new(bytes), 1, Instant::now());
            match outcome {
                ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(image)) => {
                    assert!(image.is_opaque(), "{name} without alpha reports opaque");
                }
                _ => panic!("{name} should decode"),
            }
        }
    }

    #[test]
    fn alpha_png_and_webp_do_not_report_opaque() {
        // Premultiplied [128, 0, 0, 128] demultiplies to straight [255, 0, 0, 128].
        let png = encode_png_premultiplied(2, 1, &[[128, 0, 0, 128], [0, 0, 255, 255]]);
        let webp = encode_webp(2, 1, &[[255, 0, 0, 128], [0, 0, 255, 255]]);
        for (name, bytes) in [("png", png), ("webp", webp)] {
            let mut loader = sync_loader();
            let outcome = loader.load_encoded(&EncodedImage::new(bytes), 1, Instant::now());
            match outcome {
                ImageLoadOutcome::Loaded(ImageLoadResult::Loaded(image)) => {
                    assert!(!image.is_opaque(), "{name} with alpha is not opaque");
                }
                _ => panic!("{name} should decode"),
            }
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
        loader.finish_frame(3);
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

    fn drive_visible_file_failures() -> (ImageLoader, Arc<Mutex<HashMap<CompletionKey, usize>>>) {
        struct Hook {
            calls: Mutex<HashMap<CompletionKey, usize>>,
        }
        let hook_state = Arc::new(Hook {
            calls: Mutex::new(HashMap::new()),
        });
        let hook_calls = Arc::clone(&hook_state);
        let mut loader = ImageLoader::default();
        loader.set_test_workers(1);
        loader.set_test_hook(Arc::new(move |key| {
            *lock(&hook_calls.calls).entry(key.clone()).or_default() += 1;
            None
        }));
        let paths: Vec<String> = (0..100)
            .map(|i| format!("/nonexistent/visible_failure_{i}.png"))
            .collect();
        let start = Instant::now();
        let mut frame = 1u64;
        loop {
            assert!(frame < 10, "visible failures keep re-decoding");
            let mut all_failed = true;
            for path in &paths {
                if !matches!(
                    loader.load_file(path, frame, start),
                    ImageLoadOutcome::Failed
                ) {
                    all_failed = false;
                }
            }
            if !all_failed {
                loader.wait_for_all_results();
                loader.process_completions(frame, start);
                loader.finish_frame(frame);
                frame += 1;
                continue;
            }
            loader.finish_frame(frame);
            break;
        }
        let total = |state: &Arc<Hook>| -> usize { lock(&state.calls).values().sum() };
        assert_eq!(
            total(&hook_state),
            100,
            "first round decodes all failures once"
        );
        // No deadline has expired yet; redrawing all 100 must not submit again.
        let later = start + Duration::from_millis(10);
        for path in &paths {
            assert!(matches!(
                loader.load_file(path, frame + 1, later),
                ImageLoadOutcome::Failed
            ));
        }
        loader.wait_for_all_results();
        loader.process_completions(frame + 1, later);
        loader.finish_frame(frame + 1);
        assert_eq!(
            total(&hook_state),
            100,
            "visible failures must not be evicted or decoded again before backoff"
        );
        let calls_out = Arc::new(Mutex::new(lock(&hook_state.calls).clone()));
        (loader, calls_out)
    }

    #[test]
    fn visible_file_failures_are_not_evicted_before_retry_deadline() {
        let (_loader, calls) = drive_visible_file_failures();
        assert_eq!(calls.lock().unwrap().len(), 100);
    }

    #[test]
    fn visible_encoded_failures_are_not_evicted_before_retry_deadline() {
        struct Hook {
            calls: Mutex<HashMap<CompletionKey, usize>>,
        }
        let hook_state = Arc::new(Hook {
            calls: Mutex::new(HashMap::new()),
        });
        let hook_calls = Arc::clone(&hook_state);
        let mut loader = ImageLoader::default();
        loader.set_test_workers(1);
        loader.set_test_hook(Arc::new(move |key| {
            *lock(&hook_calls.calls).entry(key.clone()).or_default() += 1;
            None
        }));
        let images: Vec<EncodedImage> = (0..100u32)
            .map(|i| EncodedImage::new(i.to_le_bytes().to_vec()))
            .collect();
        let start = Instant::now();
        let mut frame = 1u64;
        loop {
            assert!(frame < 10, "visible encoded failures keep re-decoding");
            let mut all_failed = true;
            for image in &images {
                if !matches!(
                    loader.load_encoded(image, frame, start),
                    ImageLoadOutcome::Failed
                ) {
                    all_failed = false;
                }
            }
            if !all_failed {
                loader.wait_for_all_results();
                loader.process_completions(frame, start);
                loader.finish_frame(frame);
                frame += 1;
                continue;
            }
            loader.finish_frame(frame);
            break;
        }
        assert_eq!(lock(&hook_state.calls).values().sum::<usize>(), 100);
        let later = start + Duration::from_millis(10);
        for image in &images {
            assert!(matches!(
                loader.load_encoded(image, frame + 1, later),
                ImageLoadOutcome::Failed
            ));
        }
        loader.wait_for_all_results();
        loader.process_completions(frame + 1, later);
        loader.finish_frame(frame + 1);
        assert_eq!(
            lock(&hook_state.calls).values().sum::<usize>(),
            100,
            "visible encoded failures stay cached"
        );
    }

    #[test]
    fn failures_are_bounded_by_count() {
        let mut loader = sync_loader();
        let now = Instant::now();
        for i in 0..(MAX_CACHE_FAILURES + 8) {
            let frame = i as u64 + 1;
            loader.load_file(&format!("/nonexistent/failure_{i}.png"), frame, now);
            loader.finish_frame(frame);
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
        loader.finish_frame(2);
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
    #[test]
    fn retry_deadline_only_schedules_files_drawn_in_latest_frame() {
        let mut loader = sync_loader();
        let now = Instant::now();
        let missing = "/nonexistent/retry-deadline-only-drawn.png";
        assert!(matches!(
            loader.load_file(missing, 1, now),
            ImageLoadOutcome::Failed
        ));
        assert_eq!(loader.next_retry_at(), Some(now + RETRY_BASE));
        // Frame 2 does not draw the missing file, so it must not schedule
        // another retry wakeup.
        loader.process_completions(2, now);
        assert_eq!(loader.next_retry_at(), None);
        // Drawing it again in frame 3 re-schedules the retry deadline.
        assert!(matches!(
            loader.load_file(missing, 3, now + Duration::from_millis(10)),
            ImageLoadOutcome::Failed
        ));
        assert_eq!(loader.next_retry_at(), Some(now + RETRY_BASE));
    }

    #[test]
    fn completion_does_not_evict_image_drawn_in_previous_frame() {
        let image = Arc::new(Image::new(16, 16, vec![0; 16 * 16 * 4]));
        let image_len = image.data.len();
        let mut loader =
            ImageLoader::with_mode_and_limit(ImageLoadingMode::Sync, image_len + image_len / 2);
        let path = write_png("evict_previous_frame", 16, 16, [255, 0, 0, 255]);
        let path_str = path.to_str().unwrap().to_string();
        let now = Instant::now();
        assert!(matches!(
            loader.load_file(&path_str, 1, now),
            ImageLoadOutcome::Loaded(_)
        ));
        loader.set_mode(ImageLoadingMode::Async);
        let id = EncodedImage::new(vec![1_u8]).id();
        loader.set_encoded_loaded(
            id,
            ImageLoadResult::Loaded(Arc::new(Image::new(16, 16, vec![0; 16 * 16 * 4]))),
            2,
        );
        assert!(
            loader.files.contains_key(&path_str),
            "an image drawn in the previous frame must not be evicted by a completion"
        );
        assert!(loader.encoded.contains_key(&id));
        assert!(matches!(
            loader.load_file(&path_str, 2, now),
            ImageLoadOutcome::Loaded(_)
        ));
        loader.finish_frame(2);
        assert!(loader.files.contains_key(&path_str));
        assert!(loader.encoded.contains_key(&id));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn pending_entries_are_not_dropped_when_queue_is_full() {
        let mut loader = ImageLoader::default();
        let images: Vec<EncodedImage> = (0..80u32)
            .map(|i| EncodedImage::new(i.to_le_bytes().to_vec()))
            .collect();
        let now = Instant::now();
        for image in &images {
            assert!(matches!(
                loader.load_encoded(image, 1, now),
                ImageLoadOutcome::Pending
            ));
        }
        assert_eq!(loader.encoded.len(), 80, "all pending sources stay tracked");
        assert!(!loader.can_submit_job(), "queue cap stops submissions");
    }

    #[test]
    fn more_than_64_pending_images_decode_once_and_finish() {
        let mut loader = ImageLoader::default();
        loader.set_test_workers(1);
        let calls: Arc<Mutex<HashMap<ImageId, usize>>> = Arc::new(Mutex::new(HashMap::new()));
        let hook_calls = Arc::clone(&calls);
        loader.set_test_hook(Arc::new(move |key| {
            if let CompletionKey::Encoded(id) = key {
                *lock(&hook_calls).entry(*id).or_default() += 1;
            }
            Some(ImageLoadResult::Loaded(Arc::new(Image::new(
                1,
                1,
                vec![0, 0, 0, 255],
            ))))
        }));
        let images: Vec<EncodedImage> = (0..200u32)
            .map(|i| EncodedImage::new(i.to_le_bytes().to_vec()))
            .collect();
        let now = Instant::now();
        let mut frame = 1;
        loop {
            let mut all_loaded = true;
            for image in &images {
                if !matches!(
                    loader.load_encoded(image, frame, now),
                    ImageLoadOutcome::Loaded(_)
                ) {
                    all_loaded = false;
                }
            }
            if all_loaded {
                break;
            }
            loader.wait_for_all_results();
            loader.process_completions(frame, now);
            frame += 1;
            assert!(frame < 20, "all images should finish");
        }
        let calls = lock(&calls);
        assert_eq!(calls.len(), 200, "every image decoded");
        assert!(
            calls.values().all(|count| *count == 1),
            "every image decoded exactly once"
        );
    }

    #[test]
    fn drop_stops_after_current_job_without_draining_queue() {
        struct Gate {
            entered: bool,
            released: bool,
            calls: usize,
        }
        let gate = Arc::new((
            Mutex::new(Gate {
                entered: false,
                released: false,
                calls: 0,
            }),
            Condvar::new(),
        ));
        let mut loader = ImageLoader::default();
        loader.set_test_workers(1);
        let gate_hook = Arc::clone(&gate);
        loader.set_test_hook(Arc::new(move |_| {
            let (gate_lock, cv) = &*gate_hook;
            let mut state = lock(gate_lock);
            state.calls += 1;
            if !state.entered {
                state.entered = true;
                cv.notify_all();
                while !state.released {
                    state = cv
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
            }
            Some(ImageLoadResult::Loaded(Arc::new(Image::new(
                1,
                1,
                vec![0, 0, 0, 255],
            ))))
        }));
        let images: Vec<EncodedImage> = (0..10u32)
            .map(|i| EncodedImage::new(i.to_le_bytes().to_vec()))
            .collect();
        let now = Instant::now();
        for image in &images {
            assert!(matches!(
                loader.load_encoded(image, 1, now),
                ImageLoadOutcome::Pending
            ));
        }
        {
            let (gate_lock, cv) = &*gate;
            let mut state = lock(gate_lock);
            while !state.entered {
                state = cv
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }
        let drop_started = loader.drop_started_signal();
        let handle = thread::spawn(move || drop(loader));
        {
            let (started_lock, cv) = &*drop_started;
            let mut started = lock(started_lock);
            while !*started {
                started = cv
                    .wait(started)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }
        {
            let (gate_lock, cv) = &*gate;
            lock(gate_lock).released = true;
            cv.notify_all();
        }
        handle.join().expect("drop thread");
        let (gate_lock, _) = &*gate;
        assert_eq!(lock(gate_lock).calls, 1, "queued jobs are skipped on drop");
    }

    #[test]
    fn read_limited_from_stops_after_limit_plus_one() {
        struct CountingReader {
            inner: Cursor<Vec<u8>>,
            read: usize,
        }
        impl Read for CountingReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.inner.read(buf)?;
                self.read += n;
                Ok(n)
            }
        }
        let mut reader = CountingReader {
            inner: Cursor::new(vec![0_u8; 100]),
            read: 0,
        };
        let result = read_limited_from(&mut reader, 16).expect("read");
        assert!(result.is_none(), "over-limit data is rejected");
        assert_eq!(reader.read, 17, "reads at most limit + 1 bytes");
    }

    #[test]
    fn file_size_and_decode_reject_fifo_without_blocking() {
        #[cfg(unix)]
        {
            let fifo = temp_path("fifo_image");
            let status = std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .expect("run mkfifo");
            assert!(status.success());
            let path = fifo.to_str().unwrap();
            assert_eq!(super::super::image_size::file_size_for_test(path), None);
            assert!(matches!(decode_file(path), (ImageLoadResult::Failed, None)));
            std::fs::remove_file(&fifo).ok();
        }
    }

    #[test]
    fn pending_job_for_unused_source_is_canceled_before_decode() {
        struct Gate {
            entered: bool,
            released: bool,
            calls: HashMap<CompletionKey, usize>,
        }
        let gate = Arc::new((
            Mutex::new(Gate {
                entered: false,
                released: false,
                calls: HashMap::new(),
            }),
            Condvar::new(),
        ));
        let mut loader = ImageLoader::default();
        loader.set_test_workers(1);
        let gate_hook = Arc::clone(&gate);
        loader.set_test_hook(Arc::new(move |key| {
            let (gate_lock, cv) = &*gate_hook;
            let mut state = lock(gate_lock);
            *state.calls.entry(key.clone()).or_default() += 1;
            if !state.entered {
                state.entered = true;
                cv.notify_all();
                while !state.released {
                    state = cv
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
            }
            Some(ImageLoadResult::Loaded(Arc::new(Image::new(
                1,
                1,
                vec![0, 0, 0, 255],
            ))))
        }));
        let first = EncodedImage::new(vec![1_u8]);
        let second = EncodedImage::new(vec![2_u8]);
        let now = Instant::now();
        assert!(matches!(
            loader.load_encoded(&first, 1, now),
            ImageLoadOutcome::Pending
        ));
        assert!(matches!(
            loader.load_encoded(&second, 1, now),
            ImageLoadOutcome::Pending
        ));
        {
            let (gate_lock, cv) = &*gate;
            let mut state = lock(gate_lock);
            while !state.entered {
                state = cv
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }
        // Frame 2 draws only the first image; the second queued job is canceled.
        assert!(matches!(
            loader.load_encoded(&first, 2, now),
            ImageLoadOutcome::Pending
        ));
        loader.finish_frame(2);
        {
            let (gate_lock, cv) = &*gate;
            lock(gate_lock).released = true;
            cv.notify_all();
        }
        loader.wait_for_all_results();
        loader.process_completions(2, now);
        {
            let (gate_lock, _) = &*gate;
            let state = lock(gate_lock);
            assert_eq!(
                state.calls.get(&CompletionKey::Encoded(first.id())),
                Some(&1)
            );
            assert!(
                !state
                    .calls
                    .contains_key(&CompletionKey::Encoded(second.id()))
            );
        }
        assert!(matches!(
            loader.load_encoded(&first, 3, now),
            ImageLoadOutcome::Loaded(_)
        ));
        assert!(matches!(
            loader.load_encoded(&second, 3, now),
            ImageLoadOutcome::Pending
        ));
    }

    #[test]
    fn file_meta_rejects_non_regular_paths() {
        let dir = temp_path("not_regular_dir");
        std::fs::create_dir_all(&dir).expect("create temp dir");
        assert!(
            file_meta(dir.to_str().unwrap()).is_none(),
            "directories are not regular files"
        );
        #[cfg(unix)]
        {
            let fifo = temp_path("not_regular_fifo");
            let status = std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .expect("run mkfifo");
            assert!(status.success());
            assert!(
                file_meta(fifo.to_str().unwrap()).is_none(),
                "FIFOs are not regular files"
            );
            std::fs::remove_file(&fifo).ok();
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
