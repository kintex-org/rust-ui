//! Display list produced by the frame pipeline and consumed by renderers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rui_style::Rgba;

use crate::geom::{Affine, Corners, Insets, Point, Rect};
use crate::traits::FontId;

/// RGBA8 pixel buffer, row-major from top-left.
///
/// Channel order is red, green, blue, alpha; alpha is straight (non-premultiplied).
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
///
/// let image = Image::new(1, 1, vec![255, 0, 0, 255]);
/// assert_eq!(image.data.len(), 4);
/// ```
#[derive(Clone, Debug)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixels; expected length is `width * height * 4`.
    pub data: Vec<u8>,
    /// Whether the creator promises that every pixel has alpha 255.
    opaque: bool,
}

impl Image {
    /// Creates an image from raw RGBA8 pixels.
    ///
    /// The image is treated as possibly translucent: the renderer copies and
    /// premultiplies the pixels on upload. Use [`Image::new_opaque`] when every
    /// pixel is known to have alpha 255.
    ///
    /// ```rust
    /// use rui_core::scene::Image;
    ///
    /// let image = Image::new(2, 2, vec![0; 16]);
    /// assert_eq!(image.data.len(), 16);
    /// assert!(!image.is_opaque());
    /// ```
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Self {
        Self {
            width,
            height,
            data,
            opaque: false,
        }
    }

    /// Creates an image whose pixels are promised to be fully opaque.
    ///
    /// The renderer skips the copy and the premultiply pass on upload and
    /// writes `data` to the texture directly. The promise must hold: a pixel
    /// with alpha below 255 keeps its straight-alpha color value instead of
    /// the premultiplied one, which shifts colors at translucent pixels.
    /// Changing the public `data` after construction can break the promise the
    /// same way. This is not unsafe; it only affects the rendered colors.
    ///
    /// ```rust
    /// use rui_core::scene::Image;
    ///
    /// let image = Image::new_opaque(2, 2, vec![255; 16]);
    /// assert!(image.is_opaque());
    /// ```
    pub fn new_opaque(width: u32, height: u32, data: Vec<u8>) -> Self {
        Self {
            width,
            height,
            data,
            opaque: true,
        }
    }

    /// Returns whether the creator promised that every pixel has alpha 255.
    ///
    /// ```rust
    /// use rui_core::scene::Image;
    ///
    /// assert!(!Image::new(1, 1, vec![255; 4]).is_opaque());
    /// assert!(Image::new_opaque(1, 1, vec![255; 4]).is_opaque());
    /// ```
    pub fn is_opaque(&self) -> bool {
        self.opaque
    }
}

impl PartialEq for Image {
    /// Compares size and pixels; the opaque promise does not affect equality.
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.data == other.data
    }
}

impl Eq for Image {}

/// Identity of an image source used by renderer and layout caches.
///
/// In-memory sources derive their identity once from their content hash or
/// allocation pointer, so repeated frames do not re-hash pixel data.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::{Image, ImageSource};
///
/// let source = ImageSource::Rgba(std::sync::Arc::new(Image::new(1, 1, vec![0; 4])));
/// assert_eq!(source.id(), source.id());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageId {
    kind: u8,
    hash: u64,
    len: u64,
}

/// Encoded image bytes with a content identity computed once.
///
/// The bytes may be PNG, JPEG, WebP, or SVG; the renderer detects the format
/// from the content rather than a file extension.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::EncodedImage;
///
/// let image = EncodedImage::new(vec![1_u8, 2, 3]);
/// assert_eq!(image.bytes(), &[1, 2, 3]);
/// assert_eq!(image.len(), 3);
/// ```
#[derive(Clone, Debug)]
pub struct EncodedImage {
    data: Arc<[u8]>,
    hash: u64,
}

impl EncodedImage {
    /// Creates encoded image bytes and hashes them once for identity.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::scene::EncodedImage;
    ///
    /// let image = EncodedImage::new(vec![0_u8; 8]);
    /// assert!(!image.is_empty());
    /// ```
    pub fn new(data: impl Into<Arc<[u8]>>) -> Self {
        let data: Arc<[u8]> = data.into();
        let hash = hash_bytes(&data);
        Self { data, hash }
    }

    /// Returns the encoded bytes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::scene::EncodedImage;
    ///
    /// let image = EncodedImage::new(vec![7_u8]);
    /// assert_eq!(image.bytes(), &[7]);
    /// ```
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    /// Returns the encoded byte length.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::scene::EncodedImage;
    ///
    /// let image = EncodedImage::new(vec![1_u8, 2, 3]);
    /// assert_eq!(image.len(), 3);
    /// ```
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Returns whether the encoded data is empty.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::scene::EncodedImage;
    ///
    /// assert!(EncodedImage::new(Vec::<u8>::new()).is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Returns the cache identity computed from the content hash and length.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::scene::EncodedImage;
    ///
    /// let image = EncodedImage::new(vec![1_u8, 2, 3]);
    /// assert_eq!(image.id(), EncodedImage::new(vec![1_u8, 2, 3]).id());
    /// ```
    pub fn id(&self) -> ImageId {
        ImageId {
            kind: 1,
            hash: self.hash,
            len: self.data.len() as u64,
        }
    }

    fn identity(&self) -> ImageId {
        self.id()
    }
}

impl PartialEq for EncodedImage {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
            || (self.hash == other.hash
                && self.data.len() == other.data.len()
                && self.data == other.data)
    }
}

impl Eq for EncodedImage {}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Source of an image in the view API.
///
/// A source is either a text path or inline SVG markup, pre-decoded RGBA
/// pixels, or encoded image bytes. Existing string callers keep working through
/// the `From` implementations.
///
/// # Example
///
/// ```rust
/// use std::sync::Arc;
/// use rui_core::scene::{Image, ImageSrc};
///
/// let path = ImageSrc::from("logo.svg");
/// let rgba = ImageSrc::from(Image::new(1, 1, vec![255; 4]));
/// let shared = ImageSrc::from(Arc::new(Image::new(1, 1, vec![255; 4])));
/// let bytes = ImageSrc::from(Arc::<[u8]>::from(vec![0_u8, 1, 2]));
/// assert!(!path.is_empty());
/// assert!(!rgba.is_empty());
/// assert!(!shared.is_empty());
/// assert!(!bytes.is_empty());
/// ```
#[derive(Clone, Debug)]
pub struct ImageSrc {
    kind: ImageSrcKind,
}

#[derive(Clone, Debug)]
enum ImageSrcKind {
    Text(Arc<str>),
    Rgba(Arc<Image>),
    Encoded(EncodedImage),
}

impl ImageSrc {
    /// Returns whether the source is empty text or empty bytes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::scene::ImageSrc;
    ///
    /// assert!(ImageSrc::from("").is_empty());
    /// assert!(!ImageSrc::from("logo.png").is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        match &self.kind {
            ImageSrcKind::Text(text) => text.is_empty(),
            ImageSrcKind::Rgba(_) => false,
            ImageSrcKind::Encoded(bytes) => bytes.is_empty(),
        }
    }
}

impl PartialEq for ImageSrc {
    fn eq(&self, other: &Self) -> bool {
        match (&self.kind, &other.kind) {
            (ImageSrcKind::Text(a), ImageSrcKind::Text(b)) => a == b,
            (ImageSrcKind::Rgba(a), ImageSrcKind::Rgba(b)) => Arc::ptr_eq(a, b),
            (ImageSrcKind::Encoded(a), ImageSrcKind::Encoded(b)) => a == b,
            _ => false,
        }
    }
}

impl Default for ImageSrc {
    /// Returns an empty path source.
    fn default() -> Self {
        Self::from("")
    }
}

impl From<&str> for ImageSrc {
    fn from(value: &str) -> Self {
        Self {
            kind: ImageSrcKind::Text(Arc::from(value)),
        }
    }
}

impl From<String> for ImageSrc {
    fn from(value: String) -> Self {
        Self {
            kind: ImageSrcKind::Text(Arc::from(value)),
        }
    }
}

impl From<Arc<str>> for ImageSrc {
    fn from(value: Arc<str>) -> Self {
        Self {
            kind: ImageSrcKind::Text(value),
        }
    }
}

impl From<Image> for ImageSrc {
    fn from(value: Image) -> Self {
        Self {
            kind: ImageSrcKind::Rgba(Arc::new(value)),
        }
    }
}

impl From<Arc<Image>> for ImageSrc {
    fn from(value: Arc<Image>) -> Self {
        Self {
            kind: ImageSrcKind::Rgba(value),
        }
    }
}

impl From<Arc<[u8]>> for ImageSrc {
    fn from(value: Arc<[u8]>) -> Self {
        Self {
            kind: ImageSrcKind::Encoded(EncodedImage::new(value)),
        }
    }
}

impl From<EncodedImage> for ImageSrc {
    fn from(value: EncodedImage) -> Self {
        Self {
            kind: ImageSrcKind::Encoded(value),
        }
    }
}

impl From<ImageSrc> for ImageSource {
    fn from(src: ImageSrc) -> Self {
        match src.kind {
            ImageSrcKind::Text(text) if text.trim_start().starts_with("<svg") => Self::Svg(text),
            ImageSrcKind::Text(text) => Self::File(text),
            ImageSrcKind::Rgba(image) => Self::Rgba(image),
            ImageSrcKind::Encoded(encoded) => Self::Encoded(encoded),
        }
    }
}

impl From<&ImageSrc> for ImageSource {
    fn from(src: &ImageSrc) -> Self {
        Self::from(src.clone())
    }
}

/// Current load state of an image source for UI fallbacks.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::ImageLoadState;
///
/// assert_ne!(ImageLoadState::Loading, ImageLoadState::Loaded);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageLoadState {
    /// The image is still being read or decoded.
    #[default]
    Loading,
    /// The image is ready to draw.
    Loaded,
    /// The image could not be read, decoded, or rasterized.
    Failed,
}

thread_local! {
    static IMAGE_STATES: RefCell<
        HashMap<
            ImageId,
            (
                crate::reactive::Owner,
                crate::reactive::Signal<ImageLoadState>,
            ),
        >,
    > = RefCell::new(HashMap::new());
}

/// Removes load-state entries with no reactive readers.
pub(crate) fn prune_image_load_states() {
    IMAGE_STATES.with(|states| {
        let mut states = states.borrow_mut();
        states.retain(|_, (_, signal)| crate::reactive::signal_subscriber_count(signal.id) > 0);
    });
}

/// Reads the current load state of an image source and tracks the read.
///
/// Inline SVG and pre-decoded RGBA sources start as [`ImageLoadState::Loaded`];
/// file and encoded sources start as [`ImageLoadState::Loading`]. The renderer
/// updates the state when a load completes or fails. Inside a reactive effect,
/// memo, or view binding the read subscribes to future state changes; an
/// untracked read keeps nothing alive. The state is known from the first frame
/// that draws the image; entries without readers are pruned at the end of
/// [`crate::tree::UiTree::frame`].
///
/// # Example
///
/// ```rust
/// use rui_core::scene::{ImageSource, ImageLoadState, image_load_state, set_image_load_state};
///
/// let source = ImageSource::File(std::sync::Arc::from("portrait.png"));
/// assert_eq!(image_load_state(&source), ImageLoadState::Loading);
/// assert!(set_image_load_state(&source, ImageLoadState::Loaded));
/// assert_eq!(image_load_state(&source), ImageLoadState::Loaded);
/// ```
pub fn image_load_state(source: &ImageSource) -> ImageLoadState {
    let id = source.id();
    let existing = IMAGE_STATES.with(|states| states.borrow().get(&id).map(|(_, signal)| *signal));
    let signal = existing.unwrap_or_else(|| {
        let initial = match source {
            ImageSource::Rgba(_) | ImageSource::Svg(_) => ImageLoadState::Loaded,
            ImageSource::File(_) | ImageSource::Encoded(_) => ImageLoadState::Loading,
        };
        let owner = crate::reactive::Owner::new();
        let signal = owner.with(|| crate::reactive::signal(initial));
        IMAGE_STATES.with(|states| {
            states.borrow_mut().insert(id, (owner, signal));
        });
        signal
    });
    signal.get()
}

/// Updates the load state signal for an image source.
///
/// Returns whether the state changed. Call on the UI thread; the renderer calls
/// this when a background decode completes or fails. Returns `false` without
/// hashing the source while no load-state entry exists.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::{ImageLoadState, ImageSource, image_load_state, set_image_load_state};
///
/// let source = ImageSource::File(std::sync::Arc::from("photo.jpg"));
/// assert_eq!(image_load_state(&source), ImageLoadState::Loading);
/// assert!(set_image_load_state(&source, ImageLoadState::Loaded));
/// assert_eq!(image_load_state(&source), ImageLoadState::Loaded);
/// ```
pub fn set_image_load_state(source: &ImageSource, state: ImageLoadState) -> bool {
    if IMAGE_STATES.with(|states| states.borrow().is_empty()) {
        return false;
    }
    let id = source.id();
    let signal = IMAGE_STATES.with(|states| states.borrow().get(&id).map(|(_, signal)| *signal));
    let Some(signal) = signal else {
        return false;
    };
    if signal.get_untracked() == state {
        return false;
    }
    signal.set(state);
    true
}

/// Source of an image draw command.
///
/// # Example
///
/// ```rust
/// use std::sync::Arc;
/// use rui_core::scene::{Image, ImageSource};
///
/// let source = ImageSource::Rgba(Arc::new(Image::new(1, 1, vec![255; 4])));
/// assert!(matches!(source, ImageSource::Rgba(_)));
/// ```
#[derive(Clone, Debug)]
pub enum ImageSource {
    /// Pre-decoded RGBA8 pixels.
    Rgba(Arc<Image>),
    /// SVG document source, rasterized by the renderer and cached.
    Svg(Arc<str>),
    /// File path to an image, loaded and cached by the renderer.
    ///
    /// The format is detected from the file content (PNG, JPEG, WebP, or SVG).
    /// Decoding runs on a bounded worker pool; while loading nothing is painted
    /// and the alt text remains available to accessibility. Failed loads are
    /// retried after a backoff or when the file changes.
    File(Arc<str>),
    /// Encoded image bytes (PNG, JPEG, WebP, or SVG).
    ///
    /// Decoding runs on the renderer's worker pool and the content identity is
    /// computed once, so repeated frames reuse the cached image.
    Encoded(EncodedImage),
}

impl ImageSource {
    /// Returns the cache identity of this source.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::scene::{EncodedImage, ImageSource};
    ///
    /// let source = ImageSource::Encoded(EncodedImage::new(vec![0_u8; 4]));
    /// assert_eq!(source.id(), source.id());
    /// ```
    pub fn id(&self) -> ImageId {
        match self {
            Self::Rgba(image) => ImageId {
                kind: 0,
                hash: Arc::as_ptr(image) as usize as u64,
                len: image.data.len() as u64,
            },
            Self::Encoded(image) => image.identity(),
            Self::Svg(text) => ImageId {
                kind: 2,
                hash: hash_bytes(text.as_bytes()),
                len: text.len() as u64,
            },
            Self::File(path) => ImageId {
                kind: 3,
                hash: hash_bytes(path.as_bytes()),
                len: path.len() as u64,
            },
        }
    }
}

impl PartialEq for ImageSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Rgba(a), Self::Rgba(b)) => a == b,
            (Self::Svg(a), Self::Svg(b)) => a == b,
            (Self::File(a), Self::File(b)) => a == b,
            (Self::Encoded(a), Self::Encoded(b)) => a == b,
            _ => false,
        }
    }
}

/// How an image fills its box, re-exported from `rui-style`.
pub use rui_style::ObjectFit;
/// Image draw command.
///
/// # Example
///
/// ```rust
/// use std::sync::Arc;
/// use rui_core::geom::{Corners, Rect};
/// use rui_core::scene::{Image, ImagePrimitive, ImageSource, ObjectFit};
///
/// let image = ImagePrimitive {
///     rect: Rect::new(0.0, 0.0, 32.0, 32.0),
///     radii: Corners::all(4.0),
///     source: ImageSource::Rgba(Arc::new(Image::new(1, 1, vec![255; 4]))),
///     fit: ObjectFit::Contain,
///     tint: None,
/// };
/// assert_eq!(image.rect.size.width, 32.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ImagePrimitive {
    /// Destination rectangle.
    pub rect: Rect,
    /// Corner radii used as a mask.
    pub radii: Corners,
    /// Image source.
    pub source: ImageSource,
    /// Fit mode.
    pub fit: ObjectFit,
    /// Tint color for SVG sources with `currentColor`. `None` leaves the SVG
    /// colors unchanged. The alpha channel is included in the tint.
    pub tint: Option<Rgba>,
}

/// A single color stop in a gradient.
///
/// ```rust
/// use rui_core::scene::GradientStop;
/// use rui_style::Rgba;
///
/// let stop = GradientStop { offset: 0.5, color: Rgba::BLACK };
/// assert_eq!(stop.offset, 0.5);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    /// Position along the gradient in `0.0..=1.0`.
    pub offset: f32,
    /// Stop color.
    pub color: Rgba,
}

/// Linear gradient paint.
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_core::scene::{Gradient, GradientStop};
/// use rui_style::Rgba;
///
/// let gradient = Gradient {
///     start: Point::new(0.0, 0.0),
///     end: Point::new(100.0, 0.0),
///     stops: vec![GradientStop { offset: 0.0, color: Rgba::BLACK }],
/// };
/// assert_eq!(gradient.stops.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// Start point in local coordinates.
    pub start: Point,
    /// End point in local coordinates.
    pub end: Point,
    /// Ordered color stops.
    pub stops: Vec<GradientStop>,
}

/// Paint source for quads and paths.
///
/// ```rust
/// use rui_core::scene::Brush;
/// use rui_style::Rgba;
///
/// let brush = Brush::Solid(Rgba::WHITE);
/// assert!(matches!(brush, Brush::Solid(_)));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum Brush {
    /// Single solid color.
    Solid(Rgba),
    /// Linear gradient.
    LinearGradient(Gradient),
}

/// Border painted inside a quad.
///
/// ```rust
/// use rui_core::geom::Insets;
/// use rui_core::scene::Border;
/// use rui_style::Rgba;
///
/// let border = Border { widths: Insets::all(1.0), color: Rgba::BLACK };
/// assert_eq!(border.widths.top, 1.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    /// Border width on each edge.
    pub widths: Insets,
    /// Border color.
    pub color: Rgba,
}

/// Rounded rectangle draw command.
///
/// ```rust
/// use rui_core::geom::{Corners, Rect};
/// use rui_core::scene::{Brush, Quad};
/// use rui_style::Rgba;
///
/// let quad = Quad {
///     rect: Rect::new(0.0, 0.0, 100.0, 40.0),
///     radii: Corners::all(8.0),
///     fill: Brush::Solid(Rgba::WHITE),
///     border: None,
/// };
/// assert_eq!(quad.radii.top_left, 8.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    /// Rectangle to paint.
    pub rect: Rect,
    /// Per-corner radii.
    pub radii: Corners,
    /// Fill paint.
    pub fill: Brush,
    /// Optional border.
    pub border: Option<Border>,
}

/// Box shadow draw command, rendered analytically by the renderer.
///
/// ```rust
/// use rui_core::geom::{Corners, Point, Rect};
/// use rui_core::scene::Shadow;
/// use rui_style::Rgba;
///
/// let shadow = Shadow {
///     rect: Rect::new(0.0, 0.0, 10.0, 10.0),
///     radii: Corners::ZERO,
///     offset: Point::new(0.0, 2.0),
///     blur: 8.0,
///     spread: 0.0,
///     color: Rgba::new(0.0, 0.0, 0.0, 0.25),
///     inset: false,
/// };
/// assert_eq!(shadow.blur, 8.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Rectangle casting the shadow.
    pub rect: Rect,
    /// Corner radii of the casting rectangle.
    pub radii: Corners,
    /// Offset from the rectangle.
    pub offset: Point,
    /// Blur radius.
    pub blur: f32,
    /// Spread distance.
    pub spread: f32,
    /// Shadow color.
    pub color: Rgba,
    /// Whether the shadow is inset.
    pub inset: bool,
}

/// One positioned glyph inside a glyph run.
///
/// ```rust
/// use rui_core::scene::PositionedGlyph;
///
/// let glyph = PositionedGlyph { glyph_id: 36, x: 1.25, y: 16.0, advance: 8.0, cluster: 0 };
/// assert_eq!(glyph.glyph_id, 36);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    /// Font-specific glyph identifier.
    pub glyph_id: u32,
    /// Pen x position in logical pixels, including subpixel position.
    pub x: f32,
    /// Baseline y position in logical pixels.
    pub y: f32,
    /// Advance width in logical pixels.
    pub advance: f32,
    /// Byte offset in the laid-out text for hit testing and selection.
    ///
    /// In whitespace-preserving modes this matches the input text; see
    /// [`crate::traits::TextLayout`] for the index domain after whitespace
    /// processing.
    pub cluster: usize,
}

/// The positioned glyphs of a [`GlyphRun`].
///
/// Clones share one list, and moving the glyphs only changes an offset, so a
/// text that stays on screen is not copied every frame. Reading always yields
/// glyphs at their final positions.
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_core::scene::{Glyphs, PositionedGlyph};
///
/// let glyph = PositionedGlyph { glyph_id: 36, x: 1.0, y: 16.0, advance: 8.0, cluster: 0 };
/// let shaped = Glyphs::from(vec![glyph]);
/// let mut placed = shaped.clone();
/// placed.translate(Point::new(10.0, 0.0));
/// assert_eq!(placed.first().map(|glyph| glyph.x), Some(11.0));
/// assert_eq!(shaped.first().map(|glyph| glyph.x), Some(1.0));
/// ```
#[derive(Clone, Default)]
pub struct Glyphs {
    list: Arc<[PositionedGlyph]>,
    offset: Point,
}

impl Glyphs {
    /// Number of glyphs.
    ///
    /// ```rust
    /// assert_eq!(rui_core::scene::Glyphs::default().len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Whether there are no glyphs.
    ///
    /// ```rust
    /// assert!(rui_core::scene::Glyphs::default().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The glyph at `index`.
    ///
    /// ```rust
    /// assert_eq!(rui_core::scene::Glyphs::default().get(0), None);
    /// ```
    pub fn get(&self, index: usize) -> Option<PositionedGlyph> {
        self.list
            .get(index)
            .map(|glyph| placed_glyph(glyph, self.offset))
    }

    /// The first glyph.
    ///
    /// ```rust
    /// assert_eq!(rui_core::scene::Glyphs::default().first(), None);
    /// ```
    pub fn first(&self) -> Option<PositionedGlyph> {
        self.get(0)
    }

    /// The last glyph.
    ///
    /// ```rust
    /// assert_eq!(rui_core::scene::Glyphs::default().last(), None);
    /// ```
    pub fn last(&self) -> Option<PositionedGlyph> {
        self.get(self.len().checked_sub(1)?)
    }

    /// Iterates over the glyphs at their final positions.
    ///
    /// ```rust
    /// assert_eq!(rui_core::scene::Glyphs::default().iter().count(), 0);
    /// ```
    pub fn iter(&self) -> GlyphIter<'_> {
        GlyphIter {
            list: self.list.iter(),
            offset: self.offset,
        }
    }

    /// Moves all glyphs without copying them.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::scene::{Glyphs, PositionedGlyph};
    ///
    /// let glyph = PositionedGlyph { glyph_id: 1, x: 0.0, y: 0.0, advance: 8.0, cluster: 0 };
    /// let mut glyphs = Glyphs::from(vec![glyph]);
    /// glyphs.translate(Point::new(2.0, 3.0));
    /// assert_eq!(glyphs.get(0).map(|glyph| (glyph.x, glyph.y)), Some((2.0, 3.0)));
    /// ```
    pub fn translate(&mut self, offset: Point) {
        self.offset = self.offset + offset;
    }

    /// Whether both share one list at the same place. This never reads the
    /// glyphs; `false` does not mean that they differ.
    ///
    /// ```rust
    /// use rui_core::scene::Glyphs;
    ///
    /// let glyphs = Glyphs::from(Vec::new());
    /// assert!(glyphs.is_same_list(&glyphs.clone()));
    /// ```
    pub fn is_same_list(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.list, &other.list) && self.offset == other.offset
    }
}

fn placed_glyph(glyph: &PositionedGlyph, offset: Point) -> PositionedGlyph {
    PositionedGlyph {
        x: glyph.x + offset.x,
        y: glyph.y + offset.y,
        ..*glyph
    }
}

impl std::fmt::Debug for Glyphs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self).finish()
    }
}

impl PartialEq for Glyphs {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other)
    }
}

impl From<Vec<PositionedGlyph>> for Glyphs {
    fn from(glyphs: Vec<PositionedGlyph>) -> Self {
        Self {
            list: glyphs.into(),
            offset: Point::ZERO,
        }
    }
}

impl FromIterator<PositionedGlyph> for Glyphs {
    fn from_iter<I: IntoIterator<Item = PositionedGlyph>>(glyphs: I) -> Self {
        Self::from(glyphs.into_iter().collect::<Vec<_>>())
    }
}

impl<'a> IntoIterator for &'a Glyphs {
    type Item = PositionedGlyph;
    type IntoIter = GlyphIter<'a>;

    fn into_iter(self) -> GlyphIter<'a> {
        self.iter()
    }
}

impl IntoIterator for Glyphs {
    type Item = PositionedGlyph;
    type IntoIter = std::vec::IntoIter<PositionedGlyph>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter().collect::<Vec<_>>().into_iter()
    }
}

/// Iterator over [`Glyphs`], created by [`Glyphs::iter`].
///
/// ```rust
/// use rui_core::scene::{GlyphIter, Glyphs};
///
/// let glyphs = Glyphs::default();
/// let mut iter: GlyphIter<'_> = glyphs.iter();
/// assert_eq!(iter.next(), None);
/// ```
#[derive(Clone, Debug)]
pub struct GlyphIter<'a> {
    list: std::slice::Iter<'a, PositionedGlyph>,
    offset: Point,
}

impl Iterator for GlyphIter<'_> {
    type Item = PositionedGlyph;

    fn next(&mut self) -> Option<PositionedGlyph> {
        self.list
            .next()
            .map(|glyph| placed_glyph(glyph, self.offset))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.list.size_hint()
    }
}

impl DoubleEndedIterator for GlyphIter<'_> {
    fn next_back(&mut self) -> Option<PositionedGlyph> {
        self.list
            .next_back()
            .map(|glyph| placed_glyph(glyph, self.offset))
    }
}

impl ExactSizeIterator for GlyphIter<'_> {}

/// Shaped glyphs sharing one font, size, and paint color.
///
/// ```rust
/// use rui_core::scene::{GlyphRun, Glyphs};
/// use rui_core::traits::FontId;
/// use rui_style::Rgba;
///
/// let run = GlyphRun {
///     font: FontId(0),
///     font_size: 16.0,
///     color: Rgba::BLACK,
///     glyphs: Glyphs::default(),
/// };
/// assert_eq!(run.font_size, 16.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    /// Font handle returned by the [`crate::traits::TextSystem`].
    pub font: FontId,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Paint color.
    pub color: Rgba,
    /// Positioned glyphs.
    pub glyphs: Glyphs,
}

/// Opaque identifier for an external GPU surface.
///
/// ```rust
/// use rui_core::scene::SurfaceId;
///
/// let id = SurfaceId(4);
/// assert_eq!(id.0, 4);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SurfaceId(pub u64);

/// External texture draw command used by `Viewport`, video, and engine surfaces.
///
/// ```rust
/// use rui_core::geom::{Corners, Rect};
/// use rui_core::scene::{Surface, SurfaceId};
///
/// let surface = Surface {
///     id: SurfaceId(1),
///     rect: Rect::new(0.0, 0.0, 640.0, 360.0),
///     radii: Corners::ZERO,
///     opacity: 1.0,
/// };
/// assert_eq!(surface.id, SurfaceId(1));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Identifier of the registered texture.
    pub id: SurfaceId,
    /// Destination rectangle.
    pub rect: Rect,
    /// Corner radii.
    pub radii: Corners,
    /// Opacity multiplier.
    pub opacity: f32,
}

/// Blur draw command applied to a rectangular region or backdrop.
///
/// ```rust
/// use rui_core::geom::{Corners, Rect};
/// use rui_core::scene::Blur;
///
/// let blur = Blur {
///     rect: Rect::new(0.0, 0.0, 100.0, 100.0),
///     radii: Corners::all(8.0),
///     radius: 12.0,
///     backdrop: true,
/// };
/// assert!(blur.backdrop);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blur {
    /// Region to blur.
    pub rect: Rect,
    /// Region corner radii.
    pub radii: Corners,
    /// Blur radius in logical pixels.
    pub radius: f32,
    /// Whether to blur content behind the region instead of the region itself.
    pub backdrop: bool,
}

/// A command in a vector path.
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_core::scene::PathCommand;
///
/// let commands = [PathCommand::MoveTo(Point::ZERO), PathCommand::Close];
/// assert_eq!(commands.len(), 2);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCommand {
    /// Starts a new subpath at the point.
    MoveTo(Point),
    /// Straight segment to the point.
    LineTo(Point),
    /// Quadratic Bezier with control point and end point.
    QuadTo(Point, Point),
    /// Cubic Bezier with two control points and end point.
    CubicTo(Point, Point, Point),
    /// Closes the current subpath.
    Close,
}

/// Cap style for stroked paths.
///
/// ```rust
/// use rui_core::scene::LineCap;
///
/// assert_eq!(LineCap::default(), LineCap::Butt);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineCap {
    /// Flat end at the endpoint.
    #[default]
    Butt,
    /// Semicircular end.
    Round,
    /// Square end extending past the endpoint.
    Square,
}

/// Join style for stroked paths.
///
/// ```rust
/// use rui_core::scene::LineJoin;
///
/// assert_eq!(LineJoin::default(), LineJoin::Miter);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineJoin {
    /// Sharp miter join.
    #[default]
    Miter,
    /// Rounded join.
    Round,
    /// Beveled join.
    Bevel,
}

/// Stroke paint for paths.
///
/// ```rust
/// use rui_core::scene::{LineCap, LineJoin, Stroke};
/// use rui_style::Rgba;
///
/// let stroke = Stroke { width: 2.0, color: Rgba::BLACK, line_cap: LineCap::Round, line_join: LineJoin::Round };
/// assert_eq!(stroke.width, 2.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// Stroke width in logical pixels.
    pub width: f32,
    /// Stroke color.
    pub color: Rgba,
    /// Line cap style.
    pub line_cap: LineCap,
    /// Line join style.
    pub line_join: LineJoin,
}

/// Vector path draw command.
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_core::scene::{Brush, PathCommand, PathPrimitive};
/// use rui_style::Rgba;
///
/// let path = PathPrimitive {
///     commands: vec![PathCommand::MoveTo(Point::ZERO), PathCommand::LineTo(Point::new(10.0, 0.0))],
///     fill: None,
///     stroke: Some(rui_core::scene::Stroke {
///         width: 1.0,
///         color: Rgba::BLACK,
///         line_cap: rui_core::scene::LineCap::Butt,
///         line_join: rui_core::scene::LineJoin::Miter,
///     }),
/// };
/// assert_eq!(path.commands.len(), 2);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct PathPrimitive {
    /// Path commands.
    pub commands: Vec<PathCommand>,
    /// Optional fill paint.
    pub fill: Option<Brush>,
    /// Optional stroke.
    pub stroke: Option<Stroke>,
}

/// One drawable entry in a layer.
///
/// ```rust
/// use rui_core::geom::{Corners, Rect};
/// use rui_core::scene::{Brush, Quad, SceneItem};
/// use rui_style::Rgba;
///
/// let item = SceneItem::Quad(Quad {
///     rect: Rect::new(0.0, 0.0, 10.0, 10.0),
///     radii: Corners::ZERO,
///     fill: Brush::Solid(Rgba::WHITE),
///     border: None,
/// });
/// assert!(matches!(item, SceneItem::Quad(_)));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum SceneItem {
    /// Filled and bordered rounded rectangle.
    Quad(Quad),
    /// Box shadow.
    Shadow(Shadow),
    /// Text glyph run.
    GlyphRun(GlyphRun),
    /// Raster or SVG image.
    Image(ImagePrimitive),
    /// Vector path.
    Path(PathPrimitive),
    /// Blur pass.
    Blur(Blur),
    /// External surface.
    Surface(Surface),
    /// Nested layer rendered as one group at this position in painter order.
    ///
    /// Items of the nested layer live in its local space. Its `transform` maps
    /// local coordinates into the parent layer's space, its `clips` stay in the
    /// parent layer's space and apply after the transform, and its `opacity`
    /// applies to the whole nested group including further child layers.
    ///
    /// # Example
    ///
    /// ```
    /// use rui_core::geom::{Affine, Rect};
    /// use rui_core::scene::{Clip, Layer, LayerId, SceneItem};
    ///
    /// let mut clipped = Layer::new(LayerId(2));
    /// clipped.clips.push(Clip::rect(Rect::new(0.0, 0.0, 50.0, 50.0)));
    /// let mut transformed = Layer::new(LayerId(1));
    /// transformed.transform = Affine::translate(10.0, 0.0);
    /// transformed.items.push(SceneItem::Layer(clipped));
    /// assert_eq!(transformed.items.len(), 1);
    /// ```
    Layer(Layer),
}

/// Clipping shape applied to a layer.
///
/// ```rust
/// use rui_core::geom::{Corners, Rect};
/// use rui_core::scene::Clip;
///
/// let clip = Clip::rect(Rect::new(0.0, 0.0, 100.0, 100.0));
/// assert_eq!(clip.radii, Corners::ZERO);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    /// Clip rectangle.
    pub rect: Rect,
    /// Corner radii; zero means rectangular clipping.
    pub radii: Corners,
}

impl Clip {
    /// Creates a rectangular clip without rounded corners.
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_core::scene::Clip;
    ///
    /// let clip = Clip::rect(Rect::new(0.0, 0.0, 10.0, 10.0));
    /// assert_eq!(clip.rect.size.width, 10.0);
    /// ```
    pub const fn rect(rect: Rect) -> Self {
        Self {
            rect,
            radii: Corners::ZERO,
        }
    }
}

/// Identifier for a scene layer.
///
/// ```rust
/// use rui_core::scene::LayerId;
///
/// assert_eq!(LayerId(0), LayerId::ROOT);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct LayerId(pub u64);

impl LayerId {
    /// Identifier of the root layer.
    pub const ROOT: Self = Self(0);
}

/// The draw items of a [`Layer`].
///
/// Clones share one list until one of them is changed, so a layer that stays
/// on screen is not copied for every frame. It reads like a
/// `Vec<SceneItem>`; the first change to a shared list copies it.
///
/// ```rust
/// use rui_core::scene::{Layer, LayerId, LayerItems, SceneItem};
///
/// let mut items = LayerItems::from(vec![SceneItem::Layer(Layer::new(LayerId(1)))]);
/// let kept = items.clone();
/// assert!(items.is_same_list(&kept));
/// items.push(SceneItem::Layer(Layer::new(LayerId(2))));
/// assert_eq!((items.len(), kept.len()), (2, 1));
/// ```
#[derive(Clone, Default)]
pub struct LayerItems(Arc<Vec<SceneItem>>);

impl LayerItems {
    /// Whether both share one list. This never reads the items; `false` does
    /// not mean that they differ.
    ///
    /// ```rust
    /// use rui_core::scene::LayerItems;
    ///
    /// let items = LayerItems::default();
    /// assert!(items.is_same_list(&items.clone()));
    /// assert!(!items.is_same_list(&LayerItems::default()));
    /// ```
    pub fn is_same_list(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for LayerItems {
    type Target = Vec<SceneItem>;

    fn deref(&self) -> &Vec<SceneItem> {
        &self.0
    }
}

impl std::ops::DerefMut for LayerItems {
    fn deref_mut(&mut self) -> &mut Vec<SceneItem> {
        Arc::make_mut(&mut self.0)
    }
}

impl std::fmt::Debug for LayerItems {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl PartialEq for LayerItems {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl From<Vec<SceneItem>> for LayerItems {
    fn from(items: Vec<SceneItem>) -> Self {
        Self(Arc::new(items))
    }
}

impl FromIterator<SceneItem> for LayerItems {
    fn from_iter<I: IntoIterator<Item = SceneItem>>(items: I) -> Self {
        Self::from(items.into_iter().collect::<Vec<_>>())
    }
}

impl IntoIterator for LayerItems {
    type Item = SceneItem;
    type IntoIter = std::vec::IntoIter<SceneItem>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.0).into_iter()
    }
}

impl<'a> IntoIterator for &'a LayerItems {
    type Item = &'a SceneItem;
    type IntoIter = std::slice::Iter<'a, SceneItem>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut LayerItems {
    type Item = &'a mut SceneItem;
    type IntoIter = std::slice::IterMut<'a, SceneItem>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::make_mut(&mut self.0).iter_mut()
    }
}

/// A layer groups draw items sharing clip, opacity, and transform state.
///
/// Items live in the layer's local coordinate space. `transform` maps local
/// coordinates into the parent layer's space (the window for root layers).
/// `clips` are defined in the parent layer's space and apply after the
/// transform, so they are not moved by the layer's own transform. `opacity`
/// multiplies the complete group including nested [`SceneItem::Layer`] children.
/// An element with its own transform and `overflow-hidden` is therefore a layer
/// with a transform that contains a layer with the clip.
///
/// ```rust
/// use rui_core::geom::Affine;
/// use rui_core::scene::{Layer, LayerId, SceneItem};
///
/// let mut clipped = Layer::new(LayerId(1));
/// clipped.clips.push(rui_core::scene::Clip::rect(rui_core::geom::Rect::new(
///     0.0, 0.0, 100.0, 100.0,
/// )));
/// let mut transformed = Layer::new(LayerId::ROOT);
/// transformed.transform = Affine::translate(10.0, 0.0);
/// transformed.items.push(SceneItem::Layer(clipped));
/// assert_eq!(transformed.opacity, 1.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Layer identifier.
    pub id: LayerId,
    /// Clip shapes in the parent layer's space, intersected in order after the
    /// layer transform.
    pub clips: Vec<Clip>,
    /// Group opacity multiplier applied to the whole layer including children.
    pub opacity: f32,
    /// Transform mapping local coordinates into the parent layer's space.
    pub transform: Affine,
    /// Draw items in painter order.
    pub items: LayerItems,
}

impl Layer {
    /// Creates an empty layer with no clips, opacity 1, and identity transform.
    ///
    /// ```rust
    /// use rui_core::scene::{Layer, LayerId};
    ///
    /// let layer = Layer::new(LayerId::ROOT);
    /// assert!(layer.items.is_empty());
    /// ```
    pub fn new(id: LayerId) -> Self {
        Self {
            id,
            clips: Vec::new(),
            opacity: 1.0,
            transform: Affine::IDENTITY,
            items: LayerItems::default(),
        }
    }
}

/// A layered display list in painter order.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::{Layer, LayerId, Scene};
///
/// let mut scene = Scene::new();
/// scene.push_layer(Layer::new(LayerId::ROOT));
/// assert_eq!(scene.layers().len(), 1);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// Shared so that handing the frame's scene to the platform while the
    /// pipeline keeps it for idle frames does not copy every draw item.
    layers: Arc<Vec<Layer>>,
}

impl Scene {
    /// Creates an empty scene.
    ///
    /// ```rust
    /// use rui_core::scene::Scene;
    ///
    /// assert!(Scene::new().is_empty());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a layer to the scene.
    ///
    /// ```rust
    /// use rui_core::scene::{Layer, LayerId, Scene};
    ///
    /// let mut scene = Scene::new();
    /// scene.push_layer(Layer::new(LayerId::ROOT));
    /// assert_eq!(scene.layers().len(), 1);
    /// ```
    pub fn push_layer(&mut self, layer: Layer) {
        self.layers_mut().push(layer);
    }

    /// Returns the layers in paint order.
    ///
    /// ```rust
    /// use rui_core::scene::Scene;
    ///
    /// assert!(Scene::new().layers().is_empty());
    /// ```
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Returns mutable access to the layers.
    ///
    /// ```rust
    /// use rui_core::scene::Scene;
    ///
    /// let mut scene = Scene::new();
    /// scene.layers_mut().clear();
    /// assert!(scene.is_empty());
    /// ```
    pub fn layers_mut(&mut self) -> &mut Vec<Layer> {
        Arc::make_mut(&mut self.layers)
    }

    /// Returns `true` when the scene has no layers.
    ///
    /// ```rust
    /// use rui_core::scene::Scene;
    ///
    /// assert!(Scene::default().is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Size;
    use std::rc::Rc;

    fn two_glyphs() -> Glyphs {
        [(1, 0.0), (2, 8.0)]
            .into_iter()
            .map(|(glyph_id, x)| PositionedGlyph {
                glyph_id,
                x,
                y: 10.0,
                advance: 8.0,
                cluster: 0,
            })
            .collect()
    }

    #[test]
    fn moved_glyphs_share_the_list_and_read_at_their_place() {
        let shaped = two_glyphs();
        let mut moved = shaped.clone();
        moved.translate(Point::new(3.0, 4.0));
        moved.translate(Point::new(1.0, 0.0));
        assert!(Arc::ptr_eq(&shaped.list, &moved.list));
        assert!(!shaped.is_same_list(&moved));
        assert_eq!(shaped.first().unwrap().x, 0.0);

        let places = |glyphs: Vec<PositionedGlyph>| -> Vec<_> {
            glyphs.iter().map(|glyph| (glyph.x, glyph.y)).collect()
        };
        let expected = vec![(4.0, 14.0), (12.0, 14.0)];
        assert_eq!(places(moved.iter().collect()), expected);
        assert_eq!(places(moved.clone().into_iter().collect()), expected);
        assert_eq!(moved.last(), moved.iter().next_back());
        assert_eq!(moved.iter().len(), 2);
        assert_eq!(moved.get(2), None);
    }

    #[test]
    fn glyphs_compare_by_place_and_not_by_storage() {
        let shaped = two_glyphs();
        let mut moved = shaped.clone();
        moved.translate(Point::new(4.0, 0.0));
        assert_ne!(shaped, moved);
        let baked: Glyphs = moved.iter().collect();
        assert_eq!(baked, moved);
        assert!(!baked.is_same_list(&moved));
        assert_eq!(format!("{baked:?}"), format!("{moved:?}"));
    }

    #[test]
    fn image_load_state_tracks_transitions() {
        let source = ImageSource::File(Arc::from("state-test-image.png"));
        assert_eq!(image_load_state(&source), ImageLoadState::Loading);
        assert!(set_image_load_state(&source, ImageLoadState::Loaded));
        assert_eq!(image_load_state(&source), ImageLoadState::Loaded);
        assert!(!set_image_load_state(&source, ImageLoadState::Loaded));
        assert!(set_image_load_state(&source, ImageLoadState::Failed));
        assert_eq!(image_load_state(&source), ImageLoadState::Failed);
    }

    fn image_state_count() -> usize {
        IMAGE_STATES.with(|states| states.borrow().len())
    }

    #[test]
    fn load_state_registry_only_creates_on_demand() {
        let unseen = ImageSource::File(Arc::from("state-unseen.png"));
        assert!(!set_image_load_state(&unseen, ImageLoadState::Loaded));
        assert_eq!(image_state_count(), 0, "setting state does not allocate");
        let asked = ImageSource::File(Arc::from("state-asked.png"));
        let _state = image_load_state(&asked);
        assert_eq!(image_state_count(), 1);
    }

    struct NullLayout {
        next: u64,
    }

    impl crate::traits::LayoutEngine for NullLayout {
        fn create_node(&mut self, _style: &rui_style::ComputedStyle) -> crate::traits::LayoutId {
            self.next += 1;
            crate::traits::LayoutId(self.next)
        }

        fn update_node(&mut self, _id: crate::traits::LayoutId, _style: &rui_style::ComputedStyle) {
        }

        fn remove_node(&mut self, _id: crate::traits::LayoutId) {}

        fn set_children(
            &mut self,
            _parent: crate::traits::LayoutId,
            _children: &[crate::traits::LayoutId],
        ) {
        }

        fn mark_dirty(&mut self, _id: crate::traits::LayoutId) {}

        fn mark_measured(&mut self, _id: crate::traits::LayoutId, _measured: bool) {}

        fn compute(
            &mut self,
            _root: crate::traits::LayoutId,
            available: Size,
            _scale: f32,
            _measure: &mut dyn FnMut(crate::traits::MeasureInput) -> Size,
        ) -> crate::traits::LayoutOutput {
            crate::traits::LayoutOutput::new(available)
        }
    }

    struct NullText;

    impl crate::traits::TextSystem for NullText {
        fn register_font(
            &mut self,
            _name: &str,
            _data: Vec<u8>,
        ) -> Result<crate::traits::FontId, crate::traits::TextError> {
            Err(crate::traits::TextError::Unsupported(String::from("null")))
        }

        fn layout(
            &mut self,
            _spans: &[crate::traits::TextSpan],
            _paragraph: &crate::traits::ParagraphStyle,
            _max_width: Option<f32>,
            _scale: f32,
        ) -> Result<Rc<dyn crate::traits::TextLayout>, crate::traits::TextError> {
            Err(crate::traits::TextError::Unsupported(String::from("null")))
        }

        fn rasterize_glyph(
            &mut self,
            _request: &crate::traits::GlyphRasterRequest<'_>,
        ) -> Option<crate::traits::GlyphBitmap> {
            None
        }

        fn create_editor(&mut self) -> Box<dyn crate::traits::TextEditor> {
            unimplemented!("null text system creates no editors")
        }
    }

    fn run_frame(tree: &mut crate::tree::UiTree) {
        let mut layout = NullLayout { next: 0 };
        let mut text = NullText;
        let mut services = crate::FrameServices::new(&mut layout, &mut text);
        tree.frame(
            &mut services,
            Size::new(100.0, 100.0),
            1.0,
            std::time::Instant::now(),
        );
    }

    #[test]
    fn image_state_reads_outside_effect_do_not_panic() {
        let x = ImageSource::File(Arc::from("outside-read-x.png"));
        let y = ImageSource::File(Arc::from("outside-read-y.png"));
        assert_eq!(image_load_state(&x), ImageLoadState::Loading);
        assert_eq!(image_load_state(&y), ImageLoadState::Loading);
        assert!(set_image_load_state(&x, ImageLoadState::Loaded));
        assert_eq!(image_load_state(&x), ImageLoadState::Loaded);
    }

    #[test]
    fn image_state_two_reads_in_one_effect_both_update() {
        use crate::reactive::{effect, signal};

        let x = ImageSource::File(Arc::from("effect-read-x.png"));
        let y = ImageSource::File(Arc::from("effect-read-y.png"));
        let seen = signal((ImageLoadState::Loading, ImageLoadState::Loading));
        let (effect_x, effect_y) = (x.clone(), y.clone());
        let _handle = effect(move || {
            seen.set((image_load_state(&effect_x), image_load_state(&effect_y)));
        });
        assert!(set_image_load_state(&x, ImageLoadState::Loaded));
        assert_eq!(
            seen.get_untracked(),
            (ImageLoadState::Loaded, ImageLoadState::Loading)
        );
        assert!(set_image_load_state(&y, ImageLoadState::Failed));
        assert_eq!(
            seen.get_untracked(),
            (ImageLoadState::Loaded, ImageLoadState::Failed)
        );
    }

    #[test]
    fn image_state_registry_is_bounded_across_frames() {
        use crate::reactive::{effect, signal};
        use crate::tree::UiTree;

        let index = signal(0_u32);
        let handle = effect(move || {
            let value = index.get();
            let source = ImageSource::Encoded(EncodedImage::new(value.to_le_bytes().to_vec()));
            let _ = image_load_state(&source);
        });
        let mut tree = UiTree::new();
        for value in 1..=1000_u32 {
            index.set(value);
            run_frame(&mut tree);
            assert!(
                image_state_count() <= 2,
                "registry stays bounded at frame {value}, got {}",
                image_state_count()
            );
        }
        handle.dispose();
        run_frame(&mut tree);
        assert_eq!(image_state_count(), 0);
    }

    #[test]
    fn image_state_live_reader_survives_many_frames() {
        use crate::reactive::{effect, signal};
        use crate::tree::UiTree;

        let source = ImageSource::File(Arc::from("live-reader.png"));
        let read_source = source.clone();
        let seen = signal(ImageLoadState::Loading);
        let handle = effect(move || {
            seen.set(image_load_state(&read_source));
        });
        let mut tree = UiTree::new();
        for _ in 0..50 {
            run_frame(&mut tree);
        }
        assert_eq!(image_state_count(), 1);
        assert!(set_image_load_state(&source, ImageLoadState::Loaded));
        assert_eq!(seen.get_untracked(), ImageLoadState::Loaded);
        for _ in 0..50 {
            run_frame(&mut tree);
        }
        assert_eq!(image_state_count(), 1);
        handle.dispose();
        run_frame(&mut tree);
        assert_eq!(image_state_count(), 0);
    }

    #[test]
    fn untracked_image_state_read_is_pruned_at_frame_end() {
        use crate::tree::UiTree;

        let source = ImageSource::File(Arc::from("untracked-read.png"));
        assert_eq!(image_load_state(&source), ImageLoadState::Loading);
        assert_eq!(image_state_count(), 1);
        let mut tree = UiTree::new();
        run_frame(&mut tree);
        assert_eq!(image_state_count(), 0);
    }

    #[test]
    fn text_source_ids_use_content() {
        let a: Arc<str> = Arc::from("same long path or svg text");
        let b: Arc<str> = Arc::from(String::from(&*a));
        assert_eq!(
            ImageSource::File(Arc::clone(&a)).id(),
            ImageSource::File(b.clone()).id()
        );
        assert_eq!(ImageSource::Svg(a).id(), ImageSource::Svg(b).id());
        let different: Arc<str> = Arc::from("different path or svg text");
        assert_ne!(
            ImageSource::File(Arc::from("same long path or svg text")).id(),
            ImageSource::File(different).id()
        );
    }

    #[test]
    fn encoded_image_equality_checks_bytes_on_hash_match() {
        let a = EncodedImage {
            data: Arc::from(&[1_u8, 2, 3][..]),
            hash: 7,
        };
        let b = EncodedImage {
            data: Arc::from(&[1_u8, 2, 4][..]),
            hash: 7,
        };
        assert_ne!(a, b, "hash and length match but bytes differ");
        let same_bytes = EncodedImage {
            data: Arc::from(&[1_u8, 2, 3][..]),
            hash: 7,
        };
        assert_eq!(a, same_bytes);
    }

    #[test]
    fn inline_and_decoded_sources_start_loaded() {
        let svg = ImageSource::Svg(Arc::from("<svg/>"));
        assert_eq!(image_load_state(&svg), ImageLoadState::Loaded);
        let rgba = ImageSource::Rgba(Arc::new(Image::new(1, 1, vec![0; 4])));
        assert_eq!(image_load_state(&rgba), ImageLoadState::Loaded);
    }

    #[test]
    fn encoded_image_identity_is_content_based() {
        let a = EncodedImage::new(vec![1_u8, 2, 3]);
        let b = EncodedImage::new(vec![1_u8, 2, 3]);
        let c = EncodedImage::new(vec![1_u8, 2, 4]);
        assert_eq!(a.id(), b.id());
        assert_ne!(a.id(), c.id());
    }

    #[test]
    fn opaque_flag_is_set_by_the_constructor() {
        let plain = Image::new(1, 1, vec![255; 4]);
        let opaque = Image::new_opaque(1, 1, vec![255; 4]);
        assert!(!plain.is_opaque());
        assert!(opaque.is_opaque());
    }

    #[test]
    fn image_equality_ignores_the_opaque_flag() {
        let plain = Image::new(2, 2, vec![1, 2, 3, 4]);
        let opaque = Image::new_opaque(2, 2, vec![1, 2, 3, 4]);
        assert_eq!(plain, opaque);
        let different = Image::new_opaque(2, 2, vec![1, 2, 3, 5]);
        assert_ne!(plain, different);
        let different_size = Image::new_opaque(1, 4, vec![1, 2, 3, 4]);
        assert_ne!(plain, different_size);
    }
}
