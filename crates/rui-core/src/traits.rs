//! Core backend traits implemented by layout, text, render, and platform crates.
//!
//! `rui-core` depends only on these contracts; concrete backends live in sibling
//! crates and are wired together by the `rui` facade.

use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Waker;
use std::time::Instant;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rui_style::{
    ComputedStyle, FontStyle, LineHeight, Rgba, TextAlign, TextDecoration, TextOverflow, WhiteSpace,
};

use crate::access::{AccessAction, AccessUpdate};
use crate::events::InputEvent;
use crate::geom::{Insets, Point, Rect, Size};
use crate::hash::FastMap;
use crate::scene::{GlyphRun, Image, Scene};
use crate::tree::{ColorScheme, NodeId};

/// Opaque node identifier owned by a [`LayoutEngine`].
///
/// ```rust
/// use rui_core::traits::LayoutId;
///
/// assert_ne!(LayoutId(1), LayoutId(2));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayoutId(pub u64);

/// Available space passed to a layout measurement callback for one axis.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::AvailableSpace;
///
/// assert_ne!(AvailableSpace::MinContent, AvailableSpace::MaxContent);
/// assert_eq!(AvailableSpace::Definite(120.0).resolve(), Some(120.0));
/// assert_eq!(AvailableSpace::MinContent.resolve(), Some(0.0));
/// assert_eq!(AvailableSpace::MaxContent.resolve(), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AvailableSpace {
    /// A concrete size imposed by the parent.
    Definite(f32),
    /// The smallest size that fits the content without wrapping.
    MinContent,
    /// The size that fits the content without excess space.
    MaxContent,
}

impl AvailableSpace {
    /// Returns the width limit in logical pixels that a text layout should use.
    ///
    /// `Definite(value)` yields `Some(value)`. `MinContent` yields `Some(0.0)`, which
    /// wrapping text backends treat as the width of the longest unbreakable word.
    /// `MaxContent` yields `None` for unconstrained single-line shaping.
    ///
    /// ```rust
    /// use rui_core::traits::AvailableSpace;
    ///
    /// assert_eq!(AvailableSpace::Definite(40.0).resolve(), Some(40.0));
    /// assert_eq!(AvailableSpace::MinContent.resolve(), Some(0.0));
    /// assert_eq!(AvailableSpace::MaxContent.resolve(), None);
    /// ```
    pub const fn resolve(self) -> Option<f32> {
        match self {
            Self::Definite(value) => Some(value),
            Self::MinContent => Some(0.0),
            Self::MaxContent => None,
        }
    }
}

/// Constraints passed to a layout measurement callback.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{AvailableSpace, LayoutId, MeasureInput};
///
/// let input = MeasureInput {
///     node: LayoutId(1),
///     available_width: AvailableSpace::Definite(100.0),
///     available_height: AvailableSpace::MaxContent,
/// };
/// assert_eq!(input.available_width.resolve(), Some(100.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasureInput {
    /// Node being measured.
    pub node: LayoutId,
    /// Available inline space reported by the parent.
    pub available_width: AvailableSpace,
    /// Available block space reported by the parent.
    pub available_height: AvailableSpace,
}

/// Computed box of one layout node, relative to its parent.
///
/// ```rust
/// use rui_core::geom::{Rect, Size};
/// use rui_core::traits::NodeLayout;
///
/// let layout = NodeLayout::new(Rect::new(4.0, 8.0, 100.0, 20.0));
/// assert_eq!(layout.size(), Size::new(100.0, 20.0));
/// assert_eq!(layout.content_size, Size::new(100.0, 20.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeLayout {
    /// Position and border-box size relative to the parent node (root relative to the window).
    pub rect: Rect,
    /// Size of the content box inside padding and border.
    pub content_size: Size,
    /// Resolved padding on each edge.
    pub padding: Insets,
    /// Resolved border widths on each edge.
    pub border: Insets,
}

impl NodeLayout {
    /// Creates a node layout from a relative rectangle without padding or border.
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_core::traits::NodeLayout;
    ///
    /// assert_eq!(NodeLayout::new(Rect::ZERO).rect, Rect::ZERO);
    /// ```
    pub const fn new(rect: Rect) -> Self {
        Self {
            rect,
            content_size: rect.size,
            padding: Insets::ZERO,
            border: Insets::ZERO,
        }
    }

    /// Creates a node layout with explicit content size, padding, and border.
    ///
    /// ```rust
    /// use rui_core::geom::{Insets, Rect, Size};
    /// use rui_core::traits::NodeLayout;
    ///
    /// let layout = NodeLayout::with_parts(
    ///     Rect::new(0.0, 0.0, 20.0, 12.0),
    ///     Size::new(12.0, 4.0),
    ///     Insets::all(2.0),
    ///     Insets::all(2.0),
    /// );
    /// assert_eq!(layout.content_size, Size::new(12.0, 4.0));
    /// ```
    pub const fn with_parts(
        rect: Rect,
        content_size: Size,
        padding: Insets,
        border: Insets,
    ) -> Self {
        Self {
            rect,
            content_size,
            padding,
            border,
        }
    }

    /// Size of the laid-out node.
    ///
    /// ```rust
    /// use rui_core::geom::{Rect, Size};
    /// use rui_core::traits::NodeLayout;
    ///
    /// assert_eq!(NodeLayout::new(Rect::new(0.0, 0.0, 3.0, 4.0)).size(), Size::new(3.0, 4.0));
    /// ```
    pub const fn size(&self) -> Size {
        self.rect.size
    }
}

/// Result of computing a layout tree.
///
/// Each node box is stored relative to its parent; the root box is relative to the
/// window origin.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Rect, Size};
/// use rui_core::traits::{LayoutId, LayoutOutput, NodeLayout};
///
/// let mut output = LayoutOutput::new(Size::new(100.0, 50.0));
/// output.insert(LayoutId(1), NodeLayout::new(Rect::new(0.0, 0.0, 100.0, 50.0)));
/// assert_eq!(output.get(LayoutId(1)).map(|l| l.size()), Some(Size::new(100.0, 50.0)));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutOutput {
    /// Size of the root node.
    pub root_size: Size,
    /// Relative boxes keyed by node identifier.
    pub nodes: FastMap<LayoutId, NodeLayout>,
}

impl LayoutOutput {
    /// Creates an empty output with the given root size.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::traits::LayoutOutput;
    ///
    /// assert_eq!(LayoutOutput::new(Size::new(10.0, 20.0)).root_size, Size::new(10.0, 20.0));
    /// ```
    pub fn new(root_size: Size) -> Self {
        Self {
            root_size,
            nodes: FastMap::default(),
        }
    }

    /// Inserts or replaces a node box.
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_core::traits::{LayoutId, LayoutOutput, NodeLayout};
    ///
    /// let mut output = LayoutOutput::default();
    /// output.insert(LayoutId(1), NodeLayout::new(Rect::ZERO));
    /// assert!(output.get(LayoutId(1)).is_some());
    /// ```
    pub fn insert(&mut self, id: LayoutId, layout: NodeLayout) {
        self.nodes.insert(id, layout);
    }

    /// Returns the layout box of `id`.
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutId, LayoutOutput};
    ///
    /// assert!(LayoutOutput::default().get(LayoutId(1)).is_none());
    /// ```
    pub fn get(&self, id: LayoutId) -> Option<NodeLayout> {
        self.nodes.get(&id).copied()
    }
}

/// Layout engine contract, implemented by `rui-layout` on top of taffy.
///
/// Nodes are created and owned by the engine. `compute` evaluates the tree rooted at
/// `root`, calling `measure` for nodes that need intrinsic sizes (for example text),
/// and returns boxes relative to each parent node.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Size;
/// use rui_core::traits::{LayoutEngine, LayoutId, MeasureInput};
///
/// fn compute(engine: &mut dyn LayoutEngine, root: LayoutId) {
///     let output = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |_input: MeasureInput| {
///         Size::new(10.0, 10.0)
///     });
///     let _ = output.root_size;
/// }
/// ```
pub trait LayoutEngine {
    /// Creates a layout node with the given style.
    ///
    /// ```rust
    /// use rui_core::traits::LayoutEngine;
    /// use rui_style::ComputedStyle;
    ///
    /// fn create(engine: &mut dyn LayoutEngine) {
    ///     let _id = engine.create_node(&ComputedStyle::default());
    /// }
    /// ```
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId;

    /// Updates the style of an existing node.
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutEngine, LayoutId};
    /// use rui_style::ComputedStyle;
    ///
    /// fn update(engine: &mut dyn LayoutEngine, id: LayoutId) {
    ///     engine.update_node(id, &ComputedStyle::default());
    /// }
    /// ```
    fn update_node(&mut self, id: LayoutId, style: &ComputedStyle);

    /// Removes a node from the engine.
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutEngine, LayoutId};
    ///
    /// fn remove(engine: &mut dyn LayoutEngine, id: LayoutId) {
    ///     engine.remove_node(id);
    /// }
    /// ```
    fn remove_node(&mut self, id: LayoutId);

    /// Replaces the ordered children of `parent`.
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutEngine, LayoutId};
    ///
    /// fn set(engine: &mut dyn LayoutEngine, parent: LayoutId, children: &[LayoutId]) {
    ///     engine.set_children(parent, children);
    /// }
    /// ```
    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]);

    /// Marks a node as dirty so the next `compute` re-evaluates it.
    ///
    /// Use this when only the measured intrinsic content of a node changed and its
    /// style stayed the same.
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutEngine, LayoutId};
    ///
    /// fn text_changed(engine: &mut dyn LayoutEngine, id: LayoutId) {
    ///     engine.mark_dirty(id);
    /// }
    /// ```
    fn mark_dirty(&mut self, id: LayoutId);

    /// Marks or unmarks a node as measured.
    ///
    /// Measured nodes are sized through the `measure` callback during `compute`
    /// instead of deriving their size from style alone (for example text or images).
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutEngine, LayoutId};
    ///
    /// fn mark(engine: &mut dyn LayoutEngine, id: LayoutId) {
    ///     engine.mark_measured(id, true);
    /// }
    /// ```
    fn mark_measured(&mut self, id: LayoutId, measured: bool);

    /// Marks or unmarks a node as a replaced element with an intrinsic size.
    ///
    /// Replaced elements (images, SVG) resolve their own size from the `measure`
    /// callback instead of stretching to the containing block. The default
    /// implementation does nothing; engines that support replaced elements
    /// override it.
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutEngine, LayoutId};
    ///
    /// fn mark(engine: &mut dyn LayoutEngine, id: LayoutId) {
    ///     engine.mark_replaced(id, true);
    /// }
    /// ```
    fn mark_replaced(&mut self, _id: LayoutId, _replaced: bool) {}

    /// Computes layout for the subtree at `root` inside `available` logical pixels.
    ///
    /// `scale` is the device pixel ratio used for pixel rounding. The `measure`
    /// callback receives [`MeasureInput`] with available space per axis and returns
    /// the measured size in logical pixels.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::traits::{LayoutEngine, LayoutId};
    ///
    /// fn run(engine: &mut dyn LayoutEngine, root: LayoutId) {
    ///     let _output = engine.compute(root, Size::new(320.0, 240.0), 2.0, &mut |_| Size::ZERO);
    /// }
    /// ```
    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        scale: f32,
        measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput;
}

/// Handle to a registered font face instance.
///
/// The backend encodes the font face together with its normalized variation
/// coordinates and synthesis (synthetic oblique angle and synthetic bold) into
/// the identifier. A run shaped at weight 400 and the same text at weight 700
/// therefore yield different identifiers, and glyph rasterization uses the same
/// instance that layout used. Identifiers stay stable across font registration
/// and cached layout lookups for equal face and instance data.
///
/// ```rust
/// use rui_core::traits::FontId;
///
/// let font = FontId(0);
/// assert_eq!(font.0, 0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u32);

/// Style of one rich-text span.
///
/// ```rust
/// use rui_core::traits::TextStyle;
/// use rui_style::Rgba;
///
/// let style = TextStyle::new(16.0, Rgba::BLACK);
/// assert_eq!(style.font_size, 16.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// Preferred font family, or `None` for the system UI font.
    pub font_family: Option<String>,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Font weight, for example `400` or `700`.
    pub font_weight: u16,
    /// Normal or italic.
    pub font_style: FontStyle,
    /// Paint color.
    pub color: Rgba,
    /// Decoration line drawn over or under the glyphs.
    pub decoration: TextDecoration,
    /// Extra letter spacing in logical pixels.
    pub letter_spacing: f32,
    /// Line height mode, shared with paragraph layout so editor text,
    /// placeholders, and carets agree on line boxes.
    pub line_height: LineHeight,
}

impl TextStyle {
    /// Creates a regular-weight style with the given size and color.
    ///
    /// ```rust
    /// use rui_core::traits::TextStyle;
    /// use rui_style::Rgba;
    ///
    /// let style = TextStyle::new(14.0, Rgba::WHITE);
    /// assert_eq!(style.font_weight, 400);
    /// ```
    pub fn new(font_size: f32, color: Rgba) -> Self {
        Self {
            font_family: None,
            font_size,
            font_weight: 400,
            font_style: FontStyle::Normal,
            color,
            decoration: TextDecoration::None,
            letter_spacing: 0.0,
            line_height: LineHeight::Normal,
        }
    }
}

/// Paragraph-level layout options.
///
/// ```rust
/// use rui_core::traits::ParagraphStyle;
///
/// let paragraph = ParagraphStyle::default();
/// assert_eq!(paragraph.max_lines, None);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphStyle {
    /// Horizontal alignment.
    pub align: TextAlign,
    /// Maximum number of lines.
    pub max_lines: Option<usize>,
    /// Line height mode.
    pub line_height: LineHeight,
    /// White-space handling.
    pub white_space: WhiteSpace,
    /// How overflowing lines are clipped or marked with an ellipsis.
    pub text_overflow: TextOverflow,
    /// Whether to align digits for numeric columns.
    pub tabular_numbers: bool,
}

impl Default for ParagraphStyle {
    fn default() -> Self {
        Self {
            align: TextAlign::Left,
            max_lines: None,
            line_height: LineHeight::Normal,
            white_space: WhiteSpace::Normal,
            text_overflow: TextOverflow::Clip,
            tabular_numbers: false,
        }
    }
}

/// A run of text with uniform style.
///
/// ```rust
/// use rui_core::traits::{TextSpan, TextStyle};
/// use rui_style::Rgba;
///
/// let span = TextSpan::new("hello", TextStyle::new(16.0, Rgba::BLACK));
/// assert_eq!(span.text, "hello");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    /// UTF-8 text content.
    pub text: String,
    /// Style applied to the span.
    pub style: TextStyle,
}

impl TextSpan {
    /// Creates a text span.
    ///
    /// ```rust
    /// use rui_core::traits::{TextSpan, TextStyle};
    /// use rui_style::Rgba;
    ///
    /// let span = TextSpan::new("a", TextStyle::new(12.0, Rgba::BLACK));
    /// assert_eq!(span.text, "a");
    /// ```
    pub fn new(text: impl Into<String>, style: TextStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

/// Horizontal inline padding around one rich-text span.
///
/// The padding is reserved at the span boundaries and participates in line
/// breaking. A span without padding uses [`InlineSpanPadding::ZERO`].
///
/// # Example
///
/// ```rust
/// use rui_core::traits::InlineSpanPadding;
///
/// let padding = InlineSpanPadding::new(4.0, 6.0);
/// assert_eq!(padding.left, 4.0);
/// assert_eq!(padding.right, 6.0);
/// assert_eq!(InlineSpanPadding::ZERO, InlineSpanPadding::new(0.0, 0.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InlineSpanPadding {
    /// Space before the first glyph of the span in logical pixels.
    pub left: f32,
    /// Space after the last glyph of the span in logical pixels.
    pub right: f32,
}

impl InlineSpanPadding {
    /// No padding.
    ///
    /// ```rust
    /// use rui_core::traits::InlineSpanPadding;
    ///
    /// assert_eq!(InlineSpanPadding::ZERO.left, 0.0);
    /// ```
    pub const ZERO: Self = Self::new(0.0, 0.0);

    /// Creates horizontal inline padding.
    ///
    /// ```rust
    /// use rui_core::traits::InlineSpanPadding;
    ///
    /// let padding = InlineSpanPadding::new(2.5, 2.5);
    /// assert_eq!(padding.left, padding.right);
    /// ```
    pub const fn new(left: f32, right: f32) -> Self {
        Self { left, right }
    }
}

/// Text system failure.
///
/// ```rust
/// use rui_core::traits::TextError;
///
/// let error = TextError::FontLoad(String::from("bad font"));
/// assert!(error.to_string().contains("bad font"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextError {
    /// Font data could not be parsed or registered.
    FontLoad(String),
    /// Layout failed.
    Layout(String),
    /// The requested operation is not supported by the backend.
    Unsupported(String),
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FontLoad(message) => write!(f, "font load error: {message}"),
            Self::Layout(message) => write!(f, "text layout error: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported text operation: {message}"),
        }
    }
}

impl std::error::Error for TextError {}

/// Caret affinity at a line-break or bidi boundary.
///
/// ```rust
/// use rui_core::traits::Affinity;
///
/// assert_ne!(Affinity::Upstream, Affinity::Downstream);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Affinity {
    /// Attach the caret to the preceding character.
    Upstream,
    /// Attach the caret to the following character.
    #[default]
    Downstream,
}

/// One underline or strikethrough stroke in layout-local logical pixels.
///
/// The rectangle is relative to the layout's top-left corner and is drawn by the
/// tree as a filled quad. Stroke height is at least one logical pixel. The line
/// does not record whether it is an underline or a strikethrough, so the frame
/// pipeline cannot order the two kinds separately and draws every stroke after
/// the glyph runs of the text node (above the glyphs). The paint step fills the
/// quad with the text node's current foreground color, so color changes such as
/// hover variants apply without reshaping text.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Rect;
/// use rui_core::traits::TextDecorationLine;
/// use rui_style::Rgba;
///
/// let line = TextDecorationLine {
///     rect: Rect::new(0.0, 12.0, 40.0, 1.0),
///     color: Rgba::BLACK,
/// };
/// assert_eq!(line.rect.size.height, 1.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextDecorationLine {
    /// Layout-local rectangle covering the stroke.
    pub rect: Rect,
    /// Stroke color reported by the text backend.
    ///
    /// The frame pipeline paints the quad with the node's current foreground color
    /// instead, so this value is advisory and kept so backends can report the span
    /// color without coupling caches to style changes.
    pub color: Rgba,
}

/// Result of hit-testing a point in a text layout.
///
/// ```rust
/// use rui_core::traits::{Affinity, TextHit};
///
/// let hit = TextHit { byte_index: 3, affinity: Affinity::Downstream, line: 0 };
/// assert_eq!(hit.byte_index, 3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextHit {
    /// UTF-8 byte offset in the laid-out text after whitespace processing.
    ///
    /// See [`TextLayout`] for which whitespace modes preserve input offsets.
    pub byte_index: usize,
    /// Caret affinity at the hit position.
    pub affinity: Affinity,
    /// Zero-based line index.
    pub line: usize,
}

/// Pixel format requested from glyph rasterization.
///
/// ```rust
/// use rui_core::traits::GlyphFormat;
///
/// assert_ne!(GlyphFormat::Grayscale, GlyphFormat::Color);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlyphFormat {
    /// 8-bit coverage mask for grayscale antialiasing.
    Grayscale,
    /// Straight-alpha RGBA8 color glyph (emoji), row-major.
    Color,
}

/// Request passed to `TextSystem::rasterize_glyph`.
///
/// The request is always expressed in physical pixels: `size_px` is the glyph size
/// after applying the device scale factor. The text backend decides whether it
/// returns a grayscale coverage mask or a color bitmap, based on the font and the
/// glyph; the chosen format is reported in [`GlyphBitmap::format`].
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{FontId, GlyphRasterRequest};
///
/// let request = GlyphRasterRequest {
///     font: FontId(0),
///     size_px: 32.0,
///     glyph_id: 36,
///     subpixel_x: 0.25,
///     synthetic_oblique: None,
///     variations: &[],
/// };
/// assert_eq!(request.subpixel_x, 0.25);
/// assert_eq!(request.glyph_id, 36);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphRasterRequest<'a> {
    /// Font face handle.
    pub font: FontId,
    /// Glyph size in physical pixels.
    pub size_px: f32,
    /// Glyph identifier from the font.
    pub glyph_id: u32,
    /// Subpixel x offset in `0.0..1.0`.
    pub subpixel_x: f32,
    /// Optional synthetic oblique skew angle in degrees for fonts without italics.
    pub synthetic_oblique: Option<f32>,
    /// Variable font axis settings as `(axis tag, value)` pairs.
    pub variations: &'a [(u32, f32)],
}

/// Rasterized glyph bitmap ready for atlas upload or a scene glyph run.
///
/// ```rust
/// use rui_core::traits::{GlyphBitmap, GlyphFormat};
///
/// let bitmap = GlyphBitmap {
///     width: 1,
///     height: 1,
///     left: 0,
///     top: 0,
///     advance: 8.0,
///     format: GlyphFormat::Grayscale,
///     data: vec![255],
/// };
/// assert_eq!(bitmap.data.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphBitmap {
    /// Bitmap width in pixels.
    pub width: u32,
    /// Bitmap height in pixels.
    pub height: u32,
    /// Horizontal offset from the pen position to the left edge.
    pub left: i32,
    /// Vertical offset from the baseline to the top edge (positive down).
    pub top: i32,
    /// Advance width in logical pixels.
    pub advance: f32,
    /// Pixel format chosen by the backend.
    pub format: GlyphFormat,
    /// Row-major pixel data: 1 byte per pixel for grayscale, 4 for color.
    pub data: Vec<u8>,
}

/// Text shaping, layout, and glyph rasterization backend.
///
/// Implemented by `rui-text` with parley and fontique.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::TextSystem;
///
/// fn register(text: &mut dyn TextSystem) {
///     let _ = text.register_font("Inter", Vec::new());
/// }
/// ```
pub trait TextSystem {
    /// Registers font data under a family name.
    ///
    /// ```rust
    /// use rui_core::traits::TextSystem;
    ///
    /// fn add_font(text: &mut dyn TextSystem) {
    ///     let _font = text.register_font("Inter", Vec::new());
    /// }
    /// ```
    fn register_font(&mut self, name: &str, data: Vec<u8>) -> Result<FontId, TextError>;

    /// Shapes and lays out rich-text spans.
    ///
    /// `max_width: Some(width)` constrains the available line width.
    /// `Some(0.0)` is the min-content convention: backends return the width of the
    /// longest unbreakable word without splitting words or applying ellipsis, so
    /// intrinsic min-content measurement differs from max-content. `None` requests
    /// unconstrained max-content shaping. The layout is returned in an `Rc` so
    /// callers can cache it across frames and share it with paint caches.
    ///
    /// ```rust
    /// use rui_core::traits::{ParagraphStyle, TextSystem};
    ///
    /// fn layout(text: &mut dyn TextSystem, spans: &[rui_core::traits::TextSpan]) {
    ///     let _layout = text.layout(spans, &ParagraphStyle::default(), Some(300.0), 1.0);
    /// }
    /// ```
    fn layout(
        &mut self,
        spans: &[TextSpan],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError>;

    /// Shapes and lays out rich-text spans with horizontal inline padding.
    ///
    /// `padding` has one entry per span and reserves horizontal space around
    /// that span during line breaking. Implementations that do not support
    /// inline padding keep the default implementation, which ignores `padding`
    /// and delegates to [`TextSystem::layout`].
    ///
    /// ```rust
    /// use rui_core::traits::{InlineSpanPadding, ParagraphStyle, TextSpan, TextStyle, TextSystem};
    /// use rui_style::Rgba;
    ///
    /// fn layout(text: &mut dyn TextSystem) {
    ///     let spans = [TextSpan::new("hi", TextStyle::new(16.0, Rgba::BLACK))];
    ///     let padding = [InlineSpanPadding::new(4.0, 4.0)];
    ///     let _layout = text.layout_with_inline_padding(
    ///         &spans,
    ///         &padding,
    ///         &ParagraphStyle::default(),
    ///         Some(300.0),
    ///         1.0,
    ///     );
    /// }
    /// ```
    fn layout_with_inline_padding(
        &mut self,
        spans: &[TextSpan],
        padding: &[InlineSpanPadding],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        let _ = padding;
        self.layout(spans, paragraph, max_width, scale)
    }

    /// Rasterizes a single glyph.
    ///
    /// ```rust
    /// use rui_core::traits::{FontId, GlyphRasterRequest, TextSystem};
    ///
    /// fn raster(text: &mut dyn TextSystem) {
    ///     let request = GlyphRasterRequest {
    ///         font: FontId(0),
    ///         size_px: 32.0,
    ///         glyph_id: 1,
    ///         subpixel_x: 0.0,
    ///         synthetic_oblique: None,
    ///         variations: &[],
    ///     };
    ///     let _bitmap = text.rasterize_glyph(&request);
    /// }
    /// ```
    fn rasterize_glyph(&mut self, request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap>;

    /// Creates an empty text editor bound to this text system.
    ///
    /// The editor owns its text buffer, selection, undo stack, and IME preedit; the
    /// caller configures style and width through [`TextEditor`].
    ///
    /// ```rust
    /// use rui_core::traits::{TextEditor, TextSystem};
    ///
    /// fn editor(text: &mut dyn TextSystem) -> Box<dyn TextEditor> {
    ///     text.create_editor()
    /// }
    /// ```
    fn create_editor(&mut self) -> Box<dyn TextEditor>;
}

/// Metrics of one visual line in a shaped layout.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::LineMetrics;
///
/// let line = LineMetrics { range: 0..5, baseline: 12.0, height: 16.0 };
/// assert_eq!(line.range, 0..5);
/// assert_eq!(line.baseline, 12.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct LineMetrics {
    /// UTF-8 byte range of the line in the laid-out text.
    ///
    /// See [`TextLayout`] for the index domain after whitespace processing.
    pub range: Range<usize>,
    /// Baseline offset from the top of the layout in logical pixels.
    pub baseline: f32,
    /// Height of the line in logical pixels.
    pub height: f32,
}

/// Shaped text layout with hit-testing, caret geometry, and decorations.
///
/// # Text indices
///
/// Byte offsets in [`glyph_runs`](Self::glyph_runs) clusters,
/// [`hit_test`](Self::hit_test), [`caret_rect`](Self::caret_rect),
/// [`selection_rects`](Self::selection_rects), and [`lines`](Self::lines)
/// refer to the laid-out text after whitespace processing. Collapsing modes
/// (`Normal`, `NoWrap`, `PreLine`) collapse spaces and/or breaks, so their
/// offsets are relative to the collapsed text rather than the input spans.
/// `Pre` and `PreWrap` preserve the input verbatim; there the offsets,
/// clusters, and line ranges match the input text, including tabs and line
/// breaks.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::TextLayout;
///
/// fn measure(layout: &dyn TextLayout) {
///     let _size = layout.size();
///     let _runs = layout.glyph_runs();
/// }
/// ```
pub trait TextLayout {
    /// Size of the laid-out block in logical pixels.
    ///
    /// ```rust
    /// use rui_core::traits::TextLayout;
    ///
    /// fn size(layout: &dyn TextLayout) -> f32 {
    ///     layout.size().height
    /// }
    /// ```
    fn size(&self) -> Size;

    /// Glyph runs in paint order.
    ///
    /// ```rust
    /// use rui_core::scene::GlyphRun;
    /// use rui_core::traits::TextLayout;
    ///
    /// fn runs(layout: &dyn TextLayout) -> Vec<GlyphRun> {
    ///     layout.glyph_runs()
    /// }
    /// ```
    fn glyph_runs(&self) -> Vec<GlyphRun>;

    /// Hit-tests a point relative to the layout origin.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::traits::TextLayout;
    ///
    /// fn hit(layout: &dyn TextLayout) {
    ///     let _ = layout.hit_test(Point::new(4.0, 8.0));
    /// }
    /// ```
    fn hit_test(&self, point: Point) -> Option<TextHit>;

    /// Returns the caret rectangle at a UTF-8 byte offset.
    ///
    /// ```rust
    /// use rui_core::traits::{Affinity, TextLayout};
    ///
    /// fn caret(layout: &dyn TextLayout) {
    ///     let _ = layout.caret_rect(0, Affinity::Downstream);
    /// }
    /// ```
    fn caret_rect(&self, byte_index: usize, affinity: Affinity) -> Option<Rect>;

    /// Returns selection rectangles for a UTF-8 byte range.
    ///
    /// ```rust
    /// use rui_core::traits::TextLayout;
    ///
    /// fn selection(layout: &dyn TextLayout) {
    ///     let _ = layout.selection_rects(0..3);
    /// }
    /// ```
    fn selection_rects(&self, range: Range<usize>) -> Vec<Rect>;

    /// Returns metrics of the visual lines in top-to-bottom order.
    ///
    /// ```rust
    /// use rui_core::traits::TextLayout;
    ///
    /// fn line_count(layout: &dyn TextLayout) -> usize {
    ///     layout.lines().len()
    /// }
    /// ```
    fn lines(&self) -> &[LineMetrics];

    /// Returns the laid-out text after whitespace processing.
    ///
    /// The default returns an empty string so minimal stub layouts compile.
    ///
    /// ```rust
    /// use rui_core::traits::TextLayout;
    ///
    /// fn text(layout: &dyn TextLayout) -> &str {
    ///     layout.text()
    /// }
    /// ```
    fn text(&self) -> &str {
        ""
    }

    /// Returns the laid-out byte range of each input span.
    ///
    /// Ranges index [`text`](Self::text). Spans dropped by whitespace
    /// collapsing or truncation yield empty ranges; the ellipsis extends the
    /// range of the span whose style it uses. The default returns an empty
    /// slice so minimal stub layouts compile.
    ///
    /// ```rust
    /// use rui_core::traits::TextLayout;
    ///
    /// fn ranges(layout: &dyn TextLayout) -> &[std::ops::Range<usize>] {
    ///     layout.span_ranges()
    /// }
    /// ```
    fn span_ranges(&self) -> &[std::ops::Range<usize>] {
        &[]
    }

    /// Returns the selection rectangles of every input span.
    ///
    /// Entry `n` equals [`selection_rects`](Self::selection_rects) of entry `n`
    /// of [`span_ranges`](Self::span_ranges). The default asks for each span on
    /// its own; text backends override it with one pass over the lines.
    ///
    /// ```rust
    /// use rui_core::traits::TextLayout;
    ///
    /// fn fragments(layout: &dyn TextLayout) -> usize {
    ///     layout.span_rects().iter().map(Vec::len).sum()
    /// }
    /// ```
    fn span_rects(&self) -> Vec<Vec<Rect>> {
        self.span_ranges()
            .iter()
            .map(|range| {
                if range.start < range.end {
                    self.selection_rects(range.clone())
                } else {
                    Vec::new()
                }
            })
            .collect()
    }

    /// Returns the byte range of the word at a layout-local point.
    ///
    /// The range indexes [`text`](Self::text). A point on whitespace yields the
    /// run of whitespace. The default splits at changes between whitespace,
    /// alphanumeric characters and punctuation; text backends override it with
    /// their Unicode word segmentation.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::traits::TextLayout;
    ///
    /// fn word(layout: &dyn TextLayout, point: Point) -> Option<&str> {
    ///     layout.text().get(layout.word_range(point)?)
    /// }
    /// ```
    fn word_range(&self, point: Point) -> Option<Range<usize>> {
        fn class(character: char) -> u8 {
            if character.is_whitespace() {
                0
            } else if character.is_alphanumeric() || character == '_' {
                1
            } else {
                2
            }
        }
        let text = self.text();
        let byte = text.floor_char_boundary(self.hit_test(point)?.byte_index.min(text.len()));
        let Some(kind) = text[byte..]
            .chars()
            .next()
            .or_else(|| text.chars().next_back())
            .map(class)
        else {
            return Some(0..0);
        };
        let start = text[..byte]
            .char_indices()
            .rev()
            .take_while(|(_, character)| class(*character) == kind)
            .last()
            .map_or(byte, |(index, _)| index);
        let end = text[byte..]
            .char_indices()
            .find(|(_, character)| class(*character) != kind)
            .map_or(text.len(), |(index, _)| byte + index);
        Some(start..end)
    }

    /// Returns underline and strikethrough strokes for the visible lines.
    ///
    /// Each entry covers one decorated run on one visible line in layout-local
    /// logical pixels. Stroke thickness is at least one logical pixel; lines
    /// clipped away or hidden by `max_lines` are not included. Implementations
    /// without decorations can keep the default empty result. The paint step
    /// emits every entry as a filled quad after the glyph runs using the node's
    /// current foreground color; because entries carry no kind, underline and
    /// strikethrough cannot be ordered separately and all strokes paint above the
    /// glyphs.
    ///
    /// ```rust
    /// use rui_core::traits::{TextDecorationLine, TextLayout};
    ///
    /// fn strokes(layout: &dyn TextLayout) -> Vec<TextDecorationLine> {
    ///     layout.decorations()
    /// }
    /// ```
    fn decorations(&self) -> Vec<TextDecorationLine> {
        Vec::new()
    }
}

/// Selection anchor and focus in UTF-8 byte offsets.
///
/// ```rust
/// use rui_core::traits::TextSelection;
///
/// let selection = TextSelection { anchor: 5, focus: 2 };
/// assert_eq!(selection.normalized(), 2..5);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextSelection {
    /// Fixed end of the selection.
    pub anchor: usize,
    /// Moving end (caret position).
    pub focus: usize,
}

impl TextSelection {
    /// Creates a selection from anchor and focus.
    ///
    /// ```rust
    /// use rui_core::traits::TextSelection;
    ///
    /// let selection = TextSelection::new(0, 3);
    /// assert!(!selection.is_collapsed());
    /// ```
    pub const fn new(anchor: usize, focus: usize) -> Self {
        Self { anchor, focus }
    }

    /// Returns the ordered byte range from minimum to maximum.
    ///
    /// ```rust
    /// use rui_core::traits::TextSelection;
    ///
    /// assert_eq!(TextSelection::new(4, 1).normalized(), 1..4);
    /// ```
    pub fn normalized(&self) -> Range<usize> {
        let start = self.anchor.min(self.focus);
        let end = self.anchor.max(self.focus);
        start..end
    }

    /// Returns `true` when the selection has no length.
    ///
    /// ```rust
    /// use rui_core::traits::TextSelection;
    ///
    /// assert!(TextSelection::new(2, 2).is_collapsed());
    /// ```
    pub const fn is_collapsed(&self) -> bool {
        self.anchor == self.focus
    }
}

/// Logical cursor movement commands.
///
/// ```rust
/// use rui_core::traits::CursorMovement;
///
/// let movement = CursorMovement::WordRight;
/// assert_ne!(movement, CursorMovement::CharacterLeft);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CursorMovement {
    /// One character left.
    CharacterLeft,
    /// One character right.
    CharacterRight,
    /// One word left (Option on macOS, Control elsewhere).
    WordLeft,
    /// One word right.
    WordRight,
    /// Start of the current line.
    LineStart,
    /// End of the current line.
    LineEnd,
    /// One visual line up.
    Up,
    /// One visual line down.
    Down,
    /// Start of the document.
    DocumentStart,
    /// End of the document.
    DocumentEnd,
}

/// Unit removed by deletion commands.
///
/// ```rust
/// use rui_core::traits::DeleteGranularity;
///
/// assert_ne!(DeleteGranularity::Character, DeleteGranularity::Word);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeleteGranularity {
    /// Single character.
    Character,
    /// Whole word.
    Word,
    /// Whole line.
    Line,
}

/// Active IME composition text.
///
/// ```rust
/// use rui_core::traits::Preedit;
///
/// let preedit = Preedit { text: String::from("ka"), cursor: Some(2..2) };
/// assert_eq!(preedit.text, "ka");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preedit {
    /// Uncommitted text.
    pub text: String,
    /// Cursor range within the preedit text, in UTF-8 bytes.
    pub cursor: Option<Range<usize>>,
}

/// Editable text buffer with cursor, selection, undo, and IME preedit.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{CursorMovement, TextEditor};
///
/// fn type_hello(editor: &mut dyn TextEditor) {
///     editor.insert_text("hello");
///     editor.move_cursor(CursorMovement::WordLeft, false);
/// }
/// ```
pub trait TextEditor {
    /// Returns the committed text.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn text(editor: &dyn TextEditor) -> String {
    ///     editor.text().to_string()
    /// }
    /// ```
    fn text(&self) -> &str;

    /// Replaces the entire text and resets selection and preedit.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn reset(editor: &mut dyn TextEditor) {
    ///     editor.set_text("fresh");
    /// }
    /// ```
    fn set_text(&mut self, text: &str);

    /// Returns the UTF-8 byte length of each selectable character of the
    /// committed text, in reading order. A character is the smallest unit
    /// the editor can select; the lengths sum to `text().len()`. The
    /// accessibility pipeline publishes them on text runs and indexes text
    /// selections by them, so they must match the editor's selection
    /// granularity.
    ///
    /// The default counts Unicode scalar values; editors that select
    /// grapheme clusters override this.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn lengths(editor: &dyn TextEditor) -> Vec<u8> {
    ///     editor.character_lengths()
    /// }
    /// ```
    fn character_lengths(&self) -> Vec<u8> {
        self.text().chars().map(|c| c.len_utf8() as u8).collect()
    }

    /// Returns the current selection.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn selected(editor: &dyn TextEditor) -> bool {
    ///     !editor.selection().is_collapsed()
    /// }
    /// ```
    fn selection(&self) -> TextSelection;

    /// Sets the selection.
    ///
    /// ```rust
    /// use rui_core::traits::{TextEditor, TextSelection};
    ///
    /// fn select_all_like(editor: &mut dyn TextEditor) {
    ///     editor.set_selection(TextSelection::new(0, 3));
    /// }
    /// ```
    fn set_selection(&mut self, selection: TextSelection);

    /// Moves the cursor, optionally extending the selection.
    ///
    /// ```rust
    /// use rui_core::traits::{CursorMovement, TextEditor};
    ///
    /// fn go_left(editor: &mut dyn TextEditor) {
    ///     editor.move_cursor(CursorMovement::CharacterLeft, false);
    /// }
    /// ```
    fn move_cursor(&mut self, movement: CursorMovement, extend_selection: bool);

    /// Inserts text at the caret, replacing the selection.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn insert(editor: &mut dyn TextEditor) {
    ///     editor.insert_text("text");
    /// }
    /// ```
    fn insert_text(&mut self, text: &str);

    /// Deletes backwards by the given granularity.
    ///
    /// ```rust
    /// use rui_core::traits::{DeleteGranularity, TextEditor};
    ///
    /// fn backspace(editor: &mut dyn TextEditor) {
    ///     editor.delete_backward(DeleteGranularity::Character);
    /// }
    /// ```
    fn delete_backward(&mut self, granularity: DeleteGranularity);

    /// Deletes forwards by the given granularity.
    ///
    /// ```rust
    /// use rui_core::traits::{DeleteGranularity, TextEditor};
    ///
    /// fn delete(editor: &mut dyn TextEditor) {
    ///     editor.delete_forward(DeleteGranularity::Character);
    /// }
    /// ```
    fn delete_forward(&mut self, granularity: DeleteGranularity);

    /// Deletes the byte range around the caret that an IME asks to remove
    /// (`ImeEvent::DeleteSurrounding`). `before` and `after` are UTF-8 byte
    /// counts in the editor's buffer domain, matching the Wayland text-input
    /// protocol; the range is rounded outward to grapheme cluster boundaries
    /// so no cluster is split. The default deletes through the selection.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn imece(editor: &mut dyn TextEditor) {
    ///     editor.delete_surrounding(2, 0);
    /// }
    /// ```
    fn delete_surrounding(&mut self, before: usize, after: usize) {
        let focus = self.selection().focus;
        let len = self.text().len();
        let start = focus.saturating_sub(before).min(len);
        let end = focus.saturating_add(after).min(len);
        self.set_selection(TextSelection::new(start, end));
        self.insert_text("");
    }

    /// Sets or clears the IME preedit text.
    ///
    /// Starting a composition over a selection replaces it; ending the
    /// composition without a commit insert (cancel) leaves the replaced text
    /// removed from the value but recorded as an undo group, so nothing is
    /// lost without an undo possibility. A commit insert directly after the
    /// clear merges into the same undo group.
    ///
    /// ```rust
    /// use rui_core::traits::{Preedit, TextEditor};
    ///
    /// fn composing(editor: &mut dyn TextEditor) {
    ///     editor.set_preedit(Some(Preedit { text: String::from("に"), cursor: Some(3..3) }));
    /// }
    /// ```
    fn set_preedit(&mut self, preedit: Option<Preedit>);

    /// Returns the active IME preedit, if any.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn composing(editor: &dyn TextEditor) -> bool {
    ///     editor.preedit().is_some()
    /// }
    /// ```
    fn preedit(&self) -> Option<&Preedit>;

    /// Undoes the last edit group.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn undo_once(editor: &mut dyn TextEditor) {
    ///     editor.undo();
    /// }
    /// ```
    fn undo(&mut self);

    /// Redoes the last undone edit group.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn redo_once(editor: &mut dyn TextEditor) {
    ///     editor.redo();
    /// }
    /// ```
    fn redo(&mut self);

    /// Selects the whole document.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn select_all(editor: &mut dyn TextEditor) {
    ///     editor.select_all();
    /// }
    /// ```
    fn select_all(&mut self);

    /// Sets the base style used to shape and paint the editor text.
    ///
    /// ```rust
    /// use rui_core::traits::{TextEditor, TextStyle};
    ///
    /// fn restyle(editor: &mut dyn TextEditor, style: TextStyle) {
    ///     editor.set_style(style);
    /// }
    /// ```
    fn set_style(&mut self, style: TextStyle);

    /// Returns the editor's base style.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn font_size(editor: &dyn TextEditor) -> f32 {
    ///     editor.style().font_size
    /// }
    /// ```
    fn style(&self) -> &TextStyle;

    /// Sets the wrap width in logical pixels, or `None` for unlimited width.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn wrap(editor: &mut dyn TextEditor) {
    ///     editor.set_width(Some(240.0));
    /// }
    /// ```
    fn set_width(&mut self, width: Option<f32>);

    /// Returns the wrap width in logical pixels, if limited.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn width(editor: &dyn TextEditor) -> Option<f32> {
    ///     editor.width()
    /// }
    /// ```
    fn width(&self) -> Option<f32>;

    /// Sets the horizontal alignment of the laid-out text.
    ///
    /// Alignment positions glyphs, carets, selection rectangles, hit testing,
    /// and the IME area relative to the wrap width set with [`set_width`](#method.set_width).
    /// Editors without alignment support keep the default no-op.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    /// use rui_style::TextAlign;
    ///
    /// fn center(editor: &mut dyn TextEditor) {
    ///     editor.set_alignment(TextAlign::Center);
    /// }
    /// ```
    fn set_alignment(&mut self, _align: TextAlign) {}

    /// Enables or disables soft line wrapping.
    ///
    /// Single-line fields disable wrapping so text wider than the field stays on
    /// one line and scrolls horizontally. Editors without wrap support keep the
    /// default no-op.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn single_line(editor: &mut dyn TextEditor) {
    ///     editor.set_wrap(false);
    /// }
    /// ```
    fn set_wrap(&mut self, _wrap: bool) {}

    /// Returns the current shaped layout, after the editor has shaped its text.
    ///
    /// ```rust
    /// use rui_core::traits::{TextEditor, TextLayout};
    /// use std::rc::Rc;
    ///
    /// fn layout(editor: &dyn TextEditor) -> Option<Rc<dyn TextLayout>> {
    ///     editor.layout()
    /// }
    /// ```
    fn layout(&self) -> Option<Rc<dyn TextLayout>>;

    /// Measures the size the editor's content would occupy when shaped at
    /// `width`, without changing the editor's own width, style, selection, or
    /// shaped layout.
    ///
    /// `width` follows the [`AvailableSpace::resolve`] convention: `None`
    /// shapes unwrapped (max-content), `Some(0.0)` is the min-content
    /// convention (the longest unbreakable word, without splitting words),
    /// and `Some(value)` shapes at that definite width. The measurement
    /// reflects the editor's current buffer (including an active preedit and
    /// password obscuring) and style.
    ///
    /// Returns `None` when the editor cannot measure without mutating itself,
    /// so the caller falls back to shaping the live editor at `width`.
    /// Editors that override this method must leave every observable state
    /// unchanged and should cache repeated measurements of the same width.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::traits::TextEditor;
    ///
    /// fn min_content(editor: &dyn TextEditor) -> Option<Size> {
    ///     editor.measure(Some(0.0))
    /// }
    /// ```
    fn measure(&self, width: Option<f32>) -> Option<Size> {
        let _ = width;
        None
    }

    /// Returns the currently selected text as an owned string.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn copy(editor: &dyn TextEditor) -> String {
    ///     editor.selected_text()
    /// }
    /// ```
    fn selected_text(&self) -> String;

    /// Selects text at the given point relative to the layout origin.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::traits::{SelectionMode, TextEditor};
    ///
    /// fn click(editor: &mut dyn TextEditor) {
    ///     editor.select_at(Point::new(12.0, 8.0), SelectionMode::Simple);
    /// }
    /// ```
    fn select_at(&mut self, point: Point, mode: SelectionMode);

    /// Sets whether the editor obscures its text, as password fields do.
    ///
    /// Obscuring editors shape a replacement character per character instead of
    /// the real text, so caret and selection geometry match what is painted.
    /// [`text`](Self::text) and [`set_text`](Self::set_text) keep working with
    /// the real text; selection and layout offsets follow the shaped (obscured)
    /// text. Editors without obscuring support keep the default no-op, which
    /// [`is_obscured`](Self::is_obscured) reports as `false`.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn hide(editor: &mut dyn TextEditor) {
    ///     editor.set_obscured(true);
    ///     assert!(editor.is_obscured());
    /// }
    /// ```
    fn set_obscured(&mut self, _obscured: bool) {}

    /// Returns whether the editor obscures its text.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn visible(editor: &dyn TextEditor) -> bool {
    ///     !editor.is_obscured()
    /// }
    /// ```
    fn is_obscured(&self) -> bool {
        false
    }

    /// Returns the scroll offset that keeps the caret visible, in layout-local
    /// logical pixels. The frame pipeline reads this offset when painting the
    /// editor content and when reporting the IME area; the offset lives on the
    /// editor so it travels with the primitive instead of pipeline state.
    /// Editors without scrolling keep the default zero offset.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::traits::TextEditor;
    ///
    /// fn scrolled(editor: &dyn TextEditor) -> bool {
    ///     editor.scroll_offset() != Point::ZERO
    /// }
    /// ```
    fn scroll_offset(&self) -> Point {
        Point::ZERO
    }

    /// Sets the scroll offset reported by [`scroll_offset`](Self::scroll_offset).
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    /// use rui_core::traits::TextEditor;
    ///
    /// fn scroll(editor: &mut dyn TextEditor) {
    ///     editor.set_scroll_offset(Point::new(4.0, 0.0));
    /// }
    /// ```
    fn set_scroll_offset(&mut self, _offset: Point) {}

    /// Closes the open undo group so the next edit starts a new group.
    ///
    /// Primitives call this before edits that must not merge with the previous
    /// group, such as a paste after typing or typing after a pause. Editors
    /// without undo grouping keep the default no-op.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn paste(editor: &mut dyn TextEditor, text: &str) {
    ///     editor.close_undo_group();
    ///     editor.insert_text(text);
    /// }
    /// ```
    fn close_undo_group(&mut self) {}

    /// Sets the maximum text length in characters. Longer inserts are
    /// truncated at grapheme cluster boundaries, so a cluster is never split.
    /// Editors without a limit keep the default no-op.
    ///
    /// ```rust
    /// use rui_core::traits::TextEditor;
    ///
    /// fn limited(editor: &mut dyn TextEditor) {
    ///     editor.set_max_length(Some(280));
    /// }
    /// ```
    fn set_max_length(&mut self, _max: Option<usize>) {}
}

/// Shared handle to a [`TextEditor`] attached to a tree node.
///
/// The frame pipeline borrows the editor while measuring, painting, and
/// building accessibility output; event handlers borrow it mutably to apply
/// edits. Borrows never overlap because event dispatch and frames run
/// sequentially on the UI thread.
///
/// ```rust
/// use std::cell::RefCell;
/// use std::rc::Rc;
/// use rui_core::traits::{EditorHandle, TextEditor};
///
/// fn store(editor: Box<dyn TextEditor>) -> EditorHandle {
///     Rc::new(RefCell::new(editor))
/// }
/// ```
pub type EditorHandle = Rc<RefCell<Box<dyn TextEditor>>>;

/// Factory that vends new [`TextEditor`] instances bound to a text backend.
///
/// A [`UiTree`](crate::tree::UiTree) holds one factory so primitives can
/// create editors while mounting, without access to the [`TextSystem`] that
/// frames borrow mutably. Backends implement the factory over shared interior
/// state (for example a font store behind an `Rc<RefCell<…>>`), so editors and
/// the text system shape with the same fonts.
///
/// ```rust
/// use rui_core::traits::{EditorFactory, TextEditor};
///
/// struct StubFactory;
///
/// impl EditorFactory for StubFactory {
///     fn create_editor(&self) -> Box<dyn TextEditor> {
///         unimplemented!("stub factory")
///     }
/// }
///
/// let factory: &dyn EditorFactory = &StubFactory;
/// let _ = factory;
/// ```
pub trait EditorFactory {
    /// Creates a new, empty editor.
    fn create_editor(&self) -> Box<dyn TextEditor>;
}

/// Granularity of a text selection anchored at a pointer position.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::SelectionMode;
///
/// assert_ne!(SelectionMode::Simple, SelectionMode::Word);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectionMode {
    /// Select the character or drag range at the point.
    Simple,
    /// Select the whole word at the point.
    Word,
    /// Select the whole visual line at the point.
    Line,
}

/// Object-safe window and display handle bundle usable across threads.
///
/// A blanket implementation covers every type that implements
/// `HasWindowHandle + HasDisplayHandle + Send + Sync`, so the platform backend can
/// hand an `Arc<dyn WindowHandle>` to the renderer without any `unsafe` code.
///
/// # Example
///
/// ```rust
/// use std::sync::Arc;
/// use raw_window_handle::{HandleError, HasDisplayHandle, HasWindowHandle};
/// use rui_core::traits::WindowHandle;
///
/// fn accept(handle: Arc<dyn WindowHandle>) -> Arc<dyn WindowHandle> {
///     handle
/// }
/// ```
pub trait WindowHandle: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static {}

impl<T> WindowHandle for T where T: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static {}

/// Window identity and handle a renderer needs to draw one frame.
///
/// The target owns its handle through an `Arc` so the renderer can cache the GPU
/// surface beyond a single frame. The struct carries a `WindowId` for surface
/// bookkeeping and is passed by reference to `Renderer::render`. `transparent`
/// mirrors `WindowOptions::transparent`: renderers choose a non-opaque composite
/// alpha mode for such targets so unpainted pixels show what is behind the
/// window.
///
/// # Example
///
/// ```rust
/// use std::sync::Arc;
/// use raw_window_handle::{HandleError, HasDisplayHandle, HasWindowHandle};
/// use rui_core::geom::Size;
/// use rui_core::traits::{WindowId, WindowTarget};
///
/// struct StubHandle;
/// impl HasWindowHandle for StubHandle {
///     fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
///         Err(HandleError::Unavailable)
///     }
/// }
/// impl HasDisplayHandle for StubHandle {
///     fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
///         Err(HandleError::Unavailable)
///     }
/// }
///
/// let target = WindowTarget::new(
///     WindowId(1),
///     Arc::new(StubHandle),
///     Size::new(640.0, 480.0),
///     1.0,
///     false,
/// );
/// assert_eq!(target.window, WindowId(1));
/// ```
pub struct WindowTarget {
    /// Identifier of the window being rendered.
    pub window: WindowId,
    /// Window and display handles owned by the target.
    pub handle: Arc<dyn WindowHandle>,
    /// Target size in logical pixels.
    pub size: Size,
    /// Device scale factor.
    pub scale: f32,
    /// Whether the window background is transparent.
    pub transparent: bool,
}

impl WindowTarget {
    /// Creates a window target from a window identifier, handle, size, scale,
    /// and the transparency flag of the window options.
    ///
    /// ```rust
    /// use std::sync::Arc;
    /// use raw_window_handle::{HandleError, HasDisplayHandle, HasWindowHandle};
    /// use rui_core::geom::Size;
    /// use rui_core::traits::{WindowId, WindowTarget};
    ///
    /// struct StubHandle;
    /// impl HasWindowHandle for StubHandle {
    ///     fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
    ///         Err(HandleError::Unavailable)
    ///     }
    /// }
    /// impl HasDisplayHandle for StubHandle {
    ///     fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
    ///         Err(HandleError::Unavailable)
    ///     }
    /// }
    ///
    /// let target = WindowTarget::new(
    ///     WindowId(2),
    ///     Arc::new(StubHandle),
    ///     Size::new(100.0, 80.0),
    ///     2.0,
    ///     true,
    /// );
    /// assert_eq!(target.scale, 2.0);
    /// assert!(target.transparent);
    /// ```
    pub fn new(
        window: WindowId,
        handle: Arc<dyn WindowHandle>,
        size: Size,
        scale: f32,
        transparent: bool,
    ) -> Self {
        Self {
            window,
            handle,
            size,
            scale,
            transparent,
        }
    }
}

/// Renderer failure.
///
/// ```rust
/// use rui_core::traits::RenderError;
///
/// let error = RenderError::Unsupported;
/// assert!(!error.to_string().is_empty());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// The window surface was lost or could not be created.
    SurfaceLost,
    /// The GPU device was lost (driver reset, TDR, eGPU removal). The renderer
    /// must be rebuilt before rendering can continue.
    DeviceLost,
    /// GPU allocation failed.
    OutOfMemory,
    /// The requested feature is not supported by this backend.
    Unsupported,
    /// Backend-specific error message.
    Other(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SurfaceLost => f.write_str("window surface lost"),
            Self::DeviceLost => f.write_str("GPU device lost"),
            Self::OutOfMemory => f.write_str("renderer out of memory"),
            Self::Unsupported => f.write_str("rendering operation unsupported"),
            Self::Other(message) => write!(f, "renderer error: {message}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Renderer contract implemented by `rui-render` on top of wgpu.
///
/// `render` draws into a window target; `capture` renders headlessly into an RGBA8
/// image with an explicit logical size and scale factor. Both entry points receive
/// the text system because glyphs are rasterized on demand by the text backend.
/// `window_closed` lets the renderer release the cached surface for a closed window.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Size;
/// use rui_core::scene::Scene;
/// use rui_core::traits::{Renderer, TextSystem};
///
/// fn capture_frame(renderer: &mut dyn Renderer, text: &mut dyn TextSystem) {
///     let _image = renderer.capture(&Scene::new(), Size::new(100.0, 100.0), 1.0, text);
/// }
/// ```
pub trait Renderer {
    /// Renders a scene into a window target, rasterizing glyphs through `text`.
    ///
    /// ```rust
    /// use rui_core::scene::Scene;
    /// use rui_core::traits::{Renderer, TextSystem, WindowTarget};
    ///
    /// fn render(
    ///     renderer: &mut dyn Renderer,
    ///     scene: &Scene,
    ///     target: &WindowTarget,
    ///     text: &mut dyn TextSystem,
    /// ) {
    ///     let _ = renderer.render(scene, target, text);
    /// }
    /// ```
    fn render(
        &mut self,
        scene: &Scene,
        target: &WindowTarget,
        text: &mut dyn TextSystem,
    ) -> Result<(), RenderError>;

    /// Renders a scene offscreen and returns an RGBA8 image.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::scene::Scene;
    /// use rui_core::traits::{Renderer, TextSystem};
    ///
    /// fn capture(renderer: &mut dyn Renderer, text: &mut dyn TextSystem) {
    ///     let _image = renderer.capture(&Scene::new(), Size::new(64.0, 64.0), 2.0, text);
    /// }
    /// ```
    fn capture(
        &mut self,
        scene: &Scene,
        size: Size,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<Image, RenderError>;

    /// Releases cached GPU resources for a window that has been closed.
    ///
    /// ```rust
    /// use rui_core::traits::{Renderer, WindowId};
    ///
    /// fn closed(renderer: &mut dyn Renderer, window: WindowId) {
    ///     renderer.window_closed(window);
    /// }
    /// ```
    fn window_closed(&mut self, window: WindowId);
}

/// Identifier of a platform window.
///
/// ```rust
/// use rui_core::traits::WindowId;
///
/// let id = WindowId(1);
/// assert_eq!(id.0, 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u64);

/// Platform cursor shape.
///
/// ```rust
/// use rui_core::traits::Cursor;
///
/// assert_eq!(Cursor::default(), Cursor::Default);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Cursor {
    /// Platform default arrow.
    #[default]
    Default,
    /// Clickable element.
    Pointer,
    /// Text insertion caret.
    Text,
    /// Crosshair.
    Crosshair,
    /// Move cursor.
    Move,
    /// Action not allowed.
    NotAllowed,
    /// Open hand.
    Grab,
    /// Closed hand.
    Grabbing,
    /// Horizontal resize.
    ResizeHorizontal,
    /// Vertical resize.
    ResizeVertical,
    /// Diagonal resize.
    ResizeNwSe,
    /// Diagonal resize.
    ResizeNeSw,
    /// Busy indicator.
    Wait,
    /// Background busy.
    Progress,
    /// Help cursor.
    Help,
}

/// macOS title bar customization.
///
/// These options are honored only on macOS. Every other platform ignores them
/// and keeps its regular native decorations.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Point;
/// use rui_core::traits::TitleBarOptions;
///
/// let titlebar = TitleBarOptions {
///     hidden_title: true,
///     traffic_light_position: Some(Point::new(12.0, 10.0)),
/// };
/// assert!(titlebar.hidden_title);
/// assert_eq!(titlebar.traffic_light_position, Some(Point::new(12.0, 10.0)));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TitleBarOptions {
    /// Hides the title and draws window content below a transparent title bar.
    ///
    /// Only honored on macOS.
    pub hidden_title: bool,
    /// Places the traffic-light buttons at this logical-pixel offset from the
    /// top-left corner of the window.
    ///
    /// The offset is applied after resize, full-screen, and appearance
    /// changes. Only honored on macOS.
    pub traffic_light_position: Option<Point>,
}

/// Options for creating a platform window.
///
/// ```rust
/// use rui_core::geom::{Point, Size};
/// use rui_core::traits::{TitleBarOptions, WindowOptions};
///
/// let mut options = WindowOptions::new("Demo", Size::new(800.0, 600.0));
/// assert!(options.resizable);
/// options.titlebar = TitleBarOptions {
///     hidden_title: true,
///     traffic_light_position: Some(Point::new(12.0, 10.0)),
/// };
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct WindowOptions {
    /// Window title.
    pub title: String,
    /// Initial inner size in logical pixels.
    pub size: Size,
    /// Optional minimum inner size.
    pub min_size: Option<Size>,
    /// Whether the window can be resized.
    pub resizable: bool,
    /// Whether native decorations are shown.
    pub decorations: bool,
    /// Whether the window background is transparent.
    pub transparent: bool,
    /// Title bar behavior. Honored on macOS; ignored on other platforms.
    pub titlebar: TitleBarOptions,
}

impl WindowOptions {
    /// Creates resizable, decorated window options with the given title and size.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::traits::WindowOptions;
    ///
    /// let options = WindowOptions::new("App", Size::new(640.0, 480.0));
    /// assert_eq!(options.title, "App");
    /// ```
    pub fn new(title: impl Into<String>, size: Size) -> Self {
        Self {
            title: title.into(),
            size,
            min_size: None,
            resizable: true,
            decorations: true,
            transparent: false,
            titlebar: TitleBarOptions::default(),
        }
    }

    /// Replaces the title bar options.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    /// use rui_core::traits::{TitleBarOptions, WindowOptions};
    ///
    /// let options = WindowOptions::new("Demo", Size::new(400.0, 300.0))
    ///     .with_titlebar(TitleBarOptions {
    ///         hidden_title: true,
    ///         ..TitleBarOptions::default()
    ///     });
    /// assert!(options.titlebar.hidden_title);
    /// ```
    pub fn with_titlebar(mut self, titlebar: TitleBarOptions) -> Self {
        self.titlebar = titlebar;
        self
    }
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self::new("rust-ui", Size::new(1024.0, 768.0))
    }
}

/// File extension filter for open and save dialogs.
///
/// ```rust
/// use rui_core::traits::FileFilter;
///
/// let filter = FileFilter { name: String::from("Images"), extensions: vec![String::from("png")] };
/// assert_eq!(filter.extensions.len(), 1);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFilter {
    /// Human-readable filter name.
    pub name: String,
    /// Extensions without leading dots.
    pub extensions: Vec<String>,
}

/// Options for the open-file dialog.
///
/// ```rust
/// use rui_core::traits::OpenDialogOptions;
///
/// let options = OpenDialogOptions::default();
/// assert!(!options.multiple);
/// assert!(!options.select_directories);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenDialogOptions {
    /// Dialog title.
    pub title: String,
    /// Initial directory.
    pub directory: Option<PathBuf>,
    /// Allowed file type filters.
    pub filters: Vec<FileFilter>,
    /// Whether multiple files can be selected.
    pub multiple: bool,
    /// Whether directories instead of files can be selected.
    pub select_directories: bool,
}

/// Options for the save-file dialog.
///
/// ```rust
/// use rui_core::traits::SaveDialogOptions;
///
/// let options = SaveDialogOptions::default();
/// assert!(options.default_name.is_none());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveDialogOptions {
    /// Dialog title.
    pub title: String,
    /// Initial directory.
    pub directory: Option<PathBuf>,
    /// Pre-filled file name.
    pub default_name: Option<String>,
    /// Allowed file type filters.
    pub filters: Vec<FileFilter>,
}

/// One entry of an application menu.
///
/// ```rust
/// use rui_core::traits::MenuEntry;
///
/// let entry = MenuEntry::Item { id: String::from("quit"), label: String::from("Quit"), enabled: true, checked: false, shortcut: None };
/// assert!(matches!(entry, MenuEntry::Item { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    /// Clickable menu item.
    Item {
        /// Stable item identifier reported back to the app.
        id: String,
        /// Visible label.
        label: String,
        /// Whether the item can be activated.
        enabled: bool,
        /// Checked state for toggle items.
        checked: bool,
        /// Accelerator description such as `CmdOrCtrl+Q`.
        shortcut: Option<String>,
    },
    /// Horizontal separator.
    Separator,
    /// Nested submenu.
    Submenu {
        /// Submenu label.
        label: String,
        /// Nested entries.
        items: Vec<MenuEntry>,
    },
}

/// Application menu description.
///
/// ```rust
/// use rui_core::traits::MenuSpec;
///
/// let menu = MenuSpec { items: vec![] };
/// assert!(menu.items.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuSpec {
    /// Top-level menu entries.
    pub items: Vec<MenuEntry>,
}

/// Tray icon and its context menu.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::TraySpec;
///
/// let tray = TraySpec::new("rust-ui", 1, 1, vec![0, 0, 0, 255]);
/// assert_eq!(tray.tooltip, "rust-ui");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TraySpec {
    /// Tooltip shown when hovering the tray icon.
    pub tooltip: String,
    /// Icon width in pixels.
    pub icon_width: u32,
    /// Icon height in pixels.
    pub icon_height: u32,
    /// Row-major RGBA8 icon pixels.
    pub icon_rgba: Vec<u8>,
    /// Context menu opened by the tray icon.
    pub menu: MenuSpec,
}

impl TraySpec {
    /// Creates a tray description from an RGBA8 image.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::TraySpec;
    ///
    /// let tray = TraySpec::new("Status", 2, 1, vec![255; 8]);
    /// assert_eq!(tray.icon_rgba.len(), 8);
    /// ```
    pub fn new(
        tooltip: impl Into<String>,
        icon_width: u32,
        icon_height: u32,
        icon_rgba: Vec<u8>,
    ) -> Self {
        Self {
            tooltip: tooltip.into(),
            icon_width,
            icon_height,
            icon_rgba,
            menu: MenuSpec::default(),
        }
    }
}

/// Operating-system preferences that affect rendering and interaction.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::SystemSettings;
///
/// let settings = SystemSettings::default();
/// assert_eq!(settings.font_scale, 1.0);
/// assert!(!settings.reduced_motion);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemSettings {
    /// Whether the system uses a dark appearance.
    pub dark_mode: bool,
    /// Whether the user requested reduced motion.
    pub reduced_motion: bool,
    /// Multiplier applied to the default 16-pixel root font size.
    pub font_scale: f32,
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            dark_mode: false,
            reduced_motion: false,
            font_scale: 1.0,
        }
    }
}

/// Failure while validating or opening an external URL.
///
/// Only `http` and `https` URLs are accepted. Validation rejects leading
/// whitespace, control characters, embedded whitespace, malformed schemes, and
/// missing hosts before any platform launcher runs.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::UrlError;
///
/// assert_eq!(UrlError::LeadingWhitespace.to_string(), "URL must not start with whitespace");
/// assert_eq!(UrlError::UnsupportedScheme(String::from("file")).to_string(), "unsupported URL scheme `file`: only http and https are allowed");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UrlError {
    /// The URL begins with whitespace.
    LeadingWhitespace,
    /// The URL contains an ASCII or Unicode control character.
    ControlCharacter,
    /// The URL contains whitespace after the first character.
    Whitespace,
    /// The URL has no valid scheme, authority, or host.
    InvalidUrl(String),
    /// The scheme is valid but not `http` or `https`.
    UnsupportedScheme(String),
    /// The platform launcher failed to start or refused the URL.
    Launch(String),
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LeadingWhitespace => f.write_str("URL must not start with whitespace"),
            Self::ControlCharacter => f.write_str("URL must not contain control characters"),
            Self::Whitespace => f.write_str("URL must not contain whitespace"),
            Self::InvalidUrl(message) => write!(f, "invalid URL: {message}"),
            Self::UnsupportedScheme(scheme) => write!(
                f,
                "unsupported URL scheme `{scheme}`: only http and https are allowed"
            ),
            Self::Launch(message) => write!(f, "could not open URL: {message}"),
        }
    }
}

impl std::error::Error for UrlError {}

/// Validates a URL before handing it to the system browser.
///
/// Only absolute `http://` and `https://` URLs with a non-empty host are
/// accepted. Validation runs before any process or shell call and rejects
/// leading or embedded whitespace, control characters, backslashes, quotes,
/// angle brackets, backticks, option-like leading `-`, and every scheme other
/// than `http` and `https`.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{UrlError, validate_open_url};
///
/// assert!(validate_open_url("https://example.com/docs?q=1").is_ok());
/// assert_eq!(validate_open_url(" https://example.com"), Err(UrlError::LeadingWhitespace));
/// assert_eq!(validate_open_url("file:///etc/passwd"), Err(UrlError::UnsupportedScheme(String::from("file"))));
/// assert!(matches!(validate_open_url("javascript:alert(1)"), Err(UrlError::UnsupportedScheme(_))));
/// ```
pub fn validate_open_url(url: &str) -> Result<(), UrlError> {
    if url.is_empty() {
        return Err(UrlError::InvalidUrl(String::from("URL is empty")));
    }
    if url.chars().next().is_some_and(char::is_whitespace) {
        return Err(UrlError::LeadingWhitespace);
    }
    if url.chars().any(char::is_control) {
        return Err(UrlError::ControlCharacter);
    }
    if url.chars().any(char::is_whitespace) {
        return Err(UrlError::Whitespace);
    }
    if url.starts_with('-') {
        return Err(UrlError::InvalidUrl(String::from(
            "URL must not start with '-'",
        )));
    }
    if url.contains('\\') {
        return Err(UrlError::InvalidUrl(String::from(
            "URL must not contain a backslash",
        )));
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return Err(UrlError::InvalidUrl(String::from("missing scheme")));
    };
    let mut bytes = scheme.bytes();
    let valid_scheme = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'));
    if !valid_scheme {
        return Err(UrlError::InvalidUrl(String::from(
            "scheme must start with a letter and contain only letters, digits, '+', '-', or '.'",
        )));
    }
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(UrlError::UnsupportedScheme(scheme.to_ascii_lowercase()));
    }
    if url.contains(['"', '<', '>', '`']) {
        return Err(UrlError::InvalidUrl(String::from(
            "URL contains characters that are not valid in a URL",
        )));
    }
    let Some(authority_and_path) = rest.strip_prefix("//") else {
        return Err(UrlError::InvalidUrl(String::from(
            "expected // after the scheme",
        )));
    };
    let authority_end = authority_and_path
        .find(['/', '?', '#'])
        .unwrap_or(authority_and_path.len());
    let authority = &authority_and_path[..authority_end];
    if authority.is_empty() {
        return Err(UrlError::InvalidUrl(String::from("missing host")));
    }
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if let Some(bracket) = host_port.strip_prefix('[') {
        let Some(end) = bracket.find(']') else {
            return Err(UrlError::InvalidUrl(String::from("unclosed IPv6 host")));
        };
        let after = &bracket[end + 1..];
        if !after.is_empty() && !after.starts_with(':') {
            return Err(UrlError::InvalidUrl(String::from(
                "unexpected characters after IPv6 host",
            )));
        }
        if after.starts_with(':') && !valid_port(&after[1..]) {
            return Err(UrlError::InvalidUrl(String::from("invalid port")));
        }
        &bracket[..end]
    } else {
        let (host, port) = host_port
            .split_once(':')
            .map_or((host_port, None), |(host, port)| (host, Some(port)));
        if let Some(port) = port
            && !valid_port(port)
        {
            return Err(UrlError::InvalidUrl(String::from("invalid port")));
        }
        host
    };
    if host.is_empty() {
        return Err(UrlError::InvalidUrl(String::from("missing host")));
    }
    Ok(())
}

fn valid_port(port: &str) -> bool {
    !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
}

/// Platform backend failure.
///
/// ```rust
/// use rui_core::traits::{PlatformError, UrlError};
///
/// let error = PlatformError::Unsupported(String::from("tray"));
/// assert!(error.to_string().contains("tray"));
/// let url_error = PlatformError::Url(UrlError::LeadingWhitespace);
/// assert!(url_error.to_string().contains("whitespace"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformError {
    /// Clipboard access failed.
    Clipboard(String),
    /// A dialog could not be shown.
    Dialog(String),
    /// Window creation or management failed.
    Window(String),
    /// Menu or tray setup failed.
    Menu(String),
    /// The platform does not support the operation.
    Unsupported(String),
    /// A URL was rejected or could not be opened.
    Url(UrlError),
    /// Other platform error message.
    Other(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clipboard(message) => write!(f, "clipboard error: {message}"),
            Self::Dialog(message) => write!(f, "dialog error: {message}"),
            Self::Window(message) => write!(f, "window error: {message}"),
            Self::Menu(message) => write!(f, "menu error: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported platform operation: {message}"),
            Self::Url(error) => write!(f, "URL error: {error}"),
            Self::Other(message) => write!(f, "platform error: {message}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Window, input-routing, clipboard, dialog, and menu backend.
///
/// Implemented by `rui-platform` using winit, arboard, muda, and accesskit.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{Platform, WindowOptions};
///
/// fn open_window(platform: &mut dyn Platform) {
///     let _ = platform.create_window(WindowOptions::default());
/// }
/// ```
pub trait Platform {
    /// Creates a window and returns its identifier.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowOptions};
    ///
    /// fn open(platform: &mut dyn Platform) {
    ///     let _ = platform.create_window(WindowOptions::default());
    /// }
    /// ```
    fn create_window(&mut self, options: WindowOptions) -> Result<WindowId, PlatformError>;

    /// Requests closing and destroying a window.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn close(platform: &mut dyn Platform, window: WindowId) {
    ///     let _ = platform.close_window(window);
    /// }
    /// ```
    fn close_window(&mut self, id: WindowId) -> Result<(), PlatformError>;

    /// Lists all open windows.
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    ///
    /// fn count(platform: &dyn Platform) -> usize {
    ///     platform.window_ids().len()
    /// }
    /// ```
    fn window_ids(&self) -> Vec<WindowId>;

    /// Returns the inner size of a window in logical pixels.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn size(platform: &dyn Platform, window: WindowId) -> Option<rui_core::geom::Size> {
    ///     platform.window_size(window)
    /// }
    /// ```
    fn window_size(&self, id: WindowId) -> Option<Size>;

    /// Returns the scale factor of a window.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn scale(platform: &dyn Platform, window: WindowId) -> f32 {
    ///     platform.scale_factor(window)
    /// }
    /// ```
    fn scale_factor(&self, id: WindowId) -> f32;

    /// Returns the clipboard handle shared with UI event handlers.
    ///
    /// Backends without a system clipboard return an in-memory clipboard.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::{Clipboard, Platform};
    ///
    /// fn copy(platform: &dyn Platform) {
    ///     platform.clipboard().write("text");
    /// }
    /// ```
    fn clipboard(&self) -> Rc<dyn Clipboard> {
        Rc::new(MemoryClipboard::new())
    }

    /// Writes text to the clipboard.
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    ///
    /// fn copy(platform: &mut dyn Platform) {
    ///     let _ = platform.clipboard_write("text");
    /// }
    /// ```
    fn clipboard_write(&mut self, text: &str) -> Result<(), PlatformError>;

    /// Reads text from the clipboard.
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    ///
    /// fn paste(platform: &mut dyn Platform) -> Option<String> {
    ///     platform.clipboard_read().ok().flatten()
    /// }
    /// ```
    fn clipboard_read(&mut self) -> Result<Option<String>, PlatformError>;

    /// Writes text to the primary selection (X11 and Wayland middle-click paste).
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    ///
    /// fn copy_primary(platform: &mut dyn Platform) {
    ///     let _ = platform.primary_selection_write("text");
    /// }
    /// ```
    fn primary_selection_write(&mut self, text: &str) -> Result<(), PlatformError>;

    /// Reads text from the primary selection.
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    ///
    /// fn paste_primary(platform: &mut dyn Platform) -> Option<String> {
    ///     platform.primary_selection_read().ok().flatten()
    /// }
    /// ```
    fn primary_selection_read(&mut self) -> Result<Option<String>, PlatformError>;

    /// Sets the cursor shape for the given window.
    ///
    /// ```rust
    /// use rui_core::traits::{Cursor, Platform, WindowId};
    ///
    /// fn pointer(platform: &mut dyn Platform, window: WindowId) {
    ///     platform.set_cursor(window, Cursor::Pointer);
    /// }
    /// ```
    fn set_cursor(&mut self, id: WindowId, cursor: Cursor);

    /// Sets the IME candidate area in window-local logical pixels.
    ///
    /// Native IME is enabled only when permission was granted with
    /// `set_ime_allowed`, the window is focused, and `area` is `Some`. The
    /// backend applies the current scale factor when positioning the candidate
    /// window. `None` clears the area and disables native IME. The app may
    /// repeat unchanged values on every frame; the backend owns deduplication
    /// of the effective native allowed/area state, including focus and scale
    /// changes.
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn place_ime(platform: &mut dyn Platform, window: WindowId) {
    ///     platform.set_ime_allowed(window, true);
    ///     platform.set_ime_area(window, Some(Rect::new(10.0, 20.0, 1.0, 18.0)));
    /// }
    /// ```
    fn set_ime_area(&mut self, id: WindowId, area: Option<Rect>);

    /// Sets whether IME input is permitted for the focused text field.
    ///
    /// Permission alone does not enable IME. The window must also be focused
    /// and have a candidate area set with `set_ime_area`. Like `set_ime_area`,
    /// this may be called repeatedly with an unchanged value; the backend
    /// deduplicates it together with the candidate area.
    ///
    /// ```rust
    /// use rui_core::geom::Rect;
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn ime(platform: &mut dyn Platform, window: WindowId) {
    ///     platform.set_ime_allowed(window, true);
    ///     platform.set_ime_area(window, Some(Rect::new(10.0, 20.0, 1.0, 18.0)));
    /// }
    /// ```
    fn set_ime_allowed(&mut self, id: WindowId, allowed: bool);

    /// Identifies the focused editor for native IME composition ownership.
    ///
    /// The app passes the focused editable [`NodeId`]'s raw value, or zero when
    /// no editable editor is focused. The backend applies a changed session
    /// together with the next IME area/allowed sync, restarting an active native
    /// composition instead of moving the old one to another editor.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn select_editor(platform: &mut dyn Platform, window: WindowId) {
    ///     platform.set_ime_session(window, 42);
    /// }
    /// ```
    fn set_ime_session(&mut self, id: WindowId, session: u64);

    /// Publishes an accessibility tree update for a window.
    ///
    /// ```rust
    /// use rui_core::access::AccessUpdate;
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn publish(platform: &mut dyn Platform, window: WindowId, update: AccessUpdate) {
    ///     platform.update_access(window, update);
    /// }
    /// ```
    fn update_access(&mut self, id: WindowId, update: AccessUpdate);

    /// Requests a redraw for the window on the next event-loop turn.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn redraw(platform: &mut dyn Platform, window: WindowId) {
    ///     platform.request_redraw(window);
    /// }
    /// ```
    fn request_redraw(&mut self, id: WindowId);

    /// Shows the open-file dialog without blocking the event loop.
    ///
    /// The platform invokes `callback` with the selected paths, or with `Ok(None)`
    /// when the user cancels. The callback runs on the event-loop thread.
    ///
    /// ```rust
    /// use rui_core::traits::{OpenDialogOptions, Platform};
    ///
    /// fn open(platform: &mut dyn Platform) {
    ///     platform.open_file_dialog(OpenDialogOptions::default(), Box::new(|_result| {}));
    /// }
    /// ```
    fn open_file_dialog(&mut self, options: OpenDialogOptions, callback: OpenDialogCallback);

    /// Shows the save-file dialog without blocking the event loop.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, SaveDialogOptions};
    ///
    /// fn save(platform: &mut dyn Platform) {
    ///     platform.save_file_dialog(SaveDialogOptions::default(), Box::new(|_result| {}));
    /// }
    /// ```
    fn save_file_dialog(&mut self, options: SaveDialogOptions, callback: SaveDialogCallback);

    /// Installs or removes the application menu.
    ///
    /// On macOS the platform's own application menu (About, Services, Hide,
    /// Hide Others, Show All, Quit) is always installed in front of the given
    /// entries, also for `None`; its Quit item asks every window to close
    /// through [`crate::events::WindowEvent::CloseRequested`] instead of
    /// terminating the process.
    ///
    /// ```rust
    /// use rui_core::traits::{MenuSpec, Platform};
    ///
    /// fn install(platform: &mut dyn Platform) {
    ///     let _ = platform.set_menu(Some(MenuSpec::default()));
    /// }
    /// ```
    fn set_menu(&mut self, menu: Option<MenuSpec>) -> Result<(), PlatformError>;

    /// Installs, replaces, or removes the application's tray icon.
    ///
    /// Backends without tray support return [`PlatformError::Unsupported`].
    /// Menu activations are reported through [`AppHandler::menu_event`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, TraySpec};
    ///
    /// fn install(platform: &mut dyn Platform) {
    ///     let tray = TraySpec::new("Status", 1, 1, vec![0, 0, 0, 255]);
    ///     let _ = platform.set_tray(Some(tray));
    /// }
    /// ```
    fn set_tray(&mut self, _tray: Option<TraySpec>) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(String::from("tray icon")))
    }

    /// Returns the current operating-system preferences.
    ///
    /// Backends fill only the values exposed by the operating system; unavailable
    /// values keep their defaults.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    ///
    /// fn settings(platform: &mut dyn Platform) -> f32 {
    ///     platform.system_settings().font_scale
    /// }
    /// ```
    fn system_settings(&mut self) -> SystemSettings {
        SystemSettings::default()
    }

    /// Schedules a wakeup at the given absolute instant.
    ///
    /// Backends retain the earliest scheduled deadline and consume it when it
    /// fires. An app runner re-arms a still-future frame deadline from its
    /// wakeup callback; an already-due deadline is not re-armed.
    ///
    /// ```rust
    /// use std::time::{Duration, Instant};
    /// use rui_core::traits::Platform;
    ///
    /// fn wake(platform: &mut dyn Platform) {
    ///     platform.schedule_wakeup(Instant::now() + Duration::from_millis(16));
    /// }
    /// ```
    fn schedule_wakeup(&mut self, deadline: Instant);

    /// Returns a thread-safe waker that wakes the event loop from other threads.
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    /// use std::task::Waker;
    ///
    /// fn waker(platform: &dyn Platform) -> Waker {
    ///     platform.waker()
    /// }
    /// ```
    fn waker(&self) -> Waker;

    /// Opens an `http` or `https` URL in the platform's default browser.
    ///
    /// The URL is validated first (see [`validate_open_url`]); every other
    /// scheme, leading whitespace, control characters, and malformed URLs are
    /// rejected with [`PlatformError::Url`]. The backend starts the system
    /// mechanism with the URL as a single argument and never passes it through
    /// a shell. The default implementation validates the URL and returns
    /// [`PlatformError::Unsupported`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::Platform;
    ///
    /// fn open(platform: &mut dyn Platform) {
    ///     let _ = platform.open_url("https://example.com");
    /// }
    /// ```
    fn open_url(&mut self, url: &str) -> Result<(), PlatformError> {
        validate_open_url(url).map_err(PlatformError::Url)?;
        Err(PlatformError::Unsupported(String::from(
            "opening URLs in a browser",
        )))
    }

    /// Returns whether the window is currently maximized.
    ///
    /// Backends without a maximized state report `false`.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn maximized(platform: &dyn Platform, window: WindowId) -> bool {
    ///     platform.window_maximized(window)
    /// }
    /// ```
    fn window_maximized(&self, id: WindowId) -> bool {
        let _ = id;
        false
    }

    /// Returns whether nothing of the window can be seen, because it is
    /// hidden, minimized, or completely covered.
    ///
    /// The app presents real changes and finite transitions at a throttled
    /// cadence, but infinite animations and caret blink request no hidden
    /// frame. The backend requests a redraw as soon as the window shows again.
    /// Backends that cannot tell report `false`.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowId};
    ///
    /// fn occluded(platform: &dyn Platform, window: WindowId) -> bool {
    ///     platform.window_occluded(window)
    /// }
    /// ```
    fn window_occluded(&self, id: WindowId) -> bool {
        let _ = id;
        false
    }

    /// Executes a window management command for the given window.
    ///
    /// ```rust
    /// use rui_core::traits::{Platform, WindowCommand, WindowId};
    ///
    /// fn title(platform: &mut dyn Platform, window: WindowId) {
    ///     platform.window_command(window, WindowCommand::SetTitle(String::from("Demo")));
    /// }
    /// ```
    fn window_command(&mut self, id: WindowId, command: WindowCommand);
}

/// Callback invoked when an open-file dialog finishes.
///
/// Receives the selected paths, or `Ok(None)` when the user cancels.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::OpenDialogCallback;
///
/// let callback: OpenDialogCallback = Box::new(|result| {
///     let _ = result;
/// });
/// let _ = callback;
/// ```
pub type OpenDialogCallback =
    Box<dyn FnOnce(Result<Option<Vec<PathBuf>>, PlatformError>) + 'static>;

/// Callback invoked when a save-file dialog finishes.
///
/// Receives the chosen path, or `Ok(None)` when the user cancels.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::SaveDialogCallback;
///
/// let callback: SaveDialogCallback = Box::new(|result| {
///     let _ = result;
/// });
/// let _ = callback;
/// ```
pub type SaveDialogCallback = Box<dyn FnOnce(Result<Option<PathBuf>, PlatformError>) + 'static>;

/// Edge from which an interactive window resize starts.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::ResizeEdge;
///
/// assert_ne!(ResizeEdge::TopLeft, ResizeEdge::BottomRight);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResizeEdge {
    /// Top edge.
    Top,
    /// Top-right corner.
    TopRight,
    /// Right edge.
    Right,
    /// Bottom-right corner.
    BottomRight,
    /// Bottom edge.
    Bottom,
    /// Bottom-left corner.
    BottomLeft,
    /// Left edge.
    Left,
    /// Top-left corner.
    TopLeft,
}

/// Window management command issued by UI elements or the app.
///
/// `Close` follows the same path as the native close button: the platform
/// reports [`crate::events::WindowEvent::CloseRequested`] to
/// [`AppHandler::event`] and only closes the window when the app calls
/// [`Platform::close_window`].
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{ResizeEdge, WindowCommand};
///
/// let command = WindowCommand::SetTitle(String::from("Settings"));
/// assert!(matches!(command, WindowCommand::SetTitle(_)));
/// let resize = WindowCommand::Resize(ResizeEdge::BottomRight);
/// assert!(matches!(resize, WindowCommand::Resize(ResizeEdge::BottomRight)));
/// assert_ne!(WindowCommand::ToggleMaximize, WindowCommand::Close);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    /// Starts an interactive window move drag.
    StartDrag,
    /// Starts an interactive resize drag from the given edge or corner.
    Resize(ResizeEdge),
    /// Minimizes the window.
    Minimize,
    /// Maximizes the window, or restores it when it is already maximized.
    ToggleMaximize,
    /// Requests closing the window through [`crate::events::WindowEvent::CloseRequested`].
    Close,
    /// Replaces the window title.
    SetTitle(String),
    /// Draws the native window frame in the given color scheme, or in the
    /// scheme of the system for `None`.
    ///
    /// [`UiTree::set_color_scheme`](crate::tree::UiTree::set_color_scheme)
    /// queues it, so the title bar matches the content.
    SetColorScheme(Option<ColorScheme>),
    /// Opens a validated `http` or `https` URL in the default browser.
    ///
    /// Prefer [`EventCtx::open_url`](crate::events::EventCtx::open_url) or
    /// [`TreeHandle::open_url`](crate::tree::TreeHandle::open_url), which
    /// validate the URL at once. Platform backends validate the URL again.
    OpenUrl(String),
    /// Performs the platform's title bar double-click action.
    ///
    /// On macOS this follows the system setting for double-clicking the title
    /// bar (maximize, minimize, or nothing); other platforms toggle maximize.
    TitleBarDoubleClick,
}

/// Largest clipboard image in bytes of RGBA8 pixels (128 MiB).
///
/// The limit leaves room for a full 8K screenshot. Backends drop larger images
/// instead of handing them to the app.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::MAX_CLIPBOARD_IMAGE_BYTES;
///
/// assert!(7680 * 4320 * 4 <= MAX_CLIPBOARD_IMAGE_BYTES);
/// ```
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 128 * 1024 * 1024;

/// Returns whether an image may pass through the clipboard.
///
/// The image needs at least one pixel, a buffer of exactly
/// `width * height * 4` bytes, and at most [`MAX_CLIPBOARD_IMAGE_BYTES`].
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_core::traits::is_clipboard_image;
///
/// assert!(is_clipboard_image(&Image::new(1, 1, vec![0; 4])));
/// assert!(!is_clipboard_image(&Image::new(2, 2, vec![0; 4])));
/// assert!(!is_clipboard_image(&Image::new(0, 0, Vec::new())));
/// ```
pub fn is_clipboard_image(image: &Image) -> bool {
    let expected = u64::from(image.width)
        .checked_mul(u64::from(image.height))
        .and_then(|pixels| pixels.checked_mul(4));
    expected.is_some_and(|expected| {
        expected > 0
            && expected <= MAX_CLIPBOARD_IMAGE_BYTES as u64
            && expected == image.data.len() as u64
    })
}

/// Clipboard access shared by event handlers without a platform reference.
///
/// Covers the regular clipboard with text, images, and copied files, and the
/// text of the primary selection used by X11 and Wayland middle-click paste.
/// The default implementation used by `UiTree` is `MemoryClipboard` so tests
/// run without an operating-system clipboard.
///
/// The image and file methods do nothing by default, so a text-only
/// implementation stays valid.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::Clipboard;
///
/// fn copy(clipboard: &dyn Clipboard, text: &str) {
///     clipboard.write(text);
///     let _ = clipboard.read();
/// }
/// ```
pub trait Clipboard {
    /// Reads text from the clipboard.
    ///
    /// ```rust
    /// use rui_core::traits::Clipboard;
    ///
    /// fn paste(clipboard: &dyn Clipboard) -> Option<String> {
    ///     clipboard.read()
    /// }
    /// ```
    fn read(&self) -> Option<String>;

    /// Writes text to the clipboard.
    ///
    /// ```rust
    /// use rui_core::traits::Clipboard;
    ///
    /// fn copy(clipboard: &dyn Clipboard, text: &str) {
    ///     clipboard.write(text);
    /// }
    /// ```
    fn write(&self, text: &str);

    /// Reads text from the primary selection.
    ///
    /// ```rust
    /// use rui_core::traits::Clipboard;
    ///
    /// fn paste_primary(clipboard: &dyn Clipboard) -> Option<String> {
    ///     clipboard.read_primary()
    /// }
    /// ```
    fn read_primary(&self) -> Option<String>;

    /// Writes text to the primary selection.
    ///
    /// ```rust
    /// use rui_core::traits::Clipboard;
    ///
    /// fn copy_primary(clipboard: &dyn Clipboard, text: &str) {
    ///     clipboard.write_primary(text);
    /// }
    /// ```
    fn write_primary(&self, text: &str);

    /// Reads an image from the clipboard as straight-alpha RGBA8 pixels.
    ///
    /// Returns `None` when the clipboard holds no image, when the image is
    /// malformed or larger than [`MAX_CLIPBOARD_IMAGE_BYTES`], and when the
    /// implementation does not support images, which is the default.
    ///
    /// ```rust
    /// use rui_core::traits::Clipboard;
    ///
    /// fn pasted_size(clipboard: &dyn Clipboard) -> Option<(u32, u32)> {
    ///     clipboard.read_image().map(|image| (image.width, image.height))
    /// }
    /// ```
    fn read_image(&self) -> Option<Image> {
        None
    }

    /// Replaces the clipboard content with an image.
    ///
    /// Images rejected by [`is_clipboard_image`] leave the clipboard unchanged.
    /// The default does nothing.
    ///
    /// ```rust
    /// use rui_core::scene::Image;
    /// use rui_core::traits::Clipboard;
    ///
    /// fn copy_pixel(clipboard: &dyn Clipboard) {
    ///     clipboard.write_image(&Image::new(1, 1, vec![255, 0, 0, 255]));
    /// }
    /// ```
    fn write_image(&self, _image: &Image) {}

    /// Reads the absolute paths of files copied in a file manager.
    ///
    /// Returns an empty list when the clipboard holds no files and when the
    /// implementation does not support files, which is the default. The paths
    /// come from another application and may not exist.
    ///
    /// ```rust
    /// use rui_core::traits::Clipboard;
    ///
    /// fn pasted_files(clipboard: &dyn Clipboard) -> usize {
    ///     clipboard.read_files().len()
    /// }
    /// ```
    fn read_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// In-memory `Clipboard` used as the default for `UiTree`.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{Clipboard, MemoryClipboard};
///
/// let clipboard = MemoryClipboard::new();
/// clipboard.write("copied");
/// assert_eq!(clipboard.read().as_deref(), Some("copied"));
/// clipboard.write_primary("selected");
/// assert_eq!(clipboard.read_primary().as_deref(), Some("selected"));
/// ```
#[derive(Default)]
pub struct MemoryClipboard {
    clipboard: RefCell<Option<String>>,
    image: RefCell<Option<Image>>,
    files: RefCell<Vec<PathBuf>>,
    primary: RefCell<Option<String>>,
}

impl MemoryClipboard {
    /// Creates an empty memory clipboard.
    ///
    /// ```rust
    /// use rui_core::traits::{Clipboard, MemoryClipboard};
    ///
    /// let clipboard = MemoryClipboard::new();
    /// assert_eq!(clipboard.read(), None);
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the clipboard with the content another application could have
    /// copied, which may offer several formats at once. The primary selection
    /// is kept.
    ///
    /// ```rust
    /// use rui_core::traits::{Clipboard, MemoryClipboard};
    /// use std::path::PathBuf;
    ///
    /// let clipboard = MemoryClipboard::new();
    /// let files = vec![PathBuf::from("/tmp/notes.txt")];
    /// clipboard.set_content(Some(String::from("notes.txt")), None, files.clone());
    /// assert_eq!(clipboard.read().as_deref(), Some("notes.txt"));
    /// assert_eq!(clipboard.read_files(), files);
    /// ```
    pub fn set_content(&self, text: Option<String>, image: Option<Image>, files: Vec<PathBuf>) {
        *self.clipboard.borrow_mut() = text;
        *self.image.borrow_mut() = image.filter(is_clipboard_image);
        *self.files.borrow_mut() = files;
    }
}

impl Clipboard for MemoryClipboard {
    fn read(&self) -> Option<String> {
        self.clipboard.borrow().clone()
    }

    fn write(&self, text: &str) {
        self.set_content(Some(text.to_string()), None, Vec::new());
    }

    fn read_primary(&self) -> Option<String> {
        self.primary.borrow().clone()
    }

    fn write_primary(&self, text: &str) {
        *self.primary.borrow_mut() = Some(text.to_string());
    }

    fn read_image(&self) -> Option<Image> {
        self.image.borrow().clone()
    }

    fn write_image(&self, image: &Image) {
        if is_clipboard_image(image) {
            self.set_content(None, Some(image.clone()), Vec::new());
        }
    }

    fn read_files(&self) -> Vec<PathBuf> {
        self.files.borrow().clone()
    }
}

/// Contract between the event loop and the application.
///
/// The platform backend owns the event loop and calls these methods on the app
/// handler. Every callback receives `&mut dyn Platform` so the app can create
/// windows, issue window commands, or start dialogs without owning the backend.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessAction;
/// use rui_core::events::InputEvent;
/// use rui_core::traits::{AppHandler, Platform, WindowId, WindowTarget};
/// use rui_core::tree::NodeId;
///
/// struct App;
///
/// impl AppHandler for App {
///     fn ready(&mut self, _platform: &mut dyn Platform) {}
///     fn event(&mut self, _platform: &mut dyn Platform, _window: WindowId, _event: InputEvent) {}
///     fn redraw(&mut self, _platform: &mut dyn Platform, _target: &WindowTarget) {}
///     fn wakeup(&mut self, _platform: &mut dyn Platform) {}
///     fn menu_event(&mut self, _platform: &mut dyn Platform, _id: &str) {}
///     fn access_action(
///         &mut self,
///         _platform: &mut dyn Platform,
///         _window: WindowId,
///         _node: NodeId,
///         _action: AccessAction,
///     ) {
///     }
/// }
///
/// fn accepts(_app: &mut dyn AppHandler) {}
/// accepts(&mut App);
/// ```
pub trait AppHandler {
    /// Called once after the event loop has started and the platform is ready.
    ///
    /// ```rust
    /// use rui_core::traits::{AppHandler, Platform};
    ///
    /// fn start(platform: &mut dyn Platform, app: &mut dyn AppHandler) {
    ///     app.ready(platform);
    /// }
    /// ```
    fn ready(&mut self, platform: &mut dyn Platform);

    /// Called for every platform-neutral input event of a window.
    ///
    /// A close request from the native close button or
    /// [`WindowCommand::Close`] arrives as
    /// [`crate::events::WindowEvent::CloseRequested`] and leaves the window
    /// open; the app decides whether to call [`Platform::close_window`]. A
    /// window that could not be created is reported as
    /// [`crate::events::WindowEvent::CreateFailed`] on its id.
    ///
    /// ```rust
    /// use rui_core::events::InputEvent;
    /// use rui_core::traits::{AppHandler, Platform, WindowId};
    ///
    /// fn dispatch(
    ///     app: &mut dyn AppHandler,
    ///     platform: &mut dyn Platform,
    ///     window: WindowId,
    ///     event: InputEvent,
    /// ) {
    ///     app.event(platform, window, event);
    /// }
    /// ```
    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent);

    /// Called when a window needs a new frame.
    ///
    /// ```rust
    /// use rui_core::traits::{AppHandler, Platform, WindowTarget};
    ///
    /// fn draw(app: &mut dyn AppHandler, platform: &mut dyn Platform, target: &WindowTarget) {
    ///     app.redraw(platform, target);
    /// }
    /// ```
    fn redraw(&mut self, platform: &mut dyn Platform, target: &WindowTarget);

    /// Called when another thread or a timer woke the event loop.
    ///
    /// ```rust
    /// use rui_core::traits::{AppHandler, Platform};
    ///
    /// fn wake(app: &mut dyn AppHandler, platform: &mut dyn Platform) {
    ///     app.wakeup(platform);
    /// }
    /// ```
    fn wakeup(&mut self, platform: &mut dyn Platform);

    /// Called when a menu item with the given identifier was activated.
    ///
    /// ```rust
    /// use rui_core::traits::{AppHandler, Platform};
    ///
    /// fn menu(app: &mut dyn AppHandler, platform: &mut dyn Platform) {
    ///     app.menu_event(platform, "quit");
    /// }
    /// ```
    fn menu_event(&mut self, platform: &mut dyn Platform, id: &str);

    /// Called when an assistive technology triggered an accessibility action.
    ///
    /// ```rust
    /// use rui_core::access::AccessAction;
    /// use rui_core::traits::{AppHandler, Platform, WindowId};
    /// use rui_core::tree::NodeId;
    ///
    /// fn activate(
    ///     app: &mut dyn AppHandler,
    ///     platform: &mut dyn Platform,
    ///     window: WindowId,
    ///     node: NodeId,
    /// ) {
    ///     app.access_action(platform, window, node, AccessAction::Click);
    /// }
    /// ```
    fn access_action(
        &mut self,
        platform: &mut dyn Platform,
        window: WindowId,
        node: NodeId,
        action: AccessAction,
    );
}
