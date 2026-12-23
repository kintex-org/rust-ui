//! Glyph atlas that grows up to the device texture limit and then adds pages.
//!
//! Grayscale coverage masks and color (emoji) bitmaps live in separate spaces
//! because they use different texture formats: `R8Unorm` for grayscale and
//! `Rgba8Unorm` for color. Both use the same shelf packer.
//!
//! # Growth, pages, and eviction
//!
//! A page doubles its width and height up to the device's
//! `max_texture_dimension_2d` when a glyph does not fit. All cached entries are
//! repacked into the larger page and marked dirty so the GPU texture is resized
//! and rewritten. When a page is already at the maximum size and still full, an
//! additional page is added. Before a page grows beyond 2048 pixels or a new
//! page is added, glyphs unused for at least 120 frames are evicted and the
//! remaining entries are repacked; glyphs touched in the current frame are never
//! removed. Only a bitmap larger than the device limit cannot be cached.
//!
//! Color bitmaps arrive as straight-alpha RGBA8 from the text backend; the
//! atlas premultiplies them when caching so the color shader samples and
//! blends them directly.

use rui_core::hash::FastMap;
use rui_core::traits::{FontId, GlyphBitmap, GlyphFormat};
use wgpu::{
    Extent3d, Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};

/// Initial size of the grayscale atlas page in pixels.
pub(crate) const GRAY_ATLAS_SIZE: u32 = 1024;
/// Initial size of the color atlas page in pixels.
pub(crate) const COLOR_ATLAS_SIZE: u32 = 512;
/// Transparent border around each packed glyph to keep bilinear sampling clean.
const PADDING: u32 = 1;
/// Number of unused frames after which a glyph becomes eligible for eviction.
pub(crate) const GLYPH_RETENTION_FRAMES: u64 = 120;
/// Pages only grow beyond this edge after stale glyphs were evicted.
pub(crate) const ATLAS_PAGE_EVICT_LIMIT: u32 = 2048;

/// Quantizes the fractional pen position to one of four subpixel bins.
pub(crate) fn subpixel_level(pen_x_px: f32) -> u8 {
    let frac = pen_x_px - pen_x_px.floor();
    ((frac * 4.0).floor() as i32).clamp(0, 3) as u8
}

/// Key identifying a cached glyph bitmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub(crate) font: FontId,
    pub(crate) size_px_bits: u32,
    pub(crate) glyph_id: u32,
    pub(crate) subpixel: u8,
}

impl GlyphKey {
    pub(crate) fn new(font: FontId, size_px: f32, glyph_id: u32, subpixel: u8) -> Self {
        Self {
            font,
            size_px_bits: size_px.to_bits(),
            glyph_id,
            subpixel,
        }
    }
}

/// Which atlas space holds a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AtlasKind {
    Grayscale,
    Color,
}

impl AtlasKind {
    fn format(self) -> TextureFormat {
        match self {
            Self::Grayscale => TextureFormat::R8Unorm,
            Self::Color => TextureFormat::Rgba8Unorm,
        }
    }

    fn glyph_format(self) -> GlyphFormat {
        match self {
            Self::Grayscale => GlyphFormat::Grayscale,
            Self::Color => GlyphFormat::Color,
        }
    }

    fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Grayscale => 1,
            Self::Color => 4,
        }
    }

    fn initial_size(self) -> u32 {
        match self {
            Self::Grayscale => GRAY_ATLAS_SIZE,
            Self::Color => COLOR_ATLAS_SIZE,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Grayscale => "rui-render glyph atlas (grayscale)",
            Self::Color => "rui-render glyph atlas (color)",
        }
    }
}

/// Rectangle of a glyph inside its atlas page, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AtlasRegion {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// Everything the renderer needs to place and sample a cached glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlyphPlacement {
    pub(crate) kind: AtlasKind,
    pub(crate) page: u32,
    pub(crate) page_width: u32,
    pub(crate) page_height: u32,
    pub(crate) region: AtlasRegion,
    pub(crate) left: i32,
    pub(crate) top: i32,
}

#[derive(Clone)]
struct Entry {
    region: AtlasRegion,
    left: i32,
    top: i32,
    data: Vec<u8>,
    last_used: u64,
    uploaded: bool,
}

#[derive(Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    next_x: u32,
}

struct DirtyGlyph {
    region: AtlasRegion,
    data: Vec<u8>,
}

/// A single shelf-packed atlas page.
pub(crate) struct AtlasPage {
    kind: AtlasKind,
    width: u32,
    height: u32,
    shelves: Vec<Shelf>,
    next_y: u32,
    entries: FastMap<GlyphKey, Entry>,
}

impl AtlasPage {
    pub(crate) fn new(kind: AtlasKind, width: u32, height: u32) -> Self {
        Self {
            kind,
            width,
            height,
            shelves: Vec::new(),
            next_y: 0,
            entries: FastMap::default(),
        }
    }

    /// Number of cached glyphs.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Places a new glyph of the given size, or returns `None` when full.
    fn place_new(&mut self, width: u32, height: u32) -> Option<AtlasRegion> {
        let needed_width = width + PADDING * 2;
        let needed_height = height + PADDING * 2;
        if needed_width > self.width || needed_height > self.height {
            return None;
        }
        for shelf in &mut self.shelves {
            if shelf.height >= needed_height && shelf.next_x + needed_width <= self.width {
                let region = AtlasRegion {
                    x: shelf.next_x + PADDING,
                    y: shelf.y + PADDING,
                    width,
                    height,
                };
                shelf.next_x += needed_width;
                return Some(region);
            }
        }
        if self.next_y + needed_height <= self.height {
            let shelf = Shelf {
                y: self.next_y,
                height: needed_height,
                next_x: needed_width,
            };
            self.shelves.push(shelf);
            self.next_y += needed_height;
            return Some(AtlasRegion {
                x: PADDING,
                y: shelf.y + PADDING,
                width,
                height,
            });
        }
        None
    }

    fn touch_existing(&mut self, key: &GlyphKey, frame: u64) -> bool {
        match self.entries.get_mut(key) {
            Some(entry) => {
                entry.last_used = frame;
                true
            }
            None => false,
        }
    }

    /// Evicts glyphs unused for at least [`GLYPH_RETENTION_FRAMES`] frames and
    /// repacks the remaining entries on this page.
    ///
    /// Glyphs touched in `frame` are never removed. Retained entries are marked
    /// dirty so the texture is rewritten at their new positions. Returns the
    /// number of evicted glyphs; when repacking fails nothing is removed.
    pub(crate) fn evict_stale(&mut self, frame: u64) -> usize {
        let mut stale_count = 0usize;
        let mut retained: Vec<(GlyphKey, Entry)> = Vec::with_capacity(self.entries.len());
        for (key, entry) in &self.entries {
            let stale = entry.last_used < frame
                && frame.saturating_sub(entry.last_used) >= GLYPH_RETENTION_FRAMES;
            if stale {
                stale_count += 1;
            } else {
                retained.push((*key, entry.clone()));
            }
        }
        if stale_count == 0 {
            return 0;
        }
        retained.sort_by(|a, b| {
            b.1.region
                .height
                .cmp(&a.1.region.height)
                .then_with(|| b.1.region.width.cmp(&a.1.region.width))
        });
        let mut repacked = AtlasPage::new(self.kind, self.width, self.height);
        for (key, mut entry) in retained {
            let Some(region) = repacked.place_new(entry.region.width, entry.region.height) else {
                return 0;
            };
            entry.region = region;
            entry.uploaded = false;
            repacked.entries.insert(key, entry);
        }
        *self = repacked;
        stale_count
    }

    /// Inserts a glyph bitmap when it fits on this page.
    ///
    /// Returns `true` when the glyph is cached after the call.
    pub(crate) fn insert(&mut self, key: GlyphKey, bitmap: &GlyphBitmap, frame: u64) -> bool {
        if bitmap.format != self.kind.glyph_format() {
            return false;
        }
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = frame;
            return true;
        }
        if bitmap.width == 0 || bitmap.height == 0 {
            return false;
        }
        let expected_len = (bitmap.width * bitmap.height * self.kind.bytes_per_pixel()) as usize;
        if bitmap.data.len() < expected_len {
            return false;
        }
        let Some(region) = self.place_new(bitmap.width, bitmap.height) else {
            return false;
        };
        let mut data = bitmap.data[..expected_len].to_vec();
        if self.kind == AtlasKind::Color {
            // Color bitmaps arrive straight-alpha from the text backend; cache
            // them premultiplied so the color shader blends them directly.
            crate::pipelines::premultiply_rgba8(&mut data);
        }
        let entry = Entry {
            region,
            left: bitmap.left,
            top: bitmap.top,
            data,
            last_used: frame,
            uploaded: false,
        };
        self.entries.insert(key, entry);
        true
    }

    /// Tries to replace this page with a larger one, repacking every entry.
    ///
    /// The page is only changed when every existing entry fits again. All
    /// retained entries are marked dirty so the GPU texture is rewritten.
    pub(crate) fn try_grow(&mut self, width: u32, height: u32) -> bool {
        if width < self.width
            || height < self.height
            || (width == self.width && height == self.height)
        {
            return false;
        }
        let mut all: Vec<(GlyphKey, Entry)> = self
            .entries
            .iter()
            .map(|(key, entry)| (*key, entry.clone()))
            .collect();
        all.sort_by(|a, b| {
            b.1.region
                .height
                .cmp(&a.1.region.height)
                .then_with(|| b.1.region.width.cmp(&a.1.region.width))
        });
        let mut grown = AtlasPage::new(self.kind, width, height);
        for (key, mut entry) in all {
            let Some(region) = grown.place_new(entry.region.width, entry.region.height) else {
                return false;
            };
            entry.region = region;
            entry.uploaded = false;
            grown.entries.insert(key, entry);
        }
        *self = grown;
        true
    }

    /// Looks up a glyph and records that it is used in `frame`.
    pub(crate) fn lookup(&mut self, key: &GlyphKey, frame: u64) -> Option<GlyphPlacement> {
        let entry = self.entries.get_mut(key)?;
        entry.last_used = frame;
        Some(GlyphPlacement {
            kind: self.kind,
            page: 0,
            page_width: self.width,
            page_height: self.height,
            region: entry.region,
            left: entry.left,
            top: entry.top,
        })
    }

    /// Returns glyphs whose GPU pixels are outdated and marks them uploaded.
    fn take_dirty(&mut self) -> Vec<DirtyGlyph> {
        let mut dirty = Vec::new();
        for entry in self.entries.values_mut() {
            if !entry.uploaded {
                entry.uploaded = true;
                dirty.push(DirtyGlyph {
                    region: entry.region,
                    data: entry.data.clone(),
                });
            }
        }
        dirty
    }
}

/// GPU texture for one atlas page.
struct AtlasTexture {
    texture: wgpu::Texture,
    view: TextureView,
    width: u32,
    height: u32,
}

impl AtlasTexture {
    fn new(device: &wgpu::Device, kind: AtlasKind, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(kind.label()),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: kind.format(),
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        Self {
            texture,
            view,
            width,
            height,
        }
    }
}

/// CPU pages and GPU textures for one glyph format (grayscale or color).
struct GlyphSpace {
    kind: AtlasKind,
    max_texture: u32,
    pages: Vec<AtlasPage>,
    textures: Vec<AtlasTexture>,
    layout_changed: bool,
    evictions: u64,
}

impl GlyphSpace {
    fn new(device: &wgpu::Device, kind: AtlasKind, max_texture: u32) -> Self {
        let initial = kind.initial_size().min(max_texture).max(1);
        let page = AtlasPage::new(kind, initial, initial);
        let texture = AtlasTexture::new(device, kind, initial, initial);
        Self {
            kind,
            max_texture,
            pages: vec![page],
            textures: vec![texture],
            layout_changed: false,
            evictions: 0,
        }
    }

    fn layout_allows(&self, bitmap: &GlyphBitmap) -> bool {
        if bitmap.format != self.kind.glyph_format() {
            return false;
        }
        if bitmap.width == 0 || bitmap.height == 0 {
            return false;
        }
        let expected_len = (bitmap.width * bitmap.height * self.kind.bytes_per_pixel()) as usize;
        if bitmap.data.len() < expected_len {
            return false;
        }
        let needed_width = bitmap.width.saturating_add(PADDING * 2);
        let needed_height = bitmap.height.saturating_add(PADDING * 2);
        needed_width <= self.max_texture && needed_height <= self.max_texture
    }

    fn insert(&mut self, key: GlyphKey, bitmap: &GlyphBitmap, frame: u64) -> bool {
        if !self.layout_allows(bitmap) {
            return false;
        }
        for page in &mut self.pages {
            if page.touch_existing(&key, frame) {
                return true;
            }
        }
        for page in &mut self.pages {
            if page.insert(key, bitmap, frame) {
                return true;
            }
        }
        let mut evicted_this_insert = false;
        // Grow the last page up to the device texture limit.
        if let Some(last) = self.pages.len().checked_sub(1) {
            loop {
                let (width, height) = (self.pages[last].width, self.pages[last].height);
                let new_width = (width * 2).min(self.max_texture);
                let new_height = (height * 2).min(self.max_texture);
                if new_width == width && new_height == height {
                    break;
                }
                if (new_width > ATLAS_PAGE_EVICT_LIMIT || new_height > ATLAS_PAGE_EVICT_LIMIT)
                    && !evicted_this_insert
                {
                    evicted_this_insert = true;
                    if self.evict_stale(frame) > 0 {
                        for page in &mut self.pages {
                            if page.insert(key, bitmap, frame) {
                                return true;
                            }
                        }
                    }
                }
                if !self.pages[last].try_grow(new_width, new_height) {
                    break;
                }
                self.layout_changed = true;
                if self.pages[last].insert(key, bitmap, frame) {
                    return true;
                }
            }
        }
        // The last page is at the device limit: evict stale glyphs before
        // adding another page.
        if !evicted_this_insert && self.evict_stale(frame) > 0 {
            for page in &mut self.pages {
                if page.insert(key, bitmap, frame) {
                    return true;
                }
            }
        }
        let mut width = self.kind.initial_size().min(self.max_texture).max(1);
        let needed_width = bitmap.width.saturating_add(PADDING * 2);
        while width < needed_width && width < self.max_texture {
            width = (width * 2).min(self.max_texture);
        }
        let mut height = self.kind.initial_size().min(self.max_texture).max(1);
        let needed_height = bitmap.height.saturating_add(PADDING * 2);
        while height < needed_height && height < self.max_texture {
            height = (height * 2).min(self.max_texture);
        }
        if width < needed_width || height < needed_height {
            return false;
        }
        let mut page = AtlasPage::new(self.kind, width, height);
        if page.insert(key, bitmap, frame) {
            self.pages.push(page);
            self.layout_changed = true;
            true
        } else {
            false
        }
    }

    fn lookup(&mut self, key: &GlyphKey, frame: u64) -> Option<GlyphPlacement> {
        for (index, page) in self.pages.iter_mut().enumerate() {
            if let Some(mut placement) = page.lookup(key, frame) {
                placement.page = index as u32;
                return Some(placement);
            }
        }
        None
    }

    fn cached_len(&self) -> usize {
        self.pages.iter().map(AtlasPage::len).sum()
    }

    fn evict_stale(&mut self, frame: u64) -> u64 {
        let mut evicted = 0u64;
        for page in &mut self.pages {
            evicted += page.evict_stale(frame) as u64;
        }
        self.evictions += evicted;
        evicted
    }

    fn evictions(&self) -> u64 {
        self.evictions
    }

    fn take_layout_changed(&mut self) -> bool {
        std::mem::replace(&mut self.layout_changed, false)
    }

    fn page_count(&self) -> usize {
        self.textures.len()
    }

    fn view(&self, page: usize) -> Option<&TextureView> {
        self.textures.get(page).map(|texture| &texture.view)
    }

    fn sync_and_upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        while self.textures.len() < self.pages.len() {
            let page = &self.pages[self.textures.len()];
            self.textures.push(AtlasTexture::new(
                device,
                self.kind,
                page.width,
                page.height,
            ));
        }
        for index in 0..self.pages.len() {
            let (page_width, page_height) = (self.pages[index].width, self.pages[index].height);
            let texture = &mut self.textures[index];
            if texture.width != page_width || texture.height != page_height {
                *texture = AtlasTexture::new(device, self.kind, page_width, page_height);
            }
            let dirty = self.pages[index].take_dirty();
            for glyph in dirty {
                let bytes_per_row = glyph.region.width * self.kind.bytes_per_pixel();
                upload_glyph(queue, &texture.texture, &glyph, bytes_per_row);
            }
        }
    }
}

/// GPU-backed grayscale and color glyph atlases with growing pages.
pub(crate) struct GlyphAtlas {
    gray: GlyphSpace,
    color: GlyphSpace,
    revision: u64,
}

impl GlyphAtlas {
    /// Creates the atlas spaces with their initial GPU textures.
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let max_texture = device.limits().max_texture_dimension_2d;
        Self {
            gray: GlyphSpace::new(device, AtlasKind::Grayscale, max_texture),
            color: GlyphSpace::new(device, AtlasKind::Color, max_texture),
            revision: 0,
        }
    }

    /// Revision incremented whenever a page is resized or added.
    ///
    /// The renderer rebuilds bind groups when this changes.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Number of grayscale atlas pages.
    pub(crate) fn gray_page_count(&self) -> usize {
        self.gray.page_count()
    }

    /// Texture view of a grayscale atlas page.
    pub(crate) fn gray_view(&self, page: usize) -> Option<&TextureView> {
        self.gray.view(page)
    }

    /// Number of color atlas pages.
    pub(crate) fn color_page_count(&self) -> usize {
        self.color.page_count()
    }

    /// Texture view of a color atlas page.
    pub(crate) fn color_view(&self, page: usize) -> Option<&TextureView> {
        self.color.view(page)
    }

    /// Caches a rasterized glyph in the matching format space.
    ///
    /// Returns `true` when the glyph is cached after the call.
    pub(crate) fn insert(&mut self, key: GlyphKey, bitmap: &GlyphBitmap, frame: u64) -> bool {
        let cached = match bitmap.format {
            GlyphFormat::Grayscale => self.gray.insert(key, bitmap, frame),
            GlyphFormat::Color => self.color.insert(key, bitmap, frame),
        };
        if self.gray.take_layout_changed() || self.color.take_layout_changed() {
            self.revision += 1;
        }
        cached
    }

    /// Looks up a glyph on any page and marks it used in `frame`.
    pub(crate) fn lookup(&mut self, key: &GlyphKey, frame: u64) -> Option<GlyphPlacement> {
        if let Some(placement) = self.gray.lookup(key, frame) {
            return Some(placement);
        }
        self.color.lookup(key, frame)
    }

    /// Number of cached glyphs across all pages.
    pub(crate) fn cached_len(&self) -> usize {
        self.gray.cached_len() + self.color.cached_len()
    }

    /// Number of glyphs evicted from the atlases so far.
    pub(crate) fn evictions(&self) -> u64 {
        self.gray.evictions() + self.color.evictions()
    }

    /// Creates or resizes atlas textures and uploads dirty glyph bitmaps.
    pub(crate) fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.gray.sync_and_upload(device, queue);
        self.color.sync_and_upload(device, queue);
    }
}

fn upload_glyph(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    glyph: &DirtyGlyph,
    bytes_per_row: u32,
) {
    queue.write_texture(
        TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: Origin3d {
                x: glyph.region.x,
                y: glyph.region.y,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        &glyph.data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bytes_per_row),
            rows_per_image: Some(glyph.region.height),
        },
        Extent3d {
            width: glyph.region.width,
            height: glyph.region.height,
            depth_or_array_layers: 1,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(width: u32, height: u32, format: GlyphFormat) -> GlyphBitmap {
        let channels = match format {
            GlyphFormat::Grayscale => 1,
            GlyphFormat::Color => 4,
        };
        GlyphBitmap {
            width,
            height,
            left: 1,
            top: 2,
            advance: width as f32,
            format,
            data: vec![207; (width * height * channels) as usize],
        }
    }

    fn key(glyph_id: u32) -> GlyphKey {
        GlyphKey::new(FontId(0), 16.0, glyph_id, 0)
    }

    fn overlaps(a: AtlasRegion, b: AtlasRegion) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn allocates_and_looks_up_glyphs() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 64, 64);
        let glyph = bitmap(10, 12, GlyphFormat::Grayscale);
        assert!(page.insert(key(1), &glyph, 1));
        assert_eq!(page.len(), 1);
        let placement = page.lookup(&key(1), 1).expect("glyph is cached");
        assert_eq!(placement.region.width, 10);
        assert_eq!(placement.region.height, 12);
        assert_eq!((placement.left, placement.top), (1, 2));
        assert_eq!(placement.kind, AtlasKind::Grayscale);
        assert!(placement.region.x + 10 <= 64 && placement.region.y + 12 <= 64);
    }

    #[test]
    fn inserts_refresh_last_used_without_allocating() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 64, 64);
        let glyph = bitmap(8, 8, GlyphFormat::Grayscale);
        assert!(page.insert(key(1), &glyph, 1));
        let first = page.lookup(&key(1), 1).unwrap().region;
        assert!(page.insert(key(1), &glyph, 5));
        let second = page.lookup(&key(1), 5).unwrap().region;
        assert_eq!(first, second);
        assert_eq!(page.len(), 1);
    }

    #[test]
    fn rejects_wrong_format_and_oversized_glyphs() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 32, 32);
        assert!(!page.insert(key(1), &bitmap(8, 8, GlyphFormat::Color), 1));
        assert!(!page.insert(key(2), &bitmap(40, 8, GlyphFormat::Grayscale), 1));
        assert!(!page.insert(key(3), &bitmap(0, 8, GlyphFormat::Grayscale), 1));
        assert_eq!(page.len(), 0);
    }

    #[test]
    fn full_page_does_not_drop_glyphs() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 40, 40);
        let glyph = bitmap(16, 16, GlyphFormat::Grayscale);
        // 40x40 fits two 18px shelves per row and two rows: four glyphs.
        for id in 0..4 {
            assert!(page.insert(key(id), &glyph, 1));
        }
        assert_eq!(page.len(), 4);
        assert!(!page.insert(key(4), &glyph, 1));
        assert_eq!(page.len(), 4);
        for id in 0..4 {
            assert!(page.lookup(&key(id), 2).is_some());
        }
    }

    #[test]
    fn growing_a_page_repacks_entries_and_marks_them_dirty() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 40, 40);
        let glyph = bitmap(16, 16, GlyphFormat::Grayscale);
        for id in 0..4 {
            assert!(page.insert(key(id), &glyph, 1));
        }
        assert_eq!(page.take_dirty().len(), 4);
        assert!(page.take_dirty().is_empty());

        assert!(page.try_grow(80, 80));
        assert_eq!(page.len(), 4);
        assert!(page.insert(key(4), &glyph, 2));
        assert_eq!(page.len(), 5);
        assert_eq!(page.take_dirty().len(), 5);

        let regions: Vec<AtlasRegion> = (0..5)
            .map(|id| page.lookup(&key(id), 2).expect("glyph retained").region)
            .collect();
        for region in &regions {
            assert!(region.x + region.width <= 80 && region.y + region.height <= 80);
        }
        for (i, a) in regions.iter().enumerate() {
            for b in &regions[i + 1..] {
                assert!(!overlaps(*a, *b));
            }
        }
    }

    #[test]
    fn growth_rejects_shrinking_or_failing_repack() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 64, 64);
        let glyph = bitmap(16, 16, GlyphFormat::Grayscale);
        assert!(page.insert(key(1), &glyph, 1));
        assert!(!page.try_grow(32, 32));
        assert_eq!(page.len(), 1);
    }

    #[test]
    fn color_page_uses_rgba_byte_size() {
        let mut page = AtlasPage::new(AtlasKind::Color, 32, 32);
        let glyph = bitmap(4, 4, GlyphFormat::Color);
        assert!(page.insert(key(1), &glyph, 1));
        assert_eq!(page.len(), 1);
        let dirty = page.take_dirty();
        assert_eq!(dirty.len(), 1);
        assert_eq!(dirty[0].data.len(), 4 * 4 * 4);
    }

    #[test]
    fn color_bitmaps_are_cached_premultiplied() {
        let mut page = AtlasPage::new(AtlasKind::Color, 32, 32);
        let mut straight = bitmap(2, 1, GlyphFormat::Color);
        straight.data = vec![255, 255, 255, 128, 200, 100, 50, 255];
        assert!(page.insert(key(1), &straight, 1));
        let dirty = page.take_dirty();
        assert_eq!(
            dirty[0].data,
            vec![128, 128, 128, 128, 200, 100, 50, 255],
            "color glyphs are premultiplied when cached"
        );
    }

    #[test]
    fn grayscale_bitmaps_are_not_premultiplied() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 32, 32);
        let glyph = bitmap(2, 2, GlyphFormat::Grayscale);
        assert!(page.insert(key(1), &glyph, 1));
        let dirty = page.take_dirty();
        assert_eq!(dirty[0].data, vec![207; 4]);
    }

    #[test]
    fn eviction_removes_stale_glyphs_repacks_and_keeps_current_frame() {
        let mut page = AtlasPage::new(AtlasKind::Grayscale, 80, 80);
        let glyph = bitmap(16, 16, GlyphFormat::Grayscale);
        for id in 0..4 {
            assert!(page.insert(key(id), &glyph, 1));
        }
        let _ = page.take_dirty();
        assert!(page.lookup(&key(0), 121).is_some());
        assert_eq!(page.evict_stale(121), 3);
        assert!(page.lookup(&key(0), 121).is_some());
        for id in 1..4 {
            assert!(page.lookup(&key(id), 121).is_none());
        }
        assert_eq!(page.take_dirty().len(), 1);
        assert!(page.insert(key(5), &glyph, 121));
        assert_eq!(page.evict_stale(121), 0);
        assert_eq!(page.len(), 2);
    }

    #[test]
    fn subpixel_level_quantizes_to_quarters() {
        assert_eq!(subpixel_level(3.0), 0);
        assert_eq!(subpixel_level(3.1), 0);
        assert_eq!(subpixel_level(3.3), 1);
        assert_eq!(subpixel_level(3.5), 2);
        assert_eq!(subpixel_level(3.99), 3);
    }
}
