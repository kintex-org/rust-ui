//! Reused staging buffers for streams of large images.
//!
//! `Queue::write_texture` allocates a new staging buffer per call. For a large
//! image, most of its cost is the page faults of that new memory, not the
//! copy. Streams therefore write into buffers that stay mapped between frames.
//! [`ImageUploader`] moves the remaining copy off the UI thread.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use rui_core::scene::Image;

use wgpu::{
    Buffer, BufferDescriptor, BufferUsages, COPY_BYTES_PER_ROW_ALIGNMENT, CommandEncoderDescriptor,
    Device, Extent3d, MapMode, Queue, TexelCopyBufferInfo, TexelCopyBufferLayout, Texture,
};

use crate::pipelines::premultiply_rgba8_into;

/// Smallest image that uses the pool. The separate submit costs more than the
/// new staging memory below this size.
pub(crate) const MIN_POOLED_BYTES: usize = 256 * 1024;

/// Most buffers the pool owns, including prepared ones and those the GPU still
/// reads. Further uploads are refused, so a stalled GPU cannot grow the pool.
const MAX_BUFFERS: usize = 4;

/// Frames after which an unused buffer is released.
const RETAIN_FRAMES: u64 = 120;

/// Bytes premultiplied at once before they go to the mapped buffer, which is
/// write-only. Small enough to stay in the L1 cache.
const BLOCK_BYTES: usize = 16 * 1024;

struct Staging {
    buffer: Buffer,
    last_used: u64,
}

/// A mapped buffer that already holds the pixels of `image`.
struct Prepared {
    /// Keeps the allocation, so no other image can get the same address.
    image: Weak<Image>,
    staging: Staging,
}

struct Shared {
    /// Mapped buffers, the most recently returned last. A buffer only gets here
    /// once it is mapped, and wgpu maps it only after the GPU has finished
    /// reading it, so every buffer in this list is idle.
    free: Vec<Staging>,
    prepared: Vec<Prepared>,
    /// Buffers being written or read by the GPU.
    busy: usize,
    /// Receives `None` for a buffer that could not be mapped again.
    returned: Receiver<Option<Staging>>,
    sender: Sender<Option<Staging>>,
    frame: u64,
}

impl Shared {
    /// Takes back buffers the GPU has read and those of dropped images.
    fn receive(&mut self) {
        while let Ok(staging) = self.returned.try_recv() {
            self.busy -= 1;
            self.free.extend(staging);
        }
        let dropped = self
            .prepared
            .extract_if(.., |prepared| prepared.image.strong_count() == 0);
        self.free.extend(dropped.map(|prepared| prepared.staging));
    }

    fn len(&self) -> usize {
        self.free.len() + self.prepared.len() + self.busy
    }

    /// Reserves a buffer of `size` bytes. `Some(None)` asks the caller to
    /// create it, without holding the lock.
    fn reserve(&mut self, size: u64) -> Option<Option<Buffer>> {
        self.receive();
        let found = self.free.iter().rposition(|s| s.buffer.size() == size);
        let buffer = found.map(|index| self.free.remove(index).buffer);
        if buffer.is_none() && self.len() >= MAX_BUFFERS {
            // Prefer the current size over the oldest free one.
            if self.free.is_empty() {
                return None;
            }
            self.free.remove(0);
        }
        self.busy += 1;
        Some(buffer)
    }
}

/// Bytes per row of a GPU copy of an image `width` pixels wide.
fn stride(width: u32) -> usize {
    (width as usize * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT as usize)
}

/// Writes tightly packed pixels to a mapped buffer. Returns false when the
/// buffer is not mapped, for example after a device loss, so memory the GPU
/// still reads is never written.
fn write_pixels(buffer: &Buffer, width: u32, pixels: &[u8], premultiply: bool) -> bool {
    let Ok(mut mapped) = buffer.get_mapped_range_mut(..) else {
        return false;
    };
    let row_bytes = width as usize * 4;
    let stride = stride(width);
    // Rows without padding are one run.
    let run = if stride == row_bytes {
        pixels.len()
    } else {
        row_bytes
    };
    let mut block = [0u8; BLOCK_BYTES];
    for (row, source) in pixels.chunks(run).enumerate() {
        let start = row * stride;
        if !premultiply {
            mapped
                .slice(start..start + source.len())
                .copy_from_slice(source);
            continue;
        }
        for (index, part) in source.chunks(BLOCK_BYTES).enumerate() {
            let start = start + index * BLOCK_BYTES;
            let block = &mut block[..part.len()];
            premultiply_rgba8_into(part, block);
            mapped
                .slice(start..start + part.len())
                .copy_from_slice(block);
        }
    }
    true
}

/// Prepares image uploads on another thread than the UI thread.
///
/// The renderer uploads an image when it first draws it, which copies all
/// pixels on the UI thread. For a stream of large images, such as video, call
/// [`prepare`](Self::prepare) on the thread that decodes them, before handing
/// the image to the UI. The renderer then only records the GPU copy.
///
/// Get it from [`WgpuRenderer::image_uploader`](crate::WgpuRenderer::image_uploader).
/// Clones share their buffers with the renderer. After a device loss, get a new
/// one from the rebuilt renderer; the old one then prepares nothing.
///
/// # Example
///
/// ```no_run
/// use std::sync::Arc;
///
/// use rui_core::scene::Image;
/// use rui_render::WgpuRenderer;
///
/// let renderer = WgpuRenderer::new();
/// let uploader = renderer.image_uploader();
/// std::thread::spawn(move || {
///     let frame = Arc::new(Image::new_opaque(1920, 1080, vec![255; 1920 * 1080 * 4]));
///     uploader.prepare(&frame);
///     // Send `frame` to the UI thread and show it with `ImageSrc::from(frame)`.
/// });
/// ```
#[derive(Clone)]
pub struct ImageUploader {
    device: Device,
    shared: Arc<Mutex<Shared>>,
}

impl std::fmt::Debug for ImageUploader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageUploader").finish_non_exhaustive()
    }
}

impl ImageUploader {
    pub(crate) fn new(device: &Device) -> Self {
        let (sender, returned) = channel();
        Self {
            device: device.clone(),
            shared: Arc::new(Mutex::new(Shared {
                free: Vec::new(),
                prepared: Vec::new(),
                busy: 0,
                returned,
                sender,
                frame: 0,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Copies the pixels of `image` into upload memory on the calling thread.
    ///
    /// Returns whether the image is prepared. It returns false for images below
    /// 256 KiB, for invalid sizes, and when too many prepared images wait to be
    /// drawn. The image still renders correctly then; the renderer copies it
    /// when it is drawn.
    ///
    /// Prepare only images that are drawn soon and were not drawn before. Upload
    /// memory of an image that is dropped without being drawn is reused.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use std::sync::Arc;
    ///
    /// use rui_core::scene::Image;
    /// use rui_render::WgpuRenderer;
    ///
    /// let uploader = WgpuRenderer::new().image_uploader();
    /// let image = Arc::new(Image::new_opaque(640, 480, vec![255; 640 * 480 * 4]));
    /// assert!(uploader.prepare(&image));
    /// ```
    pub fn prepare(&self, image: &Arc<Image>) -> bool {
        let max = self.device.limits().max_texture_dimension_2d;
        if image.width > max || image.height > max {
            return false;
        }
        let expected = image.width as usize * image.height as usize * 4;
        let Some(pixels) = image.data.get(..expected) else {
            return false;
        };
        let weak = Arc::downgrade(image);
        if self
            .lock()
            .prepared
            .iter()
            .any(|entry| entry.image.ptr_eq(&weak))
        {
            return true;
        }
        let Some(buffer) = self.fill(image.width, image.height, pixels, !image.is_opaque()) else {
            return false;
        };
        let mut shared = self.lock();
        shared.busy -= 1;
        let last_used = shared.frame;
        shared.prepared.push(Prepared {
            image: weak,
            staging: Staging { buffer, last_used },
        });
        true
    }

    /// Writes pixels to a free buffer, which counts as busy afterwards.
    fn fill(&self, width: u32, height: u32, pixels: &[u8], premultiply: bool) -> Option<Buffer> {
        if pixels.len() < MIN_POOLED_BYTES {
            return None;
        }
        let size = stride(width) as u64 * u64::from(height);
        let reserved = self.lock().reserve(size)?;
        // The lock is free while creating and writing, so a thread preparing an
        // image never holds up the UI thread.
        let buffer = reserved.unwrap_or_else(|| {
            self.device.create_buffer(&BufferDescriptor {
                label: Some("rui-render image staging"),
                size,
                usage: BufferUsages::MAP_WRITE | BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            })
        });
        if !write_pixels(&buffer, width, pixels, premultiply) {
            self.lock().busy -= 1;
            return None;
        }
        Some(buffer)
    }

    /// Takes back finished buffers and releases those unused for a while.
    pub(crate) fn begin_frame(&self, frame: u64) {
        let mut shared = self.lock();
        shared.frame = frame;
        shared.receive();
        let recent = |staging: &Staging| frame.saturating_sub(staging.last_used) <= RETAIN_FRAMES;
        shared.free.retain(recent);
        shared.prepared.retain(|entry| recent(&entry.staging));
    }

    /// Releases every buffer that is neither prepared nor busy.
    pub(crate) fn clear(&self) {
        let mut shared = self.lock();
        shared.receive();
        shared.free.clear();
    }

    /// Uploads `image` to the whole `texture` of the same size and submits the
    /// copy, so it runs before everything submitted later.
    ///
    /// Uses the prepared pixels if there are any, and otherwise copies them now
    /// if `streaming` is set. Returns false without an upload when neither is
    /// possible; the caller then uses `Queue::write_texture`.
    pub(crate) fn upload(
        &self,
        queue: &Queue,
        texture: &Texture,
        image: &Arc<Image>,
        pixels: &[u8],
        streaming: bool,
    ) -> bool {
        let prepared = {
            let mut shared = self.lock();
            let index = shared
                .prepared
                .iter()
                .position(|entry| std::ptr::eq(entry.image.as_ptr(), Arc::as_ptr(image)));
            index.map(|index| {
                shared.busy += 1;
                shared.prepared.remove(index).staging.buffer
            })
        };
        let (width, height) = (image.width, image.height);
        let buffer = match prepared {
            Some(buffer) => buffer,
            None if streaming => match self.fill(width, height, pixels, !image.is_opaque()) {
                Some(buffer) => buffer,
                None => return false,
            },
            None => return false,
        };
        buffer.unmap();
        let mut encoder = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("rui-render image upload"),
            });
        encoder.copy_buffer_to_texture(
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride(width) as u32),
                    rows_per_image: Some(height),
                },
            },
            texture.as_image_copy(),
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let (sender, last_used) = {
            let shared = self.lock();
            (shared.sender.clone(), shared.frame)
        };
        let returned = buffer.clone();
        // The callback reports success only after this submission has finished
        // on the GPU and the buffer is mapped again.
        encoder.map_buffer_on_submit(&buffer, MapMode::Write, .., move |result| {
            // The receiver is gone once the renderer and all handles are dropped.
            let _ = sender.send(result.ok().map(|()| Staging {
                buffer: returned,
                last_used,
            }));
        });
        queue.submit([encoder.finish()]);
        true
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_that_is_not_mapped_is_never_written() {
        let Ok(context) = crate::GpuContext::new() else {
            return;
        };
        let pixels = [255; 64 * 4];
        let buffer = context.device().create_buffer(&BufferDescriptor {
            label: None,
            size: pixels.len() as u64,
            usage: BufferUsages::MAP_WRITE | BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        });
        assert!(write_pixels(&buffer, 64, &pixels, false));
        // The GPU owns the buffer from here on.
        buffer.unmap();
        assert!(!write_pixels(&buffer, 64, &pixels, false));
    }
}
