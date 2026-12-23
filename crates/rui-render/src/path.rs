//! Vector path rasterization via tiny-skia with a CPU-side cache.
//!
//! [`PathPrimitive`](rui_core::scene::PathPrimitive) commands are converted to a `tiny-skia` path, rasterized
//! into an RGBA8 pixmap at the target scale, and cached by content hash. The
//! resulting bitmap is uploaded as a regular image texture and drawn through
//! the image pipeline.
//!
//! # Cache key
//!
//! The cache key hashes the path commands relative to the floored padding
//! bounds origin, quantized to a sixteenth of a physical pixel, plus the fill
//! brush, stroke, scale, and bitmap size. The absolute position contributes
//! nothing, so translating a path by whole pixels reuses the cached bitmap and
//! subpixel drift below the quantization step does not rasterize anew.
//! Bitmaps whose padded bounds exceed `MAX_PATH_DIMENSION` are cropped to the
//! visible region plus one pixel of margin and clamped to the maximum
//! dimension, so memory stays bounded; the crop window is part of the key, so
//! such a path rasterizes anew when the visible region moves relative to it.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rui_core::geom::Point;
use rui_core::scene::Image;
use rui_core::scene::{Brush, LineCap, LineJoin, PathCommand, PathPrimitive, Stroke};
use rui_style::Rgba;
use tiny_skia::{
    Color, FillRule, LineCap as SkiaLineCap, LineJoin as SkiaLineJoin, Paint, Path, PathBuilder,
    Pixmap, Point as SkiaPoint, SpreadMode, Stroke as SkiaStroke, Transform,
};

use crate::frame_cache::FrameCache;

/// Maximum dimension of a rasterized path bitmap.
const MAX_PATH_DIMENSION: u32 = 4096;

/// Miter limit of stroked paths, matching the tiny-skia stroke.
const PATH_MITER_LIMIT: f32 = 4.0;

/// Subpixel grid of the cache key in physical pixels: hashed positions are
/// quantized to `1 / SUBPIXEL_GRID`, so the bitmap is reused within half a
/// grid step of subpixel drift.
const SUBPIXEL_GRID: f32 = 16.0;

/// Memory for bitmaps of paths that are not on screen.
const PATH_CACHE_BYTES: usize = 32 << 20;

/// Bookkeeping of one cached bitmap, which bounds the number of tiny ones.
const PATH_ENTRY_BYTES: usize = 512;

/// Cache entry for a rasterized path.
pub(crate) struct PathCacheEntry {
    /// Rasterized RGBA8 bitmap (straight alpha), shared for texture upload.
    pub image: Arc<Image>,
}

/// CPU-side cache of rasterized path bitmaps.
pub(crate) struct PathCache {
    entries: FrameCache<u64, PathCacheEntry>,
}

impl Default for PathCache {
    fn default() -> Self {
        Self {
            entries: FrameCache::new(PATH_CACHE_BYTES),
        }
    }
}

impl PathCache {
    /// Returns the entry for `key` and marks it as drawn in `frame`.
    pub(crate) fn get(&mut self, key: u64, frame: u64) -> Option<&PathCacheEntry> {
        self.entries.get(&key, frame)
    }

    /// Stores a rasterized path drawn in `frame`.
    pub(crate) fn insert(&mut self, key: u64, entry: PathCacheEntry, frame: u64) {
        let bytes = entry.image.data.len() + PATH_ENTRY_BYTES;
        self.entries.insert(key, entry, bytes, frame);
    }

    /// Reduces the cache to its budget, keeping everything drawn since `frame`.
    pub(crate) fn evict_before(&mut self, frame: u64) {
        self.entries.evict_before(frame);
    }
}

/// Raster plan of a path primitive: where the bitmap is drawn, how large it
/// is, and the cache key of its content.
pub(crate) struct PathRasterPlan {
    /// Cache key of the origin-relative, quantized content.
    pub key: u64,
    /// Logical x offset where the bitmap is drawn.
    pub origin_x: f32,
    /// Logical y offset where the bitmap is drawn.
    pub origin_y: f32,
    /// Bitmap width in physical pixels.
    pub width: u32,
    /// Bitmap height in physical pixels.
    pub height: u32,
    /// Bitmap origin in path pixel space (commands times `scale`).
    origin_px: (f32, f32),
    scale: f32,
}

/// Bounds over all points of the path commands, or `None` when the path has
/// no points or a non-finite coordinate.
pub(crate) fn command_bounds(commands: &[PathCommand]) -> Option<[f32; 4]> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for command in commands {
        let points: &[Point] = match command {
            PathCommand::MoveTo(p) => std::slice::from_ref(p),
            PathCommand::LineTo(p) => std::slice::from_ref(p),
            PathCommand::QuadTo(c, p) => &[*c, *p],
            PathCommand::CubicTo(c0, c1, p) => &[*c0, *c1, *p],
            PathCommand::Close => &[],
        };
        for point in points {
            min_x = min_x.min(point.x);
            min_y = min_y.min(point.y);
            max_x = max_x.max(point.x);
            max_y = max_y.max(point.y);
        }
    }
    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some([min_x, min_y, max_x, max_y])
    } else {
        None
    }
}

/// Padding a stroke adds around the path bounds, in the units of the stroke
/// width.
///
/// Covers the worst case of every cap and join: a miter join reaches half the
/// width times the miter limit past the vertex, and a square cap reaches half
/// the width times sqrt(2) diagonally past the endpoint.
pub(crate) fn stroke_pad(stroke: &Stroke) -> f32 {
    let half = stroke.width.max(0.0) * 0.5;
    let join = match stroke.line_join {
        LineJoin::Miter => half * PATH_MITER_LIMIT,
        LineJoin::Round | LineJoin::Bevel => half,
    };
    let cap = match stroke.line_cap {
        LineCap::Square => half * std::f32::consts::SQRT_2,
        LineCap::Butt | LineCap::Round => half,
    };
    join.max(cap)
}

/// Adds `pad` to every side of `bounds` and returns `None` when the padded
/// bounds are empty.
///
/// The padding is added before the emptiness check so that a lone horizontal
/// or vertical line with a stroke still has bounds.
pub(crate) fn pad_bounds(bounds: [f32; 4], pad: f32) -> Option<[f32; 4]> {
    let padded = [
        bounds[0] - pad,
        bounds[1] - pad,
        bounds[2] + pad,
        bounds[3] + pad,
    ];
    if padded[2] > padded[0] && padded[3] > padded[1] {
        Some(padded)
    } else {
        None
    }
}

/// Quantizes `value` to the nearest multiple of `1 / SUBPIXEL_GRID`.
fn quantize_subpixel(value: f32) -> f32 {
    let quantized = (value * SUBPIXEL_GRID).round() / SUBPIXEL_GRID;
    // Normalize -0.0 so equal positions hash equally.
    if quantized == 0.0 { 0.0 } else { quantized }
}

/// Anchors the span `[min, max]` at the floored minimum and returns the
/// origin and the width in pixels.
fn anchor_span(min: f32, max: f32) -> (f32, u32) {
    let origin = min.floor();
    let width = ((max - origin).ceil() as u32).max(1);
    (origin, width)
}

/// Plans the rasterization of a path primitive.
///
/// The bitmap is anchored at the floored padded bounds origin, so translating
/// the path by whole pixels leaves the content and the cache key unchanged.
/// A path whose padded bounds exceed `MAX_PATH_DIMENSION` is cropped to
/// `visible` (in path pixel space, that is commands times `scale`) plus one
/// pixel of margin and clamped to the maximum dimension, so memory stays
/// bounded; the crop window is part of the key.
///
/// Returns `None` when the path is empty, has no fill and no stroke, has a
/// non-finite coordinate, or lies completely outside `visible` when cropping
/// applies.
pub(crate) fn plan_path_raster(
    primitive: &PathPrimitive,
    scale: f32,
    visible: [f32; 4],
) -> Option<PathRasterPlan> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    if primitive.commands.is_empty() {
        return None;
    }
    if primitive.fill.is_none() && primitive.stroke.is_none() {
        return None;
    }

    let raw = command_bounds(&primitive.commands)?;
    // One physical pixel of margin for antialiasing on every side.
    let pad = primitive
        .stroke
        .as_ref()
        .map(|stroke| stroke_pad(stroke) * scale)
        .unwrap_or(0.0)
        + 1.0;
    let [left, top, right, bottom] = pad_bounds(
        [
            raw[0] * scale,
            raw[1] * scale,
            raw[2] * scale,
            raw[3] * scale,
        ],
        pad,
    )?;
    if !left.is_finite() || !top.is_finite() || !right.is_finite() || !bottom.is_finite() {
        return None;
    }

    let (full_x, full_width) = anchor_span(left, right);
    let (full_y, full_height) = anchor_span(top, bottom);
    let (origin_px, width, height) =
        if full_width <= MAX_PATH_DIMENSION && full_height <= MAX_PATH_DIMENSION {
            ((full_x, full_y), full_width, full_height)
        } else {
            // Crop to the visible region plus one pixel of margin so the ink at
            // the crop edge keeps its antialiasing, and clamp to the maximum
            // dimension so memory stays bounded. Content past the clamp is not
            // rasterized; this only matters when the visible region itself
            // exceeds the maximum dimension.
            let crop_left = left.max(visible[0] - 1.0);
            let crop_top = top.max(visible[1] - 1.0);
            let crop_right = right
                .min(visible[2] + 1.0)
                .min(crop_left + MAX_PATH_DIMENSION as f32);
            let crop_bottom = bottom
                .min(visible[3] + 1.0)
                .min(crop_top + MAX_PATH_DIMENSION as f32);
            if crop_right <= crop_left || crop_bottom <= crop_top {
                return None;
            }
            let (origin_x, width) = anchor_span(crop_left, crop_right);
            let (origin_y, height) = anchor_span(crop_top, crop_bottom);
            (
                (origin_x, origin_y),
                width.min(MAX_PATH_DIMENSION),
                height.min(MAX_PATH_DIMENSION),
            )
        };

    let mut hasher = DefaultHasher::new();
    scale.to_bits().hash(&mut hasher);
    width.hash(&mut hasher);
    height.hash(&mut hasher);
    for command in &primitive.commands {
        hash_path_command(command, origin_px, scale, &mut hasher);
    }
    hash_brush(&primitive.fill, origin_px, scale, &mut hasher);
    match &primitive.stroke {
        Some(stroke) => hash_stroke(stroke, &mut hasher),
        None => 0u8.hash(&mut hasher),
    }

    Some(PathRasterPlan {
        key: hasher.finish(),
        origin_x: origin_px.0 / scale,
        origin_y: origin_px.1 / scale,
        width,
        height,
        origin_px,
        scale,
    })
}

fn hash_path_command(
    command: &PathCommand,
    origin: (f32, f32),
    scale: f32,
    hasher: &mut DefaultHasher,
) {
    match command {
        PathCommand::MoveTo(p) => {
            0u8.hash(hasher);
            hash_point(p, origin, scale, hasher);
        }
        PathCommand::LineTo(p) => {
            1u8.hash(hasher);
            hash_point(p, origin, scale, hasher);
        }
        PathCommand::QuadTo(c, p) => {
            2u8.hash(hasher);
            hash_point(c, origin, scale, hasher);
            hash_point(p, origin, scale, hasher);
        }
        PathCommand::CubicTo(c0, c1, p) => {
            3u8.hash(hasher);
            hash_point(c0, origin, scale, hasher);
            hash_point(c1, origin, scale, hasher);
            hash_point(p, origin, scale, hasher);
        }
        PathCommand::Close => {
            4u8.hash(hasher);
        }
    }
}

/// Hashes the point relative to the bitmap origin, quantized to the subpixel
/// grid, so whole-pixel translations and small subpixel drift keep the key.
fn hash_point(point: &Point, origin: (f32, f32), scale: f32, hasher: &mut DefaultHasher) {
    quantize_subpixel(point.x * scale - origin.0)
        .to_bits()
        .hash(hasher);
    quantize_subpixel(point.y * scale - origin.1)
        .to_bits()
        .hash(hasher);
}

fn hash_brush(brush: &Option<Brush>, origin: (f32, f32), scale: f32, hasher: &mut DefaultHasher) {
    match brush {
        None => 0u8.hash(hasher),
        Some(Brush::Solid(color)) => {
            1u8.hash(hasher);
            hash_rgba(color, hasher);
        }
        Some(Brush::LinearGradient(gradient)) => {
            2u8.hash(hasher);
            hash_point(&gradient.start, origin, scale, hasher);
            hash_point(&gradient.end, origin, scale, hasher);
            for stop in &gradient.stops {
                stop.offset.to_bits().hash(hasher);
                hash_rgba(&stop.color, hasher);
            }
        }
    }
}

fn hash_rgba(color: &Rgba, hasher: &mut DefaultHasher) {
    color.r.to_bits().hash(hasher);
    color.g.to_bits().hash(hasher);
    color.b.to_bits().hash(hasher);
    color.a.to_bits().hash(hasher);
}

fn hash_stroke(stroke: &Stroke, hasher: &mut DefaultHasher) {
    1u8.hash(hasher);
    stroke.width.to_bits().hash(hasher);
    hash_rgba(&stroke.color, hasher);
    (stroke.line_cap as u8).hash(hasher);
    (stroke.line_join as u8).hash(hasher);
}

/// Builds a `tiny-skia` path from scene path commands, scaled by `scale` and
/// translated by `-origin` (in path pixel space).
fn build_tiny_skia_path(commands: &[PathCommand], scale: f32, origin: (f32, f32)) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for command in commands {
        match command {
            PathCommand::MoveTo(p) => {
                builder.move_to(p.x * scale - origin.0, p.y * scale - origin.1);
            }
            PathCommand::LineTo(p) => {
                builder.line_to(p.x * scale - origin.0, p.y * scale - origin.1);
            }
            PathCommand::QuadTo(c, p) => {
                builder.quad_to(
                    c.x * scale - origin.0,
                    c.y * scale - origin.1,
                    p.x * scale - origin.0,
                    p.y * scale - origin.1,
                );
            }
            PathCommand::CubicTo(c0, c1, p) => {
                builder.cubic_to(
                    c0.x * scale - origin.0,
                    c0.y * scale - origin.1,
                    c1.x * scale - origin.0,
                    c1.y * scale - origin.1,
                    p.x * scale - origin.0,
                    p.y * scale - origin.1,
                );
            }
            PathCommand::Close => {
                builder.close();
            }
        }
    }
    builder.finish()
}

/// Converts a scene brush to a tiny-skia paint, scaled by `scale` and
/// translated by `-origin` (in path pixel space).
fn brush_to_paint(brush: &Brush, scale: f32, origin: (f32, f32)) -> Paint<'static> {
    let mut paint = Paint::default();
    match brush {
        Brush::Solid(color) => {
            paint.set_color(rgba_to_color(color));
        }
        Brush::LinearGradient(gradient) => {
            let start = SkiaPoint::from_xy(
                gradient.start.x * scale - origin.0,
                gradient.start.y * scale - origin.1,
            );
            let end = SkiaPoint::from_xy(
                gradient.end.x * scale - origin.0,
                gradient.end.y * scale - origin.1,
            );
            let stops: Vec<tiny_skia::GradientStop> = gradient
                .stops
                .iter()
                .map(|stop| tiny_skia::GradientStop::new(stop.offset, rgba_to_color(&stop.color)))
                .collect();
            if let Some(shader) = tiny_skia::LinearGradient::new(
                start,
                end,
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                paint.shader = shader;
            }
        }
    }
    paint
}

/// Converts an `Rgba` to a tiny-skia color.
fn rgba_to_color(color: &Rgba) -> Color {
    Color::from_rgba8(
        (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Converts scene line cap to tiny-skia line cap.
fn to_skia_cap(cap: LineCap) -> SkiaLineCap {
    match cap {
        LineCap::Butt => SkiaLineCap::Butt,
        LineCap::Round => SkiaLineCap::Round,
        LineCap::Square => SkiaLineCap::Square,
    }
}

/// Converts scene line join to tiny-skia line join.
fn to_skia_join(join: LineJoin) -> SkiaLineJoin {
    match join {
        LineJoin::Miter => SkiaLineJoin::Miter,
        LineJoin::Round => SkiaLineJoin::Round,
        LineJoin::Bevel => SkiaLineJoin::Bevel,
    }
}

/// Rasterizes a path primitive planned by [`plan_path_raster`] into an RGBA8
/// image.
///
/// Returns `None` when the pixmap allocation fails or the path builds empty.
pub(crate) fn rasterize_path(
    primitive: &PathPrimitive,
    plan: &PathRasterPlan,
) -> Option<PathCacheEntry> {
    let path = build_tiny_skia_path(&primitive.commands, plan.scale, plan.origin_px)?;
    let mut pixmap = Pixmap::new(plan.width, plan.height)?;

    if let Some(fill) = &primitive.fill {
        let mut paint = brush_to_paint(fill, plan.scale, plan.origin_px);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    if let Some(stroke) = &primitive.stroke
        && stroke.width > 0.0
        && stroke.color.a > 0.0
    {
        let mut paint = Paint::default();
        paint.set_color(rgba_to_color(&stroke.color));
        paint.anti_alias = true;
        let skia_stroke = SkiaStroke {
            width: stroke.width * plan.scale,
            miter_limit: PATH_MITER_LIMIT,
            line_cap: to_skia_cap(stroke.line_cap),
            line_join: to_skia_join(stroke.line_join),
            dash: None,
        };
        pixmap.stroke_path(&path, &paint, &skia_stroke, Transform::identity(), None);
    }

    // tiny-skia stores premultiplied RGBA; convert to straight alpha.
    let data = pixmap.take_demultiplied();
    Some(PathCacheEntry {
        image: Arc::new(Image::new(plan.width, plan.height, data)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::scene::{Brush, LineCap, LineJoin, Stroke};
    use rui_style::Rgba;

    /// Visible region far larger than any test path, so no cropping applies.
    const WIDE_OPEN: [f32; 4] = [-100_000.0, -100_000.0, 100_000.0, 100_000.0];

    fn triangle() -> PathPrimitive {
        PathPrimitive {
            commands: vec![
                PathCommand::MoveTo(Point::new(0.0, 0.0)),
                PathCommand::LineTo(Point::new(10.0, 0.0)),
                PathCommand::LineTo(Point::new(5.0, 10.0)),
                PathCommand::Close,
            ],
            fill: Some(Brush::Solid(Rgba::new(1.0, 0.0, 0.0, 1.0))),
            stroke: None,
        }
    }

    fn stroked_line() -> PathPrimitive {
        PathPrimitive {
            commands: vec![
                PathCommand::MoveTo(Point::new(0.0, 5.0)),
                PathCommand::LineTo(Point::new(20.0, 5.0)),
            ],
            fill: None,
            stroke: Some(Stroke {
                width: 2.0,
                color: Rgba::BLACK,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
            }),
        }
    }

    /// Returns a copy of `primitive` translated by (`dx`, `dy`), gradient
    /// points included.
    fn translated(primitive: &PathPrimitive, dx: f32, dy: f32) -> PathPrimitive {
        let mut moved = primitive.clone();
        for command in &mut moved.commands {
            match command {
                PathCommand::MoveTo(p) | PathCommand::LineTo(p) => {
                    p.x += dx;
                    p.y += dy;
                }
                PathCommand::QuadTo(c, p) => {
                    c.x += dx;
                    c.y += dy;
                    p.x += dx;
                    p.y += dy;
                }
                PathCommand::CubicTo(c0, c1, p) => {
                    c0.x += dx;
                    c0.y += dy;
                    c1.x += dx;
                    c1.y += dy;
                    p.x += dx;
                    p.y += dy;
                }
                PathCommand::Close => {}
            }
        }
        if let Some(Brush::LinearGradient(gradient)) = &mut moved.fill {
            gradient.start.x += dx;
            gradient.start.y += dy;
            gradient.end.x += dx;
            gradient.end.y += dy;
        }
        moved
    }

    fn alpha(image: &Image, x: u32, y: u32) -> u8 {
        image.data[((y * image.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn rasterize_filled_triangle() {
        let plan = plan_path_raster(&triangle(), 1.0, WIDE_OPEN).expect("triangle plans");
        let entry = rasterize_path(&triangle(), &plan).expect("triangle rasterizes");
        assert!(entry.image.width >= 10);
        assert!(entry.image.height >= 10);
        assert_eq!(
            entry.image.data.len(),
            (entry.image.width * entry.image.height * 4) as usize
        );
        // Center pixel should be red.
        let cx = entry.image.width / 2;
        let cy = entry.image.height / 3;
        let offset = ((cy * entry.image.width + cx) * 4) as usize;
        assert!(entry.image.data[offset] > 200, "expected red fill");
    }

    #[test]
    fn rasterize_stroked_line() {
        let plan = plan_path_raster(&stroked_line(), 1.0, WIDE_OPEN).expect("line plans");
        let entry = rasterize_path(&stroked_line(), &plan).expect("line rasterizes");
        assert!(entry.image.width >= 20);
        // Middle of the line should have dark pixels.
        let cx = entry.image.width / 2;
        let cy = entry.image.height / 2;
        assert!(alpha(&entry.image, cx, cy) > 200, "expected opaque stroke");
    }

    #[test]
    fn empty_path_returns_none() {
        let primitive = PathPrimitive {
            commands: vec![],
            fill: Some(Brush::Solid(Rgba::BLACK)),
            stroke: None,
        };
        assert!(plan_path_raster(&primitive, 1.0, WIDE_OPEN).is_none());
    }

    #[test]
    fn no_fill_no_stroke_returns_none() {
        let primitive = PathPrimitive {
            commands: vec![PathCommand::MoveTo(Point::ZERO)],
            fill: None,
            stroke: None,
        };
        assert!(plan_path_raster(&primitive, 1.0, WIDE_OPEN).is_none());
    }

    #[test]
    fn cache_key_distinguishes_scale() {
        let key1 = plan_path_raster(&triangle(), 1.0, WIDE_OPEN).expect("plan");
        let key2 = plan_path_raster(&triangle(), 2.0, WIDE_OPEN).expect("plan");
        assert_ne!(key1.key, key2.key);
    }

    #[test]
    fn cache_key_distinguishes_fill_color() {
        let red = triangle();
        let mut blue = triangle();
        blue.fill = Some(Brush::Solid(Rgba::new(0.0, 0.0, 1.0, 1.0)));
        let key1 = plan_path_raster(&red, 1.0, WIDE_OPEN).expect("plan");
        let key2 = plan_path_raster(&blue, 1.0, WIDE_OPEN).expect("plan");
        assert_ne!(key1.key, key2.key);
    }

    #[test]
    fn stroked_line_bounds_survive_the_emptiness_check() {
        // A lone horizontal line has zero height; the stroke padding is added
        // before the emptiness check so the bounds stay non-empty.
        let commands = stroked_line().commands;
        let stroke = stroked_line().stroke.expect("stroke");
        let bounds = command_bounds(&commands).and_then(|raw| pad_bounds(raw, stroke_pad(&stroke)));
        assert_eq!(bounds, Some([-1.0, 4.0, 21.0, 6.0]));
        // Without a stroke the line has no area and no bounds.
        assert!(
            command_bounds(&commands)
                .and_then(|raw| pad_bounds(raw, 0.0))
                .is_none()
        );
    }

    #[test]
    fn whole_pixel_moves_reuse_the_cached_raster() {
        let base = PathPrimitive {
            commands: vec![
                PathCommand::MoveTo(Point::new(10.25, 3.5)),
                PathCommand::LineTo(Point::new(30.75, 3.5)),
                PathCommand::LineTo(Point::new(20.5, 8.25)),
                PathCommand::Close,
            ],
            fill: Some(Brush::Solid(Rgba::new(1.0, 0.0, 0.0, 1.0))),
            stroke: Some(Stroke {
                width: 2.0,
                color: Rgba::BLACK,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
            }),
        };
        let first = plan_path_raster(&base, 1.0, WIDE_OPEN).expect("plan");
        let first_entry = rasterize_path(&base, &first).expect("raster");
        for frame in 1..100 {
            let dx = (frame * 7) as f32;
            let dy = (frame * 3) as f32;
            let moved = translated(&base, dx, dy);
            let plan = plan_path_raster(&moved, 1.0, WIDE_OPEN).expect("plan");
            assert_eq!(plan.key, first.key, "key changed at frame {frame}");
            assert_eq!(
                (plan.width, plan.height),
                (first.width, first.height),
                "size changed at frame {frame}"
            );
            assert_eq!(plan.origin_x, first.origin_x + dx);
            assert_eq!(plan.origin_y, first.origin_y + dy);
            let entry = rasterize_path(&moved, &plan).expect("raster");
            assert_eq!(
                entry.image.data, first_entry.image.data,
                "raster changed at frame {frame}"
            );
        }
    }

    #[test]
    fn subpixel_drift_below_the_grid_step_keeps_the_key() {
        let base = translated(&stroked_line(), 10.25, 3.5);
        let first = plan_path_raster(&base, 1.0, WIDE_OPEN).expect("plan");
        // 0.02 px stays within the same 1/16 px quantization bucket.
        let drifted = translated(&base, 0.02, -0.02);
        let plan = plan_path_raster(&drifted, 1.0, WIDE_OPEN).expect("plan");
        assert_eq!(plan.key, first.key);
        // A whole grid step moves the quantized content and changes the key.
        let stepped = translated(&base, 0.0625, 0.0);
        let plan = plan_path_raster(&stepped, 1.0, WIDE_OPEN).expect("plan");
        assert_ne!(plan.key, first.key);
    }

    #[test]
    fn fitting_paths_ignore_the_visible_region() {
        let first = plan_path_raster(&triangle(), 1.0, [0.0, 0.0, 100.0, 100.0]).expect("plan");
        let second =
            plan_path_raster(&triangle(), 1.0, [-5000.0, -5000.0, -4000.0, -4000.0]).expect("plan");
        assert_eq!(first.key, second.key);
        assert_eq!((first.width, first.height), (second.width, second.height));
    }

    #[test]
    fn huge_path_is_cropped_to_the_visible_region() {
        // A 5120 px wide line exceeds the maximum bitmap dimension; only the
        // part visible in an 800x600 target is rasterized.
        let line = PathPrimitive {
            commands: vec![
                PathCommand::MoveTo(Point::new(0.0, 100.0)),
                PathCommand::LineTo(Point::new(5120.0, 100.0)),
            ],
            fill: None,
            stroke: Some(Stroke {
                width: 4.0,
                color: Rgba::BLACK,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
            }),
        };
        let visible = [0.0, 0.0, 800.0, 600.0];
        let plan = plan_path_raster(&line, 1.0, visible).expect("huge path still plans");
        assert!(plan.width <= 810, "width {} not cropped", plan.width);
        assert!(plan.height <= 12, "height {} not cropped", plan.height);
        assert!(plan.width <= MAX_PATH_DIMENSION);
        assert!(plan.height <= MAX_PATH_DIMENSION);
        let entry = rasterize_path(&line, &plan).expect("huge path rasterizes");
        // The visible middle of the line carries ink.
        let column = (400.0 - plan.origin_x) as u32;
        let row = (100.0 - plan.origin_y) as u32;
        assert!(
            alpha(&entry.image, column, row) > 200,
            "expected opaque stroke"
        );
    }

    #[test]
    fn huge_path_outside_the_visible_region_returns_none() {
        let line = PathPrimitive {
            commands: vec![
                PathCommand::MoveTo(Point::new(0.0, -1000.0)),
                PathCommand::LineTo(Point::new(5120.0, -1000.0)),
            ],
            fill: None,
            stroke: Some(Stroke {
                width: 4.0,
                color: Rgba::BLACK,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
            }),
        };
        let visible = [0.0, 0.0, 800.0, 600.0];
        assert!(plan_path_raster(&line, 1.0, visible).is_none());
    }

    #[test]
    fn miter_join_reaches_past_the_half_width_pad() {
        // The sharp corner's miter tip reaches ~8.9 px above the vertex with
        // a width-8 stroke, beyond the old half-width plus one pixel pad.
        let primitive = PathPrimitive {
            commands: vec![
                PathCommand::MoveTo(Point::new(0.0, 100.0)),
                PathCommand::LineTo(Point::new(50.0, 0.0)),
                PathCommand::LineTo(Point::new(100.0, 100.0)),
            ],
            fill: None,
            stroke: Some(Stroke {
                width: 8.0,
                color: Rgba::BLACK,
                line_cap: LineCap::Butt,
                line_join: LineJoin::Miter,
            }),
        };
        let plan = plan_path_raster(&primitive, 1.0, WIDE_OPEN).expect("plan");
        let entry = rasterize_path(&primitive, &plan).expect("raster");
        // Ink more than 6 px above the vertex row is impossible when the
        // bitmap is padded by only half the width plus one pixel.
        let vertex_row = (0.0 - plan.origin_y) as i32;
        let mut topmost_ink = i32::MAX;
        for y in 0..entry.image.height as i32 {
            for x in 0..entry.image.width as i32 {
                if alpha(&entry.image, x as u32, y as u32) > 0 {
                    topmost_ink = topmost_ink.min(y);
                }
            }
        }
        let ink_above_vertex = vertex_row - topmost_ink;
        assert!(
            ink_above_vertex >= 7,
            "miter tip clipped: ink reaches only {ink_above_vertex} px above the vertex"
        );
    }

    #[test]
    fn square_cap_reaches_past_the_half_width_pad() {
        // On a diagonal line the square cap corner reaches half the width
        // times sqrt(2) ~ 5.66 px past the endpoint, beyond the old pad.
        let primitive = PathPrimitive {
            commands: vec![
                PathCommand::MoveTo(Point::new(20.0, 20.0)),
                PathCommand::LineTo(Point::new(100.0, 100.0)),
            ],
            fill: None,
            stroke: Some(Stroke {
                width: 8.0,
                color: Rgba::BLACK,
                line_cap: LineCap::Square,
                line_join: LineJoin::Round,
            }),
        };
        let plan = plan_path_raster(&primitive, 1.0, WIDE_OPEN).expect("plan");
        let entry = rasterize_path(&primitive, &plan).expect("raster");
        let mut rightmost_ink = 0i32;
        for y in 0..entry.image.height as i32 {
            for x in 0..entry.image.width as i32 {
                if alpha(&entry.image, x as u32, y as u32) > 0 {
                    rightmost_ink = rightmost_ink.max(x);
                }
            }
        }
        // The right edge of the rightmost ink column in path coordinates.
        let ink_right = (rightmost_ink + 1) as f32 + plan.origin_x;
        assert!(
            ink_right > 105.5,
            "square cap clipped: ink ends at x {ink_right}, endpoint is at x 100"
        );
    }
}
