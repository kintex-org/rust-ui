//! Benchmark: CPU time per scroll frame with 10,000 rows.
//!
//! Target: well under 8.3 ms per frame (120 fps budget).
//!
//! The benchmark models a virtualized list: 10,000 data rows exist, but only
//! the visible window (~30 rows plus overscan) is mounted as tree nodes. A
//! spacer element establishes the total scrollable height. This is the
//! realistic scenario for long lists; mounting all 10,000 rows as nodes would
//! defeat the purpose of virtualization.
//!
//! Two things are verified:
//! 1. Scrolling does not trigger layout (0 compute calls during scroll).
//! 2. CPU time per scroll frame is well under the 8.3 ms budget.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use rui_core::FrameServices;
use rui_core::events::{InputEvent, ScrollEvent};
use rui_core::geom::{Insets, Point, Rect, Size};
use rui_core::traits::{
    FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine, LayoutId, LayoutOutput, MeasureInput,
    NodeLayout, ParagraphStyle, TextError, TextLayout, TextSpan, TextSystem,
};
use rui_core::tree::UiTree;
use rui_core::view::{Children, div, text};
use rui_style::{Class, ComputedStyle, Position, Theme, parse_class};

const ROW_COUNT: usize = 10_000;
const ROW_HEIGHT: f32 = 24.0;
const VIEWPORT_HEIGHT: f32 = 600.0;
const OVERSCAN: usize = 5;
const VISIBLE_ROWS: usize = (VIEWPORT_HEIGHT as usize / ROW_HEIGHT as usize) + 2 * OVERSCAN + 2;
const SCROLL_FRAMES: usize = 240;

// --- Layout engine that stacks children vertically ---

struct BenchLayoutNode {
    style: ComputedStyle,
    children: Vec<LayoutId>,
}

#[derive(Default)]
struct BenchLayout {
    next: u64,
    nodes: HashMap<LayoutId, BenchLayoutNode>,
    compute_calls: usize,
}

impl BenchLayout {
    fn new() -> Self {
        Self::default()
    }
}

impl LayoutEngine for BenchLayout {
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        let id = LayoutId(self.next);
        self.nodes.insert(
            id,
            BenchLayoutNode {
                style: style.clone(),
                children: Vec::new(),
            },
        );
        id
    }

    fn update_node(&mut self, id: LayoutId, style: &ComputedStyle) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.style = style.clone();
        }
    }

    fn remove_node(&mut self, id: LayoutId) {
        self.nodes.remove(&id);
    }

    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
        if let Some(node) = self.nodes.get_mut(&parent) {
            node.children = children.to_vec();
        }
    }

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        _scale: f32,
        _measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        self.compute_calls += 1;
        let mut output = LayoutOutput::new(available);
        let size = layout_node(&self.nodes, root, available, Point::ZERO, &mut output);
        output.root_size = size;
        output
    }
}

fn layout_node(
    nodes: &HashMap<LayoutId, BenchLayoutNode>,
    id: LayoutId,
    available: Size,
    origin: Point,
    output: &mut LayoutOutput,
) -> Size {
    let Some(node) = nodes.get(&id) else {
        return Size::ZERO;
    };
    let style = &node.style;
    let width = style
        .width
        .resolve(16.0, available.width)
        .unwrap_or(available.width);
    let height = style
        .height
        .resolve(16.0, available.height)
        .unwrap_or(available.height);
    let size = Size::new(width, height);
    output.insert(
        id,
        NodeLayout::with_parts(
            Rect::from_origin_size(origin, size),
            size,
            Insets::ZERO,
            Insets::ZERO,
        ),
    );
    let mut cursor_y = origin.y;
    for child in &node.children {
        let is_abs = nodes
            .get(child)
            .is_some_and(|n| n.style.position == Position::Absolute);
        let child_origin = if is_abs {
            let s = &nodes[child].style;
            Point::new(
                origin.x + s.inset_left.resolve(16.0, width).unwrap_or(0.0),
                origin.y + s.inset_top.resolve(16.0, height).unwrap_or(0.0),
            )
        } else {
            Point::new(origin.x, cursor_y)
        };
        let child_size = layout_node(nodes, *child, size, child_origin, output);
        if !is_abs {
            cursor_y += child_size.height;
        }
    }
    size
}

// --- No-op text system ---

struct NoText;

impl TextSystem for NoText {
    fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
        Ok(FontId(0))
    }

    fn layout(
        &mut self,
        _spans: &[TextSpan],
        _style: &ParagraphStyle,
        _max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        Err(TextError::Unsupported(String::from("bench")))
    }

    fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn rui_core::traits::TextEditor> {
        unimplemented!()
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|d| panic!("parse failed for `{source}`: {d:?}"))
}

/// Builds a virtualized row window: a spacer for total height plus the
/// visible rows positioned absolutely.
fn build_virtual_window(start_index: usize) -> rui_core::view::Element {
    let total_height = ROW_COUNT as f32 * ROW_HEIGHT;
    let mut rows = Children::new();
    for i in start_index..(start_index + VISIBLE_ROWS).min(ROW_COUNT) {
        let top = i as f32 * ROW_HEIGHT;
        rows.push(
            div()
                .class(cls("w-[400px] h-[24px]"))
                .style(|s| {
                    s.prop(rui_style::Prop::Position(Position::Absolute))
                        .prop(rui_style::Prop::InsetTop(rui_style::Length::Px(top)))
                        .prop(rui_style::Prop::InsetLeft(rui_style::Length::Px(0.0)))
                })
                .child(text(format!("Row {i}"))),
        );
    }
    div()
        .style(|s| s.height(rui_style::px(total_height)))
        .child(
            div()
                .style(|s| {
                    s.prop(rui_style::Prop::Position(Position::Absolute))
                        .prop(rui_style::Prop::InsetTop(rui_style::Length::Px(0.0)))
                        .prop(rui_style::Prop::InsetLeft(rui_style::Length::Px(0.0)))
                        .prop(rui_style::Prop::InsetRight(rui_style::Length::Px(0.0)))
                })
                .child(rows),
        )
}

#[test]
fn benchmark_scroll_ten_thousand_rows_virtualized() {
    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        div()
            .class(cls("w-[400px] h-[600px] overflow-y-auto"))
            .child(build_virtual_window(0)),
    );

    let mut layout = BenchLayout::new();
    let mut text_sys = NoText;
    let window_size = Size::new(800.0, 600.0);

    // Initial frame.
    {
        let mut services = FrameServices::new(&mut layout, &mut text_sys);
        tree.frame(&mut services, window_size, 1.0, Instant::now());
    }
    let initial_compute_calls = layout.compute_calls;

    let total_content_height = ROW_COUNT as f32 * ROW_HEIGHT;
    let max_scroll = total_content_height - VIEWPORT_HEIGHT;
    let scroll_step = max_scroll / SCROLL_FRAMES as f32;

    let mut frame_times = Vec::with_capacity(SCROLL_FRAMES);

    for i in 0..SCROLL_FRAMES {
        let delta = if i % 2 == 0 {
            scroll_step
        } else {
            -scroll_step * 0.5
        };
        let event = InputEvent::Scroll(ScrollEvent::new(
            Point::new(100.0, 100.0),
            Point::new(0.0, delta),
        ));

        let started = Instant::now();
        tree.handle_event(event);
        {
            let mut services = FrameServices::new(&mut layout, &mut text_sys);
            tree.frame(&mut services, window_size, 1.0, Instant::now());
        }
        frame_times.push(started.elapsed());
    }

    let scroll_compute_calls = layout.compute_calls - initial_compute_calls;

    let total: std::time::Duration = frame_times.iter().sum();
    let avg = total / SCROLL_FRAMES as u32;
    let max = frame_times.iter().max().copied().unwrap_or_default();
    let min = frame_times.iter().min().copied().unwrap_or_default();

    let avg_ms = avg.as_secs_f64() * 1000.0;
    let max_ms = max.as_secs_f64() * 1000.0;
    let min_ms = min.as_secs_f64() * 1000.0;

    eprintln!("=== Scroll Benchmark: {} rows (virtualized) ===", ROW_COUNT);
    eprintln!("  mounted rows per frame: ~{}", VISIBLE_ROWS);
    eprintln!("  scroll frames measured: {}", SCROLL_FRAMES);
    eprintln!(
        "  layout compute calls during scroll: {}",
        scroll_compute_calls
    );
    eprintln!("  avg frame time: {:.3} ms", avg_ms);
    eprintln!("  min frame time: {:.3} ms", min_ms);
    eprintln!("  max frame time: {:.3} ms", max_ms);
    eprintln!("  budget: 8.3 ms (120 fps)");

    // Scrolling must not trigger layout.
    assert_eq!(
        scroll_compute_calls, 0,
        "scrolling triggered {} layout computations, expected 0",
        scroll_compute_calls
    );

    // CPU time per scroll frame must be well under the 8.3ms budget.
    assert!(
        avg_ms < 8.3,
        "average scroll frame time {:.3} ms exceeds 8.3 ms budget",
        avg_ms
    );

    let headroom = 8.3 / avg_ms;
    eprintln!(
        "  result: avg {:.3} ms ({:.1}x under budget), max {:.3} ms",
        avg_ms, headroom, max_ms
    );
}

#[test]
fn benchmark_scroll_offset_update_is_paint_only() {
    use rui_core::tree::DirtyFlags;

    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        div()
            .class(cls("w-[400px] h-[600px] overflow-y-auto"))
            .child(build_virtual_window(0)),
    );

    let mut layout = BenchLayout::new();
    let mut text_sys = NoText;
    let window_size = Size::new(800.0, 600.0);

    {
        let mut services = FrameServices::new(&mut layout, &mut text_sys);
        tree.frame(&mut services, window_size, 1.0, Instant::now());
    }

    tree.handle_event(InputEvent::Scroll(ScrollEvent::new(
        Point::new(100.0, 100.0),
        Point::new(0.0, 50.0),
    )));

    let node = tree.node(_root).unwrap();
    let dirty = node.dirty_flags();
    assert!(
        dirty.contains(DirtyFlags::PAINT),
        "scroll should mark PAINT dirty"
    );
    assert!(
        !dirty.contains(DirtyFlags::LAYOUT),
        "scroll must NOT mark LAYOUT dirty"
    );
}
