//! Glyph rasterization.
//!
//! Outlines are drawn with skrifa and filled with tiny-skia using grayscale
//! antialiasing. Colored glyphs are rendered from COLR paint graphs or from
//! embedded bitmap strikes (PNG, BGRA, and coverage masks). Grayscale output
//! is an 8-bit coverage mask in row-major order. Color output is straight-alpha
//! RGBA8 in row-major order, matching the atlas and shader contract.
//!
//! Synthetic bold adds a horizontally shifted copy of the glyph outline.
//! Palette index `0xFFFF` requests the COLR foreground color, which the text
//! contract cannot pass, so it is rendered as opaque black multiplied by the
//! paint alpha.
//!
//! # Example
//!
//! ```rust
//! use rui_core::traits::{
//!     GlyphRasterRequest, ParagraphStyle, TextSpan, TextStyle, TextSystem,
//! };
//! use rui_style::Rgba;
//! use rui_text::ParleyTextSystem;
//!
//! let mut text = ParleyTextSystem::without_system_fonts();
//! let spans = [TextSpan::new("A", TextStyle::new(24.0, Rgba::BLACK))];
//! let layout = text
//!     .layout(&spans, &ParagraphStyle::default(), None, 1.0)
//!     .unwrap();
//! let glyph_run = &layout.glyph_runs()[0];
//! let glyph = glyph_run.glyphs.first().unwrap();
//! let request = GlyphRasterRequest {
//!     font: glyph_run.font,
//!     size_px: glyph_run.font_size,
//!     glyph_id: glyph.glyph_id,
//!     subpixel_x: 0.0,
//!     synthetic_oblique: None,
//!     variations: &[],
//! };
//! let bitmap = text.rasterize_glyph(&request).unwrap();
//! assert!(bitmap.width > 0);
//! assert_eq!(bitmap.data.len(), (bitmap.width * bitmap.height) as usize);
//! ```

use crate::fonts::FontInstance;
use rui_core::traits::{GlyphBitmap, GlyphFormat, GlyphRasterRequest};
use skrifa::bitmap::{BitmapData, BitmapGlyph, Origin};
use skrifa::color::{
    Brush, ColorPainter, ColorStop, CompositeMode, Extend, Transform as ColorTransform,
};
use skrifa::instance::{Location, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::BoundingBox;
use skrifa::setting::VariationSetting;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, IntSize, LinearGradient, Mask, Paint,
    Path, PathBuilder, Pixmap, PixmapPaint, RadialGradient, Rect, Shader, SpreadMode,
    SweepGradient, Transform,
};

/// Largest bitmap edge accepted from rasterization.
const MAX_BITMAP_DIMENSION: u32 = 4096;

/// CPAL index requesting the COLR foreground color.
///
/// The text contract carries no foreground paint color, so this index is
/// rendered as black multiplied by the paint alpha.
const FOREGROUND_PALETTE_INDEX: u16 = 0xFFFF;

/// Rasterizes one glyph into a grayscale coverage mask or a color bitmap.
pub(crate) fn rasterize(
    instance: &FontInstance,
    request: &GlyphRasterRequest<'_>,
) -> Option<GlyphBitmap> {
    if !request.size_px.is_finite() || request.size_px <= 0.0 {
        return None;
    }
    if !request.subpixel_x.is_finite() {
        return None;
    }
    if request
        .synthetic_oblique
        .is_some_and(|angle| !angle.is_finite())
    {
        return None;
    }

    let font_ref = FontRef::from_index(instance.data.data.data(), instance.data.index).ok()?;
    let location = if request.variations.is_empty() {
        stored_location(&instance.coords)
    } else {
        let settings: Vec<VariationSetting> = request
            .variations
            .iter()
            .filter(|(_, value)| value.is_finite())
            .map(|(tag, value)| {
                let bytes = tag.to_be_bytes();
                VariationSetting::new(Tag::new(&bytes), *value)
            })
            .collect();
        font_ref.axes().location(settings)
    };
    let glyph_id = GlyphId::new(request.glyph_id);
    let upem = font_ref.metrics(Size::unscaled(), &location).units_per_em;
    if upem == 0 {
        return None;
    }
    let upem = f32::from(upem);
    let outline_advance = font_ref
        .glyph_metrics(Size::new(request.size_px), &location)
        .advance_width(glyph_id);
    let subpixel = quantize_subpixel(request.subpixel_x);
    let oblique = request.synthetic_oblique.or(instance.skew).unwrap_or(0.0);
    let base_ctm = base_transform(request.size_px, upem, subpixel, oblique);
    let embolden_px = if instance.embolden {
        request.size_px / 24.0
    } else {
        0.0
    };

    if font_ref.color_glyphs().get(glyph_id).is_some()
        && let Some(bitmap) = rasterize_color(
            &font_ref,
            &location,
            glyph_id,
            base_ctm,
            outline_advance.unwrap_or(0.0),
        )
    {
        return Some(bitmap);
    }

    if let Some(bitmap) =
        rasterize_bitmap(&font_ref, glyph_id, request.size_px, upem, outline_advance)
    {
        return Some(bitmap);
    }

    let advance = outline_advance?;
    rasterize_outline(
        &font_ref,
        &location,
        glyph_id,
        base_ctm,
        advance,
        embolden_px,
    )
}

/// Builds a variation location from stored normalized coordinates.
fn stored_location(coords: &[i16]) -> Location {
    let mut location = Location::new(coords.len());
    for (coord, bits) in location.coords_mut().iter_mut().zip(coords) {
        *coord = NormalizedCoord::from_bits(*bits);
    }
    location
}

/// Quantizes a horizontal subpixel offset to quarter pixels.
fn quantize_subpixel(subpixel_x: f32) -> f32 {
    (subpixel_x.rem_euclid(1.0) * 4.0).round().rem_euclid(4.0) * 0.25
}

/// Builds the transform from font design units to device pixels.
fn base_transform(size_px: f32, upem: f32, subpixel: f32, oblique_deg: f32) -> Transform {
    let scale = size_px / upem;
    let skew = oblique_deg.to_radians().tan();
    let skew = if skew.is_finite() { skew } else { 0.0 };
    Transform::from_row(scale, 0.0, skew * scale, -scale, subpixel, 0.0)
}

/// Returns the tight bounds of a path, falling back to control bounds.
fn tight_bounds(path: &Path) -> Option<Rect> {
    let bounds = path.compute_tight_bounds().unwrap_or_else(|| path.bounds());
    if !bounds.left().is_finite()
        || !bounds.top().is_finite()
        || !bounds.right().is_finite()
        || !bounds.bottom().is_finite()
        || bounds.width() <= 0.0
        || bounds.height() <= 0.0
    {
        return None;
    }
    Some(bounds)
}

/// Converts floating-point bounds to integer bitmap extents.
fn integer_bounds(bounds: Rect) -> Option<(i32, i32, u32, u32)> {
    let left = bounds.left().floor();
    let top = bounds.top().floor();
    let right = bounds.right().ceil();
    let bottom = bounds.bottom().ceil();
    if !left.is_finite() || !top.is_finite() || !right.is_finite() || !bottom.is_finite() {
        return None;
    }
    let min = i32::MIN as f32;
    let max = i32::MAX as f32;
    if left < min || top < min || right > max || bottom > max {
        return None;
    }
    let width = right - left;
    let height = bottom - top;
    if width < 0.0
        || height < 0.0
        || width > MAX_BITMAP_DIMENSION as f32
        || height > MAX_BITMAP_DIMENSION as f32
    {
        return None;
    }
    Some((left as i32, top as i32, width as u32, height as u32))
}

/// Creates an empty glyph bitmap carrying only the advance width.
fn empty_bitmap(advance: f32, format: GlyphFormat) -> GlyphBitmap {
    GlyphBitmap {
        width: 0,
        height: 0,
        left: 0,
        top: 0,
        advance,
        format,
        data: Vec::new(),
    }
}

/// Pen collecting outline commands into a tiny-skia path in design units.
struct PathPen {
    /// Path under construction.
    builder: PathBuilder,
}

impl OutlinePen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.builder.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.builder.line_to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.builder.quad_to(cx0, cy0, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.builder.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

/// Builds the outline path of a glyph in font design units.
fn glyph_path<'a>(font: &FontRef<'a>, glyph_id: GlyphId, location: &'a Location) -> Option<Path> {
    let glyph = font.outline_glyphs().get(glyph_id)?;
    let mut pen = PathPen {
        builder: PathBuilder::new(),
    };
    glyph
        .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
        .ok()?;
    pen.builder.finish()
}

/// Rasterizes a scalable glyph outline into an 8-bit coverage mask.
fn rasterize_outline<'a>(
    font: &FontRef<'a>,
    location: &'a Location,
    glyph_id: GlyphId,
    ctm: Transform,
    advance: f32,
    embolden_px: f32,
) -> Option<GlyphBitmap> {
    let Some(outline) = font.outline_glyphs().get(glyph_id) else {
        return Some(empty_bitmap(advance, GlyphFormat::Grayscale));
    };
    let mut pen = PathPen {
        builder: PathBuilder::new(),
    };
    if outline
        .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
        .is_err()
    {
        return None;
    }
    let Some(path) = pen.builder.finish() else {
        return Some(empty_bitmap(advance, GlyphFormat::Grayscale));
    };
    let shifted_ctm = ctm.post_translate(embolden_px, 0.0);
    let transformed = path.clone().transform(ctm)?;
    let mut bounds = match tight_bounds(&transformed) {
        Some(bounds) => bounds,
        None => return Some(empty_bitmap(advance, GlyphFormat::Grayscale)),
    };
    let shifted = if embolden_px > 0.0 {
        let shifted_path = path.clone().transform(shifted_ctm);
        if let Some(shifted_bounds) = shifted_path.as_ref().and_then(tight_bounds) {
            bounds = union_rect(bounds, shifted_bounds);
        }
        shifted_path
    } else {
        None
    };
    let (left, top, width, height) = integer_bounds(bounds)?;
    if width == 0 || height == 0 {
        return Some(empty_bitmap(advance, GlyphFormat::Grayscale));
    }
    let mut mask = Mask::new(width, height)?;
    let local_ctm = ctm.post_translate(-left as f32, -top as f32);
    mask.fill_path(&path, FillRule::Winding, true, local_ctm);
    if shifted.is_some() {
        mask.fill_path(
            &path,
            FillRule::Winding,
            true,
            shifted_ctm.post_translate(-left as f32, -top as f32),
        );
    }
    Some(GlyphBitmap {
        width,
        height,
        left,
        top,
        advance,
        format: GlyphFormat::Grayscale,
        data: mask.take(),
    })
}

/// Converts a skrifa affine transform to a tiny-skia transform.
fn to_tiny_transform(transform: ColorTransform) -> Transform {
    Transform::from_row(
        transform.xx,
        transform.yx,
        transform.xy,
        transform.yy,
        transform.dx,
        transform.dy,
    )
}

/// Collects the device-space bounds painted by a COLR glyph.
struct BoundsCollector<'a> {
    /// Font being painted.
    font: FontRef<'a>,
    /// Normalized variation location.
    location: &'a Location,
    /// Current transformation matrix in device pixels.
    ctm: Transform,
    /// Saved matrices for push/pop transform.
    ctm_stack: Vec<Transform>,
    /// Union of all visited path bounds.
    bounds: Option<Rect>,
}

impl BoundsCollector<'_> {
    /// Transforms a design-unit path by the current matrix and unions its bounds.
    fn add_path(&mut self, path: &Path) {
        let Some(transformed) = path.clone().transform(self.ctm) else {
            return;
        };
        let Some(bounds) = tight_bounds(&transformed) else {
            return;
        };
        self.bounds = Some(match self.bounds {
            Some(current) => union_rect(current, bounds),
            None => bounds,
        });
    }
}

impl ColorPainter for BoundsCollector<'_> {
    fn push_transform(&mut self, transform: ColorTransform) {
        self.ctm_stack.push(self.ctm);
        self.ctm = self.ctm.pre_concat(to_tiny_transform(transform));
    }

    fn pop_transform(&mut self) {
        if let Some(previous) = self.ctm_stack.pop() {
            self.ctm = previous;
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        if let Some(path) = glyph_path(&self.font, glyph_id, self.location) {
            self.add_path(&path);
        }
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        if let Some(path) = clip_box_path(clip_box) {
            self.add_path(&path);
        }
    }

    fn pop_clip(&mut self) {}

    fn fill(&mut self, _brush: Brush<'_>) {}

    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

/// Returns the union of two bounding rectangles.
fn union_rect(a: Rect, b: Rect) -> Rect {
    Rect::from_ltrb(
        a.left().min(b.left()),
        a.top().min(b.top()),
        a.right().max(b.right()),
        a.bottom().max(b.bottom()),
    )
    .unwrap_or(a)
}

/// Builds a rectangle path in design units from a clip box.
fn clip_box_path(clip_box: BoundingBox<f32>) -> Option<Path> {
    let left = clip_box.x_min.min(clip_box.x_max);
    let right = clip_box.x_min.max(clip_box.x_max);
    let top = clip_box.y_min.min(clip_box.y_max);
    let bottom = clip_box.y_min.max(clip_box.y_max);
    let rect = Rect::from_ltrb(left, top, right, bottom)?;
    Some(PathBuilder::from_rect(rect))
}

/// Multiplies two coverage values.
fn multiply_alpha(a: u8, b: u8) -> u8 {
    (((u32::from(a) * u32::from(b)) + 127) / 255) as u8
}

/// Draws a COLR paint graph into a premultiplied RGBA pixmap.
struct RenderPainter<'a> {
    /// Font being painted.
    font: FontRef<'a>,
    /// Normalized variation location.
    location: &'a Location,
    /// Resolved RGBA palette entries.
    palette: Vec<[u8; 4]>,
    /// Current transformation matrix from design units to bitmap pixels.
    ctm: Transform,
    /// Saved matrices for push/pop transform.
    ctm_stack: Vec<Transform>,
    /// Current device-space clip mask.
    clip: Option<Mask>,
    /// Saved clip masks for push/pop clip.
    clip_stack: Vec<Option<Mask>>,
    /// Parent pixmaps and composite modes for pushed layers.
    layer_stack: Vec<Option<(Pixmap, CompositeMode)>>,
    /// Destination pixels of the current layer.
    pixmap: Pixmap,
}

impl RenderPainter<'_> {
    /// Converts a palette entry and additional alpha to a tiny-skia color.
    fn resolve_color(&self, palette_index: u16, alpha: f32) -> Option<Color> {
        let alpha = alpha.clamp(0.0, 1.0);
        if palette_index == FOREGROUND_PALETTE_INDEX {
            let alpha = (255.0 * alpha).round() as u8;
            return Some(Color::from_rgba8(0, 0, 0, alpha));
        }
        let [r, g, b, a] = *self.palette.get(usize::from(palette_index))?;
        let alpha = (f32::from(a) * alpha).round() as u8;
        Some(Color::from_rgba8(r, g, b, alpha))
    }

    /// Converts skrifa gradient stops into tiny-skia stops.
    fn gradient_stops(&self, stops: &[ColorStop]) -> Vec<GradientStop> {
        stops
            .iter()
            .filter_map(|stop| {
                let color = self.resolve_color(stop.palette_index, stop.alpha)?;
                Some(GradientStop::new(stop.offset, color))
            })
            .collect()
    }

    /// Converts a paint brush into a tiny-skia shader in device coordinates.
    fn shader(&self, brush: Brush<'_>) -> Option<Shader<'static>> {
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => {
                let color = self.resolve_color(palette_index, alpha)?;
                Some(Shader::SolidColor(color))
            }
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                if color_stops.is_empty() {
                    return None;
                }
                let stops = self.gradient_stops(color_stops);
                if stops.is_empty() {
                    return None;
                }
                LinearGradient::new(
                    tiny_skia::Point::from_xy(p0.x, p0.y),
                    tiny_skia::Point::from_xy(p1.x, p1.y),
                    stops,
                    map_extend(extend),
                    self.ctm,
                )
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                if color_stops.is_empty() {
                    return None;
                }
                let stops = self.gradient_stops(color_stops);
                if stops.is_empty() {
                    return None;
                }
                RadialGradient::new(
                    tiny_skia::Point::from_xy(c0.x, c0.y),
                    r0.max(0.0),
                    tiny_skia::Point::from_xy(c1.x, c1.y),
                    r1.max(0.0),
                    stops,
                    map_extend(extend),
                    self.ctm,
                )
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => {
                if color_stops.is_empty() || !start_angle.is_finite() || !end_angle.is_finite() {
                    return None;
                }
                let stops = self.gradient_stops(color_stops);
                if stops.is_empty() {
                    return None;
                }
                let start = start_angle.clamp(0.0, 360.0);
                let end = end_angle.clamp(start, 360.0);
                SweepGradient::new(
                    tiny_skia::Point::from_xy(c0.x, c0.y),
                    start,
                    end,
                    stops,
                    map_extend(extend),
                    self.ctm,
                )
            }
        }
    }

    /// Pushes a new device-space clip path intersected with the current clip.
    fn push_clip_path(&mut self, path: Option<Path>) {
        let Some(mut mask) = Mask::new(self.pixmap.width(), self.pixmap.height()) else {
            return;
        };
        if let Some(path) = path {
            mask.fill_path(&path, FillRule::Winding, true, self.ctm);
        }
        if let Some(parent) = self.clip.as_ref() {
            for (dst, src) in mask.data_mut().iter_mut().zip(parent.data()) {
                *dst = multiply_alpha(*dst, *src);
            }
        }
        let previous = self.clip.take();
        self.clip_stack.push(previous);
        self.clip = Some(mask);
    }
}

impl ColorPainter for RenderPainter<'_> {
    fn push_transform(&mut self, transform: ColorTransform) {
        self.ctm_stack.push(self.ctm);
        self.ctm = self.ctm.pre_concat(to_tiny_transform(transform));
    }

    fn pop_transform(&mut self) {
        if let Some(previous) = self.ctm_stack.pop() {
            self.ctm = previous;
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let path = glyph_path(&self.font, glyph_id, self.location);
        self.push_clip_path(path);
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        self.push_clip_path(clip_box_path(clip_box));
    }

    fn pop_clip(&mut self) {
        if let Some(previous) = self.clip_stack.pop() {
            self.clip = previous;
        }
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let Some(shader) = self.shader(brush) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let rect = Rect::from_xywh(
            0.0,
            0.0,
            self.pixmap.width() as f32,
            self.pixmap.height() as f32,
        );
        let Some(rect) = rect else {
            return;
        };
        self.pixmap
            .fill_rect(rect, &paint, Transform::identity(), self.clip.as_ref());
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        let Some(child) = Pixmap::new(self.pixmap.width(), self.pixmap.height()) else {
            self.layer_stack.push(None);
            return;
        };
        let parent = std::mem::replace(&mut self.pixmap, child);
        self.layer_stack.push(Some((parent, composite_mode)));
    }

    fn pop_layer(&mut self) {
        let Some(entry) = self.layer_stack.pop() else {
            return;
        };
        let Some((parent, composite_mode)) = entry else {
            return;
        };
        let child = std::mem::replace(&mut self.pixmap, parent);
        let paint = PixmapPaint {
            opacity: 1.0,
            blend_mode: map_composite(composite_mode),
            quality: FilterQuality::Bilinear,
        };
        self.pixmap.draw_pixmap(
            0,
            0,
            child.as_ref(),
            &paint,
            Transform::identity(),
            self.clip.as_ref(),
        );
    }
}

/// Maps a COLR composite mode to a tiny-skia blend mode.
fn map_composite(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::SrcOver => BlendMode::SourceOver,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        CompositeMode::Unknown => BlendMode::SourceOver,
    }
}

/// Maps a skrifa gradient extend mode to tiny-skia.
fn map_extend(extend: Extend) -> SpreadMode {
    match extend {
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
        Extend::Pad | Extend::Unknown => SpreadMode::Pad,
    }
}

/// Rasterizes a COLR glyph into a premultiplied RGBA bitmap.
fn rasterize_color<'a>(
    font: &FontRef<'a>,
    location: &'a Location,
    glyph_id: GlyphId,
    base_ctm: Transform,
    advance: f32,
) -> Option<GlyphBitmap> {
    let color_glyph = font.color_glyphs().get(glyph_id)?;
    let mut collector = BoundsCollector {
        font: font.clone(),
        location,
        ctm: base_ctm,
        ctm_stack: Vec::new(),
        bounds: None,
    };
    color_glyph.paint(location, &mut collector).ok()?;
    let bounds = collector.bounds?;
    let (left, top, width, height) = integer_bounds(bounds)?;
    if width == 0 || height == 0 {
        return Some(empty_bitmap(advance, GlyphFormat::Color));
    }
    let palette: Vec<[u8; 4]> = font
        .color_palettes()
        .get(0)
        .map(|palette| {
            palette
                .colors()
                .iter()
                .map(|color| [color.red(), color.green(), color.blue(), color.alpha()])
                .collect()
        })
        .unwrap_or_default();
    let pixmap = Pixmap::new(width, height)?;
    let render_ctm = base_ctm.post_translate(-left as f32, -top as f32);
    let mut painter = RenderPainter {
        font: font.clone(),
        location,
        palette,
        ctm: render_ctm,
        ctm_stack: Vec::new(),
        clip: None,
        clip_stack: Vec::new(),
        layer_stack: Vec::new(),
        pixmap,
    };
    color_glyph.paint(location, &mut painter).ok()?;
    let mut data = painter.pixmap.take();
    premultiplied_to_straight(&mut data);
    Some(GlyphBitmap {
        width,
        height,
        left,
        top,
        advance,
        format: GlyphFormat::Color,
        data,
    })
}

/// Rasterizes an embedded bitmap strike glyph into a grayscale or color bitmap.
fn rasterize_bitmap(
    font: &FontRef<'_>,
    glyph_id: GlyphId,
    size_px: f32,
    upem: f32,
    outline_advance: Option<f32>,
) -> Option<GlyphBitmap> {
    let BitmapGlyph {
        data,
        bearing_x,
        bearing_y,
        inner_bearing_x,
        inner_bearing_y,
        ppem_x,
        ppem_y,
        advance,
        width,
        height,
        placement_origin,
    } = font
        .bitmap_strikes()
        .glyph_for_size(Size::new(size_px), glyph_id)?;

    let sx = if ppem_x > 0.0 { size_px / ppem_x } else { 1.0 };
    let sy = if ppem_y > 0.0 { size_px / ppem_y } else { 1.0 };
    let advance = outline_advance.unwrap_or_else(|| advance.unwrap_or(0.0) * sx);
    if width == 0 || height == 0 {
        let format = match data {
            BitmapData::Mask(_) => GlyphFormat::Grayscale,
            BitmapData::Bgra(_) | BitmapData::Png(_) => GlyphFormat::Color,
        };
        return Some(empty_bitmap(advance, format));
    }
    let dst_width = (width as f32 * sx).round();
    let dst_height = (height as f32 * sy).round();
    if !dst_width.is_finite()
        || !dst_height.is_finite()
        || dst_width < 1.0
        || dst_height < 1.0
        || dst_width > MAX_BITMAP_DIMENSION as f32
        || dst_height > MAX_BITMAP_DIMENSION as f32
    {
        return None;
    }
    let dst_width = dst_width as u32;
    let dst_height = dst_height as u32;
    let units_scale = size_px / upem;
    let left = bearing_x * units_scale + inner_bearing_x * sx;
    let top = match placement_origin {
        Origin::TopLeft => -(bearing_y * units_scale + inner_bearing_y * sy),
        Origin::BottomLeft => -(bearing_y * units_scale + inner_bearing_y * sy + dst_height as f32),
    };
    if !left.is_finite() || !top.is_finite() {
        return None;
    }
    let left = left.round();
    let top = top.round();
    if left < i32::MIN as f32
        || left > i32::MAX as f32
        || top < i32::MIN as f32
        || top > i32::MAX as f32
    {
        return None;
    }
    let left = left as i32;
    let top = top as i32;

    match data {
        BitmapData::Png(bytes) => {
            let source = Pixmap::decode_png(bytes).ok()?;
            let pixmap = scale_pixmap(&source, dst_width, dst_height)?;
            let mut data = pixmap.take();
            premultiplied_to_straight(&mut data);
            Some(GlyphBitmap {
                width: dst_width,
                height: dst_height,
                left,
                top,
                advance,
                format: GlyphFormat::Color,
                data,
            })
        }
        BitmapData::Bgra(bytes) => {
            let expected = usize::try_from(width)
                .ok()?
                .checked_mul(usize::try_from(height).ok()?)?
                .checked_mul(4)?;
            if bytes.len() < expected {
                return None;
            }
            let mut rgba = Vec::with_capacity(expected);
            for pixel in bytes[..expected].as_chunks::<4>().0 {
                rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
            }
            let source = Pixmap::from_vec(rgba, IntSize::from_wh(width, height)?)?;
            let pixmap = scale_pixmap(&source, dst_width, dst_height)?;
            let mut data = pixmap.take();
            premultiplied_to_straight(&mut data);
            Some(GlyphBitmap {
                width: dst_width,
                height: dst_height,
                left,
                top,
                advance,
                format: GlyphFormat::Color,
                data,
            })
        }
        BitmapData::Mask(mask) => {
            let alpha = mask.decode(width, height).ok()?;
            let data = if width == dst_width && height == dst_height {
                alpha
            } else {
                scale_mask(&alpha, width, height, dst_width, dst_height)?
            };
            Some(GlyphBitmap {
                width: dst_width,
                height: dst_height,
                left,
                top,
                advance,
                format: GlyphFormat::Grayscale,
                data,
            })
        }
    }
}

/// Converts premultiplied RGBA8 pixels to straight alpha in place.
fn premultiplied_to_straight(data: &mut [u8]) {
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = pixel[3];
        if alpha == 0 {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 0;
        } else if alpha != 255 {
            let alpha_f = f64::from(alpha);
            for channel in &mut pixel[..3] {
                let value = (f64::from(*channel) * 255.0 / alpha_f + 0.5).min(255.0);
                *channel = value as u8;
            }
        }
    }
}

/// Scales a premultiplied RGBA pixmap with bilinear filtering.
fn scale_pixmap(source: &Pixmap, width: u32, height: u32) -> Option<Pixmap> {
    if source.width() == width && source.height() == height {
        return Some(source.clone());
    }
    if source.width() == 0 || source.height() == 0 {
        return None;
    }
    let mut dest = Pixmap::new(width, height)?;
    let sx = width as f32 / source.width() as f32;
    let sy = height as f32 / source.height() as f32;
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::Source,
        quality: FilterQuality::Bilinear,
    };
    dest.draw_pixmap(
        0,
        0,
        source.as_ref(),
        &paint,
        Transform::from_scale(sx, sy),
        None,
    );
    Some(dest)
}

/// Scales a coverage mask with bilinear filtering through an intermediate pixmap.
fn scale_mask(
    alpha: &[u8],
    source_width: u32,
    source_height: u32,
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    let mut rgba = Vec::with_capacity(alpha.len() * 4);
    for &coverage in alpha {
        rgba.extend_from_slice(&[coverage, coverage, coverage, coverage]);
    }
    let source = Pixmap::from_vec(rgba, IntSize::from_wh(source_width, source_height)?)?;
    let scaled = scale_pixmap(&source, width, height)?;
    Some(
        scaled
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_painter<'a>(
        font: FontRef<'a>,
        location: &'a Location,
        palette: Vec<[u8; 4]>,
        width: u32,
        height: u32,
    ) -> RenderPainter<'a> {
        RenderPainter {
            font,
            location,
            palette,
            ctm: Transform::identity(),
            ctm_stack: Vec::new(),
            clip: None,
            clip_stack: Vec::new(),
            layer_stack: Vec::new(),
            pixmap: Pixmap::new(width, height).expect("test pixmap"),
        }
    }

    #[test]
    fn premultiplied_pixels_convert_to_straight_alpha() {
        let mut data = [
            64, 32, 16, 128, 200, 100, 50, 255, 10, 20, 30, 0, 1, 2, 3, 1,
        ];
        premultiplied_to_straight(&mut data);
        assert_eq!(&data[0..4], &[128, 64, 32, 128]);
        assert_eq!(&data[4..8], &[200, 100, 50, 255]);
        assert_eq!(&data[8..12], &[0, 0, 0, 0]);
        assert_eq!(&data[12..16], &[255, 255, 255, 1]);
    }

    #[test]
    fn foreground_palette_index_fills_black_with_paint_alpha() {
        let font = FontRef::from_index(include_bytes!("../assets/TwemojiMozilla.ttf"), 0)
            .expect("bundled Twemoji font");
        let location = Location::new(0);
        let mut painter = test_painter(font, &location, Vec::new(), 2, 2);
        assert_eq!(
            painter.resolve_color(FOREGROUND_PALETTE_INDEX, 0.5),
            Some(Color::from_rgba8(0, 0, 0, 128))
        );
        assert_eq!(
            painter.resolve_color(FOREGROUND_PALETTE_INDEX, 1.0),
            Some(Color::from_rgba8(0, 0, 0, 255))
        );
        assert_eq!(painter.resolve_color(0, 1.0), None);
        painter.fill(Brush::Solid {
            palette_index: FOREGROUND_PALETTE_INDEX,
            alpha: 0.5,
        });
        for pixel in painter.pixmap.data().as_chunks::<4>().0 {
            assert_eq!(&pixel[..3], &[0, 0, 0]);
            assert!(
                (i32::from(pixel[3]) - 128).abs() <= 1,
                "foreground alpha must match paint alpha, got {}",
                pixel[3]
            );
        }
    }

    #[test]
    fn palette_colors_scale_alpha_and_reject_out_of_range() {
        let font = FontRef::from_index(include_bytes!("../assets/TwemojiMozilla.ttf"), 0)
            .expect("bundled Twemoji font");
        let location = Location::new(0);
        let painter = test_painter(font, &location, vec![[10, 20, 30, 255]], 1, 1);
        assert_eq!(
            painter.resolve_color(0, 0.5),
            Some(Color::from_rgba8(10, 20, 30, 128))
        );
        assert_eq!(painter.resolve_color(7, 1.0), None);
    }

    #[test]
    fn layers_composite_with_mapped_blend_modes() {
        let font = FontRef::from_index(include_bytes!("../assets/TwemojiMozilla.ttf"), 0)
            .expect("bundled Twemoji font");
        let location = Location::new(0);
        let mut painter = test_painter(
            font,
            &location,
            vec![[255, 0, 0, 255], [0, 255, 0, 255]],
            4,
            2,
        );
        painter.fill(Brush::Solid {
            palette_index: 0,
            alpha: 1.0,
        });
        assert!(
            painter
                .pixmap
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [255, 0, 0, 255])
        );
        painter.push_layer(CompositeMode::SrcIn);
        assert_eq!(painter.layer_stack.len(), 1);
        painter.push_clip_box(BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 2.0,
            y_max: 2.0,
        });
        painter.fill(Brush::Solid {
            palette_index: 1,
            alpha: 1.0,
        });
        painter.pop_clip();
        painter.pop_layer();
        assert!(painter.layer_stack.is_empty());
        let data = painter.pixmap.data().as_chunks::<4>().0;
        assert_eq!(data[0], [0, 255, 0, 255]);
        assert_eq!(data[1], [0, 255, 0, 255]);
        assert_eq!(data[2], [0, 0, 0, 0]);
        assert_eq!(data[3], [0, 0, 0, 0]);
        assert_eq!(data[4], [0, 255, 0, 255]);
        assert_eq!(data[7], [0, 0, 0, 0]);

        painter.push_layer(CompositeMode::SrcOver);
        painter.push_clip_box(BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 1.0,
            y_max: 2.0,
        });
        painter.fill(Brush::Solid {
            palette_index: 0,
            alpha: 1.0,
        });
        painter.pop_clip();
        painter.pop_layer();
        let data = painter.pixmap.data().as_chunks::<4>().0;
        assert_eq!(data[0], [255, 0, 0, 255]);
        assert_eq!(data[1], [0, 255, 0, 255]);
    }

    #[test]
    fn composite_modes_map_to_tiny_skia_blend_modes() {
        assert_eq!(map_composite(CompositeMode::SrcIn), BlendMode::SourceIn);
        assert_eq!(
            map_composite(CompositeMode::DestOut),
            BlendMode::DestinationOut
        );
        assert_eq!(map_composite(CompositeMode::Plus), BlendMode::Plus);
        assert_eq!(map_composite(CompositeMode::Multiply), BlendMode::Multiply);
        assert_eq!(map_composite(CompositeMode::HslHue), BlendMode::Hue);
        assert_eq!(
            map_composite(CompositeMode::HslSaturation),
            BlendMode::Saturation
        );
        assert_eq!(map_composite(CompositeMode::HslColor), BlendMode::Color);
        assert_eq!(
            map_composite(CompositeMode::HslLuminosity),
            BlendMode::Luminosity
        );
        assert_eq!(map_composite(CompositeMode::Unknown), BlendMode::SourceOver);
    }
}
