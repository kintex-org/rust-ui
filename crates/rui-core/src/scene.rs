//! Display list produced by the frame pipeline and consumed by renderers.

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixels; expected length is `width * height * 4`.
    pub data: Vec<u8>,
}

impl Image {
    /// Creates an image from raw RGBA8 pixels.
    ///
    /// ```rust
    /// use rui_core::scene::Image;
    ///
    /// let image = Image::new(2, 2, vec![0; 16]);
    /// assert_eq!(image.data.len(), 16);
    /// ```
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Self {
        Self {
            width,
            height,
            data,
        }
    }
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
    /// File path to a PNG or SVG image, loaded and cached by the renderer.
    ///
    /// The renderer reads the file on first use and caches the decoded pixels.
    /// A missing or broken file is cached as a failure and never retried; the
    /// image draws nothing and the alt text remains available to accessibility.
    File(Arc<str>),
}

impl PartialEq for ImageSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Rgba(a), Self::Rgba(b)) => a == b,
            (Self::Svg(a), Self::Svg(b)) => a == b,
            (Self::File(a), Self::File(b)) => a == b,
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

/// Shaped glyphs sharing one font, size, and paint color.
///
/// ```rust
/// use rui_core::scene::GlyphRun;
/// use rui_core::traits::FontId;
/// use rui_style::Rgba;
///
/// let run = GlyphRun {
///     font: FontId(0),
///     font_size: 16.0,
///     color: Rgba::BLACK,
///     glyphs: Vec::new(),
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
    pub glyphs: Vec<PositionedGlyph>,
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
    pub items: Vec<SceneItem>,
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
            items: Vec::new(),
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
