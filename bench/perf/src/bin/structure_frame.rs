//! Windowless reproduction of text measurement and structure-frame costs.
//!
//! Run with `cargo run --release -p perf --bin structure_frame -- [scenario]`.
//! The benchmark uses the real Taffy and Parley backends and no GPU. Each
//! scenario prints one JSON line. `layout_calls` counts calls crossing the
//! `TextSystem` boundary; `distinct_keys` counts distinct request keys seen by
//! the wrapper, so repeated cache lookups are reported separately from new
//! keys.

use std::collections::HashSet;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::geom::Size;
use rui::pipeline::FrameServices;
use rui::prelude::*;
use rui::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, InlineSpanPadding, ParagraphStyle, TextEditor,
    TextError, TextLayout, TextSpan, TextSystem,
};
use rui::tree::UiTree;
use rui::view::For;

const SIZE: Size = Size::new(640.0, 480.0);
const SCALE: f32 = 1.0;

/// Delegates to Parley while counting requests at the pipeline boundary.
struct CountingText {
    inner: ParleyTextSystem,
    calls: usize,
    keys: HashSet<String>,
}

impl CountingText {
    fn new() -> Self {
        Self {
            inner: ParleyTextSystem::without_system_fonts(),
            calls: 0,
            keys: HashSet::new(),
        }
    }

    fn record(
        &mut self,
        spans: &[TextSpan],
        padding: &[InlineSpanPadding],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) {
        self.calls += 1;
        self.keys.insert(format!(
            "{spans:?}|{padding:?}|{paragraph:?}|{max_width:?}|{scale:?}"
        ));
    }
}

impl TextSystem for CountingText {
    fn register_font(&mut self, name: &str, data: Vec<u8>) -> Result<FontId, TextError> {
        self.inner.register_font(name, data)
    }

    fn layout(
        &mut self,
        spans: &[TextSpan],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        self.record(spans, &[], paragraph, max_width, scale);
        self.inner.layout(spans, paragraph, max_width, scale)
    }

    fn layout_with_inline_padding(
        &mut self,
        spans: &[TextSpan],
        padding: &[InlineSpanPadding],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        self.record(spans, padding, paragraph, max_width, scale);
        self.inner
            .layout_with_inline_padding(spans, padding, paragraph, max_width, scale)
    }

    fn rasterize_glyph(&mut self, request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        self.inner.rasterize_glyph(request)
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        self.inner.create_editor()
    }
}

struct Bench {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: CountingText,
    now: Instant,
}

impl Bench {
    fn new(root: impl View) -> Self {
        let text = CountingText::new();
        let mut tree = UiTree::new();
        tree.set_editor_factory(text.inner.editor_factory());
        tree.mount_view(root);
        Self {
            tree,
            layout: TaffyLayoutEngine::new(),
            text,
            now: Instant::now(),
        }
    }

    fn frame(&mut self) -> (Duration, usize) {
        self.now += Duration::from_millis(16);
        let start = Instant::now();
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        let _ = self.tree.frame(&mut services, SIZE, SCALE, self.now);
        (start.elapsed(), self.tree.nodes().count())
    }

    fn settle(&mut self) {
        for _ in 0..6 {
            self.frame();
        }
    }
}

fn paragraph(index: usize) -> impl View {
    rich_text()
        .class(tw!("flex-1 min-w-0 text-sm text-zinc-900"))
        .child(text(format!(
            "Row {index} has a rich text paragraph with enough words to wrap across several lines when the available width changes."
        )))
        .child(text(" with a second span"))
}

fn shape_view() -> impl View {
    let mut rows = div().class(tw!("flex w-full flex-col"));
    for index in 0..200 {
        rows = rows.child(
            div()
                .class(tw!("flex items-start gap-2"))
                .child(text("•").class(tw!("w-4 shrink-0")))
                .child(paragraph(index)),
        );
    }
    for index in 0..8 {
        rows = rows.child(
            div()
                .class(tw!("grid grid-cols-2 gap-2"))
                .child(paragraph(index * 2))
                .child(paragraph(index * 2 + 1)),
        );
    }
    div()
        .class(tw!("flex h-screen w-screen flex-col"))
        .child(rows)
}

fn list_view(items: Signal<Vec<usize>>) -> impl View {
    div()
        .class(tw!("flex h-screen w-screen flex-col overflow-y-auto"))
        .child(For::new(
            items,
            |item| *item,
            |item| {
                div()
                    .class(tw!("flex items-start gap-2 border-b border-zinc-200 py-1"))
                    .child(text("•").class(tw!("w-4 shrink-0")))
                    .child(paragraph(*item))
            },
        ))
}

fn print_shape() {
    let mut bench = Bench::new(shape_view());
    let (elapsed, nodes) = bench.frame();
    println!(
        "{{\"scenario\":\"shape\",\"nodes\":{nodes},\"layout_calls\":{},\"distinct_keys\":{},\"frame_us\":{}}}",
        bench.text.calls,
        bench.text.keys.len(),
        elapsed.as_micros()
    );
}

fn transcript_view(items: Signal<Vec<usize>>) -> impl View {
    div()
        .class(tw!("flex h-screen w-screen flex-col overflow-y-auto"))
        .child(For::new(
            items,
            |item| *item,
            |item| {
                div()
                    .class(tw!("flex flex-col border-b border-zinc-200 py-1"))
                    .child(paragraph(*item))
                    .child(div().class(tw!("h-px w-full bg-zinc-100")))
            },
        ))
}

fn print_transcript() {
    const BLOCKS: usize = 480;
    const PER_FRAME: usize = 7;
    for incremental in [false, true] {
        let items = signal(Vec::new());
        let mut bench = Bench::new(transcript_view(items));
        bench.settle();
        let mut samples = Vec::new();
        if incremental {
            for start in (0..BLOCKS).step_by(PER_FRAME) {
                items.set((0..(start + PER_FRAME).min(BLOCKS)).collect());
                samples.push(bench.frame().0);
            }
        } else {
            items.set((0..BLOCKS).collect());
            samples.push(bench.frame().0);
        }
        let total = samples.iter().sum::<Duration>();
        samples.sort_unstable();
        let median = samples[samples.len() / 2];
        let p95 = samples[((samples.len() as f32 * 0.95) as usize).min(samples.len() - 1)];
        let scenario = if incremental {
            "transcript"
        } else {
            "mount_all"
        };
        println!(
            "{{\"scenario\":\"{scenario}\",\"blocks\":{BLOCKS},\"frames\":{},\"nodes\":{},\"total_us\":{},\"median_us\":{},\"p95_us\":{},\"layout_calls\":{},\"distinct_keys\":{}}}",
            samples.len(),
            bench.tree.nodes().count(),
            total.as_micros(),
            median.as_micros(),
            p95.as_micros(),
            bench.text.calls,
            bench.text.keys.len(),
        );
    }
}

fn print_structure(kind: &str, count: usize, frames: usize) {
    let items = signal((0..count).collect::<Vec<usize>>());
    let mut bench = Bench::new(list_view(items));
    bench.settle();
    let mut samples = Vec::with_capacity(frames);
    let mut paint_bounds_samples = Vec::with_capacity(frames);
    let mut painted_samples = Vec::with_capacity(frames);
    let mut layout_call_samples = Vec::with_capacity(frames);
    for index in 0..frames {
        let mut next = items.get_untracked();
        match kind {
            "append" => next.push(count + index),
            "prepend" => next.insert(0, count + index),
            "middle" => next.insert(next.len() / 2, count + index),
            "remove" => {
                if !next.is_empty() {
                    next.remove(next.len() / 2);
                }
            }
            _ => unreachable!(),
        }
        items.set(next);
        let paint_bounds_before = bench.tree.handle().paint_bounds_count();
        let painted_before = bench.tree.handle().painted_node_count();
        let layout_calls_before = bench.text.calls;
        let (elapsed, nodes) = bench.frame();
        samples.push(elapsed);
        paint_bounds_samples.push(bench.tree.handle().paint_bounds_count() - paint_bounds_before);
        painted_samples.push(bench.tree.handle().painted_node_count() - painted_before);
        layout_call_samples.push((bench.text.calls - layout_calls_before) as u64);
        if index == 0 {
            eprintln!("{kind} N={count} first frame nodes={nodes}");
        }
    }
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    let p95 = samples[((samples.len() as f32 * 0.95) as usize).min(samples.len() - 1)];
    let median_count = |mut values: Vec<u64>| {
        values.sort_unstable();
        values[values.len() / 2]
    };
    println!(
        "{{\"scenario\":\"{kind}\",\"n\":{count},\"frames\":{},\"nodes\":{},\"median_us\":{},\"p95_us\":{},\"paint_bounds_median\":{},\"painted_median\":{},\"frame_layout_calls_median\":{},\"layout_calls\":{},\"distinct_keys\":{}}}",
        samples.len(),
        bench.tree.nodes().count(),
        median.as_micros(),
        p95.as_micros(),
        median_count(paint_bounds_samples),
        median_count(painted_samples),
        median_count(layout_call_samples),
        bench.text.calls,
        bench.text.keys.len(),
    );
}

fn main() -> ExitCode {
    let scenario = std::env::args()
        .nth(1)
        .unwrap_or_else(|| String::from("all"));
    let frames = std::env::var("RUI_BENCH_FRAMES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(12);
    if scenario == "all" || scenario == "shape" {
        print_shape();
    }
    if scenario == "all" || scenario == "structure" {
        for kind in ["append", "prepend", "middle", "remove"] {
            for count in [100, 500, 2000] {
                print_structure(kind, count, frames);
            }
        }
    } else if let Some((kind, count)) = scenario.split_once(':')
        && let Ok(count) = count.parse()
    {
        print_structure(kind, count, frames);
    }
    if scenario == "all" || scenario == "transcript" {
        print_transcript();
    }
    ExitCode::SUCCESS
}
