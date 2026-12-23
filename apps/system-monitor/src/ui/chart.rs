//! Draws one metric over time: a line with a light area, hairline grid and a
//! crosshair on the sample under the pointer.

use std::sync::OnceLock;

use rui::canvas::CanvasContext;
use rui::prelude::*;
use rui::style::{Rgba, Theme};

use crate::history::{History, Metric, WINDOW};

/// The colors the canvas needs, from `theme.toml`.
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub series: Rgba,
    pub grid: Rgba,
    pub reference: Rgba,
    pub surface: Rgba,
}

/// The colors of one metric in the light or dark theme.
pub(crate) fn palette(metric: Metric, dark: bool) -> Palette {
    static THEME: OnceLock<Theme> = OnceLock::new();
    let theme = THEME.get_or_init(|| {
        Theme::from_toml(include_str!("../../theme.toml")).expect("theme.toml is checked by tw!")
    });
    let color = |name: &str| {
        theme
            .get_color(name)
            .expect("the token is in theme.toml")
            .resolve(dark)
    };
    Palette {
        series: color(match metric {
            Metric::Cpu => "cpu",
            Metric::Memory => "memory",
            Metric::Load => "load",
        }),
        grid: color("grid"),
        reference: color("muted-foreground"),
        surface: color("background"),
    }
}

/// Inner padding so the line and the end marker are not cut at the edges.
const PAD: f32 = 5.0;

/// The mapping between samples and pixels.
#[derive(Clone, Copy)]
pub(crate) struct Scale {
    pub size: Size,
    /// The value at the top edge.
    pub max: f64,
}

impl Scale {
    fn plot_width(&self) -> f32 {
        (self.size.width - 2.0 * PAD).max(1.0)
    }

    pub(crate) fn x(&self, age_seconds: f64) -> f32 {
        let share = (age_seconds / WINDOW.as_secs_f64()) as f32;
        PAD + self.plot_width() * (1.0 - share)
    }

    pub(crate) fn y(&self, value: f64) -> f32 {
        let share = (value / self.max).clamp(0.0, 1.0) as f32;
        PAD + (self.size.height - 2.0 * PAD).max(1.0) * (1.0 - share)
    }

    /// The sample nearest to a horizontal position.
    pub(crate) fn index_at(&self, history: &History, x: f32) -> Option<usize> {
        let newest = history.latest()?.at;
        history
            .points()
            .enumerate()
            .map(|(index, point)| {
                let age = newest.saturating_sub(point.at).as_secs_f64();
                (index, (self.x(age) - x).abs())
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }
}

/// Splits the samples into stretches without holes.
fn segments(history: &History, metric: Metric, scale: Scale) -> Vec<Vec<Point>> {
    let Some(newest) = history.latest().map(|point| point.at) else {
        return Vec::new();
    };
    let mut segments: Vec<Vec<Point>> = vec![Vec::new()];
    for sample in history.points() {
        if sample.gap {
            segments.push(Vec::new());
        }
        match sample.value(metric) {
            Some(value) => {
                let age = newest.saturating_sub(sample.at).as_secs_f64();
                if let Some(segment) = segments.last_mut() {
                    segment.push(Point::new(scale.x(age), scale.y(value)));
                }
            }
            None => segments.push(Vec::new()),
        }
    }
    segments.retain(|segment| !segment.is_empty());
    segments
}

fn line(ctx: &mut CanvasContext, from: Point, to: Point, color: Rgba, width: f32) {
    ctx.begin_path();
    ctx.set_stroke(color, width);
    ctx.move_to(from);
    ctx.line_to(to);
    ctx.stroke();
}

fn dot(ctx: &mut CanvasContext, center: Point, radius: f32, color: Rgba) {
    // Four cubic curves; the factor places their controls on a circle.
    let k = radius * 0.552_284_8;
    let at = |x: f32, y: f32| Point::new(center.x + x, center.y + y);
    ctx.begin_path();
    ctx.set_fill(color);
    ctx.move_to(at(radius, 0.0));
    ctx.cubic_to(at(radius, k), at(k, radius), at(0.0, radius));
    ctx.cubic_to(at(-k, radius), at(-radius, k), at(-radius, 0.0));
    ctx.cubic_to(at(-radius, -k), at(-k, -radius), at(0.0, -radius));
    ctx.cubic_to(at(k, -radius), at(radius, -k), at(radius, 0.0));
    ctx.close_path();
    ctx.fill();
}

fn marker(ctx: &mut CanvasContext, center: Point, palette: Palette) {
    dot(ctx, center, 5.0, palette.surface);
    dot(ctx, center, 3.5, palette.series);
}

/// Draws the chart. `reference` marks a fixed level with a dashed line, and
/// `hover` is the index of the sample under the crosshair.
pub(crate) fn draw(
    ctx: &mut CanvasContext,
    scale: Scale,
    history: &History,
    metric: Metric,
    palette: Palette,
    reference: Option<f64>,
    hover: Option<usize>,
) {
    let right = scale.size.width - PAD;
    let bottom = scale.y(0.0);
    for share in [0.0, 0.5, 1.0] {
        let y = scale.y(scale.max * share).round() + 0.5;
        line(
            ctx,
            Point::new(PAD, y),
            Point::new(right, y),
            palette.grid,
            1.0,
        );
    }
    if let Some(level) = reference.filter(|level| *level <= scale.max) {
        let y = scale.y(level).round() + 0.5;
        let mut x = PAD;
        while x < right {
            let end = (x + 4.0).min(right);
            line(
                ctx,
                Point::new(x, y),
                Point::new(end, y),
                palette.reference,
                1.0,
            );
            x += 8.0;
        }
    }

    for segment in segments(history, metric, scale) {
        let (first, last) = (segment[0], segment[segment.len() - 1]);
        if segment.len() == 1 {
            dot(ctx, first, 1.5, palette.series);
            continue;
        }
        ctx.begin_path();
        ctx.set_fill(Rgba {
            a: 0.12,
            ..palette.series
        });
        ctx.move_to(Point::new(first.x, bottom));
        for &point in &segment {
            ctx.line_to(point);
        }
        ctx.line_to(Point::new(last.x, bottom));
        ctx.close_path();
        ctx.fill();

        ctx.begin_path();
        ctx.set_stroke(palette.series, 2.0);
        ctx.set_line_join(rui::scene::LineJoin::Round);
        ctx.set_line_cap(rui::scene::LineCap::Round);
        ctx.move_to(first);
        for &point in &segment[1..] {
            ctx.line_to(point);
        }
        ctx.stroke();
    }

    let Some(newest) = history.latest() else {
        return;
    };
    let shown = hover.and_then(|index| history.get(index)).unwrap_or(newest);
    let x = scale.x(newest.at.saturating_sub(shown.at).as_secs_f64());
    if hover.is_some() {
        line(
            ctx,
            Point::new(x.round() + 0.5, PAD),
            Point::new(x.round() + 0.5, bottom),
            palette.reference,
            1.0,
        );
    }
    if let Some(value) = shown.value(metric) {
        marker(ctx, Point::new(x, scale.y(value)), palette);
    }
}
