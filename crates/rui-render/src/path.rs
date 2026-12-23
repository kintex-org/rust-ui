//! Vector path rasterization via tiny-skia with a CPU-side cache.
//!
//! [`PathPrimitive`](rui_core::scene::PathPrimitive) commands are converted to a `tiny-skia` path, rasterized
//! into an RGBA8 pixmap at the target scale, and cached by content hash. The
//! resulting bitmap is uploaded as a regular image texture and drawn through
//! the image pipeline.
//!
//! # Cache key
//!
//! The cache key hashes the path commands, fill brush, stroke, and the scale
//! factor. Rasterization happens at physical pixel resolution (`scale`), so the
//! same logical path at different window scales produces different cache
//! entries.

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

/// Memory for bitmaps of paths that are not on screen.
const PATH_CACHE_BYTES: usize = 32 << 20;

/// Bookkeeping of one cached bitmap, which bounds the number of tiny ones.
const PATH_ENTRY_BYTES: usize = 512;

/// Cache entry for a rasterized path.
pub(crate) struct PathCacheEntry {
    /// Rasterized RGBA8 bitmap (straight alpha), shared for texture upload.
    pub image: Arc<Image>,
    /// Logical width of the path bounds.
    pub logical_width: f32,
    /// Logical height of the path bounds.
    pub logical_height: f32,
    /// Logical x offset of the bounds origin.
    pub origin_x: f32,
    /// Logical y offset of the bounds origin.
    pub origin_y: f32,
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

/// Computes the cache key for a path primitive at a given scale.
pub(crate) fn path_cache_key(primitive: &PathPrimitive, scale: f32) -> u64 {
    let mut hasher = DefaultHasher::new();
    scale.to_bits().hash(&mut hasher);
    for command in &primitive.commands {
        hash_path_command(command, &mut hasher);
    }
    hash_brush(&primitive.fill, &mut hasher);
    if let Some(stroke) = &primitive.stroke {
        hash_stroke(stroke, &mut hasher);
    } else {
        0u8.hash(&mut hasher);
    }
    hasher.finish()
}

fn hash_path_command(command: &PathCommand, hasher: &mut DefaultHasher) {
    match command {
        PathCommand::MoveTo(p) => {
            0u8.hash(hasher);
            hash_point(p, hasher);
        }
        PathCommand::LineTo(p) => {
            1u8.hash(hasher);
            hash_point(p, hasher);
        }
        PathCommand::QuadTo(c, p) => {
            2u8.hash(hasher);
            hash_point(c, hasher);
            hash_point(p, hasher);
        }
        PathCommand::CubicTo(c0, c1, p) => {
            3u8.hash(hasher);
            hash_point(c0, hasher);
            hash_point(c1, hasher);
            hash_point(p, hasher);
        }
        PathCommand::Close => {
            4u8.hash(hasher);
        }
    }
}

fn hash_point(point: &Point, hasher: &mut DefaultHasher) {
    point.x.to_bits().hash(hasher);
    point.y.to_bits().hash(hasher);
}

fn hash_brush(brush: &Option<Brush>, hasher: &mut DefaultHasher) {
    match brush {
        None => 0u8.hash(hasher),
        Some(Brush::Solid(color)) => {
            1u8.hash(hasher);
            hash_rgba(color, hasher);
        }
        Some(Brush::LinearGradient(gradient)) => {
            2u8.hash(hasher);
            hash_point(&gradient.start, hasher);
            hash_point(&gradient.end, hasher);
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

/// Builds a `tiny-skia` path from scene path commands, scaled by `scale`.
fn build_tiny_skia_path(commands: &[PathCommand], scale: f32) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for command in commands {
        match command {
            PathCommand::MoveTo(p) => {
                builder.move_to(p.x * scale, p.y * scale);
            }
            PathCommand::LineTo(p) => {
                builder.line_to(p.x * scale, p.y * scale);
            }
            PathCommand::QuadTo(c, p) => {
                builder.quad_to(c.x * scale, c.y * scale, p.x * scale, p.y * scale);
            }
            PathCommand::CubicTo(c0, c1, p) => {
                builder.cubic_to(
                    c0.x * scale,
                    c0.y * scale,
                    c1.x * scale,
                    c1.y * scale,
                    p.x * scale,
                    p.y * scale,
                );
            }
            PathCommand::Close => {
                builder.close();
            }
        }
    }
    builder.finish()
}

/// Converts a scene brush to a tiny-skia paint, scaled by `scale`.
fn brush_to_paint(brush: &Brush, scale: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    match brush {
        Brush::Solid(color) => {
            paint.set_color(rgba_to_color(color));
        }
        Brush::LinearGradient(gradient) => {
            let start = SkiaPoint::from_xy(gradient.start.x * scale, gradient.start.y * scale);
            let end = SkiaPoint::from_xy(gradient.end.x * scale, gradient.end.y * scale);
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

/// Rasterizes a path primitive into an RGBA8 image at the given scale.
///
/// Returns `None` when the path is empty, has no fill and no stroke, or exceeds
/// the maximum bitmap dimension.
pub(crate) fn rasterize_path(primitive: &PathPrimitive, scale: f32) -> Option<PathCacheEntry> {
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

    let path = build_tiny_skia_path(&primitive.commands, scale)?;
    let min_x = left.floor();
    let min_y = top.floor();
    let max_x = right.ceil();
    let max_y = bottom.ceil();

    let width = (max_x - min_x).max(1.0) as u32;
    let height = (max_y - min_y).max(1.0) as u32;
    if width > MAX_PATH_DIMENSION || height > MAX_PATH_DIMENSION {
        return None;
    }

    let mut pixmap = Pixmap::new(width, height)?;
    let transform = Transform::from_translate(-min_x, -min_y);

    if let Some(fill) = &primitive.fill {
        let mut paint = brush_to_paint(fill, scale);
        paint.anti_alias = true;
        pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
    }

    if let Some(stroke) = &primitive.stroke
        && stroke.width > 0.0
        && stroke.color.a > 0.0
    {
        let mut paint = Paint::default();
        paint.set_color(rgba_to_color(&stroke.color));
        paint.anti_alias = true;
        let skia_stroke = SkiaStroke {
            width: stroke.width * scale,
            miter_limit: PATH_MITER_LIMIT,
            line_cap: to_skia_cap(stroke.line_cap),
            line_join: to_skia_join(stroke.line_join),
            dash: None,
        };
        pixmap.stroke_path(&path, &paint, &skia_stroke, transform, None);
    }

    // tiny-skia stores premultiplied RGBA; convert to straight alpha.
    let data = pixmap.take_demultiplied();
    Some(PathCacheEntry {
        image: Arc::new(Image::new(width, height, data)),
        logical_width: width as f32 / scale,
        logical_height: height as f32 / scale,
        origin_x: min_x / scale,
        origin_y: min_y / scale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::scene::{Brush, LineCap, LineJoin, Stroke};
    use rui_style::Rgba;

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

    #[test]
    fn rasterize_filled_triangle() {
        let entry = rasterize_path(&triangle(), 1.0).expect("triangle rasterizes");
        assert!(entry.image.width >= 10);
        assert!(entry.image.height >= 10);
        assert_eq!(
            entry.image.data.len(),
            (entry.image.width * entry.image.height * 4) as usize
        );
        // Center pixel should be red.
        let cx = (entry.image.width / 2) as usize;
        let cy = (entry.image.height / 3) as usize;
        let offset = (cy * entry.image.width as usize + cx) * 4;
        assert!(entry.image.data[offset] > 200, "expected red fill");
    }

    #[test]
    fn rasterize_stroked_line() {
        let primitive = PathPrimitive {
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
        };
        let entry = rasterize_path(&primitive, 1.0).expect("line rasterizes");
        assert!(entry.image.width >= 20);
        // Middle of the line should have dark pixels.
        let cx = (entry.image.width / 2) as usize;
        let cy = (entry.image.height / 2) as usize;
        let offset = (cy * entry.image.width as usize + cx) * 4;
        assert!(entry.image.data[offset + 3] > 200, "expected opaque stroke");
    }

    #[test]
    fn empty_path_returns_none() {
        let primitive = PathPrimitive {
            commands: vec![],
            fill: Some(Brush::Solid(Rgba::BLACK)),
            stroke: None,
        };
        assert!(rasterize_path(&primitive, 1.0).is_none());
    }

    #[test]
    fn no_fill_no_stroke_returns_none() {
        let primitive = PathPrimitive {
            commands: vec![PathCommand::MoveTo(Point::ZERO)],
            fill: None,
            stroke: None,
        };
        assert!(rasterize_path(&primitive, 1.0).is_none());
    }

    #[test]
    fn cache_key_distinguishes_scale() {
        let key1 = path_cache_key(&triangle(), 1.0);
        let key2 = path_cache_key(&triangle(), 2.0);
        assert_ne!(key1, key2);
    }

    #[test]
    fn cache_key_distinguishes_fill_color() {
        let red = triangle();
        let mut blue = triangle();
        blue.fill = Some(Brush::Solid(Rgba::new(0.0, 0.0, 1.0, 1.0)));
        assert_ne!(path_cache_key(&red, 1.0), path_cache_key(&blue, 1.0));
    }

    #[test]
    fn stroked_line_bounds_survive_the_emptiness_check() {
        // A lone horizontal line has zero height; the stroke padding is added
        // before the emptiness check so the bounds stay non-empty.
        let primitive = PathPrimitive {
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
        };
        let stroke = primitive.stroke.expect("stroke");
        let bounds = command_bounds(&primitive.commands)
            .and_then(|raw| pad_bounds(raw, stroke_pad(&stroke)));
        assert_eq!(bounds, Some([-1.0, 4.0, 21.0, 6.0]));
        // Without a stroke the line has no area and no bounds.
        assert!(
            command_bounds(&primitive.commands)
                .and_then(|raw| pad_bounds(raw, 0.0))
                .is_none()
        );
    }

    fn alpha(image: &Image, x: u32, y: u32) -> u8 {
        image.data[((y * image.width + x) * 4 + 3) as usize]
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
        let entry = rasterize_path(&primitive, 1.0).expect("raster");
        // Ink more than 6 px above the vertex row is impossible when the
        // bitmap is padded by only half the width plus one pixel.
        let vertex_row = (0.0 - entry.origin_y) as i32;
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
        let entry = rasterize_path(&primitive, 1.0).expect("raster");
        let mut rightmost_ink = 0i32;
        for y in 0..entry.image.height as i32 {
            for x in 0..entry.image.width as i32 {
                if alpha(&entry.image, x as u32, y as u32) > 0 {
                    rightmost_ink = rightmost_ink.max(x);
                }
            }
        }
        // The right edge of the rightmost ink column in path coordinates.
        let ink_right = (rightmost_ink + 1) as f32 + entry.origin_x;
        assert!(
            ink_right > 105.5,
            "square cap clipped: ink ends at x {ink_right}, endpoint is at x 100"
        );
    }
}
